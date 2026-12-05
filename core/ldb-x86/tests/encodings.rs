//! Systematically generated encodings compared with GNU `objdump` and
//! `llvm-objdump`: every one-byte, `0F`, `0F 38` and `0F 3A` opcode with
//! representative ModRM/SIB bytes and prefix/REX combinations; VEX (two-
//! and three-byte), EVEX, XOP and REX2 prefixes with their fields varied,
//! times every opcode and some ModRM bytes; and fixed-seed random 15-byte
//! sequences, plain and with prefix-shaped starts. Each case is assembled
//! (as `.byte`) into an object file under its own symbol, so the
//! disassemblers restart at every case; the first instruction each prints
//! is compared with `decode` for validity and length.
//!
//! Differences are put into classes (see `explain`). Two are accepted by
//! design and documented in the crate: the decoder does not check which
//! opcodes exist in the VEX/EVEX/XOP maps, nor whether a defined legacy
//! opcode is defined with the given mandatory prefix or ModRM.mod (the
//! class is accepted only when the oracle accepts the same opcode in some
//! other case). The test fails on any difference outside the named classes.
//!
//! `cargo test --release -p ldb-x86 --test encodings -- --nocapture`

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use common::*;
use ldb_x86::{decode, Encoding, Error, Insn};

const CASE_LEN: usize = 16;

/// ModRM (+SIB, +displacement) samples: register forms for each reg value,
/// and the memory forms that change the length.
const MODRM: &[&[u8]] = &[
    &[0x00],
    &[0x08],
    &[0x10],
    &[0x18],
    &[0x20],
    &[0x28],
    &[0x30],
    &[0x38],
    &[0x05, 0x10, 0x20, 0x30, 0x40],
    &[0x04, 0x24],
    &[0x04, 0x25, 0x10, 0x20, 0x30, 0x40],
    &[0x44, 0x8d, 0x08],
    &[0x84, 0x24, 0x10, 0x20, 0x30, 0x40],
    &[0x85, 0x10, 0x20, 0x30, 0x40],
    &[0x45, 0x7f],
    &[0xc0],
    &[0xc8],
    &[0xd1],
    &[0xd8],
    &[0xe2],
    &[0xe8],
    &[0xf3],
    &[0xf8],
    &[0xfa],
    &[0xfb],
    &[0xff],
];

/// Short ModRM sample set for the large VEX/EVEX spaces.
const MODRM_SHORT: &[&[u8]] = &[
    &[0x00],
    &[0x05, 0x10, 0x20, 0x30, 0x40],
    &[0x44, 0x8d, 0x08],
    &[0x94, 0x24, 0x10, 0x20, 0x30, 0x40],
    &[0xc1],
    &[0xf8],
];

const PREFIXES: &[&[u8]] = &[
    &[],
    &[0x66],
    &[0x67],
    &[0xf2],
    &[0xf3],
    &[0xf0],
    &[0x48],
    &[0x41],
    &[0x4c],
    &[0x66, 0x48],
    &[0x2e],
    &[0x64],
    &[0x48, 0x66],
    &[0x66, 0xf2],
    &[0xf3, 0x66],
];

/// Filler after a case's bytes: `int3`s keep the oracles' next
/// instruction short and fixed.
fn pad(mut v: Vec<u8>, rng: &mut Rng) -> Vec<u8> {
    // Immediates and displacements come from the filler; use a mix of
    // values so sign and size effects show.
    while v.len() < CASE_LEN {
        let b = rng.byte();
        v.push(b);
    }
    v.truncate(CASE_LEN);
    v
}

fn legacy_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    let maps: &[&[u8]] = &[&[], &[0x0f], &[0x0f, 0x38], &[0x0f, 0x3a]];
    for map in maps {
        for op in 0..=255u8 {
            for pre in PREFIXES {
                for m in MODRM {
                    let mut v = pre.to_vec();
                    v.extend_from_slice(map);
                    v.push(op);
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
}

fn vex_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    // VEX2: R, vvvv, L, pp varied.
    for b1 in [0xf8u8, 0x78, 0xfc, 0xc5, 0xf9, 0xfa, 0xfb, 0x7d] {
        for op in 0..=255u8 {
            for m in MODRM_SHORT {
                let mut v = vec![0xc5, b1, op];
                v.extend_from_slice(m);
                out.push(pad(v, rng));
            }
        }
    }
    // VEX3: every map number, W/L/pp varied.
    for map in 0..32u8 {
        for (rxb, b2) in [(0xe0u8, 0x78u8), (0x00, 0xfd), (0x60, 0x79), (0xe0, 0xfe), (0xa0, 0x7f)] {
            for op in 0..=255u8 {
                let ms: &[&[u8]] = if map <= 3 || map == 7 { MODRM_SHORT } else { &MODRM_SHORT[..2] };
                for m in ms {
                    let mut v = vec![0xc4, rxb | map, b2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
    // VEX after prefixes that make it invalid, and after 67/segment.
    for pre in [&[0x66u8][..], &[0xf3], &[0xf2], &[0xf0], &[0x48], &[0x67], &[0x2e], &[0x40, 0x67]] {
        for op in [0x10u8, 0x58, 0x77, 0xc2] {
            let mut v = pre.to_vec();
            v.extend_from_slice(&[0xc5, 0xf8, op, 0xc1]);
            out.push(pad(v, rng));
            let mut v = pre.to_vec();
            v.extend_from_slice(&[0xc4, 0xe1, 0x78, op, 0xc1]);
            out.push(pad(v, rng));
        }
    }
}

fn evex_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    for map in 0..8u8 {
        for (p0hi, p1, p2) in [
            (0xf0u8, 0x7cu8, 0x48u8), // W0 pp0, L'L=10, V'=1
            (0x60, 0xfd, 0x08),      // R=1 X=0 B=1 (inverted), W1 pp1
            (0xf8, 0x7e, 0x28),      // B4 set (APX), pp2, L=01
            (0xe0, 0x7b, 0x18),      // U bit clear (APX X4), pp3, b=1
            (0xf0, 0x7c, 0x00),      // aaa=0, L=00
            (0xf0, 0x7c, 0x9f),      // z=1, aaa=7
        ] {
            for op in 0..=255u8 {
                let ms: &[&[u8]] = if p2 == 0x48 || p2 == 0x08 { MODRM_SHORT } else { &MODRM_SHORT[..3] };
                for m in ms {
                    let mut v = vec![0x62, p0hi | map, p1, p2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
    for pre in [&[0x66u8][..], &[0xf3], &[0x48], &[0x67], &[0x64]] {
        let mut v = pre.to_vec();
        v.extend_from_slice(&[0x62, 0xf1, 0x7c, 0x48, 0x58, 0xc1]);
        out.push(pad(v, rng));
    }
}

fn xop_rex2_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    for map in 0..32u8 {
        for b2 in [0x78u8, 0xfc] {
            for op in 0..=255u8 {
                for m in &MODRM_SHORT[..3] {
                    let mut v = vec![0x8f, 0xe0 | map, b2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
    for payload in [0x00u8, 0x08, 0x80, 0x88, 0x11, 0x7f, 0xff, 0x44] {
        for op in 0..=255u8 {
            for m in &MODRM_SHORT[..4] {
                let mut v = vec![0xd5, payload, op];
                v.extend_from_slice(m);
                out.push(pad(v, rng));
            }
        }
    }
    for pre in [&[0x66u8][..], &[0xf3], &[0xf0], &[0x48], &[0x67]] {
        for tail in [&[0xd5u8, 0x00, 0x01, 0xc0][..], &[0xd5, 0x00, 0xa1], &[0xd5, 0x80, 0xaf, 0xc0]] {
            let mut v = pre.to_vec();
            v.extend_from_slice(tail);
            out.push(pad(v, rng));
        }
    }
}

const PREFIX_BYTES: &[u8] = &[
    0x26, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x66, 0x67, 0xf0, 0xf2, 0xf3, 0x40, 0x48, 0x41, 0x4f,
];

fn random_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>, n: usize) {
    for i in 0..n {
        let mut v = Vec::new();
        match i % 4 {
            0 => {}
            1 => {
                // A few prefixes first.
                for _ in 0..rng.below(4) {
                    v.push(PREFIX_BYTES[rng.below(PREFIX_BYTES.len())]);
                }
            }
            2 => {
                // Long prefix runs, to reach the 15-byte limit.
                for _ in 0..rng.below(15) {
                    v.push(PREFIX_BYTES[rng.below(PREFIX_BYTES.len())]);
                }
            }
            _ => {
                let esc: &[&[u8]] = &[&[0x0f], &[0x0f, 0x38], &[0x0f, 0x3a], &[0xc4], &[0xc5], &[0x62], &[0x8f], &[0xd5]];
                v.extend_from_slice(esc[rng.below(esc.len())]);
            }
        }
        out.push(pad(v, rng));
    }
}

fn all_cases() -> Vec<Vec<u8>> {
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    let mut v = Vec::new();
    legacy_cases(&mut rng, &mut v);
    vex_cases(&mut rng, &mut v);
    evex_cases(&mut rng, &mut v);
    xop_rex2_cases(&mut rng, &mut v);
    random_cases(&mut rng, &mut v, 400_000);
    v
}

/// The first instruction of every case, from one oracle, run in parallel
/// over chunks.
fn oracle_firsts(oracle: Oracle, cases: &[Vec<u8>], threads: usize) -> Vec<Option<Line>> {
    let dir = scratch_dir("encodings");
    let chunk = cases.len().div_ceil(threads);
    let parts: Mutex<BTreeMap<usize, Vec<Option<Line>>>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for (ci, c) in cases.chunks(chunk).enumerate() {
            let parts = &parts;
            let dir = &dir;
            s.spawn(move || {
                let name = format!("{}-{ci}", oracle.name());
                let obj = assemble_cases(dir, &name, c);
                let f = first_insns(oracle, &obj, c.len());
                parts.lock().unwrap().insert(ci, f);
            });
        }
    });
    parts.into_inner().unwrap().into_values().flatten().collect()
}

/// An opcode identity for the "defined somewhere" test: encoding family,
/// map, opcode, and ModRM.reg for the group opcodes.
fn opkey(x: &Insn) -> (u8, u8, u8, u8) {
    let fam = match x.encoding {
        Encoding::Legacy | Encoding::Rex2 => 0,
        Encoding::Vex2 | Encoding::Vex3 => 1,
        Encoding::Evex => 2,
        Encoding::Xop => 3,
    };
    let group = fam == 0
        && ((x.map == 0 && matches!(x.opcode, 0x80..=0x83 | 0x8f | 0xc0 | 0xc1 | 0xc6 | 0xc7 | 0xd0..=0xd3 | 0xf6 | 0xf7 | 0xfe | 0xff))
            || (x.map == 1 && matches!(x.opcode, 0x00 | 0x01 | 0x18 | 0x71..=0x73 | 0xae | 0xba | 0xc7)));
    (fam, x.map, x.opcode, if group { x.modrm_reg() } else { 8 })
}

struct Outcome {
    agree: u64,
    both_invalid: u64,
    no_output: u64,
    classes: Classes,
}

/// Names the class of a difference between `ours` and the oracle line.
/// `defined` holds the opcode keys the oracle accepted in any case.
fn explain(
    oracle: Oracle,
    case: &[u8],
    ours: &Result<Insn, Error>,
    line: &Line,
    other: Option<&Line>,
    defined: &BTreeSet<(u8, u8, u8, u8)>,
) -> String {
    let inv = oracle_invalid(&line.text);
    let fake = Line { addr: 0, bytes: line.bytes.clone(), text: line.text.clone() };
    if let Some(c) = common::explain(oracle, &fake, ours, case) {
        return format!("explained: {c}");
    }
    // The two disassemblers disagree with each other and the decoder sides
    // with the other one (the disagreements are listed separately).
    if let Some(o) = other {
        let olen = if oracle_invalid(&o.text) { 0 } else { o.bytes.len() };
        let ours_len = ours.map(|x| x.len).unwrap_or(0);
        let this_len = if oracle_invalid(&line.text) { 0 } else { line.bytes.len() };
        if olen == ours_len && olen != this_len {
            let key = match ours {
                Ok(x) => ident(x),
                Err(e) => format!("{e:?}"),
            };
            return format!("oracles disagree, ours = the other: {key}");
        }
    }
    match ours {
        Ok(x) if inv => {
            let fam = opkey(x).0;
            if fam != 0 {
                return format!("accepted by design: {:?} opcode existence / pp / W / L not checked", x.encoding);
            }
            if defined.contains(&opkey(x)) {
                return "accepted by design: defined legacy opcode, undefined prefix/mod/rm combination".into();
            }
            if x.lock {
                return "accepted by design: lock on an instruction that does not allow it".into();
            }
            format!("UNEXPLAINED oracle invalid, ours valid: {}", ident(x))
        }
        Ok(x) => format!("UNEXPLAINED length ours {} oracle {}: {}", x.len, line.bytes.len(), ident(x)),
        Err(e) => {
            let (m, _) = mnemonic(&line.text);
            format!("UNEXPLAINED ours {e:?}, oracle valid: {m}")
        }
    }
}

fn compare_all(oracle: Oracle, cases: &[Vec<u8>], firsts: &[Option<Line>], others: &[Option<Line>]) -> Outcome {
    let mut defined = BTreeSet::new();
    for (c, l) in cases.iter().zip(firsts) {
        if let (Some(l), Ok(x)) = (l, decode(c, 0)) {
            if !oracle_invalid(&l.text) && x.len == l.bytes.len() {
                defined.insert(opkey(&x));
            }
        }
    }
    let mut o = Outcome { agree: 0, both_invalid: 0, no_output: 0, classes: Classes::default() };
    for ((c, l), other) in cases.iter().zip(firsts).zip(others) {
        let Some(l) = l else {
            o.no_output += 1;
            continue;
        };
        let ours = decode(c, 0);
        let inv = oracle_invalid(&l.text);
        match (&ours, inv) {
            (Err(_), true) => o.both_invalid += 1,
            (Ok(x), false) if x.len == l.bytes.len() => o.agree += 1,
            _ => {
                let class = explain(oracle, c, &ours, l, other.as_ref(), &defined);
                o.classes.add(class, format!("{} | {} | ours {:?}", hex(c), l.text.trim(), ours.map(|x| x.len)));
            }
        }
    }
    o
}

#[test]
fn encodings() {
    if !have("objdump") || !have("llvm-objdump") || !have("as") {
        eprintln!("objdump, llvm-objdump or as missing; skipping");
        return;
    }
    let cases = all_cases();
    let t = std::time::Instant::now();
    // Both oracles at once (16 threads each).
    let (gnu, llvm) = std::thread::scope(|s| {
        let g = s.spawn(|| oracle_firsts(Oracle::Gnu, &cases, 16));
        let l = oracle_firsts(Oracle::Llvm, &cases, 16);
        (g.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), l)
    });
    eprintln!("{} cases, oracles ran in {:.1}s", cases.len(), t.elapsed().as_secs_f64());

    // Where the two oracles disagree with each other, and which one we
    // side with.
    let mut between = Classes::default();
    for ((c, g), l) in cases.iter().zip(&gnu).zip(&llvm) {
        let (Some(g), Some(l)) = (g, l) else { continue };
        let gi = oracle_invalid(&g.text);
        let li = oracle_invalid(&l.text);
        let glen = if gi { 0 } else { g.bytes.len() };
        let llen = if li { 0 } else { l.bytes.len() };
        if glen != llen {
            let ours = decode(c, 0).map(|x| x.len).unwrap_or(0);
            let side = if ours == glen {
                "ours = GNU"
            } else if ours == llen {
                "ours = LLVM"
            } else {
                "ours = neither"
            };
            let key = match decode(c, 0) {
                Ok(x) => ident(&x),
                Err(e) => format!("{e:?}"),
            };
            between.add(
                format!("{side}: {key}"),
                format!("{} | gnu {} [{}] | llvm {} [{}]", hex(c), glen, g.text.trim(), llen, l.text.trim()),
            );
        }
    }
    between.print("GNU vs LLVM disagreements (length; 0 = invalid)");

    let mut unexplained = 0;
    for (o, f, other) in [(Oracle::Gnu, &gnu, &llvm), (Oracle::Llvm, &llvm, &gnu)] {
        let r = compare_all(o, &cases, f, other);
        eprintln!(
            "\n== {}: {} cases: {} same length, {} both invalid, {} without output",
            o.name(),
            cases.len(),
            r.agree,
            r.both_invalid,
            r.no_output
        );
        r.classes.print("differences");
        unexplained += r
            .classes
            .map
            .iter()
            .filter(|(k, _)| k.starts_with("UNEXPLAINED"))
            .map(|(_, v)| v.0)
            .sum::<u64>();
    }
    assert_eq!(unexplained, 0, "unexplained differences");
}
