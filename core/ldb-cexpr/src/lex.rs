//! The tokenizer: one token at a time from a byte offset.
//!
//! Identifiers include C++ qualification (`ns::Class::member`, `::x`) when
//! written without spaces. Numbers carry their value and C type; floating
//! literals only their span (the checker converts them). Every function
//! is total over any input: offsets are checked, numbers overflow into an
//! error.

use crate::consts::*;
use crate::{err_at, Error, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// `T_*`.
    pub kind: u8,
    pub start: usize,
    pub end: usize,
    /// `T_INT`, `T_CHAR`: the value; `T_OP`: `TO_*`; `T_KW`: `KW_*`;
    /// `T_REG`: the register (`REG_*` / DWARF number); `T_FLOAT`: the
    /// suffix (`FS_*`).
    pub v: u64,
    /// `T_INT`, `T_CHAR`: the type (`P_*`); `T_REG`: the kind (`RG_*`).
    pub p: u8,
}

fn tok(kind: u8, start: usize, end: usize, v: u64, p: u8) -> Token {
    Token {
        kind,
        start,
        end,
        v,
        p,
    }
}

/// The byte at `i`, or 0 past the end.
pub fn at(src: &[u8], i: usize) -> u8 {
    if i < src.len() {
        src[i]
    } else {
        0
    }
}

pub fn is_alpha(c: u8) -> bool {
    (c >= b'a' && c <= b'z') || (c >= b'A' && c <= b'Z') || c == b'_'
}

pub fn is_digit(c: u8) -> bool {
    c >= b'0' && c <= b'9'
}

pub fn is_alnum(c: u8) -> bool {
    is_alpha(c) || is_digit(c)
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

/// The offset of the first non-space byte at or after `pos`.
pub fn skip_ws(src: &[u8], pos: usize) -> usize {
    let mut i = pos;
    while i < src.len() && is_space(src[i]) {
        i += 1;
    }
    i
}

/// The token at or after `pos`.
pub fn next(src: &[u8], pos: usize) -> Result<Token, Error> {
    let s = skip_ws(src, pos);
    if s >= src.len() {
        return Ok(tok(T_EOF, s, s, 0, 0));
    }
    dispatch(src, s, src[s])
}

fn dispatch(src: &[u8], s: usize, c: u8) -> Result<Token, Error> {
    if is_alpha(c) {
        return Ok(ident(src, s));
    }
    if is_digit(c) {
        return number(src, s);
    }
    match c {
        b'.' => dot(src, s),
        b'\'' => char_lit(src, s),
        b'"' => str_lit(src, s),
        b'$' => register(src, s),
        b':' => colon(src, s),
        _ => punct(src, s, c),
    }
}

// ---------------------------------------------------------------------------
// Identifiers and keywords

/// The end of the (possibly qualified) identifier starting at `s`.
fn ident_end(src: &[u8], s: usize) -> usize {
    let mut i = s;
    while i < src.len() {
        if is_alnum(src[i]) {
            i += 1;
        } else if src[i] == b':' && at(src, i + 1) == b':' && is_alpha(at(src, i + 2)) {
            i += 2;
        } else {
            return i;
        }
    }
    i
}

fn ident(src: &[u8], s: usize) -> Token {
    let e = ident_end(src, s);
    let kw = keyword(&src[s..e]);
    if kw == 0 {
        tok(T_IDENT, s, e, 0, 0)
    } else {
        tok(T_KW, s, e, kw, 0)
    }
}

/// True if `w` is exactly `lit`.
pub fn word_is(w: &[u8], lit: &[u8]) -> bool {
    if w.len() != lit.len() {
        return false;
    }
    same_bytes(w, lit)
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    let mut i: usize = 0;
    while i < a.len() && i < b.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The keyword `w` is (`KW_*`), or 0.
pub fn keyword(w: &[u8]) -> u64 {
    match w.len() {
        3 => kw3(w),
        4 => kw4(w),
        5 => kw5(w),
        6 => kw6(w),
        7 => kw7(w),
        8 => kw8(w),
        10 => kw10(w),
        11 => kw11(w),
        12 => kw12(w),
        16 => kw16(w),
        _ => 0,
    }
}

fn kw3(w: &[u8]) -> u64 {
    if word_is(w, b"int") {
        KW_INT
    } else {
        0
    }
}

fn kw4(w: &[u8]) -> u64 {
    match w[0] {
        b'c' => pick(w, b"char", KW_CHAR),
        b'l' => pick(w, b"long", KW_LONG),
        b'v' => pick(w, b"void", KW_VOID),
        b'b' => pick(w, b"bool", KW_BOOL),
        b'e' => pick(w, b"enum", KW_ENUM),
        b't' => pick(w, b"true", KW_TRUE),
        _ => 0,
    }
}

fn kw5(w: &[u8]) -> u64 {
    match w[0] {
        b's' => pick(w, b"short", KW_SHORT),
        b'f' => {
            if word_is(w, b"float") {
                KW_FLOAT
            } else {
                pick(w, b"false", KW_FALSE)
            }
        }
        b'u' => pick(w, b"union", KW_UNION),
        b'c' => {
            if word_is(w, b"const") {
                KW_CONST
            } else {
                pick(w, b"class", KW_CLASS)
            }
        }
        b'_' => pick(w, b"_Bool", KW_BOOL),
        _ => 0,
    }
}

fn kw6(w: &[u8]) -> u64 {
    match w[1] {
        b'i' => {
            if word_is(w, b"sizeof") {
                KW_SIZEOF
            } else {
                pick(w, b"signed", KW_SIGNED)
            }
        }
        b't' => pick(w, b"struct", KW_STRUCT),
        b'o' => pick(w, b"double", KW_DOUBLE),
        _ => 0,
    }
}

fn kw7(w: &[u8]) -> u64 {
    if word_is(w, b"nullptr") {
        KW_NULLPTR
    } else {
        pick(w, b"wchar_t", KW_WCHAR)
    }
}

fn kw8(w: &[u8]) -> u64 {
    match w[0] {
        b'u' => pick(w, b"unsigned", KW_UNSIGNED),
        b'v' => pick(w, b"volatile", KW_VOLATILE),
        b'r' => pick(w, b"restrict", KW_RESTRICT),
        b'c' => {
            if word_is(w, b"char16_t") {
                KW_CHAR16
            } else {
                pick(w, b"char32_t", KW_CHAR32)
            }
        }
        _ => 0,
    }
}

fn kw10(w: &[u8]) -> u64 {
    pick(w, b"const_cast", KW_CONST_CAST)
}

fn kw11(w: &[u8]) -> u64 {
    pick(w, b"static_cast", KW_STATIC_CAST)
}

fn kw12(w: &[u8]) -> u64 {
    pick(w, b"dynamic_cast", KW_DYNAMIC_CAST)
}

fn kw16(w: &[u8]) -> u64 {
    pick(w, b"reinterpret_cast", KW_REINTERPRET_CAST)
}

fn pick(w: &[u8], lit: &[u8], kw: u64) -> u64 {
    if word_is(w, lit) {
        kw
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Numbers

/// The end of the run of bytes at `s` for which `digit_value` is below
/// `base` (any alphanumeric byte is part of the number, valid or not).
fn alnum_end(src: &[u8], s: usize) -> usize {
    let mut i = s;
    while i < src.len() && is_alnum(src[i]) {
        i += 1;
    }
    i
}

/// The end of a malformed number: letters, digits and dots.
fn number_end(src: &[u8], s: usize) -> usize {
    let mut i = s;
    while i < src.len() && (is_alnum(src[i]) || src[i] == b'.') {
        i += 1;
    }
    i
}

fn digits_end(src: &[u8], s: usize) -> usize {
    let mut i = s;
    while i < src.len() && is_digit(src[i]) {
        i += 1;
    }
    i
}

fn digit_value(c: u8) -> u64 {
    if is_digit(c) {
        (c - b'0') as u64
    } else if c >= b'a' && c <= b'f' {
        (c - b'a') as u64 + 10
    } else if c >= b'A' && c <= b'F' {
        (c - b'A') as u64 + 10
    } else {
        99
    }
}

/// The value of the digits `src[s..e]` in `base`.
fn accumulate(src: &[u8], s: usize, e: usize, base: u64) -> Result<u64, Error> {
    let mut v: u64 = 0;
    let mut i = s;
    while i < e && i < src.len() {
        let d = digit_value(src[i]);
        if d >= base {
            return Err(err_at(Kind::BadNumber, s, e));
        }
        v = match v.checked_mul(base) {
            Some(x) => match x.checked_add(d) {
                Some(y) => y,
                None => return Err(err_at(Kind::NumberTooLarge, s, e)),
            },
            None => return Err(err_at(Kind::NumberTooLarge, s, e)),
        };
        i += 1;
    }
    Ok(v)
}

fn number(src: &[u8], s: usize) -> Result<Token, Error> {
    let c1 = at(src, s + 1);
    if src[s] == b'0' && (c1 == b'x' || c1 == b'X') {
        return based(src, s, s + 2, 16);
    }
    if src[s] == b'0' && (c1 == b'b' || c1 == b'B') {
        return based(src, s, s + 2, 2);
    }
    let e = digits_end(src, s);
    let c = at(src, e);
    if c == b'.' || c == b'e' || c == b'E' {
        return float_lit(src, s);
    }
    if src[s] == b'0' && e > s + 1 {
        return integer(src, s, s + 1, e, 8);
    }
    integer(src, s, s, e, 10)
}

/// A hexadecimal or binary integer: digits from `d`.
fn based(src: &[u8], s: usize, d: usize, base: u64) -> Result<Token, Error> {
    let e = digits_or_hex_end(src, d, base);
    if e == d {
        return Err(err_at(Kind::BadNumber, s, alnum_end(src, s)));
    }
    integer(src, s, d, e, base)
}

fn digits_or_hex_end(src: &[u8], d: usize, base: u64) -> usize {
    let mut i = d;
    while i < src.len() && digit_value(src[i]) < base {
        i += 1;
    }
    i
}

/// An integer literal: digits `src[d..e]`, then a suffix.
fn integer(src: &[u8], s: usize, d: usize, e: usize, base: u64) -> Result<Token, Error> {
    let v = match accumulate(src, d, e, base) {
        Ok(v) => v,
        Err(x) => return Err(err_at(x.kind, s, e)),
    };
    let (u, l, end) = int_suffix(src, e);
    if is_alnum(at(src, end)) || at(src, end) == b'.' || l > 2 {
        return Err(err_at(Kind::BadNumber, s, alnum_end(src, s)));
    }
    let p = int_prim(v, base == 10, u, l);
    if p == P_DIE {
        return Err(err_at(Kind::NumberTooLarge, s, end));
    }
    Ok(tok(T_INT, s, end, v, p))
}

/// The suffix at `e`: (unsigned, number of `l`s, end).
fn int_suffix(src: &[u8], e: usize) -> (bool, u8, usize) {
    let mut u = false;
    let mut l: u8 = 0;
    let mut i = e;
    while i < src.len() && i < e + 4 {
        let c = src[i];
        if (c == b'u' || c == b'U') && !u {
            u = true;
        } else if c == b'l' || c == b'L' {
            l += 1;
        } else {
            return (u, l, i);
        }
        i += 1;
    }
    (u, l, i)
}

/// The type of an integer literal of value `v` (C11 6.4.4.1, LP64; a
/// decimal literal too large for `long` is `unsigned long`, as gdb takes
/// it). `P_DIE` if none fits.
pub fn int_prim(v: u64, decimal: bool, u: bool, l: u8) -> u8 {
    if u {
        return if l == 0 && v <= 0xffff_ffff {
            P_UINT
        } else {
            P_ULONG
        };
    }
    if l == 0 && v <= 0x7fff_ffff {
        return P_INT;
    }
    if l == 0 && !decimal && v <= 0xffff_ffff {
        return P_UINT;
    }
    if v <= 0x7fff_ffff_ffff_ffff {
        return P_LONG;
    }
    P_ULONG
}

/// A decimal floating literal starting at `s`: digits, `.`, digits, an
/// optional exponent, an optional `f`/`l` suffix.
fn float_lit(src: &[u8], s: usize) -> Result<Token, Error> {
    let e1 = digits_end(src, s);
    let e2 = if at(src, e1) == b'.' {
        digits_end(src, e1 + 1)
    } else {
        e1
    };
    let e3 = exponent_end(src, e2);
    if e3 == 0 {
        return Err(err_at(Kind::BadNumber, s, alnum_end(src, e2)));
    }
    float_suffix(src, s, e3)
}

/// The end of an optional exponent at `e` (`e`/`E`, sign, digits); 0 if
/// it is malformed.
fn exponent_end(src: &[u8], e: usize) -> usize {
    let c = at(src, e);
    if c != b'e' && c != b'E' {
        return e;
    }
    let sign = at(src, e + 1);
    let d = if sign == b'+' || sign == b'-' {
        e + 2
    } else {
        e + 1
    };
    let end = digits_end(src, d);
    if end == d {
        0
    } else {
        end
    }
}

fn suffix_of(c: u8, e: usize) -> (u64, usize) {
    match c {
        b'f' | b'F' => (FS_FLOAT, e + 1),
        b'l' | b'L' => (FS_LONG, e + 1),
        _ => (FS_DOUBLE, e),
    }
}

fn float_suffix(src: &[u8], s: usize, e: usize) -> Result<Token, Error> {
    let (suf, end) = suffix_of(at(src, e), e);
    if is_alnum(at(src, end)) || at(src, end) == b'.' {
        return Err(err_at(Kind::BadNumber, s, number_end(src, end)));
    }
    Ok(tok(T_FLOAT, s, end, suf, 0))
}

// ---------------------------------------------------------------------------
// Character and string literals

/// The value of the character (or escape) at `p` inside a literal, and the
/// offset after it.
pub fn char_at(src: &[u8], p: usize) -> Result<(u64, usize), Error> {
    let c = at(src, p);
    if p >= src.len() || c == b'\n' {
        return Err(err_at(Kind::Unterminated, p, p));
    }
    if c != b'\\' {
        return Ok((c as u64, p + 1));
    }
    escape(src, p)
}

fn escape(src: &[u8], p: usize) -> Result<(u64, usize), Error> {
    let c = at(src, p + 1);
    match c {
        b'n' => Ok((10, p + 2)),
        b't' => Ok((9, p + 2)),
        b'r' => Ok((13, p + 2)),
        b'a' => Ok((7, p + 2)),
        b'b' => Ok((8, p + 2)),
        b'f' => Ok((12, p + 2)),
        b'v' => Ok((11, p + 2)),
        b'e' => Ok((27, p + 2)),
        b'\\' | b'\'' | b'"' | b'?' => Ok((c as u64, p + 2)),
        b'x' => hex_escape(src, p),
        _ => octal_escape(src, p),
    }
}

fn hex_escape(src: &[u8], p: usize) -> Result<(u64, usize), Error> {
    let e = digits_or_hex_end(src, p + 2, 16);
    if e == p + 2 || e > p + 4 {
        return Err(err_at(Kind::BadEscape, p, e));
    }
    let v = accumulate(src, p + 2, e, 16)?;
    Ok((v, e))
}

fn octal_escape(src: &[u8], p: usize) -> Result<(u64, usize), Error> {
    let e = octal_end(src, p + 1);
    if e == p + 1 {
        return Err(err_at(Kind::BadEscape, p, p + 2));
    }
    let v = accumulate(src, p + 1, e, 8)?;
    if v > 255 {
        return Err(err_at(Kind::BadEscape, p, e));
    }
    Ok((v, e))
}

/// Up to three octal digits from `d`.
fn octal_end(src: &[u8], d: usize) -> usize {
    let mut i = d;
    while i < src.len() && i < d + 3 && src[i] >= b'0' && src[i] <= b'7' {
        i += 1;
    }
    i
}

fn char_lit(src: &[u8], s: usize) -> Result<Token, Error> {
    if at(src, s + 1) == b'\'' {
        return Err(err_at(Kind::BadChar, s, s + 2));
    }
    let (v, p) = char_at(src, s + 1)?;
    if at(src, p) != b'\'' || p >= src.len() {
        return Err(err_at(Kind::Unterminated, s, p));
    }
    if v > 255 {
        return Err(err_at(Kind::BadEscape, s, p + 1));
    }
    Ok(tok(T_CHAR, s, p + 1, v, P_CHAR))
}

fn str_lit(src: &[u8], s: usize) -> Result<Token, Error> {
    let e = str_end(src, s + 1)?;
    Ok(tok(T_STR, s, e, 0, 0))
}

/// The offset after the closing quote of a string whose body starts at `p`.
fn str_end(src: &[u8], p: usize) -> Result<usize, Error> {
    let mut i = p;
    while i < src.len() {
        if src[i] == b'"' {
            return Ok(i + 1);
        }
        let (_v, next) = char_at(src, i)?;
        if next <= i {
            return Err(err_at(Kind::Unterminated, p, i));
        }
        i = next;
    }
    Err(err_at(Kind::Unterminated, p, i))
}

// ---------------------------------------------------------------------------
// Registers

fn register(src: &[u8], s: usize) -> Result<Token, Error> {
    let e = alnum_end(src, s + 1);
    let w = &src[s + 1..e];
    let (reg, kind) = reg_named(w);
    if kind == 0 {
        return Err(err_at(Kind::UnknownRegister, s, e));
    }
    Ok(tok(T_REG, s, e, reg, kind))
}

/// The register named `w` (without `$`) and its kind; kind 0 if none.
pub fn reg_named(w: &[u8]) -> (u64, u8) {
    match w.len() {
        2 => reg2(w[0], w[1]),
        3 => reg3(w[0], w[1], w[2]),
        _ => reg_long(w),
    }
}

fn reg2(a: u8, b: u8) -> (u64, u8) {
    match (a, b) {
        (b'p', b'c') => (REG_RIP, RG_CODE),
        (b's', b'p') => (REG_RSP, RG_DATA),
        (b'f', b'p') => (REG_RBP, RG_DATA),
        (b'r', b'8') => (8, RG_LONG),
        (b'r', b'9') => (9, RG_LONG),
        _ => (0, 0),
    }
}

fn reg3(a: u8, b: u8, c: u8) -> (u64, u8) {
    if a == b'r' && b == b'1' && c >= b'0' && c <= b'5' {
        return (10 + (c - b'0') as u64, RG_LONG);
    }
    if a == b'r' && (b == b'8' || b == b'9') && c == b'd' {
        return (8 + (b - b'8') as u64, RG_INT);
    }
    if a == b'r' {
        return reg_x(b, c, RG_LONG);
    }
    if a == b'e' {
        return reg_x(b, c, RG_INT);
    }
    (0, 0)
}

/// The legacy registers by their last two letters (`ax`, `ip`, ...).
fn reg_x(b: u8, c: u8, kind: u8) -> (u64, u8) {
    match (b, c) {
        (b'a', b'x') => (REG_RAX, kind),
        (b'd', b'x') => (REG_RDX, kind),
        (b'c', b'x') => (REG_RCX, kind),
        (b'b', b'x') => (REG_RBX, kind),
        (b's', b'i') => (REG_RSI, kind),
        (b'd', b'i') => (REG_RDI, kind),
        (b'b', b'p') => (REG_RBP, sp_kind(kind)),
        (b's', b'p') => (REG_RSP, sp_kind(kind)),
        (b'i', b'p') => (REG_RIP, ip_kind(kind)),
        _ => (0, 0),
    }
}

fn sp_kind(kind: u8) -> u8 {
    if kind == RG_LONG {
        RG_DATA
    } else {
        kind
    }
}

fn ip_kind(kind: u8) -> u8 {
    if kind == RG_LONG {
        RG_CODE
    } else {
        kind
    }
}

fn reg_long(w: &[u8]) -> (u64, u8) {
    if w.len() == 4 && w[0] == b'r' && w[1] == b'1' && w[3] == b'd' && w[2] >= b'0' && w[2] <= b'5'
    {
        return (10 + (w[2] - b'0') as u64, RG_INT);
    }
    if word_is(w, b"eflags") {
        return (REG_EFLAGS, RG_FLAGS);
    }
    if word_is(w, b"fs_base") {
        return (REG_FS_BASE, RG_LONG);
    }
    if word_is(w, b"gs_base") {
        return (REG_GS_BASE, RG_LONG);
    }
    if word_is(w, b"orig_rax") {
        return (REG_ORIG_RAX, RG_LONG);
    }
    (0, 0)
}

// ---------------------------------------------------------------------------
// Punctuation

fn op(s: usize, n: usize, code: u64) -> Token {
    tok(T_OP, s, s + n, code, 0)
}

/// `.`: a member access, `.*`, or a floating literal like `.5`.
fn dot(src: &[u8], s: usize) -> Result<Token, Error> {
    let c = at(src, s + 1);
    if is_digit(c) {
        return float_lit(src, s);
    }
    if c == b'*' {
        return Ok(op(s, 2, TO_MEMPTR));
    }
    Ok(op(s, 1, TO_DOT))
}

/// `:`, or `::name` (a name at global scope).
fn colon(src: &[u8], s: usize) -> Result<Token, Error> {
    if at(src, s + 1) != b':' {
        return Ok(op(s, 1, TO_COLON));
    }
    if is_alpha(at(src, s + 2)) {
        let e = ident_end(src, s + 2);
        return Ok(tok(T_IDENT, s, e, 0, 0));
    }
    Err(err_at(Kind::BadChar, s, s + 2))
}

fn punct(src: &[u8], s: usize, c: u8) -> Result<Token, Error> {
    let c1 = at(src, s + 1);
    match c {
        b'+' => Ok(plus(s, c1)),
        b'-' => Ok(minus(src, s, c1)),
        b'*' => Ok(with_assign(s, c1, TO_STAR)),
        b'/' => Ok(with_assign(s, c1, TO_SLASH)),
        b'%' => Ok(with_assign(s, c1, TO_PCT)),
        b'^' => Ok(with_assign(s, c1, TO_CARET)),
        b'<' => Ok(less(src, s, c1)),
        b'>' => Ok(greater(src, s, c1)),
        b'=' => Ok(if c1 == b'=' {
            op(s, 2, TO_EQ)
        } else {
            op(s, 1, TO_ASSIGN)
        }),
        b'!' => Ok(if c1 == b'=' {
            op(s, 2, TO_NE)
        } else {
            op(s, 1, TO_NOT)
        }),
        b'&' => Ok(doubled(s, c1, b'&', TO_LAND, TO_AMP)),
        b'|' => Ok(doubled(s, c1, b'|', TO_LOR, TO_PIPE)),
        _ => single(s, c),
    }
}

fn single(s: usize, c: u8) -> Result<Token, Error> {
    match c {
        b'~' => Ok(op(s, 1, TO_TILDE)),
        b'?' => Ok(op(s, 1, TO_QUEST)),
        b'[' => Ok(op(s, 1, TO_LBRACK)),
        b']' => Ok(op(s, 1, TO_RBRACK)),
        b'(' => Ok(op(s, 1, TO_LPAREN)),
        b')' => Ok(op(s, 1, TO_RPAREN)),
        b',' => Ok(op(s, 1, TO_COMMA)),
        b'@' => Ok(op(s, 1, TO_AT)),
        _ => Err(err_at(Kind::BadChar, s, s + 1)),
    }
}

fn plus(s: usize, c1: u8) -> Token {
    match c1 {
        b'+' => op(s, 2, TO_INC),
        b'=' => op(s, 2, TO_ASSIGN),
        _ => op(s, 1, TO_PLUS),
    }
}

fn minus(src: &[u8], s: usize, c1: u8) -> Token {
    match c1 {
        b'-' => op(s, 2, TO_DEC),
        b'=' => op(s, 2, TO_ASSIGN),
        b'>' => {
            if at(src, s + 2) == b'*' {
                op(s, 3, TO_MEMPTR)
            } else {
                op(s, 2, TO_ARROW)
            }
        }
        _ => op(s, 1, TO_MINUS),
    }
}

/// `x` or `x=`.
fn with_assign(s: usize, c1: u8, code: u64) -> Token {
    if c1 == b'=' {
        op(s, 2, TO_ASSIGN)
    } else {
        op(s, 1, code)
    }
}

/// `&&`/`&=`/`&` and the same for `|`.
fn doubled(s: usize, c1: u8, c: u8, two: u64, one: u64) -> Token {
    if c1 == c {
        op(s, 2, two)
    } else if c1 == b'=' {
        op(s, 2, TO_ASSIGN)
    } else {
        op(s, 1, one)
    }
}

fn less(src: &[u8], s: usize, c1: u8) -> Token {
    match c1 {
        b'<' => {
            if at(src, s + 2) == b'=' {
                op(s, 3, TO_ASSIGN)
            } else {
                op(s, 2, TO_SHL)
            }
        }
        b'=' => op(s, 2, TO_LE),
        _ => op(s, 1, TO_LT),
    }
}

fn greater(src: &[u8], s: usize, c1: u8) -> Token {
    match c1 {
        b'>' => {
            if at(src, s + 2) == b'=' {
                op(s, 3, TO_ASSIGN)
            } else {
                op(s, 2, TO_SHR)
            }
        }
        b'=' => op(s, 2, TO_GE),
        _ => op(s, 1, TO_GT),
    }
}
