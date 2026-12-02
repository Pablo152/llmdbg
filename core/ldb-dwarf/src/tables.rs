//! The sections attribute values point into: string tables, string offset
//! tables, the address table, and the headers of the v5 range and location
//! list tables.

use crate::form::{AttrValue, Encoding};
use crate::unit::{initial_length_at, read_offset};
use crate::{add, add64, address_size_ok, read_uint, to_usize, Error};
use ldb_bytes::read;

/// The DWARF sections of one object file (or one `.dwo` file), as found by
/// the caller. A missing section is an empty slice. For a `.dwo` file, pass
/// the `.dwo` sections (`.debug_info.dwo` as `info`, ...) and the skeleton
/// file's `.debug_addr` as `addr`.
#[derive(Debug, Clone, Copy)]
pub struct Sections<'a> {
    pub info: &'a [u8],
    pub abbrev: &'a [u8],
    pub str: &'a [u8],
    pub line_str: &'a [u8],
    pub str_offsets: &'a [u8],
    pub addr: &'a [u8],
    pub rnglists: &'a [u8],
    pub ranges: &'a [u8],
    pub loclists: &'a [u8],
    pub loc: &'a [u8],
    /// `.debug_str` of the supplementary or dwz alternate file, for
    /// `DW_FORM_strp_sup` and `DW_FORM_GNU_strp_alt`.
    pub sup_str: &'a [u8],
}

/// Returns the zero-terminated string at `off` in a string section, without
/// its zero byte.
pub fn string_at(sec: &[u8], off: u64) -> Result<&[u8], Error> {
    let o = match read::usize_from_u64(off) {
        Ok(x) => x,
        Err(_) => return Err(Error::BadString),
    };
    match read::cstr_at(sec, o) {
        Ok(s) => Ok(s),
        Err(_) => Err(Error::BadString),
    }
}

/// Offset of entry `index` of `size`-byte entries in a table at `base`,
/// checked to lie inside `sec`.
fn entry_off(sec: &[u8], base: u64, index: u64, size: u8) -> Result<usize, Error> {
    let rel = match index.checked_mul(size as u64) {
        Some(r) => r,
        None => return Err(Error::BadOffset),
    };
    let pos = match base.checked_add(rel) {
        Some(p) => p,
        None => return Err(Error::BadOffset),
    };
    let p = match read::usize_from_u64(pos) {
        Ok(p) => p,
        Err(_) => return Err(Error::BadOffset),
    };
    match read::range_end(sec, p, size as usize) {
        Ok(_) => Ok(p),
        Err(_) => Err(Error::BadOffset),
    }
}

/// The `.debug_str` offset stored at `index` in a `.debug_str_offsets`
/// contribution whose entries start at `base` (`DW_AT_str_offsets_base`).
pub fn str_offset(str_offsets: &[u8], offset_size: u8, base: u64, index: u64) -> Result<u64, Error> {
    let p = entry_off(str_offsets, base, index, offset_size)?;
    read_offset(str_offsets, p, offset_size)
}

/// The address stored at `index` in a `.debug_addr` contribution whose
/// entries start at `base` (`DW_AT_addr_base`).
pub fn address(addr: &[u8], address_size: u8, base: u64, index: u64) -> Result<u64, Error> {
    if !address_size_ok(address_size) {
        return Err(Error::UnsupportedAddressSize);
    }
    let p = entry_off(addr, base, index, address_size)?;
    read_uint(addr, p, address_size)
}

/// The section offset of list `index` in a `.debug_rnglists` or
/// `.debug_loclists` table whose offset array starts at `base`
/// (`DW_AT_rnglists_base`, `DW_AT_loclists_base`). The stored offsets are
/// relative to `base`.
pub fn list_offset(sec: &[u8], offset_size: u8, base: u64, index: u64) -> Result<u64, Error> {
    let p = entry_off(sec, base, index, offset_size)?;
    let rel = read_offset(sec, p, offset_size)?;
    add64(base, rel)
}

/// Resolves a string-class attribute value. `str_offsets_base` is the unit's
/// (`UnitBases::str_offsets_base`). `None` if the value is not a string.
pub fn attr_string<'a>(
    secs: Sections<'a>,
    enc: Encoding,
    str_offsets_base: u64,
    v: AttrValue,
) -> Result<Option<&'a [u8]>, Error> {
    match v {
        AttrValue::InlineString(off, len) => Ok(Some(read::sub(secs.info, off, len)?)),
        AttrValue::Strp(o) => Ok(Some(string_at(secs.str, o)?)),
        AttrValue::LineStrp(o) => Ok(Some(string_at(secs.line_str, o)?)),
        AttrValue::StrpSup(o) => Ok(Some(string_at(secs.sup_str, o)?)),
        AttrValue::StrIndex(i) => {
            let o = str_offset(secs.str_offsets, enc.offset_size, str_offsets_base, i)?;
            Ok(Some(string_at(secs.str, o)?))
        }
        _ => Ok(None),
    }
}

/// Resolves an address-class attribute value. `addr_base` is the unit's.
/// `None` if the value is not an address.
pub fn attr_address(addr: &[u8], enc: Encoding, addr_base: u64, v: AttrValue) -> Result<Option<u64>, Error> {
    match v {
        AttrValue::Addr(a) => Ok(Some(a)),
        AttrValue::AddrIndex(i) => Ok(Some(address(addr, enc.address_size, addr_base, i)?)),
        AttrValue::AddrIndexOffset(i, o) => {
            let a = address(addr, enc.address_size, addr_base, i)?;
            Ok(Some(a.wrapping_add(o)))
        }
        _ => Ok(None),
    }
}

/// Header of a `.debug_str_offsets` contribution (DWARF 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrOffsetsHeader {
    pub offset: usize,
    pub offset_size: u8,
    pub version: u16,
    /// Offset of the first entry: the value of `DW_AT_str_offsets_base`.
    pub base: usize,
    /// End of the contribution.
    pub end: usize,
}

/// Reads the `.debug_str_offsets` contribution header at `off`.
pub fn str_offsets_header_at(sec: &[u8], off: usize) -> Result<StrOffsetsHeader, Error> {
    let il = initial_length_at(sec, off)?;
    let version = read::u16_le(sec, il.content_off)?;
    if version != 5 {
        return Err(Error::UnsupportedVersion);
    }
    // version (2) and padding (2)
    let base = add(il.content_off, 4)?;
    if base > il.end {
        return Err(Error::Truncated);
    }
    Ok(StrOffsetsHeader {
        offset: off,
        offset_size: il.offset_size,
        version,
        base,
        end: il.end,
    })
}

/// Header of a `.debug_addr` contribution (DWARF 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddrHeader {
    pub offset: usize,
    pub offset_size: u8,
    pub version: u16,
    pub address_size: u8,
    /// Offset of the first entry: the value of `DW_AT_addr_base`.
    pub base: usize,
    pub end: usize,
}

/// Reads the `.debug_addr` contribution header at `off`.
pub fn addr_header_at(sec: &[u8], off: usize) -> Result<AddrHeader, Error> {
    let il = initial_length_at(sec, off)?;
    let p = il.content_off;
    let version = read::u16_le(sec, p)?;
    if version != 5 {
        return Err(Error::UnsupportedVersion);
    }
    let address_size = read::u8_at(sec, p + 2)?;
    let seg = read::u8_at(sec, p + 3)?;
    if !address_size_ok(address_size) {
        return Err(Error::UnsupportedAddressSize);
    }
    if seg != 0 {
        return Err(Error::UnsupportedSegmentSelector);
    }
    let base = p + 4;
    if base > il.end {
        return Err(Error::Truncated);
    }
    Ok(AddrHeader {
        offset: off,
        offset_size: il.offset_size,
        version,
        address_size,
        base,
        end: il.end,
    })
}

/// Header of a `.debug_rnglists` or `.debug_loclists` table (DWARF 5,
/// sections 7.28 and 7.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListTableHeader {
    pub offset: usize,
    pub offset_size: u8,
    pub version: u16,
    pub address_size: u8,
    pub offset_entry_count: u32,
    /// Offset of the offset array: the value of `DW_AT_rnglists_base` or
    /// `DW_AT_loclists_base`. The lists follow the array.
    pub base: usize,
    /// Offset of the first list (just past the offset array).
    pub lists_off: usize,
    pub end: usize,
}

/// Reads the range or location list table header at `off`.
pub fn list_table_header_at(sec: &[u8], off: usize) -> Result<ListTableHeader, Error> {
    let il = initial_length_at(sec, off)?;
    let p = il.content_off;
    let _e = read::range_end(sec, p, 8)?;
    let version = read::u16_le(sec, p)?;
    if version != 5 {
        return Err(Error::UnsupportedVersion);
    }
    let address_size = sec[p + 2];
    let seg = sec[p + 3];
    let offset_entry_count = read::u32_le(sec, p + 4)?;
    if !address_size_ok(address_size) {
        return Err(Error::UnsupportedAddressSize);
    }
    if seg != 0 {
        return Err(Error::UnsupportedSegmentSelector);
    }
    let base = p + 8;
    let array = match (offset_entry_count as usize).checked_mul(il.offset_size as usize) {
        Some(x) => x,
        None => return Err(Error::Truncated),
    };
    let lists_off = add(base, array)?;
    if lists_off > il.end {
        return Err(Error::Truncated);
    }
    Ok(ListTableHeader {
        offset: off,
        offset_size: il.offset_size,
        version,
        address_size,
        offset_entry_count,
        base,
        lists_off,
        end: il.end,
    })
}

/// Size of a 32-bit (`offset_size` 4) or 64-bit DWARF table header for
/// `.debug_str_offsets` and `.debug_addr` (length, version, padding or
/// sizes): the implicit base of a `.dwo` file's single contribution.
pub fn small_header_size(offset_size: u8) -> u64 {
    if offset_size == 8 {
        16
    } else {
        8
    }
}

/// Size of a `.debug_rnglists` or `.debug_loclists` table header: the
/// implicit `DW_AT_rnglists_base`/`DW_AT_loclists_base` of a `.dwo` file.
pub fn list_header_size(offset_size: u8) -> u64 {
    if offset_size == 8 {
        20
    } else {
        12
    }
}

/// Number of entries in a table at `base` with `size`-byte entries that ends
/// at `end`; a helper for callers that want to bound an index.
pub fn entries_between(base: usize, end: usize, size: u8) -> usize {
    if end <= base || size == 0 {
        0
    } else {
        (end - base) / (size as usize)
    }
}

/// Converts an attribute's 64-bit section offset to `usize` for use as a
/// cursor, failing if it is past the end of `sec`.
pub fn section_offset(sec: &[u8], off: u64) -> Result<usize, Error> {
    let o = to_usize(off)?;
    if o > sec.len() {
        return Err(Error::BadOffset);
    }
    Ok(o)
}
