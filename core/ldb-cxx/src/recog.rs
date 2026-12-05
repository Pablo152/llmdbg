//! Recognisers: from a structure or class entry, the container kind and
//! the layout its view reads.
//!
//! A type is recognised by its DWARF name (`vector<int, std::allocator<int>
//! >`, the unqualified `DW_AT_name`) and then only if the members the view
//! reads are where libstdc++ puts them, with the expected kinds and sizes
//! (pointers, `size_t`, ...): the names libstdc++ uses (`_M_impl`,
//! `_M_start`) are reserved identifiers, so a user type cannot have them,
//! and a layout that does not verify is shown raw. Every entry read must be
//! in the unit (`dies`); a layout that leads out of it is not recognised.
//!
//! The fields a view reads are listed in `Lay::off` (offsets from the
//! object, in order) with their sizes; `Lay::c` holds per-kind constants:
//!
//! | kind | fields | constants |
//! | --- | --- | --- |
//! | vector | start, finish, end_of_storage | |
//! | vector<bool> | start.p, start.offset, finish.p, finish.offset, end_of_storage | |
//! | string | p, length, allocated capacity | c0 local buffer |
//! | string_view | length, str | |
//! | array | | c0 `_M_elems`, c1 N |
//! | span | ptr [, extent] | c1 static extent, c2 1 if dynamic |
//! | list | header.next, size | c0 header, c1 next in node, c2 storage in node |
//! | forward_list | head.next | c1 next in node, c2 storage in node |
//! | deque | map, map_size, start.{cur,first,last,node}, finish.{cur,first,last,node} | |
//! | map, set, multi* | header.left, node_count | c0 header, c1 left, c2 right, c3 parent (in a node), c4 storage, c5 pair.first, c6 pair.second |
//! | unordered_* | before_begin.next, element_count | c1 next in node, c2 storage, c5 pair.first, c6 pair.second |
//! | unique_ptr | pointer | |
//! | shared_ptr, weak_ptr | pointer, control block | c0 use count, c1 weak count (in the block) |
//!
//! (For the smart pointers, `Shape::ptr_ty` is the type the stored pointer
//! points to, which `*p` and `p->m` have.)
//! | optional | engaged | c0 value |
//! | variant | index | c0 union, c1 alternatives, c2 index size |
//! | tuple | | c0 offset of the first `_Tuple_impl` (`Shape::die`) |
//! | function | functor, manager | |
//! | atomic | | c0 value |
//! | pair | | c5 first, c6 second |

use crate::consts::*;
use crate::dies::*;
use crate::find::*;
use crate::Error;
use ldb_dwarf::consts::*;
use ldb_dwarf::AttrValue;

/// Number of kind-specific constants in a `Lay`.
pub const NC: usize = 8;

/// What a view reads, and where.
#[derive(Debug, Clone, Copy)]
pub struct Lay {
    /// Offsets of the fields read before the summary, from the object.
    pub off: [u64; NF],
    /// Their sizes in bytes (1, 2, 4 or 8).
    pub size: [u8; NF],
    /// Number of fields.
    pub n: usize,
    /// Per-kind constants (module documentation).
    pub c: [u64; NC],
}

pub const NO_LAY: Lay = Lay {
    off: [0; NF],
    size: [0; NF],
    n: 0,
    c: [0; NC],
};

/// A recognised type.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// `KIND_*`; `KIND_NONE` if not recognised.
    pub kind: u8,
    pub lay: Lay,
    /// The element type (of a vector, list, set, ...), the value type of an
    /// optional or atomic, the `_M_elems` array of a std::array, as its
    /// `DW_AT_type` value.
    pub elem: AttrValue,
    pub has_elem: bool,
    /// Map kinds: the key and mapped types (`pair::first`, `pair::second`).
    pub key: AttrValue,
    pub has_key: bool,
    pub mapped: AttrValue,
    pub has_mapped: bool,
    /// The template argument shown in the summary (`std::unique_ptr<T>`).
    pub name: AttrValue,
    pub has_name: bool,
    /// unique_ptr, shared_ptr, weak_ptr: the type the stored pointer points
    /// to (the `DW_AT_type` of its pointer type; absent for `void *`).
    pub ptr_ty: AttrValue,
    pub has_ptr_ty: bool,
    /// A local entry the children are found from: the first `_Tuple_impl`
    /// of a tuple, the `_Variadic_union` of a variant.
    pub die: usize,
}

const ZERO: AttrValue = AttrValue::Udata(0);

pub const NO_SHAPE: Shape = Shape {
    kind: KIND_NONE,
    lay: NO_LAY,
    elem: ZERO,
    has_elem: false,
    key: ZERO,
    has_key: false,
    mapped: ZERO,
    has_mapped: false,
    name: ZERO,
    has_name: false,
    ptr_ty: ZERO,
    has_ptr_ty: false,
    die: 0,
};

fn shape(kind: u8, lay: Lay) -> Shape {
    let mut s = NO_SHAPE;
    s.kind = kind;
    s.lay = lay;
    s
}

/// `l` with one more field.
fn add(l: Lay, off: u64, size: u8) -> Lay {
    let mut r = l;
    if l.n < NF {
        r.off[l.n] = off;
        r.size[l.n] = size;
        r.n = l.n + 1;
    }
    r
}

/// `l` with constant `k` set.
fn set_c(l: Lay, k: usize, v: u64) -> Lay {
    let mut r = l;
    if k < NC {
        r.c[k] = v;
    }
    r
}

fn with_elem(s: Shape, t: AttrValue) -> Shape {
    let mut r = s;
    r.elem = t;
    r.has_elem = true;
    r
}

fn with_name(s: Shape, t: Targ) -> Shape {
    let mut r = s;
    r.name = t.ty;
    r.has_name = t.has_ty;
    r
}

fn with_ptr_ty(s: Shape, t: Targ) -> Shape {
    let mut r = s;
    r.ptr_ty = t.ty;
    r.has_ptr_ty = t.has_ty;
    r
}

// ---------------------------------------------------------------------------
// Names

/// The kind a type name suggests (before the layout is checked).
pub fn kind_of(n: &[u8]) -> u8 {
    if n.len() < 4 {
        return KIND_NONE;
    }
    match n[0] {
        b'v' => kind_v(n),
        b'b' => kind_b(n),
        b'a' => kind_a(n),
        b's' => kind_s(n),
        b'l' => pick(n, b"list<", KIND_LIST),
        b'f' => kind_f(n),
        b'd' => pick(n, b"deque<", KIND_DEQUE),
        b'm' => kind_m(n),
        b'u' => kind_u(n),
        b'w' => pick(n, b"weak_ptr<", KIND_WEAK),
        b'o' => pick(n, b"optional<", KIND_OPTIONAL),
        b't' => pick(n, b"tuple<", KIND_TUPLE),
        b'p' => pick(n, b"pair<", KIND_PAIR),
        _ => KIND_NONE,
    }
}

fn pick(n: &[u8], p: &[u8], k: u8) -> u8 {
    if starts(n, p) {
        k
    } else {
        KIND_NONE
    }
}

fn kind_v(n: &[u8]) -> u8 {
    if starts(n, b"vector<bool,") {
        return KIND_VECBOOL;
    }
    if starts(n, b"vector<") {
        return KIND_VECTOR;
    }
    pick(n, b"variant<", KIND_VARIANT)
}

fn kind_b(n: &[u8]) -> u8 {
    if starts(n, b"basic_string<") {
        return KIND_STRING;
    }
    pick(n, b"basic_string_view<", KIND_STRVIEW)
}

fn kind_a(n: &[u8]) -> u8 {
    if starts(n, b"array<") {
        return KIND_ARRAY;
    }
    pick(n, b"atomic<", KIND_ATOMIC)
}

fn kind_s(n: &[u8]) -> u8 {
    if starts(n, b"span<") {
        return KIND_SPAN;
    }
    if starts(n, b"set<") {
        return KIND_SET;
    }
    pick(n, b"shared_ptr<", KIND_SHARED)
}

fn kind_f(n: &[u8]) -> u8 {
    if starts(n, b"forward_list<") {
        return KIND_FLIST;
    }
    pick(n, b"function<", KIND_FUNCTION)
}

fn kind_m(n: &[u8]) -> u8 {
    if starts(n, b"map<") {
        return KIND_MAP;
    }
    if starts(n, b"multimap<") {
        return KIND_MULTIMAP;
    }
    pick(n, b"multiset<", KIND_MULTISET)
}

fn kind_u(n: &[u8]) -> u8 {
    if starts(n, b"unique_ptr<") {
        return KIND_UNIQUE;
    }
    if starts(n, b"unordered_map<") {
        return KIND_UMAP;
    }
    if starts(n, b"unordered_multimap<") {
        return KIND_UMULTIMAP;
    }
    if starts(n, b"unordered_set<") {
        return KIND_USET;
    }
    pick(n, b"unordered_multiset<", KIND_UMULTISET)
}

/// True for the kinds whose elements are key/value pairs.
pub fn is_map(kind: u8) -> bool {
    kind == KIND_MAP || kind == KIND_MULTIMAP || kind == KIND_UMAP || kind == KIND_UMULTIMAP
}

/// True for the red-black tree kinds.
pub fn is_tree(kind: u8) -> bool {
    kind == KIND_MAP || kind == KIND_MULTIMAP || kind == KIND_SET || kind == KIND_MULTISET
}

/// True for the hash table kinds.
pub fn is_hash(kind: u8) -> bool {
    kind == KIND_UMAP || kind == KIND_UMULTIMAP || kind == KIND_USET || kind == KIND_UMULTISET
}

// ---------------------------------------------------------------------------
// Entry point

/// The shape of the structure or class entry at section offset `off` of
/// the unit (`KIND_NONE` if it is not a recognised type).
pub fn recognize(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    if d.unit.header.address_size != 8 {
        return Ok(NO_SHAPE);
    }
    let i = info(d, off)?;
    if !is_record(i.tag) || i.declaration {
        return Ok(NO_SHAPE);
    }
    let n = name_of(d, i)?;
    let k = kind_of(n);
    by_kind(d, off, k)
}

fn is_record(tag: u64) -> bool {
    tag == DW_TAG_structure_type || tag == DW_TAG_class_type
}

fn by_kind(d: Dies<'_>, off: usize, k: u8) -> Result<Shape, Error> {
    match k {
        KIND_VECTOR => vector(d, off),
        KIND_VECBOOL => vecbool(d, off),
        KIND_STRING => string(d, off),
        KIND_STRVIEW => strview(d, off),
        KIND_ARRAY => array(d, off),
        KIND_SPAN => span(d, off),
        KIND_LIST => list(d, off),
        KIND_FLIST => flist(d, off),
        KIND_DEQUE => deque(d, off),
        KIND_MAP | KIND_MULTIMAP | KIND_SET | KIND_MULTISET => tree(d, off, k),
        KIND_UMAP | KIND_UMULTIMAP | KIND_USET | KIND_UMULTISET => hash(d, off, k),
        KIND_UNIQUE => unique(d, off),
        KIND_SHARED | KIND_WEAK => shared(d, off, k),
        KIND_OPTIONAL => optional(d, off),
        KIND_TUPLE => tuple(d, off),
        KIND_VARIANT => variant(d, off),
        KIND_FUNCTION => function(d, off),
        KIND_ATOMIC => atomic(d, off),
        KIND_PAIR => pair(d, off),
        _ => Ok(NO_SHAPE),
    }
}

// ---------------------------------------------------------------------------
// Checks on found members

/// The size of a scalar type entry (local, stripped): its `DW_AT_byte_size`,
/// or the address size for a pointer without one; 0 if not a base type,
/// enumeration or pointer.
fn scalar_size(d: Dies<'_>, tdie: usize) -> Result<u64, Error> {
    if tdie == 0 {
        return Ok(0);
    }
    let i = info(d, tdie)?;
    if i.tag != DW_TAG_base_type && i.tag != DW_TAG_pointer_type && i.tag != DW_TAG_enumeration_type
    {
        return Ok(0);
    }
    match byte_size(i) {
        Some(s) => Ok(s),
        None => Ok(pointer_default(i.tag)),
    }
}

fn pointer_default(tag: u64) -> u64 {
    if tag == DW_TAG_pointer_type {
        8
    } else {
        0
    }
}

/// True if `p` was found and is a pointer.
fn is_ptr(d: Dies<'_>, p: Place) -> Result<bool, Error> {
    if !p.found || p.tdie == 0 {
        return Ok(false);
    }
    let i = info(d, p.tdie)?;
    if i.tag != DW_TAG_pointer_type {
        return Ok(false);
    }
    let s = scalar_size(d, p.tdie)?;
    Ok(s == 8)
}

/// True if `p` was found and is a base type or enumeration of `size`
/// bytes.
fn is_int(d: Dies<'_>, p: Place, size: u64) -> Result<bool, Error> {
    if !p.found || p.tdie == 0 {
        return Ok(false);
    }
    let i = info(d, p.tdie)?;
    if i.tag != DW_TAG_base_type && i.tag != DW_TAG_enumeration_type {
        return Ok(false);
    }
    let s = scalar_size(d, p.tdie)?;
    Ok(s == size)
}

/// The size of the scalar type of `p` if it is 1, 2, 4 or 8, else 0.
fn int_size(d: Dies<'_>, p: Place) -> Result<u64, Error> {
    if !p.found || p.tdie == 0 {
        return Ok(0);
    }
    let s = scalar_size(d, p.tdie)?;
    if s == 1 || s == 2 || s == 4 || s == 8 {
        Ok(s)
    } else {
        Ok(0)
    }
}

/// The local stripped type a pointer member points to (0 if none).
fn pointee(d: Dies<'_>, p: Place) -> Result<usize, Error> {
    if p.tdie == 0 {
        return Ok(0);
    }
    let i = info(d, p.tdie)?;
    stripped_type(d, i)
}

/// What the pointer type entry `tdie` (local, stripped) points to: its
/// `DW_AT_type` (not found for anything but a pointer type).
fn pointer_target(d: Dies<'_>, tdie: usize) -> Result<Targ, Error> {
    if tdie == 0 {
        return Ok(NO_TARG);
    }
    let i = info(d, tdie)?;
    if i.tag != DW_TAG_pointer_type {
        return Ok(NO_TARG);
    }
    Ok(Targ {
        found: true,
        ty: i.ty,
        has_ty: i.has_ty,
        value: 0,
        has_value: false,
    })
}

/// `a - b`, if `a >= b`.
fn rel(a: u64, b: u64) -> Option<u64> {
    if a >= b {
        Some(a - b)
    } else {
        None
    }
}

/// Member `a` of `owner`.
fn at1(d: Dies<'_>, owner: usize, a: &[u8]) -> Result<Place, Error> {
    hop(d, root(owner), a)
}

/// Member `a.b` of `owner`.
fn at2(d: Dies<'_>, owner: usize, a: &[u8], b: &[u8]) -> Result<Place, Error> {
    let p = hop(d, root(owner), a)?;
    hop(d, p, b)
}

// ---------------------------------------------------------------------------
// Contiguous containers

fn vector(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let im = at1(d, off, b"_M_impl")?;
    let a = hop(d, im, b"_M_start")?;
    let b = hop(d, im, b"_M_finish")?;
    let c = hop(d, im, b"_M_end_of_storage")?;
    let pa = is_ptr(d, a)?;
    let pb = is_ptr(d, b)?;
    let pc = is_ptr(d, c)?;
    let t = targ(d, off, 0, false)?;
    if !pa || !pb || !pc || !t.has_ty {
        return Ok(NO_SHAPE);
    }
    let l = add(add(add(NO_LAY, a.off, 8), b.off, 8), c.off, 8);
    Ok(with_elem(shape(KIND_VECTOR, l), t.ty))
}

fn vecbool(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let im = at1(d, off, b"_M_impl")?;
    let s = hop(d, im, b"_M_start")?;
    let f = hop(d, im, b"_M_finish")?;
    let e = hop(d, im, b"_M_end_of_storage")?;
    let sp = hop(d, s, b"_M_p")?;
    let so = hop(d, s, b"_M_offset")?;
    let fp = hop(d, f, b"_M_p")?;
    let fo = hop(d, f, b"_M_offset")?;
    vecbool_check(d, sp, so, fp, fo, e)
}

fn vecbool_check(
    d: Dies<'_>,
    sp: Place,
    so: Place,
    fp: Place,
    fo: Place,
    e: Place,
) -> Result<Shape, Error> {
    let p1 = is_ptr(d, sp)?;
    let p2 = is_ptr(d, fp)?;
    let p3 = is_ptr(d, e)?;
    let i1 = is_int(d, so, 4)?;
    let i2 = is_int(d, fo, 4)?;
    let w = pointee(d, sp)?;
    let ws = scalar_size(d, w)?;
    if !p1 || !p2 || !p3 || !i1 || !i2 || ws != 8 {
        return Ok(NO_SHAPE);
    }
    let l = add(add(NO_LAY, sp.off, 8), so.off, 4);
    let l2 = add(add(add(l, fp.off, 8), fo.off, 4), e.off, 8);
    Ok(shape(KIND_VECBOOL, l2))
}

fn string(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let p = at2(d, off, b"_M_dataplus", b"_M_p")?;
    let n = at1(d, off, b"_M_string_length")?;
    let buf = at1(d, off, b"_M_local_buf")?;
    let cap = at1(d, off, b"_M_allocated_capacity")?;
    let pp = is_ptr(d, p)?;
    let pn = is_int(d, n, 8)?;
    let pc = is_int(d, cap, 8)?;
    let t = targ(d, off, 0, false)?;
    if !pp || !pn || !pc || !buf.found || !t.has_ty {
        return Ok(NO_SHAPE);
    }
    let l = add(add(add(NO_LAY, p.off, 8), n.off, 8), cap.off, 8);
    Ok(with_elem(shape(KIND_STRING, set_c(l, 0, buf.off)), t.ty))
}

fn strview(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let n = at1(d, off, b"_M_len")?;
    let p = at1(d, off, b"_M_str")?;
    let pp = is_ptr(d, p)?;
    let pn = is_int(d, n, 8)?;
    let t = targ(d, off, 0, false)?;
    if !pp || !pn || !t.has_ty {
        return Ok(NO_SHAPE);
    }
    let l = add(add(NO_LAY, n.off, 8), p.off, 8);
    Ok(with_elem(shape(KIND_STRVIEW, l), t.ty))
}

fn array(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let e = at1(d, off, b"_M_elems")?;
    let n = targ(d, off, 0, true)?;
    if !e.found || !e.has_ty || !n.has_value {
        return Ok(NO_SHAPE);
    }
    let l = set_c(set_c(NO_LAY, 0, e.off), 1, n.value);
    Ok(with_elem(shape(KIND_ARRAY, l), e.ty))
}

fn span(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let p = at1(d, off, b"_M_ptr")?;
    let pp = is_ptr(d, p)?;
    let t = targ(d, off, 0, false)?;
    let x = targ(d, off, 0, true)?;
    if !pp || !t.has_ty || !x.has_value {
        return Ok(NO_SHAPE);
    }
    let l = add(NO_LAY, p.off, 8);
    if x.value != u64::MAX {
        let s = shape(KIND_SPAN, set_c(l, 1, x.value));
        return Ok(with_elem(s, t.ty));
    }
    span_dynamic(d, off, l, t.ty)
}

/// A span of dynamic extent: the extent is a field.
fn span_dynamic(d: Dies<'_>, off: usize, l: Lay, elem: AttrValue) -> Result<Shape, Error> {
    let e = at2(d, off, b"_M_extent", b"_M_extent_value")?;
    let pe = is_int(d, e, 8)?;
    if !pe {
        return Ok(NO_SHAPE);
    }
    let l2 = set_c(add(l, e.off, 8), 2, 1);
    Ok(with_elem(shape(KIND_SPAN, l2), elem))
}

// ---------------------------------------------------------------------------
// Node containers

/// Where the value and the link are in a node type found from a node
/// allocator (`alloc`, a local entry): `(storage, link, found)`.
fn node_layout(d: Dies<'_>, alloc: usize, link: &[u8]) -> Result<(u64, u64, bool), Error> {
    if alloc == 0 {
        return Ok((0, 0, false));
    }
    let node = deep_targ(d, alloc)?;
    if node == 0 {
        return Ok((0, 0, false));
    }
    let s = at1(d, node, b"_M_storage")?;
    let k = at1(d, node, link)?;
    if !s.found || !k.found {
        return Ok((0, 0, false));
    }
    Ok((s.off, k.off, true))
}

/// The storage offset to use: the node type's, or the libstdc++ default
/// (the size of the node base) when the node type is not in the unit.
fn storage_or(found: bool, storage: u64, default: u64) -> u64 {
    if found {
        storage
    } else {
        default
    }
}

fn list(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let im = at1(d, off, b"_M_impl")?;
    let h = hop(d, im, b"_M_node")?;
    let nx = hop(d, h, b"_M_next")?;
    let sz = hop(d, h, b"_M_size")?;
    let pn = is_ptr(d, nx)?;
    let ps = is_int(d, sz, 8)?;
    let t = targ(d, off, 0, false)?;
    if !pn || !ps || !t.has_ty || !im.found {
        return Ok(NO_SHAPE);
    }
    let a = base_named(d, im.tdie, &[])?;
    let (st, lk, found) = node_layout(d, a.tdie, b"_M_next")?;
    let next_rel = match rel(nx.off, h.off) {
        Some(r) => r,
        None => return Ok(NO_SHAPE),
    };
    let link = if found { lk } else { next_rel };
    let l = add(add(NO_LAY, nx.off, 8), sz.off, 8);
    let l2 = set_c(set_c(set_c(l, 0, h.off), 1, link), 2, storage_or(found, st, 16));
    Ok(with_elem(shape(KIND_LIST, l2), t.ty))
}

fn flist(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let im = at1(d, off, b"_M_impl")?;
    let h = hop(d, im, b"_M_head")?;
    let nx = hop(d, h, b"_M_next")?;
    let pn = is_ptr(d, nx)?;
    let t = targ(d, off, 0, false)?;
    if !pn || !t.has_ty || !im.found {
        return Ok(NO_SHAPE);
    }
    let a = base_named(d, im.tdie, &[])?;
    let (st, lk, found) = node_layout(d, a.tdie, b"_M_next")?;
    let link = if found { lk } else { 0 };
    let l = set_c(set_c(add(NO_LAY, nx.off, 8), 1, link), 2, storage_or(found, st, 8));
    Ok(with_elem(shape(KIND_FLIST, l), t.ty))
}

/// The four pointers of a deque iterator: `_M_cur`, `_M_first`, `_M_last`,
/// `_M_node`, added to `l`; `None` unless all are pointers.
fn deque_iter(d: Dies<'_>, it: Place, l: Lay) -> Result<Option<Lay>, Error> {
    let a = hop(d, it, b"_M_cur")?;
    let b = hop(d, it, b"_M_first")?;
    let c = hop(d, it, b"_M_last")?;
    let e = hop(d, it, b"_M_node")?;
    let pa = is_ptr(d, a)?;
    let pb = is_ptr(d, b)?;
    let pc = is_ptr(d, c)?;
    let pe = is_ptr(d, e)?;
    if !pa || !pb || !pc || !pe {
        return Ok(None);
    }
    Ok(Some(add(add(add(add(l, a.off, 8), b.off, 8), c.off, 8), e.off, 8)))
}

fn deque(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let im = at1(d, off, b"_M_impl")?;
    let m = hop(d, im, b"_M_map")?;
    let ms = hop(d, im, b"_M_map_size")?;
    let s = hop(d, im, b"_M_start")?;
    let f = hop(d, im, b"_M_finish")?;
    let pm = is_ptr(d, m)?;
    let pms = is_int(d, ms, 8)?;
    let t = targ(d, off, 0, false)?;
    if !pm || !pms || !t.has_ty {
        return Ok(NO_SHAPE);
    }
    let l = add(add(NO_LAY, m.off, 8), ms.off, 8);
    let l2 = match deque_iter(d, s, l)? {
        Some(x) => x,
        None => return Ok(NO_SHAPE),
    };
    match deque_iter(d, f, l2)? {
        Some(l3) => Ok(with_elem(shape(KIND_DEQUE, l3), t.ty)),
        None => Ok(NO_SHAPE),
    }
}

/// The element of a node container: for the map kinds the key and mapped
/// types and offsets of the `std::pair` value type `v`, for the others `v`.
fn elements(d: Dies<'_>, s: Shape, v: Targ) -> Result<Shape, Error> {
    if !v.has_ty {
        return Ok(NO_SHAPE);
    }
    if !is_map(s.kind) {
        return Ok(with_elem(s, v.ty));
    }
    // `strip` of 0 is 0.
    let pair = strip(d, local(d, v.ty))?;
    let a = at1(d, pair, b"first")?;
    let b = at1(d, pair, b"second")?;
    if !a.found || !b.found || !a.has_ty || !b.has_ty {
        return Ok(NO_SHAPE);
    }
    let mut r = with_elem(s, v.ty);
    r.key = a.ty;
    r.has_key = true;
    r.mapped = b.ty;
    r.has_mapped = true;
    r.lay = set_c(set_c(s.lay, 5, a.off), 6, b.off);
    Ok(r)
}

fn tree(d: Dies<'_>, off: usize, kind: u8) -> Result<Shape, Error> {
    let t = at1(d, off, b"_M_t")?;
    let im = hop(d, t, b"_M_impl")?;
    let h = hop(d, im, b"_M_header")?;
    let n = hop(d, im, b"_M_node_count")?;
    let pn = is_int(d, n, 8)?;
    if !pn || !t.found || t.tdie == 0 {
        return Ok(NO_SHAPE);
    }
    let links = tree_links(d, h)?;
    if !links.found {
        return Ok(NO_SHAPE);
    }
    let a = base_named(d, im.tdie, &[])?;
    let (st, _lk, found) = node_layout(d, a.tdie, b"_M_left")?;
    let l = add(add(NO_LAY, links.off, 8), n.off, 8);
    let l2 = set_c(set_c(set_c(l, 0, h.off), 1, links.c[1]), 2, links.c[2]);
    let l3 = set_c(set_c(l2, 3, links.c[3]), 4, storage_or(found, st, 32));
    let v = targ(d, t.tdie, 1, false)?;
    elements(d, shape(kind, l3), v)
}

/// The links of a tree header: `off` is that of `_M_left` from the object,
/// `c[1..4]` the offsets of `_M_left`, `_M_right`, `_M_parent` in a node.
#[derive(Debug, Clone, Copy)]
struct Links {
    found: bool,
    off: u64,
    c: [u64; 4],
}

fn tree_links(d: Dies<'_>, h: Place) -> Result<Links, Error> {
    let none = Links {
        found: false,
        off: 0,
        c: [0; 4],
    };
    let l = hop(d, h, b"_M_left")?;
    let r = hop(d, h, b"_M_right")?;
    let p = hop(d, h, b"_M_parent")?;
    let pl = is_ptr(d, l)?;
    let pr = is_ptr(d, r)?;
    let pp = is_ptr(d, p)?;
    if !pl || !pr || !pp {
        return Ok(none);
    }
    let a = match rel(l.off, h.off) {
        Some(x) => x,
        None => return Ok(none),
    };
    let b = match rel(r.off, h.off) {
        Some(x) => x,
        None => return Ok(none),
    };
    match rel(p.off, h.off) {
        Some(c) => Ok(Links {
            found: true,
            off: l.off,
            c: [0, a, b, c],
        }),
        None => Ok(none),
    }
}

fn hash(d: Dies<'_>, off: usize, kind: u8) -> Result<Shape, Error> {
    let h = at1(d, off, b"_M_h")?;
    let bb = hop(d, h, b"_M_before_begin")?;
    let nx = hop(d, bb, b"_M_nxt")?;
    let n = hop(d, h, b"_M_element_count")?;
    let pn = is_ptr(d, nx)?;
    let pc = is_int(d, n, 8)?;
    if !pn || !pc || !h.found || h.tdie == 0 {
        return Ok(NO_SHAPE);
    }
    let a = base_named(d, h.tdie, b"_Hashtable_alloc<")?;
    // `a.tdie` is 0 if not found, and `deep_targ` of 0 is 0.
    let na = deep_targ(d, a.tdie)?;
    let (st, lk, found) = node_layout(d, na, b"_M_nxt")?;
    let link = if found { lk } else { 0 };
    let l = add(add(NO_LAY, nx.off, 8), n.off, 8);
    let l2 = set_c(set_c(l, 1, link), 2, storage_or(found, st, 8));
    let v = targ(d, h.tdie, 1, false)?;
    elements(d, shape(kind, l2), v)
}

// ---------------------------------------------------------------------------
// Wrappers

/// An element of a tuple: the `_M_head_impl` of the `_Head_base` base of a
/// `_Tuple_impl`, and the next `_Tuple_impl` (its other base).
#[derive(Debug, Clone, Copy)]
pub struct Telem {
    pub found: bool,
    /// Offset of the element from the `_Tuple_impl`.
    pub off: u64,
    pub ty: AttrValue,
    pub has_ty: bool,
    /// The next `_Tuple_impl` (local entry, 0 at the end) and its offset
    /// from this one.
    pub next: usize,
    pub next_off: u64,
}

pub const NO_TELEM: Telem = Telem {
    found: false,
    off: 0,
    ty: ZERO,
    has_ty: false,
    next: 0,
    next_off: 0,
};

/// The element held by the `_Tuple_impl` entry `imp`.
pub fn tuple_elem(d: Dies<'_>, imp: usize) -> Result<Telem, Error> {
    if imp == 0 {
        return Ok(NO_TELEM);
    }
    let h = base_named(d, imp, b"_Head_base<")?;
    let r = base_named(d, imp, b"_Tuple_impl<")?;
    if !h.found {
        return Ok(NO_TELEM);
    }
    let m = at1(d, h.tdie, b"_M_head_impl")?;
    if !m.found || !m.has_ty {
        return Ok(NO_TELEM);
    }
    let off = match h.off.checked_add(m.off) {
        Some(o) => o,
        None => return Ok(NO_TELEM),
    };
    Ok(Telem {
        found: true,
        off,
        ty: m.ty,
        has_ty: true,
        next: r.tdie,
        next_off: r.off,
    })
}

fn tuple(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let b = base_named(d, off, b"_Tuple_impl<")?;
    // `tuple_elem` of 0 (no base: an empty tuple) is not found.
    let e = tuple_elem(d, b.tdie)?;
    if b.found && !e.found {
        return Ok(NO_SHAPE);
    }
    let mut s = shape(KIND_TUPLE, set_c(NO_LAY, 0, b.off));
    s.die = b.tdie;
    Ok(s)
}

fn unique(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let tup = unique_tuple(d, off)?;
    if !tup.found || tup.tdie == 0 {
        return Ok(NO_SHAPE);
    }
    let b = base_named(d, tup.tdie, b"_Tuple_impl<")?;
    let e = tuple_elem(d, b.tdie)?;
    if !b.found || !e.found {
        return Ok(NO_SHAPE);
    }
    let p = Place {
        found: true,
        off: 0,
        die: 0,
        ty: e.ty,
        has_ty: true,
        tdie: strip(d, local(d, e.ty))?,
    };
    let pp = is_ptr(d, p)?;
    let pt = pointer_target(d, p.tdie)?;
    let at = tup.off.checked_add(b.off);
    let t = targ(d, off, 0, false)?;
    match at {
        Some(a) => match a.checked_add(e.off) {
            Some(x) => {
                if !pp {
                    return Ok(NO_SHAPE);
                }
                let s = with_name(shape(KIND_UNIQUE, add(NO_LAY, x, 8)), t);
                Ok(with_ptr_ty(s, pt))
            }
            None => Ok(NO_SHAPE),
        },
        None => Ok(NO_SHAPE),
    }
}

/// The `std::tuple` of a unique_ptr: `_M_t._M_t` (GCC 7 and later), or
/// `_M_t` itself.
fn unique_tuple(d: Dies<'_>, off: usize) -> Result<Place, Error> {
    let a = at2(d, off, b"_M_t", b"_M_t")?;
    if a.found {
        return Ok(a);
    }
    at1(d, off, b"_M_t")
}

fn shared(d: Dies<'_>, off: usize, kind: u8) -> Result<Shape, Error> {
    let p = at1(d, off, b"_M_ptr")?;
    let pi = at2(d, off, b"_M_refcount", b"_M_pi")?;
    let pp = is_ptr(d, p)?;
    let ppi = is_ptr(d, pi)?;
    let pt = pointer_target(d, p.tdie)?;
    let t = targ(d, off, 0, false)?;
    if !pp || !ppi {
        return Ok(NO_SHAPE);
    }
    let cb = pointee(d, pi)?;
    let u = at1(d, cb, b"_M_use_count")?;
    let w = at1(d, cb, b"_M_weak_count")?;
    let iu = is_int(d, u, 4)?;
    let iw = is_int(d, w, 4)?;
    if !iu || !iw {
        return Ok(NO_SHAPE);
    }
    let l = set_c(set_c(add(add(NO_LAY, p.off, 8), pi.off, 8), 0, u.off), 1, w.off);
    Ok(with_ptr_ty(with_name(shape(kind, l), t), pt))
}

fn optional(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let pl = at1(d, off, b"_M_payload")?;
    let e = hop(d, pl, b"_M_engaged")?;
    let inner = hop(d, pl, b"_M_payload")?;
    let v = hop(d, inner, b"_M_value")?;
    let pe = is_int(d, e, 1)?;
    if !pe || !v.found || !v.has_ty {
        return Ok(NO_SHAPE);
    }
    let l = set_c(add(NO_LAY, e.off, 1), 0, v.off);
    Ok(with_elem(shape(KIND_OPTIONAL, l), v.ty))
}

fn variant(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let x = at1(d, off, b"_M_index")?;
    let u = at1(d, off, b"_M_u")?;
    let xs = int_size(d, x)?;
    let n = targ_count(d, off)?;
    if xs == 0 || !u.found || u.tdie == 0 || n == 0 {
        return Ok(NO_SHAPE);
    }
    let l = set_c(set_c(set_c(add(NO_LAY, x.off, xs as u8), 0, u.off), 1, n), 2, xs);
    let mut s = shape(KIND_VARIANT, l);
    s.die = u.tdie;
    Ok(s)
}

/// Where alternative `k` of a variant is, from its `_Variadic_union`
/// entry `u`: `_M_rest` `k` times, then `_M_first._M_storage`, whose type
/// is the first argument of the `_Uninitialized<T, ..>` holding it.
pub fn variant_alt(d: Dies<'_>, u: usize, k: u64) -> Result<Telem, Error> {
    let mut p = root(u);
    let mut i: u64 = 0;
    while i < k && i < MAX_ALTS {
        p = hop(d, p, b"_M_rest")?;
        if !p.found {
            return Ok(NO_TELEM);
        }
        i += 1;
    }
    variant_first(d, p)
}

fn variant_first(d: Dies<'_>, p: Place) -> Result<Telem, Error> {
    let f = hop(d, p, b"_M_first")?;
    let s = hop(d, f, b"_M_storage")?;
    if !s.found || f.tdie == 0 {
        return Ok(NO_TELEM);
    }
    let t = targ(d, f.tdie, 0, false)?;
    if !t.has_ty {
        return Ok(NO_TELEM);
    }
    Ok(Telem {
        found: true,
        off: s.off,
        ty: t.ty,
        has_ty: true,
        next: 0,
        next_off: 0,
    })
}

fn function(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let f = at1(d, off, b"_M_functor")?;
    let m = at1(d, off, b"_M_manager")?;
    let pm = is_ptr(d, m)?;
    if !pm || !f.found {
        return Ok(NO_SHAPE);
    }
    let l = add(add(NO_LAY, f.off, 8), m.off, 8);
    Ok(shape(KIND_FUNCTION, l))
}

fn atomic(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let v = atomic_value(d, off)?;
    let t = targ(d, off, 0, false)?;
    if !v.found || !v.has_ty {
        return Ok(NO_SHAPE);
    }
    let s = shape(KIND_ATOMIC, set_c(NO_LAY, 0, v.off));
    Ok(with_name(with_elem(s, v.ty), t))
}

/// The value member of a std::atomic, as gdb's printer looks for it.
fn atomic_value(d: Dies<'_>, off: usize) -> Result<Place, Error> {
    let a = at1(d, off, b"_M_i")?;
    if a.found {
        return Ok(a);
    }
    let b = at1(d, off, b"_M_fp")?;
    if b.found {
        return Ok(b);
    }
    let c = at2(d, off, b"_M_b", b"_M_p")?;
    if c.found {
        return Ok(c);
    }
    at2(d, off, b"_M_base", b"_M_i")
}

/// std::pair: `first` and `second` as the key and mapped types (libstdc++'s
/// pair has the empty base `__pair_base`, which gdb does not show).
fn pair(d: Dies<'_>, off: usize) -> Result<Shape, Error> {
    let base = base_named(d, off, b"__pair_base<")?;
    let a = at1(d, off, b"first")?;
    let b = at1(d, off, b"second")?;
    if !base.found || !a.found || !b.found || !a.has_ty || !b.has_ty {
        return Ok(NO_SHAPE);
    }
    let mut s = shape(KIND_PAIR, set_c(set_c(NO_LAY, 5, a.off), 6, b.off));
    s.key = a.ty;
    s.has_key = true;
    s.mapped = b.ty;
    s.has_mapped = true;
    Ok(s)
}
