//! The checker: types every node in postfix order with a stack of the
//! operand nodes, and fills in what evaluation needs (classes, offsets,
//! scales, conversions).
//!
//! Each node goes through phases; a phase that needs the caller (an
//! identifier, a type name, another unit) returns the request and resumes
//! at the next step. Classification (`classify`) and member search
//! (`search_*`) are walks whose progress lives in `Compiler::w`.
//!
//! Lookup order for an identifier, as gdb: the caller's answer (locals,
//! then globals); in C++ a member of `*this` before a global; when not
//! found, an enumerator of an enumeration operand on the stack, a member of
//! `*this`, and `NULL`.
//!
//! `[]`, `*` and `->` on a structure: ldb-cxx recognises it (in the unit of
//! its type) as a standard-library container, smart pointer or optional;
//! the node then gets the element's (or pointee's) type and an entry of
//! `Expr::cxs` with the layout the evaluator reads (`cx_*`).

use crate::compile::{
    need_unit, start_naming, Compiler, Outcome, G_FUNC, G_NOTFOUND, G_TYPE, G_VAR, PEND_IDENT,
    PEND_TYPE,
};
use crate::consts::*;
use crate::dw;
use crate::expr::*;
use crate::fp;
use crate::types::*;
use crate::{Error, Kind, Request};
use ldb_cxx::consts::{
    KIND_ARRAY, KIND_DEQUE, KIND_NONE, KIND_OPTIONAL, KIND_SHARED, KIND_SPAN, KIND_STRING,
    KIND_STRVIEW, KIND_UNIQUE, KIND_VECBOOL, KIND_VECTOR,
};
use ldb_cxx::recog::Shape;
use ldb_dwarf::consts::DW_TAG_base_type;
use ldb_fmt::float::{FF_BINARY32, FF_BINARY64, FF_X87};
use ldb_fmt::ty::{is_record, locate, ref_of, Located, Ref};
use ldb_fmt::Ctx;

// Phases of a node.
const PH_START: u8 = 0;
const PH_REF: u8 = 1;
const PH_CLS: u8 = 2;
const PH_IDENT_GOT: u8 = 10;
const PH_THIS_GOT: u8 = 11;
const PH_THIS_PTR: u8 = 12;
const PH_THIS_REC: u8 = 13;
const PH_THIS_SEARCH: u8 = 14;
const PH_TN_GOT: u8 = 20;
const PH_SIZE_CLS: u8 = 21;
const PH_M_CLS: u8 = 30;
const PH_M_SEARCH: u8 = 31;
const PH_QENUM: u8 = 40;
const PH_QENUM_CLS: u8 = 41;
const PH_CX: u8 = 50;
const PH_CX_ARR: u8 = 51;

// Classification stages.
const CS_START: u8 = 0;
const CS_RESOLVE: u8 = 1;
const CS_COMPLETE: u8 = 2;
const CS_TSIZE: u8 = 3;
const CS_ENUM: u8 = 4;
const CS_DONE: u8 = 5;

/// The error `kind` about the node being checked.
pub(crate) fn node_err(c: &Compiler, kind: Kind) -> Error {
    let nd = cur(c);
    Error {
        kind,
        start: nd.start,
        end: nd.end,
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

fn cur(c: &Compiler) -> Node {
    if c.i < MAX_NODES {
        c.expr.nodes[c.i]
    } else {
        NO_NODE
    }
}

/// The `k`-th operand from the top of the type stack (0: the top).
fn operand(c: &Compiler, k: usize) -> Node {
    let idx = operand_index(c, k);
    if idx < MAX_NODES {
        c.expr.nodes[idx]
    } else {
        NO_NODE
    }
}

fn operand_index(c: &Compiler, k: usize) -> usize {
    if k < c.tsp && c.tsp <= MAX_STACK {
        c.tstack[c.tsp - 1 - k]
    } else {
        MAX_NODES
    }
}

/// Operands a node takes off the stack.
pub fn arity(op: u8) -> usize {
    match op {
        N_NUM | N_FLOAT | N_STR | N_IDENT | N_REG | N_NULL | N_SIZEOF_T | N_SIZEOF_B => 0,
        N_NEG | N_POS | N_NOT | N_BITNOT | N_DEREF | N_ADDR | N_CAST | N_SIZEOF_E | N_MEMBER
        | N_ARROW | N_LAND_B | N_LAND_E | N_LOR_B | N_LOR_E | N_COND | N_ELSE | N_ENDIF => 1,
        _ => 2,
    }
}

/// True if a node leaves a value on the stack.
pub fn pushes(op: u8) -> bool {
    !matches!(op, N_SIZEOF_B | N_LAND_B | N_LOR_B | N_COND | N_ELSE)
}

// ---------------------------------------------------------------------------
// Driver

pub(crate) fn node_step(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    if c.i >= c.expr.n || c.i >= MAX_NODES {
        return end_check(c);
    }
    let nd = c.expr.nodes[c.i];
    match c.phase {
        PH_START => start(ctx, c, nd),
        PH_REF => ref_phase(ctx, c),
        PH_CLS => cls_phase(ctx, c, nd),
        _ => op_phase(ctx, c, nd),
    }
}

fn end_check(c: &mut Compiler) -> Result<Outcome, Error> {
    if c.tsp != 1 || c.expr.n == 0 || c.tstack[0] != c.expr.n - 1 {
        return Err(crate::err0(Kind::ExpectedOperand));
    }
    Ok(start_naming(c))
}

fn start(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let ar = arity(nd.op);
    if ar > c.tsp {
        return Err(node_err(c, Kind::ExpectedOperand));
    }
    let r = ref_operand(c, ar);
    if r < MAX_NODES {
        return ref_begin(ctx, c, r);
    }
    compute(ctx, c, nd)
}

/// The index of an operand that is a C++ reference (`MAX_NODES` if none).
fn ref_operand(c: &Compiler, ar: usize) -> usize {
    if ar >= 1 && operand(c, 0).cls.kind == K_REF {
        return operand_index(c, 0);
    }
    if ar >= 2 && operand(c, 1).cls.kind == K_REF {
        return operand_index(c, 1);
    }
    MAX_NODES
}

/// An operand that is a reference is used as its referent: classify that.
fn ref_begin(ctx: Ctx<'_>, c: &mut Compiler, idx: usize) -> Result<Outcome, Error> {
    c.w.this_id = idx;
    let t = c.expr.nodes[idx].cls.target;
    begin_classify(c, t);
    c.phase = PH_REF;
    ref_phase(ctx, c)
}

fn ref_phase(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            let idx = c.w.this_id;
            if idx >= MAX_NODES {
                return Err(node_err(c, Kind::BadOperands));
            }
            // A reference to a reference (not C++; a DWARF cycle).
            if c.w.cls.kind == K_REF {
                return Err(node_err(c, Kind::Unsupported));
            }
            c.expr.nodes[idx].ty = c.w.cty;
            c.expr.nodes[idx].cls = c.w.cls;
            c.expr.nodes[idx].flags |= NF_REFDEREF | NF_LVALUE;
            c.phase = PH_START;
            Ok(Outcome::Continue)
        }
    }
}

/// Gives the node type `t` (and flags), then classifies it.
fn set_ty(ctx: Ctx<'_>, c: &mut Compiler, t: Ty, flags: u8) -> Result<Outcome, Error> {
    let i = c.i;
    c.expr.nodes[i].ty = t;
    c.expr.nodes[i].flags |= flags;
    begin_classify(c, t);
    c.phase = PH_CLS;
    let nd = c.expr.nodes[i];
    cls_phase(ctx, c, nd)
}

/// Gives the node type `t` whose class is known.
fn set_ty_cls(c: &mut Compiler, t: Ty, k: Cls, flags: u8) -> Result<Outcome, Error> {
    let i = c.i;
    c.expr.nodes[i].ty = t;
    c.expr.nodes[i].cls = k;
    c.expr.nodes[i].flags |= flags;
    let nd = c.expr.nodes[i];
    after_cls(c, nd)
}

fn cls_phase(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            let i = c.i;
            c.expr.nodes[i].cls = c.w.cls;
            let n2 = c.expr.nodes[i];
            let _ = nd;
            after_cls(c, n2)
        }
    }
}

/// After the node's class is known: checks that depend on it, then the
/// node is done.
fn after_cls(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if nd.op == N_CAST {
        let from = decay(operand(c, 0).cls);
        if !cast_ok(from, nd.cls) {
            return Err(node_err(c, cast_error(from, nd.cls)));
        }
    }
    if nd.op == N_INDEX && nd.cx > 0 {
        return cx_elem_size(c, nd);
    }
    finish(c, nd)
}

/// Takes the node's operands off the stack, pushes the node, moves on.
fn finish(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let ar = arity(nd.op);
    if ar > c.tsp {
        return Err(node_err(c, Kind::ExpectedOperand));
    }
    c.tsp -= ar;
    if pushes(nd.op) {
        if c.tsp >= MAX_STACK {
            return Err(node_err(c, Kind::TooDeep));
        }
        c.tstack[c.tsp] = c.i;
        c.tsp += 1;
    }
    c.i += 1;
    c.phase = PH_START;
    c.w = crate::compile::NO_WORK;
    Ok(Outcome::Continue)
}

fn op_phase(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match c.phase {
        PH_IDENT_GOT => ident_got(ctx, c, nd),
        PH_THIS_GOT => this_got(ctx, c, nd),
        PH_THIS_PTR => this_ptr(ctx, c, nd),
        PH_THIS_REC => this_rec(ctx, c, nd),
        PH_THIS_SEARCH => this_search(ctx, c, nd),
        PH_TN_GOT => tname_got(ctx, c, nd),
        PH_SIZE_CLS => size_cls(ctx, c),
        PH_M_CLS => arrow_cls(ctx, c),
        PH_M_SEARCH => member_search(ctx, c, nd),
        PH_QENUM => qenum_got(ctx, c, nd),
        PH_QENUM_CLS => qenum_cls(ctx, c, nd),
        PH_CX => cx_phase(ctx, c, nd),
        PH_CX_ARR => cx_arr(ctx, c),
        _ => Err(node_err(c, Kind::BadOperands)),
    }
}

// ---------------------------------------------------------------------------
// Nodes

fn compute(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match nd.op {
        N_NUM => num(ctx, c, nd),
        N_FLOAT => float_literal(ctx, c, nd),
        N_STR => Err(node_err(c, Kind::StringLiteral)),
        N_IDENT => ident_start(c, nd),
        N_REG => set_ty(ctx, c, reg_ty(nd.b as u8), 0),
        N_NULL => set_ty(ctx, c, void_ptr(), 0),
        N_SIZEOF_T | N_CAST => tname_start(ctx, c, nd),
        N_SIZEOF_B => finish(c, nd),
        N_SIZEOF_E => sizeof_expr(ctx, c),
        _ => compute_unary(ctx, c, nd),
    }
}

fn compute_unary(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match nd.op {
        N_NEG | N_POS | N_BITNOT => arith_unary(ctx, c, nd),
        N_NOT | N_LAND_E | N_LOR_E => logic(ctx, c),
        N_LAND_B | N_LOR_B | N_COND => test(c, nd),
        N_DEREF => deref(ctx, c),
        N_ADDR => addr(ctx, c),
        N_MEMBER => member_start(ctx, c, nd),
        N_ARROW => arrow_start(ctx, c),
        N_ELSE => else_node(c, nd),
        N_ENDIF => endif(ctx, c, nd),
        N_AT => at(c, nd),
        N_INDEX => index(ctx, c),
        _ => binary(ctx, c, nd),
    }
}

fn void_ptr() -> Ty {
    let mut t = prim_ty(P_VOID);
    t.ptr = 1;
    t
}

fn num(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let p = nd.b as u8;
    let q = if p == P_BOOL && c.expr.lang == LANG_C {
        P_INT
    } else {
        p
    };
    set_ty(ctx, c, prim_ty(q), 0)
}

fn float_literal(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let (fmt, p) = literal_format(nd.a);
    let s = nd.start as usize;
    let e = if nd.a == FS_DOUBLE || nd.end == 0 {
        nd.end as usize
    } else {
        nd.end as usize - 1
    };
    let ((lo, hi), flag) = literal_bits(&c.expr.src, s, e, fmt);
    if flag != fp::PD_OK {
        return Err(node_err(c, Kind::NumberTooLarge));
    }
    let i = c.i;
    c.expr.nodes[i].a = lo;
    c.expr.nodes[i].b = hi;
    set_ty(ctx, c, prim_ty(p), 0)
}

/// The format and type of a floating literal with suffix `s`.
fn literal_format(s: u64) -> (u8, u8) {
    match s {
        FS_FLOAT => (FF_BINARY32, P_FLOAT),
        FS_LONG => (FF_X87, P_LDOUBLE),
        _ => (FF_BINARY64, P_DOUBLE),
    }
}

fn literal_bits(src: &[u8], s: usize, e: usize, fmt: u8) -> ((u64, u64), u8) {
    if s <= e && e <= src.len() {
        fp::parse_decimal(&src[s..e], fmt)
    } else {
        ((0, 0), fp::PD_BAD)
    }
}

// ---------------------------------------------------------------------------
// Identifiers

fn ident_start(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    c.pend = PEND_IDENT;
    c.phase = PH_IDENT_GOT;
    Ok(Outcome::Need(Request::Ident { id: nd.a as u8 }))
}

/// True for an unqualified name other than `this`.
fn plain_name(e: &Expr, id: usize) -> bool {
    let n = e.ident(id);
    !crate::lex::word_is(n, b"this") && !has_colon(n)
}

fn has_colon(n: &[u8]) -> bool {
    let mut i: usize = 0;
    while i < n.len() {
        if n[i] == b':' {
            return true;
        }
        i += 1;
    }
    false
}

fn ident_got(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let id = nd.a as usize;
    if id >= MAX_IDENTS {
        return Err(node_err(c, Kind::TooComplex));
    }
    match c.got.kind {
        G_VAR => ident_var(ctx, c, id),
        G_FUNC => {
            c.expr.ident_kind[id] = IK_FUNC;
            set_ty(ctx, c, prim_ty(P_FUNC), 0)
        }
        G_NOTFOUND => enum_or_this(ctx, c, nd),
        _ => Err(node_err(c, Kind::UnexpectedReply)),
    }
}

fn ident_var(ctx: Ctx<'_>, c: &mut Compiler, id: usize) -> Result<Outcome, Error> {
    let t = c.got.ty;
    c.expr.ident_ty[id] = t;
    c.expr.ident_kind[id] = IK_VAR;
    let r = reply_ref(ctx, c, t)?;
    if c.got.global && c.expr.lang == LANG_CXX && plain_name(&c.expr, id) {
        c.w.saved = true;
        c.w.saved_ty = t;
        return this_ask(c);
    }
    set_ty(ctx, c, die_ty(r), NF_LVALUE)
}

/// The reference a reply's type makes (a bad one is the caller's error).
fn reply_ref(ctx: Ctx<'_>, c: &Compiler, t: crate::TypeRef) -> Result<Ref, Error> {
    match dw::ref_from(ctx, t) {
        Ok(r) => Ok(r),
        Err(_) => Err(node_err(c, Kind::BadReply)),
    }
}

/// Not found: an enumerator of an enumeration on the stack, else (C++) a
/// member of `*this`, else `NULL`.
fn enum_or_this(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let id = nd.a as usize;
    let (idx, v) = find_enum_value(ctx, &c.expr, &c.tstack, c.tsp, id)?;
    if idx < MAX_NODES {
        let i = c.i;
        c.expr.nodes[i].b = v;
        let t = c.expr.nodes[idx].ty;
        return set_ty(ctx, c, t, NF_CONST);
    }
    match dw::unit_enumerator(ctx, c.expr.ident(id))? {
        Some((r, v)) => {
            let i = c.i;
            c.expr.nodes[i].b = v;
            set_ty(ctx, c, die_ty(r), NF_CONST)
        }
        None => scoped_enumerator(ctx, c, nd),
    }
}

/// `E::name` (C++ scoped enumerations, or an enumeration in a class or
/// namespace): asks for the type `E`, then looks for the enumerator.
fn scoped_enumerator(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let sp = c.expr.idents[nd.a as usize % MAX_IDENTS];
    let cut = last_colons(span_bytes(&c.expr.src, sp));
    if cut < 3 || c.expr.ntnames >= MAX_TNAMES {
        return this_or_null(ctx, c, nd);
    }
    let mut tn = NO_TNAME;
    tn.name = Span {
        start: sp.start,
        end: sp.start + (cut as u16 - 2),
    };
    let id = c.expr.ntnames;
    c.expr.tnames[id] = tn;
    c.expr.ntnames = id + 1;
    c.w.this_id = cut;
    c.pend = PEND_TYPE;
    c.phase = PH_QENUM;
    Ok(Outcome::Need(Request::Type { id: id as u8 }))
}

/// The offset just past the last `::` of a name (0 if none).
fn last_colons(n: &[u8]) -> usize {
    let mut i = n.len();
    while i >= 2 {
        if n[i - 1] == b':' && n[i - 2] == b':' {
            return i;
        }
        i -= 1;
    }
    0
}

fn qenum_got(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if c.got.kind != G_TYPE {
        return Err(node_err(c, Kind::NoSymbol));
    }
    let r = reply_ref(ctx, c, c.got.ty)?;
    begin_classify(c, die_ty(r));
    c.phase = PH_QENUM_CLS;
    qenum_cls(ctx, c, nd)
}

fn qenum_cls(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            if !c.w.cls.is_enum {
                return Err(node_err(c, Kind::NoSymbol));
            }
            let die = c.w.cls.die;
            let sp = c.expr.idents[nd.a as usize % MAX_IDENTS];
            let from = (sp.start as usize) + (c.w.this_id % MAX_SRC);
            let name = Span {
                start: crate::clamp16(from),
                end: sp.end,
            };
            let v = enumerator_here(ctx, die, span_bytes(&c.expr.src, name))?;
            match v {
                Some(x) => {
                    let i = c.i;
                    c.expr.nodes[i].b = x;
                    set_ty(ctx, c, die_ty(die), NF_CONST)
                }
                None => Err(node_err(c, Kind::NoSymbol)),
            }
        }
    }
}

fn this_or_null(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if c.expr.lang == LANG_CXX && plain_name(&c.expr, nd.a as usize) {
        return this_ask(c);
    }
    null_or_fail(ctx, c, nd)
}

/// Searches the enumerations among the operands (top first, those of the
/// current unit) for enumerator `id`: (operand node, value), node
/// `MAX_NODES` if none.
fn find_enum_value(
    ctx: Ctx<'_>,
    e: &Expr,
    stack: &[usize; MAX_STACK],
    sp: usize,
    id: usize,
) -> Result<(usize, u64), Error> {
    let name = e.ident(id);
    let mut k = if sp <= MAX_STACK { sp } else { MAX_STACK };
    while k > 0 {
        k -= 1;
        let idx = stack[k];
        if idx < MAX_NODES && e.nodes[idx].cls.is_enum {
            match enumerator_here(ctx, e.nodes[idx].cls.die, name)? {
                Some(v) => return Ok((idx, v)),
                None => {}
            }
        }
    }
    Ok((MAX_NODES, 0))
}

fn enumerator_here(ctx: Ctx<'_>, die: Ref, name: &[u8]) -> Result<Option<u64>, Error> {
    match locate(ctx, die) {
        Located::Here(off) => dw::find_enumerator(ctx, off, name),
        _ => Ok(None),
    }
}

fn null_or_fail(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if crate::lex::word_is(c.expr.ident(nd.a as usize), b"NULL") {
        let i = c.i;
        c.expr.nodes[i].b = 0;
        return set_ty(ctx, c, void_ptr(), NF_CONST);
    }
    Err(node_err(c, Kind::NoSymbol))
}

fn this_ask(c: &mut Compiler) -> Result<Outcome, Error> {
    let id = crate::parse::intern_this(&mut c.expr)?;
    c.w.this_id = id;
    c.pend = PEND_IDENT;
    c.phase = PH_THIS_GOT;
    Ok(Outcome::Need(Request::Ident { id: id as u8 }))
}

fn this_got(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if c.got.kind != G_VAR {
        return not_this(ctx, c, nd);
    }
    let t = c.got.ty;
    c.w.this_ty = t;
    let r = reply_ref(ctx, c, t)?;
    begin_classify(c, die_ty(r));
    c.phase = PH_THIS_PTR;
    this_ptr(ctx, c, nd)
}

fn this_ptr(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            if c.w.cls.kind != K_PTR {
                return not_this(ctx, c, nd);
            }
            let t = c.w.cls.target;
            begin_classify(c, t);
            c.phase = PH_THIS_REC;
            this_rec(ctx, c, nd)
        }
    }
}

fn this_rec(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            if c.w.cls.kind != K_RECORD || c.w.cls.decl {
                return not_this(ctx, c, nd);
            }
            let d = c.w.cls.die;
            search_begin(c, d)?;
            c.phase = PH_THIS_SEARCH;
            this_search(ctx, c, nd)
        }
    }
}

fn this_search(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let name = Span {
        start: c.expr.idents[nd.a as usize % MAX_IDENTS].start,
        end: c.expr.idents[nd.a as usize % MAX_IDENTS].end,
    };
    match search_step(ctx, c, name)? {
        Found::Wait(o) => Ok(o),
        Found::No => not_this(ctx, c, nd),
        Found::Yes(m) => {
            if m.is_static || m.virt || m.odd {
                return not_this(ctx, c, nd);
            }
            this_member(ctx, c, m)
        }
    }
}

fn this_member(ctx: Ctx<'_>, c: &mut Compiler, m: dw::Member) -> Result<Outcome, Error> {
    let tid = c.w.this_id;
    if tid >= MAX_IDENTS {
        return Err(node_err(c, Kind::TooComplex));
    }
    c.expr.ident_kind[tid] = IK_VAR;
    c.expr.ident_ty[tid] = c.w.this_ty;
    let i = c.i;
    c.expr.nodes[i].b = tid as u64;
    c.expr.nodes[i].k = m.off;
    c.expr.nodes[i].bit_off = m.bit_off;
    c.expr.nodes[i].bit_size = m.bit_size;
    let bits = if m.bit_size > 0 { NF_BITS } else { 0 };
    set_ty(ctx, c, die_ty(m.ty), NF_THIS | NF_LVALUE | bits)
}

/// No member of `*this`: the global found first, else `NULL`, else an
/// error.
fn not_this(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if c.w.saved {
        let t = c.w.saved_ty;
        let r = reply_ref(ctx, c, t)?;
        return set_ty(ctx, c, die_ty(r), NF_LVALUE);
    }
    null_or_fail(ctx, c, nd)
}

// ---------------------------------------------------------------------------
// Type names: casts and sizeof(type)

fn tname_start(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let id = nd.a as usize;
    if id >= MAX_TNAMES {
        return Err(node_err(c, Kind::TooComplex));
    }
    let tn = c.expr.tnames[id];
    if tn.is_ref {
        return Err(node_err(c, Kind::Unsupported));
    }
    if tn.prim != P_DIE {
        let mut t = prim_ty(tn.prim);
        t.ptr = tn.ptr;
        c.w.tn_ty = t;
        return tname_done(ctx, c, nd);
    }
    c.pend = PEND_TYPE;
    c.phase = PH_TN_GOT;
    Ok(Outcome::Need(Request::Type { id: id as u8 }))
}

fn tname_got(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let tn = c.expr.tnames[nd.a as usize % MAX_TNAMES];
    if c.got.kind == G_TYPE {
        let r = reply_ref(ctx, c, c.got.ty)?;
        let mut t = die_ty(r);
        t.ptr = tn.ptr;
        c.w.tn_ty = t;
        return tname_done(ctx, c, nd);
    }
    let p = std_typedef(span_bytes(&c.expr.src, tn.name));
    if p == P_DIE || tn.tag != TG_NONE {
        return Err(node_err(c, Kind::NoType));
    }
    let mut t = prim_ty(p);
    t.ptr = tn.ptr;
    c.w.tn_ty = t;
    tname_done(ctx, c, nd)
}

fn tname_done(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let t = c.w.tn_ty;
    if nd.op == N_CAST {
        return set_ty(ctx, c, t, 0);
    }
    begin_classify(c, t);
    c.phase = PH_SIZE_CLS;
    size_cls(ctx, c)
}

fn size_cls(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            let k = c.w.cls;
            if !k.has_size || (k.kind == K_RECORD && k.decl) {
                return Err(node_err(c, Kind::Incomplete));
            }
            let i = c.i;
            c.expr.nodes[i].k = k.size;
            set_ty(ctx, c, prim_ty(P_ULONG), 0)
        }
    }
}

fn sizeof_expr(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if o.flags & NF_BITS != 0 {
        return Err(node_err(c, Kind::BadOperands));
    }
    if !o.cls.has_size || (o.cls.kind == K_RECORD && o.cls.decl) {
        return Err(node_err(c, Kind::Incomplete));
    }
    let i = c.i;
    c.expr.nodes[i].k = o.cls.size;
    set_ty(ctx, c, prim_ty(P_ULONG), 0)
}

/// True if a value of class `from` (decayed) may be cast to `to`.
fn cast_ok(from: Cls, to: Cls) -> bool {
    if too_wide(from) || too_wide(to) {
        return false;
    }
    match to.kind {
        K_INT | K_BOOL => {
            from.kind == K_INT || from.kind == K_BOOL || from.kind == K_FLOAT || from.kind == K_PTR
        }
        K_FLOAT => from.kind == K_INT || from.kind == K_BOOL || from.kind == K_FLOAT,
        K_PTR => from.kind == K_INT || from.kind == K_BOOL || from.kind == K_PTR,
        _ => false,
    }
}

fn cast_error(from: Cls, to: Cls) -> Kind {
    if too_wide(from) || too_wide(to) {
        Kind::Wide
    } else {
        Kind::BadCast
    }
}

// ---------------------------------------------------------------------------
// Unary operators

/// The class of an operand used as a value: arrays and functions decay to
/// pointers.
pub fn decay(k: Cls) -> Cls {
    if k.kind == K_ARRAY {
        return ptr_cls(k.target, k.tsize, k.has_tsize);
    }
    if k.kind == K_FUNC {
        return ptr_cls(prim_ty(P_FUNC), 1, true);
    }
    k
}

/// The type of an operand used as a value.
fn decay_ty(nd: Node) -> Ty {
    let base = if nd.cls.kind == K_ARRAY {
        nd.cls.target
    } else {
        nd.ty
    };
    if nd.cls.kind == K_ARRAY || nd.cls.kind == K_FUNC {
        match pointer_to(base) {
            Some(t) => t,
            None => nd.ty,
        }
    } else {
        nd.ty
    }
}

fn arith_unary(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if is_integral(o.cls) {
        if too_wide(o.cls) {
            return Err(node_err(c, Kind::Wide));
        }
        return set_ty(ctx, c, prim_ty(promote1(o.cls)), 0);
    }
    if o.cls.kind == K_FLOAT && nd.op != N_BITNOT {
        return set_ty_cls(c, o.ty, o.cls, 0);
    }
    Err(node_err(c, Kind::NotScalar))
}

/// `!x`, and the end of `&&`/`||`.
fn logic(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if !is_scalar(o.cls) {
        return Err(node_err(c, Kind::NotScalar));
    }
    let t = prim_ty(truth_prim(c.expr.lang));
    set_ty(ctx, c, t, 0)
}

/// The tests of `&&`, `||`, `?:`.
fn test(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if !is_scalar(o.cls) {
        return Err(node_err(c, Kind::NotScalar));
    }
    finish(c, nd)
}

fn deref(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    if operand(c, 0).cls.kind == K_RECORD {
        return cx_begin(ctx, c);
    }
    let o = decay(operand(c, 0).cls);
    if is_integral(o) && !too_wide(o) {
        // gdb: `*n` reads an `int` at address n.
        return set_ty(ctx, c, prim_ty(P_INT), NF_LVALUE);
    }
    if o.kind != K_PTR {
        return Err(node_err(c, Kind::NotPointer));
    }
    if o.target.prim == P_VOID && o.target.ptr == 0 {
        return Err(node_err(c, Kind::VoidValue));
    }
    set_ty(ctx, c, o.target, NF_LVALUE)
}

fn addr(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if o.flags & NF_BITS != 0 {
        return Err(node_err(c, Kind::BitfieldAddr));
    }
    if o.flags & NF_LVALUE == 0 && o.cls.kind != K_FUNC {
        return Err(node_err(c, Kind::NotLvalue));
    }
    if o.ty.dim > 0 {
        return Err(node_err(c, Kind::SubArray));
    }
    match pointer_to(o.ty) {
        Some(t) => set_ty(ctx, c, t, 0),
        None => Err(node_err(c, Kind::TooComplex)),
    }
}

// ---------------------------------------------------------------------------
// Members

fn member_start(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let o = operand(c, 0);
    if o.cls.kind != K_RECORD {
        return Err(node_err(c, Kind::NotStruct));
    }
    if o.cls.decl {
        return Err(node_err(c, Kind::Incomplete));
    }
    search_begin(c, o.cls.die)?;
    c.phase = PH_M_SEARCH;
    member_search(ctx, c, nd)
}

fn arrow_start(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    if operand(c, 0).cls.kind == K_RECORD {
        return cx_begin(ctx, c);
    }
    let o = decay(operand(c, 0).cls);
    if o.kind != K_PTR {
        return Err(node_err(c, Kind::NotPointer));
    }
    begin_classify(c, o.target);
    c.phase = PH_M_CLS;
    arrow_cls(ctx, c)
}

fn arrow_cls(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            if c.w.cls.kind != K_RECORD {
                return Err(node_err(c, Kind::NotStruct));
            }
            if c.w.cls.decl {
                return Err(node_err(c, Kind::Incomplete));
            }
            let d = c.w.cls.die;
            search_begin(c, d)?;
            c.phase = PH_M_SEARCH;
            let nd = cur(c);
            member_search(ctx, c, nd)
        }
    }
}

fn member_search(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let name = Span {
        start: nd.a as u16,
        end: nd.b as u16,
    };
    match search_step(ctx, c, name)? {
        Found::Wait(o) => Ok(o),
        Found::No => Err(node_err(c, Kind::NoMember)),
        Found::Yes(m) => member_found(ctx, c, nd, m),
    }
}

fn member_found(ctx: Ctx<'_>, c: &mut Compiler, nd: Node, m: dw::Member) -> Result<Outcome, Error> {
    if m.is_static {
        return Err(node_err(c, Kind::StaticMember));
    }
    if m.virt {
        return Err(node_err(c, Kind::VirtualBase));
    }
    if m.odd {
        return Err(node_err(c, Kind::Unsupported));
    }
    let o = operand(c, 0);
    let i = c.i;
    c.expr.nodes[i].k = m.off;
    c.expr.nodes[i].bit_off = m.bit_off;
    c.expr.nodes[i].bit_size = m.bit_size;
    let lv = if nd.op == N_ARROW || o.flags & NF_LVALUE != 0 {
        NF_LVALUE
    } else {
        0
    };
    let bits = if m.bit_size > 0 { NF_BITS } else { 0 };
    set_ty(ctx, c, die_ty(m.ty), lv | bits)
}

// ---------------------------------------------------------------------------
// Member search

enum Found {
    Yes(dw::Member),
    No,
    Wait(Outcome),
}

fn search_begin(c: &mut Compiler, die: Ref) -> Result<(), Error> {
    c.w.q = dw::enqueue(dw::EMPTY_QUEUE, die, 0, false)?;
    c.w.mactive = false;
    c.w.searched = 0;
    Ok(())
}

/// One structure of the search for member `name`.
fn search_step(ctx: Ctx<'_>, c: &mut Compiler, name: Span) -> Result<Found, Error> {
    if c.w.mactive {
        search_resolve(ctx, c, name)
    } else {
        search_pop(c)
    }
}

fn search_pop(c: &mut Compiler) -> Result<Found, Error> {
    let q = c.w.q;
    if q.head >= q.tail || q.head >= MAX_QUEUE {
        return Ok(Found::No);
    }
    if c.w.searched >= MAX_SEARCH {
        return Err(node_err(c, Kind::TooComplex));
    }
    c.w.mcur = q.r[q.head];
    c.w.moff = q.off[q.head];
    c.w.mvirt = q.virt[q.head];
    c.w.q.head = q.head + 1;
    c.w.mactive = true;
    c.w.mhops = 0;
    c.w.searched += 1;
    Ok(Found::Wait(Outcome::Continue))
}

fn search_resolve(ctx: Ctx<'_>, c: &mut Compiler, name: Span) -> Result<Found, Error> {
    match dw::resolve(ctx, c.w.mcur, c.w.mhops)? {
        dw::Res::Ask(q, r, h) => {
            c.w.mcur = r;
            c.w.mhops = h;
            Ok(Found::Wait(need_unit(c, q, r)))
        }
        dw::Res::Here(v) => search_walk(ctx, c, name, v),
    }
}

fn search_walk(ctx: Ctx<'_>, c: &mut Compiler, name: Span, v: dw::View) -> Result<Found, Error> {
    c.w.mactive = false;
    if !is_record(v.tag) {
        return Ok(Found::Wait(Outcome::Continue));
    }
    let walk = dw::walk_members(
        ctx,
        v.off,
        span_bytes(&c.expr.src, name),
        c.w.moff,
        c.w.mvirt,
        c.w.q,
    )?;
    match walk {
        dw::Walk::Found(m) => Ok(Found::Yes(m)),
        dw::Walk::Next(q2) => {
            c.w.q = q2;
            Ok(Found::Wait(Outcome::Continue))
        }
    }
}

// ---------------------------------------------------------------------------
// Binary operators

/// The typing of a binary operation.
#[derive(Debug, Clone, Copy)]
struct BinT {
    ty: Ty,
    opk: u8,
    op_size: u8,
    op_signed: bool,
    k: u64,
    swap: bool,
    /// 1: the result's class is the left operand's (decayed); 2: the
    /// right's; 0: classify `ty`.
    copy: u8,
}

const NO_BIN: BinT = BinT {
    ty: NO_TY,
    opk: OK_NONE,
    op_size: 0,
    op_signed: false,
    k: 0,
    swap: false,
    copy: 0,
};

fn binary(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let l = operand(c, 1);
    let r = operand(c, 0);
    let b = match bin_type(nd.op, l, r, c.expr.lang) {
        Ok(b) => b,
        Err(k) => return Err(node_err(c, k)),
    };
    apply_bin(ctx, c, l, r, b)
}

fn apply_bin(ctx: Ctx<'_>, c: &mut Compiler, l: Node, r: Node, b: BinT) -> Result<Outcome, Error> {
    let i = c.i;
    c.expr.nodes[i].opk = b.opk;
    c.expr.nodes[i].op_size = b.op_size;
    c.expr.nodes[i].op_signed = b.op_signed;
    c.expr.nodes[i].k = b.k;
    if b.swap {
        c.expr.nodes[i].flags |= NF_SWAP;
    }
    match b.copy {
        1 => set_ty_cls(c, b.ty, decay(l.cls), 0),
        2 => set_ty_cls(c, b.ty, decay(r.cls), 0),
        _ => set_ty(ctx, c, b.ty, 0),
    }
}

fn int_op(p: u8) -> BinT {
    let k = prim_cls(p);
    let mut b = NO_BIN;
    b.ty = prim_ty(p);
    b.opk = OK_INT;
    b.op_size = k.size as u8;
    b.op_signed = k.signed;
    b
}

fn bin_type(op: u8, l: Node, r: Node, lang: u8) -> Result<BinT, Kind> {
    let lc = decay(l.cls);
    let rc = decay(r.cls);
    match op {
        N_ADD => add_type(l, r, lc, rc),
        N_SUB => sub_type(l, lc, rc),
        N_MUL | N_DIV | N_MOD | N_BAND | N_BOR | N_BXOR => int_type(lc, rc),
        N_SHL | N_SHR => shift_type(lc, rc),
        N_LT | N_GT | N_LE | N_GE | N_EQ | N_NE => cmp_type(lc, rc, lang),
        _ => Err(Kind::BadOperands),
    }
}

fn int_type(lc: Cls, rc: Cls) -> Result<BinT, Kind> {
    if is_integral(lc) && is_integral(rc) {
        if too_wide(lc) || too_wide(rc) {
            return Err(Kind::Wide);
        }
        return Ok(int_op(common_int(lc, rc)));
    }
    if lc.kind == K_FLOAT || rc.kind == K_FLOAT {
        return Err(Kind::FloatArith);
    }
    Err(Kind::BadOperands)
}

fn shift_type(lc: Cls, rc: Cls) -> Result<BinT, Kind> {
    if !(is_integral(lc) && is_integral(rc)) {
        return int_type(lc, rc);
    }
    if too_wide(lc) || too_wide(rc) {
        return Err(Kind::Wide);
    }
    Ok(int_op(promote1(lc)))
}

/// The scale of pointer arithmetic: the pointee size (1 for `void` and
/// functions, as gdb).
fn scale(k: Cls) -> Result<u64, Kind> {
    if !k.has_tsize {
        return Err(Kind::Incomplete);
    }
    if k.tsize == 0 {
        return Ok(1);
    }
    Ok(k.tsize)
}

fn ptr_int(ptr: Node, pc: Cls, swap: bool) -> Result<BinT, Kind> {
    let mut b = NO_BIN;
    b.ty = decay_ty(ptr);
    b.opk = OK_PTR_INT;
    b.k = scale(pc)?;
    b.swap = swap;
    b.copy = if swap { 2 } else { 1 };
    Ok(b)
}

fn add_type(l: Node, r: Node, lc: Cls, rc: Cls) -> Result<BinT, Kind> {
    if lc.kind == K_PTR && is_integral(rc) {
        return ptr_int(l, lc, false);
    }
    if is_integral(lc) && rc.kind == K_PTR {
        return ptr_int(r, rc, true);
    }
    int_type(lc, rc)
}

fn sub_type(l: Node, lc: Cls, rc: Cls) -> Result<BinT, Kind> {
    if lc.kind == K_PTR && is_integral(rc) {
        return ptr_int(l, lc, false);
    }
    if lc.kind == K_PTR && rc.kind == K_PTR {
        let s = scale(lc)?;
        let s2 = scale(rc)?;
        if !(s == s2) {
            return Err(Kind::BadOperands);
        }
        let mut b = int_op(P_LONG);
        b.opk = OK_PTR_PTR;
        b.k = s;
        return Ok(b);
    }
    int_type(lc, rc)
}

fn cmp_type(lc: Cls, rc: Cls, lang: u8) -> Result<BinT, Kind> {
    let truth = prim_ty(truth_prim(lang));
    if is_integral(lc) && is_integral(rc) {
        if too_wide(lc) || too_wide(rc) {
            return Err(Kind::Wide);
        }
        let mut b = int_op(common_int(lc, rc));
        b.ty = truth;
        return Ok(b);
    }
    if is_numeric(lc) && is_numeric(rc) {
        let mut b = NO_BIN;
        b.ty = truth;
        b.opk = OK_FLOAT;
        b.op_size = common_float(lc, rc);
        return Ok(b);
    }
    cmp_ptr(lc, rc, truth)
}

fn is_numeric(k: Cls) -> bool {
    (is_integral(k) && !too_wide(k)) || k.kind == K_FLOAT
}

/// A pointer, or an integer a pointer may be compared with.
fn ptr_like(k: Cls) -> bool {
    k.kind == K_PTR || (is_integral(k) && !too_wide(k))
}

fn cmp_ptr(lc: Cls, rc: Cls, truth: Ty) -> Result<BinT, Kind> {
    if !(ptr_like(lc) && ptr_like(rc)) {
        return Err(Kind::BadOperands);
    }
    let mut b = int_op(P_ULONG);
    b.ty = truth;
    Ok(b)
}

fn at(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let l = operand(c, 1);
    let r = operand(c, 0);
    if c.i + 1 != c.expr.n {
        return Err(node_err(c, Kind::AtNotLast));
    }
    if l.flags & NF_LVALUE == 0 || l.flags & NF_BITS != 0 {
        return Err(node_err(c, Kind::NotLvalue));
    }
    if !is_integral(r.cls) || too_wide(r.cls) {
        return Err(node_err(c, Kind::NotInteger));
    }
    if l.ty.dim > 0 {
        return Err(node_err(c, Kind::SubArray));
    }
    if l.op == N_INDEX && c.expr.cx_of(l).kind == KIND_DEQUE {
        return Err(cx_err(c, Kind::CxxUnsupported, KIND_DEQUE, CXOP_AT));
    }
    let _ = nd;
    set_ty_cls(c, l.ty, l.cls, NF_LVALUE)
}

fn index(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let l = operand(c, 1);
    let r = operand(c, 0);
    if l.cls.kind == K_RECORD {
        return cx_begin(ctx, c);
    }
    let lc = decay(l.cls);
    let rc = decay(r.cls);
    let (base, swap, ok) = index_parts(lc, rc);
    if !ok {
        return Err(node_err(c, Kind::NotPointer));
    }
    if too_wide(lc) || too_wide(rc) {
        return Err(node_err(c, Kind::Wide));
    }
    if base.target.prim == P_VOID && base.target.ptr == 0 {
        return Err(node_err(c, Kind::VoidValue));
    }
    if !base.has_tsize {
        return Err(node_err(c, Kind::Incomplete));
    }
    let i = c.i;
    c.expr.nodes[i].k = base.tsize;
    let sw = if swap { NF_SWAP } else { 0 };
    set_ty(ctx, c, base.target, NF_LVALUE | sw)
}

/// The pointer side of `a[i]` (or `i[a]`): its class, whether it is on the
/// right, and whether the operands fit at all.
fn index_parts(lc: Cls, rc: Cls) -> (Cls, bool, bool) {
    if lc.kind == K_PTR && is_integral(rc) {
        return (lc, false, true);
    }
    if is_integral(lc) && rc.kind == K_PTR {
        return (rc, true, true);
    }
    (lc, false, false)
}

// ---------------------------------------------------------------------------
// C++ standard-library objects: `v[i]`, `*p`, `p->m`

/// The error `kind` about the node being checked, on a container of kind
/// `what` (`aux`: the operation, `CXOP_*`).
fn cx_err(c: &Compiler, kind: Kind, what: u8, aux: u64) -> Error {
    let mut e = node_err(c, kind);
    e.what = what;
    e.aux = aux;
    e
}

/// The structure operand of `[]` (the left one), `*` or `->`.
fn cx_holder(c: &Compiler, op: u8) -> Node {
    if op == N_INDEX {
        operand(c, 1)
    } else {
        operand(c, 0)
    }
}

/// `[]`, `*` or `->` on a structure: recognise it in the unit of its type.
fn cx_begin(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    c.phase = PH_CX;
    let nd = cur(c);
    cx_phase(ctx, c, nd)
}

fn cx_phase(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let o = cx_holder(c, nd.op);
    if o.cls.decl {
        return Err(node_err(c, Kind::NotPointer));
    }
    match locate(ctx, o.cls.die) {
        Located::Here(off) => cx_shape(ctx, c, nd, off),
        Located::Ask(q) => Ok(need_unit(c, dw::unit_request(q), o.cls.die)),
        Located::Nowhere => Err(node_err(c, Kind::NotPointer)),
    }
}

fn cx_shape(ctx: Ctx<'_>, c: &mut Compiler, nd: Node, off: usize) -> Result<Outcome, Error> {
    let sh = crate::cxx(ldb_cxx::recognize(dw::dies(ctx), off))?;
    if sh.kind == KIND_NONE {
        return Err(node_err(c, Kind::NotPointer));
    }
    if nd.op == N_INDEX {
        return cx_index(ctx, c, sh);
    }
    cx_deref(ctx, c, nd, sh)
}

/// The kinds `x[i]` applies to: random-access containers and smart
/// pointers.
fn indexable(kind: u8) -> bool {
    kind == KIND_VECTOR
        || kind == KIND_VECBOOL
        || kind == KIND_STRING
        || kind == KIND_STRVIEW
        || kind == KIND_ARRAY
        || kind == KIND_SPAN
        || kind == KIND_DEQUE
        || kind == KIND_UNIQUE
        || kind == KIND_SHARED
}

/// The kinds `*x` and `x->m` apply to.
fn pointer_like(kind: u8) -> bool {
    kind == KIND_UNIQUE || kind == KIND_SHARED || kind == KIND_OPTIONAL
}

/// Records the object's layout for the evaluator.
fn cx_record(c: &mut Compiler, sh: Shape) -> Result<(), Error> {
    let k = c.expr.ncx;
    if k >= MAX_CX {
        return Err(node_err(c, Kind::TooComplex));
    }
    c.expr.cxs[k] = Cx {
        kind: sh.kind,
        lay: sh.lay,
    };
    c.expr.ncx = k + 1;
    let i = c.i;
    c.expr.nodes[i].cx = (k + 1) as u8;
    Ok(())
}

/// `x[i]`: the element type (an lvalue; `vector<bool>`: a one-bit `bool`).
fn cx_index(ctx: Ctx<'_>, c: &mut Compiler, sh: Shape) -> Result<Outcome, Error> {
    if !indexable(sh.kind) {
        return Err(cx_err(c, Kind::CxxUnsupported, sh.kind, CXOP_INDEX));
    }
    let r = operand(c, 0);
    if !is_integral(r.cls) || too_wide(r.cls) {
        return Err(node_err(c, Kind::NotInteger));
    }
    cx_record(c, sh)?;
    match sh.kind {
        KIND_VECBOOL => {
            let i = c.i;
            c.expr.nodes[i].bit_size = 1;
            set_ty(ctx, c, prim_ty(P_BOOL), NF_LVALUE | NF_BITS)
        }
        KIND_ARRAY => cx_array(ctx, c, sh),
        KIND_UNIQUE | KIND_SHARED => {
            let t = cx_pointee(ctx, c, sh)?;
            set_ty(ctx, c, t, NF_LVALUE)
        }
        _ => {
            let t = cx_elem(ctx, c, sh)?;
            set_ty(ctx, c, t, NF_LVALUE)
        }
    }
}

/// The element type of a container (its `Shape::elem`).
fn cx_elem(ctx: Ctx<'_>, c: &Compiler, sh: Shape) -> Result<Ty, Error> {
    if !sh.has_elem {
        return Err(node_err(c, Kind::BadDwarf));
    }
    let r = crate::fmt(ref_of(ctx, sh.elem))?;
    Ok(die_ty(r))
}

/// The type a smart pointer's stored pointer points to.
fn cx_pointee(ctx: Ctx<'_>, c: &Compiler, sh: Shape) -> Result<Ty, Error> {
    if !sh.has_ptr_ty {
        return Err(node_err(c, Kind::VoidValue));
    }
    let r = crate::fmt(ref_of(ctx, sh.ptr_ty))?;
    Ok(die_ty(r))
}

/// The type `*x` has: the pointee, or the optional's value type.
fn cx_held(ctx: Ctx<'_>, c: &Compiler, sh: Shape) -> Result<Ty, Error> {
    if sh.kind == KIND_OPTIONAL {
        return cx_elem(ctx, c, sh);
    }
    cx_pointee(ctx, c, sh)
}

/// std::array: the element type of its `_M_elems` array (classified
/// first; for `std::array<T, 0>` `_M_elems` is an empty structure, which
/// stands for the element: every index is out of range).
fn cx_array(ctx: Ctx<'_>, c: &mut Compiler, sh: Shape) -> Result<Outcome, Error> {
    let t = cx_elem(ctx, c, sh)?;
    begin_classify(c, t);
    c.w.tn_ty = t;
    c.phase = PH_CX_ARR;
    cx_arr(ctx, c)
}

fn cx_arr(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    match classify(ctx, c)? {
        Some(o) => Ok(o),
        None => {
            let t = elems_of(c.w.cls, c.w.tn_ty);
            let lv = operand(c, 1).flags & NF_LVALUE;
            set_ty(ctx, c, t, lv)
        }
    }
}

fn elems_of(k: Cls, t: Ty) -> Ty {
    if k.kind == K_ARRAY {
        k.target
    } else {
        t
    }
}

/// `*x`, `x->m`: the pointee (or the optional's value), then for `->`
/// the member search.
fn cx_deref(ctx: Ctx<'_>, c: &mut Compiler, nd: Node, sh: Shape) -> Result<Outcome, Error> {
    if !pointer_like(sh.kind) {
        return Err(cx_err(c, Kind::CxxUnsupported, sh.kind, CXOP_DEREF));
    }
    let t = cx_held(ctx, c, sh)?;
    cx_record(c, sh)?;
    if nd.op == N_ARROW {
        begin_classify(c, t);
        c.phase = PH_M_CLS;
        return arrow_cls(ctx, c);
    }
    let lv = cx_lvalue(c, sh.kind);
    set_ty(ctx, c, t, lv)
}

/// `NF_LVALUE` for a pointee; an optional's value is part of the
/// optional, an object if the optional is.
fn cx_lvalue(c: &Compiler, kind: u8) -> u8 {
    if kind == KIND_OPTIONAL {
        operand(c, 0).flags & NF_LVALUE
    } else {
        NF_LVALUE
    }
}

/// After an element's class: its size is the stride (`Node::k`).
fn cx_elem_size(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    if !nd.cls.has_size || (nd.cls.kind == K_RECORD && nd.cls.decl) {
        return Err(node_err(c, Kind::Incomplete));
    }
    let i = c.i;
    c.expr.nodes[i].k = nd.cls.size;
    let n2 = c.expr.nodes[i];
    finish(c, n2)
}

// ---------------------------------------------------------------------------
// ?:

fn else_node(c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let then = operand_index(c, 0);
    let i = c.i;
    c.expr.nodes[i].b = then as u64;
    finish(c, nd)
}

fn endif(ctx: Ctx<'_>, c: &mut Compiler, nd: Node) -> Result<Outcome, Error> {
    let el = nd.b as usize;
    if el >= MAX_NODES {
        return Err(node_err(c, Kind::BadOperands));
    }
    let then_at = c.expr.nodes[el].b as usize;
    if then_at >= MAX_NODES {
        return Err(node_err(c, Kind::BadOperands));
    }
    let a = c.expr.nodes[then_at];
    let b = operand(c, 0);
    let t = match cond_type(a, b) {
        Ok(t) => t,
        Err(k) => return Err(node_err(c, k)),
    };
    apply_bin(ctx, c, a, b, t)
}

/// The type of `c ? a : b`.
fn cond_type(a: Node, b: Node) -> Result<BinT, Kind> {
    let ac = decay(a.cls);
    let bc = decay(b.cls);
    if is_integral(ac) && is_integral(bc) {
        if too_wide(ac) || too_wide(bc) {
            return Err(Kind::Wide);
        }
        return Ok(int_op(common_int(ac, bc)));
    }
    if is_numeric(ac) && is_numeric(bc) {
        return Ok(float_side(a, b, ac, bc));
    }
    let mut r = NO_BIN;
    if ac.kind == K_PTR && (bc.kind == K_PTR || is_integral(bc)) {
        r.ty = decay_ty(a);
        r.copy = 1;
        return Ok(r);
    }
    if is_integral(ac) && bc.kind == K_PTR {
        r.ty = decay_ty(b);
        r.copy = 2;
        return Ok(r);
    }
    if a.ty == b.ty {
        r.ty = a.ty;
        r.copy = 1;
        return Ok(r);
    }
    Err(Kind::BadOperands)
}

/// Mixed float branches: the wider float operand's type.
fn float_side(a: Node, b: Node, ac: Cls, bc: Cls) -> BinT {
    let mut r = NO_BIN;
    if ac.kind == K_FLOAT && (bc.kind != K_FLOAT || ac.size >= bc.size) {
        r.ty = a.ty;
        r.copy = 1;
    } else {
        r.ty = b.ty;
        r.copy = 2;
    }
    r
}

// ---------------------------------------------------------------------------
// Classification

pub(crate) fn begin_classify(c: &mut Compiler, t: Ty) {
    c.w.cty = t;
    c.w.cstage = CS_START;
    c.w.completed = false;
    c.w.cls = NO_CLS;
}

/// Classifies `c.w.cty` into `c.w.cls`: `None` when done, else the outcome
/// to return (a request).
fn classify(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    match c.w.cstage {
        CS_START => cl_start(ctx, c),
        CS_RESOLVE => cl_resolve(ctx, c),
        CS_COMPLETE => cl_complete(ctx, c),
        CS_TSIZE => cl_tsize(ctx, c),
        CS_ENUM => cl_enum(ctx, c),
        _ => Ok(None),
    }
}

fn cl_start(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    let t = c.w.cty;
    if t.ptr > 0 {
        let mut target = t;
        target.ptr = t.ptr - 1;
        c.w.cls = ptr_cls(target, 0, false);
        return tsize_begin(ctx, c, target);
    }
    if t.prim != P_DIE {
        c.w.cls = prim_cls(t.prim);
        c.w.cstage = CS_DONE;
        return Ok(None);
    }
    c.w.cur = t.die;
    c.w.hops = 0;
    c.w.cstage = CS_RESOLVE;
    cl_resolve(ctx, c)
}

fn cl_resolve(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    match dw::resolve(ctx, c.w.cur, c.w.hops)? {
        dw::Res::Ask(q, r, h) => {
            c.w.cur = r;
            c.w.hops = h;
            Ok(Some(need_unit(c, q, r)))
        }
        dw::Res::Here(v) => cl_view(ctx, c, v),
    }
}

fn cl_view(ctx: Ctx<'_>, c: &mut Compiler, v: dw::View) -> Result<Option<Outcome>, Error> {
    let k = dw::class_of(ctx, v, c.w.cty.dim)?;
    c.w.cls = k;
    if k.kind == K_RECORD && k.decl && !c.w.completed {
        c.w.completed = true;
        c.w.cstage = CS_COMPLETE;
        c.pend = PEND_TYPE;
        return Ok(Some(Outcome::Need(Request::Complete {
            decl: dw::type_ref(v.die),
        })));
    }
    if k.kind == K_PTR || k.kind == K_REF || k.kind == K_ARRAY {
        return tsize_begin(ctx, c, k.target);
    }
    if k.is_enum && v.has_target {
        c.w.cur = v.target;
        c.w.hops = 0;
        c.w.cstage = CS_ENUM;
        return cl_enum(ctx, c);
    }
    c.w.cstage = CS_DONE;
    Ok(None)
}

fn cl_complete(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    if c.got.kind != G_TYPE {
        c.w.cstage = CS_DONE;
        return Ok(None);
    }
    let r = reply_ref(ctx, c, c.got.ty)?;
    c.w.cur = r;
    c.w.hops = 0;
    c.w.cstage = CS_RESOLVE;
    cl_resolve(ctx, c)
}

fn tsize_begin(ctx: Ctx<'_>, c: &mut Compiler, t: Ty) -> Result<Option<Outcome>, Error> {
    if t.ptr > 0 {
        return Ok(set_tsize(c, 8, true));
    }
    if t.prim != P_DIE {
        let p = prim_cls(t.prim);
        return Ok(set_tsize(c, p.size, p.has_size));
    }
    c.w.size = dw::SizeSt {
        cur: t.die,
        dim: t.dim,
        acc: 1,
        hops: 0,
    };
    c.w.cstage = CS_TSIZE;
    cl_tsize(ctx, c)
}

fn cl_tsize(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    match dw::size_step(ctx, c.w.size)? {
        dw::SizeOut::Ask(q, s) => {
            c.w.size = s;
            Ok(Some(need_unit(c, q, s.cur)))
        }
        dw::SizeOut::Done(z, known) => Ok(set_tsize(c, z, known)),
    }
}

fn set_tsize(c: &mut Compiler, z: u64, known: bool) -> Option<Outcome> {
    c.w.cls.tsize = z;
    c.w.cls.has_tsize = known;
    c.w.cstage = CS_DONE;
    if c.w.cls.kind == K_ARRAY && known && !c.w.cls.decl {
        match c.w.cls.count.checked_mul(z) {
            Some(s) => {
                c.w.cls.size = s;
                c.w.cls.has_size = true;
            }
            None => c.w.cls.has_size = false,
        }
    }
    None
}

fn signed_enc(enc: u8) -> bool {
    enc == ldb_fmt::consts::DW_ATE_signed || enc == ldb_fmt::consts::DW_ATE_signed_char
}

fn cl_enum(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Option<Outcome>, Error> {
    match dw::resolve(ctx, c.w.cur, c.w.hops)? {
        dw::Res::Ask(q, r, h) => {
            c.w.cur = r;
            c.w.hops = h;
            Ok(Some(need_unit(c, q, r)))
        }
        dw::Res::Here(v) => {
            if v.tag == DW_TAG_base_type {
                c.w.cls.signed = signed_enc(v.enc);
            }
            c.w.cstage = CS_DONE;
            Ok(None)
        }
    }
}
