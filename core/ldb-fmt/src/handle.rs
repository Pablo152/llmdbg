//! Handles: the text that names a value to render (the root of a
//! rendering, or a part the renderer elided), and its parser.
//!
//! ```text
//! handle = ["#"] ( "str@" hex-loc | tref "@" loc [ "*" dec ] [ "/" dec { "." dec } ] )
//! tref   = ("i" | "t" | "a" | "g" | "u") hex
//! loc    = "0x" hex | "r"
//! ```
//!
//! `i`, `t`, `a`: section offset of a type DIE in `.debug_info`,
//! `.debug_types`, the supplementary file's `.debug_info`; `g`: a type
//! signature; `u`: an offset relative to the unit of the context passed to
//! `start` (never produced by the renderer, accepted for callers). `0x..`:
//! a memory address; `r`: the caller-supplied bytes of the root (the caller
//! must pass the same bytes again). `*N`: an array of N objects of the type.
//! `/p.q...`: the resume path. Hex digits are lower or upper case; at most
//! 16 hex and 20 decimal digits, and `MAX_PATH` path positions.
//!
//! `parse(format(r)) == r` for every root `format` accepts (the round trip
//! is tested; a candidate for an L2 proof).

use crate::consts::MAX_PATH;
use crate::out::{push, push_hex, push_hex_digits, push_str, push_u64, Tok, EMPTY_TOK};
use crate::{Error, Loc, Root, TypeRef};

/// The handle text of `r`.
pub fn format(r: Root) -> Tok {
    if r.cstr {
        return push_loc(push_str(EMPTY_TOK, b"str@"), r.loc);
    }
    let t1 = push_loc(push(push_typeref(EMPTY_TOK, r.ty), b'@'), r.loc);
    let t2 = if r.count > 0 {
        push_u64(push(t1, b'*'), r.count)
    } else {
        t1
    };
    push_path(t2, r.path, r.path_len)
}

fn push_typeref(t: Tok, r: TypeRef) -> Tok {
    match r {
        TypeRef::Info(o) => push_hex_digits(push(t, b'i'), o),
        TypeRef::Types(o) => push_hex_digits(push(t, b't'), o),
        TypeRef::Sup(o) => push_hex_digits(push(t, b'a'), o),
        TypeRef::Sig(o) => push_hex_digits(push(t, b'g'), o),
        TypeRef::Unit(o) => push_hex_digits(push(t, b'u'), o),
    }
}

fn push_loc(t: Tok, l: Loc) -> Tok {
    if l.direct {
        push(t, b'r')
    } else {
        push_hex(t, l.addr)
    }
}

fn push_path(t: Tok, path: [u64; MAX_PATH], len: usize) -> Tok {
    let mut r = t;
    let mut i: usize = 0;
    while i < len && i < MAX_PATH {
        r = push_u64(push(r, if i == 0 { b'/' } else { b'.' }), path[i]);
        i += 1;
    }
    r
}

// ---------------------------------------------------------------------------
// Parsing

/// The value of a hex digit, or 16.
fn hex_val(c: u8) -> u64 {
    if c >= b'0' && c <= b'9' {
        (c - b'0') as u64
    } else if c >= b'a' && c <= b'f' {
        (c - b'a' + 10) as u64
    } else if c >= b'A' && c <= b'F' {
        (c - b'A' + 10) as u64
    } else {
        16
    }
}

/// A hex number at `pos` (1 to 16 digits); the value and the position
/// after it.
fn hex_at(s: &[u8], pos: usize) -> Result<(u64, usize), Error> {
    let mut v: u64 = 0;
    let mut i = pos;
    while i < s.len() && hex_val(s[i]) < 16 {
        if i - pos >= 16 {
            return Err(Error::BadHandle);
        }
        v = (v << 4) | hex_val(s[i]);
        i += 1;
    }
    if i == pos {
        return Err(Error::BadHandle);
    }
    Ok((v, i))
}

/// A decimal number at `pos`; the value and the position after it.
fn dec_at(s: &[u8], pos: usize) -> Result<(u64, usize), Error> {
    let mut v: u64 = 0;
    let mut i = pos;
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' {
        let d = (s[i] - b'0') as u64;
        v = match v.checked_mul(10) {
            Some(x) => match x.checked_add(d) {
                Some(y) => y,
                None => return Err(Error::BadHandle),
            },
            None => return Err(Error::BadHandle),
        };
        i += 1;
    }
    if i == pos {
        return Err(Error::BadHandle);
    }
    Ok((v, i))
}

/// True if `s[pos..]` starts with `w`.
fn at_word(s: &[u8], pos: usize, w: &[u8]) -> bool {
    crate::scalar::has_word(prefix(s, pos, w.len()), w)
}

/// `s[pos .. pos + n]`, cut at the end of `s`.
fn prefix(s: &[u8], pos: usize, n: usize) -> &[u8] {
    if pos >= s.len() {
        return &[];
    }
    let rest = s.len() - pos;
    let k = if n < rest { n } else { rest };
    &s[pos..pos + k]
}

/// A location at `pos`.
fn loc_at(s: &[u8], pos: usize) -> Result<(Loc, usize), Error> {
    if pos < s.len() && s[pos] == b'r' {
        return Ok((Loc::direct(), pos + 1));
    }
    if !at_word(s, pos, b"0x") {
        return Err(Error::BadHandle);
    }
    let (a, p) = hex_at(s, pos + 2)?;
    Ok((Loc::memory(a), p))
}

/// A type reference at `pos`.
fn typeref_at(s: &[u8], pos: usize) -> Result<(TypeRef, usize), Error> {
    if pos >= s.len() {
        return Err(Error::BadHandle);
    }
    let c = s[pos];
    let (v, p) = hex_at(s, pos + 1)?;
    match c {
        b'i' => Ok((TypeRef::Info(v), p)),
        b't' => Ok((TypeRef::Types(v), p)),
        b'a' => Ok((TypeRef::Sup(v), p)),
        b'g' => Ok((TypeRef::Sig(v), p)),
        b'u' => Ok((TypeRef::Unit(v), p)),
        _ => Err(Error::BadHandle),
    }
}

/// Parses a handle (the whole of `s`, with or without a leading `#`).
pub fn parse(s: &[u8]) -> Result<Root, Error> {
    let start = if s.len() > 0 && s[0] == b'#' { 1 } else { 0 };
    if at_word(s, start, b"str@") {
        return parse_cstr(s, start + 4);
    }
    let (ty, p) = typeref_at(s, start)?;
    if p >= s.len() || s[p] != b'@' {
        return Err(Error::BadHandle);
    }
    let (loc, q) = loc_at(s, p + 1)?;
    let (count, r) = count_at(s, q)?;
    let mut root = Root::new(ty, loc);
    root.count = count;
    path_at(s, r, root)
}

fn parse_cstr(s: &[u8], pos: usize) -> Result<Root, Error> {
    let (loc, p) = loc_at(s, pos)?;
    if p != s.len() || loc.direct {
        return Err(Error::BadHandle);
    }
    let mut root = Root::new(TypeRef::Info(0), loc);
    root.cstr = true;
    Ok(root)
}

/// An optional `*N`.
fn count_at(s: &[u8], pos: usize) -> Result<(u64, usize), Error> {
    if pos < s.len() && s[pos] == b'*' {
        let (n, p) = dec_at(s, pos + 1)?;
        if n == 0 {
            return Err(Error::BadHandle);
        }
        return Ok((n, p));
    }
    Ok((0, pos))
}

/// An optional `/p.q...` to the end of `s`.
fn path_at(s: &[u8], pos: usize, root: Root) -> Result<Root, Error> {
    if pos == s.len() {
        return Ok(root);
    }
    if s[pos] != b'/' {
        return Err(Error::BadHandle);
    }
    path_loop(s, pos + 1, root)
}

fn path_loop(s: &[u8], pos: usize, root: Root) -> Result<Root, Error> {
    let mut r = root;
    let mut p = pos;
    while r.path_len < MAX_PATH {
        let (v, q) = dec_at(s, p)?;
        r.path[r.path_len] = v;
        r.path_len += 1;
        if q == s.len() {
            return Ok(r);
        }
        if s[q] != b'.' {
            return Err(Error::BadHandle);
        }
        p = q + 1;
    }
    Err(Error::BadHandle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::bytes;

    fn text(r: Root) -> String {
        String::from_utf8(bytes(&format(r)).to_vec()).unwrap()
    }

    #[test]
    fn round_trip() {
        let mut r = Root::new(TypeRef::Info(0x4f2), Loc::memory(0x7ffd1000));
        assert_eq!(text(r), "i4f2@0x7ffd1000");
        assert_eq!(parse(b"i4f2@0x7ffd1000").unwrap(), r);
        assert_eq!(parse(b"#i4F2@0x7FFD1000").unwrap(), r);
        r.path = [3, 1, 17, 0, 0, 0, 0, 0];
        r.path_len = 3;
        r.count = 9;
        assert_eq!(text(r), "i4f2@0x7ffd1000*9/3.1.17");
        assert_eq!(parse(b"i4f2@0x7ffd1000*9/3.1.17").unwrap(), r);
        let d = Root::new(TypeRef::Sig(0xdeadbeefcafe), Loc::direct());
        assert_eq!(text(d), "gdeadbeefcafe@r");
        assert_eq!(parse(text(d).as_bytes()).unwrap(), d);
        let mut c = Root::new(TypeRef::Info(0), Loc::memory(0x401000));
        c.cstr = true;
        assert_eq!(text(c), "str@0x401000");
        assert_eq!(parse(b"str@0x401000").unwrap(), c);
        for bad in [
            &b""[..],
            b"i",
            b"i12",
            b"i12@",
            b"x12@0x1",
            b"i12@0x",
            b"i12@0x1/",
            b"i12@0x1/1.",
            b"i12@0x1*0",
            b"i12@0x1 ",
            b"i12@0x11111111111111111",
            b"i12@0x1/1.2.3.4.5.6.7.8.9",
            b"i12@0x1/99999999999999999999999",
            b"str@r",
        ] {
            assert!(parse(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
    }
}
