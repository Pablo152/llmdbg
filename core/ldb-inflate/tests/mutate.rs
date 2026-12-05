//! Deterministic mutation test: corrupts valid zlib streams tens of
//! thousands of times with a fixed-seed generator and decompresses each
//! result. Any panic, or any call slower than a second, is a failure; any
//! success must have produced data whose Adler-32 (computed here
//! independently) matches the stream's trailer. Where Python's `zlib` is
//! available it judges every mutant too, and the verdicts must agree. The
//! same is done on raw DEFLATE streams, where no checksum hides decoding
//! differences.

mod common;

use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

/// Adler-32 the slow, obvious way.
fn adler_ref(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u64, 0u64);
    for &x in d {
        a = (a + x as u64) % 65521;
        b = (b + a) % 65521;
    }
    ((b << 16) | a) as u32
}

/// Valid streams to corrupt, with their uncompressed sizes.
fn corpus(raw: bool) -> Vec<(String, Vec<u8>, usize)> {
    let mut rng = Rng(0x1357_9bdf);
    let mut v = Vec::new();
    // Hand-built: stored + fixed blocks.
    let mut w = BitWriter::default();
    w.bits(0, 1);
    w.bits(1, 2);
    let mut data = Vec::new();
    for &b in b"abcabcabd" {
        let (c, n) = fixed_lit(b as u32);
        w.code(c, n);
        data.push(b);
    }
    let (c, n) = fixed_lit(256);
    w.code(c, n);
    w.bits(1, 1);
    w.bits(0, 2);
    w.align();
    w.bits(3, 16);
    w.bits(!3u32 & 0xffff, 16);
    for &b in b"xyz" {
        w.bits(b as u32, 8);
        data.push(b);
    }
    let hb = w.finish();
    v.push((
        "handbuilt".into(),
        if raw { hb } else { zlib_wrap(&hb, &data) },
        data.len(),
    ));

    if !have_python() {
        return v;
    }
    let mut text = Vec::new();
    for f in ["huffman.rs", "inflate.rs", "bits.rs"] {
        text.extend_from_slice(
            &std::fs::read(format!("{}/src/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap(),
        );
    }
    text.truncate(12_000);
    let random = rng.bytes(3000);
    let mut sets = vec![("text", text), ("random", random)];
    if let Some(secs) = real_sections() {
        let info = secs.iter().find(|(n, _)| n == ".debug_info").unwrap();
        sets.push(("debug_info", info.1[..16_000].to_vec()));
        let line = secs.iter().find(|(n, _)| n == ".debug_line").unwrap();
        sets.push(("debug_line", line.1[..8_000].to_vec()));
    }
    let cfgs = [
        Cfg {
            level: 1,
            wbits: 15,
            mem_level: 8,
            strategy: 0,
        },
        Cfg {
            level: 6,
            wbits: 15,
            mem_level: 8,
            strategy: 0,
        },
        Cfg {
            level: 9,
            wbits: 12,
            mem_level: 9,
            strategy: 1,
        },
        Cfg {
            level: 6,
            wbits: 15,
            mem_level: 8,
            strategy: 2,
        },
        Cfg {
            level: 6,
            wbits: 15,
            mem_level: 8,
            strategy: 3,
        },
        Cfg {
            level: 6,
            wbits: 15,
            mem_level: 8,
            strategy: 4,
        },
        Cfg {
            level: 0,
            wbits: 15,
            mem_level: 8,
            strategy: 0,
        },
    ];
    let cfgs: Vec<Cfg> = cfgs
        .iter()
        .map(|c| Cfg {
            wbits: if raw { -c.wbits } else { c.wbits },
            ..*c
        })
        .collect();
    for (name, d) in sets {
        for (c, z) in cfgs.iter().zip(py_compress(&d, &cfgs)) {
            v.push((format!("{name}-l{}-s{}", c.level, c.strategy), z, d.len()));
        }
    }
    v
}

fn mutate(rng: &mut Rng, buf: &mut Vec<u8>) {
    let n = 1 + rng.below(3);
    for _ in 0..n {
        if buf.is_empty() {
            return;
        }
        // Mostly near the start, where block headers and code tables are.
        let off = if rng.below(2) == 0 {
            rng.below(buf.len().min(64))
        } else {
            rng.below(buf.len())
        };
        match rng.below(8) {
            0 => buf[off] = rng.next() as u8,
            1 | 2 => buf[off] ^= 1 << rng.below(8),
            3 => buf[off] = 0xff,
            4 => buf[off] = 0,
            5 => {
                let len = rng.below(buf.len() + 1);
                buf.truncate(len);
            }
            6 => {
                let b = rng.next() as u8;
                buf.insert(off, b);
            }
            _ => {
                buf.remove(off);
            }
        }
    }
}

/// Python's verdict on each stream: `Some((output, bytes consumed))` if it
/// decompresses completely, `None` if not.
fn py_verdicts(streams: &[Vec<u8>], raw: bool) -> Vec<Option<(Vec<u8>, usize)>> {
    let script = r#"
import sys, zlib, struct
inp = sys.stdin.buffer.read()
out = sys.stdout.buffer
o = 0
while o < len(inp):
    (n,) = struct.unpack_from('<Q', inp, o)
    buf = inp[o + 8:o + 8 + n]
    o += 8 + n
    d = zlib.decompressobj(int(sys.argv[1]))
    try:
        res = d.decompress(buf)
        ok = d.eof
    except zlib.error:
        ok = False
    if ok:
        out.write(struct.pack('<BQQ', 1, len(buf) - len(d.unused_data), len(res)))
        out.write(res)
    else:
        out.write(struct.pack('<B', 0))
"#;
    let mut input = Vec::new();
    for s in streams {
        input.extend_from_slice(&(s.len() as u64).to_le_bytes());
        input.extend_from_slice(s);
    }
    let mut child = Command::new("python3")
        .args(["-I", "-c", script, if raw { "-15" } else { "15" }])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&input).unwrap());
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success());
    let s = &out.stdout;
    let mut v = Vec::new();
    let mut o = 0;
    while o < s.len() {
        if s[o] == 0 {
            v.push(None);
            o += 1;
        } else {
            let used = u64::from_le_bytes(s[o + 1..o + 9].try_into().unwrap()) as usize;
            let n = u64::from_le_bytes(s[o + 9..o + 17].try_into().unwrap()) as usize;
            v.push(Some((s[o + 17..o + 17 + n].to_vec(), used)));
            o += 17 + n;
        }
    }
    assert_eq!(v.len(), streams.len());
    v
}

#[derive(Default, Debug)]
struct Stats {
    total: usize,
    ok: usize,
    errors: std::collections::BTreeMap<String, usize>,
    compared: usize,
}

#[allow(clippy::too_many_arguments)]
fn run(
    name: &str,
    raw: bool,
    original: &[u8],
    size: usize,
    iterations: usize,
    seed: u64,
    stats: &mut Stats,
) {
    let mut rng = Rng(seed);
    let mut mutants = Vec::with_capacity(iterations);
    let mut results = Vec::with_capacity(iterations);
    for it in 0..iterations {
        let mut buf = original.to_vec();
        mutate(&mut rng, &mut buf);
        // Sometimes a wrong output size as well.
        let sz = match rng.below(10) {
            0 => size + 1 + rng.below(4),
            1 => size.saturating_sub(1 + rng.below(4)),
            _ => size,
        };
        let start = Instant::now();
        let r = catch_unwind(AssertUnwindSafe(|| {
            if raw {
                rdec(&buf, sz)
            } else {
                zdec(&buf, sz)
            }
        }));
        let took = start.elapsed();
        let save = |what: &str| {
            let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("ldb-inflate-{what}-{name}-{it}"));
            let _ = std::fs::write(&path, &buf);
            path
        };
        let r = match r {
            Ok(r) => r,
            Err(_) => panic!(
                "panic on {name}, iteration {it}; input saved to {}",
                save("panic").display()
            ),
        };
        assert!(
            took < Duration::from_secs(1),
            "{name}, iteration {it} took {took:?}; input saved to {}",
            save("slow").display()
        );
        stats.total += 1;
        match &r {
            Ok((out, used)) => {
                stats.ok += 1;
                assert_eq!(out.len(), sz);
                assert!(*used <= buf.len());
                if !raw {
                    assert!(*used >= 6);
                    let trailer = u32::from_be_bytes(buf[used - 4..*used].try_into().unwrap());
                    assert_eq!(
                        adler_ref(out),
                        trailer,
                        "{name}, iteration {it}: bad checksum accepted"
                    );
                }
            }
            Err(e) => *stats.errors.entry(format!("{e:?}")).or_default() += 1,
        }
        mutants.push((buf, sz));
        results.push(r);
    }
    if !have_python() {
        return;
    }
    let streams: Vec<Vec<u8>> = mutants.iter().map(|(b, _)| b.clone()).collect();
    let verdicts = py_verdicts(&streams, raw);
    for (it, (((buf, sz), r), py)) in mutants.iter().zip(&results).zip(&verdicts).enumerate() {
        let path = || {
            let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("ldb-inflate-disagree-{name}-{it}"));
            let _ = std::fs::write(&p, buf);
            p
        };
        match (r, py) {
            (Ok((out, used)), Some((pout, pused))) => {
                assert!(
                    out == pout && used == pused,
                    "{name} {it}: python differs; {}",
                    path().display()
                );
            }
            (Ok(_), None) => panic!(
                "{name} {it}: python rejects a stream we accept; {}",
                path().display()
            ),
            (Err(e), Some((pout, _))) => assert!(
                pout.len() != *sz,
                "{name} {it}: we reject ({e:?}) a stream python accepts; {}",
                path().display()
            ),
            (Err(_), None) => {}
        }
        stats.compared += 1;
    }
}

fn mutate_all(raw: bool, total: usize, seed: u64) -> Stats {
    let corpus = corpus(raw);
    let mut stats = Stats::default();
    let per = total / corpus.len();
    // Each input has its own seed: the inputs run at once, one thread each (the same
    // mutants as one after the other), and their statistics are added up.
    let all: Vec<Stats> = std::thread::scope(|s| {
        let hs: Vec<_> = corpus
            .iter()
            .enumerate()
            .map(|(i, (name, z, size))| {
                s.spawn(move || {
                    let r = if raw { rdec(z, *size) } else { zdec(z, *size) };
                    assert_eq!(r.map(|r| r.0.len()), Ok(*size), "{name} is not valid");
                    let mut st = Stats::default();
                    run(name, raw, z, *size, per, seed + i as u64, &mut st);
                    st
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    for st in all {
        stats.total += st.total;
        stats.ok += st.ok;
        stats.compared += st.compared;
        for (k, v) in st.errors {
            *stats.errors.entry(k).or_default() += v;
        }
    }
    eprintln!("{} {stats:#?}", if raw { "raw" } else { "zlib" });
    stats
}

#[test]
fn mutate_zlib_streams() {
    let stats = mutate_all(false, 100_000, 0xfeed_0000);
    assert!(stats.total >= 90_000);
    assert!(stats.ok > 50, "too few mutants decompressed: {}", stats.ok);
}

#[test]
fn mutate_raw_streams() {
    let stats = mutate_all(true, 100_000, 0xbeef_0000);
    assert!(stats.total >= 90_000);
    assert!(
        stats.ok > 1000,
        "too few mutants decompressed: {}",
        stats.ok
    );
}
