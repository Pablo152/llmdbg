//! The budget property, checked exhaustively on small cases: for every
//! budget from 0 to past the full length, the text is at most the budget,
//! printable ASCII (so UTF-8), a prefix of the full text followed (when
//! truncated) by a well-formed marker whose handle parses; and resuming from
//! that handle works.

#![allow(
    clippy::too_many_arguments,
    clippy::byte_char_slices,
    clippy::type_complexity
)]
#![allow(non_upper_case_globals)]

mod common;

use common::*;
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;
use ldb_fmt::handle;
use ldb_fmt::out::reserve_for;
use ldb_fmt::{Config, Loc, Root, TypeRef};

fn sample() -> (Built, Vec<(&'static str, Vec<u8>)>) {
    let b = build(&[cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        base("char", "char", 1, DW_ATE_signed_char),
        base("double", "double", 8, DW_ATE_float),
        array("a10", "int", &[10]),
        array("s12", "char", &[12]),
        array("m22", "int", &[2, 2]),
        ptr("pint", Some("int")),
        d(DW_TAG_enumeration_type)
            .l("e")
            .name("e")
            .size(4)
            .k(enumr("ONE", 1))
            .k(enumr("TWO", 2))
            .k(enumr("FOUR", 4)),
        d(DW_TAG_structure_type)
            .l("in")
            .name("inner")
            .size(16)
            .k(member("d", "double", 0))
            .k(member("e", "e", 8))
            .k(member("p", "pint", 8)),
        d(DW_TAG_structure_type)
            .l("big")
            .name("big")
            .size(80)
            .k(member("n", "int", 0))
            .k(member("a", "a10", 4))
            .k(member("s", "s12", 44))
            .k(member("m", "m22", 56))
            .k(member("i", "in", 72)),
    ])]);
    let mut big = Vec::new();
    big.extend(le(&[7], 4));
    big.extend(le(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 4));
    big.extend(b"hello\x01\"wor\0\0");
    big.extend(le(&[11, 12, 13, 14], 4));
    big.extend(2.5f64.to_le_bytes());
    big.extend(le(&[5, 0], 4));
    let cases = vec![
        ("big", big),
        ("a10", le(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 4)),
        ("e", le(&[6], 4)),
    ];
    (b, cases)
}

/// True if `s` is an allowed output byte string.
fn ascii(s: &[u8]) -> bool {
    s.iter().all(|&c| c == b'\n' || (0x20..0x7f).contains(&c))
}

fn check_case(b: &Built, ty: &str, bytes: &[u8], cfg: Config, direct: bool) -> usize {
    let mem = Mem::with(0x10000, bytes);
    let root = if direct {
        Root::new(TypeRef::Unit(b.rel(0, ty)), Loc::direct())
    } else {
        Root::new(TypeRef::Unit(b.rel(0, ty)), Loc::memory(0x10000))
    };
    let full = render_with(b, 0, root, cfg, 100_000, bytes, &mem).unwrap();
    assert!(!full.summary.truncated);
    let n = full.text.len();
    let mut cuts = 0;
    for budget in 0..n + 300 {
        let r = render_with(b, 0, root, cfg, budget, bytes, &mem).unwrap();
        let t = r.text.as_bytes();
        assert!(t.len() <= budget, "budget {budget}: {} bytes", t.len());
        assert!(ascii(t));
        if !r.summary.truncated {
            assert_eq!(r.text, full.text, "budget {budget}");
            continue;
        }
        cuts += 1;
        assert!(
            budget < n + reserve_for(budget) + 1,
            "truncated at budget {budget} >= {n} + reserve"
        );
        if budget < 3 {
            assert_eq!(t.len(), 0);
            continue;
        }
        // The text is a prefix of the full text, then the marker.
        let (body, marker) = split_marker(&r.text);
        assert!(
            full.text.starts_with(body),
            "budget {budget}: {:?} not a prefix",
            body
        );
        match marker.strip_prefix("...cut#") {
            Some(h) => {
                let root2 =
                    handle::parse(h.as_bytes()).unwrap_or_else(|e| panic!("handle {h:?}: {e:?}"));
                // Resuming renders without error.
                let res = render_with(b, 0, root2, cfg, 100_000, bytes, &mem).unwrap();
                assert!(!res.summary.truncated);
            }
            None => assert!(marker == "...cut" || marker == "...", "marker {marker:?}"),
        }
    }
    cuts
}

/// Splits a truncated text at its marker (the last `...`).
fn split_marker(t: &str) -> (&str, &str) {
    match t.rfind("...cut") {
        Some(i) => (&t[..i], &t[i..]),
        None => {
            let i = t.rfind("...").expect("marker");
            (&t[..i], &t[i..])
        }
    }
}

#[test]
fn every_budget() {
    let (b, cases) = sample();
    let mut cfgs = vec![Config::DEFAULT];
    let mut s = Config::DEFAULT;
    s.structured = true;
    cfgs.push(s);
    let mut l = Config::DEFAULT;
    l.max_elements = 3;
    l.max_string = 4;
    l.max_depth = 2;
    cfgs.push(l);
    let mut f = Config::DEFAULT;
    f.follow_char_ptr = true;
    f.repeats = 3;
    cfgs.push(f);
    let mut total = 0;
    for (ty, bytes) in &cases {
        for c in &cfgs {
            for direct in [false, true] {
                total += check_case(&b, ty, bytes, *c, direct);
            }
        }
    }
    assert!(total > 1000, "{total} truncated renderings checked");
}

#[test]
fn resume_continues() {
    let (b, cases) = sample();
    let bytes = &cases[0].1;
    let mem = Mem::with(0x10000, bytes);
    let root = Root::new(TypeRef::Unit(b.rel(0, "big")), Loc::memory(0x10000));
    let full = render_with(&b, 0, root, Config::DEFAULT, 10_000, bytes, &mem)
        .unwrap()
        .text;
    assert_eq!(
        full,
        "{n = 7, a = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10}, s = \"hello\\001\\\"wor\", m = {{11, 12}, {13, 14}}, i = {d = 2.5, e = ONE|FOUR, p = (int *) 0x5}}"
    );
    // Elided tails render exactly the rest, after `...` for what was shown.
    let mut c = Config::DEFAULT;
    c.max_elements = 3;
    let lim = render_with(&b, 0, root, c, 10_000, bytes, &mem)
        .unwrap()
        .text;
    let h2 = lim
        .split("...+7#")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    let r3 = handle::parse(h2.as_bytes()).unwrap();
    // The array `a` itself (in memory) anchors the handle.
    assert_eq!(h2, format!("i{:x}@0x10004/3", b.off("a10")));
    assert_eq!(r3.path_len, 1);
    let tail2 = render_with(&b, 0, r3, Config::DEFAULT, 10_000, bytes, &mem)
        .unwrap()
        .text;
    assert_eq!(tail2, "{..., 4, 5, 6, 7, 8, 9, 10}");
    // From direct bytes the handle is a path from the root.
    let dl = render_with(
        &b,
        0,
        Root::new(TypeRef::Unit(b.rel(0, "big")), Loc::direct()),
        c,
        10_000,
        bytes,
        &mem,
    )
    .unwrap()
    .text;
    let h3 = dl
        .split("...+7#")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    assert_eq!(h3, format!("i{:x}@r/1.3", b.off("big")));
    let r5 = handle::parse(h3.as_bytes()).unwrap();
    let tail3 = render_with(&b, 0, r5, Config::DEFAULT, 10_000, bytes, &mem)
        .unwrap()
        .text;
    assert_eq!(tail3, "{..., a = {..., 4, 5, 6, 7, 8, 9, 10}, s = \"hello\\001\\\"wor\", m = {{11, 12}, {13, 14}}, i = {d = 2.5, e = ONE|FOUR, p = (int *) 0x5}}");
    // A cut by the budget: the handle resumes at the element being shown.
    let ints: Vec<u64> = (1000..1400).collect();
    let b2 = build(&[cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        array("a400", "int", &[400]),
    ])]);
    let m2 = Mem::with(0x20000, &le(&ints, 4));
    let mut c2 = Config::DEFAULT;
    c2.max_elements = 1000;
    let root2 = Root::new(TypeRef::Unit(b2.rel(0, "a400")), Loc::memory(0x20000));
    let cut = render_with(&b2, 0, root2, c2, 1000, &[], &m2).unwrap();
    assert!(cut.summary.truncated);
    let (body, h) = cut.text.split_once("...cut#").unwrap();
    let r4 = handle::parse(h.as_bytes()).unwrap();
    let rest = render_with(&b2, 0, r4, c2, 100_000, &[], &m2).unwrap().text;
    let last_shown: u64 = body
        .trim_end_matches(", ")
        .rsplit(", ")
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        rest,
        format!(
            "{{..., {}}}",
            (last_shown + 1..1400)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    );
}

#[test]
fn tiny_buffers() {
    // The buffer is shorter than the budget: the buffer wins.
    let (b, cases) = sample();
    let bytes = &cases[0].1;
    let ctx = b.ctx(0, bytes);
    let root = Root::new(TypeRef::Unit(b.rel(0, "big")), Loc::direct());
    for len in 0..40 {
        let mut out = vec![0u8; len];
        let mut st = ldb_fmt::start(ctx, root, Config::DEFAULT, 1000, len).unwrap();
        let mut n = 0;
        loop {
            n += 1;
            assert!(n < 10_000);
            match ldb_fmt::step(ctx, st, ldb_fmt::Reply::None, &mut out).unwrap() {
                ldb_fmt::Outcome::Continue(s) => st = s,
                ldb_fmt::Outcome::Need(..) => panic!("direct value needs nothing"),
                ldb_fmt::Outcome::Done(s) => {
                    assert!(s.len <= len);
                    assert!(s.truncated);
                    break;
                }
            }
        }
    }
    // A buffer shorter than announced to `start`: no panic, no overflow.
    let mut out = vec![0u8; 10];
    let mut st = ldb_fmt::start(ctx, root, Config::DEFAULT, 1000, 1000).unwrap();
    loop {
        match ldb_fmt::step(ctx, st, ldb_fmt::Reply::None, &mut out).unwrap() {
            ldb_fmt::Outcome::Continue(s) => st = s,
            ldb_fmt::Outcome::Need(..) => panic!(),
            ldb_fmt::Outcome::Done(s) => {
                assert!(s.len <= 10);
                break;
            }
        }
    }
}
