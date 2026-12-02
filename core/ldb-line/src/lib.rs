//! DWARF line-number programs (`.debug_line`), versions 2 to 5, 32- and
//! 64-bit DWARF, little-endian.
//!
//! `LineProgram::parse` reads one program header from a `.debug_line`
//! section at a given offset. It borrows the section and allocates nothing:
//! the directory and file tables stay in the section and are read on demand
//! by index (`directory`, `file`, `directory_at`, `file_at`). The opcodes are
//! run one at a time by the pure function `LineProgram::step`, which takes the
//! registers and an offset and returns the new registers, the next offset and
//! the row the opcode emitted, if any; the caller drives it and decides what to
//! keep. `LineProgram::find_row` runs a whole program to find the row that
//! covers an address. `next_unit_offset` moves from one program to the next.
//!
//! Offsets taken and returned by `LineProgram` methods are relative to the
//! start of the program's unit (its `unit_length` field), not to the section.
//!
//! Every offset, length, count and opcode is untrusted. No function here
//! panics: each access is bounds-checked, arithmetic on file values is checked
//! except where the DWARF semantics are modular (see `program`), and failures
//! come back as `Error`.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`: plain
//! `while` loops, at most one loop per function and at the top of its body,
//! loops that carry only plain values, `Copy` structs passed by value.

pub mod consts;
pub mod program;

use consts::*;
use ldb_bytes::{leb128, read};

pub use program::{Registers, Step};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A read went past the end of the unit, the header or the section, or an
    /// offset computation overflowed.
    Truncated,
    /// `unit_length` holds a reserved value (0xfffffff0 to 0xfffffffe).
    BadUnitLength,
    /// The version is not 2, 3, 4 or 5.
    UnsupportedVersion,
    /// `header_length` points past the end of the unit.
    BadHeaderLength,
    /// A DWARF 5 entry format uses a form this parser does not accept.
    UnsupportedForm,
    /// A DWARF 5 entry format is inconsistent (no fields but entries).
    BadEntryFormat,
    /// A directory or file index is past the end of its table.
    IndexOutOfRange,
    /// A string offset is outside its string section, or the string has no
    /// terminating zero byte.
    BadString,
    /// A LEB128 number does not fit in 64 bits.
    Leb128Overflow,
    /// A special opcode or `DW_LNS_const_add_pc` met a `line_range` of 0.
    BadLineRange,
    /// `DW_LNE_set_address` with an operand of 0 or more than 8 bytes.
    BadExtendedOpcode,
    /// A file value does not fit in this host's `usize`.
    ValueTooLarge,
    /// An opcode did not advance the offset. `step` never does this; the
    /// check in loops makes their termination evident.
    NoProgress,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// Maps a LEB128 error. Not a second `From` impl: Aeneas names trait impls
/// after the source type's last path segment, and `read::Error` and
/// `leb128::Error` would clash.
fn leb_error(e: leb128::Error) -> Error {
    match e {
        leb128::Error::Truncated => Error::Truncated,
        leb128::Error::Overflow => Error::Leb128Overflow,
    }
}

/// Where a string of a directory or file entry lives. Plain values only, so
/// entries can be carried through loops; `LineProgram::string` resolves them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrRef {
    /// No path was given (a DWARF 5 entry format without `DW_LNCT_path`, or
    /// a path in a form that is not a string).
    Absent,
    /// Inline bytes: offset in the unit and length, without the zero byte.
    Inline(usize, usize),
    /// `DW_FORM_line_strp`: offset into `.debug_line_str`.
    LineStrp(u64),
    /// `DW_FORM_strp`: offset into `.debug_str`.
    Strp(u64),
    /// `DW_FORM_strx*`: index into `.debug_str_offsets`, relative to the
    /// unit's `DW_AT_str_offsets_base`, which only `.debug_info` knows.
    Strx(u64),
}

/// A directory or file entry. Directory entries of DWARF 2 to 4 have only a
/// path; the other fields are 0 there.
///
/// `PartialEq` is written out: the derived one calls `PartialEq` for
/// `Option`, which Aeneas does not model.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub path: StrRef,
    pub directory_index: u64,
    pub timestamp: u64,
    pub size: u64,
    /// Offset in the unit of the 16-byte MD5 digest, if present.
    pub md5: Option<usize>,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Entry) -> bool {
        let md5_eq = match (self.md5, other.md5) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        md5_eq
            && self.path == other.path
            && self.directory_index == other.directory_index
            && self.timestamp == other.timestamp
            && self.size == other.size
    }
}

impl Eq for Entry {}

const EMPTY_ENTRY: Entry = Entry {
    path: StrRef::Absent,
    directory_index: 0,
    timestamp: 0,
    size: 0,
    md5: None,
};

/// The extent of a unit in a section: everything `unit_length` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitBounds {
    /// 4 for 32-bit DWARF, 8 for 64-bit DWARF.
    pub offset_size: u8,
    /// Size of the `unit_length` field: 4 or 12.
    pub length_size: usize,
    /// Total size of the unit, `unit_length` field included.
    pub total: usize,
}

/// The fields of a line program header, and where its tables are. Offsets
/// are relative to the start of the unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineHeader {
    /// Offset of the unit in the section.
    pub unit_offset: usize,
    /// Offset in the section just past the unit: where the next one starts.
    pub unit_end: usize,
    pub offset_size: u8,
    pub version: u16,
    /// From the header in DWARF 5; 0 (unknown) before.
    pub address_size: u8,
    pub segment_selector_size: u8,
    pub header_length: u64,
    pub minimum_instruction_length: u8,
    /// As stored; 1 before DWARF 4. A stored 0 is treated as 1.
    pub maximum_operations_per_instruction: u8,
    pub default_is_stmt: bool,
    pub line_base: i8,
    pub line_range: u8,
    pub opcode_base: u8,
    /// Offset of `standard_opcode_lengths` (`opcode_base - 1` bytes).
    pub standard_opcode_lengths: usize,
    /// DWARF 5: offset and count of the directory entry format pairs.
    pub directory_format: usize,
    pub directory_format_count: u8,
    /// Offset of the first directory entry and number of entries.
    pub directories: usize,
    pub directory_count: u64,
    /// DWARF 5: offset and count of the file entry format pairs.
    pub file_format: usize,
    pub file_format_count: u8,
    /// Offset of the first file entry and number of entries in the header.
    pub files: usize,
    pub file_count: u64,
    /// Offset of the first opcode: just past the header.
    pub program_offset: usize,
}

/// One line-number program: its unit, its parsed header, and the string
/// sections DWARF 5 entries may point into.
#[derive(Debug, Clone, Copy)]
pub struct LineProgram<'a> {
    unit: &'a [u8],
    debug_line_str: &'a [u8],
    debug_str: &'a [u8],
    header: LineHeader,
}

/// A decoded attribute value of a DWARF 5 entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value {
    Num(u64),
    Str(StrRef),
    /// Offset and length of a block or `data16`.
    Bytes(usize, usize),
}

// ---------------------------------------------------------------- helpers

fn add(a: usize, b: usize) -> Result<usize, Error> {
    match a.checked_add(b) {
        Some(x) => Ok(x),
        None => Err(Error::Truncated),
    }
}

fn to_usize(v: u64) -> Result<usize, Error> {
    match read::usize_from_u64(v) {
        Ok(x) => Ok(x),
        Err(_) => Err(Error::ValueTooLarge),
    }
}

pub(crate) fn uleb(buf: &[u8], off: usize) -> Result<(u64, usize), Error> {
    match leb128::read_unsigned(buf, off) {
        Ok(x) => Ok(x),
        Err(e) => Err(leb_error(e)),
    }
}

pub(crate) fn sleb(buf: &[u8], off: usize) -> Result<(i64, usize), Error> {
    match leb128::read_signed(buf, off) {
        Ok(x) => Ok(x),
        Err(e) => Err(leb_error(e)),
    }
}

/// Reads an `n`-byte little-endian unsigned number, `n` at most 8.
pub(crate) fn uint_le(buf: &[u8], off: usize, n: usize) -> Result<u64, Error> {
    if n > 8 {
        return Err(Error::BadExtendedOpcode);
    }
    uint_le_bytes(buf, off, n)
}

/// The loop of `uint_le`, in its own function: Aeneas rejects an early
/// `return` before a loop whose body uses `?`.
fn uint_le_bytes(buf: &[u8], off: usize, n: usize) -> Result<u64, Error> {
    let mut v: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < 8 {
        let b = read::u8_at(buf, add(off, i)?)?;
        v |= (b as u64) << (8 * i as u32);
        i += 1;
    }
    Ok(v)
}

/// Reads a section offset of `offset_size` (4 or 8) bytes.
fn offset_at(buf: &[u8], off: usize, offset_size: u8) -> Result<u64, Error> {
    if offset_size == 8 {
        Ok(read::u64_le(buf, off)?)
    } else {
        Ok(read::u32_le(buf, off)? as u64)
    }
}

/// Offset just past the zero-terminated string at `off`.
fn cstr_end(buf: &[u8], off: usize) -> Result<usize, Error> {
    let len = read::cstr_at(buf, off)?.len();
    add(add(off, len)?, 1)
}

/// Skips `n` ULEB128 numbers starting at `off`.
pub(crate) fn skip_ulebs(buf: &[u8], off: usize, n: u8) -> Result<usize, Error> {
    let mut p = off;
    let mut i: u8 = 0;
    while i < n {
        let (_v, q) = uleb(buf, p)?;
        p = q;
        i += 1;
    }
    Ok(p)
}

/// Reads the `unit_length` field at `offset` and checks that the unit lies
/// inside `section`.
pub fn unit_bounds(section: &[u8], offset: usize) -> Result<UnitBounds, Error> {
    let len32 = read::u32_le(section, offset)?;
    let (offset_size, length_size, length) = if len32 == 0xffff_ffff {
        (8u8, 12usize, read::u64_le(section, add(offset, 4)?)?)
    } else if len32 >= 0xffff_fff0 {
        return Err(Error::BadUnitLength);
    } else {
        (4u8, 4usize, len32 as u64)
    };
    let total = add(to_usize(length)?, length_size)?;
    let _end = read::range_end(section, offset, total)?;
    Ok(UnitBounds {
        offset_size,
        length_size,
        total,
    })
}

/// The offset in `section` of the unit after the one at `offset`. Reads only
/// `unit_length`, so it also skips units whose header is malformed.
pub fn next_unit_offset(section: &[u8], offset: usize) -> Result<usize, Error> {
    let b = unit_bounds(section, offset)?;
    add(offset, b.total)
}

// ------------------------------------------------- DWARF 2-4 entry tables

/// Counts the zero-terminated directory names at `off`, up to the empty
/// name that ends the list. Returns the count and the offset past the end.
fn v4_count_dirs(hdr: &[u8], off: usize) -> Result<(u64, usize), Error> {
    let mut p = off;
    let mut n: u64 = 0;
    while p < hdr.len() {
        if hdr[p] == 0 {
            return Ok((n, p + 1));
        }
        let q = cstr_end(hdr, p)?;
        if q <= p {
            return Err(Error::NoProgress);
        }
        p = q;
        n = match n.checked_add(1) {
            Some(x) => x,
            None => return Err(Error::Truncated),
        };
    }
    Err(Error::Truncated)
}

/// Offset past a DWARF 2-4 file entry: name, directory, time, length.
fn v4_file_end(buf: &[u8], off: usize) -> Result<usize, Error> {
    let p = cstr_end(buf, off)?;
    skip_ulebs(buf, p, 3)
}

/// Parses a DWARF 2-4 file entry (also the operand of `DW_LNE_define_file`).
fn v4_file_entry(buf: &[u8], off: usize) -> Result<Entry, Error> {
    let len = read::cstr_at(buf, off)?.len();
    let p = add(add(off, len)?, 1)?;
    let (dir, p) = uleb(buf, p)?;
    let (time, p) = uleb(buf, p)?;
    let (size, _p) = uleb(buf, p)?;
    Ok(Entry {
        path: StrRef::Inline(off, len),
        directory_index: dir,
        timestamp: time,
        size,
        md5: None,
    })
}

/// Counts the file entries at `off`, up to the zero byte that ends the list.
fn v4_count_files(hdr: &[u8], off: usize) -> Result<(u64, usize), Error> {
    let mut p = off;
    let mut n: u64 = 0;
    while p < hdr.len() {
        if hdr[p] == 0 {
            return Ok((n, p + 1));
        }
        let q = v4_file_end(hdr, p)?;
        if q <= p {
            return Err(Error::NoProgress);
        }
        p = q;
        n = match n.checked_add(1) {
            Some(x) => x,
            None => return Err(Error::Truncated),
        };
    }
    Err(Error::Truncated)
}

/// Offset of the `n`th zero-terminated string from `off`.
fn v4_nth_dir(buf: &[u8], off: usize, n: u64) -> Result<usize, Error> {
    let mut p = off;
    let mut i: u64 = 0;
    while i < n {
        p = cstr_end(buf, p)?;
        i += 1;
    }
    Ok(p)
}

/// Offset of the `n`th DWARF 2-4 file entry from `off`.
fn v4_nth_file(buf: &[u8], off: usize, n: u64) -> Result<usize, Error> {
    let mut p = off;
    let mut i: u64 = 0;
    while i < n {
        p = v4_file_end(buf, p)?;
        i += 1;
    }
    Ok(p)
}

// ------------------------------------------------- DWARF 5 entry tables

/// True for the forms accepted in entry formats. All of them occupy at
/// least one byte, so every entry with at least one field does too.
fn form_supported(form: u64) -> bool {
    form == DW_FORM_STRING
        || form == DW_FORM_LINE_STRP
        || form == DW_FORM_STRP
        || form == DW_FORM_UDATA
        || form == DW_FORM_SDATA
        || form == DW_FORM_DATA1
        || form == DW_FORM_DATA2
        || form == DW_FORM_DATA4
        || form == DW_FORM_DATA8
        || form == DW_FORM_DATA16
        || form == DW_FORM_BLOCK
        || form == DW_FORM_BLOCK1
        || form == DW_FORM_BLOCK2
        || form == DW_FORM_BLOCK4
        || form == DW_FORM_STRX
        || form == DW_FORM_STRX1
        || form == DW_FORM_STRX2
        || form == DW_FORM_STRX3
        || form == DW_FORM_STRX4
}

/// Checks `count` (content type, form) pairs at `off`; returns the offset
/// past them.
fn check_format(hdr: &[u8], off: usize, count: u8) -> Result<usize, Error> {
    let mut p = off;
    let mut i: u8 = 0;
    while i < count {
        let (_ct, q) = uleb(hdr, p)?;
        let (form, q) = uleb(hdr, q)?;
        if !form_supported(form) {
            return Err(Error::UnsupportedForm);
        }
        p = q;
        i += 1;
    }
    Ok(p)
}

/// A block of `len` bytes at `off`: its value and the offset past it.
fn block(buf: &[u8], off: usize, len: usize) -> Result<(Value, usize), Error> {
    let end = read::range_end(buf, off, len)?;
    Ok((Value::Bytes(off, len), end))
}

/// Reads a value of `form` at `off`.
fn read_form(buf: &[u8], off: usize, form: u64, offset_size: u8) -> Result<(Value, usize), Error> {
    if form == DW_FORM_STRING {
        let len = read::cstr_at(buf, off)?.len();
        let end = add(add(off, len)?, 1)?;
        Ok((Value::Str(StrRef::Inline(off, len)), end))
    } else if form == DW_FORM_LINE_STRP || form == DW_FORM_STRP {
        let v = offset_at(buf, off, offset_size)?;
        let end = add(off, offset_size as usize)?;
        if form == DW_FORM_LINE_STRP {
            Ok((Value::Str(StrRef::LineStrp(v)), end))
        } else {
            Ok((Value::Str(StrRef::Strp(v)), end))
        }
    } else if form == DW_FORM_UDATA {
        let (v, end) = uleb(buf, off)?;
        Ok((Value::Num(v), end))
    } else if form == DW_FORM_SDATA {
        let (v, end) = sleb(buf, off)?;
        Ok((Value::Num(v as u64), end))
    } else if form == DW_FORM_DATA1 {
        Ok((Value::Num(read::u8_at(buf, off)? as u64), add(off, 1)?))
    } else if form == DW_FORM_DATA2 {
        Ok((Value::Num(read::u16_le(buf, off)? as u64), add(off, 2)?))
    } else if form == DW_FORM_DATA4 {
        Ok((Value::Num(read::u32_le(buf, off)? as u64), add(off, 4)?))
    } else if form == DW_FORM_DATA8 {
        Ok((Value::Num(read::u64_le(buf, off)?), add(off, 8)?))
    } else if form == DW_FORM_DATA16 {
        block(buf, off, 16)
    } else if form == DW_FORM_BLOCK {
        let (len, p) = uleb(buf, off)?;
        block(buf, p, to_usize(len)?)
    } else if form == DW_FORM_BLOCK1 {
        let len = read::u8_at(buf, off)?;
        block(buf, add(off, 1)?, len as usize)
    } else if form == DW_FORM_BLOCK2 {
        let len = read::u16_le(buf, off)?;
        block(buf, add(off, 2)?, len as usize)
    } else if form == DW_FORM_BLOCK4 {
        let len = read::u32_le(buf, off)?;
        block(buf, add(off, 4)?, to_usize(len as u64)?)
    } else if form == DW_FORM_STRX {
        let (v, end) = uleb(buf, off)?;
        Ok((Value::Str(StrRef::Strx(v)), end))
    } else if form == DW_FORM_STRX1 {
        Ok((
            Value::Str(StrRef::Strx(uint_le(buf, off, 1)?)),
            add(off, 1)?,
        ))
    } else if form == DW_FORM_STRX2 {
        Ok((
            Value::Str(StrRef::Strx(uint_le(buf, off, 2)?)),
            add(off, 2)?,
        ))
    } else if form == DW_FORM_STRX3 {
        Ok((
            Value::Str(StrRef::Strx(uint_le(buf, off, 3)?)),
            add(off, 3)?,
        ))
    } else if form == DW_FORM_STRX4 {
        Ok((
            Value::Str(StrRef::Strx(uint_le(buf, off, 4)?)),
            add(off, 4)?,
        ))
    } else {
        Err(Error::UnsupportedForm)
    }
}

/// Stores a value of content type `ct` in an entry. Values of a kind that
/// does not fit the content type, and unknown content types, are ignored.
fn apply(e: Entry, ct: u64, v: Value) -> Entry {
    let mut r = e;
    match v {
        Value::Str(s) => {
            if ct == DW_LNCT_PATH {
                r.path = s;
            }
        }
        Value::Num(n) => {
            if ct == DW_LNCT_DIRECTORY_INDEX {
                r.directory_index = n;
            } else if ct == DW_LNCT_TIMESTAMP {
                r.timestamp = n;
            } else if ct == DW_LNCT_SIZE {
                r.size = n;
            }
        }
        Value::Bytes(off, len) => {
            if ct == DW_LNCT_MD5 && len == 16 {
                r.md5 = Some(off);
            }
        }
    }
    r
}

/// Parses one DWARF 5 entry at `off` with the `fmt_count` format pairs at
/// `fmt`. Returns the entry and the offset past it.
fn v5_entry(
    buf: &[u8],
    offset_size: u8,
    fmt: usize,
    fmt_count: u8,
    off: usize,
) -> Result<(Entry, usize), Error> {
    let mut e = EMPTY_ENTRY;
    let mut f = fmt;
    let mut p = off;
    let mut i: u8 = 0;
    while i < fmt_count {
        let (ct, g) = uleb(buf, f)?;
        let (form, g) = uleb(buf, g)?;
        let (v, q) = read_form(buf, p, form, offset_size)?;
        e = apply(e, ct, v);
        f = g;
        p = q;
        i += 1;
    }
    Ok((e, p))
}

/// Offset of the `n`th DWARF 5 entry from `off`.
fn v5_nth_entry(
    buf: &[u8],
    offset_size: u8,
    fmt: usize,
    fmt_count: u8,
    off: usize,
    n: u64,
) -> Result<usize, Error> {
    let mut p = off;
    let mut i: u64 = 0;
    while i < n {
        let (_e, q) = v5_entry(buf, offset_size, fmt, fmt_count, p)?;
        if q <= p {
            return Err(Error::NoProgress);
        }
        p = q;
        i += 1;
    }
    Ok(p)
}

/// Parses a DWARF 5 entry list header: format count, format pairs, entry
/// count, entries. Returns (format offset, format count, entries offset,
/// entry count, offset past the entries).
fn v5_list(
    hdr: &[u8],
    offset_size: u8,
    off: usize,
) -> Result<(usize, u8, usize, u64, usize), Error> {
    let fmt_count = read::u8_at(hdr, off)?;
    let fmt = add(off, 1)?;
    let p = check_format(hdr, fmt, fmt_count)?;
    let (count, entries) = uleb(hdr, p)?;
    if count != 0 && fmt_count == 0 {
        return Err(Error::BadEntryFormat);
    }
    // Every entry occupies at least one byte.
    if entries > hdr.len() || count > (hdr.len() - entries) as u64 {
        return Err(Error::Truncated);
    }
    let end = v5_nth_entry(hdr, offset_size, fmt, fmt_count, entries, count)?;
    Ok((fmt, fmt_count, entries, count, end))
}

// ------------------------------------------------------------- the header

/// The version and the DWARF 5 address and segment selector sizes, read at
/// `pos` (just past `unit_length`); returns them and the offset of
/// `header_length`.
#[allow(clippy::manual_range_contains)]
fn header_start(unit: &[u8], pos: usize) -> Result<(u16, u8, u8, usize), Error> {
    let version = read::u16_le(unit, pos)?;
    // Not `(2..=5).contains(..)`: Aeneas has no model of `RangeInclusive`.
    // Not `let bad = a || b; if bad`: that translates to Lean that does not
    // typecheck (see docs/aeneas-notes.md).
    if version < 2 || version > 5 {
        return Err(Error::UnsupportedVersion);
    }
    // The `u16` read succeeded, so these cannot overflow.
    let p = pos + 2;
    if version >= 5 {
        let address_size = read::u8_at(unit, p)?;
        let segment_selector_size = read::u8_at(unit, p + 1)?;
        return Ok((version, address_size, segment_selector_size, p + 2));
    }
    Ok((version, 0, 0, p))
}

/// The fixed-size fields that follow `header_length`.
struct Fields {
    minimum_instruction_length: u8,
    maximum_operations_per_instruction: u8,
    default_is_stmt: bool,
    line_base: i8,
    line_range: u8,
    opcode_base: u8,
    standard_opcode_lengths: usize,
    /// Offset just past `standard_opcode_lengths`.
    end: usize,
}

/// Reads the fixed-size fields at `pos` in the header `hdr`.
fn header_fields(hdr: &[u8], pos: usize, version: u16) -> Result<Fields, Error> {
    let minimum_instruction_length = read::u8_at(hdr, pos)?;
    let mut p = pos + 1;
    let mut maximum_operations_per_instruction: u8 = 1;
    if version >= 4 {
        maximum_operations_per_instruction = read::u8_at(hdr, p)?;
        p += 1;
    }
    let default_is_stmt = read::u8_at(hdr, p)? != 0;
    let line_base = read::u8_at(hdr, p + 1)? as i8;
    let line_range = read::u8_at(hdr, p + 2)?;
    let opcode_base = read::u8_at(hdr, p + 3)?;
    let standard_opcode_lengths = p + 4;
    let nstd: usize = if opcode_base == 0 {
        0
    } else {
        (opcode_base - 1) as usize
    };
    let end = read::range_end(hdr, standard_opcode_lengths, nstd)?;
    Ok(Fields {
        minimum_instruction_length,
        maximum_operations_per_instruction,
        default_is_stmt,
        line_base,
        line_range,
        opcode_base,
        standard_opcode_lengths,
        end,
    })
}

/// Where the directory and file tables are, and their sizes.
struct Tables {
    directory_format: usize,
    directory_format_count: u8,
    directories: usize,
    directory_count: u64,
    file_format: usize,
    file_format_count: u8,
    files: usize,
    file_count: u64,
}

/// Reads the directory and file tables that start at `pos` in `hdr`.
fn header_tables(hdr: &[u8], version: u16, offset_size: u8, pos: usize) -> Result<Tables, Error> {
    if version >= 5 {
        let (df, dfc, d, dc, p) = v5_list(hdr, offset_size, pos)?;
        let (ff, ffc, f, fc, _p) = v5_list(hdr, offset_size, p)?;
        Ok(Tables {
            directory_format: df,
            directory_format_count: dfc,
            directories: d,
            directory_count: dc,
            file_format: ff,
            file_format_count: ffc,
            files: f,
            file_count: fc,
        })
    } else {
        let (dc, p) = v4_count_dirs(hdr, pos)?;
        let (fc, _p) = v4_count_files(hdr, p)?;
        Ok(Tables {
            directory_format: 0,
            directory_format_count: 0,
            directories: pos,
            directory_count: dc,
            file_format: 0,
            file_format_count: 0,
            files: p,
            file_count: fc,
        })
    }
}

/// Parses the header of the unit `unit` (which starts with `unit_length`).
/// Split into `header_start`, `header_fields` and `header_tables` to keep
/// each translated function small for the proofs.
fn parse_header(unit: &[u8], b: UnitBounds, unit_offset: usize) -> Result<LineHeader, Error> {
    let offset_size = b.offset_size;
    let (version, address_size, segment_selector_size, pos) = header_start(unit, b.length_size)?;
    let header_length = offset_at(unit, pos, offset_size)?;
    // Checked: `offset_at` reads 4 bytes for any `offset_size` but 8, so for
    // an `offset_size` other than 4 or 8 a plain `+` could overflow.
    let pos = add(pos, offset_size as usize)?;
    let program_offset = match to_usize(header_length) {
        Ok(hl) => match pos.checked_add(hl) {
            Some(x) => x,
            None => return Err(Error::BadHeaderLength),
        },
        Err(_) => return Err(Error::BadHeaderLength),
    };
    if program_offset > unit.len() {
        return Err(Error::BadHeaderLength);
    }
    // The rest of the header is read from `hdr`, so it cannot run into the
    // program.
    let hdr = &unit[..program_offset];
    let f = header_fields(hdr, pos, version)?;
    let unit_end = add(unit_offset, b.total)?;
    let t = header_tables(hdr, version, offset_size, f.end)?;
    Ok(LineHeader {
        unit_offset,
        unit_end,
        offset_size,
        version,
        address_size,
        segment_selector_size,
        header_length,
        minimum_instruction_length: f.minimum_instruction_length,
        maximum_operations_per_instruction: f.maximum_operations_per_instruction,
        default_is_stmt: f.default_is_stmt,
        line_base: f.line_base,
        line_range: f.line_range,
        opcode_base: f.opcode_base,
        standard_opcode_lengths: f.standard_opcode_lengths,
        directory_format: t.directory_format,
        directory_format_count: t.directory_format_count,
        directories: t.directories,
        directory_count: t.directory_count,
        file_format: t.file_format,
        file_format_count: t.file_format_count,
        files: t.files,
        file_count: t.file_count,
        program_offset,
    })
}

impl<'a> LineProgram<'a> {
    /// Parses the line program header at `offset` in `section` (the contents
    /// of `.debug_line`). `debug_line_str` and `debug_str` are the contents of
    /// those sections, used only to resolve DWARF 5 string forms; pass empty
    /// slices if they are absent.
    pub fn parse(
        section: &'a [u8],
        offset: usize,
        debug_line_str: &'a [u8],
        debug_str: &'a [u8],
    ) -> Result<LineProgram<'a>, Error> {
        let b = unit_bounds(section, offset)?;
        let unit = read::sub(section, offset, b.total)?;
        let header = parse_header(unit, b, offset)?;
        Ok(LineProgram {
            unit,
            debug_line_str,
            debug_str,
            header,
        })
    }

    /// The parsed header.
    pub fn header(self) -> LineHeader {
        self.header
    }

    /// The bytes of the unit, from its `unit_length` field to its end.
    pub fn unit(self) -> &'a [u8] {
        self.unit
    }

    /// Offset in the section of the next unit.
    pub fn next_unit_offset(self) -> usize {
        self.header.unit_end
    }

    /// Offset in the unit of the first opcode.
    pub fn program_offset(self) -> usize {
        self.header.program_offset
    }

    /// Offset in the unit just past the last opcode.
    pub fn program_end(self) -> usize {
        self.unit.len()
    }

    /// The number of ULEB128 operands of standard opcode `opcode`, as the
    /// header declares; `None` if `opcode` is not a standard opcode here.
    pub fn standard_opcode_length(self, opcode: u8) -> Option<u8> {
        if opcode == 0 || opcode >= self.header.opcode_base {
            return None;
        }
        match self
            .header
            .standard_opcode_lengths
            .checked_add((opcode - 1) as usize)
        {
            Some(i) => {
                if i < self.unit.len() {
                    Some(self.unit[i])
                } else {
                    None
                }
            }
            None => None,
        }
    }

    /// The registers at the start of every sequence.
    pub fn initial_registers(self) -> Registers {
        Registers::initial(self.header.default_is_stmt)
    }

    /// The directory at position `pos` (from 0) of the header's list.
    pub fn directory_at(self, pos: u64) -> Result<Entry, Error> {
        let h = self.header;
        if pos >= h.directory_count {
            return Err(Error::IndexOutOfRange);
        }
        if h.version >= 5 {
            let off = v5_nth_entry(
                self.unit,
                h.offset_size,
                h.directory_format,
                h.directory_format_count,
                h.directories,
                pos,
            )?;
            let (e, _p) = v5_entry(
                self.unit,
                h.offset_size,
                h.directory_format,
                h.directory_format_count,
                off,
            )?;
            Ok(e)
        } else {
            let off = v4_nth_dir(self.unit, h.directories, pos)?;
            let len = read::cstr_at(self.unit, off)?.len();
            let mut e = EMPTY_ENTRY;
            e.path = StrRef::Inline(off, len);
            Ok(e)
        }
    }

    /// The file at position `pos` (from 0) of the header's list.
    pub fn file_at(self, pos: u64) -> Result<Entry, Error> {
        let h = self.header;
        if pos >= h.file_count {
            return Err(Error::IndexOutOfRange);
        }
        if h.version >= 5 {
            let off = v5_nth_entry(
                self.unit,
                h.offset_size,
                h.file_format,
                h.file_format_count,
                h.files,
                pos,
            )?;
            let (e, _p) = v5_entry(
                self.unit,
                h.offset_size,
                h.file_format,
                h.file_format_count,
                off,
            )?;
            Ok(e)
        } else {
            let off = v4_nth_file(self.unit, h.files, pos)?;
            v4_file_entry(self.unit, off)
        }
    }

    /// The directory entry at offset `off` in the unit, and the offset of
    /// the next one. Walking from `header().directories` `directory_count`
    /// times visits the table in linear time (`directory_at(i)` is O(i)).
    pub fn directory_entry(self, off: usize) -> Result<(Entry, usize), Error> {
        let h = self.header;
        if h.version >= 5 {
            v5_entry(
                self.unit,
                h.offset_size,
                h.directory_format,
                h.directory_format_count,
                off,
            )
        } else {
            let len = read::cstr_at(self.unit, off)?.len();
            let mut e = EMPTY_ENTRY;
            e.path = StrRef::Inline(off, len);
            Ok((e, add(add(off, len)?, 1)?))
        }
    }

    /// The file entry at offset `off` in the unit, and the offset of the
    /// next one. Walking from `header().files` `file_count` times visits the
    /// table in linear time (`file_at(i)` is O(i)).
    pub fn file_entry(self, off: usize) -> Result<(Entry, usize), Error> {
        let h = self.header;
        if h.version >= 5 {
            v5_entry(
                self.unit,
                h.offset_size,
                h.file_format,
                h.file_format_count,
                off,
            )
        } else {
            let e = v4_file_entry(self.unit, off)?;
            Ok((e, v4_file_end(self.unit, off)?))
        }
    }

    /// The directory with DWARF index `index`, as used by `Entry::directory_index`.
    /// In DWARF 5 that is the position in the list. Before DWARF 5, index 0
    /// is the compilation directory, which the line program does not record
    /// (it is `DW_AT_comp_dir` of the unit): the result is then `None`; and
    /// index `n > 0` is position `n - 1`.
    pub fn directory(self, index: u64) -> Result<Option<Entry>, Error> {
        if self.header.version >= 5 {
            return Ok(Some(self.directory_at(index)?));
        }
        if index == 0 {
            return Ok(None);
        }
        Ok(Some(self.directory_at(index - 1)?))
    }

    /// The file with DWARF index `index`, as held by the `file` register. In
    /// DWARF 5 that is the position in the list. Before DWARF 5 file `n` is
    /// position `n - 1`, and numbers past the header's list name the files
    /// added by `DW_LNE_define_file`, in program order (the whole program is
    /// searched, whatever the position of the row that uses the number).
    pub fn file(self, index: u64) -> Result<Entry, Error> {
        let h = self.header;
        if h.version >= 5 {
            return self.file_at(index);
        }
        if index == 0 {
            return Err(Error::IndexOutOfRange);
        }
        let pos = index - 1;
        if pos < h.file_count {
            return self.file_at(pos);
        }
        match self.find_define_file(pos - h.file_count)? {
            Some(off) => v4_file_entry(self.unit, off),
            None => Err(Error::IndexOutOfRange),
        }
    }

    /// Resolves an entry's string. `Ok(None)` for `StrRef::Absent` and for
    /// `StrRef::Strx`, which needs `.debug_str_offsets` to resolve.
    pub fn string(self, s: StrRef) -> Result<Option<&'a [u8]>, Error> {
        match s {
            StrRef::Absent => Ok(None),
            StrRef::Strx(_) => Ok(None),
            StrRef::Inline(off, len) => Ok(Some(read::sub(self.unit, off, len)?)),
            StrRef::LineStrp(off) => Ok(Some(string_in(self.debug_line_str, off)?)),
            StrRef::Strp(off) => Ok(Some(string_in(self.debug_str, off)?)),
        }
    }

    /// The 16-byte MD5 digest of an entry, if it has one.
    pub fn md5(self, e: Entry) -> Result<Option<&'a [u8]>, Error> {
        match e.md5 {
            None => Ok(None),
            Some(off) => Ok(Some(read::sub(self.unit, off, 16)?)),
        }
    }
}

/// The zero-terminated string at `off` in a string section.
fn string_in(table: &[u8], off: u64) -> Result<&[u8], Error> {
    let o = match read::usize_from_u64(off) {
        Ok(x) => x,
        Err(_) => return Err(Error::BadString),
    };
    match read::cstr_at(table, o) {
        Ok(s) => Ok(s),
        Err(_) => Err(Error::BadString),
    }
}
