//! Floating-point values to decimal text, exactly, with no floating-point
//! arithmetic and no `core::fmt`.
//!
//! Algorithm: the free-format ("shortest") algorithm of Steele and White as
//! presented by Burger and Dybvig (PLDI 1996), in exact integer arithmetic
//! on `num` bignums. For a finite nonzero value it produces the shortest
//! digit string that reads back (with round-half-even input conversion) to
//! the same value, and among those the one closest to the exact value. The
//! rounding interval is the exact interval of decimal values that round to
//! this float: its ends are included when the mantissa is even, and the
//! lower end is half as far when the value is a power of two above the
//! smallest normal (`lower_closer`).
//!
//! Formats: IEEE binary16, bfloat16, binary32, binary64, binary128 and the
//! x87 80-bit extended format (stored in 10, 12 or 16 bytes). Values are
//! little-endian.
//!
//! Layout of the text: like C's `%g` without trailing zeros: positional for
//! decimal exponents from -5 to 16 (`0.001`, `123.5`, `1e+20`), otherwise
//! scientific with at least two exponent digits (`1.5e-07`). Infinities are
//! `inf`/`-inf`, NaNs `nan(0x<mantissa field>)` with a leading `-` if the
//! sign bit is set (as gdb prints them), zeros `0`/`-0`.

use crate::num::{add, bit_len_u128, cmp, mul_pow10, mul_small, set_u128, shl, sub, LIMBS};
use crate::out::{push, push_hex_digits, push_str, push_u64, Tok};
use crate::Error;

/// Float formats.
pub const FF_NONE: u8 = 0;
pub const FF_BINARY16: u8 = 1;
pub const FF_BFLOAT16: u8 = 2;
pub const FF_BINARY32: u8 = 3;
pub const FF_BINARY64: u8 = 4;
pub const FF_X87: u8 = 5;
pub const FF_BINARY128: u8 = 6;

/// Classes of a decoded value.
pub const FC_ZERO: u8 = 0;
pub const FC_FINITE: u8 = 1;
pub const FC_INF: u8 = 2;
pub const FC_NAN: u8 = 3;

/// A decoded float: `(-1)^neg * mant * 2^exp` for finite values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    pub class: u8,
    pub neg: bool,
    /// Mantissa (high and low 64 bits); the NaN payload for NaNs.
    pub mant_hi: u64,
    pub mant_lo: u64,
    pub exp: i32,
    /// Precision in bits, including the leading bit.
    pub prec: u32,
    /// Exponent of the subnormal numbers (`exp` of the smallest values).
    pub min_exp: i32,
}

/// The parameters of an IEEE interchange format: total bits, fraction
/// bits, exponent bits.
fn ieee_params(fmt: u8) -> (u32, u32, u32) {
    match fmt {
        FF_BINARY16 => (16, 10, 5),
        FF_BFLOAT16 => (16, 7, 8),
        FF_BINARY32 => (32, 23, 8),
        FF_BINARY64 => (64, 52, 11),
        _ => (128, 112, 15),
    }
}

/// The number of bytes a format occupies at least.
pub fn format_bytes(fmt: u8) -> usize {
    match fmt {
        FF_BINARY16 => 2,
        FF_BFLOAT16 => 2,
        FF_BINARY32 => 4,
        FF_BINARY64 => 8,
        FF_X87 => 10,
        FF_BINARY128 => 16,
        _ => 0,
    }
}

/// Bits `[from, from + n)` of the 128-bit number `hi:lo`, for `n` at most
/// 64.
fn field(hi: u64, lo: u64, from: u32, n: u32) -> u64 {
    let (_h, l) = shr128(hi, lo, from);
    if n >= 64 {
        l
    } else {
        l & ((1u64 << n) - 1)
    }
}

/// `hi:lo >> k`.
fn shr128(hi: u64, lo: u64, k: u32) -> (u64, u64) {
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

/// Decodes an IEEE value whose bits are `hi:lo`.
fn decode_ieee(hi: u64, lo: u64, fmt: u8) -> Decoded {
    let (total, frac_bits, exp_bits) = ieee_params(fmt);
    let bias = ((1u32 << (exp_bits - 1)) - 1) as i32;
    let sign = is_nonzero(field(hi, lo, total - 1, 1));
    let e = field(hi, lo, frac_bits, exp_bits) as u32;
    let (fh, fl) = frac128(hi, lo, frac_bits);
    let emax = (1u32 << exp_bits) - 1;
    let min_exp = 1 - bias - frac_bits as i32;
    let class = ieee_class(e, emax, is_zero128(fh, fl));
    let (mh, ml) = ieee_mantissa(fh, fl, e, emax, frac_bits);
    let exp = ieee_exponent(e, bias, frac_bits, min_exp);
    Decoded {
        class,
        neg: sign,
        mant_hi: mh,
        mant_lo: ml,
        exp,
        prec: frac_bits + 1,
        min_exp,
    }
}

/// The class from the biased exponent field `e` and whether the fraction
/// is zero.
fn ieee_class(e: u32, emax: u32, zero_frac: bool) -> u8 {
    if e == emax {
        if zero_frac {
            FC_INF
        } else {
            FC_NAN
        }
    } else if e == 0 {
        if zero_frac {
            FC_ZERO
        } else {
            FC_FINITE
        }
    } else {
        FC_FINITE
    }
}

/// The mantissa: the fraction, with the implicit bit for normal numbers.
fn ieee_mantissa(fh: u64, fl: u64, e: u32, emax: u32, frac_bits: u32) -> (u64, u64) {
    if e == 0 || e == emax {
        (fh, fl)
    } else {
        with_bit(fh, fl, frac_bits)
    }
}

/// The exponent of the mantissa's last bit.
fn ieee_exponent(e: u32, bias: i32, frac_bits: u32, min_exp: i32) -> i32 {
    if e == 0 {
        min_exp
    } else {
        e as i32 - bias - frac_bits as i32
    }
}

/// The low `bits` bits (at most 127) of `hi:lo`.
fn frac128(hi: u64, lo: u64, bits: u32) -> (u64, u64) {
    if bits >= 64 {
        let hb = bits - 64;
        (hi & ((1u64 << hb) - 1), lo)
    } else {
        (0, lo & ((1u64 << bits) - 1))
    }
}

/// `hi:lo` with bit `b` (below 128) set.
fn with_bit(hi: u64, lo: u64, b: u32) -> (u64, u64) {
    if b >= 64 {
        (hi | (1u64 << (b - 64)), lo)
    } else {
        (hi, lo | (1u64 << b))
    }
}

/// Decodes an x87 extended value: `lo` is the 64-bit mantissa with its
/// explicit integer bit, the low 16 bits of `hi` the sign and exponent.
fn decode_x87(hi: u64, lo: u64) -> Decoded {
    let e = (hi & 0x7fff) as u32;
    let sign = is_nonzero((hi >> 15) & 1);
    let min_exp: i32 = 1 - 16383 - 63;
    let class = x87_class(e, lo);
    let exp = ieee_exponent(e, 16383, 63, min_exp);
    Decoded {
        class,
        neg: sign,
        mant_hi: 0,
        mant_lo: lo,
        exp,
        prec: 64,
        min_exp,
    }
}

/// The class of an x87 value from its exponent field and mantissa.
fn x87_class(e: u32, m: u64) -> u8 {
    if e == 0x7fff {
        if m << 1 == 0 {
            FC_INF
        } else {
            FC_NAN
        }
    } else if m == 0 {
        FC_ZERO
    } else {
        FC_FINITE
    }
}

/// Reads up to 16 little-endian bytes as `hi:lo`.
pub fn le128(b: &[u8]) -> (u64, u64) {
    let mut lo: u64 = 0;
    let mut hi: u64 = 0;
    let mut i: usize = 0;
    while i < b.len() && i < 16 {
        if i < 8 {
            lo |= (b[i] as u64) << (8 * i as u32);
        } else {
            hi |= (b[i] as u64) << (8 * (i - 8) as u32);
        }
        i += 1;
    }
    (hi, lo)
}

/// Decodes the value in `b` (at least `format_bytes(fmt)` bytes).
pub fn decode(b: &[u8], fmt: u8) -> Decoded {
    let (hi, lo) = le128(b);
    if fmt == FF_X87 {
        decode_x87(hi, lo)
    } else {
        decode_ieee(hi, lo, fmt)
    }
}

// ---------------------------------------------------------------------------
// Shortest digits

/// Up to 40 decimal digits (values 0 to 9) and the decimal point position:
/// the value is `0.d1 d2 ... dn * 10^k`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digits {
    pub d: [u8; 40],
    pub n: usize,
    pub k: i32,
}

const NO_DIGITS: Digits = Digits {
    d: [0; 40],
    n: 0,
    k: 0,
};

fn push_digit(g: Digits, d: u8) -> Digits {
    let mut r = g;
    if r.n < 40 {
        r.d[r.n] = d;
        r.n += 1;
    }
    r
}

/// Lengths of the four numbers of the algorithm: `r`, `s`, `m+`, `m-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lens {
    r: usize,
    s: usize,
    mp: usize,
    mm: usize,
}

/// The initial `r`, `s`, `m+`, `m-` for `f * 2^e` (Burger and Dybvig,
/// table 1).
fn setup(
    r: &mut [u32],
    s: &mut [u32],
    mp: &mut [u32],
    mm: &mut [u32],
    f_hi: u64,
    f_lo: u64,
    e: i32,
    lower_closer: bool,
) -> Result<Lens, Error> {
    let extra: u32 = if lower_closer { 1 } else { 0 };
    let rn0 = set_u128(r, f_hi, f_lo)?;
    let mpn0 = set_u128(mp, 0, 1)?;
    let mmn0 = set_u128(mm, 0, 1)?;
    let sn0 = set_u128(s, 0, 1)?;
    if e >= 0 {
        let ue = e as u32;
        let rn = shl(r, rn0, ue + 1 + extra)?;
        let sn = shl(s, sn0, 1 + extra)?;
        let mpn = shl(mp, mpn0, ue + extra)?;
        let mmn = shl(mm, mmn0, ue)?;
        Ok(Lens {
            r: rn,
            s: sn,
            mp: mpn,
            mm: mmn,
        })
    } else {
        let ne = (0i64 - e as i64) as u32;
        let rn = shl(r, rn0, 1 + extra)?;
        let sn = shl(s, sn0, ne + 1 + extra)?;
        let mpn = shl(mp, mpn0, extra)?;
        Ok(Lens {
            r: rn,
            s: sn,
            mp: mpn,
            mm: mmn0,
        })
    }
}

/// An estimate of `ceil(log10(f * 2^e))` within one, from `x = e +
/// bitlen(f) - 1` (78913 / 2^18 is log10(2) to six digits).
fn estimate_k(x: i32) -> i32 {
    if x >= 0 {
        (((x as u64) * 78913 + 262143) / 262144) as i32
    } else {
        let m = (0i64 - x as i64) as u64;
        0 - ((m * 78913) / 262144) as i32
    }
}

/// Scales by `10^k`: `s` for `k >= 0`, else `r`, `m+` and `m-`.
fn scale(
    r: &mut [u32],
    s: &mut [u32],
    mp: &mut [u32],
    mm: &mut [u32],
    l: Lens,
    k: i32,
) -> Result<Lens, Error> {
    if k >= 0 {
        let sn = mul_pow10(s, l.s, k as u32)?;
        Ok(Lens {
            r: l.r,
            s: sn,
            mp: l.mp,
            mm: l.mm,
        })
    } else {
        let nk = (0i64 - k as i64) as u32;
        let rn = mul_pow10(r, l.r, nk)?;
        let mpn = mul_pow10(mp, l.mp, nk)?;
        let mmn = mul_pow10(mm, l.mm, nk)?;
        Ok(Lens {
            r: rn,
            s: l.s,
            mp: mpn,
            mm: mmn,
        })
    }
}

/// True if `r + m+` reaches `s` (`>=` when the high end is included).
fn high_reached(
    r: &[u32],
    mp: &[u32],
    s: &[u32],
    t: &mut [u32],
    l: Lens,
    high_ok: bool,
) -> Result<bool, Error> {
    let tn = add(r, l.r, mp, l.mp, t)?;
    let c = cmp(t, tn, s, l.s);
    if high_ok {
        Ok(c >= 0)
    } else {
        Ok(c > 0)
    }
}

/// Raises `k` while `r + m+` reaches `s` (at most four times; the estimate
/// is off by at most one).
fn fixup_up(
    r: &[u32],
    s: &mut [u32],
    mp: &[u32],
    t: &mut [u32],
    l: Lens,
    k: i32,
    high_ok: bool,
) -> Result<(Lens, i32), Error> {
    let mut cur = l;
    let mut kk = k;
    let mut i: u32 = 0;
    while i < 4 {
        if !high_reached(r, mp, s, t, cur, high_ok)? {
            return Ok((cur, kk));
        }
        cur.s = mul_small(s, cur.s, 10)?;
        kk += 1;
        i += 1;
    }
    Ok((cur, kk))
}

/// True if `(r + m+) * 10` stays below `s`: the first digit would be 0.
fn first_digit_zero(
    r: &[u32],
    mp: &[u32],
    s: &[u32],
    t: &mut [u32],
    l: Lens,
    high_ok: bool,
) -> Result<bool, Error> {
    let tn0 = add(r, l.r, mp, l.mp, t)?;
    let tn = mul_small(t, tn0, 10)?;
    let c = cmp(t, tn, s, l.s);
    if high_ok {
        Ok(c < 0)
    } else {
        Ok(c <= 0)
    }
}

/// Lowers `k` while the first digit would be 0 (at most four times).
fn fixup_down(
    r: &mut [u32],
    s: &[u32],
    mp: &mut [u32],
    mm: &mut [u32],
    t: &mut [u32],
    l: Lens,
    k: i32,
    high_ok: bool,
) -> Result<(Lens, i32), Error> {
    let mut cur = l;
    let mut kk = k;
    let mut i: u32 = 0;
    while i < 4 {
        if !first_digit_zero(r, mp, s, t, cur, high_ok)? {
            return Ok((cur, kk));
        }
        cur = times10(r, mp, mm, cur)?;
        kk -= 1;
        i += 1;
    }
    Ok((cur, kk))
}

/// `r`, `m+`, `m-` times 10.
fn times10(r: &mut [u32], mp: &mut [u32], mm: &mut [u32], l: Lens) -> Result<Lens, Error> {
    let rn = mul_small(r, l.r, 10)?;
    let mpn = mul_small(mp, l.mp, 10)?;
    let mmn = mul_small(mm, l.mm, 10)?;
    Ok(Lens {
        r: rn,
        s: l.s,
        mp: mpn,
        mm: mmn,
    })
}

/// `r / s` for `r < 10 s`, leaving `r mod s` in `r`: returns the digit and
/// the new length of `r`.
fn digit(r: &mut [u32], rn: usize, s: &[u32], sn: usize) -> (u8, usize) {
    let mut d: u8 = 0;
    let mut n = rn;
    while d < 10 {
        if cmp(r, n, s, sn) < 0 {
            return (d, n);
        }
        n = sub(r, n, s, sn);
        d += 1;
    }
    (d, n)
}

/// One step of digit generation: the next digit, and whether it is the
/// last (`Some(last digit)`).
fn next_digit(
    r: &mut [u32],
    s: &[u32],
    mp: &mut [u32],
    mm: &mut [u32],
    t: &mut [u32],
    l: Lens,
    even: bool,
) -> Result<(u8, bool, Lens), Error> {
    let l1 = times10(r, mp, mm, l)?;
    let (d, rn) = digit(r, l1.r, s, l1.s);
    let l2 = Lens {
        r: rn,
        s: l1.s,
        mp: l1.mp,
        mm: l1.mm,
    };
    let c_low = cmp(r, l2.r, mm, l2.mm);
    let tc1 = low_reached(c_low, even);
    let tc2 = high_reached(r, mp, s, t, l2, even)?;
    let last = final_digit(r, s, t, l2, d, tc1, tc2)?;
    let stop = if tc1 { true } else { tc2 };
    Ok((last, stop, l2))
}

/// The digit to emit given the two termination tests.
fn final_digit(
    r: &[u32],
    s: &[u32],
    t: &mut [u32],
    l: Lens,
    d: u8,
    tc1: bool,
    tc2: bool,
) -> Result<u8, Error> {
    if !tc2 {
        return Ok(d);
    }
    let up = if d < 9 { d + 1 } else { 9 };
    if !tc1 {
        return Ok(up);
    }
    // Both ends are close: choose the nearer digit, the upper one on a tie
    // (as Burger and Dybvig, and Rust's and Ryu's shortest modes).
    let tn = add(r, l.r, r, l.r, t)?;
    if cmp(t, tn, s, l.s) < 0 {
        Ok(d)
    } else {
        Ok(up)
    }
}

/// Generates digits until the termination test holds (at most 40).
fn generate(
    r: &mut [u32],
    s: &[u32],
    mp: &mut [u32],
    mm: &mut [u32],
    t: &mut [u32],
    l: Lens,
    k: i32,
    even: bool,
) -> Result<Digits, Error> {
    let mut g = NO_DIGITS;
    g.k = k;
    let mut cur = l;
    while g.n < 40 {
        let (d, stop, next) = next_digit(r, s, mp, mm, t, cur, even)?;
        g = push_digit(g, d);
        if stop {
            return Ok(g);
        }
        cur = next;
    }
    Ok(g)
}

/// The shortest digits of the finite nonzero value `x`. A value outside the
/// formats `decode` produces (precision 1 to 113, exponent within 20000,
/// mantissa nonzero) gives `Err(NumOverflow)`.
pub fn shortest(x: Decoded) -> Result<Digits, Error> {
    if x.prec == 0
        || x.prec > 113
        || x.exp < -20000
        || x.exp > 20000
        || x.min_exp < -20000
        || x.min_exp > 20000
    {
        return Err(Error::NumOverflow);
    }
    if x.mant_hi == 0 && x.mant_lo == 0 {
        return Err(Error::NumOverflow);
    }
    shortest_checked(x)
}

/// `shortest` on a checked value.
fn shortest_checked(x: Decoded) -> Result<Digits, Error> {
    let mut r = [0u32; LIMBS];
    let mut s = [0u32; LIMBS];
    let mut mp = [0u32; LIMBS];
    let mut mm = [0u32; LIMBS];
    let mut t = [0u32; LIMBS];
    let bits = bit_len_u128(x.mant_hi, x.mant_lo);
    let top = x.prec - 1;
    let lower_closer = is_lower_closer(x, bits, top);
    let even = is_even(x.mant_lo);
    let l0 = setup(
        &mut r,
        &mut s,
        &mut mp,
        &mut mm,
        x.mant_hi,
        x.mant_lo,
        x.exp,
        lower_closer,
    )?;
    let k0 = estimate_k(x.exp + bits as i32 - 1);
    let l1 = scale(&mut r, &mut s, &mut mp, &mut mm, l0, k0)?;
    let (l2, k1) = fixup_up(&r, &mut s, &mp, &mut t, l1, k0, even)?;
    let (l3, k2) = fixup_down(&mut r, &s, &mut mp, &mut mm, &mut t, l2, k1, even)?;
    generate(&mut r, &s, &mut mp, &mut mm, &mut t, l3, k2, even)
}

/// True if the predecessor of `x` is half as far as its successor: `x` is
/// a power of two above the subnormal range.
fn is_lower_closer(x: Decoded, bits: u32, top: u32) -> bool {
    if bits == x.prec && x.exp > x.min_exp {
        is_power_of_two(x.mant_hi, x.mant_lo, top)
    } else {
        false
    }
}

fn is_even(v: u64) -> bool {
    v & 1 == 0
}

fn is_nonzero(v: u64) -> bool {
    v != 0
}

fn is_zero128(hi: u64, lo: u64) -> bool {
    hi == 0 && lo == 0
}

/// True if `r` is within `m-` of the low end (`c` compares `r` with
/// `m-`; the end is included when `ok`).
fn low_reached(c: i8, ok: bool) -> bool {
    if ok {
        c <= 0
    } else {
        c < 0
    }
}

/// True if `hi:lo` is exactly `2^b`.
fn is_power_of_two(hi: u64, lo: u64, b: u32) -> bool {
    if b >= 128 {
        return false;
    }
    let (ph, pl) = with_bit(0, 0, b);
    hi == ph && lo == pl
}

// ---------------------------------------------------------------------------
// Text

/// Appends the digits `g.d[from..to]`.
fn push_digits(t: Tok, g: Digits, from: usize, to: usize) -> Tok {
    let mut r = t;
    let mut i = from;
    while i < to && i < g.n && i < 40 {
        r = push(r, b'0' + g.d[i]);
        i += 1;
    }
    r
}

/// Appends `n` zeros (as many as fit in the token).
fn push_zeros(t: Tok, n: u32) -> Tok {
    let mut r = t;
    let mut i: u32 = 0;
    while i < n && i < 64 {
        r = push(r, b'0');
        i += 1;
    }
    r
}

/// Positional notation of `0.digits * 10^k` for `-4 <= k <= 17`.
fn positional(t: Tok, g: Digits) -> Tok {
    let n = g.n as i32;
    if g.k <= 0 {
        let t1 = push_zeros(push_str(t, b"0."), (0i64 - g.k as i64) as u32);
        push_digits(t1, g, 0, g.n)
    } else if g.k >= n {
        push_zeros(push_digits(t, g, 0, g.n), (g.k as i64 - n as i64) as u32)
    } else {
        let t1 = push(push_digits(t, g, 0, g.k as usize), b'.');
        push_digits(t1, g, g.k as usize, g.n)
    }
}

/// Scientific notation `d.ddde+XX`.
fn scientific(t: Tok, g: Digits) -> Tok {
    let t1 = push_digits(t, g, 0, 1);
    let t2 = if g.n > 1 {
        push_digits(push(t1, b'.'), g, 1, g.n)
    } else {
        t1
    };
    let e = g.k as i64 - 1;
    let t3 = if e < 0 {
        push_str(t2, b"e-")
    } else {
        push_str(t2, b"e+")
    };
    let a = if e < 0 { (0 - e) as u64 } else { e as u64 };
    let t4 = if a < 10 { push(t3, b'0') } else { t3 };
    push_u64(t4, a)
}

/// Appends the text of finite digits.
pub fn push_digits_text(t: Tok, g: Digits) -> Tok {
    if g.k < -3 || g.k > 17 {
        scientific(t, g)
    } else {
        positional(t, g)
    }
}

/// Appends the text of a decoded value.
pub fn push_float(t: Tok, x: Decoded) -> Result<Tok, Error> {
    let t1 = if x.neg { push(t, b'-') } else { t };
    match x.class {
        FC_ZERO => Ok(push(t1, b'0')),
        FC_INF => Ok(push_str(t1, b"inf")),
        FC_NAN => Ok(push(
            push_hex_digits(push_str(t1, b"nan(0x"), nan_payload(x)),
            b')',
        )),
        _ => {
            let g = shortest(x)?;
            Ok(push_digits_text(t1, g))
        }
    }
}

/// The payload shown for a NaN: the fraction field (64 bits at most; the
/// low 64 bits of a binary128 fraction).
fn nan_payload(x: Decoded) -> u64 {
    x.mant_lo
}

/// Appends the text of the float of format `fmt` in `b`.
pub fn push_float_bytes(t: Tok, b: &[u8], fmt: u8) -> Result<Tok, Error> {
    push_float(t, decode(b, fmt))
}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;
    use crate::out::{bytes, EMPTY_TOK};

    fn text(b: &[u8], fmt: u8) -> String {
        String::from_utf8(bytes(&push_float_bytes(EMPTY_TOK, b, fmt).unwrap()).to_vec()).unwrap()
    }

    fn f64s(v: f64) -> String {
        text(&v.to_le_bytes(), FF_BINARY64)
    }

    fn f32s(v: f32) -> String {
        text(&v.to_le_bytes(), FF_BINARY32)
    }

    #[test]
    fn simple() {
        assert_eq!(f64s(0.0), "0");
        assert_eq!(f64s(-0.0), "-0");
        assert_eq!(f64s(1.0), "1");
        assert_eq!(f64s(0.1), "0.1");
        assert_eq!(f64s(3.14), "3.14");
        assert_eq!(f64s(-2.5), "-2.5");
        assert_eq!(f64s(100.0), "100");
        assert_eq!(f64s(1e20), "1e+20");
        assert_eq!(f64s(1.5e-7), "1.5e-07");
        assert_eq!(f64s(0.001), "0.001");
        assert_eq!(f64s(0.0001), "0.0001");
        assert_eq!(f64s(0.00001), "1e-05");
        assert_eq!(f64s(f64::INFINITY), "inf");
        assert_eq!(f64s(f64::NEG_INFINITY), "-inf");
        assert_eq!(f64s(f64::NAN), "nan(0x8000000000000)");
        assert_eq!(f64s(f64::MAX), "1.7976931348623157e+308");
        assert_eq!(f64s(f64::MIN_POSITIVE), "2.2250738585072014e-308");
        assert_eq!(f64s(5e-324), "5e-324");
        assert_eq!(f32s(0.1), "0.1");
        assert_eq!(f32s(16777216.0), "16777216");
        assert_eq!(f32s(f32::MAX), "3.4028235e+38");
        assert_eq!(f32s(1e-45), "1e-45");
    }
}
