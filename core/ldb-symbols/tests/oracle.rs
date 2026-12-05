//! Differential test against llvm-dwarfdump, llvm-symbolizer, nm and c++filt
//! on C and C++ programs compiled with gcc and clang in several debug-info
//! configurations (DWARF 4 and 5, -O0 and -O2, type units, split DWARF).
//!
//! Compared, per binary:
//! - every subprogram and inlined subroutine with code: its address ranges
//!   (llvm-dwarfdump, which resolves high_pc and range lists itself);
//! - variables with a `DW_OP_addr` location: the address;
//! - functions: the name at their low address (nm);
//! - ELF symbol records against `nm -S --defined-only`;
//! - inlined-call chains (names and lines) at sampled addresses
//!   (`llvm-symbolizer --inlines`);
//! - qualified-name lookups of every C++ function with a linkage name
//!   against its demangled name (c++filt), and fixed name queries;
//! - type unit counts (llvm-dwarfdump), unit coverage, skeleton units.
//!
//! Skips (with a message) when a tool or compiler is missing.

#![allow(clippy::type_complexity)]

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{build_index, Bin, Index};
use ldb_line::LineProgram;
use ldb_symbols::lookup::*;
use ldb_symbols::*;

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

fn out_dir() -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ldb-symbols-oracle");
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Config {
    label: &'static str,
    cc: &'static str,
    flags: &'static [&'static str],
    srcs: &'static [&'static str],
    cxx: bool,
    split: bool,
    type_units: bool,
}

const CONFIGS: &[Config] = &[
    Config { label: "gcc-c-O0-v4", cc: "gcc", flags: &["-O0", "-gdwarf-4"], srcs: &["a.c", "b.c"], cxx: false, split: false, type_units: false },
    Config { label: "gcc-c-O2-v5", cc: "gcc", flags: &["-O2", "-gdwarf-5"], srcs: &["a.c", "b.c"], cxx: false, split: false, type_units: false },
    Config { label: "clang-c-O2-v4", cc: "clang", flags: &["-O2", "-gdwarf-4"], srcs: &["a.c", "b.c"], cxx: false, split: false, type_units: false },
    Config { label: "clang-c-O2-v5", cc: "clang", flags: &["-O2", "-gdwarf-5"], srcs: &["a.c", "b.c"], cxx: false, split: false, type_units: false },
    Config { label: "gxx-O0-v5", cc: "g++", flags: &["-O0", "-gdwarf-5"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: false },
    Config { label: "gxx-O2-v4", cc: "g++", flags: &["-O2", "-gdwarf-4"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: false },
    Config { label: "gxx-O2-v5", cc: "g++", flags: &["-O2", "-gdwarf-5"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: false },
    Config { label: "gxx-O2-v4-types", cc: "g++", flags: &["-O2", "-gdwarf-4", "-fdebug-types-section"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: true },
    Config { label: "clangxx-O2-v5", cc: "clang++", flags: &["-O2", "-gdwarf-5"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: false },
    Config { label: "clangxx-O2-v4", cc: "clang++", flags: &["-O2", "-gdwarf-4"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: false },
    Config { label: "clangxx-O2-v5-types", cc: "clang++", flags: &["-O2", "-gdwarf-5", "-fdebug-types-section"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: true },
    Config { label: "clangxx-O2-v4-types", cc: "clang++", flags: &["-O2", "-gdwarf-4", "-fdebug-types-section"], srcs: &["prog.cc", "prog2.cc"], cxx: true, split: false, type_units: true },
    Config { label: "gcc-c-O2-v5-split", cc: "gcc", flags: &["-O2", "-gdwarf-5", "-gsplit-dwarf"], srcs: &["a.c", "b.c"], cxx: false, split: true, type_units: false },
    Config { label: "clang-c-O2-v5-split", cc: "clang", flags: &["-O2", "-gdwarf-5", "-gsplit-dwarf"], srcs: &["a.c", "b.c"], cxx: false, split: true, type_units: false },
    Config { label: "gcc-c-O2-v4-split", cc: "gcc", flags: &["-O2", "-gdwarf-4", "-gsplit-dwarf"], srcs: &["a.c", "b.c"], cxx: false, split: true, type_units: false },
];

fn compile(c: &Config) -> Option<PathBuf> {
    let dir = out_dir().join(c.label);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("bin");
    let mut cmd = Command::new(c.cc);
    cmd.current_dir(&dir).args(c.flags).arg("-o").arg(&out);
    for s in c.srcs {
        cmd.arg(data(s));
    }
    let o = cmd.output().ok()?;
    if !o.status.success() {
        eprintln!("{}: compile failed: {}", c.label, String::from_utf8_lossy(&o.stderr));
        return None;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// llvm-dwarfdump

#[derive(Default, Debug)]
struct Dump {
    /// subprogram / inlined_subroutine DIE -> its non-empty ranges.
    code: BTreeMap<u64, Vec<(u64, u64)>>,
    /// variable DIE -> address, for `DW_OP_addr` locations.
    var_addr: BTreeMap<u64, u64>,
    type_units: usize,
}

fn hex(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

fn dwarfdump(bin: &Path) -> Dump {
    let o = Command::new("llvm-dwarfdump").arg("--debug-info").arg(bin).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    let mut d = Dump::default();
    let mut die = 0u64;
    let mut tag = String::new();
    let mut low: Option<u64> = None;
    let mut high: Option<u64> = None;
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    let mut in_ranges = false;
    let flush = |die: u64, tag: &str, low: Option<u64>, high: Option<u64>, ranges: &mut Vec<(u64, u64)>, d: &mut Dump| {
        if tag == "DW_TAG_subprogram" || tag == "DW_TAG_inlined_subroutine" {
            let mut v: Vec<(u64, u64)> = Vec::new();
            if let (Some(l), Some(h)) = (low, high) {
                if l < h {
                    v.push((l, h));
                }
            } else {
                v.extend(ranges.iter().copied().filter(|(a, b)| a < b));
            }
            if !v.is_empty() {
                v.sort();
                d.code.insert(die, v);
            }
        }
        ranges.clear();
    };
    for line in text.lines() {
        let t = line.trim();
        if t.contains("Type Unit:") || t.contains("unit_type = DW_UT_type") {
            d.type_units += 1;
        }
        if let Some((off, rest)) = t.split_once(':') {
            if off.starts_with("0x") && (rest.trim().starts_with("DW_TAG_") || rest.trim() == "NULL") {
                flush(die, &tag, low, high, &mut ranges, &mut d);
                die = hex(off).unwrap();
                tag = rest.trim().to_string();
                low = None;
                high = None;
                in_ranges = false;
                continue;
            }
        }
        if let Some(v) = t.strip_prefix("DW_AT_low_pc") {
            low = hex(v.trim().trim_start_matches('(').trim_end_matches(')'));
            in_ranges = false;
        } else if let Some(v) = t.strip_prefix("DW_AT_high_pc") {
            high = hex(v.trim().trim_start_matches('(').trim_end_matches(')'));
            in_ranges = false;
        } else if t.starts_with("DW_AT_ranges") {
            in_ranges = true;
        } else if in_ranges && t.starts_with("[0x") {
            let inner = t.trim_start_matches('[').trim_end_matches(')').trim_end_matches(')');
            if let Some((a, b)) = inner.split_once(',') {
                ranges.push((hex(a).unwrap(), hex(b).unwrap()));
            }
        } else if let Some(v) = t.strip_prefix("DW_AT_location") {
            in_ranges = false;
            let v = v.trim().trim_start_matches('(').trim_end_matches(')');
            if tag == "DW_TAG_variable" {
                if let Some(a) = v.strip_prefix("DW_OP_addr ") {
                    if !a.contains(',') {
                        d.var_addr.insert(die, hex(a).unwrap());
                    }
                }
            }
        } else if t.starts_with("DW_AT_") {
            in_ranges = false;
        }
    }
    flush(die, &tag, low, high, &mut ranges, &mut d);
    d
}

/// DIEs of the indexed tags whose `DW_AT_name` is `q` (in `.debug_info`
/// and `.debug_types`; `--name` searches both).
fn dwarfdump_name(bin: &Path, q: &str) -> BTreeSet<u64> {
    let o = Command::new("llvm-dwarfdump").arg("--debug-info").arg(format!("--name={q}")).arg(bin).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    let tags = [
        "DW_TAG_subprogram", "DW_TAG_variable", "DW_TAG_structure_type", "DW_TAG_class_type", "DW_TAG_union_type",
        "DW_TAG_enumeration_type", "DW_TAG_typedef", "DW_TAG_base_type", "DW_TAG_namespace",
    ];
    let mut set = BTreeSet::new();
    let mut cur: Option<u64> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some((off, rest)) = t.split_once(':') {
            if off.starts_with("0x") && rest.trim().starts_with("DW_TAG_") {
                cur = if tags.contains(&rest.trim()) { hex(off) } else { None };
                continue;
            }
        }
        if let (Some(d), Some(v)) = (cur, t.strip_prefix("DW_AT_name")) {
            if v.trim() == format!("(\"{q}\")") {
                set.insert(d);
            }
        }
    }
    set
}

fn count_type_units(bin: &Path) -> usize {
    let o = Command::new("llvm-dwarfdump").arg("--debug-info").arg("--debug-types").arg(bin).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    text.lines().filter(|l| l.contains("unit_type = DW_UT_type") || (l.contains("Type Unit:") && !l.contains("unit_type"))).count()
}

// ---------------------------------------------------------------------------
// nm, c++filt, llvm-symbolizer

/// address -> names, and (name, address, size) of defined symbols.
fn nm(bin: &Path) -> (HashMap<u64, BTreeSet<String>>, BTreeSet<(String, u64)>) {
    let o = Command::new("nm").args(["-S", "--defined-only"]).arg(bin).output().unwrap();
    let mut by_addr: HashMap<u64, BTreeSet<String>> = HashMap::new();
    let mut set = BTreeSet::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (addr, name) = match f.len() {
            4 => (hex(f[0]).unwrap(), f[3]),
            3 => (hex(f[0]).unwrap(), f[2]),
            _ => continue,
        };
        by_addr.entry(addr).or_default().insert(name.to_string());
        set.insert((name.to_string(), addr));
    }
    (by_addr, set)
}

fn demangle(names: &[String]) -> Vec<String> {
    let mut child = Command::new("c++filt").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    // Feed stdin from a thread: the output can exceed the pipe buffer.
    let mut si = child.stdin.take().unwrap();
    let input: String = names.iter().map(|n| format!("{n}\n")).collect();
    let feeder = std::thread::spawn(move || si.write_all(input.as_bytes()).unwrap());
    let o = child.wait_with_output().unwrap();
    feeder.join().unwrap();
    String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect()
}

/// The qualified name of a demangled function signature: parameters and
/// return type removed. `None` for names this test does not handle.
fn qualified_of(sig: &str) -> Option<String> {
    if sig.contains("operator") || sig.contains("lambda") || sig.contains('{') || sig.contains("[abi:") {
        return None;
    }
    // Cut at the '(' that opens the parameter list: the first at depth 0
    // after skipping "(anonymous namespace)".
    let b = sig.as_bytes();
    let mut depth = 0i32;
    let mut cut = None;
    let mut i = 0;
    while i < b.len() {
        if sig[i..].starts_with("(anonymous namespace)") {
            i += "(anonymous namespace)".len();
            continue;
        }
        match b[i] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b'(' if depth == 0 => {
                cut = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let head = &sig[..cut?];
    // Drop a return type: the text before the last space at depth 0.
    let hb = head.as_bytes();
    let mut depth = 0i32;
    let mut start = 0;
    let mut j = 0;
    while j < hb.len() {
        if head[j..].starts_with("(anonymous namespace)") {
            j += "(anonymous namespace)".len();
            continue;
        }
        match hb[j] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b' ' if depth == 0 => start = j + 1,
            _ => {}
        }
        j += 1;
    }
    Some(head[start..].to_string())
}

/// For each address: the frames (name, line) innermost first.
fn symbolize(bin: &Path, addrs: &[u64]) -> Vec<Vec<(String, u64)>> {
    let mut child = Command::new("llvm-symbolizer")
        .arg(format!("--obj={}", bin.display()))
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
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.is_empty() {
            continue;
        }
        let mut frames = Vec::new();
        for pair in lines.chunks(2) {
            let line = pair.get(1).and_then(|l| l.rsplit(':').nth(1)).and_then(|x| x.parse().ok()).unwrap_or(0);
            frames.push((pair[0].to_string(), line));
        }
        out.push(frames);
    }
    out
}

// ---------------------------------------------------------------------------
// Our side

fn our_code(ix: &Index) -> BTreeMap<u64, Vec<(u64, u64)>> {
    let mut m: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
    for c in &ix.code {
        m.entry(c.die).or_default().push((c.low, c.high));
    }
    for v in m.values_mut() {
        v.sort();
    }
    m
}

/// Our frames at `addr`: (name, line) innermost first.
fn our_frames(ix: &Index, bin: &Bin, addr: u64) -> Vec<(String, u64)> {
    let mut out = [ix.code.first().copied().unwrap(); 64];
    let n = inline_chain(&ix.t_code_addr, addr, 100_000, &mut out).unwrap();
    let mut frames = Vec::new();
    if n == 0 {
        return frames;
    }
    let mut line = line_at(ix, bin, addr, out[n - 1].unit);
    for c in &out[..n] {
        if c.owner == OWNER_INLINE {
            let inl = ix.inline(c.die).unwrap();
            let origin = ix.entity(inl.origin).unwrap();
            frames.push((ix.symbolizer_name(bin, origin), line));
            line = inl.call_line;
        } else {
            let e = ix.entity(c.die).unwrap();
            let mut name = ix.symbolizer_name(bin, e);
            // Like llvm-symbolizer: a function without a linkage name in
            // DWARF takes the mangled ELF symbol at its address.
            if let Some(s) = symbol_for_address(&ix.t_syms, c.low, 64).unwrap() {
                let sn = String::from_utf8_lossy(name_bytes(bin.name_sections(), s.name).unwrap()).into_owned();
                if s.address == c.low && sn != name && sn.starts_with("_Z") && sn.contains(&name) {
                    name = sn;
                }
            }
            frames.push((name, line));
        }
    }
    frames
}

fn line_at(ix: &Index, bin: &Bin, addr: u64, unit: u64) -> u64 {
    let u = ix.units.iter().find(|u| u.offset == unit).unwrap();
    let Some(seq) = line_seq_in_program(&ix.t_seqs, addr, u.stmt_list, 1000).unwrap() else { return 0 };
    let p = LineProgram::parse(bin.sec(".debug_line"), seq.program as usize, bin.sec(".debug_line_str"), bin.sec(".debug_str")).unwrap();
    match ldb_symbols::lines::row_in_seq(p, seq.start, addr).unwrap() {
        Some(r) => r.line,
        None => 0,
    }
}

fn lookup(ix: &Index, q: &str) -> Vec<NameEntry> {
    let (lo, hi) = lookup_name(&ix.t_names, q.as_bytes()).unwrap();
    (lo..hi).map(|i| name_at(&ix.t_names, i).unwrap()).collect()
}

fn lookup_entities(ix: &Index, q: &str) -> Vec<Entity> {
    lookup(ix, q).iter().filter(|n| n.target_kind == TARGET_ENTITY).map(|n| ix.entities[n.target as usize]).collect()
}

// ---------------------------------------------------------------------------

#[derive(Default, Debug)]
struct Totals {
    binaries: usize,
    code_dies: usize,
    var_addrs: usize,
    fn_names: usize,
    syms: usize,
    chains: usize,
    chain_frames: usize,
    inline_frames: usize,
    qualified: usize,
    type_units: usize,
    name_lookups: usize,
}

#[test]
fn oracle() {
    for t in ["llvm-dwarfdump", "llvm-symbolizer", "nm", "c++filt"] {
        if !have(t) {
            eprintln!("skipping: {t} not found");
            return;
        }
    }
    // The configurations are independent (each its own binary and oracle runs): all at
    // once; the totals are sums.
    let per: Vec<Option<Totals>> = std::thread::scope(|s| {
        let hs: Vec<_> = CONFIGS
            .iter()
            .map(|c| {
                s.spawn(move || {
                    if !have(c.cc) {
                        eprintln!("{}: {} not found, skipped", c.label, c.cc);
                        return None;
                    }
                    let path = compile(c)?;
                    let mut t = Totals::default();
                    check_binary(c, &path, &mut t);
                    t.binaries += 1;
                    Some(t)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    let mut tot = Totals::default();
    for t in per.into_iter().flatten() {
        tot.binaries += t.binaries;
        tot.code_dies += t.code_dies;
        tot.var_addrs += t.var_addrs;
        tot.fn_names += t.fn_names;
        tot.syms += t.syms;
        tot.chains += t.chains;
        tot.chain_frames += t.chain_frames;
        tot.inline_frames += t.inline_frames;
        tot.qualified += t.qualified;
        tot.type_units += t.type_units;
        tot.name_lookups += t.name_lookups;
    }
    eprintln!("oracle totals: {tot:#?}");
    assert!(tot.binaries >= 10, "too few configurations ran");
    assert!(tot.inline_frames > 50, "inlining not exercised");
}

fn check_binary(c: &Config, path: &Path, tot: &mut Totals) {
    let bin = Bin::load(path).unwrap();
    let ix = build_index(&bin);
    let l = c.label;
    assert!(ix.errors.is_empty(), "{l}: unit errors {:?}", ix.errors);

    // Units.
    let cus: Vec<&UnitInfo> = ix.units.iter().filter(|u| u.flags & UF_TYPE_UNIT == 0).collect();
    assert_eq!(cus.len(), c.srcs.len(), "{l}: compile units");
    if c.split {
        for u in &cus {
            assert!(u.flags & UF_NEEDS_DWO != 0, "{l}: skeleton not flagged");
            let dn = name_bytes(bin.name_sections(), u.dwo_name).unwrap();
            assert!(dn.ends_with(b".dwo"), "{l}: dwo name {:?}", String::from_utf8_lossy(dn));
        }
        assert!(ix.entities.is_empty() && ix.code.is_empty(), "{l}: skeleton walked");
        assert!(ix.unit_ranges.iter().any(|r| r.source == URS_UNIT), "{l}: skeleton ranges");
        return;
    }

    // Ranges of every subprogram and inlined subroutine.
    let d = dwarfdump(path);
    let ours = our_code(&ix);
    for (die, r) in &d.code {
        assert_eq!(ours.get(die), Some(r), "{l}: ranges of DIE {die:#x}");
    }
    for die in ours.keys() {
        assert!(d.code.contains_key(die), "{l}: extra ranges for DIE {die:#x}");
    }
    tot.code_dies += d.code.len();

    // Variables with static addresses.
    for (die, a) in &d.var_addr {
        let e = ix.entity(*die).unwrap_or_else(|| panic!("{l}: variable {die:#x} missing"));
        assert!(e.flags & EF_HAS_ADDRESS != 0 && e.address == *a, "{l}: variable {die:#x}: {e:?}");
        tot.var_addrs += 1;
    }

    // Function names at their address, and variables, against nm.
    let (nm_addr, nm_set) = nm(path);
    for e in &ix.entities {
        if e.class == CLASS_FUNCTION && e.flags & EF_HAS_PC != 0 && e.low > 0 {
            let name = ix.symbolizer_name(&bin, *e);
            let names = nm_addr.get(&e.low).unwrap_or_else(|| panic!("{l}: no symbol at {:#x} for {name}", e.low));
            // Functions with internal linkage may have no DW_AT_linkage_name
            // (GCC, anonymous namespace): their symbol is mangled.
            assert!(names.contains(&name) || names.iter().any(|n| n.contains(&name)), "{l}: {name} not among {names:?}");
            tot.fn_names += 1;
        }
        if e.class == CLASS_VARIABLE && e.flags & EF_HAS_ADDRESS != 0 && e.flags & EF_IN_FUNCTION == 0 && !e.name.is_none() {
            let name = ix.symbolizer_name(&bin, *e);
            assert!(nm_set.contains(&(name.clone(), e.address)), "{l}: variable {name} at {:#x}", e.address);
        }
        if e.class == CLASS_VARIABLE && e.flags & EF_TLS != 0 {
            let name = ix.display_name(&bin, *e);
            assert!(nm_set.contains(&(name.clone(), e.address)), "{l}: TLS {name} at {:#x}", e.address);
        }
    }
    // ELF symbol records.
    let ns = bin.name_sections();
    for s in &ix.syms {
        let name = String::from_utf8_lossy(name_bytes(ns, s.name).unwrap()).into_owned();
        assert!(nm_set.contains(&(name.clone(), s.address)), "{l}: ELF symbol {name}");
        let found = symbol_for_address(&ix.t_syms, s.address, 64).unwrap().unwrap();
        assert!(found.address == s.address || found.size > 0, "{l}: symbol_for_address");
        tot.syms += 1;
    }

    // Inlined-call chains: low, middle and last byte of every range.
    let mut addrs: BTreeSet<u64> = BTreeSet::new();
    for cr in &ix.code {
        if cr.low > 0 {
            addrs.insert(cr.low);
            addrs.insert(cr.low + (cr.high - cr.low) / 2);
            addrs.insert(cr.high - 1);
        }
    }
    let addrs: Vec<u64> = addrs.into_iter().collect();
    let theirs = symbolize(path, &addrs);
    assert_eq!(theirs.len(), addrs.len(), "{l}: symbolizer output");
    for (a, t) in addrs.iter().zip(&theirs) {
        let o = our_frames(&ix, &bin, *a);
        let tn: Vec<&String> = t.iter().map(|f| &f.0).collect();
        let on: Vec<&String> = o.iter().map(|f| &f.0).collect();
        assert_eq!(on, tn, "{l}: frames at {a:#x}");
        let tl: Vec<u64> = t.iter().map(|f| f.1).collect();
        let ol: Vec<u64> = o.iter().map(|f| f.1).collect();
        assert_eq!(ol, tl, "{l}: lines at {a:#x}");
        tot.chains += 1;
        tot.chain_frames += o.len();
        tot.inline_frames += o.len().saturating_sub(1);
        // Unit coverage: the address's unit is the function's unit.
        let mut out = [ix.code[0]; 64];
        let n = inline_chain(&ix.t_code_addr, *a, 100_000, &mut out).unwrap();
        let u = unit_for_address(&ix.t_unit_ranges, *a, 1000).unwrap().unwrap_or_else(|| panic!("{l}: no unit at {a:#x}"));
        let covering: BTreeSet<u64> =
            ix.unit_ranges.iter().filter(|r| r.low <= *a && *a < r.high).map(|r| r.unit).collect();
        assert!(covering.contains(&u.unit) && covering.contains(&out[n - 1].unit), "{l}: unit at {a:#x}");
        assert_eq!(u.unit, *covering.iter().next().unwrap(), "{l}: first unit at {a:#x}");
    }

    // Names.
    if c.cxx {
        let fns: Vec<&Entity> = ix
            .entities
            .iter()
            .filter(|e| e.class == CLASS_FUNCTION && e.flags & EF_HAS_PC != 0 && e.low > 0)
            .collect();
        let linkages: Vec<String> = fns.iter().map(|e| ix.symbolizer_name(&bin, **e)).collect();
        let dem = demangle(&linkages);
        for ((e, lk), sig) in fns.iter().zip(&linkages).zip(&dem) {
            if lk == sig {
                continue; // extern "C" (main)
            }
            let Some(q) = qualified_of(sig) else { continue };
            // GCC spells template arguments its own way in DW_AT_name
            // (`Box<long int>` for the demangler's `Box<long>`).
            if q.contains('<') && c.cc.starts_with('g') {
                continue;
            }
            let found = lookup_entities(&ix, &q);
            assert!(found.iter().any(|f| f.die == e.die), "{l}: {q} ({lk}) not found by its qualified name");
            let last = q.rsplit("::").next().unwrap();
            let found = lookup_entities(&ix, last);
            assert!(found.iter().any(|f| f.die == e.die), "{l}: {q} not found by {last}");
            // And by linkage name.
            let by_lk = lookup(&ix, lk);
            assert!(by_lk.iter().any(|n| n.flags & NF_LINKAGE != 0), "{l}: {lk}");
            tot.qualified += 1;
        }
        let w = lookup_entities(&ix, "outer::inner::Widget");
        assert!(w.iter().any(|e| e.class == CLASS_TYPE && e.tag == 0x02), "{l}: Widget class: {w:?}");
        let inst = lookup_entities(&ix, "outer::inner::Widget::instances");
        assert!(inst.iter().any(|e| e.class == CLASS_VARIABLE && e.flags & EF_HAS_ADDRESS != 0), "{l}: instances {inst:?}");
        let anon = lookup_entities(&ix, "(anonymous namespace)::anon_var");
        assert!(!anon.is_empty(), "{l}: anon_var");
        let plain = lookup_entities(&ix, "Plain");
        assert!(plain.iter().any(|e| e.class == CLASS_TYPE && e.byte_size == 16), "{l}: Plain");
        if c.type_units {
            let tus = ix.units.iter().filter(|u| u.flags & UF_TYPE_UNIT != 0).count();
            assert!(tus > 0, "{l}: no type units");
            assert_eq!(tus, ix.sigs.len(), "{l}: type signatures");
            assert_eq!(tus, count_type_units(path), "{l}: type unit count vs llvm-dwarfdump");
            for s in &ix.sigs {
                assert!(s.type_die != 0, "{l}: type unit without type");
            }
            tot.type_units += tus;
        }
    } else {
        let helpers: Vec<Entity> = lookup_entities(&ix, "helper").into_iter().filter(|e| e.class == CLASS_FUNCTION).collect();
        let units: BTreeSet<u64> = helpers.iter().map(|e| e.unit).collect();
        assert_eq!(units.len(), helpers.len(), "{l}: static helpers: {helpers:?}");
        let g = lookup_entities(&ix, "global_counter");
        assert!(g.iter().any(|e| e.class == CLASS_VARIABLE && e.flags & EF_HAS_ADDRESS != 0), "{l}: global_counter");
        let calls = lookup_entities(&ix, "compute::calls");
        assert!(calls.iter().any(|e| e.flags & EF_IN_FUNCTION != 0 && e.flags & EF_HAS_ADDRESS != 0), "{l}: compute::calls");
        let tls = lookup_entities(&ix, "tls_value");
        assert!(tls.iter().any(|e| e.flags & EF_TLS != 0), "{l}: tls_value {tls:?}");
        for (q, tag) in [("point", 0x13u16), ("point_t", 0x16), ("color", 0x04)] {
            assert!(lookup_entities(&ix, q).iter().any(|e| e.tag == tag), "{l}: type {q}");
        }
    }
    // Last-component lookups against llvm-dwarfdump --name.
    let names: &[&str] = if c.cxx {
        &["Widget", "scaled", "value", "get", "instances", "anon_fn", "anon_var", "tmax<int>", "tmax<double>", "deep", "add_one", "Box<int>", "Box<long>", "Box<long int>", "twice", "Plain", "main", "inner", "outer"]
    } else {
        &["helper", "global_counter", "compute", "calls", "tls_value", "point", "point_t", "color", "sq", "sum_sq", "twice", "b_entry", "main", "file_static"]
    };
    for q in names {
        let theirs = dwarfdump_name(path, q);
        let ours: BTreeMap<u64, Entity> = lookup_entities(&ix, q).into_iter().map(|e| (e.die, e)).collect();
        for die in &theirs {
            assert!(ours.contains_key(die), "{l}: {q}: DIE {die:#x} not found");
        }
        for (die, e) in &ours {
            assert!(theirs.contains(die) || e.name.is_none() || e.tag == 0x0d, "{l}: {q}: extra DIE {die:#x}");
        }
        tot.name_lookups += theirs.len();
    }
    eprintln!(
        "{l}: units {} entities {} inlines {} code ranges {} names {} syms {} seqs {} addrs {}",
        ix.units.len(),
        ix.entities.len(),
        ix.inlines.len(),
        ix.code.len(),
        ix.names.len(),
        ix.syms.len(),
        ix.seqs.len(),
        addrs.len()
    );
}
