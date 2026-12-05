//! Integer arithmetic of C on 64-bit patterns: values are `u64` holding
//! the two's-complement bits, operations take the size (in bytes, at most
//! 8) and signedness of the type they run in. Everything wraps; division by
//! zero is `None`.

use crate::consts::*;

/// The low `size` bytes of `v`.
pub fn mask(v: u64, size: u64) -> u64 {
    if size >= 8 {
        v
    } else if size == 0 {
        0
    } else {
        v & ((1u64 << (size * 8)) - 1)
    }
}

/// `v` (of `size` bytes) sign-extended to 64 bits.
pub fn sext(v: u64, size: u64) -> u64 {
    if size >= 8 || size == 0 {
        return v;
    }
    let bits = size * 8;
    let m = mask(v, size);
    if (m >> (bits - 1)) & 1 == 1 {
        m | !((1u64 << bits) - 1)
    } else {
        m
    }
}

/// `v` of `size` bytes, extended to 64 bits by its signedness.
pub fn extend(v: u64, size: u64, signed: bool) -> u64 {
    if signed {
        sext(v, size)
    } else {
        mask(v, size)
    }
}

/// Two's-complement negation.
pub fn neg(v: u64) -> u64 {
    (!v).wrapping_add(1)
}

/// True if the 64-bit pattern is negative as a signed number.
pub fn is_neg(v: u64) -> bool {
    v >> 63 == 1
}

/// The magnitude of a signed 64-bit pattern (2^63 for the minimum).
fn magnitude(v: u64) -> u64 {
    if is_neg(v) {
        neg(v)
    } else {
        v
    }
}

/// `a op b` in the type of `size` bytes and signedness `signed`; `a` and `b`
/// are already in that type (any extension). `None`: division by zero.
pub fn binop(op: u8, a: u64, b: u64, size: u64, signed: bool) -> Option<u64> {
    let x = extend(a, size, signed);
    let y = extend(b, size, signed);
    match op {
        N_ADD => Some(mask(x.wrapping_add(y), size)),
        N_SUB => Some(mask(x.wrapping_sub(y), size)),
        N_MUL => Some(mask(x.wrapping_mul(y), size)),
        N_DIV => quotient(x, y, size, signed),
        N_MOD => remainder(x, y, size, signed),
        N_BAND => Some(mask(x & y, size)),
        N_BOR => Some(mask(x | y, size)),
        N_BXOR => Some(mask(x ^ y, size)),
        _ => Some(compare(op, x, y, signed) as u64),
    }
}

fn quotient(x: u64, y: u64, size: u64, signed: bool) -> Option<u64> {
    if y == 0 {
        return None;
    }
    if !signed {
        return Some(mask(x / y, size));
    }
    let q = magnitude(x) / magnitude(y);
    if is_neg(x) == is_neg(y) {
        Some(mask(q, size))
    } else {
        Some(mask(neg(q), size))
    }
}

fn remainder(x: u64, y: u64, size: u64, signed: bool) -> Option<u64> {
    if y == 0 {
        return None;
    }
    if !signed {
        return Some(mask(x % y, size));
    }
    let r = magnitude(x) % magnitude(y);
    if is_neg(x) {
        Some(mask(neg(r), size))
    } else {
        Some(mask(r, size))
    }
}

/// The order key of a 64-bit value: unsigned as is, signed with the sign
/// bit flipped (so that unsigned comparison of keys orders signed values).
fn key(v: u64, signed: bool) -> u64 {
    if signed {
        v ^ (1u64 << 63)
    } else {
        v
    }
}

/// A comparison (`N_LT` ... `N_NE`) of two extended values: 1 or 0.
pub fn compare(op: u8, x: u64, y: u64, signed: bool) -> u8 {
    let a = key(x, signed);
    let b = key(y, signed);
    match op {
        N_LT => one_if_lt(a, b),
        N_GT => one_if_lt(b, a),
        N_LE => 1 - one_if_lt(b, a),
        N_GE => 1 - one_if_lt(a, b),
        N_EQ => one_if_eq(a, b),
        _ => 1 - one_if_eq(a, b),
    }
}

fn one_if_lt(a: u64, b: u64) -> u8 {
    if a < b {
        1
    } else {
        0
    }
}

fn one_if_eq(a: u64, b: u64) -> u8 {
    if a == b {
        1
    } else {
        0
    }
}

/// `a << count` / `a >> count` in the type of `size` bytes: 0 for a
/// negative count or one of at least the width (gdb's rule for these
/// undefined cases).
pub fn shift(left: bool, a: u64, count: u64, count_negative: bool, size: u64, signed: bool) -> u64 {
    let bits = if size >= 8 { 64 } else { size * 8 };
    if count_negative || count >= bits {
        return 0;
    }
    let x = extend(a, size, signed);
    if left {
        return mask(x << (count as u32), size);
    }
    if signed && is_neg(x) {
        mask(!((!x) >> (count as u32)), size)
    } else {
        mask(x >> (count as u32), size)
    }
}

/// Reads up to 8 little-endian bytes of `b` from `off`.
pub fn le(b: &[u8], off: usize, n: usize) -> u64 {
    let mut v: u64 = 0;
    let mut i: usize = 0;
    while i < n && i < 8 {
        match off.checked_add(i) {
            Some(p) => {
                if p < b.len() {
                    v |= (b[p] as u64) << (8 * i as u32);
                }
            }
            None => {}
        }
        i += 1;
    }
    v
}

/// Writes `n` (at most 8) little-endian bytes of `v` into `b` from `off`
/// (bytes past the end are dropped).
pub fn put_le(b: &mut [u8], off: usize, n: usize, v: u64) {
    let mut i: usize = 0;
    while i < n && i < 8 {
        match off.checked_add(i) {
            Some(p) => {
                if p < b.len() {
                    b[p] = (v >> (8 * i as u32)) as u8;
                }
            }
            None => {}
        }
        i += 1;
    }
}

/// Bits `[shift, shift + bits)` of the little-endian bytes `b` (at most 9
/// bytes are read), for `bits` at most 64 and `shift` below 8.
pub fn bitfield(b: &[u8], shift: u64, bits: u64) -> u64 {
    if bits == 0 || bits > 64 || shift >= 8 {
        return 0;
    }
    let lo = le(b, 0, 8);
    let hi = le(b, 8, 1);
    let v = if shift == 0 {
        lo
    } else {
        (lo >> (shift as u32)) | (hi << ((64 - shift) as u32))
    };
    if bits == 64 {
        v
    } else {
        v & ((1u64 << (bits as u32)) - 1)
    }
}

/// A `bits`-wide value sign-extended to 64 bits.
pub fn sext_bits(v: u64, bits: u64) -> u64 {
    if bits == 0 || bits >= 64 {
        return v;
    }
    let m = v & ((1u64 << (bits as u32)) - 1);
    if (m >> ((bits - 1) as u32)) & 1 == 1 {
        m | !((1u64 << (bits as u32)) - 1)
    } else {
        m
    }
}
