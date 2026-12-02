//! Raw DEFLATE decoding (RFC 1951) into a buffer of known size.

use crate::bits;
use crate::huffman;
use crate::huffman::{CL_ROOT, CL_TABLE_LEN, DIST_ROOT, DIST_TABLE_LEN, LIT_ROOT, LIT_TABLE_LEN};
use crate::Error;
use ldb_bytes::read;

/// Base lengths for literal/length symbols 257..=285.
pub const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
/// Extra bits for literal/length symbols 257..=285.
pub const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// Base distances for distance symbols 0..=29.
pub const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
/// Extra bits for distance symbols 0..=29.
pub const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// Order in which a dynamic block header sends the code-length code lengths.
pub const CL_ORDER: [u8; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Most literal/length codes a dynamic block may declare.
pub const MAX_LIT_CODES: usize = 286;
/// Most distance codes a dynamic block may declare.
pub const MAX_DIST_CODES: usize = 30;
/// Room for all code lengths of the fixed code, which is the largest.
pub const LENS_LEN: usize = 320; // 288 + 32

/// Decodes the raw DEFLATE stream at the start of `input` into `out`, which
/// it must fill exactly. Returns the number of input bytes the stream
/// occupies (its final byte may be partly used).
pub fn inflate(input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let mut lit = [0u32; LIT_TABLE_LEN];
    let mut dist = [0u32; DIST_TABLE_LEN];
    let (pos, o) = blocks(input, 0, out, &mut lit, &mut dist)?;
    if o != out.len() {
        return Err(Error::OutputShort);
    }
    let end = bits::align_to_byte(pos)?;
    Ok(end / 8)
}

/// Decodes blocks from bit position `pos` until the final one, writing from
/// the start of `out`. Returns the bit position after the final block and
/// the number of bytes written.
pub fn blocks(
    input: &[u8],
    pos: usize,
    out: &mut [u8],
    lit: &mut [u32],
    dist: &mut [u32],
) -> Result<(usize, usize), Error> {
    let mut p = pos;
    let mut o: usize = 0;
    loop {
        let (bfinal, p1) = bits::get(input, p, 1)?;
        let (btype, p2) = bits::get(input, p1, 2)?;
        let (p3, o3) = block(input, p2, btype, out, o, lit, dist)?;
        p = p3;
        o = o3;
        if bfinal == 1 {
            return Ok((p, o));
        }
    }
}

/// Decodes the body of one block of type `btype`, starting at bit `pos` just
/// after the block header, writing at `out[o..]`. Returns the new bit
/// position and output position.
pub fn block(
    input: &[u8],
    pos: usize,
    btype: u32,
    out: &mut [u8],
    o: usize,
    lit: &mut [u32],
    dist: &mut [u32],
) -> Result<(usize, usize), Error> {
    if btype == 0 {
        stored(input, pos, out, o)
    } else if btype == 1 {
        fixed_tables(lit, dist)?;
        codes(input, pos, out, o, lit, dist)
    } else if btype == 2 {
        let p = dynamic_tables(input, pos, lit, dist)?;
        codes(input, p, out, o, lit, dist)
    } else {
        Err(Error::BadBlockType)
    }
}

/// Copies `src[s..s + n]` to `dst[d..d + n]`, both ranges already checked.
fn copy_bytes(src: &[u8], s: usize, dst: &mut [u8], d: usize, n: usize) {
    let mut i: usize = 0;
    while i < n && s + i < src.len() && d + i < dst.len() {
        dst[d + i] = src[s + i];
        i += 1;
    }
}

/// A stored block: skips to the byte boundary, reads `LEN` and `NLEN`, and
/// copies `LEN` bytes.
pub fn stored(input: &[u8], pos: usize, out: &mut [u8], o: usize) -> Result<(usize, usize), Error> {
    let b = bits::align_to_byte(pos)? / 8;
    let len = match read::u16_le(input, b) {
        Ok(v) => v,
        Err(_) => return Err(Error::Truncated),
    };
    let nlen = match read::u16_le(input, b + 2) {
        Ok(v) => v,
        Err(_) => return Err(Error::Truncated),
    };
    if len != !nlen {
        return Err(Error::BadStoredLength);
    }
    let n = len as usize;
    let start = b + 4;
    let end = match read::range_end(input, start, n) {
        Ok(e) => e,
        Err(_) => return Err(Error::Truncated),
    };
    if o > out.len() || n > out.len() - o {
        return Err(Error::OutputOverflow);
    }
    copy_bytes(input, start, out, o, n);
    let p = match end.checked_mul(8) {
        Some(x) => x,
        None => return Err(Error::InputTooLarge),
    };
    Ok((p, o + n))
}

/// Code length of literal/length symbol `s` in the fixed code.
fn fixed_lit_len(s: usize) -> u8 {
    if s < 144 {
        8
    } else if s < 256 {
        9
    } else if s < 280 {
        7
    } else {
        8
    }
}

/// The code lengths of the fixed literal/length code (288 symbols).
pub fn fixed_lit_lens() -> [u8; 288] {
    let mut lens = [0u8; 288];
    let mut s: usize = 0;
    while s < 288 {
        lens[s] = fixed_lit_len(s);
        s += 1;
    }
    lens
}

/// Builds the tables of the fixed code (RFC 1951, section 3.2.6).
pub fn fixed_tables(lit: &mut [u32], dist: &mut [u32]) -> Result<(), Error> {
    let lens = fixed_lit_lens();
    huffman::build(&lens, lit, LIT_ROOT, false)?;
    // 32 codewords of 5 bits; symbols 30 and 31 have codewords but are
    // invalid, which `length_distance` checks.
    let dlens = [5u8; 32];
    huffman::build(&dlens, dist, DIST_ROOT, false)
}

/// Reads the `hclen` 3-bit code-length code lengths of a dynamic block
/// header, in `CL_ORDER`.
pub fn cl_lens(input: &[u8], pos: usize, hclen: usize) -> Result<([u8; 19], usize), Error> {
    let mut lens = [0u8; 19];
    let mut p = pos;
    let mut i: usize = 0;
    while i < hclen && i < 19 {
        let (v, p1) = bits::get(input, p, 3)?;
        lens[CL_ORDER[i] as usize] = v as u8;
        p = p1;
        i += 1;
    }
    Ok((lens, p))
}

/// Sets `lens[i..i + n]` to `v`; the caller has checked `i + n <= LENS_LEN`.
fn repeat_len(lens: &mut [u8; LENS_LEN], i: usize, n: usize, v: u8) {
    let mut k: usize = 0;
    while k < n && i + k < LENS_LEN {
        lens[i + k] = v;
        k += 1;
    }
}

/// Decodes `n` (at most `LENS_LEN`) literal/length and distance code
/// lengths with the code-length code in `cl`. Returns the lengths and the
/// new bit position.
pub fn code_lens(
    input: &[u8],
    pos: usize,
    cl: &[u32],
    n: usize,
) -> Result<([u8; LENS_LEN], usize), Error> {
    let mut lens = [0u8; LENS_LEN];
    let mut p = pos;
    let mut i: usize = 0;
    while i < n {
        let (sym, p1) = huffman::decode(input, p, cl, CL_ROOT)?;
        if sym < 16 {
            if i >= LENS_LEN {
                return Err(Error::BadCodeLengths);
            }
            lens[i] = sym as u8;
            i += 1;
            p = p1;
        } else {
            // 16: repeat the previous length 3..=6 times;
            // 17: 3..=10 zeros; 18: 11..=138 zeros.
            let (extra, base) = if sym == 16 {
                (2, 3)
            } else if sym == 17 {
                (3, 3)
            } else {
                (7, 11)
            };
            let (r, p2) = bits::get(input, p1, extra)?;
            let count = (base + r) as usize;
            let v = if sym == 16 {
                if i == 0 || i > LENS_LEN {
                    return Err(Error::BadCodeLengths);
                }
                lens[i - 1]
            } else {
                0
            };
            if count > n - i || n > LENS_LEN {
                return Err(Error::BadCodeLengths);
            }
            repeat_len(&mut lens, i, count, v);
            i += count;
            p = p2;
        }
    }
    Ok((lens, p))
}

/// Reads a dynamic block header (RFC 1951, section 3.2.7) and builds its
/// tables into `lit` and `dist`. Returns the bit position after the header.
pub fn dynamic_tables(
    input: &[u8],
    pos: usize,
    lit: &mut [u32],
    dist: &mut [u32],
) -> Result<usize, Error> {
    let (hlit, p1) = bits::get(input, pos, 5)?;
    let (hdist, p2) = bits::get(input, p1, 5)?;
    let (hclen, p3) = bits::get(input, p2, 4)?;
    let nlit = hlit as usize + 257;
    let ndist = hdist as usize + 1;
    if nlit > MAX_LIT_CODES || ndist > MAX_DIST_CODES {
        return Err(Error::BadCodeCounts);
    }
    let (cls, p4) = cl_lens(input, p3, hclen as usize + 4)?;
    let mut cl = [0u32; CL_TABLE_LEN];
    huffman::build(&cls, &mut cl, CL_ROOT, false)?;
    let (lens, p5) = code_lens(input, p4, &cl, nlit + ndist)?;
    if lens[256] == 0 {
        return Err(Error::MissingEndOfBlock);
    }
    huffman::build(&lens[..nlit], lit, LIT_ROOT, true)?;
    huffman::build(&lens[nlit..nlit + ndist], dist, DIST_ROOT, true)?;
    Ok(p5)
}

/// Copies `len` bytes from `dist` bytes back, byte by byte so that
/// overlapping copies repeat the pattern. The caller has checked
/// `0 < dist <= o` and `o + len <= out.len()`.
fn copy_match(out: &mut [u8], o: usize, dist: usize, len: usize) {
    let mut i = o;
    let end = o + len;
    while i < end && i < out.len() && i >= dist {
        out[i] = out[i - dist];
        i += 1;
    }
}

/// Decodes the length extra bits for symbol `sym` (257..=285), the distance
/// code and its extra bits, and copies the match to `out[o..]`. Returns the
/// new bit position and output position.
pub fn length_distance(
    input: &[u8],
    pos: usize,
    sym: u32,
    out: &mut [u8],
    o: usize,
    dist: &[u32],
) -> Result<(usize, usize), Error> {
    if sym < 257 || sym - 257 >= 29 {
        return Err(Error::InvalidSymbol);
    }
    let li = (sym - 257) as usize;
    if li >= 29 {
        return Err(Error::InvalidSymbol);
    }
    let (le, p1) = bits::get(input, pos, LEN_EXTRA[li] as u32)?;
    let len = LEN_BASE[li] as usize + le as usize;
    let (dsym, p2) = huffman::decode(input, p1, dist, DIST_ROOT)?;
    let di = dsym as usize;
    if di >= 30 {
        return Err(Error::InvalidSymbol);
    }
    let (de, p3) = bits::get(input, p2, DIST_EXTRA[di] as u32)?;
    let d = DIST_BASE[di] as usize + de as usize;
    if d > o {
        return Err(Error::DistanceTooFar);
    }
    if o > out.len() || len > out.len() - o {
        return Err(Error::OutputOverflow);
    }
    copy_match(out, o, d, len);
    Ok((p3, o + len))
}

/// Decodes the symbols of a Huffman-coded block up to its end-of-block
/// symbol. Every iteration either returns or writes at least one byte.
pub fn codes(
    input: &[u8],
    pos: usize,
    out: &mut [u8],
    o: usize,
    lit: &[u32],
    dist: &[u32],
) -> Result<(usize, usize), Error> {
    let mut p = pos;
    let mut q = o;
    loop {
        let (sym, p1) = huffman::decode(input, p, lit, LIT_ROOT)?;
        if sym < 256 {
            if q >= out.len() {
                return Err(Error::OutputOverflow);
            }
            out[q] = sym as u8;
            q += 1;
            p = p1;
        } else if sym == 256 {
            return Ok((p1, q));
        } else {
            let (p2, q2) = length_distance(input, p1, sym, out, q, dist)?;
            p = p2;
            q = q2;
        }
    }
}
