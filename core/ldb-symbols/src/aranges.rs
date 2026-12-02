//! `.debug_aranges` (DWARF 5 section 6.1.2): address ranges -> unit.
//!
//! The section is a sequence of sets. Each set has a header (initial
//! length, version 2, the `.debug_info` offset of its unit, address size,
//! segment selector size 0), padding to a multiple of twice the address
//! size from the start of the set, then (address, length) pairs ended by
//! (0, 0). `next_arange` returns one `UnitRange` per call; pairs of length
//! 0 are skipped. An error in a set's header ends the walk; the caller can
//! resume at `next_set` (the end of the failing set, when its length was
//! readable).

use crate::*;
use ldb_bytes::read;
use ldb_dwarf::unit::{initial_length_at, read_offset};

/// Position in `.debug_aranges`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArangeCursor {
    /// Next byte to read: a set header if `!in_set`, else a pair.
    pub off: usize,
    pub in_set: bool,
    /// End of the current set.
    pub set_end: usize,
    /// `.debug_info` offset of the current set's unit.
    pub unit: u64,
    pub address_size: u8,
}

/// A cursor at the start of the section.
pub fn arange_start() -> ArangeCursor {
    ArangeCursor {
        off: 0,
        in_set: false,
        set_end: 0,
        unit: 0,
        address_size: 8,
    }
}

/// The offset of the set after the one at `off`.
pub fn next_set(sec: &[u8], off: usize) -> Result<usize, Error> {
    Ok(initial_length_at(sec, off)?.end)
}

/// Reads the set header at `off`: the cursor at its first pair.
pub fn set_header(sec: &[u8], off: usize) -> Result<ArangeCursor, Error> {
    let il = initial_length_at(sec, off)?;
    let p = il.content_off;
    let version = rd16(sec, p)?;
    if version != 2 {
        return Err(Error::BadAranges);
    }
    let os = il.offset_size as usize;
    let unit = read_offset(sec, p + 2, il.offset_size)?;
    let asz = rd8(sec, p + 2 + os)?;
    let seg = rd8(sec, p + 3 + os)?;
    if seg > 0 || !ldb_dwarf::address_size_ok(asz) {
        return Err(Error::BadAranges);
    }
    let header_end = p + 4 + os;
    let tuple = 2 * (asz as usize);
    let used = header_end - off;
    let pad = (tuple - used % tuple) % tuple;
    let first = match header_end.checked_add(pad) {
        Some(x) => x,
        None => return Err(Error::Truncated),
    };
    if first > il.end {
        return Err(Error::BadAranges);
    }
    Ok(ArangeCursor {
        off: first,
        in_set: true,
        set_end: il.end,
        unit,
        address_size: asz,
    })
}

fn rd8(b: &[u8], off: usize) -> Result<u8, Error> {
    match read::u8_at(b, off) {
        Ok(v) => Ok(v),
        Err(_) => Err(Error::Truncated),
    }
}

fn rd16(b: &[u8], off: usize) -> Result<u16, Error> {
    match read::u16_le(b, off) {
        Ok(v) => Ok(v),
        Err(_) => Err(Error::Truncated),
    }
}

/// What one pair gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pair {
    End,
    Empty,
    Range(u64, u64),
}

fn pair_at(sec: &[u8], c: ArangeCursor) -> Result<(Pair, usize), Error> {
    let asz = c.address_size as usize;
    let a = ldb_dwarf::read_uint(sec, c.off, c.address_size)?;
    let l = ldb_dwarf::read_uint(sec, c.off + asz, c.address_size)?;
    let next = c.off + 2 * asz;
    if a == 0 && l == 0 {
        return Ok((Pair::End, next));
    }
    if l == 0 {
        return Ok((Pair::Empty, next));
    }
    match a.checked_add(l) {
        Some(h) => Ok((Pair::Range(a, h), next)),
        None => Err(Error::ValueTooLarge),
    }
}

/// One step of the walk: a range, or nothing, and the cursor after it.
/// Every step moves `off` forward, or leaves the set (`in_set` false, `off`
/// at the set's end, which is not before `off`).
fn arange_step(sec: &[u8], c: ArangeCursor) -> Result<(Option<UnitRange>, ArangeCursor), Error> {
    let mut cur = c;
    if !cur.in_set {
        let h = set_header(sec, cur.off)?;
        if h.off <= cur.off {
            return Err(Error::NoProgress);
        }
        return Ok((None, h));
    }
    if cur.off >= cur.set_end || cur.set_end - cur.off < 2 * (cur.address_size as usize) {
        cur.off = cur.set_end;
        cur.in_set = false;
        return Ok((None, cur));
    }
    let (p, next) = pair_at(sec, cur)?;
    cur.off = next;
    match p {
        Pair::End => {
            cur.off = cur.set_end;
            cur.in_set = false;
            Ok((None, cur))
        }
        Pair::Empty => Ok((None, cur)),
        Pair::Range(lo, hi) => {
            let r = UnitRange {
                source: URS_ARANGES,
                src: SRC_INFO,
                low: lo,
                high: hi,
                unit: cur.unit,
            };
            Ok((Some(r), cur))
        }
    }
}

/// The next range of the section after `c`, and the cursor after it.
pub fn next_arange(sec: &[u8], c: ArangeCursor) -> Result<Option<(UnitRange, ArangeCursor)>, Error> {
    let mut cur = c;
    let limit = sec.len().checked_mul(2).unwrap_or(usize::MAX);
    let mut turns: usize = 0;
    // `arange_step` moves `off` forward or leaves a set; a header read
    // follows every set exit, so two turns move `off` by at least a byte
    // and `limit` is never reached.
    while cur.off < sec.len() && turns < limit {
        let (r, n) = arange_step(sec, cur)?;
        match r {
            Some(x) => return Ok(Some((x, n))),
            None => cur = n,
        }
        turns += 1;
    }
    Ok(None)
}
