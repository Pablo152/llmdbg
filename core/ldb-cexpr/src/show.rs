//! Displaying results and errors.
//!
//! A value whose type is a DWARF DIE is shown by ldb-fmt (`Show::Fmt`):
//! the same text, budget and value handles as `print <name>`. Values of
//! types the expression made up (arithmetic results, comparisons, `&x`,
//! casts to C base types and pointers) are written here, with ldb-fmt's
//! scalar and float printers, in gdb's notation (`42`, `true`, `1.5`,
//! `97 'a'`, `(struct item *) 0x4052a0`).

use crate::consts::*;
use crate::dw::type_ref;
use crate::eval::Value;
use crate::expr::*;
use crate::{Error, Kind};
use ldb_cxx::consts as cxk;
use ldb_fmt::out::{push, push_hex, push_i64, push_str, push_u64, Tok, EMPTY_TOK};
use ldb_fmt::scalar::{push_base, raw_from, Base};
use ldb_fmt::{Loc, Root};

/// How to display a value.
#[derive(Debug, Clone, Copy)]
pub enum Show {
    /// Render this root with ldb-fmt; a `Loc::direct` root reads
    /// `Value::bytes()` (pass them as `Ctx::direct`).
    Fmt(Root),
    /// Write `text`.
    Text,
    /// Write `text`, a space, then render this C-string root with ldb-fmt
    /// (a `char *` the DWARF has no pointer type for).
    TextCstr(Root),
}

fn loc_of(v: &Value) -> Loc {
    if v.in_memory {
        Loc::memory(v.addr)
    } else {
        Loc::direct()
    }
}

/// How to display `v`, the result of evaluating `e`.
pub fn plan(e: &Expr, v: &Value) -> Result<Show, Error> {
    let t = v.ty;
    if t.prim == P_DIE && t.ptr == 0 {
        return die_plan(e, v);
    }
    if v.count > 0 {
        return Err(result_error(e, Kind::Unsupported));
    }
    if v.cls.kind == K_PTR && t.ptr == 1 && char_target(e, t) {
        let p = crate::arith::le(v.bytes(), 0, 8);
        let mut r = Root::new(ldb_fmt::TypeRef::Info(0), Loc::memory(p));
        r.cstr = true;
        return Ok(Show::TextCstr(r));
    }
    Ok(Show::Text)
}

fn result_error(e: &Expr, kind: Kind) -> Error {
    let r = e.result();
    Error {
        kind,
        start: r.start,
        end: r.end,
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

fn die_plan(e: &Expr, v: &Value) -> Result<Show, Error> {
    let t = v.ty;
    if t.dim == 0 {
        let mut r = Root::new(type_ref(t.die), loc_of(v));
        r.count = v.count;
        return Ok(Show::Fmt(r));
    }
    // A row of a multi-dimensional array: the elements, when they are the
    // array's element type.
    let el = v.cls.target;
    if v.cls.kind == K_ARRAY && el.prim == P_DIE && el.ptr == 0 && el.dim == 0 {
        let mut r = Root::new(type_ref(el.die), loc_of(v));
        r.count = v.cls.count;
        return Ok(Show::Fmt(r));
    }
    Err(result_error(e, Kind::SubArray))
}

/// True if a pointer type points to a character type.
fn char_target(e: &Expr, t: Ty) -> bool {
    if t.prim != P_DIE {
        return t.prim == P_CHAR || t.prim == P_SCHAR || t.prim == P_UCHAR;
    }
    let n = name_bytes(e);
    e.name_ptrs == 1
        && (crate::lex::word_is(n, b"char")
            || crate::lex::word_is(n, b"signed char")
            || crate::lex::word_is(n, b"unsigned char"))
}

fn name_bytes(e: &Expr) -> &[u8] {
    let n = if e.name_len <= 64 { e.name_len } else { 64 };
    &e.name[..n]
}

/// Writes the text of a value of a made-up type into `out`; returns its
/// length (cut at the end of `out`).
pub fn text(e: &Expr, v: &Value, out: &mut [u8]) -> usize {
    let t = value_tok(e, v);
    copy_tok(t, out)
}

fn copy_tok(t: Tok, out: &mut [u8]) -> usize {
    let mut i: usize = 0;
    while i < t.n && i < out.len() && i < t.b.len() {
        out[i] = t.b[i];
        i += 1;
    }
    i
}

fn value_tok(e: &Expr, v: &Value) -> Tok {
    match v.cls.kind {
        K_PTR => pointer_tok(e, v),
        K_INT | K_BOOL | K_FLOAT => scalar_tok(v),
        K_FUNC => push_hex(push_str(EMPTY_TOK, b"{function} "), v.addr),
        K_VOID => push_str(EMPTY_TOK, b"void"),
        _ => push_str(EMPTY_TOK, b"<unsupported>"),
    }
}

fn scalar_tok(v: &Value) -> Tok {
    let b = Base {
        enc: v.cls.enc,
        size: v.cls.size,
        ck: v.cls.ck,
        fmt: v.cls.fmt,
        bit_shift: 0,
        bit_size: 0,
    };
    let r = raw_from(v.bytes(), 0, v.cls.size as usize);
    match push_base(EMPTY_TOK, b, r) {
        Ok(t) => t,
        Err(_) => push_str(EMPTY_TOK, b"<unsupported>"),
    }
}

/// `(type *) 0xaddr`.
fn pointer_tok(e: &Expr, v: &Value) -> Tok {
    let p = crate::arith::le(v.bytes(), 0, 8);
    let t0 = push(EMPTY_TOK, b'(');
    let t1 = type_text(e, v.ty, t0);
    push_hex(push_str(t1, b") "), p)
}

/// The name of pointer type `t`.
fn type_text(e: &Expr, t: Ty, tok: Tok) -> Tok {
    if t.prim == P_FUNC && t.ptr == 1 {
        return push_str(tok, b"void (*)()");
    }
    if t.prim == P_DIE && e.name_ptrs == 0 {
        return push_str(tok, name_bytes(e));
    }
    if t.prim == P_DIE {
        return stars_after(push(push_str(tok, name_bytes(e)), b' '), e.name_ptrs);
    }
    stars_after(push(prim_name(tok, t.prim), b' '), t.ptr)
}

fn stars_after(t: Tok, n: u8) -> Tok {
    let mut r = t;
    let mut i: u8 = 0;
    while i < n && i < 32 {
        r = push(r, b'*');
        i += 1;
    }
    r
}

/// The C name of primitive `p`.
pub fn prim_name(t: Tok, p: u8) -> Tok {
    match p {
        P_VOID => push_str(t, b"void"),
        P_BOOL => push_str(t, b"bool"),
        P_CHAR => push_str(t, b"char"),
        P_SCHAR => push_str(t, b"signed char"),
        P_UCHAR => push_str(t, b"unsigned char"),
        P_SHORT => push_str(t, b"short"),
        P_USHORT => push_str(t, b"unsigned short"),
        P_INT | P_EFLAGS => push_str(t, b"int"),
        P_UINT => push_str(t, b"unsigned int"),
        _ => prim_name_more(t, p),
    }
}

fn prim_name_more(t: Tok, p: u8) -> Tok {
    match p {
        P_LONG => push_str(t, b"long"),
        P_ULONG => push_str(t, b"unsigned long"),
        P_LLONG => push_str(t, b"long long"),
        P_ULLONG => push_str(t, b"unsigned long long"),
        P_FLOAT => push_str(t, b"float"),
        P_DOUBLE => push_str(t, b"double"),
        P_LDOUBLE => push_str(t, b"long double"),
        P_WCHAR => push_str(t, b"wchar_t"),
        P_CHAR16 => push_str(t, b"char16_t"),
        P_CHAR32 => push_str(t, b"char32_t"),
        _ => push_str(t, b"void ()"),
    }
}

// ---------------------------------------------------------------------------
// Error messages

/// Writes a gdb-like message for `err` about the expression `text` into
/// `out`; returns its length.
pub fn message(text: &[u8], err: Error, out: &mut [u8]) -> usize {
    let t = message_tok(text, err);
    copy_tok(t, out)
}

/// The text of `err.start..err.end`.
fn part(text: &[u8], err: Error) -> &[u8] {
    let a = err.start as usize;
    let b = err.end as usize;
    if a <= b && b <= text.len() {
        &text[a..b]
    } else {
        &[]
    }
}

/// The last identifier in `s` (a member name at the end of `p->x`).
fn last_name(s: &[u8]) -> &[u8] {
    let mut i = s.len();
    while i > 0 && crate::lex::is_alnum(s[i - 1]) {
        i -= 1;
    }
    &s[i..]
}

fn quoted(t: Tok, s: &[u8]) -> Tok {
    push(push_str(push(t, b'"'), s), b'"')
}

fn message_tok(text: &[u8], err: Error) -> Tok {
    let p = part(text, err);
    let t = EMPTY_TOK;
    match err.kind {
        Kind::NoSymbol => push_str(
            quoted(push_str(t, b"No symbol "), p),
            b" in current context.",
        ),
        Kind::NoType => push_str(quoted(push_str(t, b"No type named "), p), b"."),
        Kind::NoMember => push_str(
            push_str(push_str(t, b"There is no member named "), last_name(p)),
            b".",
        ),
        Kind::Memory => push_hex(push_str(t, b"Cannot access memory at address "), err.aux),
        Kind::Register => push_str(t, b"the register is not available in this frame"),
        Kind::OptimizedOut => unavailable(quoted(t, p), err.aux),
        Kind::DivZero => push_str(t, b"Division by zero"),
        Kind::IndexRange => range_message(push_u64(push_str(t, b"index "), err.aux2), err),
        Kind::IndexNegative => range_message(push_i64(push_str(t, b"index "), err.aux2), err),
        Kind::Corrupt => corrupt_message(t, err),
        Kind::NoValue => no_value(t, err.what),
        Kind::CxxUnsupported => cxx_unsupported(t, err.what, err.aux),
        _ => syntax_message(t, err.kind),
    }
}

// ---------------------------------------------------------------------------
// C++ standard-library objects

/// ` out of range: std::vector of length N`.
fn range_message(t: Tok, err: Error) -> Tok {
    let t1 = kind_name(push_str(t, b" out of range: "), err.what);
    push_u64(push_str(t1, b" of length "), err.aux)
}

/// `std::vector <corrupt:order>: ...`, with ldb-fmt's marker.
fn corrupt_message(t: Tok, err: Error) -> Tok {
    let t1 = push(kind_name(t, err.what), b' ');
    let t2 = corrupt_marker(t1, err.aux2, err.aux);
    push_str(t2, b": its fields are inconsistent, so no element is read")
}

/// `<corrupt:what>` as ldb-fmt writes it.
fn corrupt_marker(t: Tok, what: u64, at: u64) -> Tok {
    let t1 = push_str(t, b"<corrupt:");
    let t2 = match what as u8 {
        cxk::PR_ORDER => push_str(t1, b"order"),
        cxk::PR_ALIGN => push_str(t1, b"align"),
        cxk::PR_CAPACITY => push_str(t1, b"capacity"),
        cxk::PR_NULL => push_str(t1, b"null"),
        cxk::PR_REFCOUNT => push_str(t1, b"refcount"),
        cxk::PR_INDEX => push_u64(push_str(t1, b"index "), at),
        cxk::PR_FLAG => push_str(t1, b"flag"),
        cxk::PR_LINK => push_hex(push_str(t1, b"link@"), at),
        cxk::PR_SIZE => push_str(t1, b"size"),
        cxk::PR_CYCLE => push_hex(push_str(t1, b"cycle@"), at),
        cxk::PR_DEPTH => push_str(t1, b"depth"),
        cxk::PR_LIMIT => push_str(t1, b"limit"),
        cxk::PR_LENGTH => push_str(t1, b"length"),
        _ => push(t1, b'?'),
    };
    push(t2, b'>')
}

fn no_value(t: Tok, what: u8) -> Tok {
    if what == cxk::KIND_OPTIONAL {
        return push_str(t, b"the std::optional has no value (disengaged)");
    }
    push_str(
        kind_name(push_str(t, b"the "), what),
        b" is null: nothing to dereference",
    )
}

/// An operation the container does not have.
fn cxx_unsupported(t: Tok, what: u8, op: u64) -> Tok {
    if op == CXOP_AT {
        return push_str(
            kind_name(
                push_str(t, b"x@n needs contiguous elements, and those of a "),
                what,
            ),
            b" are not: print the elements one by one",
        );
    }
    if op == CXOP_DEREF {
        return no_deref(t, what);
    }
    if ldb_cxx::recog::is_map(what) {
        return push_str(
            kind_name(t, what),
            b": lookup by key is not supported in expressions (print the map to list its entries)",
        );
    }
    push_str(
        kind_name(t, what),
        b" cannot be indexed: [] works on std::vector, std::array, std::span, std::deque, strings and smart pointers (print it to list its elements)",
    )
}

fn no_deref(t: Tok, what: u8) -> Tok {
    if what == cxk::KIND_WEAK {
        return push_str(
            t,
            b"a std::weak_ptr cannot be dereferenced (C++ needs lock()): print it to see its pointer and counts",
        );
    }
    push_str(
        kind_name(t, what),
        b" cannot be dereferenced: * and -> work on std::unique_ptr, std::shared_ptr and std::optional",
    )
}

/// The name of a container kind.
fn kind_name(t: Tok, what: u8) -> Tok {
    match what {
        cxk::KIND_VECTOR => push_str(t, b"std::vector"),
        cxk::KIND_VECBOOL => push_str(t, b"std::vector<bool>"),
        cxk::KIND_STRING => push_str(t, b"std::string"),
        cxk::KIND_STRVIEW => push_str(t, b"std::string_view"),
        cxk::KIND_ARRAY => push_str(t, b"std::array"),
        cxk::KIND_SPAN => push_str(t, b"std::span"),
        cxk::KIND_LIST => push_str(t, b"std::list"),
        cxk::KIND_FLIST => push_str(t, b"std::forward_list"),
        cxk::KIND_DEQUE => push_str(t, b"std::deque"),
        cxk::KIND_MAP => push_str(t, b"std::map"),
        cxk::KIND_MULTIMAP => push_str(t, b"std::multimap"),
        cxk::KIND_SET => push_str(t, b"std::set"),
        cxk::KIND_MULTISET => push_str(t, b"std::multiset"),
        _ => kind_name2(t, what),
    }
}

fn kind_name2(t: Tok, what: u8) -> Tok {
    match what {
        cxk::KIND_UMAP => push_str(t, b"std::unordered_map"),
        cxk::KIND_UMULTIMAP => push_str(t, b"std::unordered_multimap"),
        cxk::KIND_USET => push_str(t, b"std::unordered_set"),
        cxk::KIND_UMULTISET => push_str(t, b"std::unordered_multiset"),
        cxk::KIND_UNIQUE => push_str(t, b"std::unique_ptr"),
        cxk::KIND_SHARED => push_str(t, b"std::shared_ptr"),
        cxk::KIND_WEAK => push_str(t, b"std::weak_ptr"),
        cxk::KIND_OPTIONAL => push_str(t, b"std::optional"),
        cxk::KIND_TUPLE => push_str(t, b"std::tuple"),
        cxk::KIND_VARIANT => push_str(t, b"std::variant"),
        cxk::KIND_FUNCTION => push_str(t, b"std::function"),
        cxk::KIND_ATOMIC => push_str(t, b"std::atomic"),
        cxk::KIND_PAIR => push_str(t, b"std::pair"),
        _ => push_str(t, b"the container"),
    }
}

fn unavailable(t: Tok, why: u64) -> Tok {
    match why as u8 {
        UA_OPTIMIZED_OUT => push_str(t, b" is optimized out here"),
        UA_REGISTER => push_str(t, b" lives in a register not recovered in this frame"),
        UA_ENTRY_VALUE => push_str(t, b" is optimized out (needs its value on entry)"),
        _ => push_str(t, b" is not available here"),
    }
}

fn syntax_message(t: Tok, k: Kind) -> Tok {
    match k {
        Kind::Empty => push_str(t, b"empty expression"),
        Kind::TooLong => push_str(t, b"expression too long (at most 240 bytes)"),
        Kind::BadChar => push_str(t, b"invalid character"),
        Kind::BadNumber => push_str(t, b"invalid number"),
        Kind::NumberTooLarge => push_str(t, b"number out of range"),
        Kind::BadEscape => push_str(t, b"invalid escape sequence"),
        Kind::Unterminated => push_str(t, b"unterminated character or string literal"),
        Kind::UnknownRegister => push_str(
            t,
            b"unknown register (registers: $rax..$r15, $eax.., $rip/$pc, $rsp/$sp, $rbp/$fp, $eflags, $fs_base, $gs_base, $orig_rax)",
        ),
        Kind::ExpectedOperand => push_str(t, b"expected a value here"),
        Kind::ExpectedOperator => push_str(t, b"expected an operator here"),
        Kind::ExpectedMember => push_str(t, b"expected a member name after . or ->"),
        Kind::Unbalanced => push_str(t, b"unbalanced parentheses or brackets"),
        Kind::MissingColon => push_str(t, b"? without :"),
        _ => syntax_message2(t, k),
    }
}

fn syntax_message2(t: Tok, k: Kind) -> Tok {
    match k {
        Kind::Assignment => push_str(
            t,
            b"assignment is not allowed: an expression never changes the target",
        ),
        Kind::IncDec => push_str(
            t,
            b"increment and decrement are not allowed: an expression never changes the target",
        ),
        Kind::Call => push_str(
            t,
            b"function calls are not supported: an expression never runs target code",
        ),
        Kind::MethodCall => push_str(
            t,
            b"method calls are not supported: an expression never runs target code (print the object: a container shows its length and elements, v[i] indexes it)",
        ),
        Kind::Comma => push_str(t, b"the comma operator is not supported"),
        Kind::BadTypeName => push_str(
            t,
            b"unsupported type name (base types, struct/union/enum/class names, typedefs, with * and const)",
        ),
        Kind::TypeAsValue => push_str(t, b"a type name is not a value"),
        Kind::MemberPointer => push_str(t, b"pointers to members are not supported"),
        Kind::DynamicCast => push_str(t, b"dynamic_cast is not supported (use static_cast)"),
        Kind::TooComplex => push_str(t, b"expression too complex"),
        Kind::TooDeep => push_str(t, b"expression nested too deeply"),
        _ => type_message(t, k),
    }
}

fn type_message(t: Tok, k: Kind) -> Tok {
    match k {
        Kind::NotStruct => push_str(t, b"not a structure or union (for a pointer, use ->)"),
        Kind::NotPointer => push_str(t, b"not a pointer or array"),
        Kind::NotLvalue => push_str(t, b"not an object in memory (no address)"),
        Kind::NotScalar => push_str(t, b"not a number or pointer"),
        Kind::NotInteger => push_str(t, b"not an integer"),
        Kind::BadOperands => push_str(t, b"invalid operand types"),
        Kind::VoidValue => push_str(t, b"attempt to use a void value (cast the pointer first)"),
        Kind::Incomplete => push_str(t, b"incomplete type: its size or members are unknown"),
        Kind::FloatArith => push_str(
            t,
            b"floating-point arithmetic is not supported (comparisons and casts are)",
        ),
        Kind::Wide => push_str(t, b"integer arithmetic wider than 64 bits is not supported"),
        Kind::BitfieldAddr => push_str(t, b"cannot take the address of a bit field"),
        Kind::VirtualBase => push_str(t, b"members of virtual base classes are not supported"),
        Kind::StaticMember => push_str(t, b"static member: write Class::name"),
        Kind::SubArray => push_str(t, b"part of a multi-dimensional array: index it further"),
        _ => type_message2(t, k),
    }
}

fn type_message2(t: Tok, k: Kind) -> Tok {
    match k {
        Kind::AtNotLast => push_str(t, b"@ must be the last operation"),
        Kind::AtCount => push_str(t, b"the count after @ must be positive"),
        Kind::BadCast => push_str(t, b"invalid cast"),
        Kind::StringLiteral => push_str(
            t,
            b"string literals are not supported (they would need target memory)",
        ),
        Kind::Unsupported => push_str(t, b"not supported in expressions"),
        Kind::TypeUnavailable => push_str(t, b"type information unavailable"),
        Kind::BadDwarf => push_str(t, b"malformed DWARF"),
        Kind::NotInMemory => push_str(
            t,
            b"the value is not in memory (a register or a computed value)",
        ),
        Kind::Stale => push_str(
            t,
            b"a variable changed since the expression was compiled: compile it again",
        ),
        Kind::OutOfFuel => push_str(t, b"evaluation did not finish"),
        _ => push_str(t, b"internal error in the expression evaluator"),
    }
}
