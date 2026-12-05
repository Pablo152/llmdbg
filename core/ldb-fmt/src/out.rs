//! The output budget: every byte the renderer writes goes through `put`
//! (content) or `put_mark` (the final truncation marker), and nothing else
//! writes to the caller's buffer.
//!
//! `Out` is three numbers: `pos` (bytes written), `limit` (the hard bound:
//! `min(budget, buffer length)` fixed by `Out::new`) and `reserve` (room
//! kept free for the truncation marker). The invariant is
//! `pos + reserve <= limit`:
//!
//! * `put` writes all of its bytes or none, and only if they fit in
//!   `limit - reserve - pos`, so content never eats into the reserve;
//! * `put_mark` may use the reserve too: it writes only if the bytes fit in
//!   `limit - pos`.
//!
//! Both also refuse to write past the end of the buffer they are given, so
//! a caller passing a shorter buffer than announced gets truncation, not a
//! panic. Every byte is passed through `sanitize`, which maps anything
//! other than newline and printable ASCII to `?`: the output is ASCII, so
//! it is valid UTF-8 whatever the target memory or DWARF names contain.

use crate::consts::{MARK_MAX, TOK};
use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Out {
    pub pos: usize,
    pub limit: usize,
    pub reserve: usize,
}

impl Out {
    /// A writer for a budget of `budget` bytes into a buffer of `buf_len`
    /// bytes. The reserve is `MARK_MAX` when the limit is at least four
    /// times that, a quarter of the limit down to 12 bytes, and otherwise
    /// `min(limit, 3)` (room for `...`).
    pub fn new(budget: usize, buf_len: usize) -> Out {
        let limit = if budget < buf_len { budget } else { buf_len };
        Out {
            pos: 0,
            limit,
            reserve: reserve_for(limit),
        }
    }

    /// Bytes `put` can still write.
    pub fn room(self) -> usize {
        match self.pos.checked_add(self.reserve) {
            Some(used) => {
                if used < self.limit {
                    self.limit - used
                } else {
                    0
                }
            }
            None => 0,
        }
    }

    /// Bytes `put_mark` can still write.
    pub fn mark_room(self) -> usize {
        if self.pos < self.limit {
            self.limit - self.pos
        } else {
            0
        }
    }
}

/// The reserve for a limit (see `Out::new`): `MARK_MAX` from 4 * MARK_MAX
/// bytes, a quarter of the limit from 12 bytes, 3 from 3 bytes.
pub fn reserve_for(limit: usize) -> usize {
    if limit >= 928 {
        MARK_MAX
    } else if limit >= 12 {
        limit / 4
    } else if limit >= 3 {
        3
    } else {
        limit
    }
}

/// The byte written for `b`: `b` itself for newline and printable ASCII,
/// `?` otherwise.
pub fn sanitize(b: u8) -> u8 {
    if b == b'\n' || (b >= 0x20 && b <= 0x7e) {
        b
    } else {
        b'?'
    }
}

/// Copies `s` to `out[pos..]`, sanitised. The caller has checked that it
/// fits; bytes that would land past the buffer are dropped anyway.
fn copy_at(out: &mut [u8], pos: usize, s: &[u8]) {
    let mut i: usize = 0;
    while i < s.len() {
        match pos.checked_add(i) {
            Some(p) => {
                if p < out.len() {
                    out[p] = sanitize(s[i]);
                }
            }
            None => {}
        }
        i += 1;
    }
}

/// True if `n` bytes fit at `pos` both in `room` and in a buffer of
/// `buf_len` bytes.
fn fits(pos: usize, n: usize, room: usize, buf_len: usize) -> bool {
    if n > room {
        return false;
    }
    match pos.checked_add(n) {
        Some(end) => end <= buf_len,
        None => false,
    }
}

/// Writes all of `s` as content, or nothing and `Error::Full`.
pub fn put(out: &mut [u8], o: Out, s: &[u8]) -> Result<Out, Error> {
    if !fits(o.pos, s.len(), o.room(), out.len()) {
        return Err(Error::Full);
    }
    copy_at(out, o.pos, s);
    Ok(Out {
        pos: o.pos + s.len(),
        limit: o.limit,
        reserve: o.reserve,
    })
}

/// Writes all of `s` using the reserve too, or nothing and `Error::Full`.
pub fn put_mark(out: &mut [u8], o: Out, s: &[u8]) -> Result<Out, Error> {
    if !fits(o.pos, s.len(), o.mark_room(), out.len()) {
        return Err(Error::Full);
    }
    copy_at(out, o.pos, s);
    Ok(Out {
        pos: o.pos + s.len(),
        limit: o.limit,
        reserve: o.reserve,
    })
}

// ---------------------------------------------------------------------------
// Tokens: short texts built before they are written, so that a number or an
// escape is written whole or not at all.

#[derive(Debug, Clone, Copy)]
pub struct Tok {
    pub b: [u8; TOK],
    pub n: usize,
}

pub const EMPTY_TOK: Tok = Tok { b: [0; TOK], n: 0 };

/// Appends `c`; a full token stays as it is.
pub fn push(t: Tok, c: u8) -> Tok {
    let mut r = t;
    if r.n < TOK {
        r.b[r.n] = c;
        r.n += 1;
    }
    r
}

/// Appends the bytes of `s`.
pub fn push_str(t: Tok, s: &[u8]) -> Tok {
    let mut r = t;
    let mut i: usize = 0;
    while i < s.len() {
        r = push(r, s[i]);
        i += 1;
    }
    r
}

/// The token's bytes.
pub fn bytes(t: &Tok) -> &[u8] {
    if t.n <= TOK {
        &t.b[..t.n]
    } else {
        &t.b[..]
    }
}

/// Writes a token as content.
pub fn put_tok(out: &mut [u8], o: Out, t: Tok) -> Result<Out, Error> {
    put(out, o, bytes(&t))
}

/// The ASCII digit or lower-case letter for `d` (0 to 15).
pub fn hex_digit(d: u64) -> u8 {
    let x = (d & 0xf) as u8;
    if x < 10 {
        b'0' + x
    } else {
        b'a' + (x - 10)
    }
}

/// Number of hex digits of `v` (1 for 0).
fn hex_len(v: u64) -> u32 {
    let mut n: u32 = 1;
    let mut x = v >> 4;
    while x != 0 && n < 16 {
        n += 1;
        x >>= 4;
    }
    n
}

/// Appends the hex digits of `v`, no prefix, no leading zeros.
pub fn push_hex_digits(t: Tok, v: u64) -> Tok {
    let n = hex_len(v);
    push_hex_n(t, v, n)
}

/// Appends the low `n` hex digits of `v` (`n` at most 16).
pub fn push_hex_n(t: Tok, v: u64, n: u32) -> Tok {
    let mut r = t;
    let mut i = if n > 16 { 16 } else { n };
    while i > 0 {
        i -= 1;
        r = push(r, hex_digit(v >> (4 * i)));
    }
    r
}

/// Appends `0x` and the hex digits of `v`.
pub fn push_hex(t: Tok, v: u64) -> Tok {
    push_hex_digits(push_str(t, b"0x"), v)
}

/// Number of decimal digits of `v` (1 for 0).
fn dec_len(v: u64) -> u32 {
    let mut n: u32 = 1;
    let mut x = v / 10;
    while x != 0 && n < 20 {
        n += 1;
        x /= 10;
    }
    n
}

/// 10 to the power `e` (`e` at most 19).
fn pow10(e: u32) -> u64 {
    let mut p: u64 = 1;
    let mut i: u32 = 0;
    while i < e && i < 19 {
        p *= 10;
        i += 1;
    }
    p
}

/// Appends the decimal digits of `v`.
pub fn push_u64(t: Tok, v: u64) -> Tok {
    let n = dec_len(v);
    push_dec_digits(t, v, n)
}

/// Appends the `n` decimal digits of `v`, most significant first, for
/// `n = dec_len(v)`.
fn push_dec_digits(t: Tok, v: u64, n: u32) -> Tok {
    let mut r = t;
    let mut i = if n > 20 { 20 } else { n };
    while i > 0 {
        i -= 1;
        let d = if i >= 19 {
            v / 10_000_000_000_000_000_000
        } else {
            (v / pow10(i)) % 10
        };
        r = push(r, b'0' + (d % 10) as u8);
    }
    r
}

/// Appends a two's-complement 64-bit number in decimal.
pub fn push_i64(t: Tok, v: u64) -> Tok {
    if v >> 63 == 0 {
        push_u64(t, v)
    } else {
        push_u64(push(t, b'-'), 0u64.wrapping_sub(v))
    }
}

/// Appends `...`. (A byte string whose bytes are all equal, such as
/// `b"..."`, is a repeated-array constant in MIR, which Aeneas rejects.)
pub fn push_dots(t: Tok) -> Tok {
    push(push(push(t, b'.'), b'.'), b'.')
}

/// A token holding `s`.
pub fn tok_of(s: &[u8]) -> Tok {
    push_str(EMPTY_TOK, s)
}

/// Writes `s`, then `n` in decimal, as one token.
pub fn put_str_u64(out: &mut [u8], o: Out, s: &[u8], n: u64) -> Result<Out, Error> {
    put_tok(out, o, push_u64(tok_of(s), n))
}

/// Writes a newline and `n` spaces (at most `TOK - 1`) as one token.
pub fn put_newline(out: &mut [u8], o: Out, n: usize) -> Result<Out, Error> {
    put_tok(out, o, spaces(push(EMPTY_TOK, b'\n'), n))
}

/// Appends `n` spaces (as many as fit).
fn spaces(t: Tok, n: usize) -> Tok {
    let mut r = t;
    let mut i: usize = 0;
    while i < n && r.n < TOK {
        r = push(r, b' ');
        i += 1;
    }
    r
}

/// The largest marker reserve: kept here so tests can refer to it.
pub const RESERVE_MAX: usize = MARK_MAX;

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: Tok) -> String {
        String::from_utf8(bytes(&t).to_vec()).unwrap()
    }

    #[test]
    fn numbers() {
        assert_eq!(s(push_u64(EMPTY_TOK, 0)), "0");
        assert_eq!(s(push_u64(EMPTY_TOK, 1234567890)), "1234567890");
        assert_eq!(s(push_u64(EMPTY_TOK, u64::MAX)), "18446744073709551615");
        assert_eq!(
            s(push_u64(EMPTY_TOK, 10_000_000_000_000_000_000)),
            "10000000000000000000"
        );
        assert_eq!(s(push_i64(EMPTY_TOK, (-5i64) as u64)), "-5");
        assert_eq!(
            s(push_i64(EMPTY_TOK, i64::MIN as u64)),
            "-9223372036854775808"
        );
        assert_eq!(s(push_hex(EMPTY_TOK, 0)), "0x0");
        assert_eq!(s(push_hex(EMPTY_TOK, 0xdeadbeef)), "0xdeadbeef");
        assert_eq!(s(push_hex(EMPTY_TOK, u64::MAX)), "0xffffffffffffffff");
        for v in [1u64, 9, 10, 99, 100, 12345, 999_999_999_999, 1 << 63] {
            assert_eq!(s(push_u64(EMPTY_TOK, v)), v.to_string());
            assert_eq!(s(push_hex_digits(EMPTY_TOK, v)), format!("{v:x}"));
        }
    }

    #[test]
    fn budget() {
        let mut buf = [0u8; 10];
        let o = Out::new(10, 10);
        assert_eq!(o.reserve, 3);
        let o = put(&mut buf, o, b"abcd").unwrap();
        assert_eq!(o.pos, 4);
        assert!(put(&mut buf, o, b"abcd").is_err());
        let o = put(&mut buf, o, b"abc").unwrap();
        assert_eq!(o.room(), 0);
        let o = put_mark(&mut buf, o, b"...").unwrap();
        assert_eq!(o.pos, 10);
        assert_eq!(&buf, b"abcdabc...");
        // A buffer shorter than announced: refused, not a panic.
        let mut small = [0u8; 2];
        assert!(put(&mut small, Out::new(100, 100), b"abc").is_err());
        let o = put(&mut small, Out::new(0, 10), b"");
        assert!(o.is_ok());
        assert_eq!(sanitize(0xff), b'?');
        assert_eq!(sanitize(b'\n'), b'\n');
        assert_eq!(sanitize(b'\t'), b'?');
    }
}
