//! Abbreviation tables in `.debug_abbrev` (section 7.5.3).
//!
//! A table is a sequence of declarations, ended by a zero code. Each
//! declaration is: code (ULEB128), tag (ULEB128), children byte, then
//! attribute specifications (name, form, and for `DW_FORM_implicit_const` a
//! SLEB128 value), ended by a (0, 0) pair.
//!
//! Lookup by code. A linear scan of the table for every entry would make
//! decoding a unit quadratic. Instead the caller owns an index: a `&mut [usize]`
//! of slots, one per code, that `index_table` fills with the offset of each
//! declaration (plus one; 0 marks an absent code). `Abbrevs::lookup` then
//! finds a declaration in constant time. The caller sizes the index with
//! `scan_table` (`max_code + 1` slots) and may cap it: codes beyond the index
//! fall back to a linear scan, so a hostile table with code 2^63 costs time,
//! not memory. GCC and Clang number declarations 1, 2, 3, ..., so the index
//! is as long as the table. The core never allocates; the slots can be
//! reused across units that share a table.

use crate::consts::*;
use crate::{sleb, uleb, Error};
use ldb_bytes::read;

/// The fixed part of an abbreviation declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbbrevDecl {
    /// Offset of the declaration in `.debug_abbrev`.
    pub offset: usize,
    /// Nonzero.
    pub code: u64,
    pub tag: u64,
    pub has_children: bool,
    /// Offset of the first attribute specification.
    pub specs_off: usize,
}

/// One attribute specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttrSpec {
    pub name: u64,
    pub form: u64,
    /// The value of a `DW_FORM_implicit_const` attribute, 0 for other forms.
    pub implicit_const: i64,
    /// Offset of the next specification.
    pub next: usize,
}

/// Reads the declaration at `off`. `None` if it is the zero code that ends
/// the table.
pub fn decl_at(abbrev: &[u8], off: usize) -> Result<Option<AbbrevDecl>, Error> {
    let (code, p) = uleb(abbrev, off)?;
    if code == 0 {
        return Ok(None);
    }
    let (tag, q) = uleb(abbrev, p)?;
    let children = read::u8_at(abbrev, q)?;
    if children != DW_CHILDREN_no && children != DW_CHILDREN_yes {
        return Err(Error::BadAbbrev);
    }
    Ok(Some(AbbrevDecl {
        offset: off,
        code,
        tag,
        has_children: children == DW_CHILDREN_yes,
        specs_off: q + 1,
    }))
}

/// Reads the attribute specification at `off`. `None` at the (0, 0) pair
/// that ends a declaration.
pub fn spec_at(abbrev: &[u8], off: usize) -> Result<Option<AttrSpec>, Error> {
    let (name, p) = uleb(abbrev, off)?;
    let (form, q) = uleb(abbrev, p)?;
    if name == 0 && form == 0 {
        return Ok(None);
    }
    if form == DW_FORM_implicit_const {
        let (v, r) = sleb(abbrev, q)?;
        return Ok(Some(AttrSpec {
            name,
            form,
            implicit_const: v,
            next: r,
        }));
    }
    Ok(Some(AttrSpec {
        name,
        form,
        implicit_const: 0,
        next: q,
    }))
}

/// Offset just past the (0, 0) pair ending the specifications that start at
/// `specs_off`: the offset of the next declaration.
pub fn specs_end(abbrev: &[u8], specs_off: usize) -> Result<usize, Error> {
    let mut off = specs_off;
    // Each specification is at least two bytes, so `off` grows every turn.
    while off < abbrev.len() {
        match spec_at(abbrev, off)? {
            None => return Ok(off + 2),
            Some(s) => off = s.next,
        }
    }
    Err(Error::Truncated)
}

/// Facts about one abbreviation table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbbrevTableInfo {
    /// Number of declarations.
    pub count: usize,
    /// Largest code used (0 for an empty table).
    pub max_code: u64,
    /// True if the codes are exactly 1, 2, ..., `count` in order.
    pub sequential: bool,
    /// Offset just past the zero code ending the table.
    pub end: usize,
}

/// Walks the table at `start` and reports its size and codes.
pub fn scan_table(abbrev: &[u8], start: usize) -> Result<AbbrevTableInfo, Error> {
    let mut off = start;
    let mut count: usize = 0;
    let mut max_code: u64 = 0;
    let mut sequential = true;
    while off < abbrev.len() {
        match decl_at(abbrev, off)? {
            None => {
                return Ok(AbbrevTableInfo {
                    count,
                    max_code,
                    sequential,
                    end: off + 1,
                })
            }
            Some(d) => {
                // `count` is below the section size, so this cannot overflow.
                if count >= abbrev.len() {
                    return Err(Error::BadAbbrev);
                }
                count += 1;
                if d.code != count as u64 {
                    sequential = false;
                }
                if d.code > max_code {
                    max_code = d.code;
                }
                off = specs_end(abbrev, d.specs_off)?;
            }
        }
    }
    Err(Error::Truncated)
}

/// Sets every slot to 0.
pub fn clear_slots(slots: &mut [usize]) {
    let mut i: usize = 0;
    while i < slots.len() {
        slots[i] = 0;
        i += 1;
    }
}

/// Fills `slots` for the table at `start`: `slots[code] = offset + 1` for
/// every declaration whose code is below `slots.len()`; the first
/// declaration wins if a code repeats. Other slots are 0. Returns true if
/// every declaration got a slot, so that a 0 slot means the code is absent.
pub fn index_table(abbrev: &[u8], start: usize, slots: &mut [usize]) -> Result<bool, Error> {
    clear_slots(slots);
    fill_slots(abbrev, start, slots)
}

fn fill_slots(abbrev: &[u8], start: usize, slots: &mut [usize]) -> Result<bool, Error> {
    let mut off = start;
    let mut complete = true;
    while off < abbrev.len() {
        match decl_at(abbrev, off)? {
            None => return Ok(complete),
            Some(d) => {
                if d.code < slots.len() as u64 {
                    let c = d.code as usize;
                    if slots[c] == 0 {
                        slots[c] = off + 1;
                    }
                } else {
                    complete = false;
                }
                off = specs_end(abbrev, d.specs_off)?;
            }
        }
    }
    Err(Error::Truncated)
}

/// Finds the declaration with `code` by walking the table at `start`.
pub fn find_linear(abbrev: &[u8], start: usize, code: u64) -> Result<AbbrevDecl, Error> {
    let mut off = start;
    while off < abbrev.len() {
        match decl_at(abbrev, off)? {
            None => return Err(Error::UnknownAbbrev),
            Some(d) => {
                if d.code == code {
                    return Ok(d);
                }
                off = specs_end(abbrev, d.specs_off)?;
            }
        }
    }
    Err(Error::Truncated)
}

/// One abbreviation table with an optional index. Borrows the section and
/// the caller's slots.
#[derive(Debug, Clone, Copy)]
pub struct Abbrevs<'a> {
    /// The whole `.debug_abbrev` section.
    pub data: &'a [u8],
    /// Offset of the table (the unit header's `abbrev_offset`).
    pub start: usize,
    /// Filled by `index_table` for this table; may be empty.
    pub slots: &'a [usize],
    /// What `index_table` returned; false if `slots` is empty.
    pub complete: bool,
}

impl<'a> Abbrevs<'a> {
    /// A table without an index: every lookup is a linear scan.
    pub fn unindexed(data: &'a [u8], start: usize) -> Abbrevs<'a> {
        Abbrevs {
            data,
            start,
            slots: &[],
            complete: false,
        }
    }

    /// A table with an index filled by `index_table(data, start, slots)`.
    pub fn indexed(data: &'a [u8], start: usize, slots: &'a [usize], complete: bool) -> Abbrevs<'a> {
        Abbrevs {
            data,
            start,
            slots,
            complete,
        }
    }

    /// The declaration with `code`.
    pub fn lookup(self, code: u64) -> Result<AbbrevDecl, Error> {
        if code < self.slots.len() as u64 {
            let s = self.slots[code as usize];
            if s != 0 {
                // A slot is trusted for speed only: the declaration is
                // re-read and its code checked.
                if let Some(d) = decl_at(self.data, s - 1)? {
                    if d.code == code {
                        return Ok(d);
                    }
                }
                return Err(Error::BadAbbrev);
            }
            if self.complete {
                return Err(Error::UnknownAbbrev);
            }
        }
        find_linear(self.data, self.start, code)
    }
}
