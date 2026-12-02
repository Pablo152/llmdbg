//! Debugging information entries: decoding one entry at an offset, walking
//! its attributes with a cursor, and moving to its next sibling, all without
//! allocating.
//!
//! Entries of a unit are stored depth-first. After an entry's attributes
//! comes its first child if it has children, otherwise its next sibling; a
//! null entry (code 0) ends each list of siblings. A caller that wants every
//! entry in order calls `die_at` and then `attrs_end` repeatedly; a caller
//! that wants to skip subtrees uses `sibling`.

use crate::abbrev::{spec_at, Abbrevs};
use crate::consts::*;
use crate::form::{value_at, AttrValue, Encoding};
use crate::tables::{list_header_size, small_header_size};
use crate::unit::UnitHeader;
use crate::{uleb, Error};
use ldb_bytes::read;

/// One unit ready for decoding entries: its header, its section bytes, and
/// its abbreviation table.
#[derive(Debug, Clone, Copy)]
pub struct Unit<'a> {
    pub header: UnitHeader,
    /// The section the unit lies in, cut at the end of the unit, so offsets
    /// stay section offsets and nothing reads past the unit.
    pub data: &'a [u8],
    pub abbrevs: Abbrevs<'a>,
}

/// The fixed part of an entry. Holds no borrows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Die {
    /// Section offset of the entry.
    pub offset: usize,
    /// Abbreviation code; 0 for a null entry.
    pub code: u64,
    /// `DW_TAG_*`; 0 for a null entry.
    pub tag: u64,
    pub has_children: bool,
    /// Offset of the first attribute specification in `.debug_abbrev`;
    /// `NO_ATTRS` for a null entry.
    pub specs_off: usize,
    /// Section offset of the first attribute value (just after the code).
    pub attrs_off: usize,
}

/// The `specs_off` of a null entry: a cursor there has no attributes.
pub const NO_ATTRS: usize = usize::MAX;

impl Die {
    pub fn is_null(self) -> bool {
        self.code == 0
    }
}

/// Position in an entry's attribute list: the next specification in
/// `.debug_abbrev` and the next value in the unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttrCursor {
    pub spec_off: usize,
    pub value_off: usize,
}

/// One decoded attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribute {
    pub name: u64,
    /// The form from the abbreviation (`DW_FORM_indirect` if the entry
    /// chose the form itself).
    pub form: u64,
    pub value: AttrValue,
    /// Section offset of the value.
    pub offset: usize,
}

/// The values a unit's root entry gives for resolving indirect attributes,
/// and its split-DWARF identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitBases {
    /// `DW_AT_str_offsets_base`; see `for_unit` for the default.
    pub str_offsets_base: u64,
    /// `DW_AT_addr_base` or `DW_AT_GNU_addr_base`.
    pub addr_base: u64,
    /// True if the root entry has one of them (skeletons and ordinary
    /// units; split units take the skeleton's).
    pub has_addr_base: bool,
    /// `DW_AT_rnglists_base`.
    pub rnglists_base: u64,
    /// `DW_AT_loclists_base`.
    pub loclists_base: u64,
    /// `DW_AT_GNU_ranges_base` (GNU split DWARF 4): added to `DW_AT_ranges`
    /// offsets of the split unit, which point into the skeleton file's
    /// `.debug_ranges`.
    pub gnu_ranges_base: u64,
    /// The unit's base address for range and location lists: the root's
    /// `DW_AT_low_pc`, or 0. Already resolved if it was `DW_FORM_addrx`.
    pub base_address: u64,
    /// True if the root's `DW_AT_low_pc` was an address index that could not
    /// be resolved (a split unit before `with_skeleton`).
    pub base_address_pending: bool,
    /// The address index of that `DW_AT_low_pc`.
    pub base_address_index: u64,
    /// The DWO id, from the v5 unit header or `DW_AT_GNU_dwo_id`.
    pub dwo_id: u64,
    pub has_dwo_id: bool,
}

impl UnitBases {
    /// Defaults before the root entry is read. In a v5 split unit the
    /// string offsets and list bases are implicit: just past the header of
    /// the `.dwo` file's single contribution. Elsewhere they are 0 until set.
    pub fn for_unit(h: UnitHeader) -> UnitBases {
        let split = h.is_split();
        UnitBases {
            str_offsets_base: if split { small_header_size(h.offset_size) } else { 0 },
            addr_base: 0,
            has_addr_base: false,
            rnglists_base: if split { list_header_size(h.offset_size) } else { 0 },
            loclists_base: if split { list_header_size(h.offset_size) } else { 0 },
            gnu_ranges_base: 0,
            base_address: 0,
            base_address_pending: false,
            base_address_index: 0,
            dwo_id: h.dwo_id,
            has_dwo_id: h.has_dwo_id,
        }
    }

    /// Bases for a split unit, combining its own with its skeleton's: the
    /// address base, GNU ranges base and base address come from the
    /// skeleton. If the split unit's `DW_AT_low_pc` was an index, it is
    /// resolved here against the skeleton's address base.
    pub fn with_skeleton(self, skeleton: UnitBases, addr: &[u8], address_size: u8) -> Result<UnitBases, Error> {
        let mut b = self;
        b.addr_base = skeleton.addr_base;
        b.has_addr_base = skeleton.has_addr_base;
        b.gnu_ranges_base = skeleton.gnu_ranges_base;
        b.base_address = skeleton.base_address;
        b.base_address_pending = skeleton.base_address_pending;
        b.base_address_index = skeleton.base_address_index;
        if self.base_address_pending {
            b.base_address = crate::tables::address(addr, address_size, b.addr_base, self.base_address_index)?;
            b.base_address_pending = false;
        }
        Ok(b)
    }
}

impl<'a> Unit<'a> {
    /// Prepares the unit with header `header` in `sec`, with its abbreviation
    /// table `abbrevs`.
    pub fn new(sec: &'a [u8], header: UnitHeader, abbrevs: Abbrevs<'a>) -> Result<Unit<'a>, Error> {
        let data = read::sub(sec, 0, header.end)?;
        Ok(Unit {
            header,
            data,
            abbrevs,
        })
    }

    pub fn encoding(self) -> Encoding {
        self.header.encoding()
    }

    /// The entry at section offset `off`, which must lie among the unit's
    /// entries. A null entry has code 0.
    pub fn die_at(self, off: usize) -> Result<Die, Error> {
        if off < self.header.entries_off || off >= self.data.len() {
            return Err(Error::BadOffset);
        }
        let (code, p) = uleb(self.data, off)?;
        if code == 0 {
            return Ok(Die {
                offset: off,
                code: 0,
                tag: 0,
                has_children: false,
                specs_off: NO_ATTRS,
                attrs_off: p,
            });
        }
        let d = self.abbrevs.lookup(code)?;
        Ok(Die {
            offset: off,
            code,
            tag: d.tag,
            has_children: d.has_children,
            specs_off: d.specs_off,
            attrs_off: p,
        })
    }

    /// The root entry (the first one).
    pub fn root(self) -> Result<Die, Error> {
        self.die_at(self.header.entries_off)
    }

    /// A cursor at the first attribute of `die`.
    pub fn attrs(self, die: Die) -> AttrCursor {
        AttrCursor {
            spec_off: die.specs_off,
            value_off: die.attrs_off,
        }
    }

    /// Decodes the attribute at `c`; returns it and the cursor at the next
    /// one, or `None` after the last (at once for a null entry).
    pub fn next_attr(self, c: AttrCursor) -> Result<Option<(Attribute, AttrCursor)>, Error> {
        if c.spec_off == NO_ATTRS {
            return Ok(None);
        }
        let spec = match spec_at(self.abbrevs.data, c.spec_off)? {
            None => return Ok(None),
            Some(s) => s,
        };
        let (value, next) = value_at(self.data, c.value_off, spec.form, spec.implicit_const, self.encoding())?;
        let a = Attribute {
            name: spec.name,
            form: spec.form,
            value,
            offset: c.value_off,
        };
        Ok(Some((
            a,
            AttrCursor {
                spec_off: spec.next,
                value_off: next,
            },
        )))
    }

    /// Section offset just past `die`'s attributes: its first child if it
    /// has children, otherwise its next sibling (or the null entry ending
    /// its siblings).
    pub fn attrs_end(self, die: Die) -> Result<usize, Error> {
        if die.is_null() {
            return Ok(die.attrs_off);
        }
        self.skip_attrs(die.specs_off, die.attrs_off)
    }

    fn skip_attrs(self, specs_off: usize, attrs_off: usize) -> Result<usize, Error> {
        let enc = self.encoding();
        let mut spec_off = specs_off;
        let mut value_off = attrs_off;
        // Every specification is at least two bytes of `.debug_abbrev`.
        while spec_off < self.abbrevs.data.len() {
            match spec_at(self.abbrevs.data, spec_off)? {
                None => return Ok(value_off),
                Some(s) => {
                    let (_v, next) = value_at(self.data, value_off, s.form, s.implicit_const, enc)?;
                    value_off = next;
                    spec_off = s.next;
                }
            }
        }
        Err(Error::Truncated)
    }

    /// The first attribute of `die` named `name`, if any.
    pub fn attr(self, die: Die, name: u64) -> Result<Option<Attribute>, Error> {
        if die.is_null() {
            return Ok(None);
        }
        let mut c = self.attrs(die);
        while c.spec_off < self.abbrevs.data.len() {
            match self.next_attr(c)? {
                None => return Ok(None),
                Some((a, next)) => {
                    if a.name == name {
                        return Ok(Some(a));
                    }
                    c = next;
                }
            }
        }
        Err(Error::Truncated)
    }

    /// Section offset of `die`'s next sibling, which may be the null entry
    /// ending the list, or the end of the unit. Uses `DW_AT_sibling` when it
    /// points forward inside the unit; otherwise skips the subtree.
    pub fn sibling(self, die: Die) -> Result<usize, Error> {
        if die.is_null() {
            return Ok(die.attrs_off);
        }
        if die.has_children {
            if let Some(a) = self.attr(die, DW_AT_sibling)? {
                if let AttrValue::UnitRef(r) = a.value {
                    if let Ok(off) = self.header.unit_ref_offset(r) {
                        if off > die.offset {
                            return Ok(off);
                        }
                    }
                }
            }
        }
        let after = self.attrs_end(die)?;
        if !die.has_children {
            return Ok(after);
        }
        self.skip_children(after)
    }

    /// Offset just past the children list starting at `off` (past its
    /// ending null entry). Returns the unit end if the list is not
    /// terminated.
    pub fn skip_children(self, off: usize) -> Result<usize, Error> {
        let mut pos = off;
        let mut depth: usize = 1;
        // Every entry is at least one byte, so `pos` grows every turn.
        while pos < self.data.len() {
            let d = self.die_at(pos)?;
            if d.is_null() {
                depth -= 1;
                if depth == 0 {
                    return Ok(d.attrs_off);
                }
                pos = d.attrs_off;
            } else {
                pos = self.skip_attrs(d.specs_off, d.attrs_off)?;
                if d.has_children {
                    // `depth` is at most the number of bytes read so far.
                    if depth < self.data.len() {
                        depth += 1;
                    }
                }
            }
        }
        Ok(self.data.len())
    }

    /// The first child of `die`, or `None` if it has none.
    pub fn first_child(self, die: Die) -> Result<Option<usize>, Error> {
        if !die.has_children {
            return Ok(None);
        }
        Ok(Some(self.attrs_end(die)?))
    }

    /// Reads the bases of the unit from its root entry.
    pub fn bases(self, addr: &[u8]) -> Result<UnitBases, Error> {
        let root = self.root()?;
        let b = UnitBases::for_unit(self.header);
        if root.is_null() {
            return Ok(b);
        }
        let raw = self.collect_bases(root, b)?;
        self.resolve_base_address(raw, addr)
    }

    /// The `DW_AT_low_pc` of the root, if it was an index, resolved now
    /// that `addr_base` is known (it may come after `DW_AT_low_pc`). Left
    /// pending if the unit has no address base of its own (split units) or
    /// `.debug_addr` does not hold the entry.
    fn resolve_base_address(self, b: UnitBases, addr: &[u8]) -> Result<UnitBases, Error> {
        if !b.base_address_pending || !b.has_addr_base {
            return Ok(b);
        }
        let mut r = b;
        if let Ok(a) = crate::tables::address(addr, self.header.address_size, b.addr_base, b.base_address_index) {
            r.base_address = a;
            r.base_address_pending = false;
        }
        Ok(r)
    }

    fn collect_bases(self, root: Die, start: UnitBases) -> Result<UnitBases, Error> {
        let mut b = start;
        let mut c = self.attrs(root);
        while c.spec_off < self.abbrevs.data.len() {
            match self.next_attr(c)? {
                None => return Ok(b),
                Some((a, next)) => {
                    b = apply_base_attr(b, a);
                    c = next;
                }
            }
        }
        Err(Error::Truncated)
    }
}

/// Records attribute `a` of a root entry in `b` if it is one of the bases.
fn apply_base_attr(b: UnitBases, a: Attribute) -> UnitBases {
    let mut r = b;
    let n = a.name;
    match a.value {
        AttrValue::SecOffset(v) | AttrValue::Udata(v) => {
            if n == DW_AT_str_offsets_base {
                r.str_offsets_base = v;
            } else if n == DW_AT_addr_base || n == DW_AT_GNU_addr_base {
                r.addr_base = v;
                r.has_addr_base = true;
            } else if n == DW_AT_rnglists_base {
                r.rnglists_base = v;
            } else if n == DW_AT_loclists_base {
                r.loclists_base = v;
            } else if n == DW_AT_GNU_ranges_base {
                r.gnu_ranges_base = v;
            } else if n == DW_AT_GNU_dwo_id {
                r.dwo_id = v;
                r.has_dwo_id = true;
            }
        }
        AttrValue::Addr(v) => {
            if n == DW_AT_low_pc {
                r.base_address = v;
                r.base_address_pending = false;
            }
        }
        AttrValue::AddrIndex(i) => {
            if n == DW_AT_low_pc {
                r.base_address_index = i;
                r.base_address_pending = true;
            }
        }
        _ => {}
    }
    r
}
