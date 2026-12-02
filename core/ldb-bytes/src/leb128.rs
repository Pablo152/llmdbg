//! LEB128, the variable-length integer encoding used throughout DWARF.
//!
//! Decoders take the buffer and a start offset and return the value with the
//! offset just past it. They never read outside the buffer and never panic.
//!
//! An encoding longer than ten bytes is rejected as `Overflow`, even if the
//! extra bytes are padding that would not change the value.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The buffer ended before the final byte of the number.
    Truncated,
    /// The number does not fit in 64 bits.
    Overflow,
}

/// Decodes an unsigned LEB128 number starting at `start`.
pub fn read_unsigned(buf: &[u8], start: usize) -> Result<(u64, usize), Error> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    let mut pos = start;
    while pos < buf.len() {
        let byte = buf[pos];
        pos += 1;
        let low = (byte & 0x7f) as u64;
        // The tenth byte holds bit 63 only.
        if shift == 63 && low > 1 {
            return Err(Error::Overflow);
        }
        result |= low << shift;
        if byte & 0x80 == 0 {
            return Ok((result, pos));
        }
        shift += 7;
        if shift > 63 {
            return Err(Error::Overflow);
        }
    }
    Err(Error::Truncated)
}

/// Decodes a signed LEB128 number starting at `start`.
pub fn read_signed(buf: &[u8], start: usize) -> Result<(i64, usize), Error> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    let mut pos = start;
    while pos < buf.len() {
        let byte = buf[pos];
        pos += 1;
        let low = (byte & 0x7f) as u64;
        // The tenth byte holds bit 63 and must repeat it as the sign.
        if shift == 63 && low != 0 && low != 0x7f {
            return Err(Error::Overflow);
        }
        result |= low << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            if shift < 64 && byte & 0x40 != 0 {
                result |= u64::MAX << shift;
            }
            return Ok((result as i64, pos));
        }
        if shift > 63 {
            return Err(Error::Overflow);
        }
    }
    Err(Error::Truncated)
}

/// Appends the unsigned LEB128 encoding of `value` to `out`.
pub fn write_unsigned(value: u64, out: &mut Vec<u8>) {
    let mut v = value;
    while v >= 0x80 {
        out.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Appends the signed LEB128 encoding of `value` to `out`.
pub fn write_signed(value: i64, out: &mut Vec<u8>) {
    let mut v = value;
    // Stop once the remaining bits are all copies of the sign bit already written.
    while v < -64 || v > 63 {
        out.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
    out.push((v & 0x7f) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc_u(v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        write_unsigned(v, &mut out);
        out
    }

    fn enc_s(v: i64) -> Vec<u8> {
        let mut out = Vec::new();
        write_signed(v, &mut out);
        out
    }

    #[test]
    fn unsigned_known_values() {
        assert_eq!(enc_u(0), [0x00]);
        assert_eq!(enc_u(127), [0x7f]);
        assert_eq!(enc_u(128), [0x80, 0x01]);
        // The example from the DWARF standard.
        assert_eq!(enc_u(624485), [0xe5, 0x8e, 0x26]);
        assert_eq!(read_unsigned(&[0xe5, 0x8e, 0x26], 0), Ok((624485, 3)));
    }

    #[test]
    fn signed_known_values() {
        assert_eq!(enc_s(0), [0x00]);
        assert_eq!(enc_s(-1), [0x7f]);
        assert_eq!(enc_s(63), [0x3f]);
        assert_eq!(enc_s(64), [0xc0, 0x00]);
        assert_eq!(enc_s(-64), [0x40]);
        assert_eq!(enc_s(-65), [0xbf, 0x7f]);
        // The example from the DWARF standard.
        assert_eq!(enc_s(-123456), [0xc0, 0xbb, 0x78]);
        assert_eq!(read_signed(&[0xc0, 0xbb, 0x78], 0), Ok((-123456, 3)));
    }

    #[test]
    fn round_trips() {
        let mut samples: Vec<u64> = vec![0, 1, 0x7f, 0x80, u64::MAX, u64::MAX - 1, 1 << 63];
        let mut x: u64 = 0x9e3779b97f4a7c15;
        for i in 0..2000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            samples.push(x >> (i % 64));
        }
        for &v in &samples {
            let e = enc_u(v);
            assert_eq!(read_unsigned(&e, 0), Ok((v, e.len())), "unsigned {v:#x}");
            let s = v as i64;
            let e = enc_s(s);
            assert_eq!(read_signed(&e, 0), Ok((s, e.len())), "signed {s}");
        }
        for s in [i64::MIN, i64::MAX, i64::MIN + 1, -1, -64, -65, 63, 64] {
            let e = enc_s(s);
            assert_eq!(read_signed(&e, 0), Ok((s, e.len())), "signed {s}");
        }
    }

    #[test]
    fn errors() {
        assert_eq!(read_unsigned(&[], 0), Err(Error::Truncated));
        assert_eq!(read_unsigned(&[0x80], 0), Err(Error::Truncated));
        assert_eq!(read_unsigned(&[0x00], 5), Err(Error::Truncated));
        let mut ten = vec![0xff; 9];
        ten.push(0x02);
        assert_eq!(read_unsigned(&ten, 0), Err(Error::Overflow));
        assert_eq!(read_unsigned(&[0x80; 11], 0), Err(Error::Overflow));
        let mut ten = vec![0x80; 9];
        ten.push(0x01);
        assert_eq!(read_signed(&ten, 0), Err(Error::Overflow));
        assert_eq!(read_signed(&[0xff], 0), Err(Error::Truncated));
    }

    #[test]
    fn reads_at_offset() {
        let buf = [0xaa, 0xe5, 0x8e, 0x26, 0x7f];
        assert_eq!(read_unsigned(&buf, 1), Ok((624485, 4)));
        assert_eq!(read_signed(&buf, 4), Ok((-1, 5)));
    }
}
