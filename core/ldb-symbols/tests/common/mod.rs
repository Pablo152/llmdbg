//! Shared test code: loading an ELF file's sections, and the reference
//! single-threaded driver that indexes a whole binary (every unit -> records
//! -> sort -> encoded tables) the way the shell will, in parallel, later.

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::unit::{next_unit_offset, type_unit_header_at, unit_header_at};
use ldb_dwarf::{Abbrevs, Sections, Unit};
use ldb_elf::Elf;
use ldb_line::LineProgram;
use ldb_symbols::attrs::Resolver;
use ldb_symbols::codec::*;
use ldb_symbols::hash::{entity_hashes, symbol_hash, Tables};
use ldb_symbols::lookup::*;
use ldb_symbols::scan::{self, Frame, ROOT_FRAME};
use ldb_symbols::*;

/// The sections of one ELF file.
pub struct Bin {
    pub data: Vec<u8>,
    pub map: HashMap<String, (usize, usize)>,
}

impl Bin {
    pub fn load(path: &std::path::Path) -> Option<Bin> {
        Bin::from_bytes(std::fs::read(path).ok()?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Option<Bin> {
        let mut map = HashMap::new();
        {
            let elf = Elf::parse(&data).ok()?;
            for i in 0..elf.section_count() {
                let sh = elf.section(i).ok()?;
                let Ok(n) = elf.section_name(&sh) else { continue };
                let name = String::from_utf8_lossy(n).into_owned();
                if sh.sh_type == 8 || sh.is_compressed() {
                    continue; // NOBITS, or compressed (not used by these tests)
                }
                map.entry(name).or_insert((sh.sh_offset as usize, sh.sh_size as usize));
            }
        }
        Some(Bin { data, map })
    }

    pub fn sec(&self, name: &str) -> &[u8] {
        match self.map.get(name) {
            Some(&(o, n)) if o.checked_add(n).is_some_and(|e| e <= self.data.len()) => &self.data[o..o + n],
            _ => &[],
        }
    }

    pub fn sections(&self) -> Sections<'_> {
        Sections {
            info: self.sec(".debug_info"),
            abbrev: self.sec(".debug_abbrev"),
            str: self.sec(".debug_str"),
            line_str: self.sec(".debug_line_str"),
            str_offsets: self.sec(".debug_str_offsets"),
            addr: self.sec(".debug_addr"),
            rnglists: self.sec(".debug_rnglists"),
            ranges: self.sec(".debug_ranges"),
            loclists: self.sec(".debug_loclists"),
            loc: self.sec(".debug_loc"),
            sup_str: &[],
        }
    }

    pub fn name_sections(&self) -> NameSections<'_> {
        NameSections {
            info: self.sec(".debug_info"),
            types: self.sec(".debug_types"),
            str: self.sec(".debug_str"),
            line_str: self.sec(".debug_line_str"),
            sup_str: &[],
            strtab: self.sec(".strtab"),
            dynstr: self.sec(".dynstr"),
        }
    }
}

/// Upper bound on records per unit in tests (a hang would exceed it).
pub const RECORD_CAP: usize = 50_000_000;
/// Batch buffer and frame stack sizes of the reference driver.
pub const BATCH: usize = 4096;
pub const STACK: usize = 256;
/// Largest abbreviation index kept per unit.
pub const SLOT_CAP: usize = 1 << 16;

/// Statistics of a scan.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub units: u64,
    pub unit_errors: u64,
    pub dies: u64,
    pub records: u64,
}

/// Reusable per-thread buffers of the driver: abbreviation slots, frame
/// stack, record batch.
pub struct Scratch {
    pub slots: Vec<usize>,
    pub stack: Vec<Frame>,
    pub batch: Vec<Record>,
}

impl Scratch {
    pub fn new() -> Scratch {
        Scratch {
            slots: Vec::new(),
            stack: vec![ROOT_FRAME; STACK],
            batch: vec![EMPTY_RECORD; BATCH],
        }
    }
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch::new()
    }
}

/// Scans the unit at `off` of `sec` (`.debug_info`, or `.debug_types` when
/// `in_types`), passing every record to `sink`. Returns the offset of the
/// next unit (if the header could be read) and the scan result.
pub fn scan_unit(
    secs: Sections<'_>,
    sec: &[u8],
    in_types: bool,
    off: usize,
    scratch: &mut Scratch,
    stats: &mut Stats,
    sink: &mut dyn FnMut(Record),
) -> (Option<usize>, Result<(), Error>) {
    let next = next_unit_offset(sec, off).ok();
    let h = if in_types { type_unit_header_at(sec, off) } else { unit_header_at(sec, off) };
    let h = match h {
        Ok(h) => h,
        Err(e) => return (next, Err(Error::Dwarf(e))),
    };
    stats.units += 1;
    let r = scan_unit_body(secs, sec, in_types, h, scratch, stats, sink);
    if r.is_err() {
        stats.unit_errors += 1;
    }
    (Some(h.end), r)
}

fn scan_unit_body(
    secs: Sections<'_>,
    sec: &[u8],
    in_types: bool,
    h: ldb_dwarf::UnitHeader,
    scratch: &mut Scratch,
    stats: &mut Stats,
    sink: &mut dyn FnMut(Record),
) -> Result<(), Error> {
    let ab = ldb_dwarf::to_usize(h.abbrev_offset)?;
    let info = scan_table(secs.abbrev, ab)?;
    let n = (info.max_code as usize).saturating_add(1).min(SLOT_CAP);
    scratch.slots.clear();
    scratch.slots.resize(n, 0);
    let complete = index_table(secs.abbrev, ab, &mut scratch.slots)?;
    let abbrevs = Abbrevs::indexed(secs.abbrev, ab, &scratch.slots, complete);
    let unit = Unit::new(sec, h, abbrevs)?;
    let bases = unit.bases(secs.addr)?;
    let r = Resolver {
        unit,
        secs,
        bases,
        src: if in_types { SRC_TYPES } else { SRC_INFO },
    };
    let mut st = scan::start();
    let mut total = 0usize;
    loop {
        let f = scan::fill(r, st, &mut scratch.stack, &mut scratch.batch)?;
        for rec in &scratch.batch[..f.count] {
            sink(*rec);
        }
        total += f.count;
        stats.records += f.count as u64;
        assert!(total < RECORD_CAP, "scan did not stop");
        st = f.state;
        if f.finished {
            stats.dies += st.dies;
            return Ok(());
        }
    }
}

/// Every unit of `.debug_info` and `.debug_types`, in order.
pub fn scan_all(bin: &Bin, stats: &mut Stats, errors: &mut Vec<(u64, Error)>, sink: &mut dyn FnMut(Record)) {
    let secs = bin.sections();
    let mut scratch = Scratch::new();
    for (name, in_types) in [(".debug_info", false), (".debug_types", true)] {
        let sec = bin.sec(name);
        let mut off = 0usize;
        let mut turns = 0usize;
        while off < sec.len() {
            turns += 1;
            assert!(turns < RECORD_CAP);
            let (next, r) = scan_unit(secs, sec, in_types, off, &mut scratch, stats, sink);
            if let Err(e) = r {
                errors.push((off as u64, e));
            }
            match next {
                Some(n) if n > off => off = n,
                _ => break,
            }
        }
    }
}

/// The index of one binary, as records and as sorted encoded tables.
#[derive(Default)]
pub struct Index {
    pub units: Vec<UnitInfo>,
    pub unit_ranges: Vec<UnitRange>,
    pub entities: Vec<Entity>,
    pub inlines: Vec<Inline>,
    pub code: Vec<CodeRange>,
    pub sigs: Vec<TypeSig>,
    pub syms: Vec<ElfSymbol>,
    pub seqs: Vec<LineSeq>,
    pub names: Vec<NameEntry>,
    pub errors: Vec<(u64, Error)>,
    pub stats: Stats,
    pub t_code_addr: Vec<u8>,
    pub t_code_die: Vec<u8>,
    pub t_entities: Vec<u8>,
    pub t_inlines: Vec<u8>,
    pub t_unit_ranges: Vec<u8>,
    pub t_seqs: Vec<u8>,
    pub t_syms: Vec<u8>,
    pub t_names: Vec<u8>,
    pub t_sigs: Vec<u8>,
}

pub fn encode_table<T: Copy>(v: &[T], size: usize, enc: fn(T, &mut [u8]) -> Result<usize, Error>) -> Vec<u8> {
    let mut out = vec![0u8; v.len() * size];
    for (i, x) in v.iter().enumerate() {
        let n = enc(*x, &mut out[i * size..(i + 1) * size]).unwrap();
        assert_eq!(n, size);
    }
    out
}

fn ord(c: i8) -> std::cmp::Ordering {
    c.cmp(&0)
}

/// Indexes the whole binary with the pure core, single-threaded.
pub fn build_index(bin: &Bin) -> Index {
    let mut ix = Index::default();
    {
        let mut stats = Stats::default();
        let mut errors = Vec::new();
        let ixr = &mut ix;
        let mut sink = |r: Record| match r {
            Record::Unit(x) => ixr.units.push(x),
            Record::UnitRange(x) => ixr.unit_ranges.push(x),
            Record::Entity(x) => ixr.entities.push(x),
            Record::Inline(x) => ixr.inlines.push(x),
            Record::CodeRange(x) => ixr.code.push(x),
            Record::TypeSig(x) => ixr.sigs.push(x),
            _ => panic!("unexpected record kind from a unit scan"),
        };
        scan_all(bin, &mut stats, &mut errors, &mut sink);
        ix.stats = stats;
        ix.errors = errors;
    }
    // .debug_aranges
    let ar = bin.sec(".debug_aranges");
    let mut c = ldb_symbols::aranges::arange_start();
    let mut turns = 0;
    loop {
        turns += 1;
        assert!(turns < RECORD_CAP);
        match ldb_symbols::aranges::next_arange(ar, c) {
            Ok(Some((r, n))) => {
                ix.unit_ranges.push(r);
                c = n;
            }
            Ok(None) => break,
            Err(e) => {
                ix.errors.push((u64::MAX, e));
                break;
            }
        }
    }
    index_symbols(bin, &mut ix);
    index_lines(bin, &mut ix);
    sort_and_encode(bin, &mut ix);
    ix
}

pub fn index_symbols(bin: &Bin, ix: &mut Index) {
    let Ok(elf) = Elf::parse(&bin.data) else { return };
    for (t, dynamic) in [(elf.symtab(), false), (elf.dynsym(), true)] {
        let Ok(Some(t)) = t else { continue };
        let mut buf = vec![
            ElfSymbol {
                sym_type: 0,
                bind: 0,
                other: 0,
                flags: 0,
                shndx: 0,
                address: 0,
                size: 0,
                name: NO_NAME,
                index: 0
            };
            1024
        ];
        let mut i = 0;
        while i < t.count() {
            let (n, next) = ldb_symbols::elfsym::elf_symbols_fill(t, i, dynamic, &mut buf).unwrap();
            ix.syms.extend_from_slice(&buf[..n]);
            assert!(next > i);
            i = next;
        }
    }
}

pub fn index_lines(bin: &Bin, ix: &mut Index) {
    let line = bin.sec(".debug_line");
    let mut offs: Vec<u64> = ix
        .units
        .iter()
        .filter(|u| u.flags & UF_HAS_STMT_LIST != 0 && u.flags & UF_TYPE_UNIT == 0)
        .map(|u| u.stmt_list)
        .collect();
    offs.sort();
    offs.dedup();
    for off in offs {
        let Ok(p) = LineProgram::parse(line, off as usize, bin.sec(".debug_line_str"), bin.sec(".debug_str")) else {
            continue;
        };
        let mut c = ldb_symbols::lines::seq_start(p);
        let mut turns = 0;
        while let Ok(Some((s, n))) = ldb_symbols::lines::next_seq(p, c) {
            turns += 1;
            assert!(turns < RECORD_CAP);
            ix.seqs.push(s);
            c = n;
        }
    }
}

pub fn sort_and_encode(bin: &Bin, ix: &mut Index) {
    ix.entities.sort_by(|a, b| ord(cmp_entity(*a, *b)));
    ix.inlines.sort_by(|a, b| ord(cmp_inline(*a, *b)));
    ix.unit_ranges.sort_by(|a, b| ord(cmp_unit_range(*a, *b)));
    ix.seqs.sort_by(|a, b| ord(cmp_line_seq(*a, *b)));
    ix.syms.sort_by(|a, b| ord(cmp_elf_symbol(*a, *b)));
    ix.t_entities = encode_table(&ix.entities, ENTITY_SIZE, encode_entity);
    ix.t_inlines = encode_table(&ix.inlines, INLINE_SIZE, encode_inline);
    ix.t_unit_ranges = encode_table(&ix.unit_ranges, UNIT_RANGE_SIZE, encode_unit_range);
    ix.t_seqs = encode_table(&ix.seqs, LINE_SEQ_SIZE, encode_line_seq);
    ix.t_syms = encode_table(&ix.syms, ELF_SYMBOL_SIZE, encode_elf_symbol);
    ix.sigs.sort_by(|a, b| ord(cmp_type_sig(*a, *b)));
    ix.t_sigs = encode_table(&ix.sigs, TYPE_SIG_SIZE, encode_type_sig);
    let mut by_die = ix.code.clone();
    by_die.sort_by(|a, b| ord(cmp_code_by_die(*a, *b)));
    ix.t_code_die = encode_table(&by_die, CODE_RANGE_SIZE, encode_code_range);
    ix.code.sort_by(|a, b| ord(cmp_code_by_address(*a, *b)));
    ix.t_code_addr = encode_table(&ix.code, CODE_RANGE_SIZE, encode_code_range);
    // Names.
    let ns = bin.name_sections();
    let mut names = Vec::new();
    for (i, e) in ix.entities.iter().enumerate() {
        let h = entity_hashes(ix.tables(), ns, *e).unwrap();
        let ent = |hash, flags| NameEntry {
            flags,
            target_kind: TARGET_ENTITY,
            hash,
            target: i as u64,
        };
        if h.has_name {
            if h.full == h.last {
                names.push(ent(h.full, NF_FULL | NF_LAST));
            } else {
                names.push(ent(h.full, NF_FULL));
                names.push(ent(h.last, NF_LAST));
            }
        }
        if h.has_linkage {
            names.push(ent(h.linkage, NF_LINKAGE));
        }
    }
    for (i, s) in ix.syms.iter().enumerate() {
        names.push(NameEntry {
            flags: NF_LINKAGE,
            target_kind: TARGET_ELF_SYMBOL,
            hash: symbol_hash(ns, *s).unwrap(),
            target: i as u64,
        });
    }
    names.sort_by(|a, b| ord(cmp_name(*a, *b)));
    ix.t_names = encode_table(&names, NAME_SIZE, encode_name);
    ix.names = names;
    for (t, o) in [
        (&ix.t_entities, lookup::ORDER_ENTITY),
        (&ix.t_inlines, lookup::ORDER_INLINE),
        (&ix.t_unit_ranges, lookup::ORDER_UNIT_RANGE),
        (&ix.t_seqs, lookup::ORDER_LINE_SEQ),
        (&ix.t_syms, lookup::ORDER_ELF_SYMBOL),
        (&ix.t_code_die, lookup::ORDER_CODE_BY_DIE),
        (&ix.t_code_addr, lookup::ORDER_CODE_BY_ADDRESS),
        (&ix.t_names, lookup::ORDER_NAME),
        (&ix.t_sigs, lookup::ORDER_TYPE_SIG),
    ] {
        assert_eq!(is_sorted(t, o), Ok(true), "table for order {o} not sorted");
    }
}

impl Index {
    pub fn tables(&self) -> Tables<'_> {
        Tables { entities: &self.t_entities, sigs: &self.t_sigs }
    }

    /// The name of the entity at index `i` after following links.
    pub fn display_name(&self, bin: &Bin, e: Entity) -> String {
        let n = ldb_symbols::hash::naming_entity(self.tables(), e).unwrap();
        let ns = bin.name_sections();
        String::from_utf8_lossy(name_bytes(ns, n.name).unwrap()).into_owned()
    }

    /// Linkage name if any (following links), else the name.
    pub fn symbolizer_name(&self, bin: &Bin, e: Entity) -> String {
        let ns = bin.name_sections();
        let mut cur = e;
        for _ in 0..16 {
            if !cur.linkage.is_none() {
                return String::from_utf8_lossy(name_bytes(ns, cur.linkage).unwrap()).into_owned();
            }
            let (t, k) = if cur.spec_kind == REF_UNIT || cur.spec_kind == REF_INFO {
                (cur.spec, cur.spec_kind)
            } else {
                (cur.origin, cur.origin_kind)
            };
            if k != REF_UNIT && k != REF_INFO {
                break;
            }
            match entity_by_die(&self.t_entities, t, cur.src).unwrap() {
                Some(i) => cur = entity_at(&self.t_entities, i).unwrap(),
                None => break,
            }
        }
        self.display_name(bin, e)
    }

    pub fn entity(&self, die: u64) -> Option<Entity> {
        entity_by_die(&self.t_entities, die, SRC_INFO).unwrap().map(|i| self.entities[i])
    }

    pub fn inline(&self, die: u64) -> Option<Inline> {
        let i = self.inlines.binary_search_by(|x| x.die.cmp(&die)).ok()?;
        Some(self.inlines[i])
    }
}

/// A little-endian byte assembler for hand-built sections.
#[derive(Default, Clone)]
pub struct Asm(pub Vec<u8>);

impl Asm {
    pub fn new() -> Asm {
        Asm(Vec::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn u8(&mut self, v: u8) -> &mut Asm {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn uleb(&mut self, v: u64) -> &mut Asm {
        leb128::write_unsigned(v, &mut self.0);
        self
    }
    pub fn cstr(&mut self, s: &str) -> &mut Asm {
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Asm {
        self.0.extend_from_slice(b);
        self
    }
    pub fn patch32(&mut self, off: usize, v: u32) {
        self.0[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// A deterministic pseudo-random generator for tests.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}
