//! The type model: references to DIEs across units, the attributes of one
//! type (or member, subrange, enumerator) DIE read in one pass, and the
//! child walks the renderer needs (array dimensions, enumerators,
//! members).
//!
//! Nothing here asks the caller for anything: a function reads DIEs of the
//! unit in the context it is given, and `locate` says whether a reference
//! is in that unit or which `Request` brings its unit.

use crate::consts::*;
use crate::{Ctx, Error, Request};
use ldb_bytes::{leb128, read};
use ldb_dwarf::consts::*;
use ldb_dwarf::tables::{str_offset, string_at};
use ldb_dwarf::{AttrValue, Attribute, Die};

/// Kinds of `Ref`.
pub const RK_NONE: u8 = 0;
/// A DIE at section offset `off` in the unit at section offset `unit`.
pub const RK_DIE: u8 = 1;
/// A DIE at section offset `off` in some unit of section `src` (a
/// `DW_FORM_ref_addr` or supplementary reference not in the current unit).
pub const RK_FIND: u8 = 2;
/// The type of the type unit with signature `off`.
pub const RK_SIG: u8 = 3;

/// A reference to a type DIE. Plain data, kept in the renderer's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ref {
    pub kind: u8,
    pub src: u8,
    pub unit: usize,
    pub off: u64,
}

pub const NO_REF: Ref = Ref {
    kind: RK_NONE,
    src: 0,
    unit: 0,
    off: 0,
};

/// Where a reference is, seen from a context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Located {
    /// In the context's unit, at this section offset.
    Here(usize),
    /// In another unit: this request brings it.
    Ask(Request),
    /// Not a reference (`RK_NONE`), or a signature that names no DIE.
    Nowhere,
}

/// True if section offset `off` is among the entries of the context's unit.
pub fn in_unit(ctx: Ctx<'_>, off: u64) -> bool {
    let h = ctx.unit.header;
    off >= h.entries_off as u64 && off < h.end as u64 && off < ctx.unit.data.len() as u64
}

/// The type DIE of the context's unit if it is the type unit with
/// signature `sig`.
fn type_unit_die(ctx: Ctx<'_>, sig: u64) -> Option<usize> {
    let h = ctx.unit.header;
    if !h.is_type_unit() || h.type_signature != sig {
        return None;
    }
    match (h.offset as u64).checked_add(h.type_offset) {
        Some(off) => {
            if in_unit(ctx, off) {
                Some(off as usize)
            } else {
                None
            }
        }
        None => None,
    }
}

/// Where `r` is, seen from `ctx`.
pub fn locate(ctx: Ctx<'_>, r: Ref) -> Located {
    match r.kind {
        RK_DIE => {
            if ctx.src == r.src && ctx.unit.header.offset == r.unit && in_unit(ctx, r.off) {
                Located::Here(r.off as usize)
            } else {
                Located::Ask(Request::Unit {
                    src: r.src,
                    offset: r.unit as u64,
                })
            }
        }
        RK_FIND => {
            if ctx.src == r.src && in_unit(ctx, r.off) {
                Located::Here(r.off as usize)
            } else {
                Located::Ask(Request::UnitOf {
                    src: r.src,
                    die: r.off,
                })
            }
        }
        RK_SIG => match type_unit_die(ctx, r.off) {
            Some(off) => Located::Here(off),
            None => Located::Ask(Request::Signature { sig: r.off }),
        },
        _ => Located::Nowhere,
    }
}

/// The reference for a DIE found in the context's unit.
pub fn here(ctx: Ctx<'_>, off: usize) -> Ref {
    Ref {
        kind: RK_DIE,
        src: ctx.src,
        unit: ctx.unit.header.offset,
        off: off as u64,
    }
}

/// The section a `DW_FORM_ref_addr` of the context's unit points into.
fn info_src(ctx: Ctx<'_>) -> u8 {
    if ctx.src == SRC_SUP {
        SRC_SUP
    } else {
        SRC_INFO
    }
}

/// The reference a `DW_AT_type`-like attribute value makes from the
/// context's unit. Not a reference form: `Err(BadDwarf)`.
pub fn ref_of(ctx: Ctx<'_>, v: AttrValue) -> Result<Ref, Error> {
    match v {
        AttrValue::UnitRef(rel) => match ctx.unit.header.unit_ref_offset(rel) {
            Ok(off) => Ok(here(ctx, off)),
            Err(_) => Err(Error::BadDwarf),
        },
        AttrValue::InfoRef(off) => Ok(far_ref(ctx, info_src(ctx), off)),
        AttrValue::SupRef(off) => Ok(far_ref(ctx, SRC_SUP, off)),
        AttrValue::Sig8(sig) => Ok(Ref {
            kind: RK_SIG,
            src: 0,
            unit: 0,
            off: sig,
        }),
        _ => Err(Error::BadDwarf),
    }
}

/// A reference to section offset `off` of section `src`: in the current
/// unit if it lies there.
pub fn far_ref(ctx: Ctx<'_>, src: u8, off: u64) -> Ref {
    if ctx.src == src && in_unit(ctx, off) {
        here(ctx, off as usize)
    } else {
        Ref {
            kind: RK_FIND,
            src,
            unit: 0,
            off,
        }
    }
}

// ---------------------------------------------------------------------------
// Attributes

/// The attributes of one DIE that rendering uses, raw. `has_*` says whether
/// the attribute was present.
#[derive(Debug, Clone, Copy)]
pub struct Attrs {
    pub tag: u64,
    pub offset: usize,
    pub has_children: bool,
    /// Section offset just past the attributes: the first child.
    pub end: usize,
    pub name: AttrValue,
    pub has_name: bool,
    pub ty: AttrValue,
    pub has_ty: bool,
    pub byte_size: AttrValue,
    pub has_byte_size: bool,
    pub encoding: u64,
    pub bit_size: AttrValue,
    pub has_bit_size: bool,
    pub data_bit_offset: AttrValue,
    pub has_data_bit_offset: bool,
    pub bit_offset: AttrValue,
    pub has_bit_offset: bool,
    pub member_location: AttrValue,
    pub has_member_location: bool,
    pub upper: AttrValue,
    pub upper_form: u64,
    pub has_upper: bool,
    pub lower: AttrValue,
    pub has_lower: bool,
    pub count: AttrValue,
    pub has_count: bool,
    pub const_value: AttrValue,
    pub has_const_value: bool,
    pub signature: AttrValue,
    pub has_signature: bool,
    pub containing: AttrValue,
    pub has_containing: bool,
    pub byte_stride: AttrValue,
    pub has_byte_stride: bool,
    pub has_bit_stride: bool,
    pub declaration: bool,
    pub external: bool,
    pub prototyped: bool,
}

const ZERO: AttrValue = AttrValue::Udata(0);

/// Attributes of a null entry or before any attribute is read.
pub const NO_ATTRS: Attrs = Attrs {
    tag: 0,
    offset: 0,
    has_children: false,
    end: 0,
    name: ZERO,
    has_name: false,
    ty: ZERO,
    has_ty: false,
    byte_size: ZERO,
    has_byte_size: false,
    encoding: 0,
    bit_size: ZERO,
    has_bit_size: false,
    data_bit_offset: ZERO,
    has_data_bit_offset: false,
    bit_offset: ZERO,
    has_bit_offset: false,
    member_location: ZERO,
    has_member_location: false,
    upper: ZERO,
    upper_form: 0,
    has_upper: false,
    lower: ZERO,
    has_lower: false,
    count: ZERO,
    has_count: false,
    const_value: ZERO,
    has_const_value: false,
    signature: ZERO,
    has_signature: false,
    containing: ZERO,
    has_containing: false,
    byte_stride: ZERO,
    has_byte_stride: false,
    has_bit_stride: false,
    declaration: false,
    external: false,
    prototyped: false,
};

/// Records attribute `a` in `t`.
fn apply(t: Attrs, a: Attribute) -> Attrs {
    let mut r = t;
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
            r.byte_size = v;
            r.has_byte_size = true;
        }
        DW_AT_encoding => r.encoding = flag_or_const(v),
        DW_AT_bit_size => {
            r.bit_size = v;
            r.has_bit_size = true;
        }
        DW_AT_data_bit_offset => {
            r.data_bit_offset = v;
            r.has_data_bit_offset = true;
        }
        DW_AT_bit_offset => {
            r.bit_offset = v;
            r.has_bit_offset = true;
        }
        DW_AT_data_member_location => {
            r.member_location = v;
            r.has_member_location = true;
        }
        DW_AT_upper_bound => {
            r.upper = v;
            r.upper_form = a.form;
            r.has_upper = true;
        }
        _ => return apply_more(r, a),
    }
    r
}

/// The rest of `apply` (one match each, to keep them small).
fn apply_more(t: Attrs, a: Attribute) -> Attrs {
    let mut r = t;
    let v = a.value;
    match a.name {
        DW_AT_lower_bound => {
            r.lower = v;
            r.has_lower = true;
        }
        DW_AT_count => {
            r.count = v;
            r.has_count = true;
        }
        DW_AT_const_value => {
            r.const_value = v;
            r.has_const_value = true;
        }
        DW_AT_signature => {
            r.signature = v;
            r.has_signature = true;
        }
        DW_AT_containing_type => {
            r.containing = v;
            r.has_containing = true;
        }
        DW_AT_byte_stride => {
            r.byte_stride = v;
            r.has_byte_stride = true;
        }
        DW_AT_bit_stride => r.has_bit_stride = true,
        DW_AT_declaration => r.declaration = is_true(v),
        DW_AT_external => r.external = is_true(v),
        DW_AT_prototyped => r.prototyped = is_true(v),
        _ => {}
    }
    r
}

/// A flag attribute's value (any constant form counts as true if nonzero).
fn is_true(v: AttrValue) -> bool {
    match v {
        AttrValue::Flag(b) => b,
        AttrValue::Udata(x) => x != 0,
        AttrValue::Sdata(x) => x != 0,
        _ => false,
    }
}

/// A small constant attribute (`DW_AT_encoding`), 0 if not a constant.
fn flag_or_const(v: AttrValue) -> u64 {
    match v {
        AttrValue::Udata(x) => x,
        AttrValue::Sdata(x) => x as u64,
        _ => 0,
    }
}

/// Reads the DIE at section offset `off` of the context's unit and all its
/// attributes.
pub fn attrs_at(ctx: Ctx<'_>, off: usize) -> Result<Attrs, Error> {
    let d = ctx.unit.die_at(off)?;
    let mut t = NO_ATTRS;
    t.tag = d.tag;
    t.offset = d.offset;
    t.has_children = d.has_children;
    if d.is_null() {
        t.end = d.attrs_off;
        return Ok(t);
    }
    collect(ctx, d, t)
}

/// The attribute loop of `attrs_at`.
fn collect(ctx: Ctx<'_>, d: Die, start: Attrs) -> Result<Attrs, Error> {
    let mut t = start;
    let mut c = ctx.unit.attrs(d);
    // Every specification is at least two bytes of `.debug_abbrev`.
    while c.spec_off < ctx.unit.abbrevs.data.len() {
        match ctx.unit.next_attr(c)? {
            None => {
                t.end = c.value_off;
                return Ok(t);
            }
            Some((a, next)) => {
                t = apply(t, a);
                c = next;
            }
        }
    }
    Err(Error::BadDwarf)
}

/// The bytes of a string-class attribute value (empty for other forms).
pub fn string_of<'a>(ctx: Ctx<'a>, v: AttrValue) -> Result<&'a [u8], Error> {
    match v {
        AttrValue::InlineString(off, len) => match read::sub(ctx.unit.data, off, len) {
            Ok(s) => Ok(s),
            Err(_) => Err(Error::BadDwarf),
        },
        AttrValue::Strp(o) => Ok(string_at(ctx.str, o)?),
        AttrValue::LineStrp(o) => Ok(string_at(ctx.line_str, o)?),
        AttrValue::StrpSup(o) => Ok(string_at(ctx.sup_str, o)?),
        AttrValue::StrIndex(i) => {
            let o = str_offset(
                ctx.str_offsets,
                ctx.unit.header.offset_size,
                ctx.str_offsets_base,
                i,
            )?;
            Ok(string_at(ctx.str, o)?)
        }
        _ => Ok(&[]),
    }
}

/// The name of a DIE (empty if it has none).
pub fn name_of<'a>(ctx: Ctx<'a>, t: Attrs) -> Result<&'a [u8], Error> {
    if t.has_name {
        string_of(ctx, t.name)
    } else {
        Ok(&[])
    }
}

/// An unsigned constant: `Some` for the constant forms (a negative `sdata`
/// is returned as its two's-complement bits).
pub fn constant(v: AttrValue) -> Option<u64> {
    match v {
        AttrValue::Udata(x) => Some(x),
        AttrValue::Sdata(x) => Some(x as u64),
        AttrValue::Data16(lo, _hi) => Some(lo),
        _ => None,
    }
}

/// `DW_AT_byte_size` if it is a constant.
pub fn byte_size(t: Attrs) -> Option<u64> {
    if t.has_byte_size {
        constant(t.byte_size)
    } else {
        None
    }
}

/// True for the tags that only qualify or rename another type.
pub fn is_transparent(tag: u64) -> bool {
    matches!(
        tag,
        DW_TAG_typedef
            | DW_TAG_const_type
            | DW_TAG_volatile_type
            | DW_TAG_restrict_type
            | DW_TAG_atomic_type
            | DW_TAG_immutable_type
            | DW_TAG_packed_type
            | DW_TAG_shared_type
            | DW_TAG_template_alias
    )
}

/// True for structure-like tags.
pub fn is_record(tag: u64) -> bool {
    matches!(
        tag,
        DW_TAG_structure_type | DW_TAG_class_type | DW_TAG_union_type | DW_TAG_interface_type
    )
}

// ---------------------------------------------------------------------------
// Character kinds of base types

pub const CK_NONE: u8 = 0;
/// `char`, `signed char`, `unsigned char`: `'a'`, `"..."`.
pub const CK_CHAR: u8 = 1;
/// `char8_t`: `u8'a'`.
pub const CK_UTF8: u8 = 2;
/// `char16_t`: `u'a'`.
pub const CK_UTF16: u8 = 3;
/// `char32_t`: `U'a'`.
pub const CK_UTF32: u8 = 4;
/// `wchar_t`: `L'a'`.
pub const CK_WCHAR: u8 = 5;

/// True if `s` is the name `wchar_t`.
fn is_wchar_name(s: &[u8]) -> bool {
    s.len() == 7
        && s[0] == b'w'
        && s[1] == b'c'
        && s[2] == b'h'
        && s[3] == b'a'
        && s[4] == b'r'
        && s[5] == b'_'
        && s[6] == b't'
}

/// The character kind of a base type of `size` bytes, encoding `enc` and
/// name `name`.
pub fn char_kind(enc: u8, size: u64, name: &[u8]) -> u8 {
    match enc {
        DW_ATE_signed_char | DW_ATE_unsigned_char => {
            if size == 1 {
                CK_CHAR
            } else {
                CK_NONE
            }
        }
        DW_ATE_UTF => utf_kind(size),
        DW_ATE_signed | DW_ATE_unsigned => {
            if (size == 4 || size == 2) && is_wchar_name(name) {
                CK_WCHAR
            } else {
                CK_NONE
            }
        }
        _ => CK_NONE,
    }
}

/// The character kind a typedef's name gives (C's `wchar_t`, `char16_t`,
/// `char32_t` and `char8_t` are typedefs of integer types, which gdb shows
/// as characters).
pub fn typedef_char_kind(name: &[u8]) -> u8 {
    if is_wchar_name(name) {
        return CK_WCHAR;
    }
    if name.len() != 8
        || name[0] != b'c'
        || name[1] != b'h'
        || name[2] != b'a'
        || name[3] != b'r'
        || name[6] != b'_'
        || name[7] != b't'
    {
        return CK_NONE;
    }
    match (name[4], name[5]) {
        (b'1', b'6') => CK_UTF16,
        (b'3', b'2') => CK_UTF32,
        _ => CK_NONE,
    }
}

/// The character kind of a base type reached through a typedef with
/// character kind `hint`: the hint if the sizes agree, else the base
/// type's own kind.
pub fn hinted_kind(hint: u8, enc: u8, size: u64, name: &[u8]) -> u8 {
    if hint_fits(hint, size) && is_integral(enc) {
        hint
    } else {
        char_kind(enc, size, name)
    }
}

/// True if a character kind from a typedef name fits a base type of `size`
/// bytes.
fn hint_fits(hint: u8, size: u64) -> bool {
    match hint {
        CK_WCHAR => size == 2 || size == 4,
        CK_UTF16 => size == 2,
        CK_UTF32 => size == 4,
        CK_UTF8 => size == 1,
        _ => false,
    }
}

/// True for the integer encodings a character typedef can stand on.
fn is_integral(enc: u8) -> bool {
    enc == DW_ATE_signed
        || enc == DW_ATE_unsigned
        || enc == DW_ATE_UTF
        || enc == DW_ATE_unsigned_char
}

fn utf_kind(size: u64) -> u8 {
    match size {
        1 => CK_UTF8,
        2 => CK_UTF16,
        4 => CK_UTF32,
        _ => CK_NONE,
    }
}

// ---------------------------------------------------------------------------
// Children

/// Section offset of the first child of the DIE at `off`, or `None`.
pub fn first_child(ctx: Ctx<'_>, off: usize) -> Result<Option<usize>, Error> {
    let d = ctx.unit.die_at(off)?;
    Ok(ctx.unit.first_child(d)?)
}

/// The sibling after the (non-null) DIE `t`, checked to move forward.
pub fn next_sibling(ctx: Ctx<'_>, off: usize) -> Result<usize, Error> {
    let d = ctx.unit.die_at(off)?;
    let next = ctx.unit.sibling(d)?;
    if next <= off {
        return Err(Error::BadDwarf);
    }
    Ok(next)
}

/// One array dimension: its element count, or why it has none.
pub const DIM_OK: u8 = 0;
/// No bound (`int a[]`).
pub const DIM_UNKNOWN: u8 = 1;
/// A bound computed at run time (a variable-length array).
pub const DIM_VLA: u8 = 2;

/// The count of a subrange DIE: (status, count).
pub fn subrange_count(t: Attrs) -> (u8, u64) {
    if t.has_count {
        return match constant(t.count) {
            Some(c) => (DIM_OK, c),
            None => (DIM_VLA, 0),
        };
    }
    if !t.has_upper {
        return (DIM_UNKNOWN, 0);
    }
    let lower = if t.has_lower {
        match constant(t.lower) {
            Some(l) => l,
            None => return (DIM_VLA, 0),
        }
    } else {
        0
    };
    match constant(t.upper) {
        Some(u) => (
            DIM_OK,
            bound_count(u, lower, minus_one(t.upper, t.upper_form)),
        ),
        None => (DIM_VLA, 0),
    }
}

/// True if an upper bound is -1 (all ones in its form): an empty array.
fn minus_one(v: AttrValue, form: u64) -> bool {
    match v {
        AttrValue::Sdata(x) => x == -1,
        AttrValue::Udata(x) => match form {
            DW_FORM_data1 => x == 0xff,
            DW_FORM_data2 => x == 0xffff,
            DW_FORM_data4 => x == 0xffff_ffff,
            _ => x == u64::MAX,
        },
        _ => false,
    }
}

/// `upper - lower + 1`, or 0 for an empty or inverted range.
fn bound_count(upper: u64, lower: u64, empty: bool) -> u64 {
    if empty || upper < lower {
        return 0;
    }
    (upper - lower).wrapping_add(1)
}

/// The dimensions of an array DIE as seen from dimension `dim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dims {
    /// Number of subranges.
    pub n: u32,
    /// Worst status over all dimensions (`DIM_*`).
    pub status: u8,
    /// Count of dimension `dim`.
    pub count: u64,
    /// Product of the counts after `dim` (1 if none); saturates at
    /// `u64::MAX`.
    pub after: u64,
    /// Product of all counts (saturating).
    pub total: u64,
}

const NO_DIMS: Dims = Dims {
    n: 0,
    status: DIM_OK,
    count: 0,
    after: 1,
    total: 1,
};

fn sat_mul(a: u64, b: u64) -> u64 {
    match a.checked_mul(b) {
        Some(x) => x,
        None => u64::MAX,
    }
}

/// Adds one subrange (with status `st`, count `c`) to `d`.
fn add_dim(d: Dims, dim: u32, st: u8, c: u64) -> Dims {
    let mut r = d;
    if st > r.status {
        r.status = st;
    }
    if r.n == dim {
        r.count = c;
    }
    if r.n > dim {
        r.after = sat_mul(r.after, c);
    }
    r.total = sat_mul(r.total, c);
    if r.n < u32::MAX {
        r.n += 1;
    }
    r
}

/// Walks the subranges of the array DIE `arr` (section offset; in the
/// context's unit).
pub fn dims(ctx: Ctx<'_>, arr: usize, dim: u32) -> Result<Dims, Error> {
    match first_child(ctx, arr)? {
        None => Ok(NO_DIMS),
        Some(c) => dims_loop(ctx, c, dim),
    }
}

fn dims_loop(ctx: Ctx<'_>, first: usize, dim: u32) -> Result<Dims, Error> {
    let mut d = NO_DIMS;
    let mut off = first;
    while off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok(d);
        }
        if t.tag == DW_TAG_subrange_type || t.tag == DW_TAG_generic_subrange {
            let (st, c) = subrange_count(t);
            d = add_dim(d, dim, st, c);
        } else if t.tag == DW_TAG_enumeration_type {
            d = add_dim(d, dim, DIM_VLA, 0);
        }
        off = next_sibling(ctx, off)?;
    }
    Ok(d)
}

/// The offset of a data member: `Some` for a constant or a
/// `DW_OP_plus_uconst n` (or `DW_OP_constu n; DW_OP_plus`) block.
pub fn member_offset(ctx: Ctx<'_>, v: AttrValue) -> Option<u64> {
    match v {
        AttrValue::Udata(x) => Some(x),
        AttrValue::Sdata(x) => {
            if x >= 0 {
                Some(x as u64)
            } else {
                None
            }
        }
        AttrValue::Block(off, len) => block_offset(ctx.unit.data, off, len),
        AttrValue::Exprloc(off, len) => block_offset(ctx.unit.data, off, len),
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

/// The bits of an enumerator's `DW_AT_const_value` (low 64 bits), and
/// whether it was given as a negative signed constant.
pub fn enum_value(ctx: Ctx<'_>, t: Attrs) -> Option<(u64, bool)> {
    if !t.has_const_value {
        return None;
    }
    match t.const_value {
        AttrValue::Udata(x) => Some((x, false)),
        AttrValue::Sdata(x) => Some((x as u64, x < 0)),
        AttrValue::Data16(lo, _hi) => Some((lo, false)),
        AttrValue::Block(off, len) => block_le(ctx.unit.data, off, len),
        _ => None,
    }
}

/// Up to 8 little-endian bytes of a block.
fn block_le(data: &[u8], off: usize, len: usize) -> Option<(u64, bool)> {
    let n = if len > 8 { 8 } else { len };
    match read::range_end(data, off, n) {
        Ok(_) => Some((le_n(data, off, n), false)),
        Err(_) => None,
    }
}

/// `n` (at most 8) little-endian bytes at `off`; bytes outside `data` are
/// 0.
pub fn le_n(data: &[u8], off: usize, n: usize) -> u64 {
    let mut v: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < 8 {
        match off.checked_add(i) {
            Some(p) => {
                if p < data.len() {
                    v |= (data[p] as u64) << (8 * i as u32);
                }
            }
            None => {}
        }
        i += 1;
    }
    v
}
