//! Reading bits from a DEFLATE stream.
//!
//! DEFLATE packs data into bytes starting at the least significant bit. The
//! reader's whole state is `pos`, the number of bits consumed from the start
//! of the input. `peek` returns the bits at `pos` without consuming them,
//! with zeros past the end of the input; `consume` advances `pos` and is the
//! only place that checks the input has enough bits. Decoding therefore never
//! reads past the end: it may look at zeros, but cannot use them.

use crate::Error;

/// Number of bits in `input`.
pub fn bit_len(input: &[u8]) -> Result<usize, Error> {
    match input.len().checked_mul(8) {
        Some(n) => Ok(n),
        None => Err(Error::InputTooLarge),
    }
}

/// Byte `i` of `input`, or 0 past its end.
fn byte_or_zero(input: &[u8], i: usize) -> u64 {
    if i < input.len() {
        input[i] as u64
    } else {
        0
    }
}

/// Byte `base + k` of `input`, or 0 past its end (or if the index overflows).
fn byte_at_or_zero(input: &[u8], base: usize, k: usize) -> u64 {
    match base.checked_add(k) {
        Some(i) => byte_or_zero(input, i),
        None => 0,
    }
}

/// The 8 bytes at `b` as a little-endian `u64`; bytes past the end of
/// `input` read as 0.
pub fn word_at(input: &[u8], b: usize) -> u64 {
    if b <= input.len() && input.len() - b >= 8 {
        let s = &input[b..b + 8];
        match <[u8; 8]>::try_from(s) {
            Ok(a) => u64::from_le_bytes(a),
            Err(_) => 0,
        }
    } else {
        byte_at_or_zero(input, b, 0)
            | (byte_at_or_zero(input, b, 1) << 8)
            | (byte_at_or_zero(input, b, 2) << 16)
            | (byte_at_or_zero(input, b, 3) << 24)
            | (byte_at_or_zero(input, b, 4) << 32)
            | (byte_at_or_zero(input, b, 5) << 40)
            | (byte_at_or_zero(input, b, 6) << 48)
            | (byte_at_or_zero(input, b, 7) << 56)
    }
}

/// The next bits of the stream at bit position `pos`, first bit in bit 0.
/// At least the low 57 bits are stream bits (or zero past the end of the
/// input).
pub fn peek(input: &[u8], pos: usize) -> u64 {
    let w = word_at(input, pos / 8);
    w >> (pos % 8)
}

/// `pos + n`, if the input holds `n` more bits after `pos`.
pub fn consume(input: &[u8], pos: usize, n: usize) -> Result<usize, Error> {
    let limit = bit_len(input)?;
    if pos <= limit && n <= limit - pos {
        Ok(pos + n)
    } else {
        Err(Error::Truncated)
    }
}

/// The low `n` bits of `v`, for `n <= 32`.
pub fn low_bits(v: u64, n: u32) -> u32 {
    if n >= 32 {
        v as u32
    } else {
        (v as u32) & ((1u32 << n) - 1)
    }
}

/// Reads an `n`-bit value (`n <= 32`), first stream bit in bit 0. Returns
/// the value and the new position.
pub fn get(input: &[u8], pos: usize, n: u32) -> Result<(u32, usize), Error> {
    let v = low_bits(peek(input, pos), n);
    let p = consume(input, pos, n as usize)?;
    Ok((v, p))
}

/// The bit position of the next byte boundary at or after `pos`.
pub fn align_to_byte(pos: usize) -> Result<usize, Error> {
    let r = pos % 8;
    if r == 0 {
        Ok(pos)
    } else {
        match pos.checked_add(8 - r) {
            Some(p) => Ok(p),
            None => Err(Error::InputTooLarge),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading() {
        let b = [0b1010_1100u8, 0xff, 0x01];
        assert_eq!(get(&b, 0, 2), Ok((0b00, 2)));
        assert_eq!(get(&b, 2, 3), Ok((0b011, 5)));
        assert_eq!(get(&b, 5, 5), Ok((0b11101, 10)));
        assert_eq!(get(&b, 16, 8), Ok((1, 24)));
        assert_eq!(get(&b, 16, 9), Err(Error::Truncated));
        assert_eq!(get(&b, 24, 0), Ok((0, 24)));
        assert_eq!(get(&b, 25, 0), Err(Error::Truncated));
        assert_eq!(peek(&b, 20), 0);
        assert_eq!(peek(&b, usize::MAX), 0);
        assert_eq!(
            word_at(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 1),
            0x0908_0706_0504_0302
        );
        assert_eq!(word_at(&[1, 2, 3], 1), 0x0302);
        assert_eq!(align_to_byte(9), Ok(16));
        assert_eq!(align_to_byte(16), Ok(16));
        assert_eq!(align_to_byte(usize::MAX), Err(Error::InputTooLarge));
        assert_eq!(consume(&b, usize::MAX, 1), Err(Error::Truncated));
    }
}
