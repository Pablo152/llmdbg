//! DWARF reading for the checker, on top of ldb-fmt's type model
//! (`ldb_fmt::ty`): references across units, DIE attributes, array
//! dimensions and member offsets are ldb-fmt's.
//!
//! Every function reads DIEs of the context's unit only. A walk that needs
//! a DIE of another unit stops and returns the request that brings it,
//! with its progress, so the caller can resume after the unit is passed.

use crate::consts::*;
use crate::expr::*;
use crate::{err0, fmt, Error, Kind, Request};
use ldb_dwarf::consts::*;
use ldb_fmt::consts::{SRC_SUP, SRC_TYPES};
use ldb_fmt::float::FF_NONE;
use ldb_fmt::scalar::float_format;
use ldb_fmt::ty::{
    attrs_at, byte_size, char_kind, constant, dims, far_ref, first_child, here, is_record,
    is_transparent, locate, member_offset, name_of, next_sibling, ref_of, Attrs, Located, Ref,
    DIM_OK, NO_REF, RK_SIG,
};
use ldb_fmt::{Ctx, TypeRef};

// ---------------------------------------------------------------------------
// References

/// The reference a caller's type makes, seen from `ctx` (as ldb-fmt's
/// roots).
pub fn ref_from(ctx: Ctx<'_>, t: TypeRef) -> Result<Ref, Error> {
    match t {
        TypeRef::Unit(rel) => match ctx.unit.header.unit_ref_offset(rel) {
            Ok(off) => Ok(here(ctx, off)),
            Err(_) => Err(err0(Kind::BadReply)),
        },
        TypeRef::Info(off) => Ok(far_ref(ctx, ldb_fmt::consts::SRC_INFO, off)),
        TypeRef::Types(off) => Ok(far_ref(ctx, SRC_TYPES, off)),
        TypeRef::Sup(off) => Ok(far_ref(ctx, SRC_SUP, off)),
        TypeRef::Sig(sig) => Ok(Ref {
            kind: RK_SIG,
            src: 0,
            unit: 0,
            off: sig,
        }),
    }
}

/// The caller's form of a reference: a section offset (or signature).
pub fn type_ref(r: Ref) -> TypeRef {
    match r.kind {
        RK_SIG => TypeRef::Sig(r.off),
        _ => match r.src {
            SRC_TYPES => TypeRef::Types(r.off),
            SRC_SUP => TypeRef::Sup(r.off),
            _ => TypeRef::Info(r.off),
        },
    }
}

/// This crate's form of ldb-fmt's unit requests.
pub fn unit_request(r: ldb_fmt::Request) -> Request {
    match r {
        ldb_fmt::Request::Unit { src, offset } => Request::Unit { src, offset },
        ldb_fmt::Request::UnitOf { src, die } => Request::UnitOf { src, die },
        ldb_fmt::Request::Signature { sig } => Request::Signature { sig },
        ldb_fmt::Request::Memory { addr, size: _ } => Request::UnitOf { src: 0, die: addr },
    }
}

/// True if `r` is a DIE of the context's unit.
pub fn is_here(ctx: Ctx<'_>, r: Ref) -> bool {
    matches!(locate(ctx, r), Located::Here(_))
}

/// True if a `DW_FORM_ref_addr` of a unit of section `src` points into
/// that section (not for DWARF 4 `.debug_types`, whose point into
/// `.debug_info`).
fn refs_local(src: u8) -> bool {
    src != SRC_TYPES
}

/// The context's unit for ldb-cxx (as ldb-fmt passes it).
pub fn dies(ctx: Ctx<'_>) -> ldb_cxx::Dies<'_> {
    ldb_cxx::Dies {
        unit: ctx.unit,
        str: ctx.str,
        line_str: ctx.line_str,
        str_offsets: ctx.str_offsets,
        sup_str: ctx.sup_str,
        str_offsets_base: ctx.str_offsets_base,
        addr_refs_local: refs_local(ctx.src),
    }
}

// ---------------------------------------------------------------------------
// Resolving typedefs and qualifiers

/// A concrete type DIE (typedefs and qualifiers removed).
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// The DIE's tag; 0 for `void` (a typedef or qualifier of nothing).
    pub tag: u64,
    pub die: Ref,
    /// Section offset of the DIE in the unit it was read from.
    pub off: usize,
    pub size: u64,
    pub has_size: bool,
    pub enc: u8,
    /// Base types: the float format and the character kind.
    pub fmt: u8,
    pub ck: u8,
    pub target: Ref,
    pub has_target: bool,
    pub decl: bool,
}

const VOID_VIEW: View = View {
    tag: 0,
    die: NO_REF,
    off: 0,
    size: 1,
    has_size: true,
    enc: 0,
    fmt: FF_NONE,
    ck: 0,
    target: NO_REF,
    has_target: false,
    decl: false,
};

/// The outcome of a walk over type DIEs.
#[derive(Debug, Clone, Copy)]
pub enum Res {
    Here(View),
    /// The walk needs this unit; resume from `Ref` after `u32` hops.
    Ask(Request, Ref, u32),
}

enum Hop {
    Next(Ref),
    Done(View),
    Ask(Request),
}

/// Follows typedefs and qualifiers from `start` to a concrete type.
pub fn resolve(ctx: Ctx<'_>, start: Ref, hops0: u32) -> Result<Res, Error> {
    let mut r = start;
    let mut hops = hops0;
    while hops < MAX_HOPS {
        match hop(ctx, r)? {
            Hop::Next(n) => {
                r = n;
                hops += 1;
            }
            Hop::Done(v) => return Ok(Res::Here(v)),
            Hop::Ask(q) => return Ok(Res::Ask(q, r, hops)),
        }
    }
    Err(err0(Kind::BadDwarf))
}

fn hop(ctx: Ctx<'_>, r: Ref) -> Result<Hop, Error> {
    match locate(ctx, r) {
        Located::Here(off) => hop_here(ctx, r, off),
        Located::Ask(q) => Ok(Hop::Ask(unit_request(q))),
        Located::Nowhere => Err(err0(Kind::TypeUnavailable)),
    }
}

fn hop_here(ctx: Ctx<'_>, r: Ref, off: usize) -> Result<Hop, Error> {
    let t = fmt(attrs_at(ctx, off))?;
    if !is_transparent(t.tag) {
        return Ok(Hop::Done(view_of(ctx, t, r)?));
    }
    if !t.has_ty {
        return Ok(Hop::Done(VOID_VIEW));
    }
    Ok(Hop::Next(fmt(ref_of(ctx, t.ty))?))
}

/// The view of the concrete DIE `t` (reference `r`).
pub fn view_of(ctx: Ctx<'_>, t: Attrs, r: Ref) -> Result<View, Error> {
    let (ffmt, ck) = base_info(ctx, t)?;
    let target = target_of(ctx, t)?;
    Ok(View {
        tag: t.tag,
        die: r,
        off: t.offset,
        size: size_or_zero(t),
        has_size: byte_size(t).is_some(),
        enc: t.encoding as u8,
        fmt: ffmt,
        ck,
        target,
        has_target: t.has_ty,
        decl: t.declaration,
    })
}

fn size_or_zero(t: Attrs) -> u64 {
    match byte_size(t) {
        Some(s) => s,
        None => 0,
    }
}

/// `DW_AT_type` of `t`, `NO_REF` if absent.
fn target_of(ctx: Ctx<'_>, t: Attrs) -> Result<Ref, Error> {
    if !t.has_ty {
        return Ok(NO_REF);
    }
    fmt(ref_of(ctx, t.ty))
}

/// The float format and character kind of a base type (from its name).
fn base_info(ctx: Ctx<'_>, t: Attrs) -> Result<(u8, u8), Error> {
    if t.tag != DW_TAG_base_type {
        return Ok((FF_NONE, 0));
    }
    let name = fmt(name_of(ctx, t))?;
    let size = match byte_size(t) {
        Some(s) => s,
        None => 0,
    };
    let enc = t.encoding as u8;
    Ok((float_format(size, name), char_kind(enc, size, name)))
}

// ---------------------------------------------------------------------------
// Classes

/// The class of a concrete type (`dim`: the dimension an array is seen
/// from). The size of a pointer's or array's target is filled in later
/// (`size_of`); an enumeration's signedness too if it has an underlying
/// type.
pub fn class_of(ctx: Ctx<'_>, v: View, dim: u8) -> Result<Cls, Error> {
    match v.tag {
        0 => Ok(crate::types::prim_cls(P_VOID)),
        DW_TAG_base_type => Ok(base_class(v)),
        DW_TAG_enumeration_type => enum_class(ctx, v),
        DW_TAG_pointer_type => Ok(pointer_class(v, K_PTR)),
        DW_TAG_reference_type | DW_TAG_rvalue_reference_type => Ok(pointer_class(v, K_REF)),
        DW_TAG_array_type => array_class(ctx, v, dim),
        DW_TAG_subroutine_type => Ok(crate::types::prim_cls(P_FUNC)),
        DW_TAG_unspecified_type => Ok(pointer_class(v, K_PTR)),
        _ => Ok(record_class(v)),
    }
}

fn record_class(v: View) -> Cls {
    let mut c = NO_CLS;
    c.die = v.die;
    c.size = v.size;
    c.has_size = v.has_size;
    if is_record(v.tag) {
        c.kind = K_RECORD;
        c.decl = incomplete(v);
    } else {
        c.kind = K_OTHER;
    }
    c
}

fn incomplete(v: View) -> bool {
    v.decl || !v.has_size
}

fn base_class(v: View) -> Cls {
    let mut c = NO_CLS;
    c.die = v.die;
    c.size = v.size;
    c.has_size = v.has_size;
    c.enc = v.enc;
    c.ck = v.ck;
    c.fmt = v.fmt;
    c.kind = base_kind(v);
    c.signed = signed_base(v.enc, c.kind);
    c
}

fn signed_base(enc: u8, kind: u8) -> bool {
    enc == ldb_fmt::consts::DW_ATE_signed
        || enc == ldb_fmt::consts::DW_ATE_signed_char
        || kind == K_FLOAT
}

fn base_kind(v: View) -> u8 {
    match v.enc {
        ldb_fmt::consts::DW_ATE_boolean => K_BOOL,
        ldb_fmt::consts::DW_ATE_float => {
            if v.fmt == FF_NONE {
                K_OTHER
            } else {
                K_FLOAT
            }
        }
        ldb_fmt::consts::DW_ATE_signed
        | ldb_fmt::consts::DW_ATE_signed_char
        | ldb_fmt::consts::DW_ATE_unsigned
        | ldb_fmt::consts::DW_ATE_unsigned_char
        | ldb_fmt::consts::DW_ATE_UTF
        | ldb_fmt::consts::DW_ATE_UCS
        | ldb_fmt::consts::DW_ATE_ASCII
        | ldb_fmt::consts::DW_ATE_address => K_INT,
        _ => K_OTHER,
    }
}

/// An enumeration: an integer, signed if an enumerator is negative (the
/// underlying type, when present, decides later).
fn enum_class(ctx: Ctx<'_>, v: View) -> Result<Cls, Error> {
    let mut c = NO_CLS;
    c.kind = K_INT;
    c.is_enum = true;
    c.die = v.die;
    c.size = v.size;
    c.has_size = v.has_size;
    c.signed = any_negative(ctx, v.off)?;
    Ok(c)
}

fn any_negative(ctx: Ctx<'_>, off: usize) -> Result<bool, Error> {
    match fmt(first_child(ctx, off))? {
        None => Ok(false),
        Some(c) => negative_loop(ctx, c),
    }
}

fn negative_loop(ctx: Ctx<'_>, first: usize) -> Result<bool, Error> {
    let mut c = first;
    while c < ctx.unit.data.len() {
        let t = fmt(attrs_at(ctx, c))?;
        if t.tag == 0 {
            return Ok(false);
        }
        if t.tag == DW_TAG_enumerator && is_negative_value(ctx, t) {
            return Ok(true);
        }
        c = fmt(next_sibling(ctx, c))?;
    }
    Ok(false)
}

fn is_negative_value(ctx: Ctx<'_>, t: Attrs) -> bool {
    match ldb_fmt::ty::enum_value(ctx, t) {
        Some((_v, n)) => n,
        None => false,
    }
}

fn pointer_class(v: View, kind: u8) -> Cls {
    let mut c = NO_CLS;
    c.kind = kind;
    c.die = v.die;
    c.size = if v.has_size { v.size } else { 8 };
    c.has_size = true;
    c.target = if v.has_target {
        die_ty(v.target)
    } else {
        prim_ty(P_VOID)
    };
    c
}

fn array_class(ctx: Ctx<'_>, v: View, dim: u8) -> Result<Cls, Error> {
    let d = fmt(dims(ctx, v.off, dim as u32))?;
    let mut c = NO_CLS;
    c.kind = K_ARRAY;
    c.die = v.die;
    c.count = if d.status == DIM_OK { d.count } else { 0 };
    c.has_size = false;
    c.target = if (dim as u32) + 1 < d.n && dim < 250 {
        Ty {
            prim: P_DIE,
            ptr: 0,
            dim: dim + 1,
            die: v.die,
        }
    } else {
        die_ty(v.target)
    };
    if !v.has_target {
        c.target = prim_ty(P_VOID);
    }
    // An unknown or variable bound: the element size is still useful
    // (indexing), the array's size is not.
    if !(d.status == DIM_OK) {
        c.decl = true;
    }
    Ok(c)
}

/// The number of dimensions of the array DIE at `off`.
pub fn dim_count(ctx: Ctx<'_>, off: usize) -> Result<u32, Error> {
    let d = fmt(dims(ctx, off, 0))?;
    Ok(d.n)
}

// ---------------------------------------------------------------------------
// Sizes

/// Progress of a size computation: the size of `cur` (seen from
/// dimension `dim`) times `acc`.
#[derive(Debug, Clone, Copy)]
pub struct SizeSt {
    pub cur: Ref,
    pub dim: u8,
    pub acc: u64,
    pub hops: u32,
}

#[derive(Debug, Clone, Copy)]
pub enum SizeOut {
    /// The size, and whether it is known.
    Done(u64, bool),
    Ask(Request, SizeSt),
}

enum SizeHop {
    Next(SizeSt),
    Done(u64, bool),
}

/// The size of type `s.cur` times `s.acc`.
pub fn size_step(ctx: Ctx<'_>, start: SizeSt) -> Result<SizeOut, Error> {
    let mut s = start;
    while s.hops < MAX_HOPS {
        match locate(ctx, s.cur) {
            Located::Here(off) => match size_hop(ctx, s, off)? {
                SizeHop::Next(n) => s = n,
                SizeHop::Done(z, k) => return Ok(SizeOut::Done(z, k)),
            },
            Located::Ask(q) => return Ok(SizeOut::Ask(unit_request(q), s)),
            Located::Nowhere => return Ok(SizeOut::Done(0, false)),
        }
    }
    Err(err0(Kind::BadDwarf))
}

fn times(acc: u64, z: u64) -> SizeHop {
    match acc.checked_mul(z) {
        Some(v) => SizeHop::Done(v, true),
        None => SizeHop::Done(0, false),
    }
}

fn size_hop(ctx: Ctx<'_>, s: SizeSt, off: usize) -> Result<SizeHop, Error> {
    let t = fmt(attrs_at(ctx, off))?;
    let mut n = s;
    n.hops = s.hops + 1;
    if is_transparent(t.tag) {
        if !t.has_ty {
            return Ok(times(s.acc, 1));
        }
        n.cur = fmt(ref_of(ctx, t.ty))?;
        return Ok(SizeHop::Next(n));
    }
    if t.tag == DW_TAG_array_type {
        return array_hop(ctx, n, t, off);
    }
    Ok(sized(s.acc, t))
}

fn array_hop(ctx: Ctx<'_>, s: SizeSt, t: Attrs, off: usize) -> Result<SizeHop, Error> {
    let d = fmt(dims(ctx, off, s.dim as u32))?;
    if !(d.status == DIM_OK) || !t.has_ty {
        return Ok(SizeHop::Done(0, false));
    }
    let prod = match d.count.checked_mul(d.after) {
        Some(p) => p,
        None => return Ok(SizeHop::Done(0, false)),
    };
    let acc = match s.acc.checked_mul(prod) {
        Some(a) => a,
        None => return Ok(SizeHop::Done(0, false)),
    };
    let mut n = s;
    n.acc = acc;
    n.dim = 0;
    n.cur = fmt(ref_of(ctx, t.ty))?;
    Ok(SizeHop::Next(n))
}

/// A concrete non-array type: its byte size (pointers and references
/// default to 8, functions and `void` to 1, as gdb).
fn sized(acc: u64, t: Attrs) -> SizeHop {
    match byte_size(t) {
        Some(z) => times(acc, z),
        None => match t.tag {
            DW_TAG_pointer_type | DW_TAG_reference_type | DW_TAG_rvalue_reference_type => {
                times(acc, 8)
            }
            DW_TAG_subroutine_type | DW_TAG_unspecified_type => times(acc, 1),
            _ => SizeHop::Done(0, false),
        },
    }
}

// ---------------------------------------------------------------------------
// Members

/// Structures still to search for a member: their type and their offset
/// in the outermost structure; `virt` if reached through a virtual base.
#[derive(Debug, Clone, Copy)]
pub struct Queue {
    pub r: [Ref; MAX_QUEUE],
    pub off: [u64; MAX_QUEUE],
    pub virt: [bool; MAX_QUEUE],
    pub head: usize,
    pub tail: usize,
}

pub const EMPTY_QUEUE: Queue = Queue {
    r: [NO_REF; MAX_QUEUE],
    off: [0; MAX_QUEUE],
    virt: [false; MAX_QUEUE],
    head: 0,
    tail: 0,
};

pub fn enqueue(q: Queue, r: Ref, off: u64, virt: bool) -> Result<Queue, Error> {
    if q.tail >= MAX_QUEUE {
        return Err(err0(Kind::TooComplex));
    }
    let mut n = q;
    n.r[q.tail] = r;
    n.off[q.tail] = off;
    n.virt[q.tail] = virt;
    n.tail = q.tail + 1;
    Ok(n)
}

/// A member found.
#[derive(Debug, Clone, Copy)]
pub struct Member {
    pub ty: Ref,
    /// Byte offset in the outermost structure.
    pub off: u64,
    /// Bit fields: first bit (below 8) after `off` and width.
    pub bit_off: u16,
    pub bit_size: u16,
    pub virt: bool,
    pub is_static: bool,
    /// The location is not a constant offset.
    pub odd: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum Walk {
    Found(Member),
    Next(Queue),
}

enum Visit {
    Found(Member),
    Go(Queue),
}

/// Looks for member `name` among the children of the structure DIE at
/// `off` (at offset `base` in the outermost structure); anonymous members
/// and base classes go to the queue.
pub fn walk_members(
    ctx: Ctx<'_>,
    off: usize,
    name: &[u8],
    base: u64,
    virt: bool,
    q: Queue,
) -> Result<Walk, Error> {
    match fmt(first_child(ctx, off))? {
        None => Ok(Walk::Next(q)),
        Some(c) => members_loop(ctx, c, name, base, virt, q),
    }
}

fn members_loop(
    ctx: Ctx<'_>,
    first: usize,
    name: &[u8],
    base: u64,
    virt: bool,
    q: Queue,
) -> Result<Walk, Error> {
    let mut c = first;
    let mut qq = q;
    while c < ctx.unit.data.len() {
        let t = fmt(attrs_at(ctx, c))?;
        if t.tag == 0 {
            return Ok(Walk::Next(qq));
        }
        match visit(ctx, t, name, base, virt, qq)? {
            Visit::Found(m) => return Ok(Walk::Found(m)),
            Visit::Go(q2) => qq = q2,
        }
        c = fmt(next_sibling(ctx, c))?;
    }
    Ok(Walk::Next(qq))
}

fn visit(
    ctx: Ctx<'_>,
    t: Attrs,
    name: &[u8],
    base: u64,
    virt: bool,
    q: Queue,
) -> Result<Visit, Error> {
    match t.tag {
        DW_TAG_member | DW_TAG_variable => visit_member(ctx, t, name, base, virt, q),
        DW_TAG_inheritance => visit_base(ctx, t, base, virt, q),
        _ => Ok(Visit::Go(q)),
    }
}

fn visit_member(
    ctx: Ctx<'_>,
    t: Attrs,
    name: &[u8],
    base: u64,
    virt: bool,
    q: Queue,
) -> Result<Visit, Error> {
    if t.has_name {
        let n = fmt(name_of(ctx, t))?;
        if crate::lex::word_is(n, name) {
            return Ok(Visit::Found(member_info(ctx, t, base, virt)?));
        }
        // gdb also takes an empty name for an anonymous member.
        if n.len() > 0 {
            return Ok(Visit::Go(q));
        }
    }
    if t.tag != DW_TAG_member || !t.has_ty {
        return Ok(Visit::Go(q));
    }
    let r = fmt(ref_of(ctx, t.ty))?;
    let off = offset_of(ctx, t);
    Ok(Visit::Go(enqueue(q, r, base.wrapping_add(off), virt)?))
}

fn visit_base(ctx: Ctx<'_>, t: Attrs, base: u64, virt: bool, q: Queue) -> Result<Visit, Error> {
    if !t.has_ty {
        return Ok(Visit::Go(q));
    }
    let r = fmt(ref_of(ctx, t.ty))?;
    if constant_location(ctx, t) {
        let off = offset_of(ctx, t);
        return Ok(Visit::Go(enqueue(q, r, base.wrapping_add(off), virt)?));
    }
    Ok(Visit::Go(enqueue(q, r, base, true)?))
}

/// True if the member's location is absent or a constant offset.
fn constant_location(ctx: Ctx<'_>, t: Attrs) -> bool {
    if !t.has_member_location {
        return true;
    }
    member_offset(ctx, t.member_location).is_some()
}

/// True for a member that is a static data member (no storage in the
/// object).
fn is_static_member(t: Attrs) -> bool {
    if t.tag == DW_TAG_variable {
        return true;
    }
    if t.has_member_location {
        return false;
    }
    t.declaration || t.external
}

/// `DW_AT_data_member_location` as a constant (0 if absent or not one).
fn offset_of(ctx: Ctx<'_>, t: Attrs) -> u64 {
    if !t.has_member_location {
        return 0;
    }
    match member_offset(ctx, t.member_location) {
        Some(o) => o,
        None => 0,
    }
}

fn member_info(ctx: Ctx<'_>, t: Attrs, base: u64, virt: bool) -> Result<Member, Error> {
    if !t.has_ty {
        return Err(err0(Kind::BadDwarf));
    }
    let ty = fmt(ref_of(ctx, t.ty))?;
    let loc = offset_of(ctx, t);
    let (bits_at, width) = bit_place(t, loc);
    Ok(Member {
        ty,
        off: base.wrapping_add(bits_at / 8),
        bit_off: (bits_at % 8) as u16,
        bit_size: width,
        virt,
        is_static: is_static_member(t),
        odd: !constant_location(ctx, t),
    })
}

/// The bit position of a member from the start of its structure and its
/// width (0: not a bit field). DWARF 4+ `DW_AT_data_bit_offset`, or DWARF 2
/// `DW_AT_bit_offset` counted from the most significant bit of a storage
/// unit of `DW_AT_byte_size` bytes.
fn bit_place(t: Attrs, loc: u64) -> (u64, u16) {
    let width = if t.has_bit_size {
        match constant(t.bit_size) {
            Some(w) => w,
            None => 0,
        }
    } else {
        0
    };
    let bytes_at = loc.wrapping_mul(8);
    if width == 0 || width > 64 {
        return (bytes_at, 0);
    }
    if t.has_data_bit_offset {
        return match constant(t.data_bit_offset) {
            Some(b) => (b, width as u16),
            None => (bytes_at, 0),
        };
    }
    if t.has_bit_offset {
        return old_bit_place(t, bytes_at, width);
    }
    (bytes_at, width as u16)
}

fn old_bit_place(t: Attrs, bytes_at: u64, width: u64) -> (u64, u16) {
    let storage = match byte_size(t) {
        Some(s) => s,
        None => return (bytes_at, 0),
    };
    let from_msb = match constant(t.bit_offset) {
        Some(b) => b,
        None => return (bytes_at, 0),
    };
    let unit_bits = storage.wrapping_mul(8);
    match from_msb.checked_add(width) {
        Some(used) => {
            if used > unit_bits || storage > 16 {
                (bytes_at, 0)
            } else {
                (bytes_at.wrapping_add(unit_bits - used), width as u16)
            }
        }
        None => (bytes_at, 0),
    }
}

// ---------------------------------------------------------------------------
// Enumerators, base types, names

/// The value of enumerator `name` of the enumeration DIE at `off`.
pub fn find_enumerator(ctx: Ctx<'_>, off: usize, name: &[u8]) -> Result<Option<u64>, Error> {
    match fmt(first_child(ctx, off))? {
        None => Ok(None),
        Some(c) => enumerator_loop(ctx, c, name),
    }
}

fn enumerator_loop(ctx: Ctx<'_>, first: usize, name: &[u8]) -> Result<Option<u64>, Error> {
    let mut c = first;
    while c < ctx.unit.data.len() {
        let t = fmt(attrs_at(ctx, c))?;
        if t.tag == 0 {
            return Ok(None);
        }
        if t.tag == DW_TAG_enumerator && name_is(ctx, t, name)? {
            return Ok(enumerator_value(ctx, t));
        }
        c = fmt(next_sibling(ctx, c))?;
    }
    Ok(None)
}

fn enumerator_value(ctx: Ctx<'_>, t: Attrs) -> Option<u64> {
    match ldb_fmt::ty::enum_value(ctx, t) {
        Some((v, _n)) => Some(v),
        None => None,
    }
}

fn name_is(ctx: Ctx<'_>, t: Attrs, name: &[u8]) -> Result<bool, Error> {
    if !t.has_name {
        return Ok(false);
    }
    let n = fmt(name_of(ctx, t))?;
    Ok(crate::lex::word_is(n, name))
}

/// An enumerator `name` of an enumeration among the unit's top-level
/// entries: the enumeration and the value.
pub fn unit_enumerator(ctx: Ctx<'_>, name: &[u8]) -> Result<Option<(Ref, u64)>, Error> {
    let root = fmt(ldb_fmt::ty::first_child(ctx, ctx.unit.header.entries_off))?;
    match root {
        None => Ok(None),
        Some(c) => unit_enum_loop(ctx, c, name),
    }
}

fn unit_enum_loop(ctx: Ctx<'_>, first: usize, name: &[u8]) -> Result<Option<(Ref, u64)>, Error> {
    let mut c = first;
    while c < ctx.unit.data.len() {
        let t = fmt(attrs_at(ctx, c))?;
        if t.tag == 0 {
            return Ok(None);
        }
        if t.tag == DW_TAG_enumeration_type && t.has_children {
            match find_enumerator(ctx, c, name)? {
                Some(v) => return Ok(Some((here(ctx, c), v))),
                None => {}
            }
        }
        c = fmt(next_sibling(ctx, c))?;
    }
    Ok(None)
}

/// A base type DIE of the unit named like primitive `p` (searched among the
/// unit's top-level entries).
pub fn find_base(ctx: Ctx<'_>, p: u8) -> Result<Option<Ref>, Error> {
    let root = fmt(ldb_fmt::ty::first_child(ctx, ctx.unit.header.entries_off))?;
    match root {
        None => Ok(None),
        Some(c) => base_loop(ctx, c, p),
    }
}

fn base_loop(ctx: Ctx<'_>, first: usize, p: u8) -> Result<Option<Ref>, Error> {
    let mut c = first;
    while c < ctx.unit.data.len() {
        let t = fmt(attrs_at(ctx, c))?;
        if t.tag == 0 {
            return Ok(None);
        }
        if t.tag == DW_TAG_base_type && base_name_is(ctx, t, p)? {
            return Ok(Some(here(ctx, c)));
        }
        c = fmt(next_sibling(ctx, c))?;
    }
    Ok(None)
}

fn base_name_is(ctx: Ctx<'_>, t: Attrs, p: u8) -> Result<bool, Error> {
    let n = fmt(name_of(ctx, t))?;
    Ok(prim_named(p, n))
}

/// True if `n` is a DWARF spelling (GCC's or Clang's) of primitive `p`.
pub fn prim_named(p: u8, n: &[u8]) -> bool {
    use crate::lex::word_is as w;
    match p {
        P_INT => w(n, b"int"),
        P_UINT => w(n, b"unsigned int"),
        P_LONG => w(n, b"long int") || w(n, b"long"),
        P_ULONG => w(n, b"long unsigned int") || w(n, b"unsigned long"),
        P_LLONG => w(n, b"long long int") || w(n, b"long long"),
        P_ULLONG => w(n, b"long long unsigned int") || w(n, b"unsigned long long"),
        P_CHAR => w(n, b"char"),
        P_SCHAR => w(n, b"signed char"),
        P_UCHAR => w(n, b"unsigned char"),
        P_SHORT => w(n, b"short int") || w(n, b"short"),
        P_USHORT => w(n, b"short unsigned int") || w(n, b"unsigned short"),
        _ => prim_named_more(p, n),
    }
}

fn prim_named_more(p: u8, n: &[u8]) -> bool {
    use crate::lex::word_is as w;
    match p {
        P_FLOAT => w(n, b"float"),
        P_DOUBLE => w(n, b"double"),
        P_LDOUBLE => w(n, b"long double"),
        P_BOOL => w(n, b"_Bool") || w(n, b"bool"),
        P_WCHAR => w(n, b"wchar_t"),
        P_CHAR16 => w(n, b"char16_t"),
        P_CHAR32 => w(n, b"char32_t"),
        _ => false,
    }
}

/// The simple name of a type for a pointer the DWARF does not spell: the
/// first named type down the chain, after the pointers on the way.
#[derive(Debug, Clone, Copy)]
pub enum NameOut {
    /// The text, its length, and the pointer levels met.
    Done([u8; 64], usize, u8),
    Ask(Request, Ref, u8),
}

enum NameHop {
    Next(Ref, u8),
    Done([u8; 64], usize, u8),
    /// An array of `u64` elements of type `Ref`.
    Array(Ref, u64),
}

/// A pointer to an array met on the way: `elem (*)[count]`.
#[derive(Debug, Clone, Copy)]
struct NameArr {
    has: bool,
    stars: u8,
    count: u64,
}

const NO_ARR: NameArr = NameArr {
    has: false,
    stars: 0,
    count: 0,
};

/// Names the type `start` with `stars0` pointer levels above it. A pointer
/// to a one-dimensional array is named `T (*)[N]` (and its levels are part
/// of the text: the stars returned are 0).
pub fn name_step(ctx: Ctx<'_>, start: Ref, stars0: u8, lang: u8) -> Result<NameOut, Error> {
    let mut r = start;
    let mut stars = stars0;
    let mut arr = NO_ARR;
    let mut hops: u32 = 0;
    while hops < MAX_HOPS {
        match locate(ctx, r) {
            Located::Here(off) => match name_hop(ctx, off, stars, lang)? {
                NameHop::Next(n, s) => {
                    r = n;
                    stars = s;
                }
                NameHop::Done(b, n, s) => return Ok(named(b, n, s, arr)),
                NameHop::Array(el, count) => {
                    if arr.has || stars == 0 {
                        return Ok(NameOut::Done(text_of(b"?"), 1, stars));
                    }
                    arr = NameArr {
                        has: true,
                        stars,
                        count,
                    };
                    stars = 0;
                    r = el;
                }
            },
            Located::Ask(q) => return Ok(asked(unit_request(q), r, stars, arr)),
            Located::Nowhere => return Ok(NameOut::Done(text_of(b"?"), 1, stars)),
        }
        hops += 1;
    }
    Ok(NameOut::Done(text_of(b"?"), 1, stars))
}

/// A request in the middle of naming: resumable unless past an array.
fn asked(q: Request, r: Ref, stars: u8, arr: NameArr) -> NameOut {
    if arr.has {
        return NameOut::Done(text_of(b"?"), 1, stars);
    }
    NameOut::Ask(q, r, stars)
}

/// The final name: `name`, or `name [*...] (*...)[N]` past an array.
fn named(b: [u8; 64], n: usize, stars: u8, arr: NameArr) -> NameOut {
    if !arr.has {
        return NameOut::Done(b, n, stars);
    }
    let base = if n <= 64 { n } else { 64 };
    let mut t = ldb_fmt::out::push_str(ldb_fmt::out::EMPTY_TOK, &b[..base]);
    if stars > 0 {
        t = push_stars(ldb_fmt::out::push(t, b' '), stars);
    }
    let t2 = push_stars(ldb_fmt::out::push_str(t, b" ("), arr.stars);
    let t3 = ldb_fmt::out::push_u64(ldb_fmt::out::push_str(t2, b")["), arr.count);
    let t4 = ldb_fmt::out::push(t3, b']');
    let (out, len) = put_text([0u8; 64], 0, ldb_fmt::out::bytes(&t4));
    NameOut::Done(out, len, 0)
}

fn push_stars(t: ldb_fmt::out::Tok, n: u8) -> ldb_fmt::out::Tok {
    let mut r = t;
    let mut i: u8 = 0;
    while i < n && i < 32 {
        r = ldb_fmt::out::push(r, b'*');
        i += 1;
    }
    r
}

fn name_hop(ctx: Ctx<'_>, off: usize, stars: u8, lang: u8) -> Result<NameHop, Error> {
    let t = fmt(attrs_at(ctx, off))?;
    if t.tag == DW_TAG_array_type {
        return array_hop_name(ctx, t, off, stars);
    }
    if !is_through(t.tag) {
        return named_hop(ctx, t, stars, lang);
    }
    let s = more_stars(t.tag, stars);
    if t.has_ty {
        return Ok(NameHop::Next(fmt(ref_of(ctx, t.ty))?, s));
    }
    Ok(NameHop::Done(text_of(b"void"), 4, s))
}

fn array_hop_name(ctx: Ctx<'_>, t: Attrs, off: usize, stars: u8) -> Result<NameHop, Error> {
    let d = fmt(dims(ctx, off, 0))?;
    if !(d.n == 1 && d.status == DIM_OK && t.has_ty) {
        return Ok(NameHop::Done(text_of(b"?"), 1, stars));
    }
    Ok(NameHop::Array(fmt(ref_of(ctx, t.ty))?, d.count))
}

/// Pointers and qualifiers: the name is further down.
fn is_through(tag: u64) -> bool {
    matches!(
        tag,
        DW_TAG_pointer_type
            | DW_TAG_const_type
            | DW_TAG_volatile_type
            | DW_TAG_restrict_type
            | DW_TAG_atomic_type
    )
}

fn more_stars(tag: u64, stars: u8) -> u8 {
    if tag == DW_TAG_pointer_type && stars < 250 {
        stars + 1
    } else {
        stars
    }
}

fn named_hop(ctx: Ctx<'_>, t: Attrs, stars: u8, lang: u8) -> Result<NameHop, Error> {
    let name = fmt(name_of(ctx, t))?;
    if name.len() == 0 || name.len() > 48 {
        return Ok(NameHop::Done(text_of(b"?"), 1, stars));
    }
    let kw = keyword_of(t.tag, lang);
    let (b, n) = join(kw, name);
    Ok(NameHop::Done(b, n, stars))
}

/// `struct `, `union ` or `enum ` in C; nothing otherwise.
fn keyword_of(tag: u64, lang: u8) -> u8 {
    if lang == LANG_CXX {
        return 0;
    }
    match tag {
        DW_TAG_structure_type => 1,
        DW_TAG_union_type => 2,
        DW_TAG_enumeration_type => 3,
        _ => 0,
    }
}

fn join(kw: u8, name: &[u8]) -> ([u8; 64], usize) {
    let (b1, n1) = keyword_text(kw);
    put_text(b1, n1, name)
}

fn keyword_text(kw: u8) -> ([u8; 64], usize) {
    match kw {
        1 => put_text([0u8; 64], 0, b"struct "),
        2 => put_text([0u8; 64], 0, b"union "),
        3 => put_text([0u8; 64], 0, b"enum "),
        _ => ([0u8; 64], 0),
    }
}

fn text_of(s: &[u8]) -> [u8; 64] {
    let (b, _n) = put_text([0u8; 64], 0, s);
    b
}

/// Appends `s` at `n` (as much as fits).
pub fn put_text(b: [u8; 64], n: usize, s: &[u8]) -> ([u8; 64], usize) {
    let mut r = b;
    let mut k = n;
    let mut i: usize = 0;
    while i < s.len() && k < 64 {
        r[k] = s[i];
        k += 1;
        i += 1;
    }
    (r, k)
}

/// The tag of the DIE `r` if it is in the context's unit (0 otherwise).
pub fn tag_here(ctx: Ctx<'_>, r: Ref) -> u64 {
    match locate(ctx, r) {
        Located::Here(off) => match attrs_at(ctx, off) {
            Ok(t) => t.tag,
            Err(_) => 0,
        },
        _ => 0,
    }
}
