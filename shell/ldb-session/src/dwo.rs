//! Split DWARF: the `.dwo` file (or the entry of a `.dwp` package) of each skeleton unit,
//! the check of its DWO id, and the "domains" through which the index addresses its
//! debug information.
//!
//! A skeleton unit in the binary names its `.dwo` file (`DW_AT_dwo_name`, or
//! `DW_AT_GNU_dwo_name` in GNU DWARF 4) relative to its compilation directory; the
//! binary's directory is the fallback (build systems often record `.` as the compilation
//! directory). A `<binary>.dwp` package next to the binary is used first when it has an
//! entry for the DWO id (`.debug_cu_index`, version 2 for GNU DWARF 4, version 5).
//!
//! A domain is one split compile unit's view of its sections: the whole `.dwo` file, or
//! one unit's contributions inside a package (each package section sliced to the
//! contribution, so the offsets inside the unit are the same as in a `.dwo` file). The
//! index records hold plain section offsets (DIEs, units, strings) and a section kind
//! (`SRC_INFO`, `SRC_TYPES`, `SEC_STR`, ...), and every `.dwo` file numbers its sections
//! from 0, so each domain is given a *virtual* range of offsets after the binary's own
//! section and the domains before it: DIE offset `d` of domain `k` is `info_base[k] + d`,
//! string offset `s` of its `.debug_str.dwo` is `str_base[file] + s`. Offsets below the
//! binary's own section lengths are the binary's. `SplitMap` maps both ways.

use crate::elffile::ElfFile;
use crate::index::normalize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Section slots of a domain's contributions.
pub const S_INFO: usize = 0;
pub const S_TYPES: usize = 1;
pub const S_ABBREV: usize = 2;
pub const S_LINE: usize = 3;
pub const S_LOC: usize = 4;
pub const S_LOCLISTS: usize = 5;
pub const S_STR_OFFSETS: usize = 6;
pub const S_RNGLISTS: usize = 7;
pub const NSECT: usize = 8;

/// The `.dwo` section of each slot.
pub const SECT_NAMES: [&str; NSECT] = [
    ".debug_info.dwo",
    ".debug_types.dwo",
    ".debug_abbrev.dwo",
    ".debug_line.dwo",
    ".debug_loc.dwo",
    ".debug_loclists.dwo",
    ".debug_str_offsets.dwo",
    ".debug_rnglists.dwo",
];

/// A domain without a skeleton (a type unit of a package).
pub const NO_SKELETON: u64 = u64::MAX;

/// Identity of a file on disk, to notice that it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Stamp {
    pub size: u64,
    pub mtime_ns: i64,
    pub ino: u64,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    Some(Stamp { size: m.len(), mtime_ns: m.mtime().saturating_mul(1_000_000_000).saturating_add(m.mtime_nsec()), ino: m.ino() })
}

/// A `.dwo` or `.dwp` file, mapped on first use.
#[derive(Debug)]
pub struct SplitFile {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub is_dwp: bool,
    /// Virtual base and length of its `.debug_str.dwo`.
    pub str_base: u64,
    pub str_len: u64,
    map: OnceLock<Option<Arc<ElfFile>>>,
}

impl SplitFile {
    pub fn new(path: PathBuf, stamp: Stamp, is_dwp: bool, str_base: u64, str_len: u64) -> SplitFile {
        SplitFile { path, stamp, is_dwp, str_base, str_len, map: OnceLock::new() }
    }

    /// The file, mapped now if it was not; `None` if it is unreadable or changed since it
    /// was indexed (its offsets would no longer be the indexed ones).
    pub fn elf(&self) -> Option<&ElfFile> {
        self.map
            .get_or_init(|| {
                if stamp(&self.path) != Some(self.stamp) {
                    return None;
                }
                ElfFile::load(&self.path).ok().map(Arc::new)
            })
            .as_deref()
    }

    /// Maps the file for one use (not kept): the index build reads each file once.
    pub fn load_once(&self) -> Option<Arc<ElfFile>> {
        if let Some(Some(e)) = self.map.get() {
            return Some(e.clone());
        }
        ElfFile::load(&self.path).ok().map(Arc::new)
    }
}

/// One split unit's view of its file: the contributions (offset, size) of each section
/// slot, and the virtual bases of its DIE offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Domain {
    pub file: u32,
    /// Offset of the skeleton unit in the binary's `.debug_info` (`NO_SKELETON` for a
    /// type unit of a package).
    pub skeleton: u64,
    pub dwo_id: u64,
    pub info_base: u64,
    pub types_base: u64,
    pub contrib: [(u64, u64); NSECT],
}

impl Domain {
    pub fn info_len(&self) -> u64 {
        self.contrib[S_INFO].1
    }
    pub fn types_len(&self) -> u64 {
        self.contrib[S_TYPES].1
    }
    /// The virtual base of section kind `src` (`SRC_INFO`/`SRC_TYPES`).
    pub fn base(&self, src: u8) -> u64 {
        if src == ldb_symbols::SRC_TYPES {
            self.types_base
        } else {
            self.info_base
        }
    }
}

/// The bytes of slot `k` of a domain in `f` (empty if the contribution lies outside the
/// section).
pub fn contrib<'a>(f: &'a ElfFile, d: &Domain, k: usize) -> &'a [u8] {
    let sec = f.sec(SECT_NAMES[k]);
    let (off, len) = d.contrib[k];
    let (Ok(o), Ok(n)) = (usize::try_from(off), usize::try_from(len)) else { return &[] };
    o.checked_add(n).and_then(|e| sec.get(o..e)).unwrap_or(&[])
}

/// Maps virtual offsets to domains and files.
#[derive(Debug, Default)]
pub struct SplitMap {
    pub files: Vec<SplitFile>,
    /// Sorted by `info_base`.
    pub domains: Vec<Domain>,
    /// Domain indexes sorted by `types_base` (those with a `.debug_types.dwo` part).
    by_types: Vec<u32>,
    /// File indexes sorted by `str_base`.
    by_str: Vec<u32>,
    /// Lengths of the binary's own `.debug_info`, `.debug_types` and `.debug_str`.
    pub main_info: u64,
    pub main_types: u64,
    pub main_str: u64,
    /// Skeleton offset -> domain, sorted.
    by_skeleton: Vec<(u64, u32)>,
}

/// Where a virtual name reference points.
pub enum NameAt {
    /// In the binary (the reference as is).
    Main,
    /// In split file `file`: section `sec` at `off` (within the whole section of the file).
    Split { file: u32, sec: &'static str, off: u64 },
}

impl SplitMap {
    pub fn new(files: Vec<SplitFile>, mut domains: Vec<Domain>, main_info: u64, main_types: u64, main_str: u64) -> SplitMap {
        domains.sort_by_key(|d| d.info_base);
        let mut by_types: Vec<u32> = (0..domains.len() as u32).filter(|&i| domains[i as usize].types_len() > 0).collect();
        by_types.sort_by_key(|&i| domains[i as usize].types_base);
        let mut by_str: Vec<u32> = (0..files.len() as u32).collect();
        by_str.sort_by_key(|&i| files[i as usize].str_base);
        let mut by_skeleton: Vec<(u64, u32)> = domains.iter().enumerate().filter(|(_, d)| d.skeleton != NO_SKELETON).map(|(i, d)| (d.skeleton, i as u32)).collect();
        by_skeleton.sort_unstable();
        SplitMap { files, domains, by_types, by_str, main_info, main_types, main_str, by_skeleton }
    }

    pub fn is_empty(&self) -> bool {
        self.domains.is_empty()
    }

    /// The domain holding virtual offset `off` of section kind `src`, if it is not the
    /// binary's own.
    pub fn domain_of(&self, src: u8, off: u64) -> Option<(u32, &Domain)> {
        if src == ldb_symbols::SRC_TYPES {
            if off < self.main_types {
                return None;
            }
            let k = self.by_types.partition_point(|&i| self.domains[i as usize].types_base <= off);
            let i = *self.by_types.get(k.checked_sub(1)?)?;
            let d = &self.domains[i as usize];
            return (off - d.types_base < d.types_len()).then_some((i, d));
        }
        if off < self.main_info {
            return None;
        }
        let k = self.domains.partition_point(|d| d.info_base <= off);
        let i = k.checked_sub(1)?;
        let d = &self.domains[i];
        (off - d.info_base < d.info_len()).then_some((i as u32, d))
    }

    /// The domain of the split unit of the skeleton at `skel`.
    pub fn domain_of_skeleton(&self, skel: u64) -> Option<u32> {
        let i = self.by_skeleton.binary_search_by_key(&skel, |x| x.0).ok()?;
        Some(self.by_skeleton[i].1)
    }

    /// Where the name reference `n` (virtual) points.
    pub fn name_at(&self, n: ldb_symbols::NameRef) -> NameAt {
        use ldb_symbols::{SEC_INFO, SEC_STR, SEC_TYPES, SRC_INFO, SRC_TYPES};
        match n.section {
            SEC_STR if n.offset >= self.main_str => {
                let k = self.by_str.partition_point(|&i| self.files[i as usize].str_base <= n.offset);
                match k.checked_sub(1).map(|j| self.by_str[j]) {
                    Some(i) if n.offset - self.files[i as usize].str_base < self.files[i as usize].str_len => {
                        NameAt::Split { file: i, sec: ".debug_str.dwo", off: n.offset - self.files[i as usize].str_base }
                    }
                    _ => NameAt::Main,
                }
            }
            SEC_INFO | SEC_TYPES => {
                let src = if n.section == SEC_TYPES { SRC_TYPES } else { SRC_INFO };
                match self.domain_of(src, n.offset) {
                    Some((_, d)) => {
                        let k = if src == SRC_TYPES { S_TYPES } else { S_INFO };
                        NameAt::Split { file: d.file, sec: SECT_NAMES[k], off: d.contrib[k].0 + (n.offset - d.base(src)) }
                    }
                    None => NameAt::Main,
                }
            }
            _ => NameAt::Main,
        }
    }
}

/// The `len` bytes at `off` of section `sec` of `f`.
pub fn split_bytes<'a>(f: &'a ElfFile, sec: &str, off: u64, len: u32) -> Option<&'a [u8]> {
    let s = f.sec(sec);
    let o = usize::try_from(off).ok()?;
    s.get(o..o.checked_add(len as usize)?)
}

// ---------------------------------------------------------------------------
// Finding the files

/// Where a skeleton's split unit is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// A `.dwo` file.
    Dwo(PathBuf),
    /// Row `row` of the package's CU index.
    Dwp(usize),
    /// No candidate file exists (the paths tried).
    Missing(Vec<PathBuf>),
}

/// The candidate paths of a `.dwo` file, in the order gdb tries them: the name itself if
/// absolute; under the compilation directory (relative to the binary's directory when
/// the compilation directory is relative); in the binary's directory; its file name in the
/// binary's directory.
pub fn candidates(bin_dir: &Path, comp_dir: &str, dwo_name: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let name = Path::new(dwo_name);
    if name.is_absolute() {
        v.push(PathBuf::from(normalize(dwo_name)));
    } else {
        if !comp_dir.is_empty() {
            let c = Path::new(comp_dir);
            let dir = if c.is_absolute() { c.to_path_buf() } else { bin_dir.join(c) };
            v.push(PathBuf::from(normalize(&dir.join(name).to_string_lossy())));
        }
        v.push(PathBuf::from(normalize(&bin_dir.join(name).to_string_lossy())));
    }
    if let Some(base) = name.file_name() {
        v.push(PathBuf::from(normalize(&bin_dir.join(base).to_string_lossy())));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for p in v {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Finds the first existing candidate.
pub fn find_dwo(bin_dir: &Path, comp_dir: &str, dwo_name: &str) -> Lookup {
    let c = candidates(bin_dir, comp_dir, dwo_name);
    for p in &c {
        if p.is_file() {
            return Lookup::Dwo(p.clone());
        }
    }
    Lookup::Missing(c)
}

/// The package next to the binary: `<binary>.dwp`.
pub fn dwp_path(binary: &Path) -> PathBuf {
    let mut s = binary.as_os_str().to_owned();
    s.push(".dwp");
    PathBuf::from(s)
}

// ---------------------------------------------------------------------------
// Package index (.debug_cu_index / .debug_tu_index)

/// One unit of a package: its signature (DWO id or type signature) and contributions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DwpRow {
    pub signature: u64,
    pub contrib: [(u64, u64); NSECT],
}

/// The slot of a `DW_SECT_*` column, by index version.
fn sect_slot(version: u32, id: u32) -> Option<usize> {
    if version == 2 {
        match id {
            1 => Some(S_INFO),
            2 => Some(S_TYPES),
            3 => Some(S_ABBREV),
            4 => Some(S_LINE),
            5 => Some(S_LOC),
            6 => Some(S_STR_OFFSETS),
            _ => None,
        }
    } else {
        match id {
            1 => Some(S_INFO),
            3 => Some(S_ABBREV),
            4 => Some(S_LINE),
            5 => Some(S_LOCLISTS),
            6 => Some(S_STR_OFFSETS),
            8 => Some(S_RNGLISTS),
            _ => None,
        }
    }
}

fn rd32(b: &[u8], off: usize) -> Result<u32, String> {
    b.get(off..off + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| "truncated package index".to_string())
}

fn rd64(b: &[u8], off: usize) -> Result<u64, String> {
    b.get(off..off + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| "truncated package index".to_string())
}

/// Parses a package index section (GNU version 2 or DWARF 5): every used hash slot gives
/// one row. Columns of sections this index does not use are ignored.
pub fn parse_dwp_index(sec: &[u8]) -> Result<Vec<DwpRow>, String> {
    if sec.is_empty() {
        return Ok(Vec::new());
    }
    let v32 = rd32(sec, 0)?;
    // DWARF 5: a 2-byte version (5) and 2 bytes of padding; GNU: a 4-byte version (2).
    let version = if v32 & 0xffff == 5 { 5 } else { v32 };
    if version != 2 && version != 5 {
        return Err(format!("unsupported package index version {version}"));
    }
    let ncols = rd32(sec, 4)? as usize;
    let nunits = rd32(sec, 8)? as usize;
    let nslots = rd32(sec, 12)? as usize;
    if nunits == 0 {
        return Ok(Vec::new());
    }
    if ncols == 0 || ncols > 16 || nslots > sec.len() || nunits > nslots {
        return Err("bad package index header".into());
    }
    let hash_off = 16;
    let idx_off = hash_off + 8 * nslots;
    let cols_off = idx_off + 4 * nslots;
    let offs_off = cols_off + 4 * ncols;
    let sizes_off = offs_off + 4 * ncols * nunits;
    let end = sizes_off + 4 * ncols * nunits;
    if end > sec.len() {
        return Err("truncated package index".into());
    }
    let mut cols = Vec::with_capacity(ncols);
    for c in 0..ncols {
        cols.push(sect_slot(version, rd32(sec, cols_off + 4 * c)?));
    }
    let mut rows = Vec::new();
    for s in 0..nslots {
        let row = rd32(sec, idx_off + 4 * s)? as usize;
        if row == 0 {
            continue;
        }
        if row > nunits {
            return Err(format!("package index row {row} beyond {nunits} units"));
        }
        let sig = rd64(sec, hash_off + 8 * s)?;
        let mut contrib = [(0u64, 0u64); NSECT];
        for (c, slot) in cols.iter().enumerate() {
            if let Some(k) = slot {
                let o = rd32(sec, offs_off + 4 * ((row - 1) * ncols + c))? as u64;
                let n = rd32(sec, sizes_off + 4 * ((row - 1) * ncols + c))? as u64;
                contrib[*k] = (o, n);
            }
        }
        rows.push(DwpRow { signature: sig, contrib });
    }
    Ok(rows)
}

/// The contributions of a whole `.dwo` file: every section from 0 to its end.
pub fn whole_file(f: &ElfFile) -> [(u64, u64); NSECT] {
    let mut c = [(0u64, 0u64); NSECT];
    for (k, name) in SECT_NAMES.iter().enumerate() {
        c[k] = (0, f.sec(name).len() as u64);
    }
    c
}

/// The DWO id of the split compile unit among the units of `info` (sliced to the
/// domain's contribution), with the unit's offset: the v5 header's, or the root's
/// `DW_AT_GNU_dwo_id`.
pub fn split_unit_id(info: &[u8], abbrev: &[u8]) -> Option<(u64, usize)> {
    use ldb_dwarf::abbrev::{index_table, scan_table};
    use ldb_dwarf::unit::{next_unit_offset, unit_header_at};
    use ldb_dwarf::{Abbrevs, Unit};
    let mut off = 0usize;
    for _ in 0..100_000 {
        if off >= info.len() {
            break;
        }
        let h = unit_header_at(info, off).ok()?;
        if !h.is_type_unit() {
            if h.has_dwo_id {
                return Some((h.dwo_id, off));
            }
            let ab = ldb_dwarf::to_usize(h.abbrev_offset).ok()?;
            let t = scan_table(abbrev, ab).ok()?;
            let mut slots = vec![0usize; (t.max_code as usize).saturating_add(1).min(1 << 16)];
            let complete = index_table(abbrev, ab, &mut slots).ok()?;
            let u = Unit::new(info, h, Abbrevs::indexed(abbrev, ab, &slots, complete)).ok()?;
            let root = u.root().ok()?;
            if let Ok(Some(a)) = u.attr(root, ldb_dwarf::consts::DW_AT_GNU_dwo_id) {
                if let ldb_dwarf::AttrValue::Udata(v) | ldb_dwarf::AttrValue::SecOffset(v) = a.value {
                    return Some((v, off));
                }
            }
            return None;
        }
        match next_unit_offset(info, off) {
            Ok(n) if n > off => off = n,
            _ => break,
        }
    }
    None
}

/// What became of the skeleton units of a binary.
#[derive(Clone, Debug, Default)]
pub struct SplitStats {
    pub skeletons: u64,
    /// Split units found and indexed (from `.dwo` files, from the package).
    pub from_dwo: u64,
    pub from_dwp: u64,
    /// No `.dwo` file at any candidate path (and no package entry).
    pub missing: u64,
    /// A file was found but holds another unit (DWO id differs).
    pub mismatched: u64,
    /// A file was found but could not be read as ELF with split DWARF.
    pub unreadable: u64,
    /// Up to 8 examples of failures: "<dwo name>: <reason>".
    pub examples: Vec<String>,
    /// Bytes of split debug information indexed (`.debug_info.dwo` and `.debug_types.dwo`).
    pub info_bytes: u64,
    /// Code ranges and entities dropped from split units: code at addresses outside the
    /// binary's executable segments (copies the linker discarded), and declarations and
    /// types no kept record refers to.
    pub dropped_code: u64,
    pub dropped_entities: u64,
    pub ms: u128,
}

impl SplitStats {
    pub fn resolved(&self) -> u64 {
        self.from_dwo + self.from_dwp
    }

    pub fn failed(&self) -> u64 {
        self.missing + self.mismatched + self.unreadable
    }

    pub fn example(&mut self, s: String) {
        if self.examples.len() < 8 {
            self.examples.push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_paths() {
        let b = Path::new("/out/dck");
        assert_eq!(candidates(b, ".", "obj/d8/a.dwo"), vec![PathBuf::from("/out/dck/obj/d8/a.dwo"), PathBuf::from("/out/dck/a.dwo")]);
        assert_eq!(
            candidates(b, "/build", "x/a.dwo"),
            vec![PathBuf::from("/build/x/a.dwo"), PathBuf::from("/out/dck/x/a.dwo"), PathBuf::from("/out/dck/a.dwo")]
        );
        assert_eq!(candidates(b, "/build", "/abs/a.dwo"), vec![PathBuf::from("/abs/a.dwo"), PathBuf::from("/out/dck/a.dwo")]);
        assert_eq!(candidates(b, "", "a.dwo"), vec![PathBuf::from("/out/dck/a.dwo")]);
        assert_eq!(dwp_path(Path::new("/x/prog")), PathBuf::from("/x/prog.dwp"));
    }

    fn index_bytes(version: u32, cols: &[u32], rows: &[(u64, Vec<(u32, u32)>)], nslots: usize) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&version.to_le_bytes());
        b.extend_from_slice(&(cols.len() as u32).to_le_bytes());
        b.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        b.extend_from_slice(&(nslots as u32).to_le_bytes());
        let mut hashes = vec![0u64; nslots];
        let mut idx = vec![0u32; nslots];
        for (r, (sig, _)) in rows.iter().enumerate() {
            let mut s = (*sig as usize) % nslots;
            while idx[s] != 0 {
                s = (s + 1) % nslots;
            }
            hashes[s] = *sig;
            idx[s] = r as u32 + 1;
        }
        for h in hashes {
            b.extend_from_slice(&h.to_le_bytes());
        }
        for i in idx {
            b.extend_from_slice(&i.to_le_bytes());
        }
        for c in cols {
            b.extend_from_slice(&c.to_le_bytes());
        }
        for (_, cs) in rows {
            for (o, _) in cs {
                b.extend_from_slice(&o.to_le_bytes());
            }
        }
        for (_, cs) in rows {
            for (_, n) in cs {
                b.extend_from_slice(&n.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn package_index_v5_and_v2() {
        // DWARF 5: INFO, ABBREV, STR_OFFSETS, RNGLISTS.
        let b = index_bytes(5, &[1, 3, 6, 8], &[(0xaa, vec![(0, 10), (0, 20), (0, 30), (0, 40)]), (0xbb, vec![(10, 11), (20, 21), (30, 31), (40, 41)])], 4);
        let rows = parse_dwp_index(&b).unwrap();
        assert_eq!(rows.len(), 2);
        let r = rows.iter().find(|r| r.signature == 0xbb).unwrap();
        assert_eq!(r.contrib[S_INFO], (10, 11));
        assert_eq!(r.contrib[S_ABBREV], (20, 21));
        assert_eq!(r.contrib[S_STR_OFFSETS], (30, 31));
        assert_eq!(r.contrib[S_RNGLISTS], (40, 41));
        assert_eq!(r.contrib[S_LOC], (0, 0));
        // GNU version 2: column 5 is .debug_loc.dwo.
        let b = index_bytes(2, &[1, 3, 5], &[(0x1234, vec![(4, 5), (6, 7), (8, 9)])], 2);
        let rows = parse_dwp_index(&b).unwrap();
        assert_eq!(rows[0].signature, 0x1234);
        assert_eq!(rows[0].contrib[S_LOC], (8, 9));
        assert_eq!(rows[0].contrib[S_LOCLISTS], (0, 0));
        // Truncated or bad versions are errors, never panics.
        for cut in 0..b.len() {
            let _ = parse_dwp_index(&b[..cut]);
        }
        let mut bad = b.clone();
        bad[0] = 9;
        assert!(parse_dwp_index(&bad).is_err());
        assert!(parse_dwp_index(&[]).unwrap().is_empty());
        // An empty index (GNU dwp writes one for type units): version, then zero counts.
        let mut empty = 2u32.to_le_bytes().to_vec();
        empty.extend_from_slice(&[0u8; 12]);
        assert!(parse_dwp_index(&empty).unwrap().is_empty());
    }
}
