//! Natural numbers of up to `LIMBS` 32-bit limbs (least significant
//! first), for exact float-to-decimal conversion and integers wider than 64
//! bits.
//!
//! A number is a caller-owned `&mut [u32]` plus its length `n` (the number
//! of significant limbs; `n = 0` is zero). Every function is total: indices
//! are checked against the slice, and an operation whose result would not
//! fit in the slice returns `Err(Error::NumOverflow)` (unreachable for the
//! float formats this crate decodes, whose largest intermediate value needs
//! about 16,500 bits). Each function has one loop with a plain counter.

use crate::Error;

/// Limbs of a float conversion number: 16,896 bits, enough for the 15-bit
/// exponent formats (x87 extended, IEEE binary128).
pub const LIMBS: usize = 528;

/// The length of `a[..n]` without its leading zero limbs.
pub fn trim(a: &[u32], n: usize) -> usize {
    let mut k = if n <= a.len() { n } else { a.len() };
    while k > 0 && a[k - 1] == 0 {
        k -= 1;
    }
    k
}

/// Sets `a` to the 128-bit number `hi:lo`; returns the length.
pub fn set_u128(a: &mut [u32], hi: u64, lo: u64) -> Result<usize, Error> {
    if a.len() < 4 {
        return Err(Error::NumOverflow);
    }
    zero(a);
    a[0] = lo as u32;
    a[1] = (lo >> 32) as u32;
    a[2] = hi as u32;
    a[3] = (hi >> 32) as u32;
    Ok(trim(a, 4))
}

/// Sets every limb to 0.
pub fn zero(a: &mut [u32]) {
    let mut i: usize = 0;
    while i < a.len() {
        a[i] = 0;
        i += 1;
    }
}

/// `a[..n] *= m`; returns the new length.
pub fn mul_small(a: &mut [u32], n: usize, m: u32) -> Result<usize, Error> {
    if n > a.len() {
        return Err(Error::NumOverflow);
    }
    let carry = mul_small_loop(a, n, m);
    if carry == 0 {
        return Ok(trim(a, n));
    }
    if n >= a.len() {
        return Err(Error::NumOverflow);
    }
    a[n] = carry;
    Ok(n + 1)
}

/// The loop of `mul_small`: multiplies the limbs below `n` and returns the
/// carry out of the top one.
fn mul_small_loop(a: &mut [u32], n: usize, m: u32) -> u32 {
    let mut carry: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < a.len() {
        // At most (2^32 - 1)^2 + 2^32 - 1 < 2^64.
        let x = (a[i] as u64) * (m as u64) + carry;
        a[i] = x as u32;
        carry = x >> 32;
        i += 1;
    }
    carry as u32
}

/// `a[..n] += v` for a small `v`; returns the new length.
pub fn add_small(a: &mut [u32], n: usize, v: u32) -> Result<usize, Error> {
    if n > a.len() {
        return Err(Error::NumOverflow);
    }
    if n == 0 {
        return set_small(a, v);
    }
    let carry = add_small_loop(a, n, v);
    if carry == 0 {
        return Ok(trim(a, n));
    }
    if n >= a.len() {
        return Err(Error::NumOverflow);
    }
    a[n] = carry;
    Ok(n + 1)
}

/// Sets `a` (all zero above its length) to the small number `v`.
fn set_small(a: &mut [u32], v: u32) -> Result<usize, Error> {
    if v == 0 {
        return Ok(0);
    }
    if a.len() == 0 {
        return Err(Error::NumOverflow);
    }
    a[0] = v;
    Ok(1)
}

fn add_small_loop(a: &mut [u32], n: usize, v: u32) -> u32 {
    let mut carry: u64 = v as u64;
    let mut i: usize = 0;
    while i < n && i < a.len() && carry != 0 {
        let x = (a[i] as u64) + carry;
        a[i] = x as u32;
        carry = x >> 32;
        i += 1;
    }
    carry as u32
}

/// Divides `a[..n]` by `d` (nonzero) in place; returns the new length and
/// the remainder. A zero divisor leaves `a` alone and returns remainder 0.
pub fn divmod_small(a: &mut [u32], n: usize, d: u32) -> (usize, u32) {
    if d == 0 {
        return (trim(a, n), 0);
    }
    let r = divmod_loop(a, n, d);
    (trim(a, n), r)
}

fn divmod_loop(a: &mut [u32], n: usize, d: u32) -> u32 {
    let mut rem: u64 = 0;
    let mut i = if n <= a.len() { n } else { a.len() };
    while i > 0 {
        i -= 1;
        // rem < d, so cur < d * 2^32 and the quotient fits in 32 bits.
        let cur = (rem << 32) | (a[i] as u64);
        a[i] = (cur / (d as u64)) as u32;
        rem = cur % (d as u64);
    }
    rem as u32
}

/// Compares `a[..an]` with `b[..bn]` (both trimmed): -1, 0 or 1.
pub fn cmp(a: &[u32], an: usize, b: &[u32], bn: usize) -> i8 {
    if an < bn {
        return -1;
    }
    if an > bn {
        return 1;
    }
    cmp_loop(a, b, an)
}

fn cmp_loop(a: &[u32], b: &[u32], n: usize) -> i8 {
    let mut i = n;
    while i > 0 {
        i -= 1;
        if i >= a.len() || i >= b.len() {
            return 0;
        }
        if a[i] < b[i] {
            return -1;
        }
        if a[i] > b[i] {
            return 1;
        }
    }
    0
}

/// `dst = a[..an] + b[..bn]`; returns the length of `dst`.
pub fn add(a: &[u32], an: usize, b: &[u32], bn: usize, dst: &mut [u32]) -> Result<usize, Error> {
    let n = if an > bn { an } else { bn };
    if n > a.len() || n > dst.len() || bn > b.len() || an > a.len() {
        return Err(Error::NumOverflow);
    }
    let carry = add_loop(a, an, b, bn, dst, n);
    if carry == 0 {
        return Ok(trim(dst, n));
    }
    if n >= dst.len() {
        return Err(Error::NumOverflow);
    }
    dst[n] = 1;
    Ok(n + 1)
}

fn add_loop(a: &[u32], an: usize, b: &[u32], bn: usize, dst: &mut [u32], n: usize) -> u32 {
    let mut carry: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < dst.len() {
        let x = if i < an && i < a.len() {
            a[i] as u64
        } else {
            0
        };
        let y = if i < bn && i < b.len() {
            b[i] as u64
        } else {
            0
        };
        let s = x + y + carry;
        dst[i] = s as u32;
        carry = s >> 32;
        i += 1;
    }
    carry as u32
}

/// `a[..an] -= b[..bn]`, for `a >= b`; returns the new length. If `a < b`
/// the result wraps (never used that way).
pub fn sub(a: &mut [u32], an: usize, b: &[u32], bn: usize) -> usize {
    sub_loop(a, an, b, bn);
    trim(a, an)
}

fn sub_loop(a: &mut [u32], an: usize, b: &[u32], bn: usize) {
    let mut borrow: u64 = 0;
    let mut i: usize = 0;
    while i < an && i < a.len() {
        let y = if i < bn && i < b.len() {
            b[i] as u64
        } else {
            0
        };
        let x = a[i] as u64;
        let need = y + borrow;
        if x >= need {
            a[i] = (x - need) as u32;
            borrow = 0;
        } else {
            a[i] = ((x + 0x1_0000_0000) - need) as u32;
            borrow = 1;
        }
        i += 1;
    }
}

/// Copies `a[..n]` to `dst` (which is cleared first); returns `n`.
pub fn copy(a: &[u32], n: usize, dst: &mut [u32]) -> Result<usize, Error> {
    if n > a.len() || n > dst.len() {
        return Err(Error::NumOverflow);
    }
    zero(dst);
    copy_loop(a, n, dst);
    Ok(n)
}

fn copy_loop(a: &[u32], n: usize, dst: &mut [u32]) {
    let mut i: usize = 0;
    while i < n && i < a.len() && i < dst.len() {
        dst[i] = a[i];
        i += 1;
    }
}

/// `a[..n] <<= bits`; returns the new length.
pub fn shl(a: &mut [u32], n: usize, bits: u32) -> Result<usize, Error> {
    let limbs = (bits / 32) as usize;
    let r = bits % 32;
    let n1 = shl_limbs(a, n, limbs)?;
    shl_bits(a, n1, r)
}

/// Moves the limbs up by `k` positions, filling with zeros.
fn shl_limbs(a: &mut [u32], n: usize, k: usize) -> Result<usize, Error> {
    if n == 0 || k == 0 {
        return Ok(n);
    }
    let total = match n.checked_add(k) {
        Some(t) => t,
        None => return Err(Error::NumOverflow),
    };
    if total > a.len() {
        return Err(Error::NumOverflow);
    }
    shl_limbs_loop(a, n, k);
    Ok(total)
}

fn shl_limbs_loop(a: &mut [u32], n: usize, k: usize) {
    let mut i = match n.checked_add(k) {
        Some(t) => t,
        None => 0,
    };
    while i > 0 {
        i -= 1;
        if i < a.len() {
            a[i] = if i >= k && i - k < n { a[i - k] } else { 0 };
        }
    }
}

/// Shifts left by `r` bits (below 32).
fn shl_bits(a: &mut [u32], n: usize, r: u32) -> Result<usize, Error> {
    if r == 0 || n == 0 {
        return Ok(n);
    }
    if n > a.len() || r >= 32 {
        return Err(Error::NumOverflow);
    }
    let carry = shl_bits_loop(a, n, r);
    if carry == 0 {
        return Ok(n);
    }
    if n >= a.len() {
        return Err(Error::NumOverflow);
    }
    a[n] = carry;
    Ok(n + 1)
}

fn shl_bits_loop(a: &mut [u32], n: usize, r: u32) -> u32 {
    let mut carry: u32 = 0;
    let mut i: usize = 0;
    while i < n && i < a.len() {
        let x = a[i];
        a[i] = (x << r) | carry;
        carry = x >> (32 - r);
        i += 1;
    }
    carry
}

/// `a[..n] *= 10^k`; returns the new length.
pub fn mul_pow10(a: &mut [u32], n: usize, k: u32) -> Result<usize, Error> {
    let len = mul_pow10_loop(a, n, k / 9)?;
    mul_small(a, len, small_pow10(k % 9))
}

/// Multiplies by 10^9, `times` times.
fn mul_pow10_loop(a: &mut [u32], n: usize, times: u32) -> Result<usize, Error> {
    let mut len = n;
    let mut i: u32 = 0;
    while i < times {
        len = mul_small(a, len, 1_000_000_000)?;
        i += 1;
    }
    Ok(len)
}

/// 10^k for k below 10.
pub fn small_pow10(k: u32) -> u32 {
    match k {
        0 => 1,
        1 => 10,
        2 => 100,
        3 => 1000,
        4 => 10000,
        5 => 100000,
        6 => 1000000,
        7 => 10000000,
        8 => 100000000,
        _ => 1000000000,
    }
}

/// Number of significant bits of `hi:lo` (0 for 0).
pub fn bit_len_u128(hi: u64, lo: u64) -> u32 {
    if hi != 0 {
        64 + bit_len_u64(hi)
    } else {
        bit_len_u64(lo)
    }
}

/// Number of significant bits of `v` (0 for 0).
pub fn bit_len_u64(v: u64) -> u32 {
    let mut n: u32 = 0;
    let mut x = v;
    while x != 0 && n < 64 {
        n += 1;
        x >>= 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_u128(a: &[u32], n: usize) -> u128 {
        let mut v: u128 = 0;
        for i in (0..n).rev() {
            v = (v << 32) | a[i] as u128;
        }
        v
    }

    #[test]
    fn arithmetic() {
        let mut a = [0u32; 8];
        let n = set_u128(&mut a, 0, 12345).unwrap();
        assert_eq!(n, 1);
        let n = mul_pow10(&mut a, n, 20).unwrap();
        assert_eq!(to_u128(&a, n), 12345u128 * 10u128.pow(20));
        let n = shl(&mut a, n, 7).unwrap();
        assert_eq!(to_u128(&a, n), (12345u128 * 10u128.pow(20)) << 7);
        let (n2, r) = divmod_small(&mut a, n, 10);
        assert_eq!(r as u128, ((12345u128 * 10u128.pow(20)) << 7) % 10);
        assert_eq!(to_u128(&a, n2), ((12345u128 * 10u128.pow(20)) << 7) / 10);
        let mut b = [0u32; 8];
        let bn = set_u128(&mut b, 1, 5).unwrap();
        let mut c = [0u32; 8];
        let cn = add(&a, n2, &b, bn, &mut c).unwrap();
        assert_eq!(to_u128(&c, cn), to_u128(&a, n2) + ((1u128 << 64) + 5));
        let dn = sub(&mut c, cn, &b, bn);
        assert_eq!(to_u128(&c, dn), to_u128(&a, n2));
        assert_eq!(cmp(&c, dn, &a, n2), 0);
        assert_eq!(cmp(&b, bn, &a, n2), -1);
        let mut z = [0u32; 4];
        let zn = add_small(&mut z, 0, 7).unwrap();
        assert_eq!((zn, z[0]), (1, 7));
        let zn = add_small(&mut z, zn, u32::MAX).unwrap();
        assert_eq!(to_u128(&z, zn), 7 + u32::MAX as u128);
        // Overflow of the slice is an error, not a panic.
        let mut t = [u32::MAX; 2];
        assert!(mul_small(&mut t, 2, 2).is_err());
        assert!(shl(&mut t, 2, 64).is_err());
        assert_eq!(bit_len_u128(1, 0), 65);
        assert_eq!(bit_len_u128(0, 0), 0);
    }
}
