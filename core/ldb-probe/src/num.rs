//! Numbers of captures: an order-preserving 64-bit key for each numeric class
//! (so one comparison orders signed integers, unsigned integers, pointers and
//! doubles), and the log-scale buckets of the quantile histogram.
//!
//! Buckets. A value's magnitude `m` falls in the bucket of its binary
//! exponent `e` and the bit below the leading one (`f`): two buckets per
//! power of two, so a bucket's bounds are within a factor 1.5 of each other.
//! Integers have `e` in 0..=63; doubles have their exponent, every exponent
//! at or below -64 in one bucket and every one at or above 64 (with the
//! infinities and NaNs) in another. A bucket's code is `1 + (e + 64) * 2 +
//! f` (1..=257; 0 is the value zero). Index `HALF + code` holds positive
//! values, `HALF - code` negative ones, `HALF` zero, so bucket indices are
//! in value order.

use crate::{C_FLOAT, C_POINTER, C_SIGNED, C_UNSIGNED};

/// Index of the zero bucket.
pub const HALF: usize = 258;
/// Number of buckets.
pub const NB: usize = 517;
/// The sign bit.
pub const SIGN: u64 = 0x8000000000000000;
/// Highest code (doubles of exponent 64 and above).
pub const TOP_CODE: usize = 257;

/// A class whose values are numbers.
pub fn is_numeric(cls: u8) -> bool {
    cls == C_SIGNED || cls == C_UNSIGNED || cls == C_POINTER || cls == C_FLOAT
}

/// An integer class (signed, unsigned or pointer): key differences are value
/// differences there.
pub fn is_integral(cls: u8) -> bool {
    cls == C_SIGNED || cls == C_UNSIGNED || cls == C_POINTER
}

/// The order-preserving key of `bits` of class `cls`: `key(a) < key(b)`
/// exactly when value `a` < value `b` (for doubles: in IEEE total order,
/// negative NaNs first and positive NaNs last).
pub fn key(cls: u8, bits: u64) -> u64 {
    if cls == C_SIGNED {
        bits ^ SIGN
    } else if cls == C_FLOAT {
        if bits >= SIGN {
            !bits
        } else {
            bits | SIGN
        }
    } else {
        bits
    }
}

/// The bits a key was made from (the inverse of `key`).
pub fn bits_of(cls: u8, k: u64) -> u64 {
    if cls == C_SIGNED {
        k ^ SIGN
    } else if cls == C_FLOAT {
        if k >= SIGN {
            k & !SIGN
        } else {
            !k
        }
    } else {
        k
    }
}

/// Position of the highest set bit of `m` (0 for 0 and 1).
pub fn msb(m: u64) -> u32 {
    let mut x = m;
    let mut n = 0u32;
    while x > 1 {
        x = x >> 1;
        n += 1;
    }
    n
}

/// The value is below zero.
pub fn is_neg(cls: u8, bits: u64) -> bool {
    if cls == C_SIGNED || cls == C_FLOAT {
        bits >= SIGN
    } else {
        false
    }
}

/// The magnitude of an integer value.
pub fn magnitude(cls: u8, bits: u64) -> u64 {
    if cls == C_SIGNED && bits >= SIGN {
        0u64.wrapping_sub(bits)
    } else {
        bits
    }
}

/// Bucket code of an integer magnitude (0 for zero).
pub fn int_code(m: u64) -> usize {
    if m == 0 {
        return 0;
    }
    let e = msb(m);
    let f = if e == 0 { 0 } else { (m >> (e - 1)) & 1 };
    1 + (e as usize + 64) * 2 + f as usize
}

/// Bucket code of a double (0 for zero of either sign).
pub fn float_code(bits: u64) -> usize {
    let exp = (bits >> 52) & 0x7ff;
    let f = (bits >> 51) & 1;
    if exp == 0 {
        if bits & 0x000fffffffffffff == 0 {
            0
        } else {
            1
        }
    } else if exp <= 959 {
        1
    } else if exp >= 1087 {
        TOP_CODE
    } else {
        1 + (exp as usize - 959) * 2 + f as usize
    }
}

/// The histogram bucket of a value.
pub fn bucket(cls: u8, bits: u64) -> usize {
    let code = if cls == C_FLOAT { float_code(bits) } else { int_code(magnitude(cls, bits)) };
    if code == 0 {
        HALF
    } else if is_neg(cls, bits) {
        HALF - code
    } else {
        HALF + code
    }
}

/// Lowest magnitude (as bits of the class, without sign) of bucket code
/// `code`; 0 for a code the class does not use.
pub fn code_lo(cls: u8, code: usize) -> u64 {
    if cls == C_FLOAT {
        float_lo(code)
    } else {
        int_lo(code)
    }
}

/// Highest magnitude of bucket code `code`.
pub fn code_hi(cls: u8, code: usize) -> u64 {
    if cls == C_FLOAT {
        float_hi(code)
    } else {
        int_hi(code)
    }
}

fn int_lo(code: usize) -> u64 {
    if code < 129 || code > 256 {
        return 0;
    }
    let e = ((code - 1) / 2 - 64) as u64;
    let f = ((code - 1) % 2) as u64;
    if e == 0 {
        1
    } else {
        (2 + f) << (e - 1)
    }
}

fn int_hi(code: usize) -> u64 {
    if code < 129 || code > 256 {
        return 0;
    }
    let e = ((code - 1) / 2 - 64) as u64;
    if e == 0 {
        1
    } else {
        int_lo(code) + ((1u64 << (e - 1)) - 1)
    }
}

fn float_lo(code: usize) -> u64 {
    if code == 0 || code > TOP_CODE {
        0
    } else if code <= 2 {
        1
    } else if code == TOP_CODE {
        1087 << 52
    } else {
        let exp = ((code - 1) / 2 + 959) as u64;
        let f = ((code - 1) % 2) as u64;
        (exp << 52) | (f << 51)
    }
}

fn float_hi(code: usize) -> u64 {
    if code == 0 || code > TOP_CODE {
        0
    } else if code <= 2 {
        (960 << 52) - 1
    } else if code == TOP_CODE {
        0x7fffffffffffffff
    } else {
        float_lo(code) | 0x0007ffffffffffff
    }
}

/// The bits of the value of magnitude `m` (bits without sign), negated when
/// `neg`. Signed magnitudes are clamped to what `i64` holds (`2^63` below
/// zero, `2^63 - 1` above).
pub fn with_sign(cls: u8, m: u64, neg: bool) -> u64 {
    if cls == C_SIGNED {
        if neg {
            0u64.wrapping_sub(if m > SIGN { SIGN } else { m })
        } else if m >= SIGN {
            SIGN - 1
        } else {
            m
        }
    } else if !neg {
        m
    } else if cls == C_FLOAT {
        m | SIGN
    } else {
        m
    }
}

/// The lowest key of bucket `idx`.
pub fn key_lo(cls: u8, idx: usize) -> u64 {
    if idx == HALF {
        // Zero; for doubles from -0.0.
        if cls == C_FLOAT {
            key(cls, SIGN)
        } else {
            key(cls, 0)
        }
    } else if idx > HALF && idx < NB {
        key(cls, with_sign(cls, code_lo(cls, idx - HALF), false))
    } else if idx < HALF {
        key(cls, with_sign(cls, code_hi(cls, HALF - idx), true))
    } else {
        0
    }
}

/// The highest key of bucket `idx`.
pub fn key_hi(cls: u8, idx: usize) -> u64 {
    if idx == HALF {
        key(cls, 0)
    } else if idx > HALF && idx < NB {
        key(cls, with_sign(cls, code_hi(cls, idx - HALF), false))
    } else if idx < HALF {
        key(cls, with_sign(cls, code_lo(cls, HALF - idx), true))
    } else {
        0
    }
}
