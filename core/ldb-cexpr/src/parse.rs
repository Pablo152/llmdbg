//! The parser: operator precedence with an explicit operator stack
//! (shunting-yard), writing postfix nodes into the `Expr`. No recursion:
//! one loop reads the tokens; every construct that needs to look ahead
//! (casts, type names, `sizeof`) has its own bounded loop.
//!
//! Short-circuit operators and `?:` become begin/end node pairs whose jump
//! targets are patched when the end is emitted; `sizeof expr` becomes
//! `N_SIZEOF_B`, the operand, `N_SIZEOF_E`, so evaluation can skip the
//! operand.
//!
//! `(name)` followed by `* & + -`, and `sizeof(name)`, are cast or
//! parenthesis depending on whether `name` is a type. Each such place is a
//! candidate, numbered in parsing order; bit i of `Expr::hints` says that
//! candidate i is a type. The compiler parses once with no hints to find the
//! candidates, asks about them, and parses again.

use crate::consts::*;
use crate::expr::*;
use crate::lex::{self, Token};
use crate::{clamp16, err, err0, err_at, Error, Kind};

// Precedences (higher binds tighter).
const PREC_UNARY: u8 = 15;
const PREC_COLON: u8 = 3;
const PREC_QMARK: u8 = 1;

/// An entry of the operator stack.
#[derive(Debug, Clone, Copy)]
struct Op {
    code: u8,
    prec: u8,
    /// The begin node to patch (`&&`, `||`, `?:`, `sizeof`).
    node: usize,
    /// `O_CAST`: the type name; `O_LPAREN`: 1 + type name of a C++ cast.
    a: u64,
    /// Start of the construct's span.
    start: u16,
}

const NO_OP: Op = Op {
    code: 0,
    prec: 0,
    node: 0,
    a: 0,
    start: 0,
};

#[derive(Debug, Clone, Copy)]
struct PState {
    pos: usize,
    /// An operand is expected next.
    operand: bool,
    ops: [Op; MAX_OPS],
    nops: usize,
    /// Spans of the operands on the (static) value stack.
    spans: [Span; MAX_STACK],
    depth: usize,
    /// Candidates met so far.
    cand: usize,
    fin: bool,
    hints: u32,
}

const START: PState = PState {
    pos: 0,
    operand: true,
    ops: [NO_OP; MAX_OPS],
    nops: 0,
    spans: [NO_SPAN; MAX_STACK],
    depth: 0,
    cand: 0,
    fin: false,
    hints: 0,
};

/// Parses `e.src[..e.len]` with `e.hints`, replacing the nodes, identifiers,
/// type names and candidates of `e`.
pub fn parse(e: &mut Expr) -> Result<(), Error> {
    let src = e.src;
    let len = if e.len <= MAX_TEXT { e.len } else { MAX_TEXT };
    reset(e);
    let mut p = START;
    p.hints = e.hints;
    let _end = parse_loop(&src[..len], e, p)?;
    Ok(())
}

fn reset(e: &mut Expr) {
    e.n = 0;
    e.nidents = 0;
    e.ntnames = 0;
    e.ncands = 0;
    e.ncx = 0;
    e.used = e.len;
    e.ready = false;
}

fn parse_loop(src: &[u8], e: &mut Expr, start: PState) -> Result<PState, Error> {
    let mut p = start;
    let mut guard: usize = 0;
    while guard <= src.len() + 1 {
        let t = lex::next(src, p.pos)?;
        p = token(src, e, p, t)?;
        if p.fin {
            return Ok(p);
        }
        guard += 1;
    }
    Err(err0(Kind::TooComplex))
}

fn token(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    if p.operand {
        operand(src, e, p, t)
    } else {
        operator(src, e, p, t)
    }
}

// ---------------------------------------------------------------------------
// Output

fn emit(e: &mut Expr, op: u8, sp: Span, a: u64, b: u64) -> Result<usize, Error> {
    if e.n >= MAX_NODES {
        return Err(err(Kind::TooComplex, sp.start, sp.end));
    }
    let mut nd = NO_NODE;
    nd.op = op;
    nd.start = sp.start;
    nd.end = sp.end;
    nd.a = a;
    nd.b = b;
    e.nodes[e.n] = nd;
    e.n += 1;
    Ok(e.n - 1)
}

/// Sets operand `a` of node `i` (a jump target found later).
fn patch(e: &mut Expr, i: usize, a: u64) {
    if i < MAX_NODES {
        e.nodes[i].a = a;
    }
}

fn span(start: usize, end: usize) -> Span {
    Span {
        start: clamp16(start),
        end: clamp16(end),
    }
}

fn push_span(p: PState, s: Span) -> Result<PState, Error> {
    if p.depth >= MAX_STACK {
        return Err(err(Kind::TooDeep, s.start, s.end));
    }
    let mut r = p;
    r.spans[p.depth] = s;
    r.depth = p.depth + 1;
    Ok(r)
}

fn pop_span(p: PState) -> Result<(PState, Span), Error> {
    if p.depth == 0 || p.depth > MAX_STACK {
        return Err(err0(Kind::ExpectedOperand));
    }
    let mut r = p;
    r.depth = p.depth - 1;
    Ok((r, p.spans[p.depth - 1]))
}

fn push_op(p: PState, o: Op) -> Result<PState, Error> {
    if p.nops >= MAX_OPS {
        return Err(err(Kind::TooDeep, o.start, o.start));
    }
    let mut r = p;
    r.ops[p.nops] = o;
    r.nops = p.nops + 1;
    Ok(r)
}

fn op(code: u8, prec: u8, node: usize, a: u64, start: u16) -> Op {
    Op {
        code,
        prec,
        node,
        a,
        start,
    }
}

// ---------------------------------------------------------------------------
// Operands

fn operand(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    match t.kind {
        T_INT | T_CHAR => leaf(e, p, t, N_NUM, t.v, t.p as u64),
        T_FLOAT => leaf(e, p, t, N_FLOAT, t.v, 0),
        T_STR => leaf(e, p, t, N_STR, 0, 0),
        T_REG => leaf(e, p, t, N_REG, t.v, t.p as u64),
        T_IDENT => ident(e, p, t),
        T_KW => keyword(src, e, p, t),
        T_OP => prefix(src, e, p, t),
        _ => Err(no_operand(e, t)),
    }
}

/// The error for a missing operand at `t` (`Empty` for an empty text).
fn no_operand(e: &Expr, t: Token) -> Error {
    if e.n == 0 && t.kind == T_EOF {
        err_at(Kind::Empty, t.start, t.end)
    } else {
        err_at(Kind::ExpectedOperand, t.start, t.end)
    }
}

/// Emits a leaf for `t`.
fn leaf(e: &mut Expr, p: PState, t: Token, code: u8, a: u64, b: u64) -> Result<PState, Error> {
    let sp = span(t.start, t.end);
    emit(e, code, sp, a, b)?;
    let mut r = push_span(p, sp)?;
    r.operand = false;
    r.pos = t.end;
    Ok(r)
}

fn ident(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let id = intern(e, t.start, t.end)?;
    leaf(e, p, t, N_IDENT, id as u64, 0)
}

/// The identifier with the text `src[s..t]`, added if new.
pub fn intern(e: &mut Expr, s: usize, t: usize) -> Result<usize, Error> {
    let sp = span(s, t);
    let found = find_ident(e, sp);
    if found < e.nidents {
        return Ok(found);
    }
    if e.nidents >= MAX_IDENTS {
        return Err(err(Kind::TooComplex, sp.start, sp.end));
    }
    e.idents[e.nidents] = sp;
    e.ident_kind[e.nidents] = IK_NONE;
    e.nidents += 1;
    Ok(e.nidents - 1)
}

/// The identifier `this` (added after the text if the expression does not
/// name it).
pub fn intern_this(e: &mut Expr) -> Result<usize, Error> {
    let found = find_this(e);
    if found < e.nidents {
        return Ok(found);
    }
    if e.used + 4 > MAX_SRC {
        return Err(err0(Kind::TooComplex));
    }
    let at = e.used;
    e.src[at] = b't';
    e.src[at + 1] = b'h';
    e.src[at + 2] = b'i';
    e.src[at + 3] = b's';
    e.used = at + 4;
    intern(e, at, at + 4)
}

fn find_this(e: &Expr) -> usize {
    let mut i: usize = 0;
    while i < e.nidents && i < MAX_IDENTS {
        if lex::word_is(span_bytes(&e.src, e.idents[i]), b"this") {
            return i;
        }
        i += 1;
    }
    e.nidents
}

/// The index of an identifier spelled like `sp`, or `e.nidents`.
fn find_ident(e: &Expr, sp: Span) -> usize {
    let mut i: usize = 0;
    while i < e.nidents && i < MAX_IDENTS {
        if same_text(&e.src, e.idents[i], sp) {
            return i;
        }
        i += 1;
    }
    e.nidents
}

/// True if two spans of `s` hold the same bytes.
pub fn same_text(s: &[u8], a: Span, b: Span) -> bool {
    lex::word_is(span_bytes(s, a), span_bytes(s, b))
}

fn keyword(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    match t.v {
        KW_TRUE => leaf(e, p, t, N_NUM, 1, P_BOOL as u64),
        KW_FALSE => leaf(e, p, t, N_NUM, 0, P_BOOL as u64),
        KW_NULLPTR => leaf(e, p, t, N_NULL, 0, 0),
        KW_SIZEOF => sizeof(src, e, p, t),
        KW_STATIC_CAST | KW_REINTERPRET_CAST | KW_CONST_CAST => cxx_cast(src, e, p, t),
        KW_DYNAMIC_CAST => Err(err_at(Kind::DynamicCast, t.start, t.end)),
        _ => Err(err_at(Kind::TypeAsValue, t.start, t.end)),
    }
}

fn prefix(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    match t.v {
        TO_PLUS => unary(p, t, N_POS),
        TO_MINUS => unary(p, t, N_NEG),
        TO_NOT => unary(p, t, N_NOT),
        TO_TILDE => unary(p, t, N_BITNOT),
        TO_STAR => unary(p, t, N_DEREF),
        TO_AMP => unary(p, t, N_ADDR),
        TO_LPAREN => paren(src, e, p, t),
        TO_INC | TO_DEC => Err(err_at(Kind::IncDec, t.start, t.end)),
        _ => Err(err_at(Kind::ExpectedOperand, t.start, t.end)),
    }
}

fn unary(p: PState, t: Token, code: u8) -> Result<PState, Error> {
    let mut r = push_op(p, op(code, PREC_UNARY, 0, 0, clamp16(t.start)))?;
    r.pos = t.end;
    Ok(r)
}

// Kinds of a parenthesis.
const PK_EXPR: u8 = 0;
const PK_TYPE: u8 = 1;

/// `(` in operand position: a cast or a parenthesised expression.
fn paren(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let (kind, p1) = paren_kind(src, e, p, t.end, false)?;
    if kind == PK_TYPE {
        let (tn, end) = type_name(src, e, t.end, TO_RPAREN)?;
        let mut r = push_op(p1, op(O_CAST, PREC_UNARY, 0, tn as u64, clamp16(t.start)))?;
        r.pos = end;
        return Ok(r);
    }
    let mut r = push_op(p1, op(O_LPAREN, 0, 0, 0, clamp16(t.start)))?;
    r.pos = t.end;
    Ok(r)
}

/// Is the parenthesis whose contents start at `pos` a type name?
/// `in_sizeof`: right after `sizeof`.
fn paren_kind(
    src: &[u8],
    e: &mut Expr,
    p: PState,
    pos: usize,
    in_sizeof: bool,
) -> Result<(u8, PState), Error> {
    let t1 = lex::next(src, pos)?;
    if is_type_start(t1) {
        return Ok((PK_TYPE, p));
    }
    if t1.kind != T_IDENT {
        return Ok((PK_EXPR, p));
    }
    let (t2, stars) = after_stars(src, t1.end)?;
    if !(t2.kind == T_OP && t2.v == TO_RPAREN) {
        return Ok((PK_EXPR, p));
    }
    if stars > 0 {
        return Ok((PK_TYPE, p));
    }
    if in_sizeof {
        return Ok(candidate(e, p, t1));
    }
    let t3 = lex::next(src, t2.end)?;
    if starts_operand(t3) {
        return Ok((PK_TYPE, p));
    }
    if t3.kind == T_OP && (t3.v == TO_STAR || t3.v == TO_AMP || t3.v == TO_PLUS || t3.v == TO_MINUS)
    {
        return Ok(candidate(e, p, t1));
    }
    Ok((PK_EXPR, p))
}

/// Records candidate name `t` and decides it by the hints.
fn candidate(e: &mut Expr, p: PState, t: Token) -> (u8, PState) {
    let i = p.cand;
    let mut r = p;
    r.cand = p.cand + 1;
    if i >= MAX_CANDS {
        return (PK_EXPR, r);
    }
    e.cands[i] = span(t.start, t.end);
    if e.ncands <= i {
        e.ncands = i + 1;
    }
    if (p.hints >> i) & 1 == 1 {
        (PK_TYPE, r)
    } else {
        (PK_EXPR, r)
    }
}

/// Skips `*`, `&`, `const`, `volatile` after a name: the next other token
/// and how many `*`/`&` were seen.
fn after_stars(src: &[u8], pos: usize) -> Result<(Token, u32), Error> {
    let mut p = pos;
    let mut stars: u32 = 0;
    let mut guard: usize = 0;
    while guard <= src.len() {
        let t = lex::next(src, p)?;
        if t.kind == T_OP && (t.v == TO_STAR || t.v == TO_AMP || t.v == TO_LAND) {
            stars += 1;
        } else if !(t.kind == T_KW && is_qualifier(t.v)) {
            return Ok((t, stars));
        }
        p = t.end;
        guard += 1;
    }
    Err(err0(Kind::TooComplex))
}

fn is_qualifier(v: u64) -> bool {
    v == KW_CONST || v == KW_VOLATILE || v == KW_RESTRICT
}

/// True for the keywords that start a type name.
fn is_type_start(t: Token) -> bool {
    t.kind == T_KW
        && matches!(
            t.v,
            KW_STRUCT
                | KW_UNION
                | KW_ENUM
                | KW_CLASS
                | KW_CONST
                | KW_VOLATILE
                | KW_RESTRICT
                | KW_UNSIGNED
                | KW_SIGNED
                | KW_INT
                | KW_CHAR
                | KW_SHORT
                | KW_LONG
                | KW_FLOAT
                | KW_DOUBLE
                | KW_VOID
                | KW_BOOL
                | KW_WCHAR
                | KW_CHAR16
                | KW_CHAR32
        )
}

/// True for tokens that can start an operand (so `(T)` before them is a
/// cast).
fn starts_operand(t: Token) -> bool {
    match t.kind {
        T_IDENT | T_INT | T_FLOAT | T_CHAR | T_STR | T_REG => true,
        T_KW => !is_type_start(t),
        T_OP => t.v == TO_LPAREN || t.v == TO_NOT || t.v == TO_TILDE,
        _ => false,
    }
}

/// `sizeof expr` or `sizeof(type)`.
fn sizeof(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let t1 = lex::next(src, t.end)?;
    if t1.kind == T_OP && t1.v == TO_LPAREN {
        let (kind, p1) = paren_kind(src, e, p, t1.end, true)?;
        if kind == PK_TYPE {
            return sizeof_type(src, e, p1, t, t1);
        }
        let p2 = sizeof_begin(e, p1, t)?;
        let mut r = push_op(p2, op(O_LPAREN, 0, 0, 0, clamp16(t1.start)))?;
        r.pos = t1.end;
        return Ok(r);
    }
    sizeof_begin(e, p, t)
}

fn sizeof_type(src: &[u8], e: &mut Expr, p: PState, t: Token, lp: Token) -> Result<PState, Error> {
    let (tn, end) = type_name(src, e, lp.end, TO_RPAREN)?;
    let sp = span(t.start, end);
    emit(e, N_SIZEOF_T, sp, tn as u64, 0)?;
    let mut r = push_span(p, sp)?;
    r.operand = false;
    r.pos = end;
    Ok(r)
}

/// Emits `N_SIZEOF_B` and pushes the operator that emits `N_SIZEOF_E`.
fn sizeof_begin(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let b = emit(e, N_SIZEOF_B, span(t.start, t.end), 0, 0)?;
    let mut r = push_op(p, op(O_SIZEOF, PREC_UNARY, b, 0, clamp16(t.start)))?;
    r.pos = t.end;
    Ok(r)
}

/// `static_cast<type>(`: the cast is emitted when the parenthesis closes.
fn cxx_cast(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let lt = lex::next(src, t.end)?;
    if !(lt.kind == T_OP && lt.v == TO_LT) {
        return Err(err_at(Kind::BadTypeName, t.start, lt.end));
    }
    let (tn, end) = type_name(src, e, lt.end, TO_GT)?;
    let lp = lex::next(src, end)?;
    if !(lp.kind == T_OP && lp.v == TO_LPAREN) {
        return Err(err_at(Kind::ExpectedOperand, lp.start, lp.end));
    }
    let a = (tn as u64) + 1;
    let mut r = push_op(p, op(O_LPAREN, 0, 0, a, clamp16(t.start)))?;
    r.pos = lp.end;
    Ok(r)
}

// ---------------------------------------------------------------------------
// Type names

/// A type name being read.
#[derive(Debug, Clone, Copy)]
struct TB {
    unsigned: u8,
    signed: u8,
    short: u8,
    long: u8,
    int: u8,
    char: u8,
    float: u8,
    double: u8,
    void: u8,
    boolean: u8,
    wchar: u8,
    c16: u8,
    c32: u8,
    tag: u8,
    want_name: bool,
    has_name: bool,
    name: Span,
    ptr: u8,
    is_ref: bool,
}

const NO_TB: TB = TB {
    unsigned: 0,
    signed: 0,
    short: 0,
    long: 0,
    int: 0,
    char: 0,
    float: 0,
    double: 0,
    void: 0,
    boolean: 0,
    wchar: 0,
    c16: 0,
    c32: 0,
    tag: TG_NONE,
    want_name: false,
    has_name: false,
    name: NO_SPAN,
    ptr: 0,
    is_ref: false,
};

/// Reads a type name from `pos` up to the token `close`; adds it to the
/// expression's type names. Returns its index and the offset after
/// `close`.
fn type_name(src: &[u8], e: &mut Expr, pos: usize, close: u64) -> Result<(usize, usize), Error> {
    let (b, end) = tname_loop(src, pos, close)?;
    let text_end = if end > pos { end - 1 } else { end };
    let tn = tname_of(b, pos, text_end)?;
    if e.ntnames >= MAX_TNAMES {
        return Err(err_at(Kind::TooComplex, pos, end));
    }
    e.tnames[e.ntnames] = tn;
    e.ntnames += 1;
    Ok((e.ntnames - 1, end))
}

fn tname_loop(src: &[u8], pos: usize, close: u64) -> Result<(TB, usize), Error> {
    let mut b = NO_TB;
    let mut p = pos;
    let mut guard: usize = 0;
    while guard <= src.len() {
        let t = lex::next(src, p)?;
        if t.kind == T_OP && t.v == close && !b.want_name {
            return Ok((b, t.end));
        }
        b = tname_token(b, t)?;
        p = t.end;
        guard += 1;
    }
    Err(err_at(Kind::BadTypeName, pos, p))
}

fn has_base(b: TB) -> bool {
    b.has_name || b.tag != TG_NONE || keyword_count(b) > 0
}

fn keyword_count(b: TB) -> u32 {
    (b.unsigned as u32)
        + (b.signed as u32)
        + (b.short as u32)
        + (b.long as u32)
        + (b.int as u32)
        + (b.char as u32)
        + (b.float as u32)
        + (b.double as u32)
        + (b.void as u32)
        + (b.boolean as u32)
        + (b.wchar as u32)
        + (b.c16 as u32)
        + (b.c32 as u32)
}

fn tname_token(b: TB, t: Token) -> Result<TB, Error> {
    let bad = err_at(Kind::BadTypeName, t.start, t.end);
    if b.want_name {
        if t.kind != T_IDENT {
            return Err(bad);
        }
        let mut r = b;
        r.want_name = false;
        r.has_name = true;
        r.name = span(t.start, t.end);
        return Ok(r);
    }
    match t.kind {
        T_KW => tname_keyword(b, t),
        T_IDENT => {
            if has_base(b) || b.ptr > 0 {
                return Err(bad);
            }
            let mut r = b;
            r.has_name = true;
            r.name = span(t.start, t.end);
            Ok(r)
        }
        T_OP => tname_op(b, t),
        _ => Err(bad),
    }
}

fn tname_op(b: TB, t: Token) -> Result<TB, Error> {
    if !has_base(b) || b.is_ref {
        return Err(err_at(Kind::BadTypeName, t.start, t.end));
    }
    let mut r = b;
    match t.v {
        TO_STAR => {
            if b.ptr >= 8 {
                return Err(err_at(Kind::BadTypeName, t.start, t.end));
            }
            r.ptr = b.ptr + 1;
        }
        TO_AMP | TO_LAND => r.is_ref = true,
        _ => return Err(err_at(Kind::BadTypeName, t.start, t.end)),
    }
    Ok(r)
}

fn tname_keyword(b: TB, t: Token) -> Result<TB, Error> {
    if is_qualifier(t.v) {
        return Ok(b);
    }
    if b.ptr > 0 || b.has_name || b.tag != TG_NONE {
        return Err(err_at(Kind::BadTypeName, t.start, t.end));
    }
    let mut r = b;
    match t.v {
        KW_STRUCT => r = tagged(b, TG_STRUCT),
        KW_UNION => r = tagged(b, TG_UNION),
        KW_ENUM => r = tagged(b, TG_ENUM),
        KW_CLASS => r = tagged(b, TG_CLASS),
        KW_UNSIGNED => r.unsigned = b.unsigned + 1,
        KW_SIGNED => r.signed = b.signed + 1,
        KW_SHORT => r.short = b.short + 1,
        KW_LONG => r.long = b.long + 1,
        KW_INT => r.int = b.int + 1,
        KW_CHAR => r.char = b.char + 1,
        KW_FLOAT => r.float = b.float + 1,
        KW_DOUBLE => r.double = b.double + 1,
        KW_VOID => r.void = b.void + 1,
        KW_BOOL => r.boolean = b.boolean + 1,
        KW_WCHAR => r.wchar = b.wchar + 1,
        KW_CHAR16 => r.c16 = b.c16 + 1,
        KW_CHAR32 => r.c32 = b.c32 + 1,
        _ => return Err(err_at(Kind::BadTypeName, t.start, t.end)),
    }
    if keyword_count(r) > 4 {
        return Err(err_at(Kind::BadTypeName, t.start, t.end));
    }
    Ok(r)
}

fn tagged(b: TB, tag: u8) -> TB {
    let mut r = b;
    r.tag = tag;
    r.want_name = true;
    r
}

/// The finished type name (`pos..end` its text, for errors).
fn tname_of(b: TB, pos: usize, end: usize) -> Result<TName, Error> {
    if b.has_name {
        if keyword_count(b) > 0 {
            return Err(err_at(Kind::BadTypeName, pos, end));
        }
        return Ok(TName {
            prim: P_DIE,
            tag: b.tag,
            name: b.name,
            ptr: b.ptr,
            is_ref: b.is_ref,
        });
    }
    let p = prim_of(b);
    if p == P_DIE {
        return Err(err_at(Kind::BadTypeName, pos, end));
    }
    Ok(TName {
        prim: p,
        tag: TG_NONE,
        name: NO_SPAN,
        ptr: b.ptr,
        is_ref: b.is_ref,
    })
}

/// The primitive type a list of keywords names, `P_DIE` if none.
fn prim_of(b: TB) -> u8 {
    let others = keyword_count(b) - (b.unsigned + b.signed) as u32;
    if b.unsigned + b.signed > 1 {
        return P_DIE;
    }
    if b.void + b.boolean + b.wchar + b.c16 + b.c32 + b.float > 0 {
        return lone_prim(b, others);
    }
    if b.double > 0 {
        return double_prim(b);
    }
    if b.char > 0 {
        return char_prim(b, others);
    }
    int_prim(b)
}

/// `void`, `bool`, `wchar_t`, `char16_t`, `char32_t`, `float`: alone.
fn lone_prim(b: TB, others: u32) -> u8 {
    if others > 1 || b.unsigned + b.signed > 0 {
        return P_DIE;
    }
    if b.void > 0 {
        return P_VOID;
    }
    if b.boolean > 0 {
        return P_BOOL;
    }
    if b.wchar > 0 {
        return P_WCHAR;
    }
    if b.c16 > 0 {
        return P_CHAR16;
    }
    if b.c32 > 0 {
        return P_CHAR32;
    }
    P_FLOAT
}

fn double_prim(b: TB) -> u8 {
    if b.unsigned + b.signed + b.short + b.int + b.char > 0 || b.double > 1 || b.long > 1 {
        return P_DIE;
    }
    if b.long == 1 {
        P_LDOUBLE
    } else {
        P_DOUBLE
    }
}

fn char_prim(b: TB, others: u32) -> u8 {
    if others > 1 {
        return P_DIE;
    }
    if b.unsigned > 0 {
        P_UCHAR
    } else if b.signed > 0 {
        P_SCHAR
    } else {
        P_CHAR
    }
}

fn int_prim(b: TB) -> u8 {
    if b.int > 1 || (b.short > 0 && b.long > 0) || b.short > 1 || b.long > 2 {
        return P_DIE;
    }
    let u = b.unsigned > 0;
    if b.short > 0 {
        return if u { P_USHORT } else { P_SHORT };
    }
    if b.long == 2 {
        return if u { P_ULLONG } else { P_LLONG };
    }
    if b.long == 1 {
        return if u { P_ULONG } else { P_LONG };
    }
    if b.int + b.unsigned + b.signed == 0 {
        return P_DIE;
    }
    if u {
        P_UINT
    } else {
        P_INT
    }
}

// ---------------------------------------------------------------------------
// Operators

fn operator(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    match t.kind {
        T_OP => operator_op(src, e, p, t),
        T_EOF => finish(e, p),
        _ => Err(err_at(Kind::ExpectedOperator, t.start, t.end)),
    }
}

fn operator_op(src: &[u8], e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    match t.v {
        TO_DOT => member(src, e, p, t, N_MEMBER),
        TO_ARROW => member(src, e, p, t, N_ARROW),
        TO_LBRACK => {
            let mut r = push_op(p, op(O_LBRACK, 0, 0, 0, clamp16(t.start)))?;
            r.operand = true;
            r.pos = t.end;
            Ok(r)
        }
        TO_RBRACK => close_bracket(e, p, t),
        TO_RPAREN => close_paren(e, p, t),
        TO_QUEST => question(e, p, t),
        TO_COLON => colon(e, p, t),
        TO_LPAREN => Err(call_error(e, p, t)),
        TO_ASSIGN => Err(err_at(Kind::Assignment, t.start, t.end)),
        TO_INC | TO_DEC => Err(err_at(Kind::IncDec, t.start, t.end)),
        TO_COMMA => Err(err_at(Kind::Comma, t.start, t.end)),
        TO_MEMPTR => Err(err_at(Kind::MemberPointer, t.start, t.end)),
        _ => binary(e, p, t),
    }
}

/// `f(` is a call; `x.m(` and `p->m(` (the operand before `(` is the member
/// node just emitted) a method call, about the object and the name.
fn call_error(e: &Expr, p: PState, t: Token) -> Error {
    if e.n == 0 || e.n > MAX_NODES || p.depth == 0 || p.depth > MAX_STACK {
        return err_at(Kind::Call, t.start, t.end);
    }
    let last = e.nodes[e.n - 1];
    let top = p.spans[p.depth - 1];
    if (last.op == N_MEMBER || last.op == N_ARROW) && last.start == top.start && last.end == top.end
    {
        return err_at(Kind::MethodCall, last.start as usize, t.end);
    }
    err_at(Kind::Call, t.start, t.end)
}

/// The node and precedence of a binary operator token (0 if it is none).
fn bin_of(v: u64) -> (u8, u8) {
    match v {
        TO_STAR => (N_MUL, 14),
        TO_SLASH => (N_DIV, 14),
        TO_PCT => (N_MOD, 14),
        TO_PLUS => (N_ADD, 13),
        TO_MINUS => (N_SUB, 13),
        TO_AT => (N_AT, 12),
        TO_SHL => (N_SHL, 11),
        TO_SHR => (N_SHR, 11),
        TO_LT => (N_LT, 10),
        TO_GT => (N_GT, 10),
        TO_LE => (N_LE, 10),
        TO_GE => (N_GE, 10),
        TO_EQ => (N_EQ, 9),
        TO_NE => (N_NE, 9),
        TO_AMP => (N_BAND, 8),
        TO_CARET => (N_BXOR, 7),
        TO_PIPE => (N_BOR, 6),
        TO_LAND => (N_LAND_E, 5),
        TO_LOR => (N_LOR_E, 4),
        _ => (0, 0),
    }
}

fn binary(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let (code, prec) = bin_of(t.v);
    if code == 0 {
        return Err(err_at(Kind::ExpectedOperator, t.start, t.end));
    }
    let p1 = pop_while(e, p, prec)?;
    let p2 = if code == N_LAND_E || code == N_LOR_E {
        short_circuit(e, p1, code, prec)?
    } else {
        push_op(p1, op(code, prec, 0, 0, 0))?
    };
    let mut r = p2;
    r.operand = true;
    r.pos = t.end;
    Ok(r)
}

/// After the left operand of `&&`/`||`: emits the begin node.
fn short_circuit(e: &mut Expr, p: PState, code: u8, prec: u8) -> Result<PState, Error> {
    let (p1, left) = pop_span(p)?;
    let b = if code == N_LAND_E { N_LAND_B } else { N_LOR_B };
    let i = emit(e, b, left, 0, 0)?;
    push_op(p1, op(code, prec, i, 0, left.start))
}

/// Pops and emits the operators of precedence at least `min`.
fn pop_while(e: &mut Expr, p: PState, min: u8) -> Result<PState, Error> {
    let mut r = p;
    while r.nops > 0 && r.nops <= MAX_OPS {
        let top = r.ops[r.nops - 1];
        if top.prec < min || top.prec == 0 || top.code == O_QMARK {
            return Ok(r);
        }
        r.nops -= 1;
        r = emit_op(e, r, top)?;
    }
    Ok(r)
}

/// Pops and emits operators down to the marker `code` (removed too); other
/// markers on the way are an error.
fn pop_until(e: &mut Expr, p: PState, code: u8, at: Token) -> Result<(PState, Op), Error> {
    let mut r = p;
    while r.nops > 0 && r.nops <= MAX_OPS {
        let top = r.ops[r.nops - 1];
        r.nops -= 1;
        if top.code == code {
            return Ok((r, top));
        }
        r = emit_op(e, r, top)?;
    }
    Err(err_at(Kind::Unbalanced, at.start, at.end))
}

/// Emits the node(s) of an operator taken off the stack.
fn emit_op(e: &mut Expr, p: PState, o: Op) -> Result<PState, Error> {
    match o.code {
        N_NEG | N_POS | N_NOT | N_BITNOT | N_DEREF | N_ADDR => emit_unary(e, p, o, o.code, 0),
        O_CAST => emit_unary(e, p, o, N_CAST, o.a),
        O_SIZEOF => {
            let r = emit_unary(e, p, o, N_SIZEOF_E, 0)?;
            patch(e, o.node, (e.n - 1) as u64);
            Ok(r)
        }
        N_LAND_E | N_LOR_E => {
            let r = emit_unary(e, p, o, o.code, 0)?;
            patch(e, o.node, e.n as u64);
            Ok(r)
        }
        O_COLON => {
            let r = emit_unary(e, p, o, N_ENDIF, o.node as u64)?;
            // `emit_unary` puts the operand in `a`; ENDIF keeps its ELSE in `b`.
            set_endif(e, o.node);
            patch(e, o.node, e.n as u64);
            Ok(r)
        }
        O_QMARK => Err(err(Kind::MissingColon, o.start, o.start)),
        O_LPAREN | O_LBRACK => Err(err(Kind::Unbalanced, o.start, o.start)),
        _ => emit_binary(e, p, o.code),
    }
}

/// Moves the ELSE index of the ENDIF just emitted from `a` to `b`.
fn set_endif(e: &mut Expr, else_at: usize) {
    if e.n > 0 && e.n <= MAX_NODES {
        e.nodes[e.n - 1].b = else_at as u64;
        e.nodes[e.n - 1].a = 0;
    }
}

/// A unary node over the top operand; its span runs from the operator.
fn emit_unary(e: &mut Expr, p: PState, o: Op, code: u8, a: u64) -> Result<PState, Error> {
    let (p1, s) = pop_span(p)?;
    let start = if o.start < s.start { o.start } else { s.start };
    let sp = Span { start, end: s.end };
    emit(e, code, sp, a, 0)?;
    push_span(p1, sp)
}

fn emit_binary(e: &mut Expr, p: PState, code: u8) -> Result<PState, Error> {
    let (p1, right) = pop_span(p)?;
    let (p2, left) = pop_span(p1)?;
    let sp = Span {
        start: left.start,
        end: right.end,
    };
    emit(e, code, sp, 0, 0)?;
    push_span(p2, sp)
}

/// `.name` or `->name`.
fn member(src: &[u8], e: &mut Expr, p: PState, t: Token, code: u8) -> Result<PState, Error> {
    let t2 = lex::next(src, t.end)?;
    if t2.kind != T_IDENT {
        return Err(err_at(Kind::ExpectedMember, t.start, t2.end));
    }
    let (p1, s) = pop_span(p)?;
    let sp = Span {
        start: s.start,
        end: clamp16(t2.end),
    };
    emit(e, code, sp, t2.start as u64, t2.end as u64)?;
    let mut r = push_span(p1, sp)?;
    r.pos = t2.end;
    Ok(r)
}

fn close_bracket(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let (p1, _lb) = pop_until(e, p, O_LBRACK, t)?;
    let (p2, index) = pop_span(p1)?;
    let (p3, base) = pop_span(p2)?;
    let _ = index;
    let sp = Span {
        start: base.start,
        end: clamp16(t.end),
    };
    emit(e, N_INDEX, sp, 0, 0)?;
    let mut r = push_span(p3, sp)?;
    r.pos = t.end;
    Ok(r)
}

fn close_paren(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let (p1, lp) = pop_until(e, p, O_LPAREN, t)?;
    let (p2, s) = pop_span(p1)?;
    let sp = Span {
        start: lp.start,
        end: clamp16(t.end),
    };
    let _ = s;
    if lp.a > 0 {
        emit(e, N_CAST, sp, lp.a - 1, 0)?;
    }
    let mut r = push_span(p2, sp)?;
    r.pos = t.end;
    Ok(r)
}

fn question(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let p1 = pop_while(e, p, PREC_COLON + 1)?;
    let (p2, cond) = pop_span(p1)?;
    let i = emit(e, N_COND, cond, 0, 0)?;
    let mut r = push_op(p2, op(O_QMARK, PREC_QMARK, i, 0, cond.start))?;
    r.operand = true;
    r.pos = t.end;
    Ok(r)
}

fn colon(e: &mut Expr, p: PState, t: Token) -> Result<PState, Error> {
    let (p1, q) = pop_until_qmark(e, p, t)?;
    let (p2, then) = pop_span(p1)?;
    let i = emit(e, N_ELSE, then, 0, 0)?;
    patch(e, q.node, e.n as u64);
    let mut r = push_op(p2, op(O_COLON, PREC_COLON, i, 0, q.start))?;
    r.operand = true;
    r.pos = t.end;
    Ok(r)
}

/// Pops down to the `?` a `:` belongs to.
fn pop_until_qmark(e: &mut Expr, p: PState, at: Token) -> Result<(PState, Op), Error> {
    let mut r = p;
    while r.nops > 0 && r.nops <= MAX_OPS {
        let top = r.ops[r.nops - 1];
        if top.code == O_QMARK {
            r.nops -= 1;
            return Ok((r, top));
        }
        if top.code == O_LPAREN || top.code == O_LBRACK {
            return Err(err_at(Kind::ExpectedOperator, at.start, at.end));
        }
        r.nops -= 1;
        r = emit_op(e, r, top)?;
    }
    Err(err_at(Kind::ExpectedOperator, at.start, at.end))
}

/// End of the text: pops everything; exactly one value must remain.
fn finish(e: &mut Expr, p: PState) -> Result<PState, Error> {
    let r = pop_all(e, p)?;
    if r.depth != 1 {
        return Err(err0(Kind::ExpectedOperand));
    }
    let mut f = r;
    f.fin = true;
    Ok(f)
}

fn pop_all(e: &mut Expr, p: PState) -> Result<PState, Error> {
    let mut r = p;
    while r.nops > 0 && r.nops <= MAX_OPS {
        let top = r.ops[r.nops - 1];
        r.nops -= 1;
        r = emit_op(e, r, top)?;
    }
    Ok(r)
}
