//! Canonical Huffman codes (RFC 1951, section 3.2.2) as lookup tables.
//!
//! A code is given by the bit length of each symbol's codeword (0 for an
//! unused symbol). `build` checks the lengths and fills a table in a
//! caller-provided `u32` array; `decode` reads one symbol with it.
//!
//! Table layout. The first `2^root` entries form the root table, indexed by
//! the next `root` input bits. A codeword of at most `root` bits fills every
//! root entry whose low bits are that codeword (DEFLATE sends codewords most
//! significant bit first, so the table index is the bit-reversed codeword).
//! Longer codewords that share their first `root` bits go in a subtable of
//! `2^(maxlen - root)` entries placed after the root table; the root entry
//! links to it. In a complete code every entry of the root table and of each
//! subtable is filled. The only incomplete codes accepted are those with at
//! most one codeword of one bit, which never need subtables; for them the
//! root table is cleared first, so unmatched bit patterns hit an empty entry.
//!
//! Entry format, a `u32`: bits 24.. are the kind (`EMPTY`, `SYMBOL`, `LINK`),
//! bits 16..24 a bit count, bits 0..16 a value. A `SYMBOL` entry holds the
//! symbol and its codeword length; a `LINK` entry holds the offset of the
//! subtable and its index width in bits.

use crate::bits;
use crate::Error;

/// Longest codeword DEFLATE allows.
pub const MAX_BITS: u32 = 15;
/// Most symbols in any DEFLATE code (the fixed literal/length code).
pub const MAX_SYMBOLS: usize = 288;

/// Root table width for literal/length codes.
pub const LIT_ROOT: u32 = 10;
/// Root table width for distance codes.
pub const DIST_ROOT: u32 = 8;
/// Root table width for the code-length code (its codewords have at most
/// 7 bits, so it never needs subtables).
pub const CL_ROOT: u32 = 7;

/// Table sizes. A complete code with `n` symbols has at most `n / 2`
/// subtables, since each one holds at least two codewords; each subtable has
/// at most `2^(15 - root)` entries.
pub const LIT_TABLE_LEN: usize = 5632; // 1024 + 144 * 32
pub const DIST_TABLE_LEN: usize = 2304; // 256 + 16 * 128
pub const CL_TABLE_LEN: usize = 128;

pub const EMPTY: u32 = 0;
pub const SYMBOL: u32 = 1;
pub const LINK: u32 = 2;

pub fn entry(kind: u32, nbits: u32, value: u32) -> u32 {
    (kind << 24) | ((nbits & 0xff) << 16) | (value & 0xffff)
}

pub fn entry_kind(e: u32) -> u32 {
    e >> 24
}

pub fn entry_bits(e: u32) -> u32 {
    (e >> 16) & 0xff
}

pub fn entry_value(e: u32) -> u32 {
    e & 0xffff
}

/// Number of codewords of each length 0..=15 in `lens`. Fails if a length
/// is above 15 or there are more than `MAX_SYMBOLS` symbols.
pub fn count_lengths(lens: &[u8]) -> Result<[u16; 16], Error> {
    let mut counts = [0u16; 16];
    if lens.len() > MAX_SYMBOLS {
        return Err(Error::BadCodeLengths);
    }
    let mut i = 0;
    while i < lens.len() {
        let l = lens[i] as usize;
        if l > MAX_BITS as usize {
            return Err(Error::BadCodeLengths);
        }
        counts[l] += 1;
        i += 1;
    }
    Ok(counts)
}

/// Checks the Kraft inequality. Returns the number of unused codewords of
/// length 15 (0 for a complete code) and the longest length in use. Fails if
/// the code is over-subscribed.
pub fn kraft(counts: &[u16; 16]) -> Result<(u32, u32), Error> {
    let mut left: u32 = 1;
    let mut maxlen: u32 = 0;
    let mut l: usize = 1;
    while l <= MAX_BITS as usize {
        left *= 2;
        let c = counts[l] as u32;
        if c > left {
            return Err(Error::BadCodeLengths);
        }
        left -= c;
        if c != 0 {
            maxlen = l as u32;
        }
        l += 1;
    }
    Ok((left, maxlen))
}

/// Index in canonical order of the first codeword of each length. Requires
/// the counts to sum to at most `MAX_SYMBOLS` (as `count_lengths` ensures).
fn first_index(counts: &[u16; 16]) -> [u16; 16] {
    let mut offs = [0u16; 16];
    let mut l: usize = 1;
    while l < 15 {
        offs[l + 1] = offs[l] + counts[l];
        l += 1;
    }
    offs
}

/// The symbols with nonzero length, in canonical order: by length, then by
/// symbol. `offs` is from `first_index`.
pub fn sort_symbols(lens: &[u8], offs: [u16; 16]) -> Result<[u16; MAX_SYMBOLS], Error> {
    let mut sorted = [0u16; MAX_SYMBOLS];
    let mut next = offs;
    let mut s = 0;
    while s < lens.len() {
        let l = lens[s] as usize;
        if l != 0 {
            if l > MAX_BITS as usize {
                return Err(Error::BadCodeLengths);
            }
            let k = next[l] as usize;
            if k >= MAX_SYMBOLS {
                return Err(Error::BadCodeLengths);
            }
            sorted[k] = s as u16;
            next[l] += 1;
        }
        s += 1;
    }
    Ok(sorted)
}

/// The low `len` bits of `code`, in reverse order.
pub fn reverse_bits(code: u32, len: u32) -> u32 {
    let mut r: u32 = 0;
    let mut c = code;
    let mut i: u32 = 0;
    while i < len {
        r = (r << 1) | (c & 1);
        c >>= 1;
        i += 1;
    }
    r
}

/// Writes `e` at `table[start]`, `table[start + step]`, ... below `end`.
/// Requires `step > 0`.
pub fn fill(table: &mut [u32], start: usize, step: usize, end: usize, e: u32) -> Result<(), Error> {
    if step == 0 || end > table.len() {
        return Err(Error::BadCodeLengths);
    }
    let mut i = start;
    while i < end {
        table[i] = e;
        if end - i <= step {
            i = end;
        } else {
            i += step;
        }
    }
    Ok(())
}

/// Clears `table[0..n]`.
pub fn clear(table: &mut [u32], n: usize) -> Result<(), Error> {
    fill(table, 0, 1, n, EMPTY)
}

/// Fills `table` with the `count` codewords in `sorted` (canonical order).
/// Requires `root <= 10` and a code that passed `kraft`, as in `build`.
// `saturating_sub` is not modeled by Aeneas; the explicit `if` is.
#[allow(clippy::implicit_saturating_sub)]
fn fill_codes(
    lens: &[u8],
    sorted: &[u16; MAX_SYMBOLS],
    count: usize,
    table: &mut [u32],
    root: u32,
    maxlen: u32,
) -> Result<(), Error> {
    let sub_bits = if maxlen > root { maxlen - root } else { 0 };
    let root_size: usize = 1 << root;
    let sub_size: usize = 1 << sub_bits;
    let mut k: usize = 0;
    // The current codeword, most significant bit first, and its length.
    let mut code: u32 = 0;
    let mut len: u32 = 0;
    // Root index of the current subtable (`root_size` when there is none),
    // its offset, and where the next one goes.
    let mut prefix: usize = root_size;
    let mut sub_off: usize = root_size;
    let mut next_free: usize = root_size;
    while k < count && k < MAX_SYMBOLS {
        let sym = sorted[k] as usize;
        if sym >= lens.len() {
            return Err(Error::BadCodeLengths);
        }
        let l = lens[sym] as u32;
        // `l <= maxlen` holds when `maxlen` comes from `kraft` on the counts
        // of `lens`; checked so that the subtable index below stays inside
        // the subtable without relying on that.
        if l < len || l > MAX_BITS || l > maxlen {
            return Err(Error::BadCodeLengths);
        }
        code <<= l - len;
        len = l;
        if code >= (1u32 << len) {
            return Err(Error::BadCodeLengths);
        }
        let rev = reverse_bits(code, len) as usize;
        let e = entry(SYMBOL, len, sym as u32);
        if len <= root {
            fill(table, rev, 1 << len, root_size, e)?;
        } else {
            let p = rev & (root_size - 1);
            if p != prefix {
                // A new subtable.
                if next_free > table.len() || table.len() - next_free < sub_size {
                    return Err(Error::BadCodeLengths);
                }
                sub_off = next_free;
                next_free += sub_size;
                prefix = p;
                fill(table, p, 1, p + 1, entry(LINK, sub_bits, sub_off as u32))?;
            }
            fill(
                table,
                sub_off + (rev >> root),
                1 << (len - root),
                sub_off + sub_size,
                e,
            )?;
        }
        code += 1;
        k += 1;
    }
    Ok(())
}

/// Builds the lookup table for the code with lengths `lens` into `table`,
/// with root width `root` (at most 10). Incomplete codes are rejected
/// unless `allow_incomplete`, in which case only codes with at most one
/// codeword of one bit (or none at all) are accepted, as in zlib.
pub fn build(
    lens: &[u8],
    table: &mut [u32],
    root: u32,
    allow_incomplete: bool,
) -> Result<(), Error> {
    if root > 10 {
        return Err(Error::BadCodeLengths);
    }
    let counts = count_lengths(lens)?;
    let (left, maxlen) = kraft(&counts)?;
    if left != 0 {
        if !allow_incomplete || maxlen > 1 {
            return Err(Error::BadCodeLengths);
        }
        clear(table, 1 << root)?;
    }
    let offs = first_index(&counts);
    let sorted = sort_symbols(lens, offs)?;
    let count = lens.len() - counts[0] as usize;
    fill_codes(lens, &sorted, count, table, root, maxlen)
}

/// Decodes one symbol at bit position `pos` with a table built by `build`
/// with the same `root`. Returns the symbol and the new position.
pub fn decode(input: &[u8], pos: usize, table: &[u32], root: u32) -> Result<(u32, usize), Error> {
    if root > MAX_BITS {
        return Err(Error::InvalidSymbol);
    }
    let w = bits::peek(input, pos);
    let i = bits::low_bits(w, root) as usize;
    if i >= table.len() {
        return Err(Error::InvalidSymbol);
    }
    let mut e = table[i];
    if entry_kind(e) == LINK {
        let sub = bits::low_bits(w >> root, entry_bits(e)) as usize;
        // `sub` may be any `u32` in a table not made by `build` (a link
        // width of 32 or more), so the sum can overflow a 32-bit `usize`.
        let j = match (entry_value(e) as usize).checked_add(sub) {
            Some(j) => j,
            None => return Err(Error::InvalidSymbol),
        };
        if j >= table.len() {
            return Err(Error::InvalidSymbol);
        }
        e = table[j];
    }
    if entry_kind(e) != SYMBOL {
        return Err(Error::InvalidSymbol);
    }
    let p = bits::consume(input, pos, entry_bits(e) as usize)?;
    Ok((entry_value(e), p))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes `sym` with the canonical code for `lens`, as stream bytes
    /// (codeword sent most significant bit first, packed from bit 0).
    fn encode(lens: &[u8], sym: usize) -> (u32, u32) {
        let mut code = 0u32;
        let mut next = [0u32; 16];
        for (l, n) in next.iter_mut().enumerate().skip(1) {
            let c = lens
                .iter()
                .filter(|&&x| x as usize == l - 1 && l > 1)
                .count() as u32;
            code = (code + c) << 1;
            *n = code;
        }
        let mut c = [0u32; 16];
        c.copy_from_slice(&next);
        for (s, &l) in lens.iter().enumerate() {
            if l != 0 {
                let cw = c[l as usize];
                c[l as usize] += 1;
                if s == sym {
                    return (reverse_bits(cw, l as u32), l as u32);
                }
            }
        }
        panic!("no code")
    }

    #[test]
    fn rfc_example() {
        // RFC 1951 3.2.2: lengths (3, 3, 3, 3, 3, 2, 4, 4) give
        // F=00, A=010 .. E=110, G=1110, H=1111.
        let lens = [3u8, 3, 3, 3, 3, 2, 4, 4];
        let mut t = [0u32; 64];
        build(&lens, &mut t, 3, false).unwrap();
        for s in 0..8 {
            let (bits, n) = encode(&lens, s);
            let input = (bits as u16).to_le_bytes();
            assert_eq!(
                decode(&input, 0, &t, 3),
                Ok((s as u32, n as usize)),
                "symbol {s}"
            );
        }
        assert_eq!(encode(&lens, 5), (0b00, 2));
        assert_eq!(encode(&lens, 0), (0b010, 3));
        assert_eq!(encode(&lens, 7), (0b1111, 4));
    }

    #[test]
    fn long_codes_use_subtables() {
        // One codeword per length 1..=14 plus two of length 15: complete.
        let mut lens = [0u8; 16];
        for (i, l) in lens.iter_mut().enumerate() {
            *l = if i < 15 { i as u8 + 1 } else { 15 };
        }
        let mut t = [0u32; LIT_TABLE_LEN];
        build(&lens, &mut t, LIT_ROOT, false).unwrap();
        for s in 0..16 {
            let (bits, n) = encode(&lens, s);
            let input = bits.to_le_bytes();
            assert_eq!(decode(&input, 0, &t, LIT_ROOT), Ok((s as u32, n as usize)));
        }
    }

    #[test]
    fn rejects_bad_sets() {
        let mut t = [0u32; 64];
        // Over-subscribed: three codewords of one bit.
        assert_eq!(
            build(&[1, 1, 1], &mut t, 3, true),
            Err(Error::BadCodeLengths)
        );
        // Incomplete: two codewords of two bits.
        assert_eq!(build(&[2, 2], &mut t, 3, true), Err(Error::BadCodeLengths));
        // One codeword of one bit: allowed only when incomplete codes are.
        assert_eq!(build(&[0, 1], &mut t, 3, false), Err(Error::BadCodeLengths));
        build(&[0, 1], &mut t, 3, true).unwrap();
        assert_eq!(decode(&[0], 0, &t, 3), Ok((1, 1)));
        assert_eq!(decode(&[1], 0, &t, 3), Err(Error::InvalidSymbol));
        // Empty code: everything is invalid.
        build(&[0, 0], &mut t, 3, true).unwrap();
        assert_eq!(decode(&[0], 0, &t, 3), Err(Error::InvalidSymbol));
        // Length above 15.
        assert_eq!(build(&[16, 1], &mut t, 3, true), Err(Error::BadCodeLengths));
        // Table too small for the subtables.
        let mut small = [0u32; 7];
        assert_eq!(
            build(&[1, 2, 3, 4, 4], &mut small, 2, false),
            Err(Error::BadCodeLengths)
        );
    }
}
