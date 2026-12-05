//! Text of scalar values (base types, bit fields, enum values as numbers)
//! from their bytes. Pure functions from bytes to a `Tok`.

use crate::consts::*;
use crate::float::{
    push_float_bytes, FF_BFLOAT16, FF_BINARY128, FF_BINARY16, FF_BINARY32, FF_BINARY64, FF_NONE,
    FF_X87,
};
use crate::num::{divmod_small, set_u128};
use crate::out::{hex_digit, push, push_hex, push_hex_n, push_i64, push_str, push_u64, Tok};
use crate::ty::{CK_CHAR, CK_NONE, CK_UTF16, CK_UTF32, CK_UTF8, CK_WCHAR};
use crate::Error;

/// Up to `MAX_SCALAR` bytes of a value, little-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw {
    pub b: [u8; MAX_SCALAR],
    pub n: usize,
}

pub const NO_RAW: Raw = Raw {
    b: [0; MAX_SCALAR],
    n: 0,
};

/// `n` bytes of `src` from `off` (the caller checked the range; bytes
/// outside `src` read as 0).
pub fn raw_from(src: &[u8], off: usize, n: usize) -> Raw {
    let mut r = NO_RAW;
    let mut i: usize = 0;
    while i < n && i < MAX_SCALAR {
        match off.checked_add(i) {
            Some(p) => {
                if p < src.len() {
                    r.b[i] = src[p];
                }
            }
            None => {}
        }
        i += 1;
    }
    r.n = if n < MAX_SCALAR { n } else { MAX_SCALAR };
    r
}

/// True if two raws hold the same bytes.
pub fn same_raw(a: Raw, b: Raw) -> bool {
    if a.n != b.n {
        return false;
    }
    same_loop(a, b)
}

fn same_loop(a: Raw, b: Raw) -> bool {
    let mut i: usize = 0;
    while i < a.n && i < MAX_SCALAR {
        if a.b[i] != b.b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// `n` (at most 8) little-endian bytes of `r` from `from`.
pub fn le(r: Raw, from: usize, n: usize) -> u64 {
    let mut v: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < 8 {
        match from.checked_add(i) {
            Some(p) => {
                if p < MAX_SCALAR {
                    v |= (r.b[p] as u64) << (8 * i as u32);
                }
            }
            None => {}
        }
        i += 1;
    }
    v
}

/// The low `bits` bits of `v` (all of them from 64).
pub fn mask(v: u64, bits: u64) -> u64 {
    if bits >= 64 {
        v
    } else {
        v & ((1u64 << bits) - 1)
    }
}

/// Sign-extends the low `bits` bits of `v`.
pub fn sext(v: u64, bits: u64) -> u64 {
    if bits >= 64 || bits == 0 {
        return v;
    }
    let m = mask(v, bits);
    if (m >> (bits - 1)) & 1 == 1 {
        m | !((1u64 << bits) - 1)
    } else {
        m
    }
}

/// True if the top bit of a `bits`-bit value is set.
pub fn negative(v: u64, bits: u64) -> bool {
    if bits == 0 {
        false
    } else if bits >= 64 {
        v >> 63 == 1
    } else {
        (v >> (bits - 1)) & 1 == 1
    }
}

/// The bit field of `bits` bits (at most 64) at bit `shift` (below 8) of
/// `r`.
pub fn bitfield(r: Raw, shift: u64, bits: u64) -> u64 {
    let lo = le(r, 0, 8);
    let hi = le(r, 8, 1);
    let s = (shift % 8) as u32;
    let v = if s == 0 {
        lo
    } else {
        (lo >> s) | (hi << (64 - s))
    };
    mask(v, bits)
}

/// True for signed integer encodings.
pub fn is_signed(enc: u8) -> bool {
    enc == DW_ATE_signed || enc == DW_ATE_signed_char || enc == DW_ATE_signed_fixed
}

// ---------------------------------------------------------------------------
// Integers

/// Decimal digits of `hi:lo`, least significant first.
fn digits128(hi: u64, lo: u64) -> ([u8; 40], usize) {
    let mut a = [0u32; 4];
    let mut d = [0u8; 40];
    let mut k: usize = 0;
    let mut n = match set_u128(&mut a, hi, lo) {
        Ok(n) => n,
        Err(_) => 0,
    };
    while n > 0 && k < 40 {
        let (m, r) = divmod_small(&mut a, n, 10);
        d[k] = r as u8;
        k += 1;
        n = m;
    }
    if k == 0 {
        d[0] = 0;
        k = 1;
    }
    (d, k)
}

/// Appends `d[..k]` in reverse.
fn push_rev(t: Tok, d: [u8; 40], k: usize) -> Tok {
    let mut r = t;
    let mut i = if k <= 40 { k } else { 40 };
    while i > 0 {
        i -= 1;
        r = push(r, b'0' + d[i] % 10);
    }
    r
}

/// Appends `hi:lo` in decimal.
pub fn push_u128(t: Tok, hi: u64, lo: u64) -> Tok {
    let (d, k) = digits128(hi, lo);
    push_rev(t, d, k)
}

/// Appends the two's-complement 128-bit `hi:lo` in decimal.
pub fn push_i128(t: Tok, hi: u64, lo: u64) -> Tok {
    if hi >> 63 == 0 {
        return push_u128(t, hi, lo);
    }
    let nlo = (!lo).wrapping_add(1);
    let nhi = if nlo == 0 { (!hi).wrapping_add(1) } else { !hi };
    push_u128(push(t, b'-'), nhi, nlo)
}

/// Appends an integer of `size` bytes (1 to 16) from `r`.
pub fn push_int(t: Tok, r: Raw, size: u64, signed: bool) -> Tok {
    if size > 16 {
        return push_raw_hex(t, r, r.n);
    }
    if size <= 8 {
        let v = le(r, 0, size as usize);
        if signed {
            push_i64(t, sext(v, size * 8))
        } else {
            push_u64(t, v)
        }
    } else {
        let lo = le(r, 0, 8);
        let hb = size - 8;
        let hi0 = le(r, 8, hb as usize);
        if signed {
            push_i128(t, sext(hi0, hb * 8), lo)
        } else {
            push_u128(t, hi0, lo)
        }
    }
}

/// Appends a 64-bit value of `bits` bits, signed or not.
pub fn push_bits(t: Tok, v: u64, bits: u64, signed: bool) -> Tok {
    if signed {
        push_i64(t, sext(v, bits))
    } else {
        push_u64(t, mask(v, bits))
    }
}

/// Appends `0x` and the bytes of `r[..n]` as one little-endian number.
pub fn push_raw_hex(t: Tok, r: Raw, n: usize) -> Tok {
    let mut x = push_str(t, b"0x");
    let mut i = if n <= MAX_SCALAR { n } else { MAX_SCALAR };
    while i > 0 {
        i -= 1;
        x = push(
            push(x, hex_digit((r.b[i] >> 4) as u64)),
            hex_digit((r.b[i] & 0xf) as u64),
        );
    }
    x
}

// ---------------------------------------------------------------------------
// Characters

/// Appends the prefix of a character or string literal of kind `ck`.
pub fn push_char_prefix(t: Tok, ck: u8) -> Tok {
    match ck {
        CK_UTF8 => push_str(t, b"u8"),
        CK_UTF16 => push(t, b'u'),
        CK_UTF32 => push(t, b'U'),
        CK_WCHAR => push(t, b'L'),
        _ => t,
    }
}

/// Appends character `c` as it appears between `quote`s: printable ASCII
/// as itself, C escapes for the usual controls, `\ooo` octal below 256,
/// `\uXXXX`/`\UXXXXXXXX` above.
pub fn push_escaped(t: Tok, c: u64, quote: u8) -> Tok {
    match c {
        0x07 => push_str(t, b"\\a"),
        0x08 => push_str(t, b"\\b"),
        0x09 => push_str(t, b"\\t"),
        0x0a => push_str(t, b"\\n"),
        0x0b => push_str(t, b"\\v"),
        0x0c => push_str(t, b"\\f"),
        0x0d => push_str(t, b"\\r"),
        0x1b => push_str(t, b"\\033"),
        0x5c => push(push(t, b'\\'), b'\\'),
        _ => push_plain(t, c, quote),
    }
}

fn push_plain(t: Tok, c: u64, quote: u8) -> Tok {
    if c == quote as u64 {
        push(push(t, b'\\'), quote)
    } else if c >= 0x20 && c <= 0x7e {
        push(t, c as u8)
    } else if c < 0x100 {
        let t1 = push(t, b'\\');
        let t2 = push(t1, b'0' + ((c >> 6) & 7) as u8);
        let t3 = push(t2, b'0' + ((c >> 3) & 7) as u8);
        push(t3, b'0' + (c & 7) as u8)
    } else if c <= 0xffff {
        push_hex_n(push_str(t, b"\\u"), c, 4)
    } else {
        push_hex_n(push_str(t, b"\\U"), c, 8)
    }
}

/// Appends a character value as gdb shows it: the number, then the
/// literal (`97 'a'`, `-1 '\377'`, `65 u'A'`).
pub fn push_char(t: Tok, v: u64, bits: u64, signed: bool, ck: u8) -> Tok {
    let t1 = push(push_bits(t, v, bits, signed), b' ');
    let t2 = push(push_char_prefix(t1, ck), b'\'');
    push(push_escaped(t2, mask(v, bits), b'\''), b'\'')
}

// ---------------------------------------------------------------------------
// Base types

/// The float format of a base type of `size` bytes named `name`.
pub fn float_format(size: u64, name: &[u8]) -> u8 {
    match size {
        2 => {
            if has_word(name, b"bf16") || has_word(name, b"bfloat") {
                FF_BFLOAT16
            } else {
                FF_BINARY16
            }
        }
        4 => FF_BINARY32,
        8 => FF_BINARY64,
        10 => FF_X87,
        12 => FF_X87,
        16 => {
            if has_word(name, b"128") || has_word(name, b"quad") {
                FF_BINARY128
            } else {
                FF_X87
            }
        }
        _ => FF_NONE,
    }
}

/// True if `w` occurs in `s`.
pub fn has_word(s: &[u8], w: &[u8]) -> bool {
    if w.len() > s.len() {
        return false;
    }
    has_word_loop(s, w)
}

fn has_word_loop(s: &[u8], w: &[u8]) -> bool {
    let mut i: usize = 0;
    while i + w.len() <= s.len() {
        if starts_at(s, i, w) {
            return true;
        }
        i += 1;
    }
    false
}

/// True if `s[i..]` starts with `w`.
fn starts_at(s: &[u8], i: usize, w: &[u8]) -> bool {
    let mut j: usize = 0;
    while j < w.len() {
        match i.checked_add(j) {
            Some(p) => {
                if p >= s.len() || s[p] != w[j] {
                    return false;
                }
            }
            None => return false,
        }
        j += 1;
    }
    true
}

/// A base type to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base {
    pub enc: u8,
    pub size: u64,
    pub ck: u8,
    pub fmt: u8,
    /// Bit field: `bit_size` bits at bit `bit_shift` (below 8) of the raw
    /// bytes; `bit_size == 0` for a whole value.
    pub bit_shift: u64,
    pub bit_size: u64,
}

/// Appends the text of a base-type value. `Err(NumOverflow)` only from the
/// float conversion (unreachable).
pub fn push_base(t: Tok, b: Base, r: Raw) -> Result<Tok, Error> {
    if b.bit_size > 0 {
        return Ok(push_bitfield(t, b, bitfield(r, b.bit_shift, b.bit_size)));
    }
    match b.enc {
        DW_ATE_float => push_float_or_raw(t, r, b.size, b.fmt),
        DW_ATE_complex_float => push_complex(t, b, r),
        DW_ATE_imaginary_float => {
            let t1 = push_float_or_raw(t, r, b.size, b.fmt)?;
            Ok(push(t1, b'i'))
        }
        _ => Ok(push_integral(t, b, r)),
    }
}

/// Integral encodings of whole values.
fn push_integral(t: Tok, b: Base, r: Raw) -> Tok {
    let signed = is_signed(b.enc);
    if b.size == 0 || b.size > 16 {
        return push_raw_hex(t, r, r.n);
    }
    match b.enc {
        DW_ATE_boolean => push_bool(t, le(r, 0, 8), b.size),
        DW_ATE_address => push_hex(t, le(r, 0, 8)),
        DW_ATE_signed | DW_ATE_unsigned | DW_ATE_signed_char | DW_ATE_unsigned_char
        | DW_ATE_UTF | DW_ATE_UCS | DW_ATE_ASCII => {
            if b.ck != CK_NONE && b.size <= 8 {
                push_char(t, le(r, 0, 8), b.size * 8, signed, char_or_plain(b.ck))
            } else {
                push_int(t, r, b.size, signed)
            }
        }
        _ => push_raw_hex(t, r, r.n),
    }
}

fn char_or_plain(ck: u8) -> u8 {
    if ck == CK_NONE {
        CK_CHAR
    } else {
        ck
    }
}

/// `true`, `false`, or the number for other values.
fn push_bool(t: Tok, v: u64, size: u64) -> Tok {
    let x = mask(v, if size >= 8 { 64 } else { size * 8 });
    if x == 0 {
        push_str(t, b"false")
    } else if x == 1 {
        push_str(t, b"true")
    } else {
        push_u64(t, x)
    }
}

/// A bit field's value.
fn push_bitfield(t: Tok, b: Base, v: u64) -> Tok {
    let signed = is_signed(b.enc);
    match b.enc {
        DW_ATE_boolean => push_bool(t, v, 8),
        DW_ATE_signed | DW_ATE_unsigned | DW_ATE_signed_char | DW_ATE_unsigned_char
        | DW_ATE_UTF => {
            if b.ck != CK_NONE {
                push_char(t, v, b.bit_size, signed, b.ck)
            } else {
                push_bits(t, v, b.bit_size, signed)
            }
        }
        _ => push_hex(t, v),
    }
}

fn push_float_or_raw(t: Tok, r: Raw, size: u64, fmt: u8) -> Result<Tok, Error> {
    if fmt == FF_NONE || size > 16 {
        return Ok(push_raw_hex(t, r, r.n));
    }
    push_float_bytes(t, &r.b[..], fmt)
}

/// `re + imi` (gdb's layout, also for a negative imaginary part).
fn push_complex(t: Tok, b: Base, r: Raw) -> Result<Tok, Error> {
    let half = (b.size / 2) as usize;
    if b.fmt == FF_NONE || half == 0 || half > 16 {
        return Ok(push_raw_hex(t, r, r.n));
    }
    let im = crate::scalar::raw_from(&r.b[..], half, half);
    let t1 = push_float_bytes(t, &r.b[..], b.fmt)?;
    let t2 = push_float_bytes(push_str(t1, b" + "), &im.b[..], b.fmt)?;
    Ok(push(t2, b'i'))
}

/// Float formats by size: the format of each half of a complex value.
pub fn complex_format(size: u64, name: &[u8]) -> u8 {
    float_format(size / 2, name)
}

/// Every float format this crate decodes, for tests.
pub const FLOAT_FORMATS: [u8; 6] = [
    FF_BINARY16,
    FF_BFLOAT16,
    FF_BINARY32,
    FF_BINARY64,
    FF_X87,
    FF_BINARY128,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::{bytes, EMPTY_TOK};

    fn s(t: Tok) -> String {
        String::from_utf8(bytes(&t).to_vec()).unwrap()
    }

    fn raw(b: &[u8]) -> Raw {
        raw_from(b, 0, b.len())
    }

    #[test]
    fn integers() {
        assert_eq!(s(push_int(EMPTY_TOK, raw(&[0xff]), 1, true)), "-1");
        assert_eq!(s(push_int(EMPTY_TOK, raw(&[0xff]), 1, false)), "255");
        assert_eq!(
            s(push_int(
                EMPTY_TOK,
                raw(&(-123456789i32).to_le_bytes()),
                4,
                true
            )),
            "-123456789"
        );
        let big = (-170141183460469231731687303715884105728i128).to_le_bytes();
        assert_eq!(
            s(push_int(EMPTY_TOK, raw(&big), 16, true)),
            "-170141183460469231731687303715884105728"
        );
        let m = u128::MAX.to_le_bytes();
        assert_eq!(
            s(push_int(EMPTY_TOK, raw(&m), 16, false)),
            u128::MAX.to_string()
        );
        let x = 12345678901234567890123456789u128.to_le_bytes();
        assert_eq!(
            s(push_int(EMPTY_TOK, raw(&x), 16, true)),
            "12345678901234567890123456789"
        );
        assert_eq!(
            s(push_int(EMPTY_TOK, raw(&[0, 0, 0x80]), 3, true)),
            "-8388608"
        );
    }

    #[test]
    fn chars() {
        assert_eq!(s(push_char(EMPTY_TOK, 97, 8, true, CK_CHAR)), "97 'a'");
        assert_eq!(
            s(push_char(EMPTY_TOK, 0xff, 8, true, CK_CHAR)),
            "-1 '\\377'"
        );
        assert_eq!(s(push_char(EMPTY_TOK, 0, 8, false, CK_CHAR)), "0 '\\000'");
        assert_eq!(s(push_char(EMPTY_TOK, 39, 8, false, CK_CHAR)), "39 '\\''");
        assert_eq!(
            s(push_char(EMPTY_TOK, 0x263a, 16, false, CK_UTF16)),
            "9786 u'\\u263a'"
        );
        assert_eq!(
            s(push_char(EMPTY_TOK, 0x1f600, 32, false, CK_UTF32)),
            "128512 U'\\U0001f600'"
        );
        assert_eq!(s(push_escaped(EMPTY_TOK, b'"' as u64, b'"')), "\\\"");
        assert_eq!(s(push_escaped(EMPTY_TOK, b'\n' as u64, b'"')), "\\n");
    }

    #[test]
    fn bitfields() {
        // 3 bits at bit 6 of 0b1100_0000, 0b0000_0001: 0b111 = -1 signed.
        let r = raw(&[0xc0, 0x01]);
        assert_eq!(bitfield(r, 6, 3), 7);
        assert_eq!(sext(7, 3), u64::MAX);
        assert_eq!(bitfield(raw(&[0x80, 0x7f]), 7, 8), 0xff);
        // 60 bits from bit 7: across the 64-bit boundary of the raw bytes.
        let r9 = raw(&[0x80, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x07]);
        assert_eq!(bitfield(r9, 7, 60), (1u64 << 60) - 1);
        assert!(has_word(b"__float128", b"128"));
        assert!(!has_word(b"long double", b"128"));
        assert_eq!(float_format(16, b"long double"), FF_X87);
    }
}
