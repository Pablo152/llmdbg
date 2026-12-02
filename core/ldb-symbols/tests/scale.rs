//! Scale measurement on large real binaries, and a llvm-symbolizer check of
//! inlined-call chains at sampled addresses of them.
//!
//! Runs only when `LDB_SYMBOLS_SCALE` names binaries (colon-separated):
//!
//! ```sh
//! LDB_SYMBOLS_SCALE=/path/vmlinux cargo test --release -p ldb-symbols --test scale -- --nocapture
//! ```
//!
//! For each binary: (1) the pure scan of every unit, single-threaded, with
//! records only counted (core throughput); (2) the same with N threads
//! (`LDB_SYMBOLS_THREADS`, default all CPUs) taking units from a shared
//! counter, each encoding its records into per-kind byte tables, as the
//! shell will; (3) sorting and the name table; (4) lookups. Peak RSS is
//! read from /proc (VmHWM, reset between phases through clear_refs). With
//! `LDB_SYMBOLS_SYMBOLIZE=n`, n sampled addresses are also compared with
//! `llvm-symbolizer --inlines`.

mod common;

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use common::*;
use ldb_dwarf::unit::next_unit_offset;
use ldb_symbols::codec::*;
use ldb_symbols::lookup::*;
use ldb_symbols::*;

fn rss_peak_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("VmHWM:") {
            let kb: f64 = v.trim().trim_end_matches("kB").trim().parse().unwrap();
            return kb / 1024.0;
        }
    }
    0.0
}

fn rss_now_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("VmRSS:") {
            let kb: f64 = v.trim().trim_end_matches("kB").trim().parse().unwrap();
            return kb / 1024.0;
        }
    }
    0.0
}

fn reset_peak() {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
}

/// Unit offsets of a section.
fn unit_offsets(sec: &[u8]) -> Vec<usize> {
    let mut v = Vec::new();
    let mut off = 0;
    while off < sec.len() {
        v.push(off);
        match next_unit_offset(sec, off) {
            Ok(n) if n > off => off = n,
            _ => break,
        }
    }
    v
}

/// Per-thread output: encoded records by kind.
#[derive(Default)]
struct Out {
    tables: [Vec<u8>; 10],
    counts: [u64; 10],
    stats: Stats,
    errors: Vec<(u64, Error)>,
}

fn encode_into(out: &mut Out, r: Record) {
    let k = codec::record_kind(r) as usize;
    let size = record_size(k as u8);
    let t = &mut out.tables[k];
    let at = t.len();
    t.resize(at + size, 0);
    encode(r, &mut t[at..]).unwrap();
    out.counts[k] += 1;
}

#[test]
fn scale() {
    let Ok(paths) = std::env::var("LDB_SYMBOLS_SCALE") else {
        eprintln!("skipping: set LDB_SYMBOLS_SCALE=/path/to/binary");
        return;
    };
    for p in paths.split(':').filter(|p| !p.is_empty()) {
        run(p);
    }
}

fn run(path: &str) {
    let threads: usize = std::env::var("LDB_SYMBOLS_THREADS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1));
    eprintln!("== {path}");
    let t0 = Instant::now();
    let bin = Bin::load(std::path::Path::new(path)).unwrap();
    let file_mb = bin.data.len() as f64 / 1e6;
    let info = bin.sec(".debug_info");
    let types = bin.sec(".debug_types");
    let info_mb = (info.len() + types.len()) as f64 / 1e6;
    eprintln!(
        "file {:.0} MB read in {:.1} s; .debug_info {:.1} MB, .debug_types {:.1} MB, .debug_abbrev {:.1} MB; RSS now {:.0} MB",
        file_mb,
        t0.elapsed().as_secs_f64(),
        info.len() as f64 / 1e6,
        types.len() as f64 / 1e6,
        bin.sec(".debug_abbrev").len() as f64 / 1e6,
        rss_now_mb()
    );
    let base_rss = rss_now_mb();

    // (1) single-threaded, records counted only.
    reset_peak();
    let t1 = Instant::now();
    let mut stats = Stats::default();
    let mut errors = Vec::new();
    let mut kinds = [0u64; 10];
    let mut sink = |r: Record| kinds[codec::record_kind(r) as usize] += 1;
    scan_all(&bin, &mut stats, &mut errors, &mut sink);
    let s1 = t1.elapsed().as_secs_f64();
    eprintln!(
        "1 thread, count only: {:.2} s, {} units ({} failed), {} DIEs, {} records; {:.2} M DIEs/s, {:.1} MB/s of debug info; peak RSS above file {:.0} MB",
        s1,
        stats.units,
        stats.unit_errors,
        stats.dies,
        stats.records,
        stats.dies as f64 / s1 / 1e6,
        info_mb / s1,
        rss_peak_mb() - base_rss
    );
    eprintln!(
        "   records by kind: unit {} unit-range {} entity {} inline {} code-range {} type-sig {}",
        kinds[1], kinds[2], kinds[3], kinds[4], kinds[5], kinds[6]
    );
    for (off, e) in errors.iter().take(5) {
        eprintln!("   unit error at {off:#x}: {e:?}");
    }

    // (1b) The lower layer alone: every DIE decoded with ldb-dwarf's
    // `die_at` + `attrs_end` (what any walk costs), no records.
    let tw = Instant::now();
    let (walked, spec_s) = raw_walk(&bin, info);
    let sw = tw.elapsed().as_secs_f64();
    eprintln!(
        "ldb-dwarf walk only (die_at + attrs_end on every DIE), 1 thread: {:.2} s, {} DIEs, {:.2} M DIEs/s, {:.1} MB/s",
        sw,
        walked,
        walked as f64 / sw / 1e6,
        info.len() as f64 / 1e6 / sw
    );
    eprintln!(
        "   of which re-reading each DIE's attribute specifications (abbrev::specs_end, measured separately): {:.2} s",
        spec_s
    );

    // (2) N threads, each encoding records into per-kind tables.
    reset_peak();
    let t2 = Instant::now();
    let mut work: Vec<(bool, usize)> = unit_offsets(info).into_iter().map(|o| (false, o)).collect();
    work.extend(unit_offsets(types).into_iter().map(|o| (true, o)));
    let next = AtomicUsize::new(0);
    let outs: Mutex<Vec<Out>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut out = Out::default();
                let mut scratch = Scratch::new();
                let secs = bin.sections();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= work.len() {
                        break;
                    }
                    let (in_types, off) = work[i];
                    let sec = if in_types { types } else { info };
                    let mut st = Stats::default();
                    let mut buf: Vec<Record> = Vec::new();
                    let (_, r) = scan_unit(secs, sec, in_types, off, &mut scratch, &mut st, &mut |r| buf.push(r));
                    for r in buf {
                        encode_into(&mut out, r);
                    }
                    if let Err(e) = r {
                        out.errors.push((off as u64, e));
                    }
                    out.stats.dies += st.dies;
                    out.stats.records += st.records;
                }
                outs.lock().unwrap().push(out);
            });
        }
    });
    let s2 = t2.elapsed().as_secs_f64();
    let outs = outs.into_inner().unwrap();
    let dies: u64 = outs.iter().map(|o| o.stats.dies).sum();
    let bytes: usize = outs.iter().map(|o| o.tables.iter().map(|t| t.len()).sum::<usize>()).sum();
    eprintln!(
        "{threads} threads, encoding: {:.2} s ({:.1}x), {:.2} M DIEs/s, {:.0} MB/s; encoded records {:.0} MB; peak RSS above file {:.0} MB",
        s2,
        s1 / s2,
        dies as f64 / s2 / 1e6,
        info_mb / s2,
        bytes as f64 / 1e6,
        rss_peak_mb() - base_rss
    );

    // (3) Merge, sort, name table (the shell's job; single-threaded here).
    reset_peak();
    let t3 = Instant::now();
    let mut ix = Index::default();
    for o in &outs {
        decode_all(&o.tables[KIND_UNIT as usize], UNIT_SIZE, |r| if let Record::Unit(x) = r { ix.units.push(x) });
        decode_all(&o.tables[KIND_UNIT_RANGE as usize], UNIT_RANGE_SIZE, |r| if let Record::UnitRange(x) = r { ix.unit_ranges.push(x) });
        decode_all(&o.tables[KIND_ENTITY as usize], ENTITY_SIZE, |r| if let Record::Entity(x) = r { ix.entities.push(x) });
        decode_all(&o.tables[KIND_INLINE as usize], INLINE_SIZE, |r| if let Record::Inline(x) = r { ix.inlines.push(x) });
        decode_all(&o.tables[KIND_CODE_RANGE as usize], CODE_RANGE_SIZE, |r| if let Record::CodeRange(x) = r { ix.code.push(x) });
        decode_all(&o.tables[KIND_TYPE_SIG as usize], TYPE_SIG_SIZE, |r| if let Record::TypeSig(x) = r { ix.sigs.push(x) });
    }
    drop(outs);
    let ar = bin.sec(".debug_aranges");
    let mut c = ldb_symbols::aranges::arange_start();
    while let Ok(Some((r, n))) = ldb_symbols::aranges::next_arange(ar, c) {
        ix.unit_ranges.push(r);
        c = n;
    }
    index_symbols(&bin, &mut ix);
    let tl = Instant::now();
    index_lines(&bin, &mut ix);
    let lines_s = tl.elapsed().as_secs_f64();
    sort_and_encode(&bin, &mut ix);
    let s3 = t3.elapsed().as_secs_f64();
    let table_mb = [
        &ix.t_code_addr,
        &ix.t_code_die,
        &ix.t_entities,
        &ix.t_inlines,
        &ix.t_unit_ranges,
        &ix.t_seqs,
        &ix.t_syms,
        &ix.t_names,
        &ix.t_sigs,
    ]
    .iter()
    .map(|t| t.len())
    .sum::<usize>() as f64
        / 1e6;
    eprintln!(
        "merge + lines ({lines_s:.1} s, {} sequences) + sort + names: {:.1} s; tables {:.0} MB ({} entities, {} inlines, {} code ranges, {} unit ranges, {} names, {} ELF symbols); peak RSS above file {:.0} MB",
        ix.seqs.len(),
        s3,
        table_mb,
        ix.entities.len(),
        ix.inlines.len(),
        ix.code.len(),
        ix.unit_ranges.len(),
        ix.names.len(),
        ix.syms.len(),
        rss_peak_mb() - base_rss
    );

    // (4) Lookups.
    let mut rng = Rng(0x5eed);
    let funcs: Vec<CodeRange> = ix.code.iter().filter(|c| c.depth == 0 && c.low > 0).copied().collect();
    let n = 200_000;
    let addrs: Vec<u64> = (0..n)
        .map(|_| {
            let f = funcs[rng.below(funcs.len() as u64) as usize];
            f.low + rng.below(f.high - f.low)
        })
        .collect();
    let t4 = Instant::now();
    let mut frames = 0usize;
    let mut found = 0usize;
    let mut out = [ix.code[0]; 64];
    for a in &addrs {
        let k = inline_chain(&ix.t_code_addr, *a, 1 << 20, &mut out).unwrap();
        frames += k;
        if k > 0 && out[k - 1].depth == 0 {
            found += 1;
        }
    }
    let s4 = t4.elapsed().as_secs_f64();
    let t5 = Instant::now();
    let mut hits = 0usize;
    for e in ix.entities.iter().take(n) {
        let name = ix.display_name(&bin, *e);
        let (lo, hi) = lookup_name(&ix.t_names, name.as_bytes()).unwrap();
        hits += hi - lo;
    }
    let s5 = t5.elapsed().as_secs_f64();
    eprintln!(
        "lookups: inline_chain {:.2} us each ({found}/{n} found a function, {:.2} frames avg); name lookup {:.2} us each ({hits} hits)",
        s4 / n as f64 * 1e6,
        frames as f64 / n as f64,
        s5 / n.min(ix.entities.len()) as f64 * 1e6
    );

    if let Ok(k) = std::env::var("LDB_SYMBOLS_SYMBOLIZE") {
        let k: usize = k.parse().unwrap_or(2000);
        symbolize_check(path, &bin, &ix, &addrs[..k.min(addrs.len())]);
    }
    eprintln!("total {:.1} s; process peak RSS {:.0} MB", t0.elapsed().as_secs_f64(), rss_peak_mb());
}

/// Decodes every DIE of every unit of `info` with ldb-dwarf only.
/// Returns the DIE count and the time spent re-parsing each DIE's
/// specifications on their own (`specs_end`, the part an attribute walk
/// repeats from `.debug_abbrev` for every DIE).
fn raw_walk(bin: &Bin, info: &[u8]) -> (u64, f64) {
    use ldb_dwarf::abbrev::{index_table, scan_table};
    let secs = bin.sections();
    let mut slots = Vec::new();
    let mut n = 0u64;
    let mut specs: Vec<usize> = Vec::new();
    for off in unit_offsets(info) {
        let Ok(h) = ldb_dwarf::unit::unit_header_at(info, off) else { continue };
        let ab = h.abbrev_offset as usize;
        let Ok(t) = scan_table(secs.abbrev, ab) else { continue };
        slots.clear();
        slots.resize((t.max_code as usize + 1).min(1 << 16), 0);
        let Ok(complete) = index_table(secs.abbrev, ab, &mut slots) else { continue };
        let Ok(unit) = ldb_dwarf::Unit::new(info, h, ldb_dwarf::Abbrevs::indexed(secs.abbrev, ab, &slots, complete)) else { continue };
        let mut pos = h.entries_off;
        while pos < h.end {
            let Ok(d) = unit.die_at(pos) else { break };
            let Ok(next) = unit.attrs_end(d) else { break };
            if !d.is_null() {
                specs.push(d.specs_off);
            }
            n += 1;
            pos = next;
        }
    }
    let t = Instant::now();
    let mut sum = 0usize;
    for s in &specs {
        sum = sum.wrapping_add(ldb_dwarf::abbrev::specs_end(secs.abbrev, *s).unwrap_or(0));
    }
    std::hint::black_box(sum);
    (n, t.elapsed().as_secs_f64())
}

fn decode_all(t: &[u8], size: usize, mut f: impl FnMut(Record)) {
    for i in 0..t.len() / size {
        f(decode(&t[i * size..(i + 1) * size]).unwrap());
    }
}

/// Compares inlined-call chains (linkage names and lines) at `addrs` with
/// llvm-symbolizer, reporting mismatches (first few printed) and counts.
fn symbolize_check(path: &str, bin: &Bin, ix: &Index, addrs: &[u64]) {
    let t = Instant::now();
    let mut child = Command::new("llvm-symbolizer")
        .arg(format!("--obj={path}"))
        .args(["--inlines", "--functions=linkage", "--no-demangle"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Feed stdin from a thread: the output can exceed the pipe buffer.
    let mut si = child.stdin.take().unwrap();
    let input: String = addrs.iter().map(|a| format!("{a:#x}\n")).collect();
    let feeder = std::thread::spawn(move || si.write_all(input.as_bytes()).unwrap());
    let o = child.wait_with_output().unwrap();
    feeder.join().unwrap();
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let theirs: Vec<Vec<(String, u64)>> = text
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .map(|b| {
            let lines: Vec<&str> = b.lines().collect();
            lines
                .chunks(2)
                .map(|p| (p[0].to_string(), p.get(1).and_then(|l| l.rsplit(':').nth(1)).and_then(|x| x.parse().ok()).unwrap_or(0)))
                .collect()
        })
        .collect();
    assert_eq!(theirs.len(), addrs.len());
    let mut same_names = 0;
    let mut outer_symtab = 0;
    let mut folded = 0;
    let mut same_lines = 0;
    let mut frames = 0;
    let mut shown = 0;
    let ns = bin.name_sections();
    for (a, th) in addrs.iter().zip(&theirs) {
        let ours = frames_at(ix, bin, *a);
        frames += ours.len();
        let on: Vec<&String> = ours.iter().map(|f| &f.0).collect();
        let tn: Vec<&String> = th.iter().map(|f| &f.0).collect();
        let ol: Vec<u64> = ours.iter().map(|f| f.1).collect();
        let tl: Vec<u64> = th.iter().map(|f| f.1).collect();
        if ol == tl {
            same_lines += 1;
        }
        if on == tn {
            same_names += 1;
            continue;
        }
        // llvm-symbolizer names the outermost frame from the ELF symbol table
        // (`f.isra.0`, `f.cold`, a local label) where that differs.
        let k = on.len();
        if k > 0 && k == tn.len() && on[..k - 1] == tn[..k - 1] {
            let sym = symbol_for_address(&ix.t_syms, *a, 1 << 16)
                .unwrap()
                .map(|s| String::from_utf8_lossy(name_bytes(ns, s.name).unwrap()).into_owned());
            if tn[k - 1].starts_with(&format!("{}.", on[k - 1])) || tn[k - 1].starts_with(".L") || sym.as_deref() == Some(tn[k - 1].as_str()) {
                outer_symtab += 1;
                continue;
            }
        }
        // Identical code folding: several functions' ranges contain `a`.
        let containing = ix.code.iter().filter(|c| c.depth == 0 && c.low <= *a && *a < c.high).count();
        if containing > 1 {
            folded += 1;
            continue;
        }
        if shown < 10 {
            shown += 1;
            eprintln!("   names differ at {a:#x}: ours {on:?} theirs {tn:?}");
        }
    }
    eprintln!(
        "   name chains: {same_names} equal, {outer_symtab} equal but for llvm-symbolizer's symbol-table name of the outermost frame, {folded} at folded (shared) code, {} other",
        addrs.len() - same_names - outer_symtab - folded
    );
    eprintln!(
        "llvm-symbolizer ({:.0} s): {}/{} addresses with equal line chains; {} frames",
        t.elapsed().as_secs_f64(),
        same_lines,
        addrs.len(),
        frames
    );
}

fn frames_at(ix: &Index, bin: &Bin, addr: u64) -> Vec<(String, u64)> {
    let mut out = [ix.code[0]; 64];
    let n = inline_chain(&ix.t_code_addr, addr, 1 << 20, &mut out).unwrap();
    if n == 0 {
        return Vec::new();
    }
    let u = ix.units.iter().find(|u| u.offset == out[n - 1].unit).unwrap();
    let mut line = match line_seq_in_program(&ix.t_seqs, addr, u.stmt_list, 1 << 20).unwrap() {
        Some(seq) => {
            let p = ldb_line::LineProgram::parse(bin.sec(".debug_line"), seq.program as usize, bin.sec(".debug_line_str"), bin.sec(".debug_str")).unwrap();
            ldb_symbols::lines::row_in_seq(p, seq.start, addr).unwrap().map(|r| r.line).unwrap_or(0)
        }
        None => 0,
    };
    let mut frames = Vec::new();
    for c in &out[..n] {
        if c.owner == OWNER_INLINE {
            let inl = ix.inline(c.die).unwrap();
            let name = match ix.entity(inl.origin) {
                Some(o) => ix.symbolizer_name(bin, o),
                None => "?".to_string(),
            };
            frames.push((name, line));
            line = inl.call_line;
        } else {
            let e = ix.entity(c.die).unwrap();
            frames.push((ix.symbolizer_name(bin, e), line));
        }
    }
    frames
}
