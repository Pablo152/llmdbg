//! Deterministic mutation test: corrupts the DWARF sections of real and
//! hand-built inputs tens of thousands of times with a fixed-seed generator
//! and walks every accessor on each result (all units, entries, attributes,
//! siblings, strings, addresses, range and location lists, table headers).
//! Any panic is a failure; so is a mutant that takes longer than a time
//! limit (a hang), and the walker's own loops have iteration caps.

// DWARF constants keep the standard spelling, also in patterns.
#![allow(non_upper_case_globals)]

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use common::{collect_locs, collect_ranges, walk_section, Asm, Sects, Skeleton, STEP_CAP};
use ldb_dwarf::abbrev::{find_linear, index_table, scan_table};
use ldb_dwarf::lists::{ListContext, ListFormat};
use ldb_dwarf::tables::{addr_header_at, list_offset, list_table_header_at, str_offsets_header_at};
use ldb_dwarf::unit::next_unit_offset;

/// Entries walked per section per mutant, for small and for large inputs.
const MAX_DIES: usize = 4000;
const MAX_DIES_LARGE: usize = 800;
/// A single mutant taking longer than this is reported as a hang.
const TIME_LIMIT: Duration = Duration::from_secs(5);

/// xorshift64*: small, fixed, reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

const INTERESTING: [u64; 12] = [
    0,
    1,
    0x7f,
    0x80,
    0xff,
    0xffff,
    0xffff_fff0,
    0xffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    u64::MAX - 7,
    0x1_0000_0000,
];

/// Copies the DWARF sections of `s` into a fresh, compact `Sects`.
fn compact(s: &Sects) -> Sects {
    let mut data = Vec::new();
    let mut map = std::collections::HashMap::new();
    let mut names: Vec<&String> = s.map.keys().collect();
    names.sort();
    for name in names {
        for sec in s.all(name) {
            let o = data.len();
            data.extend_from_slice(sec);
            map.entry(name.clone()).or_insert_with(Vec::new).push((o, sec.len()));
        }
    }
    Sects {
        data,
        map,
        is_dwo: s.is_dwo,
    }
}

/// Corrupts 1 to 4 places. Most land in the abbreviation table or near the
/// start of a section, where headers are.
fn mutate(rng: &mut Rng, s: &mut Sects) {
    let mut secs: Vec<(String, usize)> = Vec::new();
    for (k, v) in &s.map {
        for (i, sec) in v.iter().enumerate() {
            if sec.1 > 0 {
                secs.push((k.clone(), i));
            }
        }
    }
    secs.sort();
    if secs.is_empty() {
        return;
    }
    let n = 1 + rng.below(4);
    for _ in 0..n {
        let (name, idx) = secs[rng.below(secs.len())].clone();
        let (o, len) = s.map[&name][idx];
        if len == 0 {
            continue;
        }
        let rel = match rng.below(4) {
            0 => rng.below(len.min(64)),
            1 => rng.below(len.min(4096)),
            _ => rng.below(len),
        };
        let off = o + rel;
        let b = &mut s.data;
        match rng.below(8) {
            0 => b[off] = rng.next() as u8,
            1 => b[off] ^= 1 << rng.below(8),
            2 => b[off] = b[off].wrapping_add(1 + rng.below(3) as u8),
            3 => b[off] = 0xff,
            4 => {
                let v = match rng.below(3) {
                    0 => INTERESTING[rng.below(INTERESTING.len())],
                    1 => (len as u64).wrapping_sub(rng.below(16) as u64),
                    _ => rng.next(),
                };
                let width = [1, 2, 4, 8][rng.below(4)];
                for k in 0..width {
                    if rel + k < len {
                        b[off + k] = (v >> (8 * k)) as u8;
                    }
                }
            }
            5 => b[off] = 0,
            6 => b[off] |= 0x80, // a LEB128 byte that continues
            _ => {
                // Cut the section short.
                let keep = rng.below(len + 1);
                s.map.get_mut(&name).unwrap()[idx].1 = keep;
            }
        }
    }
}

/// Calls every accessor on `s`. Returns the number of unit headers that
/// parsed, so the caller can check mutants were not all rejected early.
fn walk_all(s: &Sects, skel: Option<&Skeleton>, max_dies: usize) -> usize {
    let mut good = 0;
    for sec in [".debug_info", ".debug_types"] {
        for u in walk_section(s, sec, max_dies, skel) {
            if u.header.is_ok() {
                good += 1;
            }
        }
    }
    let secs = s.sections();
    // Abbreviation tables at every offset a unit names, plus a few others.
    let _ = scan_table(secs.abbrev, 0);
    let _ = scan_table(secs.abbrev, secs.abbrev.len() / 2);
    let _ = find_linear(secs.abbrev, 0, 1 << 40);
    let mut slots = vec![0usize; 64];
    let _ = index_table(secs.abbrev, 0, &mut slots);
    let _ = index_table(secs.abbrev, 3, &mut slots[..0]);
    // Table headers, walked from contribution to contribution.
    let _ = str_offsets_header_at(secs.str_offsets, 0);
    let _ = addr_header_at(secs.addr, 0);
    for (sec, loc) in [(secs.rnglists, false), (secs.loclists, true)] {
        let mut off = 0usize;
        let mut steps = 0;
        while off < sec.len() {
            steps += 1;
            assert!(steps < STEP_CAP);
            let h = match list_table_header_at(sec, off) {
                Ok(h) => h,
                Err(_) => break,
            };
            let ctx = ListContext {
                format: ListFormat::V5,
                address_size: h.address_size,
                addr: secs.addr,
                addr_base: 8,
            };
            for i in 0..(h.offset_entry_count as u64).min(64) {
                if let Ok(o) = list_offset(sec, h.offset_size, h.base as u64, i) {
                    if loc {
                        let _ = collect_locs(sec, ctx, o, 0);
                    } else {
                        let _ = collect_ranges(sec, ctx, o, 0);
                    }
                }
            }
            let next = next_unit_offset(sec, off).unwrap();
            assert!(next > off);
            off = next;
        }
    }
    // v4 lists read from offset 0 in every format.
    for format in [ListFormat::V4, ListFormat::V5, ListFormat::GnuDwo] {
        let ctx = ListContext {
            format,
            address_size: 8,
            addr: secs.addr,
            addr_base: 0,
        };
        let _ = collect_ranges(secs.ranges, ctx, 0, 0);
        let _ = collect_locs(secs.loc, ctx, 0, 0);
    }
    good
}

fn run(name: &str, original: &Sects, skel: Option<&Skeleton>, iterations: usize, seed: u64) -> usize {
    let base = compact(original);
    let max_dies = if base.data.len() > 64 * 1024 { MAX_DIES_LARGE } else { MAX_DIES };
    assert!(walk_all(&base, skel, max_dies) > 0, "{name}: the unmutated input has no readable unit");
    let mut rng = Rng(seed);
    // The mutants are made one by one from the seed (the same ones as in a sequential
    // loop) and walked on 4 threads (the inputs themselves run in parallel).
    let make = |_: usize| {
        let mut m = Sects {
            data: base.data.clone(),
            map: base.map.clone(),
            is_dwo: base.is_dwo,
        };
        mutate(&mut rng, &mut m);
        m
    };
    let check = |it: usize, m: &Sects| {
        let start = Instant::now();
        let r = catch_unwind(AssertUnwindSafe(|| walk_all(m, skel, max_dies)));
        let took = start.elapsed();
        let save = |why: &str| {
            let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-dwarf-crash-{name}-{it}"));
            let _ = std::fs::write(&path, &m.data);
            panic!("{why} on {name}, iteration {it}; sections saved to {} (map {:?})", path.display(), m.map);
        };
        let n = match r {
            Ok(n) => n,
            Err(_) => save("panic"),
        };
        if took > TIME_LIMIT {
            save(&format!("took {took:?}"));
        }
        n
    };
    par_mutants(iterations, 4, make, check).into_iter().sum()
}

/// Checks `n` mutants on `threads` threads: `make(it)` makes mutant `it` in order (it
/// draws from the random generator, so the mutants are those of a sequential loop), and
/// `check` tests each; the results come back in order, and a panic is re-raised.
fn par_mutants<M: Send + Sync, R: Send>(n: usize, threads: usize, mut make: impl FnMut(usize) -> M, check: impl Fn(usize, &M) -> R + Sync) -> Vec<R> {
    const BATCH: usize = 64;
    let mut out = Vec::with_capacity(n);
    let mut it = 0;
    while it < n {
        let batch: Vec<(usize, M)> = (it..(it + BATCH).min(n)).map(|i| (i, make(i))).collect();
        it += batch.len();
        let per = batch.len().div_ceil(threads.max(1)).max(1);
        let check = &check;
        let parts: Vec<Vec<R>> = std::thread::scope(|s| {
            let hs: Vec<_> = batch.chunks(per).map(|c| s.spawn(move || c.iter().map(|(i, m)| check(*i, m)).collect::<Vec<R>>())).collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        });
        for p in parts {
            out.extend(p);
        }
    }
    out
}

/// Compiles `src` into `out` with `cc` and `flags`; false if that fails.
fn compile(cc: &str, flags: &[&str], src: &Path, dir: &Path, out: &str) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    Command::new(cc)
        .current_dir(dir)
        .args(flags)
        .arg("-gz=none")
        .arg(src)
        .arg("-o")
        .arg(dir.join(out))
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Builds the corpus: (name, sections, skeleton for .dwo files).
fn corpus() -> Vec<(String, Sects, Option<Skeleton>)> {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-dwarf-mutate");
    let mut v = Vec::new();
    let cfgs: [(&str, &str, &[&str]); 8] = [
        ("gcc", "prog.c", &["-gdwarf-4", "-O2"]),
        ("gcc", "prog.c", &["-gdwarf-5", "-O2"]),
        ("gcc", "prog.c", &["-gdwarf-5", "-gdwarf64", "-O1"]),
        ("clang", "prog.c", &["-gdwarf-5", "-O2"]),
        ("clang", "prog.c", &["-gdwarf-5", "-O2", "-gsplit-dwarf"]),
        ("gcc", "prog.c", &["-gdwarf-4", "-O2", "-gsplit-dwarf"]),
        ("g++", "prog.cc", &["-gdwarf-4", "-O0", "-fdebug-types-section"]),
        ("clang++", "prog.cc", &["-gdwarf-5", "-O2", "-fdebug-types-section"]),
    ];
    for (i, (cc, src, flags)) in cfgs.iter().enumerate() {
        let dir = root.join(format!("{i}"));
        if !compile(cc, flags, &data.join(src), &dir, "p") {
            eprintln!("{cc} {flags:?} failed or missing; skipping that input");
            continue;
        }
        let exe = Sects::load(&dir.join("p")).unwrap();
        let skel = Skeleton::from_file(&exe);
        v.push((format!("{cc}{flags:?}"), exe, None));
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "dwo") {
                let d = Sects::load(&p).unwrap();
                let sk = Skeleton {
                    bases: skel.bases.clone(),
                    addr: skel.addr.clone(),
                    ranges: skel.ranges.clone(),
                };
                v.push((format!("{cc}{flags:?}.dwo"), d, Some(sk)));
            }
        }
    }
    v
}

#[test]
fn mutate_compiled() {
    let c = corpus();
    if c.is_empty() {
        eprintln!("no compiler available; skipping");
        return;
    }
    // Large inputs (the C++ programs) cost far more per mutant.
    let large = c.iter().filter(|x| compact(&x.1).data.len() > 64 * 1024).count();
    let small = c.len() - large;
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for (i, (name, s, skel)) in c.iter().enumerate() {
            let total = &total;
            scope.spawn(move || {
                let per = if compact(s).data.len() > 64 * 1024 { 1500 } else { (56_000 / small.max(1)).max(1000) };
                let good = run(name, s, skel.as_ref(), per, 0x5eed_0000_0000_0001 + i as u64);
                eprintln!("{name}: {per} mutants, {good} unit headers read");
                assert!(good > per / 4, "{name}: only {good} unit headers read in {per} mutants");
                total.fetch_add(per, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    let total = total.into_inner();
    let _ = large;
    eprintln!("{total} mutants walked");
}

/// A small hand-made file using every form in one unit, so mutations hit
/// rarely emitted forms too.
fn handmade() -> Sects {
    use ldb_dwarf::consts::*;
    let forms: [u64; 30] = [
        DW_FORM_addr,
        DW_FORM_block2,
        DW_FORM_block4,
        DW_FORM_data2,
        DW_FORM_data4,
        DW_FORM_data8,
        DW_FORM_string,
        DW_FORM_block,
        DW_FORM_block1,
        DW_FORM_data1,
        DW_FORM_flag,
        DW_FORM_sdata,
        DW_FORM_strp,
        DW_FORM_udata,
        DW_FORM_ref_addr,
        DW_FORM_ref4,
        DW_FORM_ref_udata,
        DW_FORM_indirect,
        DW_FORM_sec_offset,
        DW_FORM_exprloc,
        DW_FORM_flag_present,
        DW_FORM_strx,
        DW_FORM_addrx,
        DW_FORM_data16,
        DW_FORM_line_strp,
        DW_FORM_ref_sig8,
        DW_FORM_implicit_const,
        DW_FORM_loclistx,
        DW_FORM_rnglistx,
        DW_FORM_strx3,
    ];
    let mut ab = Asm::new();
    ab.uleb(1).uleb(DW_TAG_compile_unit).u8(1);
    ab.uleb(DW_AT_str_offsets_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_addr_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_rnglists_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_loclists_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_low_pc).uleb(DW_FORM_addrx);
    ab.uleb(0).uleb(0);
    ab.uleb(2).uleb(DW_TAG_variable).u8(0);
    for (i, f) in forms.iter().enumerate() {
        let name = if *f == DW_FORM_loclistx {
            DW_AT_location
        } else if *f == DW_FORM_rnglistx {
            DW_AT_ranges
        } else {
            0x2000 + i as u64
        };
        ab.uleb(name).uleb(*f);
        if *f == DW_FORM_implicit_const {
            ab.sleb(-5);
        }
    }
    ab.uleb(0).uleb(0).uleb(0);
    let mut body = Asm::new();
    body.uleb(1).u32(8).u32(8).u32(12).u32(12).uleb(0);
    body.uleb(2);
    for f in forms {
        match f {
            DW_FORM_addr => body.u64(0x1000),
            DW_FORM_block2 => body.u16(1).u8(7),
            DW_FORM_block4 => body.u32(1).u8(7),
            DW_FORM_data2 => body.u16(2),
            DW_FORM_data4 | DW_FORM_ref4 | DW_FORM_sec_offset | DW_FORM_line_strp => body.u32(4),
            DW_FORM_ref_addr | DW_FORM_strp => body.u32(0),
            DW_FORM_data8 | DW_FORM_ref_sig8 => body.u64(8),
            DW_FORM_string => body.cstr("s"),
            DW_FORM_block | DW_FORM_exprloc => body.uleb(2).bytes(&[0x91, 0x7f]),
            DW_FORM_block1 => body.u8(1).u8(7),
            DW_FORM_data1 | DW_FORM_flag => body.u8(1),
            DW_FORM_sdata => body.sleb(-3),
            DW_FORM_udata | DW_FORM_ref_udata | DW_FORM_strx | DW_FORM_addrx => body.uleb(1),
            DW_FORM_loclistx | DW_FORM_rnglistx => body.uleb(0),
            DW_FORM_indirect => body.uleb(DW_FORM_data1).u8(9),
            DW_FORM_data16 => body.bytes(&[3; 16]),
            DW_FORM_strx3 => body.u24(1),
            _ => &mut body,
        };
    }
    body.u8(0);
    let mut info = Asm::new();
    info.u32(0).u16(5).u8(DW_UT_compile).u8(8).u32(0).bytes(&body.0);
    let n = info.len() as u32 - 4;
    info.patch32(0, n);
    let mut st = Asm::new();
    st.cstr("a").cstr("bb");
    let mut so = Asm::new();
    so.u32(12).u16(5).u16(0).u32(0).u32(2);
    let mut ad = Asm::new();
    ad.u32(20).u16(5).u8(8).u8(0).u64(0x1000).u64(0x2000);
    let mut rl = Asm::new();
    rl.u32(0).u16(5).u8(8).u8(0).u32(1).u32(4);
    rl.u8(1).uleb(0).u8(4).uleb(0).uleb(4).u8(2).uleb(0).uleb(1).u8(3).uleb(1).uleb(2).u8(5).u64(9).u8(6).u64(1).u64(2).u8(7).u64(3).uleb(1).u8(0);
    let n = rl.len() as u32 - 4;
    rl.patch32(0, n);
    let mut ll = Asm::new();
    ll.u32(0).u16(5).u8(8).u8(0).u32(1).u32(4);
    ll.u8(1).uleb(0).u8(4).uleb(0).uleb(4).uleb(1).u8(0x50).u8(5).uleb(0).u8(9).uleb(1).uleb(2).u8(8).u64(1).uleb(2).uleb(0).u8(0);
    let n = ll.len() as u32 - 4;
    ll.patch32(0, n);
    let mut data = Vec::new();
    let mut map = std::collections::HashMap::new();
    for (name, bytes) in [
        (".debug_info", info.0),
        (".debug_abbrev", ab.0),
        (".debug_str", st.0.clone()),
        (".debug_line_str", st.0),
        (".debug_str_offsets", so.0),
        (".debug_addr", ad.0),
        (".debug_rnglists", rl.0),
        (".debug_loclists", ll.0),
    ] {
        map.insert(name.to_string(), vec![(data.len(), bytes.len())]);
        data.extend(bytes);
    }
    Sects {
        data,
        map,
        is_dwo: false,
    }
}

#[test]
fn mutate_handmade() {
    let s = handmade();
    // The unmutated file decodes completely.
    let units = walk_section(&s, ".debug_info", usize::MAX, None);
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].error, None, "{:?}", units[0]);
    assert_eq!(units[0].dies.len(), 3);
    assert_eq!(units[0].dies[1].attrs.len(), 30);
    let good = run("handmade", &s, None, 40_000, 0xdead_beef_0bad_f00d);
    assert!(good > 10_000, "only {good} unit headers read");
}
