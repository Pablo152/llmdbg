//! Minimal DIE access for the recognisers: the attributes of one entry,
//! names, children, references inside the unit, typedef stripping, and
//! template arguments.
//!
//! Everything here reads the unit given in `Dies` and nothing else: a
//! reference that leaves the unit (`DW_FORM_ref_addr` into another unit, a
//! type signature, a supplementary file) is "not local", and a recogniser
//! that needs to look through it gives up, so the value is shown raw.

use crate::consts::*;
use crate::Error;
use ldb_bytes::{leb128, read};
use ldb_dwarf::consts::*;
use ldb_dwarf::tables::{str_offset, string_at};
use ldb_dwarf::{AttrValue, Attribute, Die, Unit};

/// The unit the recognisers read, and its string sections.
#[derive(Debug, Clone, Copy)]
pub struct Dies<'a> {
    pub unit: Unit<'a>,
    pub str: &'a [u8],
    pub line_str: &'a [u8],
    pub str_offsets: &'a [u8],
    pub sup_str: &'a [u8],
    /// `DW_AT_str_offsets_base` of the unit.
    pub str_offsets_base: u64,
    /// True if a `DW_FORM_ref_addr` of this unit points into the section
    /// the unit is in (`.debug_info`, or a supplementary file's), false
    /// for a DWARF 4 `.debug_types` unit.
    pub addr_refs_local: bool,
}

/// The attributes of one entry that the recognisers use. `has_*` says
/// whether the attribute was present.
#[derive(Debug, Clone, Copy)]
pub struct Info {
    pub tag: u64,
    pub off: usize,
    pub has_children: bool,
    pub name: AttrValue,
    pub has_name: bool,
    pub ty: AttrValue,
    pub has_ty: bool,
    pub size: AttrValue,
    pub has_size: bool,
    pub loc: AttrValue,
    pub has_loc: bool,
    pub value: AttrValue,
    pub has_value: bool,
    pub declaration: bool,
    pub external: bool,
}

const ZERO: AttrValue = AttrValue::Udata(0);

pub const NO_INFO: Info = Info {
    tag: 0,
    off: 0,
    has_children: false,
    name: ZERO,
    has_name: false,
    ty: ZERO,
    has_ty: false,
    size: ZERO,
    has_size: false,
    loc: ZERO,
    has_loc: false,
    value: ZERO,
    has_value: false,
    declaration: false,
    external: false,
};

/// Records attribute `a` in `i`.
fn apply(i: Info, a: Attribute) -> Info {
    let mut r = i;
    let v = a.value;
    match a.name {
        DW_AT_name => {
            r.name = v;
            r.has_name = true;
        }
        DW_AT_type => {
            r.ty = v;
            r.has_ty = true;
        }
        DW_AT_byte_size => {
            r.size = v;
            r.has_size = true;
        }
        DW_AT_data_member_location => {
            r.loc = v;
            r.has_loc = true;
        }
        DW_AT_const_value => {
            r.value = v;
            r.has_value = true;
        }
        DW_AT_declaration => r.declaration = is_true(v),
        DW_AT_external => r.external = is_true(v),
        _ => {}
    }
    r
}

/// A flag attribute's value.
fn is_true(v: AttrValue) -> bool {
    match v {
        AttrValue::Flag(b) => b,
        AttrValue::Udata(x) => x != 0,
        AttrValue::Sdata(x) => x != 0,
        _ => false,
    }
}

/// The entry at section offset `off` of the unit and its attributes.
pub fn info(d: Dies<'_>, off: usize) -> Result<Info, Error> {
    let e = d.unit.die_at(off)?;
    let mut i = NO_INFO;
    i.tag = e.tag;
    i.off = off;
    i.has_children = e.has_children;
    if e.is_null() {
        return Ok(i);
    }
    collect(d, e, i)
}

/// The attribute loop of `info`.
fn collect(d: Dies<'_>, e: Die, start: Info) -> Result<Info, Error> {
    let mut i = start;
    let mut c = d.unit.attrs(e);
    // Every specification is at least two bytes of `.debug_abbrev`.
    while c.spec_off < d.unit.abbrevs.data.len() {
        match d.unit.next_attr(c)? {
            None => return Ok(i),
            Some((a, next)) => {
                i = apply(i, a);
                c = next;
            }
        }
    }
    Err(Error::BadDwarf)
}

/// The bytes of a string-class value (empty for other forms).
pub fn string_of<'a>(d: Dies<'a>, v: AttrValue) -> Result<&'a [u8], Error> {
    match v {
        AttrValue::InlineString(off, len) => match read::sub(d.unit.data, off, len) {
            Ok(s) => Ok(s),
            Err(_) => Err(Error::BadDwarf),
        },
        AttrValue::Strp(o) => Ok(string_at(d.str, o)?),
        AttrValue::LineStrp(o) => Ok(string_at(d.line_str, o)?),
        AttrValue::StrpSup(o) => Ok(string_at(d.sup_str, o)?),
        AttrValue::StrIndex(x) => {
            let o = str_offset(
                d.str_offsets,
                d.unit.header.offset_size,
                d.str_offsets_base,
                x,
            )?;
            Ok(string_at(d.str, o)?)
        }
        _ => Ok(&[]),
    }
}

/// The name of an entry (empty if it has none).
pub fn name_of<'a>(d: Dies<'a>, i: Info) -> Result<&'a [u8], Error> {
    if i.has_name {
        string_of(d, i.name)
    } else {
        Ok(&[])
    }
}

/// True if `s` starts with `p`.
pub fn starts(s: &[u8], p: &[u8]) -> bool {
    if p.len() > s.len() {
        return false;
    }
    starts_loop(s, p)
}

fn starts_loop(s: &[u8], p: &[u8]) -> bool {
    let mut i: usize = 0;
    while i < p.len() && i < s.len() {
        if s[i] != p[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// True if section offset `off` is among the unit's entries.
fn in_unit(d: Dies<'_>, off: u64) -> bool {
    let h = d.unit.header;
    off >= h.entries_off as u64 && off < h.end as u64 && off < d.unit.data.len() as u64
}

/// The section offset a reference value points to, if it is in the unit
/// (0 otherwise: no entry of a unit is at section offset 0, the unit header
/// is).
pub fn local(d: Dies<'_>, v: AttrValue) -> usize {
    match v {
        AttrValue::UnitRef(rel) => match d.unit.header.unit_ref_offset(rel) {
            Ok(off) => off,
            Err(_) => 0,
        },
        AttrValue::InfoRef(off) => {
            if d.addr_refs_local && in_unit(d, off) {
                off as usize
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// The local entry `i`'s `DW_AT_type` points to (0 if none or not local).
pub fn type_of(d: Dies<'_>, i: Info) -> usize {
    if i.has_ty {
        local(d, i.ty)
    } else {
        0
    }
}

/// Section offset of the first child of the entry at `off` (0 if none).
pub fn first_child(d: Dies<'_>, off: usize) -> Result<usize, Error> {
    let e = d.unit.die_at(off)?;
    match d.unit.first_child(e)? {
        Some(c) => Ok(c),
        None => Ok(0),
    }
}

/// The sibling after the entry at `off`, checked to move forward.
pub fn next_sibling(d: Dies<'_>, off: usize) -> Result<usize, Error> {
    let e = d.unit.die_at(off)?;
    let next = d.unit.sibling(e)?;
    if next <= off {
        return Err(Error::BadDwarf);
    }
    Ok(next)
}

/// True for the tags that only rename or qualify a type.
fn is_alias(tag: u64) -> bool {
    tag == DW_TAG_typedef
        || tag == DW_TAG_const_type
        || tag == DW_TAG_volatile_type
        || tag == DW_TAG_restrict_type
        || tag == DW_TAG_atomic_type
}

/// The entry a local type entry stands for after typedefs and qualifiers
/// (0 if the chain leaves the unit, ends in `void`, or is longer than
/// `MAX_HOPS`).
pub fn strip(d: Dies<'_>, off: usize) -> Result<usize, Error> {
    let mut cur = off;
    let mut hops: u32 = 0;
    while cur != 0 && hops < MAX_HOPS {
        let i = info(d, cur)?;
        if !is_alias(i.tag) {
            return Ok(cur);
        }
        cur = type_of(d, i);
        hops += 1;
    }
    Ok(0)
}

/// The stripped local entry of `i`'s type (0 if none).
pub fn stripped_type(d: Dies<'_>, i: Info) -> Result<usize, Error> {
    let t = type_of(d, i);
    if t == 0 {
        return Ok(0);
    }
    strip(d, t)
}

/// An unsigned constant attribute value.
pub fn constant(v: AttrValue) -> Option<u64> {
    match v {
        AttrValue::Udata(x) => Some(x),
        AttrValue::Sdata(x) => Some(x as u64),
        AttrValue::Data16(lo, _hi) => Some(lo),
        _ => None,
    }
}

/// `DW_AT_byte_size` of a local entry, if it is a constant.
pub fn byte_size(i: Info) -> Option<u64> {
    if i.has_size {
        constant(i.size)
    } else {
        None
    }
}

/// The offset of a data member or base: a constant, or a
/// `DW_OP_plus_uconst n` (or `DW_OP_constu n; DW_OP_plus`) block; 0 when
/// absent (a union member, or a base at the start). `None` for anything
/// else (a virtual base).
pub fn member_offset(d: Dies<'_>, i: Info) -> Option<u64> {
    if !i.has_loc {
        return Some(0);
    }
    match i.loc {
        AttrValue::Udata(x) => Some(x),
        AttrValue::Sdata(x) => {
            if x >= 0 {
                Some(x as u64)
            } else {
                None
            }
        }
        AttrValue::Block(off, len) => block_offset(d.unit.data, off, len),
        AttrValue::Exprloc(off, len) => block_offset(d.unit.data, off, len),
        _ => None,
    }
}

/// The offset in a location block that only adds a constant.
fn block_offset(data: &[u8], off: usize, len: usize) -> Option<u64> {
    let end = match read::range_end(data, off, len) {
        Ok(e) => e,
        Err(_) => return None,
    };
    if len == 0 {
        return None;
    }
    let op = data[off];
    match leb128::read_unsigned(data, off + 1) {
        Ok((n, p)) => {
            if op == DW_OP_plus_uconst && p == end {
                Some(n)
            } else if op == DW_OP_constu && p < end && p + 1 == end && data[p] == DW_OP_plus {
                Some(n)
            } else {
                None
            }
        }
        Err(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Template arguments

/// A template argument: the `DW_AT_type` of a type parameter, or the
/// constant of a value parameter.
#[derive(Debug, Clone, Copy)]
pub struct Targ {
    pub found: bool,
    pub ty: AttrValue,
    pub has_ty: bool,
    pub value: u64,
    pub has_value: bool,
}

pub const NO_TARG: Targ = Targ {
    found: false,
    ty: ZERO,
    has_ty: false,
    value: 0,
    has_value: false,
};

/// The cursor of a walk over template parameters, through at most one
/// parameter pack (`DW_TAG_GNU_template_parameter_pack`).
#[derive(Debug, Clone, Copy)]
struct Tcur {
    cur: usize,
    /// Where to go on when the pack's children end (0: not in a pack).
    after: usize,
    /// Parameters of the wanted kind seen so far.
    seen: u64,
}

/// What one turn of the parameter walk did.
enum Tstep {
    Hit(Targ),
    Next(Tcur),
    Stop,
}

/// Template parameter `n` (counting from 0) of the entry at `owner` among
/// the type parameters (`values` false) or the value parameters (`values`
/// true), looking inside a parameter pack.
pub fn targ(d: Dies<'_>, owner: usize, n: u64, values: bool) -> Result<Targ, Error> {
    let first = first_child(d, owner)?;
    targ_walk(d, first, n, values)
}

fn targ_walk(d: Dies<'_>, first: usize, n: u64, values: bool) -> Result<Targ, Error> {
    let mut c = Tcur {
        cur: first,
        after: 0,
        seen: 0,
    };
    let mut fuel: u32 = 0;
    while fuel < MAX_CHILDREN {
        match targ_turn(d, c, n, values)? {
            Tstep::Hit(t) => return Ok(t),
            Tstep::Next(next) => c = next,
            Tstep::Stop => return Ok(NO_TARG),
        }
        fuel += 1;
    }
    Ok(NO_TARG)
}

/// The number of template type parameters of `owner` (packs included),
/// at most `MAX_ALTS`.
pub fn targ_count(d: Dies<'_>, owner: usize) -> Result<u64, Error> {
    let first = first_child(d, owner)?;
    // Asking for one past the last counts them all.
    count_walk(d, first)
}

fn count_walk(d: Dies<'_>, first: usize) -> Result<u64, Error> {
    let mut c = Tcur {
        cur: first,
        after: 0,
        seen: 0,
    };
    let mut fuel: u32 = 0;
    while fuel < MAX_CHILDREN && c.seen <= MAX_ALTS {
        match targ_turn(d, c, u64::MAX, false)? {
            Tstep::Hit(_) => return Ok(c.seen),
            Tstep::Next(next) => c = next,
            Tstep::Stop => return Ok(c.seen),
        }
        fuel += 1;
    }
    Ok(c.seen)
}

/// One entry of the parameter walk.
fn targ_turn(d: Dies<'_>, c: Tcur, n: u64, values: bool) -> Result<Tstep, Error> {
    if c.cur == 0 {
        return Ok(Tstep::Stop);
    }
    let i = info(d, c.cur)?;
    if i.tag == 0 {
        return Ok(leave_pack(c));
    }
    let next = next_sibling(d, c.cur)?;
    if i.tag == DW_TAG_GNU_template_parameter_pack && c.after == 0 && i.has_children {
        let inner = first_child(d, c.cur)?;
        return Ok(Tstep::Next(Tcur {
            cur: inner,
            after: next,
            seen: c.seen,
        }));
    }
    if is_param(i.tag, values) {
        if c.seen == n {
            return Ok(Tstep::Hit(targ_of(i)));
        }
        return Ok(Tstep::Next(Tcur {
            cur: next,
            after: c.after,
            seen: c.seen + 1,
        }));
    }
    Ok(Tstep::Next(Tcur {
        cur: next,
        after: c.after,
        seen: c.seen,
    }))
}

/// At the end of a list of children: out of the pack, or the end.
fn leave_pack(c: Tcur) -> Tstep {
    if c.after == 0 {
        return Tstep::Stop;
    }
    Tstep::Next(Tcur {
        cur: c.after,
        after: 0,
        seen: c.seen,
    })
}

fn is_param(tag: u64, values: bool) -> bool {
    if values {
        tag == DW_TAG_template_value_parameter
    } else {
        tag == DW_TAG_template_type_parameter
    }
}

fn targ_of(i: Info) -> Targ {
    let v = if i.has_value { constant(i.value) } else { None };
    Targ {
        found: true,
        ty: i.ty,
        has_ty: i.has_ty,
        value: match v {
            Some(x) => x,
            None => 0,
        },
        has_value: v.is_some(),
    }
}
