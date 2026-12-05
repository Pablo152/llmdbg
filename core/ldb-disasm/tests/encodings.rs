//! Systematically generated encodings compared with GNU `objdump -M
//! intel` (case generator adapted from `ldb-x86`'s `tests/encodings.rs`):
//! every one-byte, `0F`, `0F 38` and `0F 3A` opcode with representative
//! ModRM/SIB bytes and prefix/REX combinations; VEX, EVEX and XOP prefixes
//! with their fields varied, times every opcode and some ModRM bytes; and
//! fixed-seed random sequences. Each case is assembled (as `.byte`) under
//! its own symbol so the disassembler restarts at every case; the text of
//! the first instruction is compared where `ldb-x86` and the oracle agree
//! on the length.
//!
//! The result is a table of difference classes, not a pass/fail on text:
//! the space includes undefined and reserved encodings the oracle prints
//! in its own way. The test fails only if we name an instruction the
//! oracle rejects outside the classes listed in `guess_explained` (never
//! guess), or on a panic.
//!
//! `cargo test --release -p ldb-disasm --test encodings -- --ignored --nocapture`

mod common;

use std::collections::BTreeMap;
use std::sync::Mutex;

use common::*;
use ldb_x86::Encoding;

const CASE_LEN: usize = 16;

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
    &[0x40],
    &[0x42],
    &[0x3e],
];

fn pad(mut v: Vec<u8>, rng: &mut Rng) -> Vec<u8> {
    while v.len() < CASE_LEN {
        v.push(rng.next() as u8);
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
    for b1 in [
        0xf8u8, 0x78, 0xfc, 0xc5, 0xf9, 0xfa, 0xfb, 0x7d, 0xf1, 0xfd, 0xfe, 0xff,
    ] {
        for op in 0..=255u8 {
            for m in MODRM_SHORT {
                let mut v = vec![0xc5, b1, op];
                v.extend_from_slice(m);
                out.push(pad(v, rng));
            }
        }
    }
    for map in 1..4u8 {
        for (rxb, b2) in [
            (0xe0u8, 0x78u8),
            (0x00, 0xfd),
            (0x60, 0x79),
            (0xe0, 0xfe),
            (0xa0, 0x7f),
            (0xe0, 0xf9),
            (0xe0, 0x7c),
            (0xe0, 0x7b),
            (0xe0, 0xfa),
        ] {
            for op in 0..=255u8 {
                for m in MODRM_SHORT {
                    let mut v = vec![0xc4, rxb | map, b2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
}

fn evex_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    for map in 1..8u8 {
        for (p0hi, p1, p2) in [
            (0xf0u8, 0x7cu8, 0x48u8),
            (0x60, 0xfd, 0x08),
            (0xf0, 0x7d, 0x28),
            (0xf0, 0xfd, 0x48),
            (0xf0, 0x7e, 0x48),
            (0xf0, 0x7f, 0x48),
            (0xf0, 0xfe, 0x28),
            (0xf0, 0xff, 0x08),
            (0xf0, 0x7d, 0x18),
            (0xf0, 0xfd, 0x5a),
            (0xf0, 0x7c, 0x9f),
            (0x80, 0x45, 0x30),
        ] {
            for op in 0..=255u8 {
                for m in MODRM_SHORT {
                    let mut v = vec![0x62, p0hi | map, p1, p2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
        }
    }
}

fn xop_cases(rng: &mut Rng, out: &mut Vec<Vec<u8>>) {
    for map in 8..11u8 {
        for b2 in [0x78u8, 0xfc, 0x70, 0xf8] {
            for op in 0..=255u8 {
                for m in &MODRM_SHORT[..5] {
                    let mut v = vec![0x8f, 0xe0 | map, b2, op];
                    v.extend_from_slice(m);
                    out.push(pad(v, rng));
                }
            }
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
                for _ in 0..rng.below(4) {
                    v.push(PREFIX_BYTES[rng.below(PREFIX_BYTES.len())]);
                }
            }
            2 => {
                for _ in 0..rng.below(15) {
                    v.push(PREFIX_BYTES[rng.below(PREFIX_BYTES.len())]);
                }
            }
            _ => {
                let esc: &[&[u8]] = &[
                    &[0x0f],
                    &[0x0f, 0x38],
                    &[0x0f, 0x3a],
                    &[0xc4],
                    &[0xc5],
                    &[0x62],
                    &[0x8f],
                ];
                v.extend_from_slice(esc[rng.below(esc.len())]);
            }
        }
        out.push(pad(v, rng));
    }
}

fn all_cases() -> Vec<Vec<u8>> {
    let mut rng = Rng(0x5eed_1234_abcd_0002);
    let mut v = Vec::new();
    legacy_cases(&mut rng, &mut v);
    vex_cases(&mut rng, &mut v);
    evex_cases(&mut rng, &mut v);
    xop_cases(&mut rng, &mut v);
    random_cases(&mut rng, &mut v, 200_000);
    v
}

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
    parts
        .into_inner()
        .unwrap()
        .into_values()
        .flatten()
        .collect()
}

fn family(e: Encoding) -> &'static str {
    match e {
        Encoding::Legacy => "legacy",
        Encoding::Rex2 => "rex2",
        Encoding::Vex2 | Encoding::Vex3 => "vex",
        Encoding::Evex => "evex",
        Encoding::Xop => "xop",
    }
}

/// Where we name an instruction the oracle rejects, the reason (`None`:
/// unexplained).
fn guess_explained(x: &ldb_x86::Insn, case: &[u8]) -> Option<&'static str> {
    if stray_rex(case) {
        return Some("stray REX: GNU prints it as its own line, then decodes the rest");
    }
    if x.encoding == Encoding::Rex2
        && ((x.map == 0 && x.opcode == 0x9b) || (x.map == 1 && x.opcode == 0xc7))
    {
        return Some("REX2 on fwait or on group 9: GNU rejects, ldb-x86 decodes");
    }
    if x.encoding == Encoding::Legacy && x.map == 0 && x.opcode == 0x9b {
        return Some("fwait: GNU folds it into the next (here undefined) x87 instruction");
    }
    None
}

/// Known reasons for a text difference (`None`: unexplained).
fn text_explained(
    case: &[u8],
    x: &ldb_x86::Insn,
    ours: &str,
    theirs: &str,
) -> Option<&'static str> {
    if stray_rex(case) {
        return Some("stray REX: GNU prints it as its own line, then decodes the rest without it");
    }
    let n = ldb_disasm::prefix::prefix_len(*x);
    let segs = case[..n.min(case.len())]
        .iter()
        .filter(|b| matches!(b, 0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65))
        .count();
    if segs > 1 && x.seg != 0 {
        return Some("several segment prefixes: GNU marks the last one consumed and prints the FS/GS one twice");
    }
    if x.addrsize && ours.contains("[eip") {
        return Some("67 with RIP-relative: the address is cut to 32 bits as the processor does; GNU prints 64");
    }
    let rel8 = x.encoding == Encoding::Legacy
        && x.map == 0
        && (matches!(x.opcode, 0x70..=0x7f | 0xe0..=0xe3 | 0xeb));
    if rel8 && x.opsize && !x.w {
        return Some("66 on a rel8 branch: we follow ldb-x86 (16-bit target, AMD), GNU prints data16 and the full target");
    }
    let _ = (ours, theirs);
    None
}

#[test]
#[ignore]
fn encodings() {
    if !have("objdump") || !have("as") {
        eprintln!("objdump or as missing; skipping");
        return;
    }
    let cases = all_cases();
    let t = std::time::Instant::now();
    let gnu = oracle_firsts(Oracle::Gnu, &cases, 16);
    eprintln!(
        "{} cases, oracle ran in {:.1}s",
        cases.len(),
        t.elapsed().as_secs_f64()
    );
    let mut by_family: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let mut diffs = Classes::default();
    let mut gaps = Classes::default();
    let mut guesses = Classes::default();
    let mut unexplained = 0u64;
    for (c, l) in cases.iter().zip(&gnu) {
        let Some(l) = l else { continue };
        let Ok(d) = ldb_disasm::decode(c, 0, l.addr) else {
            continue;
        };
        let x = d.insn;
        let inv = oracle_invalid(&l.text);
        if !inv && x.len != l.bytes.len() {
            continue;
        }
        let (r, ours) = ours(c, 0, l.addr);
        let fam = family(x.encoding);
        if inv {
            if r.known {
                let why = guess_explained(&x, c);
                let key = match why {
                    Some(w) => format!("explained ({w}): {}", ident(&x)),
                    None => {
                        unexplained += 1;
                        format!(
                            "UNEXPLAINED ours named, GNU (bad): {} {}",
                            ident(&x),
                            mnemonic(&ours).0
                        )
                    }
                };
                guesses.add(
                    key,
                    format!("{} | {} | ours: {}", hex(c), l.text.trim(), ours),
                );
            }
            continue;
        }
        let theirs = gnu_normalise(&l.text);
        let e = by_family.entry(fam).or_default();
        e.0 += 1;
        if ours == theirs {
            e.1 += 1;
            continue;
        }
        if !r.known {
            gaps.add(
                format!("{}: {}", ident(&x), mnemonic(&theirs).0),
                format!("{} | {}", hex(&c[..x.len]), theirs),
            );
            continue;
        }
        let why = text_explained(c, &x, &ours, &theirs);
        let key = match why {
            Some(w) => format!("explained ({w})"),
            None => format!(
                "{}: ours {} | gnu {}",
                ident(&x),
                mnemonic(&ours).0,
                mnemonic(&theirs).0
            ),
        };
        diffs.add(
            key,
            format!("{} | {} | ours: {}", hex(&c[..x.len]), theirs, ours),
        );
    }
    eprintln!("\n== {} cases", cases.len());
    for (k, (a, b)) in &by_family {
        eprintln!(
            "  {k:>8}: {a:>8} compared, {b:>8} identical ({:.2}%)",
            100.0 * *b as f64 / (*a).max(1) as f64
        );
    }
    let limit = std::env::var("LDB_DISASM_CLASSES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(80);
    diffs.print("text differences", limit);
    gaps.print("no table entry (ours (bad), GNU names it)", limit);
    guesses.print("ours names it, GNU (bad)", limit);
    assert_eq!(unexplained, 0, "named encodings the oracle rejects");
}
