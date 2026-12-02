//! Range lists (`.debug_rnglists` in DWARF 5, `.debug_ranges` in DWARF 4)
//! and location lists (`.debug_loclists`, `.debug_loc`, and the GNU format of
//! a DWARF 4 `.debug_loc.dwo`).
//!
//! Two levels. `rnglist_entry_at` and friends decode one raw entry at an
//! offset and return the offset of the next one. `next_range` and
//! `next_location` walk entries from a `ListCursor`, apply base address
//! entries and address indices, and return the next address range with the
//! cursor after it. A list is a section offset: from `DW_FORM_sec_offset`
//! directly, or from `DW_FORM_rnglistx`/`loclistx` through
//! `tables::list_offset`.

use crate::consts::*;
use crate::tables::address;
use crate::{add64, max_address, read_uint, to_usize, uleb, Error};
use ldb_bytes::read;

/// Which encoding a list section uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFormat {
    /// DWARF 5 `.debug_rnglists` / `.debug_loclists` (`DW_RLE_*`, `DW_LLE_*`).
    V5,
    /// DWARF 4 `.debug_ranges` / `.debug_loc`: address pairs.
    V4,
    /// GCC's DWARF 4 split `.debug_loc.dwo`: `DW_LLE_*` kinds, with a 4-byte
    /// length in `startx_length` and a 2-byte expression length.
    GnuDwo,
}

/// One raw range list entry. In a v4 `.debug_ranges` list, an ordinary
/// entry is an `OffsetPair` (relative to the base address), a base address
/// selection entry is a `BaseAddress`, and (0, 0) is `EndOfList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeListEntry {
    EndOfList,
    BaseAddressx(u64),
    StartxEndx(u64, u64),
    StartxLength(u64, u64),
    OffsetPair(u64, u64),
    BaseAddress(u64),
    StartEnd(u64, u64),
    StartLength(u64, u64),
}

/// One raw location list entry. Expressions are (offset, length) in the
/// list section. A v4 `.debug_loc` entry is an `OffsetPair`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocListEntry {
    EndOfList,
    BaseAddressx(u64),
    StartxEndx(u64, u64, usize, usize),
    StartxLength(u64, u64, usize, usize),
    OffsetPair(u64, u64, usize, usize),
    DefaultLocation(usize, usize),
    BaseAddress(u64),
    StartEnd(u64, u64, usize, usize),
    StartLength(u64, u64, usize, usize),
    /// `DW_LLE_GNU_view_pair`: location view numbers for the next entry.
    ViewPair(u64, u64),
}

/// An address range `[begin, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub begin: u64,
    pub end: u64,
}

/// One location list entry after resolution: where it applies and the
/// expression (offset and length in the list section).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub begin: u64,
    pub end: u64,
    pub expr_off: usize,
    pub expr_len: usize,
    /// `DW_LLE_default_location`: applies where no other entry does;
    /// `begin` and `end` are 0 and `u64::MAX`.
    pub is_default: bool,
}

/// Position in a list: the next entry and the current base address. Start
/// a list with `ListCursor { off, base: unit base address }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListCursor {
    pub off: usize,
    pub base: u64,
}

/// What `next_range` and `next_location` need besides the list section:
/// the format, the address size, and `.debug_addr` with the unit's address
/// base for index entries.
#[derive(Debug, Clone, Copy)]
pub struct ListContext<'a> {
    pub format: ListFormat,
    pub address_size: u8,
    pub addr: &'a [u8],
    pub addr_base: u64,
}

/// Reads one byte, the entry kind.
fn kind_at(sec: &[u8], off: usize) -> Result<(u8, usize), Error> {
    let k = read::u8_at(sec, off)?;
    Ok((k, off + 1))
}

/// Reads an address of `size` bytes.
fn addr_at(sec: &[u8], off: usize, size: u8) -> Result<(u64, usize), Error> {
    let v = read_uint(sec, off, size)?;
    Ok((v, off + size as usize))
}

/// Two ULEB128 numbers.
fn two_uleb(sec: &[u8], off: usize) -> Result<(u64, u64, usize), Error> {
    let (a, p) = uleb(sec, off)?;
    let (b, q) = uleb(sec, p)?;
    Ok((a, b, q))
}

/// Two addresses.
fn two_addr(sec: &[u8], off: usize, size: u8) -> Result<(u64, u64, usize), Error> {
    let (a, p) = addr_at(sec, off, size)?;
    let (b, q) = addr_at(sec, p, size)?;
    Ok((a, b, q))
}

/// Decodes the DWARF 5 range list entry at `off` in `.debug_rnglists`.
/// Returns the entry and the offset of the next one.
pub fn rnglist_entry_at(sec: &[u8], off: usize, address_size: u8) -> Result<(RangeListEntry, usize), Error> {
    let (k, p) = kind_at(sec, off)?;
    if k == DW_RLE_end_of_list {
        Ok((RangeListEntry::EndOfList, p))
    } else if k == DW_RLE_base_addressx {
        let (i, q) = uleb(sec, p)?;
        Ok((RangeListEntry::BaseAddressx(i), q))
    } else if k == DW_RLE_startx_endx {
        let (a, b, q) = two_uleb(sec, p)?;
        Ok((RangeListEntry::StartxEndx(a, b), q))
    } else if k == DW_RLE_startx_length {
        let (a, b, q) = two_uleb(sec, p)?;
        Ok((RangeListEntry::StartxLength(a, b), q))
    } else if k == DW_RLE_offset_pair {
        let (a, b, q) = two_uleb(sec, p)?;
        Ok((RangeListEntry::OffsetPair(a, b), q))
    } else if k == DW_RLE_base_address {
        let (a, q) = addr_at(sec, p, address_size)?;
        Ok((RangeListEntry::BaseAddress(a), q))
    } else if k == DW_RLE_start_end {
        let (a, b, q) = two_addr(sec, p, address_size)?;
        Ok((RangeListEntry::StartEnd(a, b), q))
    } else if k == DW_RLE_start_length {
        let (a, q) = addr_at(sec, p, address_size)?;
        let (b, r) = uleb(sec, q)?;
        Ok((RangeListEntry::StartLength(a, b), r))
    } else {
        Err(Error::UnknownListEntry)
    }
}

/// Decodes the DWARF 4 `.debug_ranges` entry at `off`.
pub fn range_v4_entry_at(sec: &[u8], off: usize, address_size: u8) -> Result<(RangeListEntry, usize), Error> {
    let (a, b, q) = two_addr(sec, off, address_size)?;
    if a == 0 && b == 0 {
        Ok((RangeListEntry::EndOfList, q))
    } else if a == max_address(address_size) {
        Ok((RangeListEntry::BaseAddress(b), q))
    } else {
        Ok((RangeListEntry::OffsetPair(a, b), q))
    }
}

/// An expression with a ULEB128 length (v5) or a 2-byte length (v4, GNU
/// dwo): its offset, length and the offset after it.
fn expr_at(sec: &[u8], off: usize, short: bool) -> Result<(usize, usize, usize), Error> {
    let (n, p) = if short {
        let v = read::u16_le(sec, off)? as u64;
        (v, off + 2)
    } else {
        uleb(sec, off)?
    };
    let len = to_usize(n)?;
    let end = read::range_end(sec, p, len)?;
    Ok((p, len, end))
}

/// Decodes the `DW_LLE_*` location list entry at `off` (`.debug_loclists`,
/// or with `gnu_dwo` a DWARF 4 `.debug_loc.dwo`).
pub fn loclist_entry_at(
    sec: &[u8],
    off: usize,
    address_size: u8,
    gnu_dwo: bool,
) -> Result<(LocListEntry, usize), Error> {
    let (k, p) = kind_at(sec, off)?;
    if k == DW_LLE_end_of_list {
        Ok((LocListEntry::EndOfList, p))
    } else if k == DW_LLE_base_addressx {
        let (i, q) = uleb(sec, p)?;
        Ok((LocListEntry::BaseAddressx(i), q))
    } else if k == DW_LLE_startx_endx {
        let (a, b, q) = two_uleb(sec, p)?;
        let (e, n, r) = expr_at(sec, q, gnu_dwo)?;
        Ok((LocListEntry::StartxEndx(a, b, e, n), r))
    } else if k == DW_LLE_startx_length {
        let (a, q) = uleb(sec, p)?;
        let (b, q2) = if gnu_dwo {
            let v = read::u32_le(sec, q)? as u64;
            (v, q + 4)
        } else {
            uleb(sec, q)?
        };
        let (e, n, r) = expr_at(sec, q2, gnu_dwo)?;
        Ok((LocListEntry::StartxLength(a, b, e, n), r))
    } else if k == DW_LLE_offset_pair {
        let (a, b, q) = two_uleb(sec, p)?;
        let (e, n, r) = expr_at(sec, q, gnu_dwo)?;
        Ok((LocListEntry::OffsetPair(a, b, e, n), r))
    } else if k == DW_LLE_default_location {
        let (e, n, r) = expr_at(sec, p, gnu_dwo)?;
        Ok((LocListEntry::DefaultLocation(e, n), r))
    } else if k == DW_LLE_base_address {
        let (a, q) = addr_at(sec, p, address_size)?;
        Ok((LocListEntry::BaseAddress(a), q))
    } else if k == DW_LLE_start_end {
        let (a, b, q) = two_addr(sec, p, address_size)?;
        let (e, n, r) = expr_at(sec, q, gnu_dwo)?;
        Ok((LocListEntry::StartEnd(a, b, e, n), r))
    } else if k == DW_LLE_start_length {
        let (a, q) = addr_at(sec, p, address_size)?;
        let (b, q2) = uleb(sec, q)?;
        let (e, n, r) = expr_at(sec, q2, gnu_dwo)?;
        Ok((LocListEntry::StartLength(a, b, e, n), r))
    } else if k == DW_LLE_GNU_view_pair {
        let (a, b, q) = two_uleb(sec, p)?;
        Ok((LocListEntry::ViewPair(a, b), q))
    } else {
        Err(Error::UnknownListEntry)
    }
}

/// Decodes the DWARF 4 `.debug_loc` entry at `off`.
pub fn loc_v4_entry_at(sec: &[u8], off: usize, address_size: u8) -> Result<(LocListEntry, usize), Error> {
    let (a, b, q) = two_addr(sec, off, address_size)?;
    if a == 0 && b == 0 {
        Ok((LocListEntry::EndOfList, q))
    } else if a == max_address(address_size) {
        Ok((LocListEntry::BaseAddress(b), q))
    } else {
        let (e, n, r) = expr_at(sec, q, true)?;
        Ok((LocListEntry::OffsetPair(a, b, e, n), r))
    }
}

/// The range list entry at `off` in the given format.
pub fn range_entry_at(sec: &[u8], off: usize, ctx: ListContext) -> Result<(RangeListEntry, usize), Error> {
    match ctx.format {
        ListFormat::V4 => range_v4_entry_at(sec, off, ctx.address_size),
        _ => rnglist_entry_at(sec, off, ctx.address_size),
    }
}

/// The location list entry at `off` in the given format.
pub fn location_entry_at(sec: &[u8], off: usize, ctx: ListContext) -> Result<(LocListEntry, usize), Error> {
    match ctx.format {
        ListFormat::V4 => loc_v4_entry_at(sec, off, ctx.address_size),
        ListFormat::V5 => loclist_entry_at(sec, off, ctx.address_size, false),
        ListFormat::GnuDwo => loclist_entry_at(sec, off, ctx.address_size, true),
    }
}

fn indexed(ctx: ListContext, index: u64) -> Result<u64, Error> {
    address(ctx.addr, ctx.address_size, ctx.addr_base, index)
}

/// What one range list entry contributes: a new base address, a range, or
/// the end of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    End,
    Base(u64),
    Got(u64, u64),
}

fn range_step(e: RangeListEntry, base: u64, ctx: ListContext) -> Result<Step, Error> {
    match e {
        RangeListEntry::EndOfList => Ok(Step::End),
        RangeListEntry::BaseAddressx(i) => Ok(Step::Base(indexed(ctx, i)?)),
        RangeListEntry::BaseAddress(a) => Ok(Step::Base(a)),
        RangeListEntry::StartxEndx(a, b) => Ok(Step::Got(indexed(ctx, a)?, indexed(ctx, b)?)),
        RangeListEntry::StartxLength(a, n) => {
            let s = indexed(ctx, a)?;
            Ok(Step::Got(s, add64(s, n)?))
        }
        RangeListEntry::OffsetPair(a, b) => Ok(Step::Got(add64(base, a)?, add64(base, b)?)),
        RangeListEntry::StartEnd(a, b) => Ok(Step::Got(a, b)),
        RangeListEntry::StartLength(a, n) => Ok(Step::Got(a, add64(a, n)?)),
    }
}

/// The next address range of the list at `c`, with the cursor after it, or
/// `None` at the end of the list. Base address entries are applied on the
/// way. Empty ranges (`begin == end`) are returned too.
pub fn next_range(sec: &[u8], ctx: ListContext, c: ListCursor) -> Result<Option<(Range, ListCursor)>, Error> {
    let mut off = c.off;
    let mut base = c.base;
    // Every entry is at least one byte, so `off` grows every turn.
    while off < sec.len() {
        let (e, next) = range_entry_at(sec, off, ctx)?;
        match range_step(e, base, ctx)? {
            Step::End => return Ok(None),
            Step::Base(b) => base = b,
            Step::Got(begin, end) => {
                return Ok(Some((Range { begin, end }, ListCursor { off: next, base })));
            }
        }
        if next <= off {
            return Err(Error::Truncated);
        }
        off = next;
    }
    Err(Error::Truncated)
}

/// What one location list entry contributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocStep {
    End,
    Base(u64),
    Skip,
    Got(Location),
}

fn loc(begin: u64, end: u64, expr_off: usize, expr_len: usize) -> LocStep {
    LocStep::Got(Location {
        begin,
        end,
        expr_off,
        expr_len,
        is_default: false,
    })
}

fn loc_step(e: LocListEntry, base: u64, ctx: ListContext) -> Result<LocStep, Error> {
    match e {
        LocListEntry::EndOfList => Ok(LocStep::End),
        LocListEntry::BaseAddressx(i) => Ok(LocStep::Base(indexed(ctx, i)?)),
        LocListEntry::BaseAddress(a) => Ok(LocStep::Base(a)),
        LocListEntry::ViewPair(_, _) => Ok(LocStep::Skip),
        LocListEntry::StartxEndx(a, b, x, n) => Ok(loc(indexed(ctx, a)?, indexed(ctx, b)?, x, n)),
        LocListEntry::StartxLength(a, len, x, n) => {
            let s = indexed(ctx, a)?;
            Ok(loc(s, add64(s, len)?, x, n))
        }
        LocListEntry::OffsetPair(a, b, x, n) => Ok(loc(add64(base, a)?, add64(base, b)?, x, n)),
        LocListEntry::DefaultLocation(x, n) => Ok(LocStep::Got(Location {
            begin: 0,
            end: u64::MAX,
            expr_off: x,
            expr_len: n,
            is_default: true,
        })),
        LocListEntry::StartEnd(a, b, x, n) => Ok(loc(a, b, x, n)),
        LocListEntry::StartLength(a, len, x, n) => Ok(loc(a, add64(a, len)?, x, n)),
    }
}

/// The next location of the list at `c`, with the cursor after it, or
/// `None` at the end of the list.
pub fn next_location(sec: &[u8], ctx: ListContext, c: ListCursor) -> Result<Option<(Location, ListCursor)>, Error> {
    let mut off = c.off;
    let mut base = c.base;
    // Every entry is at least one byte, so `off` grows every turn.
    while off < sec.len() {
        let (e, next) = location_entry_at(sec, off, ctx)?;
        match loc_step(e, base, ctx)? {
            LocStep::End => return Ok(None),
            LocStep::Base(b) => base = b,
            LocStep::Skip => {}
            LocStep::Got(l) => return Ok(Some((l, ListCursor { off: next, base }))),
        }
        if next <= off {
            return Err(Error::Truncated);
        }
        off = next;
    }
    Err(Error::Truncated)
}
