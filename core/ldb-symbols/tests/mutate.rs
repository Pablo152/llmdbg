//! Fixed-seed mutation test over real debug sections: compiles the test
//! programs, then flips bytes in `.debug_info`, `.debug_abbrev`, the string,
//! range, address, line and aranges sections, and runs the whole reference
//! driver (scan of every unit, aranges, line sequences, ELF symbols, name
//! hashes and every lookup) on each mutant. Passes if nothing panics and
//! every walk stops within its cap. Skips if no compiler is found.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use common::*;
use ldb_symbols::hash::{entity_hashes, Tables};
use ldb_symbols::lookup::*;
use ldb_symbols::*;

const SECTIONS: [&str; 10] = [
    ".debug_info",
    ".debug_abbrev",
    ".debug_str",
    ".debug_line",
    ".debug_ranges",
    ".debug_rnglists",
    ".debug_addr",
    ".debug_str_offsets",
    ".debug_aranges",
    ".debug_types",
];

fn build(cc: &str, flags: &[&str], srcs: &[&str], name: &str) -> Option<Vec<u8>> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ldb-symbols-mutate");
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join(name);
    let mut cmd = Command::new(cc);
    cmd.args(flags).arg("-o").arg(&out);
    for s in srcs {
        cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(s));
    }
    let o = cmd.output().ok()?;
    if !o.status.success() {
        return None;
    }
    std::fs::read(&out).ok()
}

/// Runs everything on `bin`, ignoring errors (but not panics).
fn exercise(bin: &Bin) -> usize {
    let mut ix = Index::default();
    {
        let mut stats = Stats::default();
        let mut errors = Vec::new();
        let ixr = &mut ix;
        let mut sink = |r: Record| match r {
            Record::Unit(x) => ixr.units.push(x),
            Record::UnitRange(x) => ixr.unit_ranges.push(x),
            Record::Entity(x) => ixr.entities.push(x),
            Record::Inline(x) => ixr.inlines.push(x),
            Record::CodeRange(x) => ixr.code.push(x),
            Record::TypeSig(x) => ixr.sigs.push(x),
            _ => panic!("unexpected record"),
        };
        scan_all(bin, &mut stats, &mut errors, &mut sink);
        ix.errors = errors;
    }
    let ar = bin.sec(".debug_aranges");
    let mut c = ldb_symbols::aranges::arange_start();
    for _ in 0..1_000_000 {
        match ldb_symbols::aranges::next_arange(ar, c) {
            Ok(Some((r, n))) => {
                assert!(n.off > c.off || (n.in_set != c.in_set), "aranges cursor did not move");
                ix.unit_ranges.push(r);
                c = n;
            }
            _ => break,
        }
    }
    index_symbols(bin, &mut ix);
    index_lines(bin, &mut ix);
    // Sort and encode (no name table: hashes are computed below without
    // unwrapping).
    ix.entities.sort_by(|a, b| cmp_entity(*a, *b).cmp(&0));
    ix.code.sort_by(|a, b| cmp_code_by_address(*a, *b).cmp(&0));
    ix.unit_ranges.sort_by(|a, b| cmp_unit_range(*a, *b).cmp(&0));
    ix.seqs.sort_by(|a, b| cmp_line_seq(*a, *b).cmp(&0));
    ix.sigs.sort_by(|a, b| cmp_type_sig(*a, *b).cmp(&0));
    let te = encode_table(&ix.entities, codec::ENTITY_SIZE, codec::encode_entity);
    let tc = encode_table(&ix.code, codec::CODE_RANGE_SIZE, codec::encode_code_range);
    let tu = encode_table(&ix.unit_ranges, codec::UNIT_RANGE_SIZE, codec::encode_unit_range);
    let tsq = encode_table(&ix.seqs, codec::LINE_SEQ_SIZE, codec::encode_line_seq);
    let tsg = encode_table(&ix.sigs, codec::TYPE_SIG_SIZE, codec::encode_type_sig);
    assert_eq!(is_sorted(&te, ORDER_ENTITY), Ok(true));
    assert_eq!(is_sorted(&tc, ORDER_CODE_BY_ADDRESS), Ok(true));
    let ns = bin.name_sections();
    for e in &ix.entities {
        let _ = entity_hashes(Tables { entities: &te, sigs: &tsg }, ns, *e);
    }
    let mut out = [CodeRange { owner: 1, src: 0, depth: 0, low: 0, high: 1, die: 0, func: 0, unit: 0 }; 32];
    for cr in ix.code.iter().take(200) {
        let _ = inline_chain(&tc, cr.low, 10_000, &mut out);
        let _ = unit_for_address(&tu, cr.low, 10_000);
        let _ = line_seq_for_address(&tsq, cr.low, 10_000);
    }
    ix.entities.len() + ix.code.len()
}

#[test]
fn mutate() {
    let mut bins = Vec::new();
    let configs: &[(&str, &[&str], &[&str])] = &[
        ("gcc", &["-O2", "-gdwarf-4"], &["a.c", "b.c"]),
        ("clang", &["-O2", "-gdwarf-5"], &["a.c", "b.c"]),
        ("g++", &["-O2", "-gdwarf-5"], &["prog.cc", "prog2.cc"]),
        ("g++", &["-O2", "-gdwarf-4", "-fdebug-types-section"], &["prog.cc", "prog2.cc"]),
        ("clang++", &["-O2", "-gdwarf-5", "-fdebug-types-section"], &["prog.cc", "prog2.cc"]),
        ("clang++", &["-O2", "-gdwarf-4"], &["prog.cc", "prog2.cc"]),
    ];
    for (i, (cc, flags, srcs)) in configs.iter().enumerate() {
        if let Some(b) = build(cc, flags, srcs, &format!("m{i}")) {
            bins.push(b);
        }
    }
    if bins.is_empty() {
        eprintln!("skipping: no compiler");
        return;
    }
    let iters: usize = std::env::var("LDB_SYMBOLS_MUTATIONS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let mut rng = Rng(0x0dd_ba11_cafe);
    let start = Instant::now();
    let mut slowest = 0f64;
    let mut total_records = 0usize;
    for it in 0..iters {
        let data = &bins[it % bins.len()];
        let base = Bin::from_bytes(data.clone()).unwrap();
        let present: Vec<(usize, usize)> = SECTIONS.iter().filter_map(|n| base.map.get(*n).copied()).filter(|&(_, n)| n > 0).collect();
        let mut m = data.clone();
        let (off, len) = present[rng.below(present.len() as u64) as usize];
        let flips = 1 + rng.below(8);
        for _ in 0..flips {
            let p = off + rng.below(len as u64) as usize;
            match rng.below(3) {
                0 => m[p] ^= 1 << rng.below(8),
                1 => m[p] = rng.next() as u8,
                _ => m[p] = [0, 0xff, 0x80, 0x7f][rng.below(4) as usize],
            }
        }
        let mb = Bin { data: m, map: base.map.clone() };
        let t = Instant::now();
        total_records += exercise(&mb);
        let dt = t.elapsed().as_secs_f64();
        slowest = slowest.max(dt);
        assert!(dt < 20.0, "iteration {it} took {dt} s");
    }
    eprintln!(
        "{iters} mutants of {} binaries in {:.1} s (slowest {:.3} s), {total_records} records",
        bins.len(),
        start.elapsed().as_secs_f64(),
        slowest
    );
}
