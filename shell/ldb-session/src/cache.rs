//! The symbol index on disk: one file per (build ID, index format version, digest of the
//! split DWARF files) under `$LDB_INDEX_CACHE` (default `$XDG_CACHE_HOME/llmdbg/index`,
//! else `~/.cache/llmdbg/index`; `off` disables the cache).
//!
//! Layout: a 4096-byte header, then tables of fixed-size records, each starting on a
//! 64-byte boundary, read in place through a read-only mapping:
//!
//! ```text
//!   0  magic "LDBINDEX"            8  format u32 (FORMAT)     12 header size u32 (4096)
//!  16  file size u64              24  build ID length u32    28 table count u32
//!  32  build ID (64 bytes, zero padded)
//!  96  split digest u64          104  creation time u64 (seconds; informational)
//! 112  reserved (8 zero bytes)    120  header checksum u64
//! 128  table directory: 32 entries of 32 bytes
//!      { id u32, record size u32, offset u64, length u64, checksum u64 }
//! 1152 zero bytes up to 4096
//! ```
//!
//! The header checksum is 64-bit FNV-1a over the 4096 header bytes with the checksum field
//! zeroed: every single-byte change of the header changes it (each FNV step is a bijection
//! of the state). Table checksums are a word hash of the table bytes, checked only with
//! `LDB_INDEX_VERIFY=1` (with the sort order of every table), because reading every page
//! of a gigabyte index would break the one-second warm open (N-2).
//!
//! Validation on open, always: size, magic, format, header size, file size, header
//! checksum, build ID, split digest, and for each table a known id, its record size, the
//! alignment, the bounds (inside the file, after the header, a whole number of records)
//! and no duplicate; the first and last record of each record table must decode. A file
//! that fails is removed and rebuilt, never used.
//!
//! Writing: the index is built into a temporary file in the cache directory, flushed,
//! renamed over the final name (atomic), under an exclusive lock on `<name>.lock`, so
//! that concurrent builders of one entry wait for the first and then load its file.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

pub const MAGIC: [u8; 8] = *b"LDBINDEX";
/// Shell layout version (high bits) and the record codec version of ldb-symbols.
pub const FORMAT: u32 = (1 << 8) | ldb_symbols::FORMAT_VERSION as u32;
pub const HEADER_SIZE: usize = 4096;
pub const MAX_TABLES: usize = 32;
pub const DIR_OFF: usize = 128;
pub const DIR_ENTRY: usize = 32;
pub const CHECKSUM_OFF: usize = 120;
pub const ALIGN: u64 = 64;
pub const MAX_BUILD_ID: usize = 64;

/// Table ids.
pub const T_UNITS: u32 = 1;
pub const T_UNIT_RANGES: u32 = 2;
pub const T_ENTITIES: u32 = 3;
pub const T_INLINES: u32 = 4;
pub const T_CODE_ADDR: u32 = 5;
pub const T_CODE_DIE: u32 = 6;
pub const T_SEQS: u32 = 7;
pub const T_SYMS: u32 = 8;
pub const T_NAMES: u32 = 9;
pub const T_SIGS: u32 = 10;
/// (origin DIE u64, section u8, 3 zero bytes, inline index u32), sorted.
pub const T_INLINE_ORIGIN: u32 = 11;
/// (hash of a template function's name without its arguments u64, entity index u32, 4
/// zero bytes), sorted.
pub const T_TEMPLATES: u32 = 12;
/// Split domains (`dwo::Domain`), `DOMAIN_SIZE` bytes each, sorted by `info_base`.
pub const T_DOMAINS: u32 = 13;
/// Split files, `FILE_SIZE` bytes each.
pub const T_FILES: u32 = 14;
/// Bytes: file paths (referenced by `T_FILES`).
pub const T_STRINGS: u32 = 15;
/// Bytes: build statistics, as JSON.
pub const T_STATS: u32 = 16;
pub const N_TABLES: u32 = 16;

pub const ORIGIN_SIZE: usize = 16;
pub const TEMPLATE_SIZE: usize = 16;
pub const DOMAIN_SIZE: usize = 8 + 8 + 8 + 8 + 8 + 16 * crate::dwo::NSECT;
pub const FILE_SIZE: usize = 64;

/// The record size of each table id.
pub fn record_size(id: u32) -> usize {
    use ldb_symbols::codec::*;
    match id {
        T_UNITS => UNIT_SIZE,
        T_UNIT_RANGES => UNIT_RANGE_SIZE,
        T_ENTITIES => ENTITY_SIZE,
        T_INLINES => INLINE_SIZE,
        T_CODE_ADDR | T_CODE_DIE => CODE_RANGE_SIZE,
        T_SEQS => LINE_SEQ_SIZE,
        T_SYMS => ELF_SYMBOL_SIZE,
        T_NAMES => NAME_SIZE,
        T_SIGS => TYPE_SIG_SIZE,
        T_INLINE_ORIGIN => ORIGIN_SIZE,
        T_TEMPLATES => TEMPLATE_SIZE,
        T_DOMAINS => DOMAIN_SIZE,
        T_FILES => FILE_SIZE,
        T_STRINGS | T_STATS => 1,
        _ => 0,
    }
}

/// 64-bit FNV-1a.
pub fn fnv1a(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h = (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A fast word hash for table contents (integrity, not security).
pub fn table_hash(b: &[u8]) -> u64 {
    let mut h: u64 = 0x9e37_79b9_7f4a_7c15 ^ b.len() as u64;
    let mut ch = b.chunks_exact(8);
    for c in &mut ch {
        let w = u64::from_le_bytes(c.try_into().unwrap());
        h = (h ^ w).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(29);
    }
    for &x in ch.remainder() {
        h = (h ^ x as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
    }
    h ^ (h >> 31)
}

/// One table directory entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableEntry {
    pub id: u32,
    pub record_size: u32,
    pub offset: u64,
    pub len: u64,
    pub checksum: u64,
}

/// What the header says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub file_size: u64,
    pub build_id: Vec<u8>,
    pub digest: u64,
    pub created: u64,
    pub tables: Vec<TableEntry>,
}

fn put(b: &mut [u8], off: usize, v: &[u8]) {
    b[off..off + v.len()].copy_from_slice(v);
}

fn get32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn get64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

impl Header {
    /// The 4096 header bytes, checksum included.
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_SIZE];
        put(&mut b, 0, &MAGIC);
        put(&mut b, 8, &FORMAT.to_le_bytes());
        put(&mut b, 12, &(HEADER_SIZE as u32).to_le_bytes());
        put(&mut b, 16, &self.file_size.to_le_bytes());
        let n = self.build_id.len().min(MAX_BUILD_ID);
        put(&mut b, 24, &(n as u32).to_le_bytes());
        put(&mut b, 28, &(self.tables.len().min(MAX_TABLES) as u32).to_le_bytes());
        put(&mut b, 32, &self.build_id[..n]);
        put(&mut b, 96, &self.digest.to_le_bytes());
        put(&mut b, 104, &self.created.to_le_bytes());
        for (i, t) in self.tables.iter().take(MAX_TABLES).enumerate() {
            let o = DIR_OFF + i * DIR_ENTRY;
            put(&mut b, o, &t.id.to_le_bytes());
            put(&mut b, o + 4, &t.record_size.to_le_bytes());
            put(&mut b, o + 8, &t.offset.to_le_bytes());
            put(&mut b, o + 16, &t.len.to_le_bytes());
            put(&mut b, o + 24, &t.checksum.to_le_bytes());
        }
        let c = fnv1a(&b);
        put(&mut b, CHECKSUM_OFF, &c.to_le_bytes());
        b
    }

    /// Reads and checks the header of an index file of `actual_len` bytes. Checks
    /// everything that does not depend on the binary (see `check_for`).
    pub fn decode(b: &[u8], actual_len: u64) -> Result<Header, String> {
        if b.len() < HEADER_SIZE {
            return Err(format!("file too short ({} bytes)", b.len()));
        }
        let h = &b[..HEADER_SIZE];
        if h[..8] != MAGIC {
            return Err("bad magic".into());
        }
        let mut z = h.to_vec();
        z[CHECKSUM_OFF..CHECKSUM_OFF + 8].fill(0);
        if fnv1a(&z) != get64(h, CHECKSUM_OFF) {
            return Err("header checksum mismatch".into());
        }
        let format = get32(h, 8);
        if format != FORMAT {
            return Err(format!("format {format:#x}, expected {FORMAT:#x}"));
        }
        if get32(h, 12) as usize != HEADER_SIZE {
            return Err("bad header size".into());
        }
        let file_size = get64(h, 16);
        if file_size != actual_len {
            return Err(format!("file is {actual_len} bytes, header says {file_size}"));
        }
        let idl = get32(h, 24) as usize;
        let nt = get32(h, 28) as usize;
        if idl > MAX_BUILD_ID || nt > MAX_TABLES {
            return Err("bad header counts".into());
        }
        let mut tables = Vec::with_capacity(nt);
        for i in 0..nt {
            let o = DIR_OFF + i * DIR_ENTRY;
            let t = TableEntry { id: get32(h, o), record_size: get32(h, o + 4), offset: get64(h, o + 8), len: get64(h, o + 16), checksum: get64(h, o + 24) };
            let rs = record_size(t.id);
            if rs == 0 || t.record_size as usize != rs {
                return Err(format!("table {} has record size {} (expected {rs})", t.id, t.record_size));
            }
            if tables.iter().any(|x: &TableEntry| x.id == t.id) {
                return Err(format!("table {} listed twice", t.id));
            }
            if !t.offset.is_multiple_of(ALIGN) || t.offset < HEADER_SIZE as u64 {
                return Err(format!("table {} misplaced at {}", t.id, t.offset));
            }
            match t.offset.checked_add(t.len) {
                Some(e) if e <= file_size => {}
                _ => return Err(format!("table {} runs past the end of the file", t.id)),
            }
            if !t.len.is_multiple_of(rs as u64) {
                return Err(format!("table {} is not a whole number of records", t.id));
            }
            tables.push(t);
        }
        for id in 1..=N_TABLES {
            if !tables.iter().any(|t| t.id == id) {
                return Err(format!("table {id} missing"));
            }
        }
        Ok(Header { file_size, build_id: h[32..32 + idl].to_vec(), digest: get64(h, 96), created: get64(h, 104), tables })
    }

    /// Checks the header is for this binary and these split files.
    pub fn check_for(&self, build_id: &[u8], digest: u64) -> Result<(), String> {
        if self.build_id[..] != build_id[..build_id.len().min(MAX_BUILD_ID)] {
            return Err("build ID differs".into());
        }
        if self.digest != digest {
            return Err("split DWARF files changed (digest differs)".into());
        }
        Ok(())
    }

    pub fn table(&self, id: u32) -> Option<&TableEntry> {
        self.tables.iter().find(|t| t.id == id)
    }
}

// ---------------------------------------------------------------------------
// The cache directory

/// The cache directory, or `None` when caching is off (`LDB_INDEX_CACHE=off`).
pub fn cache_dir() -> Option<PathBuf> {
    match std::env::var_os("LDB_INDEX_CACHE") {
        Some(v) if v == "off" || v == "0" || v.is_empty() => None,
        Some(v) => Some(PathBuf::from(v)),
        None => {
            let base = std::env::var_os("XDG_CACHE_HOME")
                .filter(|v| Path::new(v).is_absolute())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
            Some(base.join("llmdbg").join("index"))
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The file name of an entry.
pub fn entry_name(build_id: &[u8], digest: u64) -> String {
    format!("{}-f{:x}-{:016x}.idx", hex(&build_id[..build_id.len().min(MAX_BUILD_ID)]), FORMAT, digest)
}

/// An exclusive lock on `<path>.lock`, held until dropped.
pub struct EntryLock {
    _f: File,
}

pub fn lock_entry(path: &Path) -> io::Result<EntryLock> {
    let mut p = path.as_os_str().to_owned();
    p.push(".lock");
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(PathBuf::from(p))?;
    f.lock()?;
    Ok(EntryLock { _f: f })
}

static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new temporary file in `dir` (named `.<stem>.tmp.<pid>.<n>`).
pub fn temp_file(dir: &Path, stem: &str) -> io::Result<(File, PathBuf)> {
    for _ in 0..100 {
        let n = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = dir.join(format!(".{stem}.tmp.{}.{n}", std::process::id()));
        match std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((f, p)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free temporary name"))
}

/// Removes temporary files of dead builders older than an hour, and the other entries of
/// the same build ID than `keep` (an older format, older split files).
pub fn sweep(dir: &Path, build_id_hex: &str, keep: &str) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let now = std::time::SystemTime::now();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| now.duration_since(t).ok()).is_some_and(|d| d.as_secs() > 3600);
        let tmp = name.starts_with('.') && name.contains(".tmp.");
        let stale_entry = name.starts_with(build_id_hex) && name.ends_with(".idx") && name != keep;
        if (tmp && old) || stale_entry {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Header {
        let mut tables = Vec::new();
        let mut off = HEADER_SIZE as u64;
        for id in 1..=N_TABLES {
            let rs = record_size(id) as u64;
            tables.push(TableEntry { id, record_size: rs as u32, offset: off, len: rs * 3, checksum: id as u64 * 7 });
            off = (off + rs * 3).div_ceil(ALIGN) * ALIGN;
        }
        Header { file_size: off, build_id: vec![1, 2, 3, 4, 5], digest: 0xfeed, created: 42, tables }
    }

    #[test]
    fn header_round_trip() {
        let h = sample();
        let b = h.encode();
        assert_eq!(b.len(), HEADER_SIZE);
        let d = Header::decode(&b, h.file_size).unwrap();
        assert_eq!(d, h);
        d.check_for(&[1, 2, 3, 4, 5], 0xfeed).unwrap();
        assert!(d.check_for(&[1, 2, 3, 4, 6], 0xfeed).is_err());
        assert!(d.check_for(&[1, 2, 3, 4, 5], 0xfeee).is_err());
        assert!(Header::decode(&b, h.file_size + 1).is_err());
        assert!(Header::decode(&b[..100], h.file_size).is_err());
    }

    #[test]
    fn every_header_byte_is_checked() {
        let h = sample();
        let b = h.encode();
        for i in 0..HEADER_SIZE {
            for flip in [0x01u8, 0x80, 0xff] {
                let mut c = b.clone();
                c[i] ^= flip;
                assert!(Header::decode(&c, h.file_size).is_err(), "flip {flip:#x} at byte {i} not detected");
            }
        }
    }

    #[test]
    fn bad_directories_are_refused_even_with_a_valid_checksum() {
        let base = sample();
        let cases: Vec<Box<dyn Fn(&mut Header)>> = vec![
            Box::new(|h| h.tables[0].record_size += 1),
            Box::new(|h| h.tables[1].offset += 8),
            Box::new(|h| h.tables[2].offset = 0),
            Box::new(|h| h.tables[3].len = u64::MAX - 100),
            Box::new(|h| h.tables[4].len += 1),
            Box::new(|h| h.tables[5].id = 99),
            Box::new(|h| h.tables[6].id = h.tables[7].id),
            Box::new(|h| {
                h.tables.pop();
            }),
            Box::new(|h| h.tables[8].offset = h.file_size),
        ];
        for (i, f) in cases.iter().enumerate() {
            let mut h = base.clone();
            f(&mut h);
            assert!(Header::decode(&h.encode(), h.file_size).is_err(), "case {i} accepted");
        }
    }

    #[test]
    fn hashes() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        let a = table_hash(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_ne!(a, table_hash(&[1, 2, 3, 4, 5, 6, 7, 8, 8]));
        assert_ne!(a, table_hash(&[1, 2, 3, 4, 5, 6, 7, 9, 9]));
        assert!(entry_name(&[0xab, 0xcd], 1).starts_with("abcd-f"));
    }
}
