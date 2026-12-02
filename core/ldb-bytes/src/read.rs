//! Bounds-checked little-endian reads from a byte slice.
//!
//! Every function takes the buffer and an offset that may come from untrusted
//! input. None of them panics: an access that would leave the buffer, or an
//! offset computation that would overflow, returns `Error::OutOfBounds`.
//!
//! The code is written for Aeneas: plain `if` checks before each index, checked
//! arithmetic through `checked_add`, no iterators and no closures.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The requested bytes are not all inside the buffer, or computing their
    /// position overflowed.
    OutOfBounds,
}

/// Returns `off + len` if the range `off..off + len` lies inside `buf`.
pub fn range_end(buf: &[u8], off: usize, len: usize) -> Result<usize, Error> {
    match off.checked_add(len) {
        None => Err(Error::OutOfBounds),
        Some(end) => {
            if end > buf.len() {
                Err(Error::OutOfBounds)
            } else {
                Ok(end)
            }
        }
    }
}

/// Reads one byte at `off`.
pub fn u8_at(buf: &[u8], off: usize) -> Result<u8, Error> {
    if off < buf.len() {
        Ok(buf[off])
    } else {
        Err(Error::OutOfBounds)
    }
}

/// Reads a little-endian `u16` at `off`.
pub fn u16_le(buf: &[u8], off: usize) -> Result<u16, Error> {
    let _end = range_end(buf, off, 2)?;
    let b0 = buf[off] as u16;
    let b1 = buf[off + 1] as u16;
    Ok(b0 | (b1 << 8))
}

/// Reads a little-endian 24-bit number at `off` (DWARF `DW_FORM_strx3`,
/// `DW_FORM_addrx3`).
pub fn u24_le(buf: &[u8], off: usize) -> Result<u32, Error> {
    let _end = range_end(buf, off, 3)?;
    let b0 = buf[off] as u32;
    let b1 = buf[off + 1] as u32;
    let b2 = buf[off + 2] as u32;
    Ok(b0 | (b1 << 8) | (b2 << 16))
}

/// Reads a little-endian `u32` at `off`.
pub fn u32_le(buf: &[u8], off: usize) -> Result<u32, Error> {
    let _end = range_end(buf, off, 4)?;
    let b0 = buf[off] as u32;
    let b1 = buf[off + 1] as u32;
    let b2 = buf[off + 2] as u32;
    let b3 = buf[off + 3] as u32;
    Ok(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
}

/// Reads a little-endian `u64` at `off`.
pub fn u64_le(buf: &[u8], off: usize) -> Result<u64, Error> {
    let _end = range_end(buf, off, 8)?;
    let lo = u32_le(buf, off)? as u64;
    let hi = u32_le(buf, off + 4)? as u64;
    Ok(lo | (hi << 32))
}

/// Reads a little-endian `i64` at `off`.
pub fn i64_le(buf: &[u8], off: usize) -> Result<i64, Error> {
    let v = u64_le(buf, off)?;
    Ok(v as i64)
}

/// Returns the sub-slice `buf[off..off + len]`.
pub fn sub(buf: &[u8], off: usize, len: usize) -> Result<&[u8], Error> {
    let end = range_end(buf, off, len)?;
    Ok(&buf[off..end])
}

/// Returns the sub-slice `buf[off..]`.
pub fn tail(buf: &[u8], off: usize) -> Result<&[u8], Error> {
    if off <= buf.len() {
        Ok(&buf[off..])
    } else {
        Err(Error::OutOfBounds)
    }
}

/// Converts a 64-bit file quantity to `usize`, failing if it does not fit.
pub fn usize_from_u64(v: u64) -> Result<usize, Error> {
    if v > usize::MAX as u64 {
        Err(Error::OutOfBounds)
    } else {
        Ok(v as usize)
    }
}

/// Returns the sub-slice described by a 64-bit offset and length, as found in
/// file headers.
pub fn sub_u64(buf: &[u8], off: u64, len: u64) -> Result<&[u8], Error> {
    let o = usize_from_u64(off)?;
    let l = usize_from_u64(len)?;
    sub(buf, o, l)
}

/// Returns the bytes from `off` up to, not including, the first zero byte.
/// Fails if there is no zero byte at or after `off`.
pub fn cstr_at(buf: &[u8], off: usize) -> Result<&[u8], Error> {
    if off > buf.len() {
        return Err(Error::OutOfBounds);
    }
    let mut i = off;
    while i < buf.len() {
        if buf[i] == 0 {
            return Ok(&buf[off..i]);
        }
        i += 1;
    }
    Err(Error::OutOfBounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers() {
        let b = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(u8_at(&b, 8), Ok(9));
        assert_eq!(u8_at(&b, 9), Err(Error::OutOfBounds));
        assert_eq!(u16_le(&b, 0), Ok(0x0201));
        assert_eq!(u16_le(&b, 7), Ok(0x0908));
        assert_eq!(u16_le(&b, 8), Err(Error::OutOfBounds));
        assert_eq!(u24_le(&b, 0), Ok(0x030201));
        assert_eq!(u24_le(&b, 6), Ok(0x090807));
        assert_eq!(u24_le(&b, 7), Err(Error::OutOfBounds));
        assert_eq!(u24_le(&b, 9), Err(Error::OutOfBounds));
        assert_eq!(u24_le(&b, usize::MAX - 1), Err(Error::OutOfBounds));
        assert_eq!(u24_le(&[0xff; 3], 0), Ok(0x00ff_ffff));
        assert_eq!(u32_le(&b, 1), Ok(0x05040302));
        assert_eq!(u32_le(&b, 6), Err(Error::OutOfBounds));
        assert_eq!(u64_le(&b, 1), Ok(0x0908070605040302));
        assert_eq!(u64_le(&b, 2), Err(Error::OutOfBounds));
        assert_eq!(i64_le(&[0xff; 8], 0), Ok(-1));
        assert_eq!(u64_le(&b, usize::MAX), Err(Error::OutOfBounds));
        assert_eq!(u16_le(&b, usize::MAX - 1), Err(Error::OutOfBounds));
    }

    #[test]
    fn slices() {
        let b = [1u8, 2, 3, 0, 5];
        assert_eq!(sub(&b, 1, 2), Ok(&b[1..3]));
        assert_eq!(sub(&b, 5, 0), Ok(&b[5..5]));
        assert_eq!(sub(&b, 4, 2), Err(Error::OutOfBounds));
        assert_eq!(sub(&b, usize::MAX, 2), Err(Error::OutOfBounds));
        assert_eq!(tail(&b, 5), Ok(&b[5..]));
        assert_eq!(tail(&b, 6), Err(Error::OutOfBounds));
        assert_eq!(sub_u64(&b, 1, 4), Ok(&b[1..5]));
        assert_eq!(sub_u64(&b, u64::MAX, 1), Err(Error::OutOfBounds));
        assert_eq!(range_end(&b, 2, 3), Ok(5));
    }

    #[test]
    fn cstr() {
        let b = [b'a', b'b', 0, b'c', 0, b'd'];
        assert_eq!(cstr_at(&b, 0), Ok(&b"ab"[..]));
        assert_eq!(cstr_at(&b, 2), Ok(&b""[..]));
        assert_eq!(cstr_at(&b, 3), Ok(&b"c"[..]));
        assert_eq!(cstr_at(&b, 5), Err(Error::OutOfBounds));
        assert_eq!(cstr_at(&b, 6), Err(Error::OutOfBounds));
        assert_eq!(cstr_at(&b, 7), Err(Error::OutOfBounds));
    }
}
