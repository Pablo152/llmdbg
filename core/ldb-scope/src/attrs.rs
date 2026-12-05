//! The attributes of one DIE that scopes and variables need, collected in
//! one pass; merging them along the `DW_AT_abstract_origin` /
//! `DW_AT_specification` chain; and resolving them at a pc (whether a
//! scope's ranges contain it, which location applies there).

use crate::{index, DieRef, Error, Expr, Loc, NameRef, EXPR_INFO, EXPR_LOC, EXPR_LOCLISTS, NO_REF};
use ldb_dwarf::consts::*;
use ldb_dwarf::lists::{next_location, next_range, ListContext, ListCursor, ListFormat, Location};
use ldb_dwarf::tables::{list_offset, section_offset};
use ldb_dwarf::{AttrValue, Attribute, Die, Unit};
use ldb_symbols::attrs::{
    address_of, apply as base_apply, constant, flag, list_context, list_section, name_ref,
    range_list, reference, skip_subtree, static_location, Attrs as BaseAttrs, Resolver,
    LOC_ADDRESS, LOC_TLS, NO_ATTRS as NO_BASE,
};
use ldb_symbols::{REF_NONE, REF_UNIT};

/// The attributes of one DIE: the index's set (`base`: names, pc range,
/// references, location, declaration coordinates, call site, flags) plus
/// the ones only scopes need. No `PartialEq` (wide struct, see
/// `docs/aeneas-notes.md`).
#[derive(Debug, Clone, Copy)]
pub struct Attrs {
    pub base: BaseAttrs,
    pub ty: AttrValue,
    pub has_type: bool,
    pub const_value: AttrValue,
    pub has_const: bool,
    pub frame_base: AttrValue,
    pub has_frame_base: bool,
    pub entry_pc: AttrValue,
    pub has_entry_pc: bool,
    pub artificial: bool,
}

pub const NO_ATTRS: Attrs = Attrs {
    base: NO_BASE,
    ty: AttrValue::Udata(0),
    has_type: false,
    const_value: AttrValue::Udata(0),
    has_const: false,
    frame_base: AttrValue::Udata(0),
    has_frame_base: false,
    entry_pc: AttrValue::Udata(0),
    has_entry_pc: false,
    artificial: false,
};

/// Records the attributes only scopes use.
fn apply_extra(a: Attrs, at: Attribute) -> Attrs {
    let mut r = a;
    let v = at.value;
    match at.name {
        DW_AT_type => {
            r.ty = v;
            r.has_type = true;
        }
        DW_AT_const_value => {
            r.const_value = v;
            r.has_const = true;
        }
        DW_AT_frame_base => {
            r.frame_base = v;
            r.has_frame_base = true;
        }
        DW_AT_entry_pc => {
            r.entry_pc = v;
            r.has_entry_pc = true;
        }
        DW_AT_artificial => r.artificial = flag(v),
        _ => {}
    }
    r
}

fn apply(a: Attrs, at: Attribute) -> Attrs {
    let mut r = apply_extra(a, at);
    r.base = base_apply(a.base, at);
    r
}

/// Walks the attributes of `die` (not a null entry) once; returns them and
/// the offset just past them (the first child, or the next sibling).
pub fn collect(unit: Unit<'_>, die: Die) -> Result<(Attrs, usize), Error> {
    let mut a = NO_ATTRS;
    let mut c = unit.attrs(die);
    // Every specification is at least two bytes of `.debug_abbrev`, so
    // `spec_off` grows every turn (`next_attr` progress).
    while c.spec_off < unit.abbrevs.data.len() {
        match unit.next_attr(c)? {
            None => return Ok((a, c.value_off)),
            Some((at, next)) => {
                a = apply(a, at);
                c = next;
            }
        }
    }
    Err(Error::Dwarf(ldb_dwarf::Error::Truncated))
}

/// The offset after `d` and its subtree, whose attributes end at `end`.
pub fn past(r: Resolver<'_>, d: Die, a: Attrs, end: usize) -> Result<usize, Error> {
    if !d.has_children {
        return Ok(end);
    }
    index(skip_subtree(r.unit, d, a.base, end))
}

// ---------------------------------------------------------------------------
// Merging along the abstract origin / specification chain

/// Hops followed at most (GCC once emitted origins of origins, PR 40573).
pub const MAX_HOPS: u32 = 8;

fn either(a: bool, b: bool) -> bool {
    if a {
        true
    } else {
        b
    }
}

fn pick(has: bool, v: AttrValue, w: AttrValue) -> AttrValue {
    if has {
        v
    } else {
        w
    }
}

fn pick_u(has: bool, v: u64, w: u64) -> u64 {
    if has {
        v
    } else {
        w
    }
}

/// The index attributes `acc` lacks, taken from `b` (names, declaration
/// coordinates, location, `external`). Not merged: ranges, references,
/// call site, `declaration`, `sibling`.
fn merge_base(acc: BaseAttrs, b: BaseAttrs) -> BaseAttrs {
    let mut r = acc;
    r.name = pick(acc.has_name, acc.name, b.name);
    r.has_name = either(acc.has_name, b.has_name);
    r.linkage = pick(acc.has_linkage, acc.linkage, b.linkage);
    r.has_linkage = either(acc.has_linkage, b.has_linkage);
    r.location = pick(acc.has_location, acc.location, b.location);
    r.has_location = either(acc.has_location, b.has_location);
    r.decl_file = pick_u(acc.has_decl_file, acc.decl_file, b.decl_file);
    r.has_decl_file = either(acc.has_decl_file, b.has_decl_file);
    r.decl_line = pick_u(acc.has_decl_line, acc.decl_line, b.decl_line);
    r.has_decl_line = either(acc.has_decl_line, b.has_decl_line);
    r.external = either(acc.external, b.external);
    r
}

/// Fills what `acc` lacks from `b`, the next DIE of the chain.
fn merge(acc: Attrs, b: Attrs) -> Attrs {
    let mut r = acc;
    r.base = merge_base(acc.base, b.base);
    r.ty = pick(acc.has_type, acc.ty, b.ty);
    r.has_type = either(acc.has_type, b.has_type);
    r.const_value = pick(acc.has_const, acc.const_value, b.const_value);
    r.has_const = either(acc.has_const, b.has_const);
    r.frame_base = pick(acc.has_frame_base, acc.frame_base, b.frame_base);
    r.has_frame_base = either(acc.has_frame_base, b.has_frame_base);
    r.artificial = either(acc.artificial, b.artificial);
    r
}

/// A reference attribute as a `DieRef`.
pub fn die_ref(r: Resolver<'_>, has: bool, v: AttrValue) -> DieRef {
    let (offset, kind) = reference(r, has, v);
    DieRef { kind, offset }
}

/// The next DIE of the chain: `DW_AT_abstract_origin`, else
/// `DW_AT_specification`.
fn link(r: Resolver<'_>, a: Attrs) -> DieRef {
    if a.base.has_origin {
        return die_ref(r, true, a.base.origin);
    }
    die_ref(r, a.base.has_spec, a.base.spec)
}

/// The attributes of the DIE at section offset `off` (no attributes for a
/// null entry).
pub fn attrs_at(r: Resolver<'_>, off: u64) -> Result<Attrs, Error> {
    let o = ldb_dwarf::to_usize(off)?;
    let d = r.unit.die_at(o)?;
    if d.is_null() {
        return Ok(NO_ATTRS);
    }
    let (a, _end) = collect(r.unit, d)?;
    Ok(a)
}

/// `a` completed along its origin/specification chain inside the unit, and
/// the first reference of the chain that leaves it (`NO_REF` if none).
pub fn resolve(r: Resolver<'_>, a: Attrs) -> Result<(Attrs, DieRef), Error> {
    let mut acc = a;
    let mut l = link(r, a);
    let mut hops: u32 = 0;
    while hops < MAX_HOPS {
        if l.kind == REF_NONE {
            return Ok((acc, NO_REF));
        }
        if l.kind != REF_UNIT {
            return Ok((acc, l));
        }
        let b = attrs_at(r, l.offset)?;
        acc = merge(acc, b);
        l = link(r, b);
        hops += 1;
    }
    Ok((acc, NO_REF))
}

/// The section offset of `a`'s abstract origin if it lies in the unit, else 0.
pub fn local_origin(r: Resolver<'_>, a: Attrs) -> usize {
    let d = die_ref(r, a.base.has_origin, a.base.origin);
    if d.kind != REF_UNIT {
        return 0;
    }
    match ldb_dwarf::to_usize(d.offset) {
        Ok(o) => o,
        Err(_) => 0,
    }
}

/// What a DIE says about itself after following its chain: for callers
/// that finish a `pending` reference in another unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Described {
    pub tag: u64,
    pub name: NameRef,
    pub linkage: NameRef,
    pub ty: DieRef,
    pub decl_file: u64,
    pub decl_line: u64,
    pub has_decl: bool,
    pub artificial: bool,
    pub external: bool,
    pub pending: DieRef,
}

/// Describes the DIE at section offset `die` of the unit of `r`.
pub fn describe(r: Resolver<'_>, die: u64) -> Result<Described, Error> {
    let o = ldb_dwarf::to_usize(die)?;
    let d = r.unit.die_at(o)?;
    if d.is_null() {
        return Err(Error::Dwarf(ldb_dwarf::Error::BadOffset));
    }
    let (a, _end) = collect(r.unit, d)?;
    let (m, pending) = resolve(r, a)?;
    Ok(Described {
        tag: d.tag,
        name: index(name_ref(r, m.base.has_name, m.base.name))?,
        linkage: index(name_ref(r, m.base.has_linkage, m.base.linkage))?,
        ty: die_ref(r, m.has_type, m.ty),
        decl_file: m.base.decl_file,
        decl_line: m.base.decl_line,
        has_decl: has_decl(m),
        artificial: m.artificial,
        external: m.base.external,
        pending,
    })
}

pub fn has_decl(a: Attrs) -> bool {
    either(a.base.has_decl_file, a.base.has_decl_line)
}

// ---------------------------------------------------------------------------
// Address ranges

/// Whether a scope DIE has address attributes and whether they contain the
/// pc: `low`/`high` is the containing range, `entry` the entry pc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcHit {
    /// `DW_AT_low_pc` or `DW_AT_ranges` is present (even if empty).
    pub has_pc: bool,
    pub contains: bool,
    pub low: u64,
    pub high: u64,
    pub entry: u64,
    /// An empty range starts at the pc (only looked for when no range
    /// contains it).
    pub empty_at_pc: bool,
}

pub const NO_HIT: PcHit = PcHit {
    has_pc: false,
    contains: false,
    low: 0,
    high: 0,
    entry: 0,
    empty_at_pc: false,
};

/// The address ranges of a DIE with attributes `a`, tested against `pc`.
pub fn pc_hit(r: Resolver<'_>, a: Attrs, pc: u64) -> Result<PcHit, Error> {
    if a.base.has_low {
        return contiguous(r, a, pc);
    }
    if a.base.has_ranges {
        return listed(r, a, pc);
    }
    Ok(NO_HIT)
}

/// `pc_hit` for a scope DIE with tag `tag`. An inlined call one of whose
/// ranges is empty and starts at its entry pc also contains that pc (with
/// `low == high == pc`): GCC describes a call whose code was optimised
/// away, but which is still "there" at that address (a location view), so;
/// gdb since version 16 shows it as an inline frame at that pc.
pub fn scope_hit(r: Resolver<'_>, tag: u64, a: Attrs, pc: u64) -> Result<PcHit, Error> {
    let h = pc_hit(r, a, pc)?;
    Ok(at_entry(h, tag, pc))
}

/// `h` widened by the empty-range rule of `scope_hit`.
pub fn at_entry(h: PcHit, tag: u64, pc: u64) -> PcHit {
    if h.contains || !h.empty_at_pc || h.entry != pc || tag != DW_TAG_inlined_subroutine {
        return h;
    }
    let mut n = h;
    n.contains = true;
    n.low = pc;
    n.high = pc;
    n
}

/// `DW_AT_low_pc`, with `DW_AT_high_pc` if present (else an empty range).
fn contiguous(r: Resolver<'_>, a: Attrs, pc: u64) -> Result<PcHit, Error> {
    let low = low_or_zero(r, a)?;
    let high = high_or(r, a, low)?;
    let entry = entry_or(r, a, low)?;
    Ok(PcHit {
        has_pc: true,
        contains: within(low, pc, high),
        low,
        high,
        entry,
        empty_at_pc: empty_at(low, high, pc),
    })
}

/// `low <= pc < high`.
fn within(low: u64, pc: u64, high: u64) -> bool {
    if low <= pc {
        pc < high
    } else {
        false
    }
}

/// `[low, high)` is empty and starts at `pc`.
fn empty_at(low: u64, high: u64, pc: u64) -> bool {
    if low >= high {
        low == pc
    } else {
        false
    }
}

fn low_or_zero(r: Resolver<'_>, a: Attrs) -> Result<u64, Error> {
    match index(address_of(r, a.base.low))? {
        Some(x) => Ok(x),
        None => Ok(0),
    }
}

/// `DW_AT_high_pc` (an address, or a length from `low`), or `low` itself
/// when absent or unusable.
fn high_or(r: Resolver<'_>, a: Attrs, low: u64) -> Result<u64, Error> {
    if !a.base.has_high {
        return Ok(low);
    }
    let (is_const, n) = constant(a.base.high);
    if is_const {
        return Ok(low.checked_add(n).unwrap_or(low));
    }
    match index(address_of(r, a.base.high))? {
        Some(x) => Ok(x),
        None => Ok(low),
    }
}

/// `DW_AT_entry_pc` (an address, or a constant offset from `base`), else `base`.
fn entry_or(r: Resolver<'_>, a: Attrs, base: u64) -> Result<u64, Error> {
    if !a.has_entry_pc {
        return Ok(base);
    }
    let (is_const, n) = constant(a.entry_pc);
    if is_const {
        return Ok(base.wrapping_add(n));
    }
    match index(address_of(r, a.entry_pc))? {
        Some(x) => Ok(x),
        None => Ok(base),
    }
}

/// A walk over a range list: the range containing the pc, the first
/// non-empty range (the entry pc of a non-contiguous scope, as gdb), and
/// whether an empty range starts at the pc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RangeWalk {
    found: bool,
    low: u64,
    high: u64,
    has_first: bool,
    first: u64,
    empty_at_pc: bool,
}

const NO_WALK: RangeWalk = RangeWalk {
    found: false,
    low: 0,
    high: 0,
    has_first: false,
    first: 0,
    empty_at_pc: false,
};

/// Records what range `[begin, end)` says besides containing the pc.
fn note_range(w: RangeWalk, begin: u64, end: u64, pc: u64) -> RangeWalk {
    let mut n = w;
    if !w.has_first && begin < end {
        n.has_first = true;
        n.first = begin;
    }
    if empty_at(begin, end, pc) {
        n.empty_at_pc = true;
    }
    n
}

/// `DW_AT_ranges`.
fn listed(r: Resolver<'_>, a: Attrs, pc: u64) -> Result<PcHit, Error> {
    let (v5, c) = index(range_list(r, a.base.ranges))?;
    let w = walk_ranges(list_section(r, v5), list_context(r, v5), c, pc)?;
    let entry = entry_or(r, a, w.first)?;
    Ok(PcHit {
        has_pc: true,
        contains: w.found,
        low: w.low,
        high: w.high,
        entry,
        empty_at_pc: w.empty_at_pc,
    })
}

fn walk_ranges(
    sec: &[u8],
    ctx: ListContext<'_>,
    c: ListCursor,
    pc: u64,
) -> Result<RangeWalk, Error> {
    let mut cur = c;
    let mut w = NO_WALK;
    // `next_range` returns a cursor strictly past its input.
    while cur.off < sec.len() {
        match next_range(sec, ctx, cur)? {
            None => return Ok(w),
            Some((rg, n)) => {
                w = note_range(w, rg.begin, rg.end, pc);
                if rg.begin <= pc && pc < rg.end {
                    let mut hit = w;
                    hit.found = true;
                    hit.low = rg.begin;
                    hit.high = rg.end;
                    return Ok(hit);
                }
                if n.off <= cur.off {
                    return Err(Error::NoProgress);
                }
                cur = n;
            }
        }
    }
    Ok(w)
}

// ---------------------------------------------------------------------------
// Locations

/// The location described by a `DW_AT_location` (or `DW_AT_frame_base`)
/// value at `pc`.
pub fn location_at(r: Resolver<'_>, v: AttrValue, pc: u64) -> Result<Loc, Error> {
    match v {
        AttrValue::Exprloc(off, len) | AttrValue::Block(off, len) => expr_location(r, v, off, len),
        AttrValue::SecOffset(o) | AttrValue::Udata(o) => Ok(or_invalid(list_location(r, o, pc))),
        AttrValue::LoclistIndex(i) => Ok(or_invalid(indexed_location(r, i, pc))),
        _ => Ok(Loc::Invalid),
    }
}

/// A location list that cannot be read is one variable's problem, not the
/// walk's: `Loc::Invalid`.
fn or_invalid(r: Result<Loc, Error>) -> Loc {
    match r {
        Ok(l) => l,
        Err(_) => Loc::Invalid,
    }
}

/// An expression in `.debug_info`; a lone `DW_OP_addr`/`DW_OP_addrx` is a
/// static address.
fn expr_location(r: Resolver<'_>, v: AttrValue, off: usize, len: usize) -> Result<Loc, Error> {
    if len == 0 {
        return Ok(Loc::OptimizedOut);
    }
    let mut b = NO_BASE;
    b.location = v;
    b.has_location = true;
    let (kind, addr) = index(static_location(r, b))?;
    if kind == LOC_ADDRESS {
        return Ok(Loc::Address(addr));
    }
    Ok(Loc::Expr(Expr {
        sec: EXPR_INFO,
        off,
        len,
        begin: 0,
        end: u64::MAX,
    }))
}

/// True if the expression of `v` is a thread-local address.
pub fn is_tls(r: Resolver<'_>, has: bool, v: AttrValue) -> Result<bool, Error> {
    let mut b = NO_BASE;
    b.location = v;
    b.has_location = has;
    let (kind, _addr) = index(static_location(r, b))?;
    Ok(kind == LOC_TLS)
}

/// The location list format and section of the unit: DWARF 5
/// `.debug_loclists`; DWARF 4 `.debug_loc`, in GCC's split format for a
/// GNU split unit (one with a DWO id).
fn loc_list(r: Resolver<'_>) -> (ListFormat, u8) {
    if r.unit.header.version >= 5 {
        return (ListFormat::V5, EXPR_LOCLISTS);
    }
    if r.bases.has_dwo_id {
        return (ListFormat::GnuDwo, EXPR_LOC);
    }
    (ListFormat::V4, EXPR_LOC)
}

fn loc_section<'a>(r: Resolver<'a>, code: u8) -> &'a [u8] {
    if code == EXPR_LOCLISTS {
        r.secs.loclists
    } else {
        r.secs.loc
    }
}

/// The location list at section offset `o`.
fn list_location(r: Resolver<'_>, o: u64, pc: u64) -> Result<Loc, Error> {
    let (format, code) = loc_list(r);
    let sec = loc_section(r, code);
    let off = section_offset(sec, o)?;
    let ctx = ListContext {
        format,
        address_size: r.unit.header.address_size,
        addr: r.secs.addr,
        addr_base: r.bases.addr_base,
    };
    let c = ListCursor {
        off,
        base: r.bases.base_address,
    };
    walk_locations(sec, ctx, c, pc, code)
}

/// `DW_FORM_loclistx`: list `i` of the unit's `.debug_loclists` offsets.
fn indexed_location(r: Resolver<'_>, i: u64, pc: u64) -> Result<Loc, Error> {
    let o = list_offset(
        r.secs.loclists,
        r.unit.header.offset_size,
        r.bases.loclists_base,
        i,
    )?;
    list_location(r, o, pc)
}

fn entry_loc(code: u8, l: Location) -> Loc {
    if l.expr_len == 0 {
        return Loc::OptimizedOut;
    }
    Loc::Expr(Expr {
        sec: code,
        off: l.expr_off,
        len: l.expr_len,
        begin: l.begin,
        end: l.end,
    })
}

/// The default entry if the list had one, else optimized out.
fn fallback(has: bool, code: u8, l: Location) -> Loc {
    if has {
        entry_loc(code, l)
    } else {
        Loc::OptimizedOut
    }
}

const NO_LOCATION: Location = Location {
    begin: 0,
    end: 0,
    expr_off: 0,
    expr_len: 0,
    is_default: false,
};

fn walk_locations(
    sec: &[u8],
    ctx: ListContext<'_>,
    c: ListCursor,
    pc: u64,
    code: u8,
) -> Result<Loc, Error> {
    let mut cur = c;
    let mut has_default = false;
    let mut default = NO_LOCATION;
    // `next_location` returns a cursor strictly past its input.
    while cur.off < sec.len() {
        match next_location(sec, ctx, cur)? {
            None => return Ok(fallback(has_default, code, default)),
            Some((l, n)) => {
                if l.is_default {
                    has_default = true;
                    default = l;
                } else if l.begin <= pc && pc < l.end {
                    return Ok(entry_loc(code, l));
                }
                if n.off <= cur.off {
                    return Err(Error::NoProgress);
                }
                cur = n;
            }
        }
    }
    Ok(fallback(has_default, code, default))
}

/// A `DW_AT_const_value` as a location.
pub fn const_location(r: Resolver<'_>, v: AttrValue) -> Result<Loc, Error> {
    match v {
        AttrValue::Udata(x) => Ok(Loc::Const(x)),
        AttrValue::Sdata(x) => Ok(Loc::ConstSigned(x)),
        AttrValue::Data16(lo, hi) => Ok(Loc::Const16(lo, hi)),
        AttrValue::Block(off, len) | AttrValue::Exprloc(off, len) => Ok(Loc::ConstBlock(off, len)),
        AttrValue::InlineString(_, _)
        | AttrValue::Strp(_)
        | AttrValue::LineStrp(_)
        | AttrValue::StrIndex(_)
        | AttrValue::StrpSup(_) => Ok(Loc::ConstString(index(name_ref(r, true, v))?)),
        _ => Ok(Loc::Invalid),
    }
}

/// A variable's location at `pc` from its merged attributes:
/// `DW_AT_location` if present, else `DW_AT_const_value`, else optimized out.
pub fn variable_location(r: Resolver<'_>, m: Attrs, pc: u64) -> Result<Loc, Error> {
    if m.base.has_location {
        return location_at(r, m.base.location, pc);
    }
    if m.has_const {
        return const_location(r, m.const_value);
    }
    Ok(Loc::OptimizedOut)
}

/// `DW_AT_frame_base` at `pc`, or optimized out if absent.
pub fn frame_base_at(r: Resolver<'_>, m: Attrs, pc: u64) -> Result<Loc, Error> {
    if !m.has_frame_base {
        return Ok(Loc::OptimizedOut);
    }
    location_at(r, m.frame_base, pc)
}
