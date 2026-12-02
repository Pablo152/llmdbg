//! Hand-built streams: stored, fixed and dynamic blocks, the edge cases of
//! each (longest length, farthest distance, overlapping copies, codes that
//! need subtables, incomplete distance codes), and one stream per error.
//! Where Python's `zlib` is available, it must agree on every stream.

mod common;

use common::*;
use ldb_inflate::inflate::{DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};
use ldb_inflate::{adler32, Error};

#[derive(Clone, Copy, Debug)]
enum Tok {
    Lit(u8),
    Match(usize, usize),
}

/// Applies tokens to produce the data they encode.
fn expand(toks: &[Tok]) -> Vec<u8> {
    let mut v = Vec::new();
    for &t in toks {
        match t {
            Tok::Lit(b) => v.push(b),
            Tok::Match(len, dist) => {
                for _ in 0..len {
                    v.push(v[v.len() - dist]);
                }
            }
        }
    }
    v
}

fn len_sym(len: usize) -> (u32, u32, u32) {
    let i = if len == 258 {
        28
    } else {
        (0..29)
            .rev()
            .find(|&i| LEN_BASE[i] as usize <= len)
            .unwrap()
    };
    (
        257 + i as u32,
        (len - LEN_BASE[i] as usize) as u32,
        LEN_EXTRA[i] as u32,
    )
}

fn dist_sym(d: usize) -> (u32, u32, u32) {
    let i = (0..30).rev().find(|&i| DIST_BASE[i] as usize <= d).unwrap();
    (
        i as u32,
        (d - DIST_BASE[i] as usize) as u32,
        DIST_EXTRA[i] as u32,
    )
}

/// Writes tokens and end-of-block with the given codes (codeword, length)
/// per symbol.
fn body(
    w: &mut BitWriter,
    toks: &[Tok],
    lit: &dyn Fn(u32) -> (u32, u32),
    dist: &dyn Fn(u32) -> (u32, u32),
) {
    for &t in toks {
        match t {
            Tok::Lit(b) => {
                let (c, n) = lit(b as u32);
                w.code(c, n);
            }
            Tok::Match(len, d) => {
                let (s, e, en) = len_sym(len);
                let (c, n) = lit(s);
                w.code(c, n);
                w.bits(e, en);
                let (s, e, en) = dist_sym(d);
                let (c, n) = dist(s);
                w.code(c, n);
                w.bits(e, en);
            }
        }
    }
    let (c, n) = lit(256);
    w.code(c, n);
}

fn fixed_block(w: &mut BitWriter, last: bool, toks: &[Tok]) {
    w.bits(last as u32, 1);
    w.bits(1, 2);
    body(w, toks, &fixed_lit, &|s| (s, 5));
}

fn stored_block(w: &mut BitWriter, last: bool, data: &[u8]) {
    w.bits(last as u32, 1);
    w.bits(0, 2);
    w.align();
    let n = data.len() as u16;
    w.bits(n as u32, 16);
    w.bits(!n as u32, 16);
    for &b in data {
        w.bits(b as u32, 8);
    }
}

/// Lengths of a complete code over the symbols marked used (at least two).
fn complete_lens(used: &[bool]) -> Vec<u8> {
    let k = used.iter().filter(|&&u| u).count();
    assert!(k >= 2);
    let d = (usize::BITS - (k - 1).leading_zeros()) as usize; // ceil(log2 k)
    let mut short = (1usize << d) - k; // these get d - 1 bits
    used.iter()
        .map(|&u| {
            if !u {
                0
            } else if short > 0 {
                short -= 1;
                (d - 1) as u8
            } else {
                d as u8
            }
        })
        .collect()
}

/// Run-length encodes code lengths with symbols 16, 17 and 18, as
/// (symbol, extra value, extra bits).
fn rle(lens: &[u8]) -> Vec<(u32, u32, u32)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < lens.len() {
        let l = lens[i];
        let mut run = 1;
        while i + run < lens.len() && lens[i + run] == l {
            run += 1;
        }
        if l == 0 && run >= 11 {
            let r = run.min(138);
            v.push((18, (r - 11) as u32, 7));
            i += r;
        } else if l == 0 && run >= 3 {
            let r = run.min(10);
            v.push((17, (r - 3) as u32, 3));
            i += r;
        } else if l != 0 && i > 0 && lens[i - 1] == l && run >= 3 {
            let r = run.min(6);
            v.push((16, (r - 3) as u32, 2));
            i += r;
        } else {
            v.push((l as u32, 0, 0));
            i += 1;
        }
    }
    v
}

const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Writes a dynamic block with the given code lengths (`lit_lens` has
/// 257..=286 entries, `dist_lens` 1..=30).
fn dynamic_block(
    w: &mut BitWriter,
    last: bool,
    lit_lens: &[u8],
    dist_lens: &[u8],
    repeats: bool,
    toks: &[Tok],
) {
    dynamic_header(w, last, lit_lens, dist_lens, repeats);
    let lc = canonical(lit_lens);
    let dc = canonical(dist_lens);
    body(
        w,
        toks,
        &|s| (lc[s as usize], lit_lens[s as usize] as u32),
        &|s| (dc[s as usize], dist_lens[s as usize] as u32),
    );
}

/// Writes the header of a dynamic block.
fn dynamic_header(w: &mut BitWriter, last: bool, lit_lens: &[u8], dist_lens: &[u8], repeats: bool) {
    let all: Vec<u8> = lit_lens.iter().chain(dist_lens).copied().collect();
    let seq = if repeats {
        rle(&all)
    } else {
        all.iter().map(|&l| (l as u32, 0, 0)).collect()
    };
    let mut used = [false; 19];
    for &(s, _, _) in &seq {
        used[s as usize] = true;
    }
    // Make sure there are at least two code-length symbols.
    if used.iter().filter(|&&u| u).count() < 2 {
        used[if used[0] { 1 } else { 0 }] = true;
    }
    let cl_lens = complete_lens(&used);
    let cl_codes = canonical(&cl_lens);
    let mut hclen = 19;
    while hclen > 4 && cl_lens[CL_ORDER[hclen - 1]] == 0 {
        hclen -= 1;
    }
    w.bits(last as u32, 1);
    w.bits(2, 2);
    w.bits(lit_lens.len() as u32 - 257, 5);
    w.bits(dist_lens.len() as u32 - 1, 5);
    w.bits(hclen as u32 - 4, 4);
    for &s in CL_ORDER.iter().take(hclen) {
        w.bits(cl_lens[s] as u32, 3);
    }
    for &(s, e, en) in &seq {
        w.code(cl_codes[s as usize], cl_lens[s as usize] as u32);
        w.bits(e, en);
    }
}

/// Used literal/length and distance symbols of `toks` (end-of-block
/// included).
fn used_symbols(toks: &[Tok]) -> (Vec<bool>, Vec<bool>) {
    let mut lit = vec![false; 286];
    let mut dist = vec![false; 30];
    lit[256] = true;
    for &t in toks {
        match t {
            Tok::Lit(b) => lit[b as usize] = true,
            Tok::Match(len, d) => {
                lit[len_sym(len).0 as usize] = true;
                dist[dist_sym(d).0 as usize] = true;
            }
        }
    }
    (lit, dist)
}

/// Python's verdict on a raw DEFLATE stream: the output, or `None` if it
/// rejects the stream. `None` overall if Python is unavailable.
fn py_inflate(raw: &[u8]) -> Option<Option<Vec<u8>>> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if !have_python() {
        return None;
    }
    let script = "import sys, zlib\nd = zlib.decompressobj(-15)\ntry:\n    out = d.decompress(sys.stdin.buffer.read()) + d.flush()\n    ok = d.eof\nexcept zlib.error:\n    ok = False\nif ok:\n    sys.stdout.buffer.write(out)\nelse:\n    sys.exit(3)\n";
    let mut child = Command::new("python3")
        .args(["-I", "-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(raw).unwrap();
    let out = child.wait_with_output().unwrap();
    match out.status.code() {
        Some(0) => Some(Some(out.stdout)),
        Some(3) => Some(None),
        c => panic!("python3 exited with {c:?}"),
    }
}

/// Checks that `raw` decodes to `expect`, both raw and zlib-wrapped, that the
/// output buffer must be exactly the right size, and that Python agrees.
fn check_ok(raw: &[u8], expect: &[u8]) {
    let (out, n) = rdec(raw, expect.len()).unwrap();
    assert_eq!(out, expect);
    assert_eq!(n, raw.len());
    let z = zlib_wrap(raw, expect);
    let (out, n) = zdec(&z, expect.len()).unwrap();
    assert_eq!(out, expect);
    assert_eq!(n, z.len());
    // Trailing bytes are not part of the stream.
    let mut zt = z.clone();
    zt.extend_from_slice(b"trailing");
    assert_eq!(zdec(&zt, expect.len()).unwrap().1, z.len());
    // One byte too few or too many in the output buffer.
    if !expect.is_empty() {
        assert_eq!(rdec(raw, expect.len() - 1), Err(Error::OutputOverflow));
    }
    assert_eq!(rdec(raw, expect.len() + 1), Err(Error::OutputShort));
    // Every proper prefix is truncated.
    for cut in 0..raw.len() {
        assert!(
            rdec(&raw[..cut], expect.len()).is_err(),
            "prefix {cut} accepted"
        );
    }
    if let Some(py) = py_inflate(raw) {
        assert_eq!(py.as_deref(), Some(expect), "python disagrees");
    }
}

fn check_err(raw: &[u8], size: usize, e: Error) {
    assert_eq!(rdec(raw, size), Err(e));
    if let Some(py) = py_inflate(raw) {
        assert!(py.is_none(), "python accepts a stream we reject with {e:?}");
    }
}

#[test]
fn zlib_known_streams() {
    // zlib.compress(b"") and zlib.compress(b"a").
    let empty = [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
    assert_eq!(zdec(&empty, 0), Ok((vec![], 8)));
    let a = [0x78, 0x9c, 0x4b, 0x04, 0x00, 0x00, 0x62, 0x00, 0x62];
    assert_eq!(zdec(&a, 1), Ok((b"a".to_vec(), 9)));
    // zlib.compress(b"hello hello hello hello", 9).
    let h = [
        0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08,
        0xb1,
    ];
    assert_eq!(zdec(&h, 23), Ok((b"hello hello hello hello".to_vec(), 16)));
    // A level-0 stream: one stored block.
    let s = [
        0x78, 0x01, 0x01, 0x02, 0x00, 0xfd, 0xff, b'h', b'i', 0x01, 0x3b, 0x00, 0xd2,
    ];
    assert_eq!(zdec(&s, 2), Ok((b"hi".to_vec(), 13)));
}

#[test]
fn empty_input() {
    assert_eq!(zdec(&[], 0), Err(Error::Truncated));
    assert_eq!(zdec(&[0x78], 0), Err(Error::Truncated));
    assert_eq!(zdec(&[0x78, 0x9c], 0), Err(Error::Truncated));
    assert_eq!(rdec(&[], 0), Err(Error::Truncated));
    // The shortest raw streams: an empty fixed block and an empty stored
    // block.
    check_ok(&[0x03, 0x00], b"");
    check_ok(&[0x01, 0x00, 0x00, 0xff, 0xff], b"");
}

#[test]
fn stored_blocks() {
    let mut w = BitWriter::default();
    stored_block(&mut w, false, b"hello ");
    stored_block(&mut w, false, b"");
    stored_block(&mut w, true, b"world");
    check_ok(&w.finish(), b"hello world");

    let big: Vec<u8> = (0..65535u32).map(|i| (i * 7) as u8).collect();
    let mut w = BitWriter::default();
    stored_block(&mut w, false, &big);
    stored_block(&mut w, true, &big[..3]);
    let raw = w.finish();
    let mut expect = big.clone();
    expect.extend_from_slice(&big[..3]);
    let (out, n) = rdec(&raw, expect.len()).unwrap();
    assert_eq!(out, expect);
    assert_eq!(n, raw.len());

    // Stored after a fixed block: the stored header starts at the next byte
    // boundary, whatever the bits left in the current byte.
    let mut w = BitWriter::default();
    fixed_block(&mut w, false, &[Tok::Lit(b'x')]);
    stored_block(&mut w, true, b"yz");
    check_ok(&w.finish(), b"xyz");
}

#[test]
fn fixed_blocks() {
    let toks = [
        Tok::Lit(b'a'),
        Tok::Lit(0),
        Tok::Lit(143),
        Tok::Lit(144),
        Tok::Lit(255),
        Tok::Match(3, 1),
        Tok::Match(258, 2),
        Tok::Match(10, 4),
        Tok::Match(227, 7),
        Tok::Match(130, 263),
    ];
    let mut w = BitWriter::default();
    fixed_block(&mut w, true, &toks);
    check_ok(&w.finish(), &expand(&toks));
}

#[test]
fn every_length_and_distance() {
    // 32 KiB of varied literals, then a match of every length, then a match
    // at every distance from 1 to 32768 for the extra-bit boundaries.
    let mut rng = Rng(7);
    let mut toks: Vec<Tok> = (0..32768).map(|_| Tok::Lit(rng.next() as u8)).collect();
    for len in 3..=258 {
        toks.push(Tok::Match(len, 1 + rng.below(1000)));
    }
    for &base in DIST_BASE.iter() {
        let b = base as usize;
        toks.push(Tok::Match(3, b));
        toks.push(Tok::Match(4, b + 1));
    }
    toks.push(Tok::Match(258, 32768));
    let data = expand(&toks);
    let mut w = BitWriter::default();
    fixed_block(&mut w, true, &toks);
    let raw = w.finish();
    let (out, _) = rdec(&raw, data.len()).unwrap();
    assert_eq!(out, data);
    if let Some(py) = py_inflate(&raw) {
        assert_eq!(py.as_deref(), Some(&data[..]));
    }
    // The same in a dynamic block.
    let (lu, du) = used_symbols(&toks);
    let mut w = BitWriter::default();
    dynamic_block(
        &mut w,
        true,
        &complete_lens(&lu),
        &complete_lens(&du),
        true,
        &toks,
    );
    let raw = w.finish();
    let (out, _) = rdec(&raw, data.len()).unwrap();
    assert_eq!(out, data);
    if let Some(py) = py_inflate(&raw) {
        assert_eq!(py.as_deref(), Some(&data[..]));
    }
}

#[test]
fn dynamic_blocks() {
    let toks = [
        Tok::Lit(b'a'),
        Tok::Lit(b'b'),
        Tok::Lit(b'c'),
        Tok::Match(6, 3),
        Tok::Lit(b'd'),
        Tok::Match(20, 10),
    ];
    let data = expand(&toks);
    let (lu, du) = used_symbols(&toks);
    for repeats in [false, true] {
        let mut w = BitWriter::default();
        dynamic_block(
            &mut w,
            true,
            &complete_lens(&lu),
            &complete_lens(&du),
            repeats,
            &toks,
        );
        check_ok(&w.finish(), &data);
    }
    // Several blocks of all three types.
    let mut w = BitWriter::default();
    dynamic_block(
        &mut w,
        false,
        &complete_lens(&lu),
        &complete_lens(&du),
        true,
        &toks,
    );
    stored_block(&mut w, false, b"--");
    fixed_block(&mut w, false, &[Tok::Match(5, 2)]);
    dynamic_block(
        &mut w,
        true,
        &complete_lens(&lu),
        &complete_lens(&du),
        false,
        &toks,
    );
    let mut expect = data.clone();
    expect.extend_from_slice(b"-------");
    let tail = expand(&toks);
    expect.extend_from_slice(&tail);
    check_ok(&w.finish(), &expect);
}

#[test]
fn long_codewords_use_subtables() {
    // Literal/length code with codewords of 1..=15 bits on 16 symbols:
    // symbols 'a'..='n' get 1..=14 bits, '~' and end-of-block 15.
    let mut lit = vec![0u8; 257];
    for i in 0..14 {
        lit[b'a' as usize + i] = 1 + i as u8;
    }
    lit[b'~' as usize] = 15;
    lit[256] = 15;
    let toks: Vec<Tok> = b"abcdefghijklmnn~~a".iter().map(|&b| Tok::Lit(b)).collect();
    // One distance codeword of one bit: incomplete, accepted.
    let dist = [1u8];
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &lit, &dist, true, &toks);
    check_ok(&w.finish(), &expand(&toks));
}

#[test]
fn incomplete_distance_codes() {
    let toks = [Tok::Lit(1), Tok::Lit(2)];
    let lit = complete_lens(&used_symbols(&toks).0);
    // No distance codes at all, and a single one-bit code that is used.
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &lit, &[0], true, &toks);
    check_ok(&w.finish(), &[1, 2]);
    let toks2 = [Tok::Lit(1), Tok::Match(4, 1)];
    let lit2 = complete_lens(&used_symbols(&toks2).0);
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &lit2, &[1], true, &toks2);
    check_ok(&w.finish(), &[1, 1, 1, 1, 1]);
    // Two distance codewords of two bits: incomplete, rejected.
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &lit2, &[2, 2], true, &toks2);
    check_err(&w.finish(), 5, Error::BadCodeLengths);
}

#[test]
fn errors() {
    // Reserved block type.
    let mut w = BitWriter::default();
    w.bits(1, 1);
    w.bits(3, 2);
    check_err(&w.finish(), 0, Error::BadBlockType);

    // Stored length and its complement disagree.
    check_err(
        &[0x01, 0x01, 0x00, 0xff, 0xff, b'x'],
        1,
        Error::BadStoredLength,
    );
    // Stored block cut short.
    check_err(&[0x01, 0x02, 0x00, 0xfd, 0xff, b'x'], 2, Error::Truncated);

    // Distance before the start of the output.
    let mut w = BitWriter::default();
    fixed_block(&mut w, true, &[Tok::Lit(b'a'), Tok::Match(3, 2)]);
    check_err(&w.finish(), 4, Error::DistanceTooFar);
    let mut w = BitWriter::default();
    fixed_block(&mut w, true, &[Tok::Match(3, 1)]);
    check_err(&w.finish(), 3, Error::DistanceTooFar);

    // Literal/length symbols 286 and 287 and distance symbols 30 and 31
    // have fixed codewords but are invalid.
    for s in [286, 287] {
        let mut w = BitWriter::default();
        w.bits(1, 1);
        w.bits(1, 2);
        let (c, n) = fixed_lit(b'a' as u32);
        w.code(c, n);
        let (c, n) = fixed_lit(s);
        w.code(c, n);
        w.code(0, 5);
        check_err(&w.finish(), 10, Error::InvalidSymbol);
    }
    for d in [30, 31] {
        let mut w = BitWriter::default();
        w.bits(1, 1);
        w.bits(1, 2);
        let (c, n) = fixed_lit(b'a' as u32);
        w.code(c, n);
        let (c, n) = fixed_lit(257);
        w.code(c, n);
        w.code(d, 5);
        w.bits(0, 16);
        check_err(&w.finish(), 4, Error::InvalidSymbol);
    }

    // A match running past the output size, and a stream producing too
    // little.
    let mut w = BitWriter::default();
    fixed_block(&mut w, true, &[Tok::Lit(b'a'), Tok::Match(10, 1)]);
    let raw = w.finish();
    assert_eq!(rdec(&raw, 5), Err(Error::OutputOverflow));
    assert_eq!(rdec(&raw, 12), Err(Error::OutputShort));
    assert_eq!(rdec(&raw, 11).unwrap().0, vec![b'a'; 11]);

    // Too many literal/length or distance codes.
    for (hlit, hdist) in [(30u32, 0u32), (31, 0), (0, 30), (0, 31)] {
        let mut w = BitWriter::default();
        w.bits(1, 1);
        w.bits(2, 2);
        w.bits(hlit, 5);
        w.bits(hdist, 5);
        w.bits(15, 4);
        w.bits(0, 64);
        check_err(&w.finish(), 0, Error::BadCodeCounts);
    }

    // End-of-block without a codeword.
    let mut lit = vec![0u8; 257];
    lit[1] = 1;
    lit[2] = 1;
    let mut w = BitWriter::default();
    // End-of-block has no codeword, so write the block by hand.
    {
        let all: Vec<u8> = lit.iter().chain(&[0u8]).copied().collect();
        let seq = rle(&all);
        let mut used = [false; 19];
        for &(s, _, _) in &seq {
            used[s as usize] = true;
        }
        let cl = complete_lens(&used);
        let cc = canonical(&cl);
        w.bits(1, 1);
        w.bits(2, 2);
        w.bits(0, 5);
        w.bits(0, 5);
        w.bits(15, 4);
        for &s in CL_ORDER.iter() {
            w.bits(cl[s] as u32, 3);
        }
        for &(s, e, en) in &seq {
            w.code(cc[s as usize], cl[s as usize] as u32);
            w.bits(e, en);
        }
        w.bits(0, 2);
    }
    check_err(&w.finish(), 2, Error::MissingEndOfBlock);

    // Over-subscribed and incomplete literal/length codes.
    let toks = [Tok::Lit(1)];
    let mut over = vec![0u8; 257];
    over[1] = 1;
    over[2] = 1;
    over[256] = 1;
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &over, &[0], true, &toks);
    check_err(&w.finish(), 1, Error::BadCodeLengths);
    let mut incomplete = vec![0u8; 257];
    incomplete[1] = 2;
    incomplete[256] = 2;
    let mut w = BitWriter::default();
    dynamic_block(&mut w, true, &incomplete, &[0], true, &toks);
    check_err(&w.finish(), 1, Error::BadCodeLengths);

    // Code-length repeat (16) with no previous length; a repeat that runs
    // past the declared number of lengths.
    for (first, extra, nbits) in [(16u32, 0u32, 2u32), (18, 127, 7)] {
        let mut w = BitWriter::default();
        w.bits(1, 1);
        w.bits(2, 2);
        w.bits(0, 5);
        w.bits(0, 5);
        w.bits(15, 4);
        // Code-length code: 16, 17 and 18 get 2 bits, 0 gets 2 bits.
        let mut cl = [0u8; 19];
        cl[16] = 2;
        cl[17] = 2;
        cl[18] = 2;
        cl[0] = 2;
        let cc = canonical(&cl);
        for &s in CL_ORDER.iter() {
            w.bits(cl[s] as u32, 3);
        }
        if first == 18 {
            // 138 + 138 zeros: past the 258 lengths declared.
            w.code(cc[18], 2);
            w.bits(127, 7);
        }
        w.code(cc[first as usize], 2);
        w.bits(extra, nbits);
        w.bits(0, 32);
        check_err(&w.finish(), 0, Error::BadCodeLengths);
    }

    // Input that matches no codeword of an incomplete code.
    let toks = [Tok::Lit(1), Tok::Match(4, 1)];
    let lit = complete_lens(&used_symbols(&toks).0);
    let lc = canonical(&lit);
    let mut w = BitWriter::default();
    dynamic_header(&mut w, true, &lit, &[1], true);
    w.code(lc[1], lit[1] as u32);
    let s = len_sym(4).0 as usize;
    w.code(lc[s], lit[s] as u32);
    // The only distance codeword is 0; send 1.
    w.bits(1, 1);
    w.bits(0, 16);
    check_err(&w.finish(), 5, Error::InvalidSymbol);
}

#[test]
fn zlib_wrapper_errors() {
    let data = b"some data";
    let mut w = BitWriter::default();
    stored_block(&mut w, true, data);
    let raw = w.finish();
    let good = zlib_wrap(&raw, data);
    assert_eq!(zdec(&good, data.len()).unwrap().0, data);

    // Method other than 8, window above 32 KiB, header check wrong.
    for (cmf, flg) in [(0x77u8, 0x00u8), (0x88, 0x00), (0x78, 0x9d)] {
        let mut z = good.clone();
        z[0] = cmf;
        z[1] = flg;
        if cmf != 0x78 {
            // Make the check bits right so only the field is wrong.
            z[1] = (31 - ((cmf as u32 * 256) % 31) as u8) % 31;
        }
        assert_eq!(
            zdec(&z, data.len()),
            Err(Error::BadZlibHeader),
            "{cmf:x} {flg:x}"
        );
    }
    // Preset dictionary (FDICT), check bits right.
    let base = (0x78u32 << 8) | 0x20;
    let flg = (0x20 + (31 - base % 31) % 31) as u8;
    assert_eq!((0x78u32 * 256 + flg as u32) % 31, 0);
    let mut z = good.clone();
    z[1] = flg;
    assert_eq!(zdec(&z, data.len()), Err(Error::PresetDictionary));
    // Every window size up to 32 KiB is accepted.
    for cinfo in 0..8u8 {
        let cmf = (cinfo << 4) | 8;
        let flg = ((31 - ((cmf as u32 * 256) % 31)) % 31) as u8;
        let mut z = good.clone();
        z[0] = cmf;
        z[1] = flg;
        assert!(zdec(&z, data.len()).is_ok());
    }
    // Wrong checksum, and a checksum cut short.
    let mut z = good.clone();
    let last = z.len() - 1;
    z[last] ^= 1;
    assert_eq!(zdec(&z, data.len()), Err(Error::ChecksumMismatch));
    assert_eq!(
        zdec(&good[..good.len() - 1], data.len()),
        Err(Error::Truncated)
    );
    assert_eq!(adler32(data).to_be_bytes(), good[good.len() - 4..]);
}
