//! ELF64 little-endian parser.
//!
//! The parser borrows the whole file as a `&[u8]` and allocates nothing.
//! `Elf::parse` checks the file header and that the section and program header
//! tables lie inside the file; everything else is read on demand through
//! index-based accessors such as `Elf::section(i)` and `SymbolTable::symbol(i)`.
//!
//! Every offset and size in the file is untrusted. No function here panics:
//! each access is bounds-checked, all arithmetic on file values is checked, and
//! failures come back as `Error`.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`: plain
//! `while` loops, no iterators or closures, no early exit from nested loops.

pub mod consts;
pub mod dynamic;
pub mod notes;
pub mod symbols;

use consts::*;
use ldb_bytes::read;

pub use dynamic::{DynamicEntry, DynamicTable};
pub use notes::{Note, NoteHeader};
pub use symbols::{Symbol, SymbolTable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A structure extends past the end of the file or of its section.
    Truncated,
    /// The file does not start with `\x7fELF`.
    BadMagic,
    /// The file is not ELF64 (`EI_CLASS` is not `ELFCLASS64`).
    UnsupportedClass,
    /// The file is not little-endian (`EI_DATA` is not `ELFDATA2LSB`).
    UnsupportedEncoding,
    /// `EI_VERSION` is not `EV_CURRENT`.
    UnsupportedVersion,
    /// `e_shentsize` or `e_phentsize` is not the ELF64 size.
    BadHeaderEntrySize,
    /// The section or program header table does not fit inside the file.
    TableOutOfBounds,
    /// A section, segment, symbol or entry index is past the end of its table.
    IndexOutOfRange,
    /// The file has no usable section-name string table.
    NoSectionNameTable,
    /// A section does not have the type the operation requires.
    WrongSectionType,
    /// A symbol or dynamic table has an entry size other than the ELF64 size.
    BadEntrySize,
    /// A string offset is outside its string table, or the string has no
    /// terminating zero byte.
    BadString,
    /// A note's sizes are inconsistent with its section or segment.
    BadNote,
    /// A section flagged `SHF_COMPRESSED` is too short for its header.
    BadCompressionHeader,
    /// A 64-bit file value does not fit in this host's `usize`.
    ValueTooLarge,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// The ELF64 file header, with every field as stored in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileHeader {
    pub ei_class: u8,
    pub ei_data: u8,
    pub ei_version: u8,
    pub ei_osabi: u8,
    pub ei_abiversion: u8,
    pub e_type: u16,
    pub e_machine: u16,
    pub e_version: u32,
    pub e_entry: u64,
    pub e_phoff: u64,
    pub e_shoff: u64,
    pub e_flags: u32,
    pub e_ehsize: u16,
    pub e_phentsize: u16,
    pub e_phnum: u16,
    pub e_shentsize: u16,
    pub e_shnum: u16,
    pub e_shstrndx: u16,
}

/// One ELF64 section header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionHeader {
    pub sh_name: u32,
    pub sh_type: u32,
    pub sh_flags: u64,
    pub sh_addr: u64,
    pub sh_offset: u64,
    pub sh_size: u64,
    pub sh_link: u32,
    pub sh_info: u32,
    pub sh_addralign: u64,
    pub sh_entsize: u64,
}

impl SectionHeader {
    /// True if the section has `SHF_COMPRESSED` set.
    pub fn is_compressed(self) -> bool {
        self.sh_flags & SHF_COMPRESSED != 0
    }
}

/// One ELF64 program header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramHeader {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_paddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
    pub p_align: u64,
}

/// The ELF64 compression header at the start of an `SHF_COMPRESSED` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionHeader {
    /// `ELFCOMPRESS_ZLIB`, `ELFCOMPRESS_ZSTD`, or another value.
    pub ch_type: u32,
    /// Size of the uncompressed data.
    pub ch_size: u64,
    /// Alignment of the uncompressed data.
    pub ch_addralign: u64,
}

/// A parsed ELF64 little-endian file, borrowing its bytes.
/// `Debug` shows the size of the file, not its bytes, which may be gigabytes.
#[derive(Clone, Copy)]
pub struct Elf<'a> {
    data: &'a [u8],
    header: FileHeader,
    /// Offset of the section header table, 0 if there is none.
    shoff: usize,
    /// Number of section headers, after extended numbering.
    shnum: usize,
    /// Index of the section-name string table, after extended numbering.
    shstrndx: usize,
    /// Offset of the program header table, 0 if there is none.
    phoff: usize,
    /// Number of program headers, after extended numbering.
    phnum: usize,
}

/// Converts a file value to `usize`.
pub fn to_usize(v: u64) -> Result<usize, Error> {
    match read::usize_from_u64(v) {
        Ok(x) => Ok(x),
        Err(_) => Err(Error::ValueTooLarge),
    }
}

/// Returns the string at `off` in the string table `table`, without its
/// terminating zero byte.
pub fn string_at(table: &[u8], off: u64) -> Result<&[u8], Error> {
    let o = match read::usize_from_u64(off) {
        Ok(x) => x,
        Err(_) => return Err(Error::BadString),
    };
    match read::cstr_at(table, o) {
        Ok(s) => Ok(s),
        Err(_) => Err(Error::BadString),
    }
}

/// True if the string at `off` in `table` is readable and equal to `name`.
fn name_is(table: &[u8], off: u32, name: &[u8]) -> bool {
    match string_at(table, off as u64) {
        Ok(n) => n == name,
        Err(_) => false,
    }
}

/// Offset of entry `i` in a table of `count` entries of `entsize` bytes that
/// starts at `base` and lies inside `buf`.
fn entry_offset(
    buf: &[u8],
    base: usize,
    i: usize,
    entsize: usize,
    count: usize,
) -> Result<usize, Error> {
    if i >= count {
        return Err(Error::IndexOutOfRange);
    }
    let rel = match i.checked_mul(entsize) {
        Some(x) => x,
        None => return Err(Error::Truncated),
    };
    let off = match base.checked_add(rel) {
        Some(x) => x,
        None => return Err(Error::Truncated),
    };
    let _end = read::range_end(buf, off, entsize)?;
    Ok(off)
}

/// True if `off..off + len` lies inside `buf`. (`Result::is_ok` is modeled
/// by Aeneas; `Result::is_err` is not.)
fn range_ok(buf: &[u8], off: usize, len: usize) -> bool {
    read::range_end(buf, off, len).is_ok()
}

/// Checks that a table of `count` entries of `entsize` bytes at `base` fits in
/// `buf`.
fn table_fits(buf: &[u8], base: usize, count: usize, entsize: usize) -> bool {
    match count.checked_mul(entsize) {
        None => false,
        Some(size) => range_ok(buf, base, size),
    }
}

fn parse_section_header(buf: &[u8], off: usize) -> Result<SectionHeader, Error> {
    // Checked once so that the field offsets below cannot overflow.
    let _end = read::range_end(buf, off, SHDR_SIZE)?;
    Ok(SectionHeader {
        sh_name: read::u32_le(buf, off)?,
        sh_type: read::u32_le(buf, off + 4)?,
        sh_flags: read::u64_le(buf, off + 8)?,
        sh_addr: read::u64_le(buf, off + 16)?,
        sh_offset: read::u64_le(buf, off + 24)?,
        sh_size: read::u64_le(buf, off + 32)?,
        sh_link: read::u32_le(buf, off + 40)?,
        sh_info: read::u32_le(buf, off + 44)?,
        sh_addralign: read::u64_le(buf, off + 48)?,
        sh_entsize: read::u64_le(buf, off + 56)?,
    })
}

fn parse_program_header(buf: &[u8], off: usize) -> Result<ProgramHeader, Error> {
    let _end = read::range_end(buf, off, PHDR_SIZE)?;
    Ok(ProgramHeader {
        p_type: read::u32_le(buf, off)?,
        p_flags: read::u32_le(buf, off + 4)?,
        p_offset: read::u64_le(buf, off + 8)?,
        p_vaddr: read::u64_le(buf, off + 16)?,
        p_paddr: read::u64_le(buf, off + 24)?,
        p_filesz: read::u64_le(buf, off + 32)?,
        p_memsz: read::u64_le(buf, off + 40)?,
        p_align: read::u64_le(buf, off + 48)?,
    })
}

/// Parses and checks the 64-byte file header at the start of `data`.
pub fn parse_file_header(data: &[u8]) -> Result<FileHeader, Error> {
    if data.len() < EHDR_SIZE {
        return Err(Error::Truncated);
    }
    if data[0] != 0x7f || data[1] != b'E' || data[2] != b'L' || data[3] != b'F' {
        return Err(Error::BadMagic);
    }
    let ei_class = data[4];
    if ei_class != ELFCLASS64 {
        return Err(Error::UnsupportedClass);
    }
    let ei_data = data[5];
    if ei_data != ELFDATA2LSB {
        return Err(Error::UnsupportedEncoding);
    }
    let ei_version = data[6];
    if ei_version != EV_CURRENT {
        return Err(Error::UnsupportedVersion);
    }
    Ok(FileHeader {
        ei_class,
        ei_data,
        ei_version,
        ei_osabi: data[7],
        ei_abiversion: data[8],
        e_type: read::u16_le(data, 16)?,
        e_machine: read::u16_le(data, 18)?,
        e_version: read::u32_le(data, 20)?,
        e_entry: read::u64_le(data, 24)?,
        e_phoff: read::u64_le(data, 32)?,
        e_shoff: read::u64_le(data, 40)?,
        e_flags: read::u32_le(data, 48)?,
        e_ehsize: read::u16_le(data, 52)?,
        e_phentsize: read::u16_le(data, 54)?,
        e_phnum: read::u16_le(data, 56)?,
        e_shentsize: read::u16_le(data, 58)?,
        e_shnum: read::u16_le(data, 60)?,
        e_shstrndx: read::u16_le(data, 62)?,
    })
}

impl<'a> Elf<'a> {
    /// Parses the file header and locates the header tables.
    ///
    /// Handles extended numbering: a section count of 0, a string table index
    /// of `SHN_XINDEX` and a program header count of `PN_XNUM` are replaced by
    /// the values stored in section 0.
    pub fn parse(data: &'a [u8]) -> Result<Elf<'a>, Error> {
        let header = parse_file_header(data)?;
        let shoff = to_usize(header.e_shoff)?;
        let phoff = to_usize(header.e_phoff)?;

        // Section header table.
        let mut shnum: usize = 0;
        let mut shstrndx: usize = 0;
        let mut sh0_info: u32 = 0;
        if shoff != 0 {
            if header.e_shentsize as usize != SHDR_SIZE {
                return Err(Error::BadHeaderEntrySize);
            }
            if !range_ok(data, shoff, SHDR_SIZE) {
                return Err(Error::TableOutOfBounds);
            }
            let sh0 = parse_section_header(data, shoff)?;
            sh0_info = sh0.sh_info;
            shnum = if header.e_shnum == 0 {
                to_usize(sh0.sh_size)?
            } else {
                header.e_shnum as usize
            };
            shstrndx = if header.e_shstrndx == SHN_XINDEX {
                sh0.sh_link as usize
            } else {
                header.e_shstrndx as usize
            };
            if !table_fits(data, shoff, shnum, SHDR_SIZE) {
                return Err(Error::TableOutOfBounds);
            }
        }

        // Program header table.
        let mut phnum: usize = 0;
        if phoff != 0 {
            phnum = if header.e_phnum == PN_XNUM && shnum != 0 {
                sh0_info as usize
            } else {
                header.e_phnum as usize
            };
            if phnum != 0 {
                if header.e_phentsize as usize != PHDR_SIZE {
                    return Err(Error::BadHeaderEntrySize);
                }
                if !table_fits(data, phoff, phnum, PHDR_SIZE) {
                    return Err(Error::TableOutOfBounds);
                }
            }
        }

        Ok(Elf {
            data,
            header,
            shoff,
            shnum,
            shstrndx,
            phoff,
            phnum,
        })
    }

    /// The whole file.
    pub fn data(self) -> &'a [u8] {
        self.data
    }

    /// The file header as stored.
    pub fn header(self) -> FileHeader {
        self.header
    }

    /// Number of section headers, including the null section 0.
    pub fn section_count(self) -> usize {
        self.shnum
    }

    /// Index of the section-name string table (0 if there is none).
    pub fn section_name_table_index(self) -> usize {
        self.shstrndx
    }

    /// Number of program headers.
    pub fn program_header_count(self) -> usize {
        self.phnum
    }

    /// Section header `i`.
    pub fn section(self, i: usize) -> Result<SectionHeader, Error> {
        let off = entry_offset(self.data, self.shoff, i, SHDR_SIZE, self.shnum)?;
        parse_section_header(self.data, off)
    }

    /// Program header `i`.
    pub fn program_header(self, i: usize) -> Result<ProgramHeader, Error> {
        let off = entry_offset(self.data, self.phoff, i, PHDR_SIZE, self.phnum)?;
        parse_program_header(self.data, off)
    }

    /// The file bytes of a section. Empty for `SHT_NOBITS`. For a compressed
    /// section these are the compressed bytes, header included.
    pub fn section_data(self, sh: &SectionHeader) -> Result<&'a [u8], Error> {
        if sh.sh_type == SHT_NOBITS {
            return Ok(read::sub(self.data, 0, 0)?);
        }
        Ok(read::sub_u64(self.data, sh.sh_offset, sh.sh_size)?)
    }

    /// The file bytes of a segment (`p_filesz` bytes at `p_offset`).
    pub fn segment_data(self, ph: &ProgramHeader) -> Result<&'a [u8], Error> {
        Ok(read::sub_u64(self.data, ph.p_offset, ph.p_filesz)?)
    }

    /// The section-name string table.
    pub fn section_name_table(self) -> Result<&'a [u8], Error> {
        if self.shstrndx == 0 || self.shstrndx >= self.shnum {
            return Err(Error::NoSectionNameTable);
        }
        let sh = self.section(self.shstrndx)?;
        if sh.sh_type != SHT_STRTAB {
            return Err(Error::NoSectionNameTable);
        }
        self.section_data(&sh)
    }

    /// The name of a section, without its terminating zero byte.
    pub fn section_name(self, sh: &SectionHeader) -> Result<&'a [u8], Error> {
        let table = self.section_name_table()?;
        string_at(table, sh.sh_name as u64)
    }

    /// The index of the first section called `name`, if any. Sections whose
    /// name cannot be read are skipped.
    pub fn section_index_by_name(self, name: &[u8]) -> Result<Option<usize>, Error> {
        let table = self.section_name_table()?;
        self.find_section_named(table, name)
    }

    /// The loop of `section_index_by_name`. Kept separate so that the loop
    /// is at the top level of a function body, which Aeneas requires of a
    /// loop with an early return.
    fn find_section_named(self, table: &[u8], name: &[u8]) -> Result<Option<usize>, Error> {
        let mut i: usize = 0;
        while i < self.shnum {
            let sh = self.section(i)?;
            if name_is(table, sh.sh_name, name) {
                return Ok(Some(i));
            }
            i += 1;
        }
        Ok(None)
    }

    /// The index of the first section of type `sh_type`, if any.
    pub fn section_index_by_type(self, sh_type: u32) -> Result<Option<usize>, Error> {
        let mut i: usize = 0;
        while i < self.shnum {
            let sh = self.section(i)?;
            if sh.sh_type == sh_type {
                return Ok(Some(i));
            }
            i += 1;
        }
        Ok(None)
    }

    /// The index of the first program header of type `p_type`, if any.
    pub fn program_header_index_by_type(self, p_type: u32) -> Result<Option<usize>, Error> {
        let mut i: usize = 0;
        while i < self.phnum {
            let ph = self.program_header(i)?;
            if ph.p_type == p_type {
                return Ok(Some(i));
            }
            i += 1;
        }
        Ok(None)
    }

    /// The compression header of a section with `SHF_COMPRESSED` set, or
    /// `None` if the flag is clear. The data is not decompressed.
    pub fn compression_header(
        self,
        sh: &SectionHeader,
    ) -> Result<Option<CompressionHeader>, Error> {
        if !sh.is_compressed() {
            return Ok(None);
        }
        let d = self.section_data(sh)?;
        if d.len() < CHDR_SIZE {
            return Err(Error::BadCompressionHeader);
        }
        Ok(Some(CompressionHeader {
            ch_type: read::u32_le(d, 0)?,
            ch_size: read::u64_le(d, 8)?,
            ch_addralign: read::u64_le(d, 16)?,
        }))
    }

    /// Translates a virtual address to a file offset through the `PT_LOAD`
    /// segments. `None` if no segment maps the address from file bytes.
    pub fn vaddr_to_offset(self, addr: u64) -> Result<Option<u64>, Error> {
        let mut i: usize = 0;
        while i < self.phnum {
            let ph = self.program_header(i)?;
            if ph.p_type == PT_LOAD && addr >= ph.p_vaddr {
                let delta = addr - ph.p_vaddr;
                if delta < ph.p_filesz {
                    if let Some(off) = ph.p_offset.checked_add(delta) {
                        return Ok(Some(off));
                    }
                }
            }
            i += 1;
        }
        Ok(None)
    }
}

impl core::fmt::Debug for Elf<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Elf")
            .field("len", &self.data.len())
            .field("header", &self.header)
            .field("shnum", &self.shnum)
            .field("shstrndx", &self.shstrndx)
            .field("phnum", &self.phnum)
            .finish()
    }
}
