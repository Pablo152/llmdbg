//! DWARF 4 and 5 debugging information entries: unit headers, abbreviations,
//! entries and their attributes, and the tables attributes point into
//! (strings, string offsets, addresses, range lists, location lists).
//!
//! The crate takes section contents as borrowed `&[u8]` slices; finding and
//! decompressing them is the caller's job. Nothing here allocates. Every
//! position is a plain `usize` offset into a section, and every structure is
//! decoded on demand from such an offset, so a caller can walk a section of
//! several gigabytes holding nothing but offsets.
//!
//! Every offset, length and count in the input is untrusted. No function
//! panics: each access is bounds-checked, arithmetic on file values is
//! checked, and failures come back as `Error`. Every loop advances an offset
//! by at least one byte per iteration, or stops.
//!
//! Supported: DWARF versions 2 to 5 in `.debug_info` (4 and 5 tested against
//! compilers), v4 `.debug_types`, 32-bit and 64-bit DWARF, little-endian,
//! address sizes 1, 2, 4 and 8. Split DWARF (both the DWARF 5 form and the
//! GNU extension to DWARF 4) is handled by passing the `.dwo` sections and
//! combining the skeleton's bases (`UnitBases::with_skeleton`).
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`.

// The DWARF names (`DW_TAG_*`, ...) are kept as the standard spells them.
#![allow(non_upper_case_globals)]
// Explicit comparisons and matches translate more plainly than
// `RangeInclusive::contains` and match guards.
#![allow(clippy::manual_range_contains, clippy::collapsible_match)]

pub mod consts;

pub mod abbrev;
pub mod die;
pub mod form;
pub mod lists;
pub mod tables;
pub mod unit;

use ldb_bytes::{leb128, read};

pub use abbrev::{AbbrevDecl, AbbrevTableInfo, Abbrevs, AttrSpec};
pub use die::{AttrCursor, Attribute, Die, Unit, UnitBases};
pub use form::{AttrValue, Encoding};
pub use lists::{
    ListContext, ListCursor, ListFormat, LocListEntry, Location, Range, RangeListEntry,
};
pub use tables::{AddrHeader, ListTableHeader, Sections, StrOffsetsHeader};
pub use unit::{InitialLength, UnitHeader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A structure extends past the end of its section or unit.
    Truncated,
    /// A LEB128 number does not fit in 64 bits.
    LebOverflow,
    /// A 32-bit initial length uses a reserved value (0xfffffff0 to
    /// 0xfffffffe).
    BadInitialLength,
    /// A unit or table header has a version this crate does not read.
    UnsupportedVersion,
    /// A DWARF 5 unit header has an unknown unit type.
    UnsupportedUnitType,
    /// The address size is not 1, 2, 4 or 8.
    UnsupportedAddressSize,
    /// A table header has a nonzero segment selector size.
    UnsupportedSegmentSelector,
    /// An abbreviation declaration is malformed (zero code where one is
    /// required, or a children byte other than 0 or 1).
    BadAbbrev,
    /// No abbreviation declaration has the code an entry uses.
    UnknownAbbrev,
    /// An attribute uses a form this crate does not know, so its size is
    /// unknown.
    UnknownForm,
    /// `DW_FORM_indirect` names `DW_FORM_indirect` or `DW_FORM_implicit_const`.
    BadIndirectForm,
    /// A string offset is outside its section, or the string has no
    /// terminating zero byte.
    BadString,
    /// An offset or index points outside the section, unit or table it
    /// refers to.
    BadOffset,
    /// A value does not fit in this host's `usize`, or an address computation
    /// overflowed.
    ValueTooLarge,
    /// A range or location list entry has an unknown kind.
    UnknownListEntry,
    /// The operation needs a section or base the caller did not supply.
    MissingSection,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// Converts a LEB128 error. Not a second `From` impl: Aeneas names the two
/// `From<_> for Error` impls alike and rejects the clash.
fn leb_error(e: leb128::Error) -> Error {
    match e {
        leb128::Error::Truncated => Error::Truncated,
        leb128::Error::Overflow => Error::LebOverflow,
    }
}

/// Converts a file value to `usize`.
pub fn to_usize(v: u64) -> Result<usize, Error> {
    match read::usize_from_u64(v) {
        Ok(x) => Ok(x),
        Err(_) => Err(Error::ValueTooLarge),
    }
}

/// `a + b`, or `Error::ValueTooLarge` on overflow.
pub fn add(a: usize, b: usize) -> Result<usize, Error> {
    match a.checked_add(b) {
        Some(x) => Ok(x),
        None => Err(Error::ValueTooLarge),
    }
}

/// `a + b` on 64-bit file values, or `Error::ValueTooLarge` on overflow.
pub fn add64(a: u64, b: u64) -> Result<u64, Error> {
    match a.checked_add(b) {
        Some(x) => Ok(x),
        None => Err(Error::ValueTooLarge),
    }
}

/// Reads an unsigned little-endian number of `size` bytes (1, 2, 3, 4 or 8).
pub fn read_uint(buf: &[u8], off: usize, size: u8) -> Result<u64, Error> {
    if size == 1 {
        Ok(read::u8_at(buf, off)? as u64)
    } else if size == 2 {
        Ok(read::u16_le(buf, off)? as u64)
    } else if size == 3 {
        Ok(read::u24_le(buf, off)? as u64)
    } else if size == 4 {
        Ok(read::u32_le(buf, off)? as u64)
    } else if size == 8 {
        Ok(read::u64_le(buf, off)?)
    } else {
        Err(Error::UnsupportedAddressSize)
    }
}

/// True for the address sizes this crate reads.
pub fn address_size_ok(size: u8) -> bool {
    size == 1 || size == 2 || size == 4 || size == 8
}

/// The largest address of `size` bytes: the marker of a base address
/// selection entry in `.debug_ranges` and `.debug_loc`.
pub fn max_address(size: u8) -> u64 {
    if size == 1 {
        0xff
    } else if size == 2 {
        0xffff
    } else if size == 4 {
        0xffff_ffff
    } else {
        u64::MAX
    }
}

/// Reads an unsigned LEB128 number; returns it and the offset after it.
pub fn uleb(buf: &[u8], off: usize) -> Result<(u64, usize), Error> {
    match leb128::read_unsigned(buf, off) {
        Ok(r) => Ok(r),
        Err(e) => Err(leb_error(e)),
    }
}

/// Reads a signed LEB128 number; returns it and the offset after it.
pub fn sleb(buf: &[u8], off: usize) -> Result<(i64, usize), Error> {
    match leb128::read_signed(buf, off) {
        Ok(r) => Ok(r),
        Err(e) => Err(leb_error(e)),
    }
}
