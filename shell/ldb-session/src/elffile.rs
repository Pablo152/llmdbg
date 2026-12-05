//! An ELF file: its bytes (mapped read-only, or owned for an image read from memory), its
//! section table (with `SHF_COMPRESSED` sections inflated once, through ldb-inflate) and
//! its program headers.

use ldb_elf::{Elf, ProgramHeader};
use std::path::{Path, PathBuf};

const SHT_NOBITS: u32 = 8;
const PT_LOAD: u32 = 1;
const ELFCOMPRESS_ZLIB: u32 = 1;
const ELFCOMPRESS_ZSTD: u32 = 2;
const CHDR_SIZE: usize = 24;
/// Refuse to inflate a section claiming more than this (corrupt headers).
const MAX_INFLATED: u64 = 8 << 30;

#[derive(Debug)]
enum SecData {
    /// `[offset, offset + len)` of the file.
    File(usize, usize),
    Owned(Vec<u8>),
    None,
}

#[derive(Debug)]
pub struct Section {
    pub name: String,
    pub addr: u64,
    pub size: u64,
    pub flags: u64,
    pub sh_type: u32,
    data: SecData,
}

/// The file's bytes.
#[derive(Debug)]
pub enum Bytes {
    Owned(Vec<u8>),
    Mapped(ldb_sys::Mmap),
}

impl Bytes {
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Bytes::Owned(v) => v,
            Bytes::Mapped(m) => m,
        }
    }
}

#[derive(Debug)]
pub struct ElfFile {
    pub path: PathBuf,
    data: Bytes,
    pub sections: Vec<Section>,
    pub phdrs: Vec<ProgramHeader>,
    /// `ET_EXEC` (2) or `ET_DYN` (3).
    pub e_type: u16,
    pub entry: u64,
    pub build_id: Option<Vec<u8>>,
    /// Sections that were compressed and inflated (names).
    pub inflated: Vec<String>,
    /// Problems met while loading (a section that could not be inflated, ...).
    pub warnings: Vec<String>,
    /// Its PLT entries (`printf@plt`), read on first use.
    plt: std::sync::OnceLock<crate::plt::Plt>,
}

impl ElfFile {
    /// Maps the file at `path` (read-only; nothing is copied).
    pub fn load(path: &Path) -> Result<ElfFile, String> {
        let m = ldb_sys::Mmap::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        ElfFile::new(path.to_path_buf(), Bytes::Mapped(m))
    }

    pub fn from_bytes(path: PathBuf, data: Vec<u8>) -> Result<ElfFile, String> {
        ElfFile::new(path, Bytes::Owned(data))
    }

    fn new(path: PathBuf, bytes: Bytes) -> Result<ElfFile, String> {
        let data = bytes.as_slice();
        let elf = Elf::parse(data).map_err(|e| format!("{} is not an ELF64 file: {e:?}", path.display()))?;
        let h = elf.header();
        if h.e_machine != 62 {
            return Err(format!("{} is not an x86-64 file (e_machine {})", path.display(), h.e_machine));
        }
        let mut sections = Vec::new();
        let mut inflated = Vec::new();
        let mut warnings = Vec::new();
        for i in 0..elf.section_count() {
            let Ok(sh) = elf.section(i) else { continue };
            let name = elf.section_name(&sh).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
            let sdata = if sh.sh_type == SHT_NOBITS {
                SecData::None
            } else if sh.is_compressed() {
                match inflate_section(&elf, &sh) {
                    Ok(v) => {
                        inflated.push(name.clone());
                        SecData::Owned(v)
                    }
                    Err(e) => {
                        warnings.push(format!("section {name}: {e}"));
                        SecData::None
                    }
                }
            } else {
                let off = sh.sh_offset as usize;
                let len = sh.sh_size as usize;
                if off.checked_add(len).is_some_and(|e| e <= data.len()) {
                    SecData::File(off, len)
                } else {
                    warnings.push(format!("section {name} lies outside the file"));
                    SecData::None
                }
            };
            sections.push(Section { name, addr: sh.sh_addr, size: sh.sh_size, flags: sh.sh_flags, sh_type: sh.sh_type, data: sdata });
        }
        let mut phdrs = Vec::new();
        for i in 0..elf.program_header_count() {
            if let Ok(ph) = elf.program_header(i) {
                phdrs.push(ph);
            }
        }
        let build_id = elf.build_id().ok().flatten().map(|b| b.to_vec());
        Ok(ElfFile { path, e_type: h.e_type, entry: h.e_entry, data: bytes, sections, phdrs, build_id, inflated, warnings, plt: Default::default() })
    }

    pub fn data(&self) -> &[u8] {
        self.data.as_slice()
    }

    /// The PLT entries (`crate::plt`).
    pub fn plt(&self) -> &crate::plt::Plt {
        self.plt.get_or_init(|| crate::plt::Plt::of(self))
    }

    /// The file is mapped (not a copy read from memory).
    pub fn is_mapped(&self) -> bool {
        matches!(self.data, Bytes::Mapped(_))
    }

    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    /// The bytes of a section (empty if absent, NOBITS or unusable).
    pub fn sec(&self, name: &str) -> &[u8] {
        match self.section(name) {
            Some(s) => self.sec_bytes(s),
            None => &[],
        }
    }

    pub fn sec_bytes<'a>(&'a self, s: &'a Section) -> &'a [u8] {
        match &s.data {
            SecData::File(o, n) => &self.data()[*o..*o + *n],
            SecData::Owned(v) => v,
            SecData::None => &[],
        }
    }

    pub fn sec_addr(&self, name: &str) -> Option<u64> {
        self.section(name).map(|s| s.addr)
    }

    pub fn has_dwarf(&self) -> bool {
        !self.sec(".debug_info").is_empty()
    }

    pub fn is_pie(&self) -> bool {
        self.e_type == 3
    }

    /// The link-time address the first `PT_LOAD` maps file offset 0 at (page-aligned).
    pub fn link_base(&self) -> Option<u64> {
        let ph = self.phdrs.iter().filter(|p| p.p_type == PT_LOAD).min_by_key(|p| p.p_vaddr)?;
        let align = if ph.p_align.is_power_of_two() { ph.p_align.max(4096) } else { 4096 };
        Some(ph.p_vaddr.wrapping_sub(ph.p_offset % align) & !(align - 1))
    }

    /// The load bias of this file given one of its mappings: `start` maps file offset
    /// `offset`. Uses the `PT_LOAD` segment containing that offset.
    pub fn bias_for_mapping(&self, start: u64, offset: u64) -> Option<u64> {
        for ph in self.phdrs.iter().filter(|p| p.p_type == PT_LOAD) {
            let pg_off = ph.p_offset & !0xfff;
            let end = ph.p_offset.saturating_add(ph.p_filesz.max(1));
            if offset >= pg_off && offset < end.max(pg_off + 1) {
                let vaddr_at_offset = (ph.p_vaddr & !0xfff).wrapping_add(offset - pg_off);
                return Some(start.wrapping_sub(vaddr_at_offset));
            }
        }
        None
    }

    /// The `[low, high)` link-time range of the `PT_LOAD` segments.
    pub fn load_range(&self) -> (u64, u64) {
        let mut lo = u64::MAX;
        let mut hi = 0;
        for ph in self.phdrs.iter().filter(|p| p.p_type == PT_LOAD) {
            lo = lo.min(ph.p_vaddr);
            hi = hi.max(ph.p_vaddr.saturating_add(ph.p_memsz));
        }
        if lo > hi {
            (0, 0)
        } else {
            (lo, hi)
        }
    }

    /// File bytes at link-time address `addr` (code and read-only data), as far as
    /// `len` stays inside one segment's file contents.
    pub fn read_link(&self, addr: u64, len: usize) -> Option<&[u8]> {
        for ph in self.phdrs.iter().filter(|p| p.p_type == PT_LOAD) {
            if addr >= ph.p_vaddr && addr - ph.p_vaddr < ph.p_filesz {
                let off = ph.p_offset.checked_add(addr - ph.p_vaddr)? as usize;
                let avail = (ph.p_filesz - (addr - ph.p_vaddr)) as usize;
                let n = len.min(avail);
                return self.data().get(off..off.checked_add(n)?);
            }
        }
        None
    }

    /// `true` if the link-time address is in an executable segment.
    pub fn is_code(&self, addr: u64) -> bool {
        self.phdrs
            .iter()
            .any(|p| p.p_type == PT_LOAD && p.p_flags & 1 != 0 && addr >= p.p_vaddr && addr - p.p_vaddr < p.p_memsz)
    }
}

fn inflate_section(elf: &Elf, sh: &ldb_elf::SectionHeader) -> Result<Vec<u8>, String> {
    let ch = elf
        .compression_header(sh)
        .map_err(|e| format!("bad compression header: {e:?}"))?
        .ok_or("not compressed")?;
    match ch.ch_type {
        ELFCOMPRESS_ZLIB => {}
        ELFCOMPRESS_ZSTD => return Err("zstd-compressed (not supported yet; zlib only)".into()),
        t => return Err(format!("unknown compression type {t}")),
    }
    if ch.ch_size > MAX_INFLATED {
        return Err(format!("claims {} bytes uncompressed", ch.ch_size));
    }
    let raw = elf.section_data(sh).map_err(|e| format!("{e:?}"))?;
    let input = raw.get(CHDR_SIZE..).ok_or("truncated")?;
    let mut out = vec![0u8; ch.ch_size as usize];
    // The stream must fill the buffer exactly (`ch_size` bytes); the return value is the
    // number of input bytes consumed.
    ldb_inflate::zlib_decompress(input, &mut out).map_err(|e| format!("inflate failed: {e:?}"))?;
    Ok(out)
}
