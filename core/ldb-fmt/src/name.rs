//! Type names in C/C++ declarator syntax, and enum values by name.
//!
//! A type name is printed in three passes over a fixed stack of modifiers
//! (`Namer::mods`, outermost first), as a `K_NAME` frame:
//!
//! 1. walk the type chain from the outside in, recording pointers,
//!    references, pointers to members, array dimensions and function types,
//!    and the qualifiers (`const`, `volatile`, `restrict`, `_Atomic`) that
//!    apply to each, until a named type (base, typedef, structure, union,
//!    enumeration) or `void`; print that base with its qualifiers;
//! 2. print the left parts (`*`, `&`, `&&`, `X::*`, with `(` where the next
//!    inner modifier is an array or function) from the inside out;
//! 3. print the right parts (`)`, `[N]`, the parameter list) from the
//!    outside in.
//!
//! So `int *(*)[3]` is printed as `int`, `*`, `(*`, `)`, `[3]`. Parameter
//! types are printed by a second namer (level 1), whose own parameter lists
//! are shown as `(...)`. Every step reads at most one DIE (or the children
//! of one), so a name too may need other units.

use crate::consts::*;
use crate::out::*;
use crate::render::{
    go, need_unit, pop, push_frame, Frame, Namer, State, K_NAME, NO_FRAME, NO_NAMER,
};
use crate::scalar::{mask, negative, sext};
use crate::ty::*;
use crate::{Ctx, Error, Outcome};
use ldb_dwarf::consts::*;

// Modifier kinds.
const M_PTR: u8 = 1;
const M_REF: u8 = 2;
const M_RREF: u8 = 3;
const M_MEMB: u8 = 4;
const M_ARR: u8 = 5;
const M_FUNC: u8 = 6;

// Qualifier bits.
const CV_CONST: u8 = 1;
const CV_VOLATILE: u8 = 2;
const CV_RESTRICT: u8 = 4;
const CV_ATOMIC: u8 = 8;

// Phases.
const N_WALK: u8 = 0;
const N_LEFT: u8 = 1;
const N_RIGHT: u8 = 2;
const N_PARAMS: u8 = 3;
const N_DONE: u8 = 4;

/// Pushes a `K_NAME` frame printing the name of `ty` with namer `level`
/// (0, or 1 for parameter types).
pub(crate) fn push_name(st: State, ty: Ref, level: u8) -> Result<State, Error> {
    let lv: usize = if level > 0 { 1 } else { 0 };
    let mut nm = NO_NAMER;
    nm.ty = ty;
    nm.phase = N_WALK;
    let mut f = NO_FRAME;
    f.kind = K_NAME;
    f.dim = lv as u8;
    push_frame(store(st, lv, nm), f)
}

fn store(st: State, lv: usize, nm: Namer) -> State {
    let mut s = st;
    if lv < 2 {
        s.names[lv] = nm;
    }
    s
}

pub(crate) fn name_step(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let lv: usize = if f.dim > 0 { 1 } else { 0 };
    let nm = st.names[lv];
    match nm.phase {
        N_WALK => walk(ctx, st, lv, nm, out),
        N_LEFT => left(ctx, st, lv, nm, out),
        N_RIGHT => right(ctx, st, lv, nm, out),
        N_PARAMS => params(ctx, st, lv, nm, out),
        _ => go(pop(st)),
    }
}

// ---------------------------------------------------------------------------
// Pass 1: the walk to the base

fn walk(ctx: Ctx<'_>, st: State, lv: usize, nm: Namer, out: &mut [u8]) -> Result<Outcome, Error> {
    match locate(ctx, nm.ty) {
        Located::Here(off) => walk_die(ctx, st, lv, nm, off, out),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => base_text(st, lv, nm, push_cv_prefix(EMPTY_TOK, nm.cv), b"void", out),
    }
}

fn walk_die(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let t = attrs_at(ctx, off)?;
    if nm.hops >= MAX_HOPS || nm.n >= MAX_MODS {
        return base_text(st, lv, nm, push(EMPTY_TOK, b'?'), b"", out);
    }
    match t.tag {
        DW_TAG_const_type => qualify(ctx, st, lv, nm, t, CV_CONST),
        DW_TAG_volatile_type => qualify(ctx, st, lv, nm, t, CV_VOLATILE),
        DW_TAG_restrict_type => qualify(ctx, st, lv, nm, t, CV_RESTRICT),
        DW_TAG_atomic_type => qualify(ctx, st, lv, nm, t, CV_ATOMIC),
        DW_TAG_immutable_type | DW_TAG_packed_type | DW_TAG_shared_type => {
            qualify(ctx, st, lv, nm, t, 0)
        }
        DW_TAG_pointer_type => modifier(ctx, st, lv, nm, t, M_PTR, NO_REF),
        DW_TAG_reference_type => modifier(ctx, st, lv, nm, t, M_REF, NO_REF),
        DW_TAG_rvalue_reference_type => modifier(ctx, st, lv, nm, t, M_RREF, NO_REF),
        DW_TAG_ptr_to_member_type => member_modifier(ctx, st, lv, nm, t),
        DW_TAG_array_type => array_mods(ctx, st, lv, nm, t, off),
        DW_TAG_subroutine_type => modifier(ctx, st, lv, nm, t, M_FUNC, here(ctx, off)),
        _ => walk_base(ctx, st, lv, nm, t, out),
    }
}

/// The type `t` refers to (`void` if none).
fn target(ctx: Ctx<'_>, t: Attrs) -> Result<Ref, Error> {
    if t.has_ty {
        ref_of(ctx, t.ty)
    } else {
        Ok(NO_REF)
    }
}

fn qualify(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    t: Attrs,
    bit: u8,
) -> Result<Outcome, Error> {
    let mut m = nm;
    m.cv = nm.cv | bit;
    m.ty = target(ctx, t)?;
    m.hops = nm.hops + 1;
    go(store(st, lv, m))
}

fn modifier(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    t: Attrs,
    kind: u8,
    die: Ref,
) -> Result<Outcome, Error> {
    let mut m = add_mod(nm, kind, 0, false, die);
    m.ty = target(ctx, t)?;
    m.hops = nm.hops + 1;
    go(store(st, lv, m))
}

fn member_modifier(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    t: Attrs,
) -> Result<Outcome, Error> {
    let c = if t.has_containing {
        ref_of(ctx, t.containing)?
    } else {
        NO_REF
    };
    modifier(ctx, st, lv, nm, t, M_MEMB, c)
}

/// Adds a modifier taking the pending qualifiers (none if the stack is
/// full).
fn add_mod(nm: Namer, kind: u8, count: u64, has_count: bool, die: Ref) -> Namer {
    let mut m = nm;
    if m.n < MAX_MODS {
        m.mods[m.n].kind = kind;
        m.mods[m.n].cv = nm.cv;
        m.mods[m.n].count = count;
        m.mods[m.n].has_count = has_count;
        m.mods[m.n].die = die;
        m.n += 1;
    }
    if kind != M_ARR {
        m.cv = 0;
    }
    m
}

/// One `M_ARR` per dimension; qualifiers stay pending for the element.
fn array_mods(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    t: Attrs,
    off: usize,
) -> Result<Outcome, Error> {
    let first = match first_child(ctx, off)? {
        Some(c) => c,
        None => 0,
    };
    let mut m = dim_mods(ctx, nm, first)?;
    m.ty = target(ctx, t)?;
    m.hops = nm.hops + 1;
    go(store(st, lv, m))
}

fn dim_mods(ctx: Ctx<'_>, nm: Namer, first: usize) -> Result<Namer, Error> {
    let mut m = nm;
    let mut off = first;
    while off != 0 && off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok(m);
        }
        if t.tag == DW_TAG_subrange_type || t.tag == DW_TAG_generic_subrange {
            let (status, count) = subrange_count(t);
            m = add_mod(m, M_ARR, count, status == DIM_OK, NO_REF);
        }
        off = next_sibling(ctx, off)?;
    }
    Ok(m)
}

/// A named type: typedef, base, structure, union, enumeration, ...
fn walk_base(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    t: Attrs,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    if t.declaration && t.has_signature {
        let mut m = nm;
        m.ty = ref_of(ctx, t.signature)?;
        m.hops = nm.hops + 1;
        return go(store(st, lv, m));
    }
    let name = name_of(ctx, t)?;
    let pre = push_keyword(push_cv_prefix(EMPTY_TOK, nm.cv), st.cfg.c_tags, t.tag);
    if name.len() > 0 {
        base_text(st, lv, nm, pre, name, out)
    } else {
        base_text(st, lv, nm, push_anonymous(pre, t.tag), b"", out)
    }
}

/// Appends `struct `, `union `, `enum ` before a tag name in C spelling.
fn push_keyword(t: Tok, c_tags: bool, tag: u64) -> Tok {
    if !c_tags {
        return t;
    }
    match tag {
        DW_TAG_structure_type => push_str(t, b"struct "),
        DW_TAG_class_type => push_str(t, b"class "),
        DW_TAG_union_type => push_str(t, b"union "),
        DW_TAG_enumeration_type => push_str(t, b"enum "),
        _ => t,
    }
}

/// Appends the text of a type without a name.
fn push_anonymous(t: Tok, tag: u64) -> Tok {
    match tag {
        DW_TAG_structure_type | DW_TAG_class_type | DW_TAG_union_type | DW_TAG_enumeration_type => {
            push_str(t, b"{...}")
        }
        _ => push(t, b'?'),
    }
}

/// Prints `pre` (qualifiers, keyword) and `name`, then goes on to the
/// left parts.
fn base_text(
    st: State,
    lv: usize,
    nm: Namer,
    pre: Tok,
    name: &[u8],
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let s1 = crate::render::emit_tok(st, out, pre)?;
    let s2 = crate::render::emit(s1, out, name)?;
    let s3 = crate::render::emit_if(s2, out, nm.n > 0, b" ")?;
    let mut m = nm;
    m.phase = N_LEFT;
    m.i = nm.n;
    m.cv = 0;
    go(store(s3, lv, m))
}

/// `const volatile ` and so on before a base.
fn push_cv_prefix(t: Tok, cv: u8) -> Tok {
    let t1 = if cv & CV_CONST != 0 {
        push_str(t, b"const ")
    } else {
        t
    };
    let t2 = if cv & CV_VOLATILE != 0 {
        push_str(t1, b"volatile ")
    } else {
        t1
    };
    let t3 = if cv & CV_RESTRICT != 0 {
        push_str(t2, b"restrict ")
    } else {
        t2
    };
    if cv & CV_ATOMIC != 0 {
        push_str(t3, b"_Atomic ")
    } else {
        t3
    }
}

/// ` const` and so on after a `*`.
fn push_cv_suffix(t: Tok, cv: u8) -> Tok {
    let t1 = if cv & CV_CONST != 0 {
        push_str(t, b" const")
    } else {
        t
    };
    let t2 = if cv & CV_VOLATILE != 0 {
        push_str(t1, b" volatile")
    } else {
        t1
    };
    let t3 = if cv & CV_RESTRICT != 0 {
        push_str(t2, b" restrict")
    } else {
        t2
    };
    if cv & CV_ATOMIC != 0 {
        push_str(t3, b" _Atomic")
    } else {
        t3
    }
}

// ---------------------------------------------------------------------------
// Pass 2: left parts, inside out

/// True if modifier `k` needs parentheses: the next inner one is an array
/// or a function.
fn needs_paren(nm: Namer, k: usize) -> bool {
    if k + 1 >= nm.n || k + 1 >= MAX_MODS {
        return false;
    }
    let inner = nm.mods[k + 1].kind;
    inner == M_ARR || inner == M_FUNC
}

fn left(ctx: Ctx<'_>, st: State, lv: usize, nm: Namer, out: &mut [u8]) -> Result<Outcome, Error> {
    if nm.i == 0 || nm.i > nm.n || nm.i > MAX_MODS {
        let mut m = nm;
        m.phase = N_RIGHT;
        m.i = 0;
        return go(store(st, lv, m));
    }
    let k = nm.i - 1;
    let md = nm.mods[k];
    let open = needs_paren(nm, k);
    if md.kind == M_MEMB {
        return left_member(ctx, st, lv, nm, open, out);
    }
    let t0 = if open {
        push(EMPTY_TOK, b'(')
    } else {
        EMPTY_TOK
    };
    let t1 = match md.kind {
        M_PTR => push(t0, b'*'),
        M_REF => push(t0, b'&'),
        M_RREF => push(push(t0, b'&'), b'&'),
        _ => t0,
    };
    let s = crate::render::emit_tok(st, out, push_cv_suffix(t1, md.cv))?;
    let mut m = nm;
    m.i = k;
    go(store(s, lv, m))
}

/// `X::*` of a pointer to member: the containing type's name.
fn left_member(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    open: bool,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let k = nm.i - 1;
    let md = nm.mods[k];
    match locate(ctx, md.die) {
        Located::Here(off) => {
            let t = attrs_at(ctx, off)?;
            let name = name_of(ctx, t)?;
            let s = crate::render::emit_tok(
                st,
                out,
                if open {
                    push(EMPTY_TOK, b'(')
                } else {
                    EMPTY_TOK
                },
            )?;
            let s1 = crate::render::emit(s, out, name)?;
            let s2 = crate::render::emit_tok(s1, out, push_cv_suffix(tok_of(b"::*"), md.cv))?;
            let mut m = nm;
            m.i = k;
            go(store(s2, lv, m))
        }
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => {
            let s = crate::render::emit(st, out, b"?::*")?;
            let mut m = nm;
            m.i = k;
            go(store(s, lv, m))
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 3: right parts, outside in

fn right(ctx: Ctx<'_>, st: State, lv: usize, nm: Namer, out: &mut [u8]) -> Result<Outcome, Error> {
    if nm.i >= nm.n || nm.i >= MAX_MODS {
        let mut m = nm;
        m.phase = N_DONE;
        return go(pop(store(st, lv, m)));
    }
    let md = nm.mods[nm.i];
    let mut m = nm;
    m.i = nm.i + 1;
    match md.kind {
        M_ARR => {
            let t = if md.has_count {
                push(push_u64(tok_of(b"["), md.count), b']')
            } else {
                tok_of(b"[]")
            };
            let s = crate::render::emit_tok(st, out, t)?;
            go(store(s, lv, m))
        }
        M_FUNC => {
            if lv > 0 {
                let s = crate::render::emit(st, out, b"(...)")?;
                return go(store(s, lv, m));
            }
            open_params(ctx, st, lv, nm, md.die, out)
        }
        _ => {
            let s = crate::render::emit_if(st, out, needs_paren(nm, nm.i), b")")?;
            go(store(s, lv, m))
        }
    }
}

/// `(` and the first parameter of the function type `die`.
fn open_params(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    die: Ref,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    match locate(ctx, die) {
        Located::Here(off) => {
            let t = attrs_at(ctx, off)?;
            let first = match first_child(ctx, off)? {
                Some(c) => c,
                None => 0,
            };
            let s = crate::render::emit(st, out, b"(")?;
            let mut m = nm;
            m.pcur = first;
            m.pcount = 0;
            m.proto = t.prototyped;
            m.phase = N_PARAMS;
            go(store(s, lv, m))
        }
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => {
            let s = crate::render::emit(st, out, b"(?)")?;
            let mut m = nm;
            m.i = nm.i + 1;
            go(store(s, lv, m))
        }
    }
}

/// Parameter kinds.
const P_END: u8 = 0;
const P_FORMAL: u8 = 1;
const P_VARIADIC: u8 = 2;

/// The next parameter at or after `cur`: its kind and offset.
fn next_param(ctx: Ctx<'_>, cur: usize) -> Result<(u8, usize), Error> {
    let mut off = cur;
    while off != 0 && off < ctx.unit.data.len() {
        let d = ctx.unit.die_at(off)?;
        if d.is_null() {
            return Ok((P_END, 0));
        }
        if d.tag == DW_TAG_formal_parameter {
            return Ok((P_FORMAL, off));
        }
        if d.tag == DW_TAG_unspecified_parameters {
            return Ok((P_VARIADIC, off));
        }
        off = next_sibling(ctx, off)?;
    }
    Ok((P_END, 0))
}

fn params(ctx: Ctx<'_>, st: State, lv: usize, nm: Namer, out: &mut [u8]) -> Result<Outcome, Error> {
    if nm.i >= MAX_MODS {
        return go(pop(st));
    }
    match locate(ctx, nm.mods[nm.i].die) {
        Located::Here(_) => params_here(ctx, st, lv, nm, out),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => Err(Error::BadDwarf),
    }
}

fn params_here(
    ctx: Ctx<'_>,
    st: State,
    lv: usize,
    nm: Namer,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let (kind, off) = next_param(ctx, nm.pcur)?;
    match kind {
        P_FORMAL => {
            let t = attrs_at(ctx, off)?;
            let ty = target(ctx, t)?;
            let next = next_sibling(ctx, off)?;
            let s = crate::render::emit_if(st, out, nm.pcount > 0, b", ")?;
            let mut m = nm;
            m.pcur = next;
            m.pcount = if nm.pcount < u32::MAX {
                nm.pcount + 1
            } else {
                nm.pcount
            };
            go(push_name(store(s, lv, m), ty, 1)?)
        }
        P_VARIADIC => {
            let next = next_sibling(ctx, off)?;
            let s = crate::render::emit_tok(st, out, variadic_text(nm.pcount))?;
            let mut m = nm;
            m.pcur = next;
            m.pcount = if nm.pcount < u32::MAX {
                nm.pcount + 1
            } else {
                nm.pcount
            };
            go(store(s, lv, m))
        }
        _ => {
            let s = crate::render::emit_tok(st, out, close_text(nm.pcount, nm.proto))?;
            let mut m = nm;
            m.i = nm.i + 1;
            m.phase = N_RIGHT;
            go(store(s, lv, m))
        }
    }
}

// ---------------------------------------------------------------------------
// Enumeration values

/// Writes the text of value `v` (`bits` wide) of the enumeration whose DIE
/// is at `enum_off`: the enumerator's name; for a flag enumeration (see
/// `flag_scan`) the names of the enumerators whose bit is set, joined by
/// `|`, then the remaining bits in hex (`0` for zero); otherwise the value
/// in hex (`-0x..` if negative and `signed`).
pub(crate) fn enum_text(
    ctx: Ctx<'_>,
    o: Out,
    out: &mut [u8],
    enum_off: usize,
    v: u64,
    bits: u64,
    signed: bool,
) -> Result<Out, Error> {
    let first = match first_child(ctx, enum_off)? {
        Some(c) => c,
        None => 0,
    };
    let hit = find_enumerator(ctx, first, v, bits)?;
    if hit != 0 {
        let t = attrs_at(ctx, hit)?;
        let name = name_of(ctx, t)?;
        return put(out, o, name);
    }
    let (flag, neg) = flag_scan(ctx, first, bits)?;
    if flag {
        return flag_text(ctx, o, out, first, mask(v, bits), bits);
    }
    let sgn = if signed { true } else { neg };
    put_tok(out, o, unknown_enum(v, bits, sgn))
}

/// The enumerator with value `v`, or 0.
fn find_enumerator(ctx: Ctx<'_>, first: usize, v: u64, bits: u64) -> Result<usize, Error> {
    let mut off = first;
    while off != 0 && off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok(0);
        }
        if t.tag == DW_TAG_enumerator && same_value(ctx, t, v, bits) {
            return Ok(off);
        }
        off = next_sibling(ctx, off)?;
    }
    Ok(0)
}

fn same_value(ctx: Ctx<'_>, t: Attrs, v: u64, bits: u64) -> bool {
    match enum_value(ctx, t) {
        Some((c, _)) => mask(c, bits) == mask(v, bits),
        None => false,
    }
}

/// Whether the enumeration is a flag enumeration, and whether it has a
/// negative enumerator. As gdb decides: it has enumerators, none negative,
/// each with at most one bit set (duplicates and zero allowed).
fn flag_scan(ctx: Ctx<'_>, first: usize, bits: u64) -> Result<(bool, bool), Error> {
    let mut off = first;
    let mut flag = true;
    let mut neg = false;
    let mut any = false;
    while off != 0 && off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok((flag && any, neg));
        }
        if t.tag == DW_TAG_enumerator {
            any = true;
            match enum_value(ctx, t) {
                Some((c, is_neg)) => {
                    let m = mask(c, bits);
                    if is_neg {
                        neg = true;
                        flag = false;
                    }
                    if m & m.wrapping_sub(1) != 0 {
                        flag = false;
                    }
                }
                None => flag = false,
            }
        }
        off = next_sibling(ctx, off)?;
    }
    Ok((flag && any, neg))
}

/// `A|B|0x8`: the enumerators whose bits are all in `v`, then what is
/// left.
fn flag_text(
    ctx: Ctx<'_>,
    o: Out,
    out: &mut [u8],
    first: usize,
    v: u64,
    bits: u64,
) -> Result<Out, Error> {
    if v == 0 {
        return put(out, o, b"0");
    }
    let (o1, rest, n) = flag_names(ctx, o, out, first, v, bits)?;
    if rest == 0 {
        return Ok(o1);
    }
    let t = if n > 0 {
        push(EMPTY_TOK, b'|')
    } else {
        EMPTY_TOK
    };
    put_tok(out, o1, push_hex(t, rest))
}

fn flag_names(
    ctx: Ctx<'_>,
    o: Out,
    out: &mut [u8],
    first: usize,
    v: u64,
    bits: u64,
) -> Result<(Out, u64, u32), Error> {
    let mut off = first;
    let mut cur = o;
    let mut rest = v;
    let mut n: u32 = 0;
    while off != 0 && off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok((cur, rest, n));
        }
        if t.tag == DW_TAG_enumerator {
            let c = enumerator_bits(ctx, t, bits);
            if c != 0 && rest & c == c {
                let name = name_of(ctx, t)?;
                cur = put_sep_name(out, cur, n > 0, name)?;
                rest &= !c;
                n += 1;
            }
        }
        off = next_sibling(ctx, off)?;
    }
    Ok((cur, rest, n))
}

/// `|name` (or `name` for the first).
fn put_sep_name(out: &mut [u8], o: Out, sep: bool, name: &[u8]) -> Result<Out, Error> {
    if sep {
        let o1 = put(out, o, b"|")?;
        put(out, o1, name)
    } else {
        put(out, o, name)
    }
}

/// `...` or `, ...` for variadic parameters.
fn variadic_text(pcount: u32) -> Tok {
    if pcount > 0 {
        push_dots(tok_of(b", "))
    } else {
        push_dots(EMPTY_TOK)
    }
}

/// The end of a parameter list: `void)` for a prototyped function without
/// parameters.
fn close_text(pcount: u32, proto: bool) -> Tok {
    if pcount == 0 && proto {
        tok_of(b"void)")
    } else {
        push(EMPTY_TOK, b')')
    }
}

fn enumerator_bits(ctx: Ctx<'_>, t: Attrs, bits: u64) -> u64 {
    match enum_value(ctx, t) {
        Some((c, _)) => mask(c, bits),
        None => 0,
    }
}

/// `0x5`, or `-0x5` for a negative signed value.
fn unknown_enum(v: u64, bits: u64, signed: bool) -> Tok {
    if signed && negative(v, bits) {
        push_hex(tok_of(b"-"), 0u64.wrapping_sub(sext(v, bits)))
    } else {
        push_hex(EMPTY_TOK, mask(v, bits))
    }
}
