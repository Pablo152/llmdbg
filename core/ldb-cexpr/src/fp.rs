//! Floating point without floating-point arithmetic: exact comparison of
//! decoded values, correctly rounded conversion (from integers, between
//! formats, from decimal literals) and truncation to integers.
//!
//! Values are raw bits `(lo, hi)`: the little-endian bytes of the value as
//! a 128-bit number (`hi` is used by the 16-byte formats: x87 extended keeps
//! its sign and exponent in the low 16 bits of `hi`, binary128 its upper
//! half). Decoding is `ldb_fmt::float::decode`. Rounding is to nearest,
//! ties to even, done once at the final precision (subnormals included).

use crate::arith::is_neg as ineg_p;
use crate::arith::neg as ineg;
use ldb_fmt::float::{
    decode, Decoded, FC_FINITE, FC_INF, FC_NAN, FC_ZERO, FF_BFLOAT16, FF_BINARY128, FF_BINARY16,
    FF_BINARY32, FF_X87,
};
use ldb_fmt::num::{
    add_small, bit_len_u64, divmod_small, mul_pow10, mul_small, shl, small_pow10, trim,
};

// ---------------------------------------------------------------------------
// 128-bit helpers on (hi, lo)

/// Number of significant bits.
pub fn bitlen(hi: u64, lo: u64) -> u32 {
    if hi != 0 {
        64 + bit_len_u64(hi)
    } else {
        bit_len_u64(lo)
    }
}

/// `hi:lo >> k`.
pub fn shr(hi: u64, lo: u64, k: u32) -> (u64, u64) {
    if k == 0 {
        (hi, lo)
    } else if k < 64 {
        (hi >> k, (lo >> k) | (hi << (64 - k)))
    } else if k < 128 {
        (0, hi >> (k - 64))
    } else {
        (0, 0)
    }
}

/// `hi:lo << k` (bits shifted past 128 are lost).
pub fn shl128(hi: u64, lo: u64, k: u32) -> (u64, u64) {
    if k == 0 {
        (hi, lo)
    } else if k < 64 {
        ((hi << k) | (lo >> (64 - k)), lo << k)
    } else if k < 128 {
        (lo << (k - 64), 0)
    } else {
        (0, 0)
    }
}

/// True if any of the bits below `k` is set.
fn low_bits(hi: u64, lo: u64, k: u32) -> bool {
    if k == 0 {
        false
    } else if k < 64 {
        lo & ((1u64 << k) - 1) != 0
    } else if k == 64 {
        lo != 0
    } else if k < 128 {
        lo != 0 || hi & ((1u64 << (k - 64)) - 1) != 0
    } else {
        lo != 0 || hi != 0
    }
}

/// Bit `k` (below 128).
fn bit(hi: u64, lo: u64, k: u32) -> bool {
    if k < 64 {
        (lo >> k) & 1 == 1
    } else if k < 128 {
        (hi >> (k - 64)) & 1 == 1
    } else {
        false
    }
}

fn add1(hi: u64, lo: u64) -> (u64, u64) {
    let l = lo.wrapping_add(1);
    if l == 0 {
        (hi.wrapping_add(1), 0)
    } else {
        (hi, l)
    }
}

/// -1, 0 or 1.
fn cmp128(ahi: u64, alo: u64, bhi: u64, blo: u64) -> i8 {
    if ahi < bhi {
        -1
    } else if ahi > bhi {
        1
    } else if alo < blo {
        -1
    } else if alo > blo {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Formats

/// The parameters of a format: precision (bits, with the leading one),
/// exponent field width, bias, total bits, and whether the leading bit is
/// stored (x87).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fmt {
    pub prec: u32,
    pub ebits: u32,
    pub bias: i32,
    pub total: u32,
    pub explicit: bool,
}

pub fn params(fmt: u8) -> Fmt {
    match fmt {
        FF_BINARY16 => ieee(11, 5, 16),
        FF_BFLOAT16 => ieee(8, 8, 16),
        FF_BINARY32 => ieee(24, 8, 32),
        FF_X87 => Fmt {
            prec: 64,
            ebits: 15,
            bias: 16383,
            total: 80,
            explicit: true,
        },
        FF_BINARY128 => ieee(113, 15, 128),
        _ => ieee(53, 11, 64),
    }
}

fn ieee(prec: u32, ebits: u32, total: u32) -> Fmt {
    Fmt {
        prec,
        ebits,
        bias: ((1u32 << (ebits - 1)) - 1) as i32,
        total,
        explicit: false,
    }
}

/// The exponent of the last mantissa bit of the subnormal numbers.
fn min_exp(f: Fmt) -> i32 {
    1 - f.bias - (f.prec as i32 - 1)
}

/// The largest biased exponent of finite numbers.
fn max_biased(f: Fmt) -> i32 {
    ((1u32 << f.ebits) - 2) as i32
}

/// Decodes raw bits.
pub fn decode_bits(lo: u64, hi: u64, fmt: u8) -> Decoded {
    let mut b = [0u8; 16];
    crate::arith::put_le(&mut b, 0, 8, lo);
    crate::arith::put_le(&mut b, 8, 8, hi);
    decode(&b, fmt)
}

/// The bits of a number with sign `negative`, biased exponent `biased` and
/// mantissa `m` (`mhi:mlo`, the leading bit included for x87, excluded
/// otherwise).
fn assemble(f: Fmt, negative: bool, biased: u64, mhi: u64, mlo: u64) -> (u64, u64) {
    if f.explicit {
        let s: u64 = if negative { 0x8000 } else { 0 };
        return (mlo, s | (biased & 0x7fff));
    }
    let frac = f.prec - 1;
    let (ehi, elo) = shl128(0, biased, frac);
    let (shi, slo) = sign_bit(negative, f.total);
    (mlo | elo | slo, mhi | ehi | shi)
}

/// The sign bit of a `total`-bit IEEE value, set if `negative`.
fn sign_bit(negative: bool, total: u32) -> (u64, u64) {
    if negative {
        shl128(0, 1, total - 1)
    } else {
        (0, 0)
    }
}

/// Infinity of a format.
pub fn infinity(negative: bool, fmt: u8) -> (u64, u64) {
    let f = params(fmt);
    let all = ((1u32 << f.ebits) - 1) as u64;
    if f.explicit {
        return assemble(f, negative, all, 0, 0x8000_0000_0000_0000);
    }
    assemble(f, negative, all, 0, 0)
}

/// The quiet NaN of a format.
pub fn nan(negative: bool, fmt: u8) -> (u64, u64) {
    let f = params(fmt);
    let all = ((1u32 << f.ebits) - 1) as u64;
    if f.explicit {
        return assemble(f, negative, all, 0, 0xc000_0000_0000_0000);
    }
    let (qh, ql) = shl128(0, 1, f.prec - 2);
    assemble(f, negative, all, qh, ql)
}

pub fn zero(negative: bool, fmt: u8) -> (u64, u64) {
    assemble(params(fmt), negative, 0, 0, 0)
}

/// Rounds `mhi:mlo * 2^e` (plus less than one unit of `2^e` if `sticky`)
/// to format `fmt`.
pub fn encode(negative: bool, mhi: u64, mlo: u64, e: i32, sticky: bool, fmt: u8) -> (u64, u64) {
    let f = params(fmt);
    let len = bitlen(mhi, mlo);
    if len == 0 {
        return zero(negative, fmt);
    }
    let msb = e as i64 + len as i64 - 1;
    let lsb0 = msb - (f.prec as i64 - 1);
    let lsb = if lsb0 < min_exp(f) as i64 {
        min_exp(f) as i64
    } else {
        lsb0
    };
    let s = lsb - e as i64;
    let (rhi, rlo) = rounded(mhi, mlo, s, sticky);
    finish(f, negative, rhi, rlo, lsb, fmt)
}

/// `m >> s` rounded to nearest even (`s` may be negative: exact `<<`).
fn rounded(mhi: u64, mlo: u64, s: i64, sticky: bool) -> (u64, u64) {
    if s <= 0 {
        let k = if s < -128 { 128 } else { (0 - s) as u32 };
        return shl128(mhi, mlo, k);
    }
    if s > 128 {
        return (0, 0);
    }
    let k = s as u32;
    let (qhi, qlo) = shr(mhi, mlo, k);
    let half = bit(mhi, mlo, k - 1);
    let rest = sticky || low_bits(mhi, mlo, k - 1);
    if half && (rest || qlo & 1 == 1) {
        add1(qhi, qlo)
    } else {
        (qhi, qlo)
    }
}

/// Encodes a rounded mantissa `m` whose last bit has exponent `lsb`.
fn finish(f: Fmt, negative: bool, mhi: u64, mlo: u64, lsb: i64, fmt: u8) -> (u64, u64) {
    let len = bitlen(mhi, mlo);
    if len == 0 {
        return zero(negative, fmt);
    }
    let (m2hi, m2lo, lsb2) = renormal(mhi, mlo, lsb, len > f.prec);
    if bitlen(m2hi, m2lo) < f.prec {
        return subnormal(f, negative, m2hi, m2lo);
    }
    let biased = lsb2 + (f.prec as i64 - 1) + f.bias as i64;
    if biased > max_biased(f) as i64 {
        return infinity(negative, fmt);
    }
    normal(f, negative, biased as u64, m2hi, m2lo)
}

/// After rounding up to one bit more than the precision: one bit less.
fn renormal(mhi: u64, mlo: u64, lsb: i64, over: bool) -> (u64, u64, i64) {
    if over {
        let (h, l) = shr(mhi, mlo, 1);
        (h, l, lsb + 1)
    } else {
        (mhi, mlo, lsb)
    }
}

fn subnormal(f: Fmt, negative: bool, mhi: u64, mlo: u64) -> (u64, u64) {
    assemble(f, negative, 0, mhi, mlo)
}

fn normal(f: Fmt, negative: bool, biased: u64, mhi: u64, mlo: u64) -> (u64, u64) {
    if f.explicit {
        return assemble(f, negative, biased, mhi, mlo);
    }
    // Drop the leading bit (bit prec - 1).
    let (lh, ll) = shl128(0, 1, f.prec - 1);
    assemble(f, negative, biased, mhi & !lh, mlo & !ll)
}

// ---------------------------------------------------------------------------
// Conversions

/// A 64-bit integer (two's complement if `signed`) in format `fmt`.
pub fn from_int(v: u64, signed: bool, fmt: u8) -> (u64, u64) {
    if signed && ineg_p(v) {
        encode(true, 0, ineg(v), 0, false, fmt)
    } else {
        encode(false, 0, v, 0, false, fmt)
    }
}

/// A decoded value in format `fmt` (rounded).
pub fn convert(d: Decoded, fmt: u8) -> (u64, u64) {
    match d.class {
        FC_ZERO => zero(d.neg, fmt),
        FC_INF => infinity(d.neg, fmt),
        FC_NAN => nan(d.neg, fmt),
        _ => encode(d.neg, d.mant_hi, d.mant_lo, d.exp, false, fmt),
    }
}

/// The 64-bit pattern of the value truncated toward zero; out of range,
/// infinite and NaN values give 0x8000000000000000 (as x86-64's
/// conversion instructions, which gdb's host conversion uses).
pub fn to_int(d: Decoded) -> u64 {
    match d.class {
        FC_ZERO => 0,
        FC_FINITE => finite_to_int(d),
        _ => 0x8000_0000_0000_0000,
    }
}

fn finite_to_int(d: Decoded) -> u64 {
    let len = bitlen(d.mant_hi, d.mant_lo) as i64;
    if len + d.exp as i64 > 63 {
        return 0x8000_0000_0000_0000;
    }
    let mag = if d.exp >= 0 {
        let (_h, l) = shl128(d.mant_hi, d.mant_lo, d.exp as u32);
        l
    } else {
        let k = if d.exp < -128 {
            128
        } else {
            (0 - d.exp) as u32
        };
        let (_h, l) = shr(d.mant_hi, d.mant_lo, k);
        l
    };
    if d.neg {
        ineg(mag)
    } else {
        mag
    }
}

/// The bits with the sign flipped.
pub fn negate(lo: u64, hi: u64, fmt: u8) -> (u64, u64) {
    let f = params(fmt);
    if f.explicit {
        return (lo, hi ^ 0x8000);
    }
    let (sh, sl) = shl128(0, 1, f.total - 1);
    (lo ^ sl, hi ^ sh)
}

/// True for +0 and -0.
pub fn is_zero(d: Decoded) -> bool {
    d.class == FC_ZERO
}

// ---------------------------------------------------------------------------
// Comparison

/// Compares two decoded values: -1, 0, 1, or 2 if either is a NaN.
pub fn compare(a: Decoded, b: Decoded) -> i8 {
    if a.class == FC_NAN || b.class == FC_NAN {
        return 2;
    }
    if a.class == FC_ZERO && b.class == FC_ZERO {
        return 0;
    }
    if a.class == FC_ZERO {
        return if b.neg { 1 } else { -1 };
    }
    if b.class == FC_ZERO {
        return if a.neg { -1 } else { 1 };
    }
    if a.neg {
        if b.neg {
            0 - magnitude(a, b)
        } else {
            -1
        }
    } else if b.neg {
        1
    } else {
        magnitude(a, b)
    }
}

/// Compares the magnitudes of two nonzero, non-NaN values.
fn magnitude(a: Decoded, b: Decoded) -> i8 {
    if a.class == FC_INF {
        return if b.class == FC_INF { 0 } else { 1 };
    }
    if b.class == FC_INF {
        return -1;
    }
    let ta = bitlen(a.mant_hi, a.mant_lo) as i64 + a.exp as i64;
    let tb = bitlen(b.mant_hi, b.mant_lo) as i64 + b.exp as i64;
    if ta < tb {
        return -1;
    }
    if ta > tb {
        return 1;
    }
    aligned(a, b)
}

/// Compares mantissas of equal magnitude order after aligning exponents.
fn aligned(a: Decoded, b: Decoded) -> i8 {
    if a.exp >= b.exp {
        let k = clamp_shift(a.exp as i64 - b.exp as i64);
        let (h, l) = shl128(a.mant_hi, a.mant_lo, k);
        cmp128(h, l, b.mant_hi, b.mant_lo)
    } else {
        let k = clamp_shift(b.exp as i64 - a.exp as i64);
        let (h, l) = shl128(b.mant_hi, b.mant_lo, k);
        cmp128(a.mant_hi, a.mant_lo, h, l)
    }
}

fn clamp_shift(d: i64) -> u32 {
    if d > 128 {
        128
    } else if d < 0 {
        0
    } else {
        d as u32
    }
}

// ---------------------------------------------------------------------------
// Decimal literals

/// Limbs of the literal conversion: 3,072 bits (40 digits times 10^400, or
/// shifted by 4 * 400 + 136 bits before dividing).
const BIG: usize = 96;
/// Significant digits kept; later nonzero digits only make the value
/// inexact (sticky).
const MAX_DIGITS: u32 = 40;
/// Largest decimal exponent converted exactly.
const MAX_K: i64 = 400;

/// The digits of a literal: `d * 10^k`, plus a little if `sticky`.
#[derive(Debug, Clone, Copy)]
struct Dec {
    big: [u32; BIG],
    n: usize,
    k: i64,
    kept: u32,
    sticky: bool,
    after_point: bool,
    exp_at: usize,
}

const NO_DEC: Dec = Dec {
    big: [0; BIG],
    n: 0,
    k: 0,
    kept: 0,
    sticky: false,
    after_point: false,
    exp_at: 0,
};

/// Errors of `parse_decimal`.
pub const PD_OK: u8 = 0;
pub const PD_BAD: u8 = 1;
pub const PD_RANGE: u8 = 2;

/// The value of the decimal literal `text` (digits, `.`, digits, optional
/// exponent; no suffix) correctly rounded to `fmt`. The flag is `PD_*`.
pub fn parse_decimal(text: &[u8], fmt: u8) -> ((u64, u64), u8) {
    let d = match digits(text) {
        Some(d) => d,
        None => return ((0, 0), PD_BAD),
    };
    let ek = exponent(text, d.exp_at);
    let k = d.k + ek;
    from_dec(d, k, fmt)
}

/// Reads the mantissa digits up to the exponent (or the end).
fn digits(text: &[u8]) -> Option<Dec> {
    let mut d = NO_DEC;
    let mut i: usize = 0;
    while i < text.len() {
        let c = text[i];
        if c == b'e' || c == b'E' {
            d.exp_at = i + 1;
            return Some(d);
        }
        match char_step(d, c) {
            Some(d2) => d = d2,
            None => return None,
        }
        i += 1;
    }
    d.exp_at = text.len();
    Some(d)
}

/// One character of the mantissa: a digit or the point.
fn char_step(d: Dec, c: u8) -> Option<Dec> {
    if c == b'.' {
        let mut r = d;
        r.after_point = true;
        return Some(r);
    }
    if c >= b'0' && c <= b'9' {
        return digit(d, (c - b'0') as u32);
    }
    None
}

fn digit(d: Dec, v: u32) -> Option<Dec> {
    let mut r = d;
    if d.n == 0 && v == 0 {
        if d.after_point {
            r.k = d.k - 1;
        }
        return Some(r);
    }
    if d.kept < MAX_DIGITS {
        let n1 = match mul_small(&mut r.big, d.n, 10) {
            Ok(n) => n,
            Err(_) => return None,
        };
        let n2 = match add_small(&mut r.big, n1, v) {
            Ok(n) => n,
            Err(_) => return None,
        };
        r.n = n2;
        r.kept = d.kept + 1;
        if d.after_point {
            r.k = d.k - 1;
        }
        return Some(r);
    }
    if v != 0 {
        r.sticky = true;
    }
    if !d.after_point {
        r.k = d.k + 1;
    }
    Some(r)
}

/// The explicit exponent starting at `at` (after `e`), clamped to
/// +-100000.
fn exponent(text: &[u8], at: usize) -> i64 {
    if at >= text.len() {
        return 0;
    }
    let negative = text[at] == b'-';
    let start = if text[at] == b'-' || text[at] == b'+' {
        at + 1
    } else {
        at
    };
    let v = exponent_digits(text, start);
    if negative {
        0 - v
    } else {
        v
    }
}

fn exponent_digits(text: &[u8], start: usize) -> i64 {
    let mut v: i64 = 0;
    let mut i = start;
    while i < text.len() {
        let c = text[i];
        if c < b'0' || c > b'9' {
            return v;
        }
        if v < 100000 {
            v = v * 10 + (c - b'0') as i64;
        }
        i += 1;
    }
    v
}

/// `d * 10^k` rounded to `fmt`.
fn from_dec(d: Dec, k: i64, fmt: u8) -> ((u64, u64), u8) {
    if trim(&d.big, d.n) == 0 {
        return (zero(false, fmt), PD_OK);
    }
    if k > MAX_K || k < 0 - MAX_K {
        return out_of_range(k, fmt);
    }
    if k >= 0 {
        scale_up(d, k as u32, fmt)
    } else {
        scale_down(d, (0 - k) as u32, fmt)
    }
}

/// Beyond `MAX_K`: infinity or zero for the formats whose range ends
/// earlier; an error for the wide formats.
fn out_of_range(k: i64, fmt: u8) -> ((u64, u64), u8) {
    if fmt == FF_X87 || fmt == FF_BINARY128 {
        return ((0, 0), PD_RANGE);
    }
    if k > 0 {
        (infinity(false, fmt), PD_OK)
    } else {
        (zero(false, fmt), PD_OK)
    }
}

fn scale_up(d: Dec, k: u32, fmt: u8) -> ((u64, u64), u8) {
    let mut big = d.big;
    let n = match mul_pow10(&mut big, d.n, k) {
        Ok(n) => n,
        Err(_) => return ((0, 0), PD_RANGE),
    };
    round_big(big, n, 0, d.sticky, fmt)
}

fn scale_down(d: Dec, k: u32, fmt: u8) -> ((u64, u64), u8) {
    let s = 4 * k + 136;
    let mut big = d.big;
    let n = match shl(&mut big, d.n, s) {
        Ok(n) => n,
        Err(_) => return ((0, 0), PD_RANGE),
    };
    let (n2, inexact) = div_pow10(&mut big, n, k);
    round_big(big, n2, 0 - s as i32, d.sticky || inexact, fmt)
}

/// `a[..n] /= 10^k` (floor); returns the length and whether a remainder
/// was dropped.
fn div_pow10(a: &mut [u32], n: usize, k: u32) -> (usize, bool) {
    let mut len = n;
    let mut inexact = false;
    let mut left = k;
    while left > 0 {
        let step = if left >= 9 { 9 } else { left };
        let (l2, r) = divmod_small(a, len, small_pow10(step));
        len = l2;
        if r != 0 {
            inexact = true;
        }
        left -= step;
    }
    (len, inexact)
}

/// Rounds the big number `a[..n] * 2^e` to `fmt`.
fn round_big(a: [u32; BIG], n: usize, e: i32, sticky: bool, fmt: u8) -> ((u64, u64), u8) {
    let len = big_bits(&a, n);
    if len <= 128 {
        let (hi, lo) = top128(&a);
        return (encode(false, hi, lo, e, sticky, fmt), PD_OK);
    }
    let sh = len - 128;
    let lost = big_low_bits(&a, n, sh);
    let mut b = a;
    big_shr(&mut b, n, sh);
    let (hi, lo) = top128(&b);
    (
        encode(false, hi, lo, e + sh as i32, sticky || lost, fmt),
        PD_OK,
    )
}

fn big_bits(a: &[u32], n: usize) -> u32 {
    let k = trim(a, n);
    if k == 0 {
        0
    } else {
        32 * (k as u32 - 1) + bit_len_u64(a[k - 1] as u64)
    }
}

/// The low four limbs as `(hi, lo)`.
fn top128(a: &[u32]) -> (u64, u64) {
    if a.len() < 4 {
        return (0, 0);
    }
    let lo = (a[0] as u64) | ((a[1] as u64) << 32);
    let hi = (a[2] as u64) | ((a[3] as u64) << 32);
    (hi, lo)
}

/// True if any bit below `k` of `a[..n]` is set.
fn big_low_bits(a: &[u32], n: usize, k: u32) -> bool {
    let full = (k / 32) as usize;
    let mut i: usize = 0;
    while i < full && i < n && i < a.len() {
        if a[i] != 0 {
            return true;
        }
        i += 1;
    }
    let r = k % 32;
    if r == 0 || full >= a.len() {
        return false;
    }
    a[full] & ((1u32 << r) - 1) != 0
}

/// `a[..n] >>= k`.
fn big_shr(a: &mut [u32], n: usize, k: u32) {
    let limbs = (k / 32) as usize;
    let r = k % 32;
    let mut i: usize = 0;
    while i < n && i < a.len() {
        let src = i + limbs;
        let lo = if src < n && src < a.len() { a[src] } else { 0 };
        let hi = if src + 1 < n && src + 1 < a.len() {
            a[src + 1]
        } else {
            0
        };
        a[i] = if r == 0 {
            lo
        } else {
            (lo >> r) | (hi << (32 - r))
        };
        i += 1;
    }
}
