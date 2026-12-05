//! Python's `zlib` as an oracle: compresses varied data with every level,
//! every strategy, several window sizes and memory levels, zlib-wrapped and
//! raw, and checks that we decompress each stream to the original bytes.
//! Skips if `python3` is missing.

mod common;

use common::*;

const DEFAULT: i32 = 0;
const FILTERED: i32 = 1;
const HUFFMAN_ONLY: i32 = 2;
const RLE: i32 = 3;
const FIXED: i32 = 4;
const STRATEGIES: [i32; 5] = [DEFAULT, FILTERED, HUFFMAN_ONLY, RLE, FIXED];

fn cfg(level: i32, wbits: i32, mem_level: i32, strategy: i32) -> Cfg {
    Cfg {
        level,
        wbits,
        mem_level,
        strategy,
    }
}

/// The full matrix, for data up to a few MB.
fn full_matrix() -> Vec<Cfg> {
    let mut v = Vec::new();
    for level in 0..=9 {
        for s in STRATEGIES {
            v.push(cfg(level, 15, 8, s));
        }
    }
    for wbits in [9, 10, 11, 12, 13, 14] {
        for level in [1, 6, 9] {
            v.push(cfg(level, wbits, 8, DEFAULT));
        }
    }
    for mem in [1, 4, 9] {
        v.push(cfg(6, 15, mem, DEFAULT));
        v.push(cfg(9, 15, mem, FILTERED));
    }
    for wbits in [-15, -12, -9] {
        for level in [0, 1, 6, 9] {
            v.push(cfg(level, wbits, 8, DEFAULT));
        }
        v.push(cfg(6, wbits, 8, FIXED));
        v.push(cfg(6, wbits, 8, HUFFMAN_ONLY));
    }
    v
}

/// A smaller matrix for tens of MB.
fn big_matrix() -> Vec<Cfg> {
    let mut v = vec![
        cfg(0, 15, 8, DEFAULT),
        cfg(1, 15, 8, DEFAULT),
        cfg(6, 15, 8, DEFAULT),
        cfg(9, 15, 9, DEFAULT),
        cfg(6, 9, 8, DEFAULT),
        cfg(6, -15, 8, DEFAULT),
    ];
    for s in [FILTERED, HUFFMAN_ONLY, RLE, FIXED] {
        v.push(cfg(6, 15, 8, s));
    }
    v
}

/// Compresses `data` with every configuration and checks our output.
/// Returns the number of streams checked.
fn check(name: &str, data: &[u8], cfgs: &[Cfg]) -> usize {
    check_all(&[(name, data, cfgs)])
}

/// `check` of several data sets at once: each set's configurations are cut into chunks
/// of at most 8, and the chunks (one `python3` each) run in parallel. The same streams
/// are compressed and checked as one by one.
fn check_all(sets: &[(&str, &[u8], &[Cfg])]) -> usize {
    let mut jobs: Vec<(&str, &[u8], &[Cfg])> = Vec::new();
    for &(name, data, cfgs) in sets {
        // Big inputs: one configuration per process, as level 9 of tens of MB is slow.
        let per = if data.len() > (4 << 20) { 1 } else { 8 };
        for chunk in cfgs.chunks(per) {
            jobs.push((name, data, chunk));
        }
    }
    par_map(&jobs, |&(name, data, cfgs)| check_one(name, data, cfgs)).into_iter().sum()
}

fn check_one(name: &str, data: &[u8], cfgs: &[Cfg]) -> usize {
    let streams = py_compress(data, cfgs);
    for (c, z) in cfgs.iter().zip(&streams) {
        let r = if c.wbits > 0 {
            zdec(z, data.len())
        } else {
            rdec(z, data.len())
        };
        match r {
            Ok((out, n)) => {
                assert!(out == data, "{name} {c:?}: wrong output");
                assert_eq!(n, z.len(), "{name} {c:?}: wrong stream length");
            }
            Err(e) => panic!("{name} {c:?}: {e:?}"),
        }
    }
    streams.len()
}

fn text() -> Vec<u8> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let mut v = Vec::new();
    for f in [
        "docs/PRD.md",
        "docs/aeneas-notes.md",
        "core/ldb-elf/src/lib.rs",
        "core/ldb-inflate/src/huffman.rs",
        "core/ldb-inflate/src/inflate.rs",
    ] {
        if let Ok(d) = std::fs::read(format!("{root}/{f}")) {
            v.extend_from_slice(&d);
        }
    }
    v
}

fn synthetic() -> Vec<(String, Vec<u8>)> {
    let mut rng = Rng(0xabad_1dea);
    let mut sets: Vec<(String, Vec<u8>)> = vec![
        ("empty".into(), vec![]),
        ("one".into(), vec![0x42]),
        ("two".into(), vec![0, 0xff]),
        ("hello".into(), b"hello, world\n".to_vec()),
        ("zeros-3M".into(), vec![0; 3 << 20]),
        ("a-1M".into(), vec![b'a'; 1 << 20]),
        ("abc-1M".into(), b"abc".repeat(350_000)),
        ("random-100k".into(), rng.bytes(100_000)),
        ("random-1M".into(), rng.bytes(1 << 20)),
    ];
    let t = text();
    sets.push(("text".into(), t.clone()));
    let mut tt = Vec::new();
    while tt.len() < (2 << 20) {
        tt.extend_from_slice(&t);
        let k = rng.below(64);
        tt.extend_from_slice(&rng.bytes(k));
    }
    sets.push(("text-2M".into(), tt));
    // Random chunks repeated at distances near the 32 KiB window limit.
    let mut far = Vec::new();
    while far.len() < (1 << 20) {
        let k = 16 + rng.below(300);
        let chunk = rng.bytes(k);
        far.extend_from_slice(&chunk);
        let gap = 32_700 - rng.below(200);
        far.extend_from_slice(&rng.bytes(gap));
        far.extend_from_slice(&chunk);
    }
    sets.push(("far-matches".into(), far));
    // Skewed byte distribution: long Huffman codewords.
    let skew: Vec<u8> = (0..500_000)
        .map(|_| {
            let r = rng.next();
            (r.trailing_zeros() * 8 + (r >> 60) as u32 % 3) as u8
        })
        .collect();
    sets.push(("skewed".into(), skew));
    // Every short length repeated: many small matches.
    let mut short = Vec::new();
    for i in 0..200_000u32 {
        short.push((i % 7) as u8);
        short.push((i % 11) as u8 + 100);
    }
    sets.push(("short-periods".into(), short));
    sets
}

#[test]
fn synthetic_data() {
    if !have_python() {
        eprintln!("python3 with zlib missing; skipping");
        return;
    }
    let cfgs = full_matrix();
    let sets = synthetic();
    let all: Vec<(&str, &[u8], &[Cfg])> = sets.iter().map(|(name, data)| (name.as_str(), data.as_slice(), cfgs.as_slice())).collect();
    let n = check_all(&all);
    eprintln!("synthetic: {n} streams decompressed and compared");
    assert!(n > 1000);
}

#[test]
fn real_debug_sections() {
    if !have_python() {
        eprintln!("python3 with zlib missing; skipping");
        return;
    }
    let Some(secs) = real_sections() else {
        eprintln!("gcc missing or failed; skipping");
        return;
    };
    let full = full_matrix();
    let big = big_matrix();
    let mut all = Vec::new();
    let mut sets: Vec<(&str, &[u8], &[Cfg])> = Vec::new();
    for (name, data) in &secs {
        eprintln!("{name}: {} bytes", data.len());
        sets.push((
            name,
            data,
            if data.len() < (1 << 20) { &full } else { &big },
        ));
        all.extend_from_slice(data);
    }
    // All sections together, tens of MB.
    eprintln!("all .debug sections: {} bytes", all.len());
    assert!(
        all.len() > 10 << 20,
        "expected tens of MB of debug sections"
    );
    sets.push(("all-sections", &all, &big));
    let n = check_all(&sets);
    eprintln!("real sections: {n} streams decompressed and compared");
}
