//! Fixed-seed mutation test over real debug sections: compiles the test
//! programs, flips bytes in the DWARF sections the crate reads, and runs
//! every query on each mutant (scope walks from the root and from each
//! function, in batches; line queries for every file and many lines;
//! address -> row; post-prologue). Passes if nothing panics and every walk
//! stops within its cap and in bounded time. Skips if no compiler is found.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::*;
use ldb_dwarf::consts::*;
use ldb_line::LineProgram;
use ldb_scope::attrs::{collect, pc_hit};
use ldb_scope::breakpoints::line_breakpoints;
use ldb_scope::lines::{after_prologue, line_addresses, row_at};
use ldb_scope::scope::EMPTY_ENTRY;

const SECTIONS: [&str; 10] = [
    ".debug_info",
    ".debug_abbrev",
    ".debug_str",
    ".debug_line",
    ".debug_line_str",
    ".debug_loc",
    ".debug_loclists",
    ".debug_ranges",
    ".debug_rnglists",
    ".debug_addr",
];

fn build(cc: &str, flags: &[&str], srcs: &[&str], name: &str) -> Option<Vec<u8>> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ldb-scope-mutate");
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join(name);
    let mut cmd = Command::new(cc);
    cmd.current_dir(&dir)
        .args(flags)
        .args(["-g", "-no-pie", "-fno-pie", "-o"])
        .arg(&out);
    for s in srcs {
        cmd.arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(s),
        );
    }
    let o = cmd.output().ok()?;
    if !o.status.success() {
        return None;
    }
    std::fs::read(&out).ok()
}

/// Every function entry of a unit (as far as the mutant still decodes).
fn entries(r: ldb_scope::Resolver<'_>) -> Vec<(usize, u64, u64)> {
    let mut v = Vec::new();
    let mut off = r.unit.header.entries_off;
    let mut turns = 0;
    while off < r.unit.data.len() && turns < 100_000 {
        turns += 1;
        let Ok(d) = r.unit.die_at(off) else { break };
        if d.is_null() {
            off = d.attrs_off;
            continue;
        }
        let Ok((a, end)) = collect(r.unit, d) else {
            break;
        };
        if end <= off {
            break;
        }
        off = end;
        if d.tag != DW_TAG_subprogram {
            continue;
        }
        if let Ok(h) = pc_hit(r, a, 0) {
            if h.has_pc {
                if let Ok(h2) = pc_hit(r, a, h.entry) {
                    v.push((
                        d.offset,
                        h.entry,
                        if h2.contains { h2.high } else { h.entry },
                    ));
                }
            }
        }
    }
    v
}

/// Runs every query on `bin`, ignoring errors (but not panics). Returns the
/// number of records produced.
fn exercise(bin: &Bin) -> usize {
    let secs = bin.sections();
    let mut n = 0;
    for off in unit_offsets(secs.info).into_iter().take(16) {
        let Some(ctx) = UnitCtx::new(secs, off) else {
            continue;
        };
        let Some(r) = ctx.resolver(secs) else {
            continue;
        };
        let funcs = entries(r);
        let mut pcs: Vec<u64> = Vec::new();
        for (_, e, h) in &funcs {
            pcs.push(*e);
            pcs.push(e.wrapping_add(h.wrapping_sub(*e) / 2));
            pcs.push(h.wrapping_sub(1));
        }
        for (k, pc) in pcs.iter().enumerate().take(60) {
            if let Ok(v) = scope_items(r, *pc, 0, k % 3) {
                n += v.len();
            }
            let mut tiny = [EMPTY_ENTRY; 2];
            let _ = scope_items_with(r, *pc, 0, 0, &mut tiny);
        }
        for (die, e, _) in funcs.iter().take(20) {
            if let Ok(v) = scope_items(r, *e, *die, 0) {
                n += v.len();
            }
        }
        let Some((stmt, comp, _)) = unit_line_info(r) else {
            continue;
        };
        let Ok(p) = LineProgram::parse(
            bin.sec(".debug_line"),
            stmt as usize,
            bin.sec(".debug_line_str"),
            bin.sec(".debug_str"),
        ) else {
            continue;
        };
        let mut out = [0u64; 16];
        for file in [
            "scope.c",
            "scope.cc",
            "util.h",
            "main2.c",
            "/x/scope.c",
            "data/scope.c",
        ] {
            for line in [1u64, 5, 14, 20, 25, 33, 47, 50, 61, 70, 1000] {
                if let Ok(g) =
                    line_addresses(p, file.as_bytes(), &comp, line, line % 2 == 0, &mut out)
                {
                    n += g.count;
                }
                let mut path = [EMPTY_ENTRY; 16];
                let (mut o2, mut seen) = ([0u64; 32], [0u64; 32]);
                if let Ok(b) = line_breakpoints(
                    r,
                    p,
                    file.as_bytes(),
                    &comp,
                    line,
                    line % 3 == 0,
                    &mut path,
                    &mut o2,
                    &mut seen,
                ) {
                    n += b.count;
                }
            }
        }
        for (_, e, h) in funcs.iter().take(20) {
            let _ = row_at(p, *e);
            let _ = after_prologue(p, p.program_offset(), *e, *h);
            let _ = after_prologue(p, 7, *e, *h);
        }
    }
    n
}

#[test]
fn mutated_sections_do_not_panic_or_hang() {
    let configs: [(&str, &[&str], &[&str], &str); 5] = [
        ("gcc", &["-O2", "-gdwarf-5"], &["scope.c"], "gcc-o2-v5"),
        (
            "gcc",
            &["-O0", "-gdwarf-4"],
            &["main2.c", "util.c"],
            "gcc-o0-v4-two",
        ),
        ("clang", &["-O2", "-gdwarf-4"], &["scope.c"], "clang-o2-v4"),
        ("g++", &["-O2", "-gdwarf-4"], &["scope.cc"], "gxx-o2-v4"),
        (
            "clang++",
            &["-O0", "-gdwarf-5"],
            &["scope.cc"],
            "clangxx-o0-v5",
        ),
    ];
    let mut built = 0;
    let mut rng = Rng(0x0005_c09e_1234_abcd);
    let mut mutants = 0;
    let mut slowest = Duration::ZERO;
    for (cc, flags, srcs, name) in configs {
        let Some(orig) = build(cc, flags, srcs, name) else {
            eprintln!("{name}: compiler missing, skipped");
            continue;
        };
        built += 1;
        let clean = Bin::from_bytes(orig.clone()).unwrap();
        let base = exercise(&clean);
        assert!(
            base > 0,
            "{name}: nothing exercised on the unmutated binary"
        );
        let spans: Vec<(usize, usize)> = SECTIONS
            .iter()
            .filter_map(|s| clean.map.get(*s).copied())
            .filter(|(_, n)| *n > 0)
            .collect();
        // The 400 mutants are made one by one from the seed (the same ones as in a
        // sequential loop), then exercised on 16 threads.
        let batch: Vec<(usize, Vec<u8>)> = (0..400)
            .map(|round| {
                let mut data = orig.clone();
                let (off, size) = spans[rng.below(spans.len() as u64) as usize];
                let flips = 1 + rng.below(8);
                for _ in 0..flips {
                    let at = off + rng.below(size as u64) as usize;
                    data[at] = match rng.below(4) {
                        0 => rng.next() as u8,
                        1 => data[at] ^ (1 << rng.below(8)),
                        2 => 0xff,
                        _ => 0,
                    };
                }
                (round, data)
            })
            .collect();
        let slow: Vec<Duration> = std::thread::scope(|s| {
            let hs: Vec<_> = batch
                .chunks(batch.len().div_ceil(16))
                .map(|c| {
                    s.spawn(move || {
                        let mut slow = Duration::ZERO;
                        for (round, data) in c {
                            let bin = Bin::from_bytes(data.clone()).unwrap();
                            let t = Instant::now();
                            let _ = exercise(&bin);
                            let dt = t.elapsed();
                            slow = slow.max(dt);
                            assert!(
                                dt < Duration::from_secs(20),
                                "{name} mutant {round}: {dt:?}"
                            );
                        }
                        slow
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        });
        slowest = slow.into_iter().fold(slowest, Duration::max);
        mutants += batch.len();
    }
    eprintln!("{built} binaries, {mutants} mutants, slowest {slowest:?}");
}
