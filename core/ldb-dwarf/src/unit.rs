//! Unit headers in `.debug_info` (and v4 `.debug_types`), and the initial
//! length field that starts every unit and table.

use crate::consts::*;
use crate::form::Encoding;
use crate::{add, address_size_ok, to_usize, Error};
use ldb_bytes::read;

/// The initial length field of a unit or table (section 7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitialLength {
    /// 4 for 32-bit DWARF, 8 for 64-bit DWARF.
    pub offset_size: u8,
    /// Offset just after the length field, where the contents start.
    pub content_off: usize,
    /// Offset just past the contents: the start of the next unit or table.
    /// Always inside the section and greater than the start of the field.
    pub end: usize,
}

/// Reads the initial length at `off` and checks that the whole unit or table
/// lies in `sec`.
pub fn initial_length_at(sec: &[u8], off: usize) -> Result<InitialLength, Error> {
    let first = read::u32_le(sec, off)?;
    let mut offset_size: u8 = 4;
    let mut length: u64 = first as u64;
    let mut content_off = add(off, 4)?;
    if first == 0xffff_ffff {
        offset_size = 8;
        length = read::u64_le(sec, content_off)?;
        content_off = add(content_off, 8)?;
    } else if first >= 0xffff_fff0 {
        return Err(Error::BadInitialLength);
    }
    let len = to_usize(length)?;
    let end = read::range_end(sec, content_off, len)?;
    Ok(InitialLength {
        offset_size,
        content_off,
        end,
    })
}

/// Reads a section offset of `offset_size` bytes (4 or 8).
pub fn read_offset(sec: &[u8], off: usize, offset_size: u8) -> Result<u64, Error> {
    if offset_size == 8 {
        Ok(read::u64_le(sec, off)?)
    } else {
        Ok(read::u32_le(sec, off)? as u64)
    }
}

/// A unit header. Holds no borrows; all positions are offsets into the
/// section the header was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitHeader {
    /// Offset of the unit (of its initial length field).
    pub offset: usize,
    /// 4 for 32-bit DWARF, 8 for 64-bit DWARF.
    pub offset_size: u8,
    pub version: u16,
    /// `DW_UT_*`. For versions before 5: `DW_UT_compile` in `.debug_info`,
    /// `DW_UT_type` in `.debug_types`.
    pub unit_type: u8,
    pub address_size: u8,
    /// Offset of the unit's abbreviation table in `.debug_abbrev`.
    pub abbrev_offset: u64,
    /// The DWO id of a v5 skeleton or split compile unit (0 otherwise; see
    /// `has_dwo_id`). GNU v4 split units carry it as `DW_AT_GNU_dwo_id`
    /// instead, see `UnitBases`.
    pub dwo_id: u64,
    pub has_dwo_id: bool,
    /// Type signature and type DIE offset (relative to the unit) of a type
    /// unit; 0 otherwise.
    pub type_signature: u64,
    pub type_offset: u64,
    /// Offset of the first entry.
    pub entries_off: usize,
    /// Offset just past the unit: the start of the next one.
    pub end: usize,
}

impl UnitHeader {
    pub fn encoding(self) -> Encoding {
        Encoding {
            version: self.version,
            offset_size: self.offset_size,
            address_size: self.address_size,
        }
    }

    /// True for type units (`DW_UT_type`, `DW_UT_split_type`).
    pub fn is_type_unit(self) -> bool {
        self.unit_type == DW_UT_type || self.unit_type == DW_UT_split_type
    }

    /// True for a v5 skeleton unit. A GNU v4 skeleton is an ordinary compile
    /// unit with `DW_AT_GNU_dwo_id`; see `UnitBases::dwo_id`.
    pub fn is_skeleton(self) -> bool {
        self.unit_type == DW_UT_skeleton
    }

    /// True for a v5 split compile or split type unit (found in `.dwo`).
    pub fn is_split(self) -> bool {
        self.unit_type == DW_UT_split_compile || self.unit_type == DW_UT_split_type
    }

    /// Converts an offset relative to the unit (`DW_FORM_ref*`) to a
    /// section offset, checking it lies within the unit's entries.
    pub fn unit_ref_offset(self, rel: u64) -> Result<usize, Error> {
        let r = match to_usize(rel) {
            Ok(r) => r,
            Err(_) => return Err(Error::BadOffset),
        };
        let off = match self.offset.checked_add(r) {
            Some(o) => o,
            None => return Err(Error::BadOffset),
        };
        if off < self.entries_off || off >= self.end {
            return Err(Error::BadOffset);
        }
        Ok(off)
    }
}

/// Offset of the unit after the one at `off`, reading only its length. Works
/// for units whose header `unit_header_at` rejects.
pub fn next_unit_offset(sec: &[u8], off: usize) -> Result<usize, Error> {
    Ok(initial_length_at(sec, off)?.end)
}

/// Reads the header of the unit at `off` in `.debug_info` (or `.debug_info.dwo`).
pub fn unit_header_at(info: &[u8], off: usize) -> Result<UnitHeader, Error> {
    header_at(info, off, false)
}

/// Reads the header of the type unit at `off` in a DWARF 4 `.debug_types`
/// section.
pub fn type_unit_header_at(types: &[u8], off: usize) -> Result<UnitHeader, Error> {
    header_at(types, off, true)
}

fn header_at(sec: &[u8], off: usize, in_types: bool) -> Result<UnitHeader, Error> {
    let il = initial_length_at(sec, off)?;
    // Header fields must lie within the unit.
    let unit = read::sub(sec, 0, il.end)?;
    let p = il.content_off;
    let version = read::u16_le(unit, p)?;
    if version < 2 || version > 5 {
        return Err(Error::UnsupportedVersion);
    }
    let os = il.offset_size as usize;
    let mut unit_type = if in_types { DW_UT_type } else { DW_UT_compile };
    let address_size: u8;
    let abbrev_offset: u64;
    let mut q: usize;
    if version >= 5 {
        if in_types {
            return Err(Error::UnsupportedVersion);
        }
        // version, unit_type, address_size, abbrev_offset
        let _e = read::range_end(unit, p, 4)?;
        unit_type = unit[p + 2];
        address_size = unit[p + 3];
        abbrev_offset = read_offset(unit, p + 4, il.offset_size)?;
        q = p + 4 + os;
    } else {
        // version, abbrev_offset, address_size
        abbrev_offset = read_offset(unit, p + 2, il.offset_size)?;
        address_size = read::u8_at(unit, p + 2 + os)?;
        q = p + 3 + os;
    }
    if !address_size_ok(address_size) {
        return Err(Error::UnsupportedAddressSize);
    }
    let mut dwo_id: u64 = 0;
    let mut has_dwo_id = false;
    let mut type_signature: u64 = 0;
    let mut type_offset: u64 = 0;
    if unit_type == DW_UT_skeleton || unit_type == DW_UT_split_compile {
        dwo_id = read::u64_le(unit, q)?;
        has_dwo_id = true;
        q += 8;
    } else if unit_type == DW_UT_type || unit_type == DW_UT_split_type {
        type_signature = read::u64_le(unit, q)?;
        type_offset = read_offset(unit, q + 8, il.offset_size)?;
        q = q + 8 + os;
    } else if unit_type != DW_UT_compile && unit_type != DW_UT_partial {
        return Err(Error::UnsupportedUnitType);
    }
    if q > il.end {
        return Err(Error::Truncated);
    }
    Ok(UnitHeader {
        offset: off,
        offset_size: il.offset_size,
        version,
        unit_type,
        address_size,
        abbrev_offset,
        dwo_id,
        has_dwo_id,
        type_signature,
        type_offset,
        entries_off: q,
        end: il.end,
    })
}
