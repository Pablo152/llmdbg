//! Building the symbol index file of one ELF file (with its split DWARF).
//!
//! 1. Plan (`plan`, also run on a warm open): find the skeleton units, where each one's
//!    `.dwo` file or package entry is, and the digest of those files that keys the cache.
//! 2. Scan the binary's own units in parallel (std threads over a shared work counter),
//!    with the pure ldb-symbols scan.
//! 3. Open every split file (in parallel), check its DWO id, give each split unit its
//!    virtual offsets (see `dwo`), then scan the split units in parallel. Each split
//!    unit's records are moved to their virtual offsets and pruned: code outside the
//!    binary's executable segments (copies the linker discarded, whose addresses are 0)
//!    is dropped, and so are the declarations and types that no kept function, variable
//!    or inlined call refers to (by specification, abstract origin or scope). Each file is
//!    unmapped once scanned.
//! 4. `.debug_aranges`, the ELF symbol tables and the line-table sequences.
//! 5. Sort and write each table into the index file. Records are collected per thread;
//!    each thread sorts its own when it finishes (a run). When the records held exceed the
//!    memory budget (`LDB_INDEX_MEM_MB`, default 2048), a thread writes its records as a
//!    sorted run to a spill file instead. Each table is then the k-way merge of its runs,
//!    written in place in the output file (one thread per table).
//! 6. From the written tables (read back through a mapping of the output): the name
//!    table (hashes of qualified, last-component and linkage names of every entity, and of
//!    ELF symbol names), the template-name table, the inlined-copy table.

use crate::cache::{self, Header, TableEntry, HEADER_SIZE};
use crate::dwo::{self, Domain, Lookup, SplitFile, SplitMap, SplitStats, Stamp, NO_SKELETON};
use crate::elffile::ElfFile;
use crate::index::{dwarf_sections, name_sections, strip_template};
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::unit::{next_unit_offset, type_unit_header_at, unit_header_at};
use ldb_dwarf::{Abbrevs, Sections, Unit, UnitBases};
use ldb_line::LineProgram;
use ldb_symbols::attrs::Resolver;
use ldb_symbols::codec::*;
use ldb_symbols::hash::{component_hash, naming_entity, symbol_hash, NameHashes, Tables, HASH_MUL, MAX_SCOPES};
use ldb_symbols::lookup::*;
use ldb_symbols::scan::{self, Frame as ScanFrame, ROOT_FRAME};
use ldb_symbols::*;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as AO};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const BATCH: usize = 4096;
const STACK: usize = 512;
pub const SLOT_CAP: usize = 1 << 16;

pub fn threads_for(work: usize) -> usize {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let max = std::env::var("LDB_INDEX_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(cpus);
    max.clamp(1, 64).min(work.div_ceil(8).max(1))
}

/// The memory budget for records held during a build, in bytes (`LDB_INDEX_MEM_MB`).
pub fn mem_budget() -> usize {
    std::env::var("LDB_INDEX_MEM_MB").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(2048).max(1) << 20
}

// ---------------------------------------------------------------------------
// Plan

/// One skeleton unit and where its split unit is.
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub info: UnitInfo,
    pub dwo_name: String,
    pub comp_dir: String,
    pub lookup: Lookup,
    pub stamp: Option<Stamp>,
}

/// The package next to the binary.
#[derive(Clone, Debug)]
pub struct Package {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub cus: Vec<dwo::DwpRow>,
    pub tus: Vec<dwo::DwpRow>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub skeletons: Vec<Skeleton>,
    pub package: Option<Package>,
    /// Digest of the split files (0 without split DWARF).
    pub digest: u64,
}

/// The abbreviation index of the unit with header `h`.
fn abbrev_slots(abbrev: &[u8], h: &ldb_dwarf::UnitHeader) -> Result<(usize, Vec<usize>, bool), Error> {
    let ab = ldb_dwarf::to_usize(h.abbrev_offset)?;
    let info = scan_table(abbrev, ab)?;
    let n = (info.max_code as usize).saturating_add(1).min(SLOT_CAP);
    let mut slots = vec![0usize; n];
    let complete = index_table(abbrev, ab, &mut slots)?;
    Ok((ab, slots, complete))
}

/// The unit record (the first record of the scan) of the unit at `off`.
fn unit_record(secs: Sections<'_>, off: usize) -> Option<UnitInfo> {
    let h = unit_header_at(secs.info, off).ok()?;
    let (ab, slots, complete) = abbrev_slots(secs.abbrev, &h).ok()?;
    let unit = Unit::new(secs.info, h, Abbrevs::indexed(secs.abbrev, ab, &slots, complete)).ok()?;
    let bases = unit.bases(secs.addr).ok()?;
    let r = Resolver { unit, secs, bases, src: SRC_INFO };
    let mut stack = [ROOT_FRAME; 4];
    match scan::next_record(r, scan::start(), &mut stack) {
        Ok(Some((Record::Unit(u), _))) => Some(u),
        _ => None,
    }
}

pub fn unit_offsets(sec: &[u8]) -> Vec<usize> {
    let mut v = Vec::new();
    let mut off = 0usize;
    while off < sec.len() {
        v.push(off);
        match next_unit_offset(sec, off) {
            Ok(n) if n > off => off = n,
            _ => break,
        }
    }
    v
}

fn digest_add(h: &mut u64, b: &[u8]) {
    for &x in b {
        *h = (*h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn digest_stamp(h: &mut u64, s: Stamp) {
    digest_add(h, &s.size.to_le_bytes());
    digest_add(h, &s.mtime_ns.to_le_bytes());
    digest_add(h, &s.ino.to_le_bytes());
}

/// Finds the skeleton units of `elf` and their split files; quick (unit roots only, one
/// `stat` per candidate path).
pub fn plan(elf: &ElfFile) -> Plan {
    let secs = dwarf_sections(elf);
    let ns = name_sections(elf);
    let bin_dir = elf.path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut skeletons = Vec::new();
    for off in unit_offsets(secs.info) {
        let Some(u) = unit_record(secs, off) else { continue };
        if u.flags & UF_NEEDS_DWO == 0 {
            continue;
        }
        let s = |n: NameRef| name_bytes(ns, n).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        skeletons.push(Skeleton { info: u, dwo_name: s(u.dwo_name), comp_dir: s(u.comp_dir), lookup: Lookup::Missing(Vec::new()), stamp: None });
    }
    if skeletons.is_empty() {
        return Plan::default();
    }
    let package = {
        let p = dwo::dwp_path(&elf.path);
        dwo::stamp(&p).map(|stamp| match ElfFile::load(&p) {
            Ok(f) => {
                let cus = dwo::parse_dwp_index(f.sec(".debug_cu_index"));
                let tus = dwo::parse_dwp_index(f.sec(".debug_tu_index"));
                let error = cus.as_ref().err().or(tus.as_ref().err()).cloned();
                Package { path: p.clone(), stamp, cus: cus.unwrap_or_default(), tus: tus.unwrap_or_default(), error }
            }
            Err(e) => Package { path: p.clone(), stamp, cus: Vec::new(), tus: Vec::new(), error: Some(e) },
        })
    };
    let rows: HashMap<u64, usize> = package.as_ref().map(|p| p.cus.iter().enumerate().map(|(i, r)| (r.signature, i)).collect()).unwrap_or_default();
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(p) = &package {
        digest_add(&mut digest, p.path.as_os_str().as_encoded_bytes());
        digest_stamp(&mut digest, p.stamp);
    }
    for s in &mut skeletons {
        let in_package = s.info.flags & UF_HAS_DWO_ID != 0 && rows.contains_key(&s.info.dwo_id);
        s.lookup = if in_package { Lookup::Dwp(rows[&s.info.dwo_id]) } else { dwo::find_dwo(&bin_dir, &s.comp_dir, &s.dwo_name) };
        digest_add(&mut digest, &s.info.offset.to_le_bytes());
        digest_add(&mut digest, &s.info.dwo_id.to_le_bytes());
        if let Lookup::Dwo(p) = &s.lookup {
            s.stamp = dwo::stamp(p);
            digest_add(&mut digest, p.as_os_str().as_encoded_bytes());
            digest_stamp(&mut digest, s.stamp.unwrap_or_default());
        }
        digest_add(&mut digest, if in_package { b"P" } else { b"D" });
    }
    Plan { skeletons, package, digest }
}

// ---------------------------------------------------------------------------
// Records, runs and merging

/// A record kind stored in a sorted table of fixed-size encoded records.
pub trait Rec: Copy + Send + Sync + 'static {
    const SIZE: usize;
    fn enc(&self, b: &mut [u8]);
    fn dec(b: &[u8]) -> Option<Self>;
    fn order(&self, o: &Self) -> Ordering;
}

fn ord8(c: i8) -> Ordering {
    c.cmp(&0)
}

macro_rules! core_rec {
    ($t:ty, $size:expr, $enc:path, $dec:path, $cmp:path) => {
        impl Rec for $t {
            const SIZE: usize = $size;
            fn enc(&self, b: &mut [u8]) {
                let _ = $enc(*self, b);
            }
            fn dec(b: &[u8]) -> Option<Self> {
                $dec(b).ok()
            }
            fn order(&self, o: &Self) -> Ordering {
                ord8($cmp(*self, *o))
            }
        }
    };
}

core_rec!(UnitRange, UNIT_RANGE_SIZE, encode_unit_range, decode_unit_range, cmp_unit_range);
core_rec!(Entity, ENTITY_SIZE, encode_entity, decode_entity, cmp_entity);
core_rec!(Inline, INLINE_SIZE, encode_inline, decode_inline, cmp_inline);
core_rec!(LineSeq, LINE_SEQ_SIZE, encode_line_seq, decode_line_seq, cmp_line_seq);
core_rec!(ElfSymbol, ELF_SYMBOL_SIZE, encode_elf_symbol, decode_elf_symbol, cmp_elf_symbol);
core_rec!(TypeSig, TYPE_SIG_SIZE, encode_type_sig, decode_type_sig, cmp_type_sig);
core_rec!(NameEntry, NAME_SIZE, encode_name, decode_name, cmp_name);

/// Units by (section, offset), the order `SymIndex::unit_at` searches.
fn cmp_unit(a: UnitInfo, b: UnitInfo) -> i8 {
    match (a.src, a.offset).cmp(&(b.src, b.offset)) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}
core_rec!(UnitInfo, UNIT_SIZE, encode_unit, decode_unit, cmp_unit);

/// Code ranges by address (`T_CODE_ADDR`).
#[derive(Clone, Copy)]
pub struct ByAddr(pub CodeRange);
/// Code ranges by DIE (`T_CODE_DIE`).
#[derive(Clone, Copy)]
pub struct ByDie(pub CodeRange);

impl Rec for ByAddr {
    const SIZE: usize = CODE_RANGE_SIZE;
    fn enc(&self, b: &mut [u8]) {
        let _ = encode_code_range(self.0, b);
    }
    fn dec(b: &[u8]) -> Option<Self> {
        decode_code_range(b).ok().map(ByAddr)
    }
    fn order(&self, o: &Self) -> Ordering {
        ord8(cmp_code_by_address(self.0, o.0))
    }
}

impl Rec for ByDie {
    const SIZE: usize = CODE_RANGE_SIZE;
    fn enc(&self, b: &mut [u8]) {
        let _ = encode_code_range(self.0, b);
    }
    fn dec(b: &[u8]) -> Option<Self> {
        decode_code_range(b).ok().map(ByDie)
    }
    fn order(&self, o: &Self) -> Ordering {
        ord8(cmp_code_by_die(self.0, o.0))
    }
}

/// An inlined call by its abstract origin (`T_INLINE_ORIGIN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin {
    pub origin: u64,
    pub src: u8,
    pub idx: u32,
}

impl Rec for Origin {
    const SIZE: usize = cache::ORIGIN_SIZE;
    fn enc(&self, b: &mut [u8]) {
        b[..8].copy_from_slice(&self.origin.to_le_bytes());
        b[8] = self.src;
        b[9..12].fill(0);
        b[12..16].copy_from_slice(&self.idx.to_le_bytes());
    }
    fn dec(b: &[u8]) -> Option<Self> {
        let b = b.get(..16)?;
        Some(Origin { origin: u64::from_le_bytes(b[..8].try_into().ok()?), src: b[8], idx: u32::from_le_bytes(b[12..16].try_into().ok()?) })
    }
    fn order(&self, o: &Self) -> Ordering {
        self.cmp(o)
    }
}

/// A template function by its name without template arguments (`T_TEMPLATES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tmpl {
    pub hash: u64,
    pub idx: u32,
}

impl Rec for Tmpl {
    const SIZE: usize = cache::TEMPLATE_SIZE;
    fn enc(&self, b: &mut [u8]) {
        b[..8].copy_from_slice(&self.hash.to_le_bytes());
        b[8..12].copy_from_slice(&self.idx.to_le_bytes());
        b[12..16].fill(0);
    }
    fn dec(b: &[u8]) -> Option<Self> {
        let b = b.get(..16)?;
        Some(Tmpl { hash: u64::from_le_bytes(b[..8].try_into().ok()?), idx: u32::from_le_bytes(b[8..12].try_into().ok()?) })
    }
    fn order(&self, o: &Self) -> Ordering {
        self.cmp(o)
    }
}

/// A sorted run of records: in memory, or encoded in a spill file.
enum Run<T> {
    Mem(Vec<T>),
    Disk(ldb_sys::Mmap),
}

impl<T: Rec> Run<T> {
    fn len(&self) -> usize {
        match self {
            Run::Mem(v) => v.len(),
            Run::Disk(m) => m.len() / T::SIZE,
        }
    }
}

/// Memory accounting and spilling, shared by every pool of one build.
pub struct Spill {
    dir: PathBuf,
    budget: usize,
    used: AtomicUsize,
    pub runs_spilled: AtomicU64,
    pub bytes_spilled: AtomicU64,
    pub peak: AtomicUsize,
}

impl Spill {
    pub fn new(dir: PathBuf, budget: usize) -> Spill {
        Spill { dir, budget, used: AtomicUsize::new(0), runs_spilled: AtomicU64::new(0), bytes_spilled: AtomicU64::new(0), peak: AtomicUsize::new(0) }
    }

    fn add(&self, n: usize) {
        let u = self.used.fetch_add(n, AO::Relaxed) + n;
        self.peak.fetch_max(u, AO::Relaxed);
    }

    fn sub(&self, n: usize) {
        let _ = self.used.try_update(AO::Relaxed, AO::Relaxed, |u| Some(u.saturating_sub(n)));
    }

    fn over(&self) -> bool {
        self.used.load(AO::Relaxed) > self.budget
    }

    /// Writes a sorted run to an unlinked file and maps it.
    fn write<T: Rec>(&self, v: &[T]) -> std::io::Result<ldb_sys::Mmap> {
        let (f, p) = cache::temp_file(&self.dir, "spill")?;
        let _ = std::fs::remove_file(&p);
        let mut w = std::io::BufWriter::with_capacity(1 << 20, &f);
        let mut b = vec![0u8; T::SIZE];
        for x in v {
            x.enc(&mut b);
            std::io::Write::write_all(&mut w, &b)?;
        }
        std::io::Write::flush(&mut w)?;
        drop(w);
        self.runs_spilled.fetch_add(1, AO::Relaxed);
        self.bytes_spilled.fetch_add((v.len() * T::SIZE) as u64, AO::Relaxed);
        ldb_sys::Mmap::map(&f).map_err(std::io::Error::from)
    }
}

/// The runs of one table.
pub struct Pool<T> {
    runs: Mutex<Vec<Run<T>>>,
}

impl<T: Rec> Default for Pool<T> {
    fn default() -> Self {
        Pool { runs: Mutex::new(Vec::new()) }
    }
}

impl<T: Rec> Pool<T> {
    /// Sorts `v` and adds it as a run, spilled to disk when over the budget. `v` is left
    /// empty (its memory freed).
    fn add(&self, v: &mut Vec<T>, sp: &Spill) {
        if v.is_empty() {
            return;
        }
        let mut x = std::mem::take(v);
        let held = x.capacity() * std::mem::size_of::<T>();
        x.sort_by(|a, b| a.order(b));
        if sp.over() {
            if let Ok(m) = sp.write(&x) {
                sp.sub(held);
                self.runs.lock().unwrap().push(Run::Disk(m));
                return;
            }
        }
        x.shrink_to_fit();
        let kept = x.capacity() * std::mem::size_of::<T>();
        sp.sub(held.saturating_sub(kept));
        self.runs.lock().unwrap().push(Run::Mem(x));
    }

    fn count(&self) -> usize {
        self.runs.lock().unwrap().iter().map(|r| r.len()).sum()
    }

    fn take(&self) -> Vec<Run<T>> {
        std::mem::take(&mut *self.runs.lock().unwrap())
    }
}

/// A min-heap entry of the merge.
struct Head<T> {
    rec: T,
    run: usize,
}

impl<T: Rec> PartialEq for Head<T> {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl<T: Rec> Eq for Head<T> {}
impl<T: Rec> PartialOrd for Head<T> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl<T: Rec> Ord for Head<T> {
    fn cmp(&self, o: &Self) -> Ordering {
        // Reversed: `BinaryHeap` is a max-heap.
        o.rec.order(&self.rec).then(o.run.cmp(&self.run))
    }
}

/// Streaming `cache::table_hash`.
struct TableHasher {
    h: u64,
    tail: Vec<u8>,
}

impl TableHasher {
    fn new(total: u64) -> TableHasher {
        TableHasher { h: 0x9e37_79b9_7f4a_7c15 ^ total, tail: Vec::new() }
    }
    fn word(&mut self, w: u64) {
        self.h = (self.h ^ w).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(29);
    }
    fn update(&mut self, b: &[u8]) {
        let mut data = b;
        if !self.tail.is_empty() {
            let k = (8 - self.tail.len()).min(data.len());
            self.tail.extend_from_slice(&data[..k]);
            data = &data[k..];
            if self.tail.len() == 8 {
                let w = u64::from_le_bytes(self.tail[..8].try_into().unwrap());
                self.word(w);
                self.tail.clear();
            }
        }
        let mut ch = data.chunks_exact(8);
        for c in &mut ch {
            self.word(u64::from_le_bytes(c.try_into().unwrap()));
        }
        self.tail.extend_from_slice(ch.remainder());
    }
    fn finish(self) -> u64 {
        let mut h = self.h;
        for &x in &self.tail {
            h = (h ^ x as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
        }
        h ^ (h >> 31)
    }
}

/// Merges the runs into `out` at `pos` (records in table order), calling `visit` with
/// each record. Returns the table entry.
fn merge_into<T: Rec>(id: u32, runs: Vec<Run<T>>, out: &File, pos: u64, mut visit: impl FnMut(&T)) -> std::io::Result<TableEntry> {
    let total: usize = runs.iter().map(|r| r.len()).sum();
    let mut hasher = TableHasher::new((total * T::SIZE) as u64);
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 20);
    let mut at = pos;
    let flush = |buf: &mut Vec<u8>, at: &mut u64, hasher: &mut TableHasher| -> std::io::Result<()> {
        if !buf.is_empty() {
            out.write_all_at(buf, *at)?;
            hasher.update(buf);
            *at += buf.len() as u64;
            buf.clear();
        }
        Ok(())
    };
    let get = |runs: &[Run<T>], r: usize, i: usize| -> Option<T> {
        match &runs[r] {
            Run::Mem(v) => v.get(i).copied(),
            Run::Disk(m) => m.get(i * T::SIZE..(i + 1) * T::SIZE).and_then(T::dec),
        }
    };
    let mut rec = vec![0u8; T::SIZE];
    let mut n = 0usize;
    let mut cursors: Vec<usize> = vec![0; runs.len()];
    let mut heap = std::collections::BinaryHeap::with_capacity(runs.len());
    for r in 0..runs.len() {
        if let Some(x) = get(&runs, r, 0) {
            heap.push(Head { rec: x, run: r });
        }
    }
    while let Some(Head { rec: x, run: r }) = heap.pop() {
        x.enc(&mut rec);
        buf.extend_from_slice(&rec);
        visit(&x);
        n += 1;
        if buf.len() >= (1 << 20) {
            flush(&mut buf, &mut at, &mut hasher)?;
        }
        cursors[r] += 1;
        if let Some(next) = get(&runs, r, cursors[r]) {
            heap.push(Head { rec: next, run: r });
        }
    }
    flush(&mut buf, &mut at, &mut hasher)?;
    Ok(TableEntry { id, record_size: T::SIZE as u32, offset: pos, len: (n * T::SIZE) as u64, checksum: hasher.finish() })
}

fn align(x: u64) -> u64 {
    x.div_ceil(cache::ALIGN) * cache::ALIGN
}

// ---------------------------------------------------------------------------
// Scanning

/// The records of one unit, before they go to the pools.
#[derive(Default)]
struct Batch {
    units: Vec<UnitInfo>,
    ranges: Vec<UnitRange>,
    ents: Vec<Entity>,
    inls: Vec<Inline>,
    code: Vec<CodeRange>,
    sigs: Vec<TypeSig>,
    dies: u64,
}

impl Batch {
    fn clear(&mut self) {
        self.units.clear();
        self.ranges.clear();
        self.ents.clear();
        self.inls.clear();
        self.code.clear();
        self.sigs.clear();
        self.dies = 0;
    }
}

/// What every thread adds to.
struct Pools {
    units: Pool<UnitInfo>,
    ranges: Pool<UnitRange>,
    ents: Pool<Entity>,
    inls: Pool<Inline>,
    code_addr: Pool<ByAddr>,
    code_die: Pool<ByDie>,
    sigs: Pool<TypeSig>,
    seqs: Pool<LineSeq>,
    syms: Pool<ElfSymbol>,
    names: Pool<NameEntry>,
    tmpls: Pool<Tmpl>,
    origins: Pool<Origin>,
    spill: Spill,
}

/// A thread's records, moved to the pools as sorted runs.
struct Local {
    units: Vec<UnitInfo>,
    ranges: Vec<UnitRange>,
    ents: Vec<Entity>,
    inls: Vec<Inline>,
    code: Vec<CodeRange>,
    sigs: Vec<TypeSig>,
    held: usize,
}

impl Local {
    fn new() -> Local {
        Local { units: Vec::new(), ranges: Vec::new(), ents: Vec::new(), inls: Vec::new(), code: Vec::new(), sigs: Vec::new(), held: 0 }
    }

    fn bytes(&self) -> usize {
        fn b<T>(v: &Vec<T>) -> usize {
            v.capacity() * std::mem::size_of::<T>()
        }
        b(&self.units) + b(&self.ranges) + b(&self.ents) + b(&self.inls) + 2 * b(&self.code) + b(&self.sigs)
    }

    fn take(&mut self, x: &mut Batch, p: &Pools) {
        self.units.append(&mut x.units);
        self.ranges.append(&mut x.ranges);
        self.ents.append(&mut x.ents);
        self.inls.append(&mut x.inls);
        self.code.append(&mut x.code);
        self.sigs.append(&mut x.sigs);
        let now = self.bytes();
        if now > self.held {
            p.spill.add(now - self.held);
        } else {
            p.spill.sub(self.held - now);
        }
        self.held = now;
        if p.spill.over() {
            self.flush(p);
        }
    }

    /// Moves every vector to its pool as a sorted run.
    fn flush(&mut self, p: &Pools) {
        let sp = &p.spill;
        p.units.add(&mut self.units, sp);
        p.ranges.add(&mut self.ranges, sp);
        p.ents.add(&mut self.ents, sp);
        p.inls.add(&mut self.inls, sp);
        p.sigs.add(&mut self.sigs, sp);
        let mut by_die: Vec<ByDie> = self.code.iter().map(|c| ByDie(*c)).collect();
        let mut by_addr: Vec<ByAddr> = std::mem::take(&mut self.code).into_iter().map(ByAddr).collect();
        p.code_addr.add(&mut by_addr, sp);
        p.code_die.add(&mut by_die, sp);
        let now = self.bytes();
        sp.sub(self.held.saturating_sub(now));
        self.held = now;
    }
}

struct Scratch {
    slots: Vec<usize>,
    stack: Vec<ScanFrame>,
    batch: Vec<Record>,
}

impl Scratch {
    fn new() -> Scratch {
        Scratch { slots: Vec::new(), stack: vec![ROOT_FRAME; STACK], batch: vec![EMPTY_RECORD; BATCH] }
    }
}

/// Scans the unit `r` into `out`.
fn scan_with(r: Resolver<'_>, stack: &mut [ScanFrame], batch: &mut [Record], out: &mut Batch) -> Result<(), Error> {
    let mut st = scan::start();
    loop {
        let f = scan::fill(r, st, stack, batch)?;
        for item in &batch[..f.count] {
            match *item {
                Record::Unit(x) => out.units.push(x),
                Record::UnitRange(x) => out.ranges.push(x),
                Record::Entity(x) => out.ents.push(x),
                Record::Inline(x) => out.inls.push(x),
                Record::CodeRange(x) => out.code.push(x),
                Record::TypeSig(x) => out.sigs.push(x),
                _ => {}
            }
        }
        st = f.state;
        if f.finished {
            out.dies += st.dies;
            return Ok(());
        }
    }
}

/// Scans a unit of the binary itself.
fn scan_main(secs: Sections<'_>, sec: &[u8], in_types: bool, off: usize, sc: &mut Scratch, out: &mut Batch) -> Result<(), Error> {
    let h = if in_types { type_unit_header_at(sec, off) } else { unit_header_at(sec, off) }?;
    let ab = ldb_dwarf::to_usize(h.abbrev_offset)?;
    let info = scan_table(secs.abbrev, ab)?;
    let n = (info.max_code as usize).saturating_add(1).min(SLOT_CAP);
    sc.slots.clear();
    sc.slots.resize(n, 0);
    let complete = index_table(secs.abbrev, ab, &mut sc.slots)?;
    let unit = Unit::new(sec, h, Abbrevs::indexed(secs.abbrev, ab, &sc.slots, complete))?;
    let bases = unit.bases(secs.addr)?;
    scan_with(Resolver { unit, secs, bases, src: if in_types { SRC_TYPES } else { SRC_INFO } }, &mut sc.stack, &mut sc.batch, out)
}

/// The sections of a split domain in file `f`, with the binary's `.debug_addr` and its
/// `.debug_ranges` from the GNU ranges base (GNU DWARF 4 split units give range list
/// offsets relative to the skeleton's `DW_AT_GNU_ranges_base`; ldb-symbols and ldb-scope
/// read `DW_AT_ranges` as an offset into `Sections::ranges`, so the slice starts there).
pub fn domain_sections<'a>(f: &'a ElfFile, d: &Domain, main: &'a ElfFile, gnu_ranges_base: u64) -> Sections<'a> {
    let ranges = main.sec(".debug_ranges");
    let rb = usize::try_from(gnu_ranges_base).ok().and_then(|o| ranges.get(o..)).unwrap_or(&[]);
    Sections {
        info: dwo::contrib(f, d, dwo::S_INFO),
        abbrev: dwo::contrib(f, d, dwo::S_ABBREV),
        str: f.sec(".debug_str.dwo"),
        line_str: &[],
        str_offsets: dwo::contrib(f, d, dwo::S_STR_OFFSETS),
        addr: main.sec(".debug_addr"),
        rnglists: dwo::contrib(f, d, dwo::S_RNGLISTS),
        ranges: rb,
        loclists: dwo::contrib(f, d, dwo::S_LOCLISTS),
        loc: dwo::contrib(f, d, dwo::S_LOC),
        sup_str: &[],
    }
}

/// The name sections of a split domain (strings of `.debug_str.dwo`, inline strings of
/// the domain's units).
pub fn domain_names<'a>(f: &'a ElfFile, d: &Domain, main: &'a ElfFile) -> NameSections<'a> {
    NameSections {
        info: dwo::contrib(f, d, dwo::S_INFO),
        types: dwo::contrib(f, d, dwo::S_TYPES),
        str: f.sec(".debug_str.dwo"),
        line_str: &[],
        sup_str: &[],
        strtab: main.sec(".strtab"),
        dynstr: main.sec(".dynstr"),
    }
}

/// The bases of a skeleton unit of the binary.
pub fn skeleton_bases(main: &ElfFile, skel: u64) -> Option<UnitBases> {
    let secs = dwarf_sections(main);
    let off = usize::try_from(skel).ok()?;
    let h = unit_header_at(secs.info, off).ok()?;
    let (ab, slots, complete) = abbrev_slots(secs.abbrev, &h).ok()?;
    let unit = Unit::new(secs.info, h, Abbrevs::indexed(secs.abbrev, ab, &slots, complete)).ok()?;
    unit.bases(secs.addr).ok()
}

/// The bases of a split unit `unit`, combined with its skeleton's.
pub fn split_bases(unit: Unit<'_>, addr: &[u8], skel: Option<UnitBases>) -> Result<UnitBases, Error> {
    let own = unit.bases(addr)?;
    match skel {
        Some(s) => Ok(own.with_skeleton(s, addr, unit.header.address_size)?),
        None => Ok(own),
    }
}

/// What a split unit's records need to move to their virtual offsets.
#[derive(Clone, Copy)]
struct Moves {
    info: u64,
    types: u64,
    str_base: u64,
}

impl Moves {
    fn die(&self, src: u8, d: u64) -> u64 {
        if src == SRC_TYPES {
            d + self.types
        } else {
            d + self.info
        }
    }
    fn reference(&self, src: u8, v: u64, kind: u8) -> u64 {
        match kind {
            REF_UNIT => self.die(src, v),
            REF_INFO => v + self.info,
            _ => v,
        }
    }
    fn name(&self, n: NameRef) -> NameRef {
        let mut r = n;
        match n.section {
            SEC_STR => r.offset += self.str_base,
            SEC_INFO => r.offset += self.info,
            SEC_TYPES => r.offset += self.types,
            _ => {}
        }
        r
    }
}

/// Moves the records of a split unit to their virtual offsets.
fn relocate(b: &mut Batch, m: Moves) {
    for u in &mut b.units {
        u.offset = m.die(u.src, u.offset);
        u.end = m.die(u.src, u.end);
        u.name = m.name(u.name);
        u.comp_dir = m.name(u.comp_dir);
        u.dwo_name = m.name(u.dwo_name);
    }
    for r in &mut b.ranges {
        r.unit = m.die(r.src, r.unit);
    }
    for e in &mut b.ents {
        e.die = m.die(e.src, e.die);
        e.unit = m.die(e.src, e.unit);
        if e.scope != 0 {
            e.scope = m.die(e.src, e.scope);
        }
        e.spec = m.reference(e.src, e.spec, e.spec_kind);
        e.origin = m.reference(e.src, e.origin, e.origin_kind);
        e.name = m.name(e.name);
        e.linkage = m.name(e.linkage);
    }
    for x in &mut b.inls {
        x.die = m.die(x.src, x.die);
        x.unit = m.die(x.src, x.unit);
        if x.func != 0 {
            x.func = m.die(x.src, x.func);
        }
        x.origin = m.reference(x.src, x.origin, x.origin_kind);
    }
    for c in &mut b.code {
        c.die = m.die(c.src, c.die);
        c.func = m.die(c.src, c.func);
        c.unit = m.die(c.src, c.unit);
    }
    for s in &mut b.sigs {
        s.unit = m.die(s.src, s.unit);
        s.type_die = m.die(s.src, s.type_die);
    }
}

/// Drops the code of a split unit outside the executable segments `exec`, and the
/// entities no kept record needs (see the module comment). Returns (code ranges dropped,
/// entities dropped).
fn prune(b: &mut Batch, exec: &[(u64, u64)]) -> (u64, u64) {
    let inside = |lo: u64, hi: u64| exec.iter().any(|&(a, e)| lo >= a && hi <= e);
    let n0 = b.code.len();
    b.code.retain(|c| inside(c.low, c.high));
    let code_dropped = (n0 - b.code.len()) as u64;
    let alive: HashSet<u64> = b.code.iter().map(|c| c.die).collect();
    b.inls.retain(|x| alive.contains(&x.die));
    let pos: HashMap<(u64, u8), usize> = b.ents.iter().enumerate().map(|(i, e)| ((e.die, e.src), i)).collect();
    let mut keep = vec![false; b.ents.len()];
    let mut work: Vec<usize> = Vec::new();
    for (i, e) in b.ents.iter().enumerate() {
        let root = match e.class {
            CLASS_FUNCTION => alive.contains(&e.die),
            CLASS_VARIABLE => e.flags & (EF_HAS_ADDRESS | EF_TLS) != 0,
            _ => false,
        };
        if root {
            work.push(i);
        }
    }
    let target = |v: u64, kind: u8, src: u8| -> Option<usize> {
        match kind {
            REF_UNIT => pos.get(&(v, src)).copied(),
            REF_INFO => pos.get(&(v, SRC_INFO)).copied(),
            _ => None,
        }
    };
    for x in &b.inls {
        if let Some(i) = target(x.origin, x.origin_kind, x.src) {
            work.push(i);
        }
    }
    while let Some(i) = work.pop() {
        if keep[i] {
            continue;
        }
        keep[i] = true;
        let e = b.ents[i];
        let scope = if e.scope != 0 { pos.get(&(e.scope, e.src)).copied() } else { None };
        for t in [target(e.spec, e.spec_kind, e.src), target(e.origin, e.origin_kind, e.src), scope].into_iter().flatten() {
            if !keep[t] {
                work.push(t);
            }
        }
    }
    let n1 = b.ents.len();
    let mut k = keep.into_iter();
    b.ents.retain(|_| k.next().unwrap_or(false));
    (code_dropped, (n1 - b.ents.len()) as u64)
}

/// One split unit to scan.
struct SplitWork {
    domain: Domain,
    /// The skeleton's unit record (stmt_list, comp_dir, ...).
    skel: Option<UnitInfo>,
}

/// Scans every unit of one split domain into `out`; returns what `prune` dropped.
#[allow(clippy::too_many_arguments)]
fn scan_domain(main: &ElfFile, f: &ElfFile, w: &SplitWork, exec: &[(u64, u64)], str_base: u64, sc: &mut Scratch, out: &mut Batch, errors: &mut Vec<String>) -> (u64, u64) {
    let d = &w.domain;
    let skel_bases = if d.skeleton == NO_SKELETON { None } else { skeleton_bases(main, d.skeleton) };
    let gnu_rb = skel_bases.map(|b| b.gnu_ranges_base).unwrap_or(0);
    let secs = domain_sections(f, d, main, gnu_rb);
    let moves = Moves { info: d.info_base, types: d.types_base, str_base };
    let mut dropped = (0u64, 0u64);
    for (sec, in_types) in [(secs.info, false), (dwo::contrib(f, d, dwo::S_TYPES), true)] {
        for off in unit_offsets(sec) {
            let mut b = Batch::default();
            let r: Result<(), Error> = (|| {
                let h = if in_types { type_unit_header_at(sec, off) } else { unit_header_at(sec, off) }?;
                let (ab, slots, complete) = abbrev_slots(secs.abbrev, &h)?;
                let unit = Unit::new(sec, h, Abbrevs::indexed(secs.abbrev, ab, &slots, complete))?;
                let skel = if h.is_type_unit() { None } else { skel_bases };
                let bases = split_bases(unit, secs.addr, skel)?;
                scan_with(Resolver { unit, secs, bases, src: if in_types { SRC_TYPES } else { SRC_INFO } }, &mut sc.stack, &mut sc.batch, &mut b)
            })();
            if let Err(e) = r {
                if errors.len() < 8 {
                    errors.push(format!("{} unit at {off:#x}: {e:?}", f.path.display()));
                }
                continue;
            }
            relocate(&mut b, moves);
            let (c, e) = prune(&mut b, exec);
            dropped.0 += c;
            dropped.1 += e;
            if let Some(sk) = w.skel {
                for u in &mut b.units {
                    if u.flags & UF_TYPE_UNIT == 0 {
                        u.stmt_list = sk.stmt_list;
                        u.flags |= sk.flags & UF_HAS_STMT_LIST;
                        u.flags &= !UF_NEEDS_DWO;
                        if !sk.comp_dir.is_none() {
                            u.comp_dir = sk.comp_dir;
                        }
                        if u.flags & UF_HAS_LOW_PC == 0 && sk.flags & UF_HAS_LOW_PC != 0 {
                            u.low_pc = sk.low_pc;
                            u.flags |= UF_HAS_LOW_PC;
                        }
                    }
                }
            }
            out.units.append(&mut b.units);
            out.ranges.append(&mut b.ranges);
            out.ents.append(&mut b.ents);
            out.inls.append(&mut b.inls);
            out.code.append(&mut b.code);
            out.sigs.append(&mut b.sigs);
            out.dies += b.dies;
        }
    }
    dropped
}

// ---------------------------------------------------------------------------
// Name hashes with split names

/// Resolves name references of a build (the binary's, and virtual ones of split files,
/// mapping each split file while its names are read).
struct Names<'a> {
    ns: NameSections<'a>,
    map: &'a SplitMap,
    cur: Option<(u32, Arc<ElfFile>)>,
}

impl<'a> Names<'a> {
    fn new(main: &'a ElfFile, map: &'a SplitMap) -> Names<'a> {
        Names { ns: name_sections(main), map, cur: None }
    }

    fn with<R>(&mut self, n: NameRef, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        match self.map.name_at(n) {
            dwo::NameAt::Main => name_bytes(self.ns, n).ok().map(f),
            dwo::NameAt::Split { file, sec, off } => {
                if self.cur.as_ref().map(|c| c.0) != Some(file) {
                    let e = self.map.files.get(file as usize)?.load_once()?;
                    self.cur = Some((file, e));
                }
                let e = &self.cur.as_ref()?.1;
                dwo::split_bytes(e, sec, off, n.len).map(f)
            }
        }
    }

    fn hash(&mut self, n: NameRef) -> Option<u64> {
        self.with(n, component_hash)
    }
}

const ANON_NAMESPACE: &[u8] = b"(anonymous namespace)";
const ANON: &[u8] = b"(anonymous)";

/// `ldb_symbols::hash::entity_hashes`, resolving names through `hash_of` (which can read
/// the split files). Gives the same hashes as the core function wherever both can read
/// the names (checked by a test).
pub fn entity_hashes_with(t: Tables<'_>, e: Entity, hash_of: &mut dyn FnMut(NameRef) -> Option<u64>) -> Option<NameHashes> {
    let named = naming_entity(t, e).ok()?;
    let lk = if e.linkage.is_none() { named.linkage } else { e.linkage };
    let lh = hash_of(lk)?;
    let has_linkage = !lk.is_none();
    if named.name.is_none() {
        return Some(NameHashes { has_name: false, last: 0, full: 0, complete: false, has_linkage, linkage: lh });
    }
    let last = hash_of(named.name)?;
    let mut h = last;
    let mut pow = HASH_MUL;
    let mut sc = named.scope;
    let mut sc_src = named.src;
    let mut complete = false;
    let mut hops = 0;
    while hops < MAX_SCOPES {
        if sc == 0 {
            complete = true;
            break;
        }
        let Some(i) = entity_by_die(t.entities, sc, sc_src).ok()? else { break };
        let s = entity_at(t.entities, i).ok()?;
        let n = naming_entity(t, s).ok()?;
        let c = if !n.name.is_none() {
            hash_of(n.name)?
        } else if n.class == CLASS_NAMESPACE {
            component_hash(ANON_NAMESPACE)
        } else {
            component_hash(ANON)
        };
        h = h.wrapping_add(pow.wrapping_mul(c));
        pow = pow.wrapping_mul(HASH_MUL);
        sc = n.scope;
        sc_src = n.src;
        hops += 1;
    }
    Some(NameHashes { has_name: true, last, full: h, complete, has_linkage, linkage: lh })
}

// ---------------------------------------------------------------------------
// The build

/// Statistics of a build (also stored in the file).
#[derive(Clone, Debug, Default)]
pub struct BuildStats {
    pub units: u64,
    pub unit_errors: u64,
    pub skeleton_units: u64,
    pub type_units: u64,
    pub dies: u64,
    pub entities: usize,
    pub inlines: usize,
    pub code_ranges: usize,
    pub elf_symbols: usize,
    pub line_seqs: usize,
    pub names: usize,
    pub threads: usize,
    pub ms_scan: u128,
    pub ms_total: u128,
    pub first_errors: Vec<String>,
    pub split: SplitStats,
    pub peak_record_bytes: usize,
    pub spilled_runs: u64,
    pub spilled_bytes: u64,
}

/// What `build` leaves: the split map and statistics (the tables are in the file).
pub struct Built {
    pub map: SplitMap,
    pub stats: BuildStats,
}

fn push_name(out: &mut Vec<NameEntry>, h: NameHashes, i: usize) {
    let ent = |hash, flags| NameEntry { flags, target_kind: TARGET_ENTITY, hash, target: i as u64 };
    if h.has_name {
        if h.full == h.last {
            out.push(ent(h.full, NF_FULL | NF_LAST));
        } else {
            out.push(ent(h.full, NF_FULL));
            out.push(ent(h.last, NF_LAST));
        }
    }
    if h.has_linkage {
        out.push(ent(h.linkage, NF_LINKAGE));
    }
}

/// Runs `f(i)` for `i` in `0..n` on `threads` threads, each with its own state from
/// `init`, then hands each state to `done`.
fn par_for<S: Send>(n: usize, threads: usize, init: impl Fn() -> S + Sync, f: impl Fn(&mut S, usize) + Sync, done: impl Fn(S) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                let mut st = init();
                loop {
                    let i = next.fetch_add(1, AO::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(&mut st, i);
                }
                done(st);
            });
        }
    });
}

/// The outcome of opening one `.dwo` file: (path, stamp, contributions, string section
/// length), or (1 for another DWO id, 2 for unreadable; why).
type Opened = Result<(PathBuf, Stamp, [(u64, u64); dwo::NSECT], u64), (u8, String)>;

/// Opens the split file of each skeleton, checks it, and lays out the domains.
fn open_split(main: &ElfFile, plan: &Plan, threads: usize, stats: &mut SplitStats) -> (SplitMap, Vec<SplitWork>) {
    let t0 = Instant::now();
    let secs = dwarf_sections(main);
    stats.skeletons = plan.skeletons.len() as u64;
    let results: Vec<Mutex<Option<Opened>>> = plan.skeletons.iter().map(|_| Mutex::new(None)).collect();
    par_for(
        plan.skeletons.len(),
        threads,
        || (),
        |_, i| {
            let s = &plan.skeletons[i];
            let Lookup::Dwo(p) = &s.lookup else { return };
            let r: Opened = (|| {
                let st = s.stamp.ok_or((2u8, "cannot stat".to_string()))?;
                let f = ElfFile::load(p).map_err(|e| (2u8, e))?;
                let c = dwo::whole_file(&f);
                let info = f.sec(".debug_info.dwo");
                if info.is_empty() {
                    return Err((2, "no .debug_info.dwo section".into()));
                }
                match dwo::split_unit_id(info, f.sec(".debug_abbrev.dwo")) {
                    Some((id, _)) if s.info.flags & UF_HAS_DWO_ID == 0 || id == s.info.dwo_id => {}
                    Some((id, _)) => return Err((1, format!("DWO id {id:#x}, the skeleton wants {:#x}", s.info.dwo_id))),
                    None => return Err((2, "no split compile unit".into())),
                }
                Ok((p.clone(), st, c, f.sec(".debug_str.dwo").len() as u64))
            })();
            *results[i].lock().unwrap() = Some(r);
        },
        |_| {},
    );
    let align16 = |x: u64| x.div_ceil(16) * 16;
    let main_info = secs.info.len() as u64;
    let main_types = main.sec(".debug_types").len() as u64;
    let main_str = secs.str.len() as u64;
    let mut info_next = align16(main_info.max(1));
    let mut types_next = align16(main_types.max(1));
    let mut str_next = align16(main_str.max(1));
    let mut files: Vec<SplitFile> = Vec::new();
    let mut domains: Vec<Domain> = Vec::new();
    let mut work: Vec<SplitWork> = Vec::new();
    let mut pkg_file: Option<u32> = None;
    let pkg_str_len = plan.package.as_ref().and_then(|p| ElfFile::load(&p.path).ok()).map(|f| f.sec(".debug_str.dwo").len() as u64);
    let mut add_domain = |file: u32, skeleton: u64, dwo_id: u64, contrib: [(u64, u64); dwo::NSECT], skel: Option<UnitInfo>, info_next: &mut u64, types_next: &mut u64| {
        let d = Domain { file, skeleton, dwo_id, info_base: *info_next, types_base: *types_next, contrib };
        *info_next = align16(*info_next + contrib[dwo::S_INFO].1);
        *types_next = align16(*types_next + contrib[dwo::S_TYPES].1);
        domains.push(d);
        work.push(SplitWork { domain: d, skel });
    };
    for (i, s) in plan.skeletons.iter().enumerate() {
        match &s.lookup {
            Lookup::Dwp(row) => {
                let p = plan.package.as_ref().unwrap();
                let fi = *pkg_file.get_or_insert_with(|| {
                    let len = pkg_str_len.unwrap_or(0);
                    files.push(SplitFile::new(p.path.clone(), p.stamp, true, str_next, len));
                    str_next = align16(str_next + len.max(1));
                    (files.len() - 1) as u32
                });
                stats.from_dwp += 1;
                add_domain(fi, s.info.offset, s.info.dwo_id, p.cus[*row].contrib, Some(s.info), &mut info_next, &mut types_next);
            }
            Lookup::Missing(tried) => {
                stats.missing += 1;
                let t: Vec<String> = tried.iter().map(|p| p.display().to_string()).collect();
                stats.example(format!("{}: not found (tried {})", s.dwo_name, t.join(", ")));
            }
            Lookup::Dwo(p) => match results[i].lock().unwrap().take() {
                Some(Ok((path, st, c, slen))) => {
                    files.push(SplitFile::new(path, st, false, str_next, slen));
                    str_next = align16(str_next + slen.max(1));
                    stats.from_dwo += 1;
                    add_domain((files.len() - 1) as u32, s.info.offset, s.info.dwo_id, c, Some(s.info), &mut info_next, &mut types_next);
                }
                Some(Err((kind, why))) => {
                    if kind == 1 {
                        stats.mismatched += 1;
                    } else {
                        stats.unreadable += 1;
                    }
                    stats.example(format!("{} ({}): {why}", s.dwo_name, p.display()));
                }
                None => {}
            },
        }
    }
    // Type units of the package, if it was used.
    if let (Some(fi), Some(p)) = (pkg_file, plan.package.as_ref()) {
        for r in &p.tus {
            add_domain(fi, NO_SKELETON, r.signature, r.contrib, None, &mut info_next, &mut types_next);
        }
    }
    stats.info_bytes = domains.iter().map(|d| d.info_len() + d.types_len()).sum();
    stats.ms = t0.elapsed().as_millis();
    (SplitMap::new(files, domains, main_info, main_types, main_str), work)
}

/// Builds the index of `elf` (with the split files of `plan`) into `out`, which must be
/// an empty file opened for reading and writing. Spill files (when the records exceed
/// `budget` bytes) go to `spill_dir`, unlinked as soon as they are created.
pub fn build(elf: &ElfFile, plan: &Plan, out: &File, spill_dir: &Path, budget: usize) -> Result<Built, String> {
    let t0 = Instant::now();
    let io = |e: std::io::Error| format!("writing the index: {e}");
    let secs = dwarf_sections(elf);
    let mut st = BuildStats::default();
    let pools = Pools {
        units: Pool::default(),
        ranges: Pool::default(),
        ents: Pool::default(),
        inls: Pool::default(),
        code_addr: Pool::default(),
        code_die: Pool::default(),
        sigs: Pool::default(),
        seqs: Pool::default(),
        syms: Pool::default(),
        names: Pool::default(),
        tmpls: Pool::default(),
        origins: Pool::default(),
        spill: Spill::new(spill_dir.to_path_buf(), budget),
    };
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let dies = AtomicU64::new(0);
    let unit_errors = AtomicU64::new(0);

    // 2. The binary's own units.
    let mut work: Vec<(bool, usize)> = Vec::new();
    for (name, in_types) in [(".debug_info", false), (".debug_types", true)] {
        for off in unit_offsets(elf.sec(name)) {
            work.push((in_types, off));
        }
    }
    let nthreads = threads_for(work.len().max(plan.skeletons.len() * 8));
    st.threads = nthreads;
    par_for(
        work.len(),
        nthreads,
        || (Scratch::new(), Local::new(), Batch::default()),
        |(sc, local, b), i| {
            let (in_types, off) = work[i];
            let sec = if in_types { elf.sec(".debug_types") } else { secs.info };
            b.clear();
            match scan_main(secs, sec, in_types, off, sc, b) {
                Ok(()) => {
                    dies.fetch_add(b.dies, AO::Relaxed);
                    local.take(b, &pools);
                }
                Err(e) => {
                    unit_errors.fetch_add(1, AO::Relaxed);
                    let mut er = errors.lock().unwrap();
                    if er.len() < 8 {
                        er.push(format!("unit at {off:#x}: {e:?}"));
                    }
                }
            }
        },
        |(_, mut local, _)| local.flush(&pools),
    );

    // 3. Split units.
    let exec: Vec<(u64, u64)> = elf.phdrs.iter().filter(|p| p.p_type == 1 && p.p_flags & 1 != 0).map(|p| (p.p_vaddr, p.p_vaddr.saturating_add(p.p_memsz))).collect();
    let (map, split_work) = if plan.skeletons.is_empty() { (SplitMap::default(), Vec::new()) } else { open_split(elf, plan, nthreads, &mut st.split) };
    let t_split = Instant::now();
    let dropped = Mutex::new((0u64, 0u64));
    let pkg: Option<Arc<ElfFile>> = map.files.iter().find(|f| f.is_dwp).and_then(|f| f.load_once());
    par_for(
        split_work.len(),
        nthreads,
        || (Scratch::new(), Local::new(), Batch::default(), Vec::<String>::new(), (0u64, 0u64)),
        |(sc, local, b, errs, drop), i| {
            let w = &split_work[i];
            let file = &map.files[w.domain.file as usize];
            let f = if file.is_dwp { pkg.clone() } else { ElfFile::load(&file.path).ok().map(Arc::new) };
            let Some(f) = f else {
                if errs.len() < 8 {
                    errs.push(format!("{}: unreadable", file.path.display()));
                }
                return;
            };
            b.clear();
            let d = scan_domain(elf, &f, w, &exec, file.str_base, sc, b, errs);
            drop.0 += d.0;
            drop.1 += d.1;
            dies.fetch_add(b.dies, AO::Relaxed);
            local.take(b, &pools);
        },
        |(_, mut local, _, errs, drop)| {
            local.flush(&pools);
            let mut er = errors.lock().unwrap();
            for e in errs {
                if er.len() < 8 {
                    er.push(e);
                }
            }
            let mut d = dropped.lock().unwrap();
            d.0 += drop.0;
            d.1 += drop.1;
        },
    );
    drop(pkg);
    if !split_work.is_empty() {
        st.split.ms += t_split.elapsed().as_millis();
        let d = *dropped.lock().unwrap();
        st.split.dropped_code = d.0;
        st.split.dropped_entities = d.1;
    }
    st.ms_scan = t0.elapsed().as_millis();

    // 4. .debug_aranges, ELF symbols, line sequences.
    let ar = elf.sec(".debug_aranges");
    let mut c = ldb_symbols::aranges::arange_start();
    let mut aranges = Vec::new();
    for _ in 0..50_000_000usize {
        match ldb_symbols::aranges::next_arange(ar, c) {
            Ok(Some((r, n))) => {
                aranges.push(r);
                c = n;
            }
            _ => break,
        }
    }
    pools.ranges.add(&mut aranges, &pools.spill);
    let mut syms = Vec::new();
    if let Ok(e) = ldb_elf::Elf::parse(elf.data()) {
        for (t, dynamic) in [(e.symtab(), false), (e.dynsym(), true)] {
            let Ok(Some(t)) = t else { continue };
            let mut buf = vec![ElfSymbol { sym_type: 0, bind: 0, other: 0, flags: 0, shndx: 0, address: 0, size: 0, name: NO_NAME, index: 0 }; 1024];
            let mut i = 0;
            while i < t.count() {
                match ldb_symbols::elfsym::elf_symbols_fill(t, i, dynamic, &mut buf) {
                    Ok((n, nx)) if nx > i => {
                        syms.extend_from_slice(&buf[..n]);
                        i = nx;
                    }
                    _ => break,
                }
            }
        }
    }
    pools.syms.add(&mut syms, &pools.spill);
    // Line programs named by units (split units carry their skeleton's).
    let line = elf.sec(".debug_line");
    let line_str = elf.sec(".debug_line_str");
    let dstr = elf.sec(".debug_str");
    let mut progs: Vec<u64> = Vec::new();
    {
        let runs = pools.units.take();
        let mut want = |u: &UnitInfo| {
            if u.flags & UF_HAS_STMT_LIST != 0 && u.flags & UF_TYPE_UNIT == 0 {
                progs.push(u.stmt_list);
            }
        };
        for r in &runs {
            match r {
                Run::Mem(v) => v.iter().for_each(&mut want),
                Run::Disk(m) => m.chunks_exact(UNIT_SIZE).filter_map(|ch| decode_unit(ch).ok()).for_each(|u| want(&u)),
            }
        }
        *pools.units.runs.lock().unwrap() = runs;
    }
    progs.sort_unstable();
    progs.dedup();
    par_for(
        progs.len(),
        threads_for(progs.len()),
        Vec::<LineSeq>::new,
        |out, i| {
            let Ok(p) = LineProgram::parse(line, progs[i] as usize, line_str, dstr) else { return };
            let mut c = ldb_symbols::lines::seq_start(p);
            while let Ok(Some((sq, n))) = ldb_symbols::lines::next_seq(p, c) {
                out.push(sq);
                c = n;
            }
        },
        |mut out| pools.seqs.add(&mut out, &pools.spill),
    );

    // 5. Fixed tables, merged in parallel into their places.
    let mut pos = HEADER_SIZE as u64;
    let mut place = |count: usize, size: usize| {
        let at = align(pos);
        pos = at + (count * size) as u64;
        at
    };
    let p_units = place(pools.units.count(), UNIT_SIZE);
    let p_ranges = place(pools.ranges.count(), UNIT_RANGE_SIZE);
    let p_ents = place(pools.ents.count(), ENTITY_SIZE);
    let p_inls = place(pools.inls.count(), INLINE_SIZE);
    let p_addr = place(pools.code_addr.count(), CODE_RANGE_SIZE);
    let p_die = place(pools.code_die.count(), CODE_RANGE_SIZE);
    let p_seqs = place(pools.seqs.count(), LINE_SEQ_SIZE);
    let p_syms = place(pools.syms.count(), ELF_SYMBOL_SIZE);
    let p_sigs = place(pools.sigs.count(), TYPE_SIG_SIZE);
    out.set_len(pos).map_err(io)?;
    let unit_stats = Mutex::new((0u64, 0u64, 0u64));
    let results: Vec<std::io::Result<TableEntry>> = std::thread::scope(|s| {
        let hs = vec![
            s.spawn(|| {
                merge_into(cache::T_UNITS, pools.units.take(), out, p_units, |u: &UnitInfo| {
                    let mut x = unit_stats.lock().unwrap();
                    x.0 += 1;
                    x.1 += (u.flags & UF_NEEDS_DWO != 0) as u64;
                    x.2 += (u.flags & UF_TYPE_UNIT != 0) as u64;
                })
            }),
            s.spawn(|| merge_into(cache::T_UNIT_RANGES, pools.ranges.take(), out, p_ranges, |_| {})),
            s.spawn(|| merge_into(cache::T_ENTITIES, pools.ents.take(), out, p_ents, |_| {})),
            s.spawn(|| merge_into(cache::T_INLINES, pools.inls.take(), out, p_inls, |_| {})),
            s.spawn(|| merge_into(cache::T_CODE_ADDR, pools.code_addr.take(), out, p_addr, |_| {})),
            s.spawn(|| merge_into(cache::T_CODE_DIE, pools.code_die.take(), out, p_die, |_| {})),
            s.spawn(|| merge_into(cache::T_SEQS, pools.seqs.take(), out, p_seqs, |_| {})),
            s.spawn(|| merge_into(cache::T_SYMS, pools.syms.take(), out, p_syms, |_| {})),
            s.spawn(|| merge_into(cache::T_SIGS, pools.sigs.take(), out, p_sigs, |_| {})),
        ];
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(std::io::Error::other("merge thread panicked")))).collect()
    });
    let mut tables: Vec<TableEntry> = Vec::new();
    for r in results {
        tables.push(r.map_err(io)?);
    }
    let (nunits, nskel, ntypes) = *unit_stats.lock().unwrap();
    st.units = nunits;
    st.skeleton_units = nskel;
    st.type_units = ntypes;
    let get = |id: u32| *tables.iter().find(|t| t.id == id).unwrap();
    st.entities = (get(cache::T_ENTITIES).len / ENTITY_SIZE as u64) as usize;
    st.inlines = (get(cache::T_INLINES).len / INLINE_SIZE as u64) as usize;
    st.code_ranges = (get(cache::T_CODE_ADDR).len / CODE_RANGE_SIZE as u64) as usize;
    st.elf_symbols = (get(cache::T_SYMS).len / ELF_SYMBOL_SIZE as u64) as usize;
    st.line_seqs = (get(cache::T_SEQS).len / LINE_SEQ_SIZE as u64) as usize;

    // 6. Derived tables, from the written ones.
    let view = ldb_sys::Mmap::map(out).map_err(|e| format!("mapping the index: {e}"))?;
    let slice = |t: TableEntry| &view[t.offset as usize..(t.offset + t.len) as usize];
    let t_ents = slice(get(cache::T_ENTITIES));
    let t_sigs = slice(get(cache::T_SIGS));
    let t_inls = slice(get(cache::T_INLINES));
    let t_syms = slice(get(cache::T_SYMS));
    let tabs = Tables { entities: t_ents, sigs: t_sigs };
    let nents = st.entities;
    let chunk = 4096usize;
    par_for(
        nents.div_ceil(chunk),
        threads_for(nents / 32 + 1),
        || (Names::new(elf, &map), Vec::<NameEntry>::new(), Vec::<Tmpl>::new()),
        |(names, out, tm), c| {
            for i in c * chunk..((c + 1) * chunk).min(nents) {
                let Ok(e) = entity_at(t_ents, i) else { continue };
                if let Some(h) = entity_hashes_with(tabs, e, &mut |n| names.hash(n)) {
                    push_name(out, h, i);
                }
                if e.class == CLASS_FUNCTION && e.flags & (EF_HAS_PC | EF_HAS_RANGES) != 0 {
                    if let Ok(named) = naming_entity(tabs, e) {
                        if !named.name.is_none() {
                            if let Some(Some(h)) = names.with(named.name, |b| strip_template(b).map(component_hash)) {
                                tm.push(Tmpl { hash: h, idx: i as u32 });
                            }
                        }
                    }
                }
            }
            if out.len() > 1 << 20 {
                pools.names.add(out, &pools.spill);
            }
        },
        |(_, mut out, mut tm)| {
            pools.names.add(&mut out, &pools.spill);
            pools.tmpls.add(&mut tm, &pools.spill);
        },
    );
    {
        let ns = name_sections(elf);
        let mut out = Vec::with_capacity(st.elf_symbols);
        for i in 0..st.elf_symbols {
            if let Ok(s) = elf_symbol_at(t_syms, i) {
                if let Ok(h) = symbol_hash(ns, s) {
                    out.push(NameEntry { flags: NF_LINKAGE, target_kind: TARGET_ELF_SYMBOL, hash: h, target: i as u64 });
                }
            }
        }
        pools.names.add(&mut out, &pools.spill);
    }
    let ninls = st.inlines;
    par_for(
        ninls.div_ceil(chunk),
        threads_for(ninls / 32 + 1),
        Vec::<Origin>::new,
        |out, c| {
            for i in c * chunk..((c + 1) * chunk).min(ninls) {
                let Ok(x) = inline_at(t_inls, i) else { continue };
                if x.origin_kind == REF_UNIT || x.origin_kind == REF_INFO {
                    out.push(Origin { origin: x.origin, src: if x.origin_kind == REF_INFO { SRC_INFO } else { x.src }, idx: i as u32 });
                }
            }
        },
        |mut out| pools.origins.add(&mut out, &pools.spill),
    );
    drop(view);
    let mut pos = align(pos);
    let e = merge_into(cache::T_NAMES, pools.names.take(), out, pos, |_| {}).map_err(io)?;
    st.names = (e.len / NAME_SIZE as u64) as usize;
    pos = align(e.offset + e.len);
    tables.push(e);
    let e = merge_into(cache::T_TEMPLATES, pools.tmpls.take(), out, pos, |_| {}).map_err(io)?;
    pos = align(e.offset + e.len);
    tables.push(e);
    let e = merge_into(cache::T_INLINE_ORIGIN, pools.origins.take(), out, pos, |_| {}).map_err(io)?;
    pos = align(e.offset + e.len);
    tables.push(e);

    // Split map: domains, files, file paths; statistics.
    let mut strings: Vec<u8> = Vec::new();
    let mut fbytes: Vec<u8> = Vec::new();
    for f in &map.files {
        let p = f.path.as_os_str().as_encoded_bytes();
        let mut r = [0u8; cache::FILE_SIZE];
        r[0..8].copy_from_slice(&(strings.len() as u64).to_le_bytes());
        r[8..12].copy_from_slice(&(p.len() as u32).to_le_bytes());
        r[12] = f.is_dwp as u8;
        r[16..24].copy_from_slice(&f.stamp.size.to_le_bytes());
        r[24..32].copy_from_slice(&f.stamp.mtime_ns.to_le_bytes());
        r[32..40].copy_from_slice(&f.stamp.ino.to_le_bytes());
        r[40..48].copy_from_slice(&f.str_base.to_le_bytes());
        r[48..56].copy_from_slice(&f.str_len.to_le_bytes());
        strings.extend_from_slice(p);
        fbytes.extend_from_slice(&r);
    }
    let mut dbytes: Vec<u8> = Vec::new();
    for d in &map.domains {
        dbytes.extend_from_slice(&encode_domain(d));
    }
    st.unit_errors = unit_errors.load(AO::Relaxed);
    st.dies = dies.load(AO::Relaxed);
    st.first_errors = errors.lock().unwrap().iter().take(4).cloned().collect();
    st.peak_record_bytes = pools.spill.peak.load(AO::Relaxed);
    st.spilled_runs = pools.spill.runs_spilled.load(AO::Relaxed);
    st.spilled_bytes = pools.spill.bytes_spilled.load(AO::Relaxed);
    st.ms_total = t0.elapsed().as_millis();
    let stats_json = stats_to_json(&st).to_string().into_bytes();
    for (id, bytes) in [(cache::T_DOMAINS, &dbytes), (cache::T_FILES, &fbytes), (cache::T_STRINGS, &strings), (cache::T_STATS, &stats_json)] {
        out.write_all_at(bytes, pos).map_err(io)?;
        tables.push(TableEntry { id, record_size: cache::record_size(id) as u32, offset: pos, len: bytes.len() as u64, checksum: cache::table_hash(bytes) });
        pos = align(pos + bytes.len() as u64);
    }
    out.set_len(pos).map_err(io)?;
    tables.sort_by_key(|t| t.id);
    let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let h = Header { file_size: pos, build_id: elf.build_id.clone().unwrap_or_default(), digest: plan.digest, created, tables };
    out.write_all_at(&h.encode(), 0).map_err(io)?;
    Ok(Built { map, stats: st })
}

pub fn encode_domain(d: &Domain) -> [u8; cache::DOMAIN_SIZE] {
    let mut r = [0u8; cache::DOMAIN_SIZE];
    r[0..4].copy_from_slice(&d.file.to_le_bytes());
    r[8..16].copy_from_slice(&d.skeleton.to_le_bytes());
    r[16..24].copy_from_slice(&d.dwo_id.to_le_bytes());
    r[24..32].copy_from_slice(&d.info_base.to_le_bytes());
    r[32..40].copy_from_slice(&d.types_base.to_le_bytes());
    for (k, (o, n)) in d.contrib.iter().enumerate() {
        r[40 + 16 * k..48 + 16 * k].copy_from_slice(&o.to_le_bytes());
        r[48 + 16 * k..56 + 16 * k].copy_from_slice(&n.to_le_bytes());
    }
    r
}

pub fn decode_domain(b: &[u8]) -> Option<Domain> {
    let g = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
    let mut contrib = [(0u64, 0u64); dwo::NSECT];
    for (k, c) in contrib.iter_mut().enumerate() {
        *c = (g(40 + 16 * k)?, g(48 + 16 * k)?);
    }
    Some(Domain { file: u32::from_le_bytes(b.get(0..4)?.try_into().ok()?), skeleton: g(8)?, dwo_id: g(16)?, info_base: g(24)?, types_base: g(32)?, contrib })
}

/// Reads the split files table.
pub fn decode_files(t: &[u8], strings: &[u8]) -> Option<Vec<SplitFile>> {
    let mut v = Vec::new();
    for r in t.chunks_exact(cache::FILE_SIZE) {
        let g = |o: usize| u64::from_le_bytes(r[o..o + 8].try_into().unwrap());
        let off = usize::try_from(g(0)).ok()?;
        let len = u32::from_le_bytes(r[8..12].try_into().unwrap()) as usize;
        let p = strings.get(off..off.checked_add(len)?)?;
        let path = PathBuf::from(std::str::from_utf8(p).ok()?);
        let stamp = Stamp { size: g(16), mtime_ns: g(24) as i64, ino: g(32) };
        v.push(SplitFile::new(path, stamp, r[12] != 0, g(40), g(48)));
    }
    Some(v)
}

pub fn stats_to_json(s: &BuildStats) -> crate::json::Json {
    use crate::json::Json;
    let sp = &s.split;
    Json::obj()
        .with("units", s.units)
        .with("unit_errors", s.unit_errors)
        .with("skeleton_units", s.skeleton_units)
        .with("type_units", s.type_units)
        .with("dies", s.dies)
        .with("entities", s.entities as u64)
        .with("inlines", s.inlines as u64)
        .with("code_ranges", s.code_ranges as u64)
        .with("elf_symbols", s.elf_symbols as u64)
        .with("line_seqs", s.line_seqs as u64)
        .with("names", s.names as u64)
        .with("threads", s.threads as u64)
        .with("ms_scan", s.ms_scan as u64)
        .with("ms_total", s.ms_total as u64)
        .with("first_errors", s.first_errors.clone())
        .with("peak_record_bytes", s.peak_record_bytes as u64)
        .with("spilled_runs", s.spilled_runs)
        .with("spilled_bytes", s.spilled_bytes)
        .with(
            "split",
            Json::obj()
                .with("skeletons", sp.skeletons)
                .with("from_dwo", sp.from_dwo)
                .with("from_dwp", sp.from_dwp)
                .with("missing", sp.missing)
                .with("mismatched", sp.mismatched)
                .with("unreadable", sp.unreadable)
                .with("examples", sp.examples.clone())
                .with("info_bytes", sp.info_bytes)
                .with("dropped_code", sp.dropped_code)
                .with("dropped_entities", sp.dropped_entities)
                .with("ms", sp.ms as u64),
        )
}

pub fn stats_from_json(j: &crate::json::Json) -> BuildStats {
    use crate::json::Json;
    let u = |j: &Json, k: &str| j.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let strs = |j: &Json, k: &str| -> Vec<String> { j.get(k).and_then(|v| v.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
    let sp = j.get("split").cloned().unwrap_or(Json::Null);
    BuildStats {
        units: u(j, "units"),
        unit_errors: u(j, "unit_errors"),
        skeleton_units: u(j, "skeleton_units"),
        type_units: u(j, "type_units"),
        dies: u(j, "dies"),
        entities: u(j, "entities") as usize,
        inlines: u(j, "inlines") as usize,
        code_ranges: u(j, "code_ranges") as usize,
        elf_symbols: u(j, "elf_symbols") as usize,
        line_seqs: u(j, "line_seqs") as usize,
        names: u(j, "names") as usize,
        threads: u(j, "threads") as usize,
        ms_scan: u(j, "ms_scan") as u128,
        ms_total: u(j, "ms_total") as u128,
        first_errors: strs(j, "first_errors"),
        peak_record_bytes: u(j, "peak_record_bytes") as usize,
        spilled_runs: u(j, "spilled_runs"),
        spilled_bytes: u(j, "spilled_bytes"),
        split: SplitStats {
            skeletons: u(&sp, "skeletons"),
            from_dwo: u(&sp, "from_dwo"),
            from_dwp: u(&sp, "from_dwp"),
            missing: u(&sp, "missing"),
            mismatched: u(&sp, "mismatched"),
            unreadable: u(&sp, "unreadable"),
            examples: strs(&sp, "examples"),
            info_bytes: u(&sp, "info_bytes"),
            dropped_code: u(&sp, "dropped_code"),
            dropped_entities: u(&sp, "dropped_entities"),
            ms: u(&sp, "ms") as u128,
        },
    }
}
