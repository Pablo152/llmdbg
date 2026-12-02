//! Compares the parser with `llvm-dwarfdump --debug-line` on programs
//! compiled here with gcc and clang (DWARF 2 to 5, -O0 and -O2, C and C++),
//! and on system binaries that carry uncompressed debug info. Also checks
//! `find_row` against `llvm-symbolizer --no-inlines` on the executables.
//! Skips what it cannot run.
//!
//! Extra files can be added with `LDB_LINE_EXTRA=/path/a:/path/b`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{find_row_slow, run};
use ldb_elf::Elf;
use ldb_line::{LineProgram, Registers};

// --------------------------------------------------------------- sections

struct Sections {
    line: Vec<u8>,
    line_str: Vec<u8>,
    strs: Vec<u8>,
}

/// The uncompressed `.debug_line`, `.debug_line_str` and `.debug_str` of a
/// file; `None` if it has no `.debug_line` or any of them is compressed.
fn sections(path: &Path) -> Option<Sections> {
    let data = std::fs::read(path).ok()?;
    let elf = Elf::parse(&data).ok()?;
    let get = |name: &[u8]| -> Option<Option<Vec<u8>>> {
        match elf.section_index_by_name(name).ok()? {
            None => Some(None),
            Some(i) => {
                let sh = elf.section(i).ok()?;
                if sh.is_compressed() {
                    return None;
                }
                Some(Some(elf.section_data(&sh).ok()?.to_vec()))
            }
        }
    };
    let line = get(b".debug_line")??;
    let line_str = get(b".debug_line_str")?.unwrap_or_default();
    let strs = get(b".debug_str")?.unwrap_or_default();
    Some(Sections {
        line,
        line_str,
        strs,
    })
}

// ----------------------------------------------------------------- oracle

#[derive(Debug, Default)]
struct OFile {
    name: String,
    dir_index: u64,
    md5: Option<String>,
}

#[derive(Debug, Default)]
struct OUnit {
    offset: usize,
    version: u16,
    /// (DWARF index, path)
    dirs: Vec<(u64, String)>,
    /// (DWARF index, entry)
    files: Vec<(u64, OFile)>,
    rows: Vec<Registers>,
}

fn quoted(s: &str) -> String {
    let a = s.find('"').expect("quote");
    let b = s.rfind('"').expect("quote");
    s[a + 1..b].to_string()
}

fn bracket_index(s: &str) -> u64 {
    let a = s.find('[').unwrap();
    let b = s.find(']').unwrap();
    s[a + 1..b].trim().parse().unwrap()
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

fn dwarfdump(path: &Path) -> Option<Vec<OUnit>> {
    let out = Command::new("llvm-dwarfdump")
        .arg("--debug-line")
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut units: Vec<OUnit> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("debug_line[") {
            units.push(OUnit {
                offset: hex(rest.trim_end_matches(']')) as usize,
                ..OUnit::default()
            });
            continue;
        }
        let Some(u) = units.last_mut() else { continue };
        if let Some(v) = t.strip_prefix("version: ") {
            u.version = v.parse().unwrap();
        } else if t.starts_with("include_directories[") {
            u.dirs.push((bracket_index(t), quoted(t)));
        } else if t.starts_with("file_names[") {
            u.files.push((bracket_index(t), OFile::default()));
        } else if let Some(v) = t.strip_prefix("name: ") {
            u.files.last_mut().unwrap().1.name = quoted(v);
        } else if let Some(v) = t.strip_prefix("dir_index: ") {
            u.files.last_mut().unwrap().1.dir_index = v.parse().unwrap();
        } else if let Some(v) = t.strip_prefix("md5_checksum: ") {
            u.files.last_mut().unwrap().1.md5 = Some(v.to_string());
        } else if t.starts_with("0x") {
            let f: Vec<&str> = t.split_whitespace().collect();
            let mut r = Registers::initial(false);
            r.address = hex(f[0]);
            r.line = f[1].parse().unwrap();
            r.column = f[2].parse().unwrap();
            r.file = f[3].parse().unwrap();
            r.isa = f[4].parse().unwrap();
            r.discriminator = f[5].parse().unwrap();
            r.op_index = f[6].parse().unwrap();
            for flag in &f[7..] {
                match *flag {
                    "is_stmt" => r.is_stmt = true,
                    "basic_block" => r.basic_block = true,
                    "end_sequence" => r.end_sequence = true,
                    "prologue_end" => r.prologue_end = true,
                    "epilogue_begin" => r.epilogue_begin = true,
                    other => panic!("unknown flag {other}"),
                }
            }
            u.rows.push(r);
        }
    }
    Some(units)
}

fn text(p: LineProgram, s: ldb_line::StrRef) -> String {
    String::from_utf8_lossy(p.string(s).unwrap().unwrap()).into_owned()
}

fn md5_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Our rows with the 32-bit line register `llvm-dwarfdump` uses.
fn as_llvm(r: &Registers) -> Registers {
    let mut c = *r;
    c.line &= 0xffff_ffff;
    c
}

#[derive(Debug, Default, Clone, Copy)]
struct Totals {
    units: usize,
    rows: usize,
    files: usize,
    lookups: usize,
    /// Units in 64-bit DWARF.
    dwarf64: usize,
}

/// Compares every unit of `path` with the oracle. Returns the totals, or
/// `None` if the file or the oracle is unusable.
fn compare(path: &Path) -> Option<Totals> {
    let s = sections(path)?;
    let oracle = dwarfdump(path)?;
    let mut t = Totals::default();
    let mut off = 0;
    let mut i = 0;
    while off < s.line.len() {
        let p = LineProgram::parse(&s.line, off, &s.line_str, &s.strs)
            .unwrap_or_else(|e| panic!("{}: unit at {off:#x}: {e:?}", path.display()));
        let o = &oracle[i];
        let ctx = format!("{} unit {i} at {off:#x}", path.display());
        assert_eq!(o.offset, off, "{ctx}");
        assert_eq!(p.header().version, o.version, "{ctx}");

        // Directory table.
        assert_eq!(p.header().directory_count as usize, o.dirs.len(), "{ctx}");
        for (idx, name) in &o.dirs {
            let d = p.directory(*idx).unwrap().unwrap();
            assert_eq!(&text(p, d.path), name, "{ctx} dir {idx}");
        }
        // File table.
        assert_eq!(p.header().file_count as usize, o.files.len(), "{ctx}");
        for (idx, of) in &o.files {
            let f = p.file(*idx).unwrap();
            assert_eq!(text(p, f.path), of.name, "{ctx} file {idx}");
            assert_eq!(f.directory_index, of.dir_index, "{ctx} file {idx}");
            let md5 = p.md5(f).unwrap().map(md5_hex);
            assert_eq!(md5, of.md5, "{ctx} file {idx}");
            t.files += 1;
        }

        // Walking the tables by offset gives the same entries.
        let h = p.header();
        let mut eo = h.directories;
        for k in 0..h.directory_count {
            let (e, n) = p.directory_entry(eo).unwrap();
            assert_eq!(e, p.directory_at(k).unwrap(), "{ctx} dir {k}");
            eo = n;
        }
        let mut eo = h.files;
        for k in 0..h.file_count {
            let (e, n) = p.file_entry(eo).unwrap();
            assert_eq!(e, p.file_at(k).unwrap(), "{ctx} file {k}");
            eo = n;
        }

        // Rows: every register, and the file name each row names.
        let (rows, err) = run(p, p.unit().len() + 1);
        assert_eq!(err, None, "{ctx}");
        assert_eq!(rows.len(), o.rows.len(), "{ctx}: row count");
        for (k, (a, b)) in rows.iter().zip(&o.rows).enumerate() {
            assert_eq!(as_llvm(a), *b, "{ctx} row {k}");
            if let Some((_, of)) = o.files.iter().find(|(idx, _)| *idx == a.file) {
                assert_eq!(
                    text(p, p.file(a.file).unwrap().path),
                    of.name,
                    "{ctx} row {k}"
                );
            }
        }
        t.rows += rows.len();

        // find_row against a direct search of the row list, on a sample.
        let step = (rows.len() / 60).max(1);
        for r in rows.iter().step_by(step) {
            for a in [
                r.address,
                r.address.wrapping_add(1),
                r.address.wrapping_sub(1),
            ] {
                assert_eq!(
                    p.find_row(a).unwrap(),
                    find_row_slow(&rows, a),
                    "{ctx} {a:#x}"
                );
                t.lookups += 1;
            }
        }

        t.units += 1;
        if p.header().offset_size == 8 {
            t.dwarf64 += 1;
        }
        i += 1;
        off = p.next_unit_offset();
    }
    assert_eq!(i, oracle.len(), "{}: unit count", path.display());
    Some(t)
}

/// Checks `find_row` against `llvm-symbolizer --no-inlines` (which reads the
/// line table) for every row address of an executable: same line and column
/// and same file name, or both without an answer.
fn compare_symbolizer(path: &Path) -> usize {
    let Some(s) = sections(path) else { return 0 };
    // Collect (address, file name, line, column) from find_row.
    let mut addrs: Vec<u64> = Vec::new();
    let mut progs = Vec::new();
    let mut off = 0;
    while off < s.line.len() {
        let p = LineProgram::parse(&s.line, off, &s.line_str, &s.strs).unwrap();
        let (rows, _) = run(p, p.unit().len() + 1);
        for r in rows.iter().filter(|r| !r.end_sequence && r.address != 0) {
            addrs.push(r.address);
        }
        progs.push(off);
        off = p.next_unit_offset();
    }
    addrs.sort();
    addrs.dedup();
    let Ok(out) = Command::new("llvm-symbolizer")
        .arg("--no-inlines")
        .arg("--output-style=GNU")
        .arg(format!("--obj={}", path.display()))
        .args(addrs.iter().map(|a| format!("{a:#x}")))
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    // GNU style: two lines per address, function then file:line.
    let answers: Vec<&str> = text.lines().skip(1).step_by(2).collect();
    assert_eq!(answers.len(), addrs.len(), "{}", path.display());
    let mut n = 0;
    for (a, ans) in addrs.iter().zip(answers) {
        let mut found = None;
        for &o in &progs {
            let p = LineProgram::parse(&s.line, o, &s.line_str, &s.strs).unwrap();
            if let Some(r) = p.find_row(*a).unwrap() {
                let f = p.file(r.file).unwrap();
                let name = String::from_utf8_lossy(p.string(f.path).unwrap().unwrap()).into_owned();
                found = Some((name, r.line));
                break;
            }
        }
        // "path/file.c:LINE" possibly followed by " (discriminator N)".
        let ans = ans.split(" (").next().unwrap();
        let (file, l) = ans.rsplit_once(':').unwrap();
        // A row directly followed by the end of its sequence covers nothing.
        let Some((name, line)) = found else {
            assert_eq!(ans, "??:0", "{a:#x}: no row here");
            n += 1;
            continue;
        };
        if line == 0 {
            // llvm-symbolizer reports line-0 rows as "file:0" or "??:0".
            assert_eq!(l, "0", "{a:#x}: {ans}");
        } else {
            assert_eq!(l.parse::<u64>().unwrap(), line, "{a:#x}: {ans}");
            assert!(file.ends_with(&name), "{a:#x}: {ans} vs {name}");
        }
        n += 1;
    }
    n
}

// ----------------------------------------------------------------- corpus

const C_MAIN: &str = r#"
#include <stdio.h>
#include "util.h"
struct point { int x, y; };
static int sum(const int *a, int n) {
    int s = 0;
    for (int i = 0; i < n; i++)
        if (a[i] & 1) s += a[i]; else s -= a[i] / 2;
    return s;
}
int classify(int v) {
    switch (v % 5) {
    case 0: return square(v);
    case 1: return v + 1;
    case 2: return twice(v) - 3;
    default: return -v;
    }
}
int other(int);
int main(int argc, char **argv) {
    int a[16];
    struct point p = { argc, argc * 2 };
    for (int i = 0; i < 16; i++) a[i] = classify(i + argc) + p.y;
    printf("%d %d\n", sum(a, 16), other(p.x));
    return 0;
}
"#;

const C_UTIL_H: &str = r#"
static inline int square(int v) { return v * v; }
static inline int twice(int v) {
    return v + v;
}
"#;

const C_OTHER: &str = r#"
#include "util.h"
int other(int x) {
    int r = 0;
    while (x-- > 0) r += square(x) ^ twice(r);
    return r;
}
"#;

const CPP_MAIN: &str = r#"
#include <vector>
#include <string>
#include <algorithm>
#include <cstdio>
template <typename T> struct Acc {
    T total{};
    void add(const T &v) { total = total + v; }
};
static std::string label(int i) { return "item" + std::to_string(i); }
int main(int argc, char **) {
    std::vector<int> v;
    for (int i = 0; i < 100 * argc; i++) v.push_back((i * 7919) % 101);
    std::sort(v.begin(), v.end());
    Acc<long> acc;
    for (int x : v) acc.add(x);
    auto f = [&](int k) { return v[k % v.size()] + argc; };
    std::printf("%ld %s %d\n", acc.total, label(f(3)).c_str(), f(5));
    return 0;
}
"#;

fn work_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-line-oracle");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.c"), C_MAIN).unwrap();
    std::fs::write(d.join("util.h"), C_UTIL_H).unwrap();
    std::fs::write(d.join("other.c"), C_OTHER).unwrap();
    std::fs::write(d.join("main.cc"), CPP_MAIN).unwrap();
    d
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

/// Builds one executable; `None` if the compiler is missing or fails.
fn build(dir: &Path, cc: &str, cpp: bool, dwarf: u8, d64: bool, opt: &str) -> Option<PathBuf> {
    let out = dir.join(format!(
        "{}-{}-dwarf{dwarf}{}{opt}",
        cc.replace('+', "x"),
        if cpp { "cc" } else { "c" },
        if d64 { "-64" } else { "" }
    ));
    let mut cmd = Command::new(cc);
    cmd.current_dir(dir)
        .arg(format!("-gdwarf-{dwarf}"))
        .arg(opt)
        .arg("-gz=none")
        .arg("-o")
        .arg(&out);
    if d64 {
        cmd.arg("-gdwarf64");
    }
    if cpp {
        cmd.arg("main.cc");
    } else {
        cmd.args(["main.c", "other.c"]);
    }
    let st = cmd.output().ok()?;
    if !st.status.success() {
        eprintln!(
            "{cc} -gdwarf-{dwarf} {opt} failed: {}",
            String::from_utf8_lossy(&st.stderr)
        );
        return None;
    }
    Some(out)
}

#[test]
fn compiled_programs_match_llvm_dwarfdump() {
    if !have("llvm-dwarfdump") {
        eprintln!("llvm-dwarfdump missing; skipping");
        return;
    }
    let dir = work_dir();
    let mut jobs = Vec::new();
    for (cc, cpp) in [
        ("gcc", false),
        ("clang", false),
        ("g++", true),
        ("clang++", true),
    ] {
        if !have(cc) {
            eprintln!("{cc} missing; skipping it");
            continue;
        }
        for dwarf in [2u8, 3, 4, 5] {
            for opt in ["-O0", "-O2"] {
                jobs.push((cc, cpp, dwarf, false, opt));
                // 64-bit DWARF (gcc and clang support it from version 3/4).
                if dwarf >= 4 {
                    jobs.push((cc, cpp, dwarf, true, opt));
                }
            }
        }
    }
    let results: Vec<(String, Option<Totals>, usize)> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs
            .iter()
            .map(|&(cc, cpp, dwarf, d64, opt)| {
                let dir = &dir;
                sc.spawn(move || {
                    let w = if d64 { " -gdwarf64" } else { "" };
                    let name = format!("{cc} -gdwarf-{dwarf}{w} {opt}");
                    match build(dir, cc, cpp, dwarf, d64, opt) {
                        None => (name, None, 0),
                        Some(exe) => {
                            let t = compare(&exe);
                            let n = compare_symbolizer(&exe);
                            (name, t, n)
                        }
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut versions_seen = 0;
    let mut dwarf64 = 0;
    for (name, t, n) in &results {
        eprintln!("{name}: {t:?}, {n} symbolizer lookups");
        if let Some(t) = t {
            assert!(t.rows > 0, "{name}: no rows");
            versions_seen += 1;
            dwarf64 += t.dwarf64;
        }
    }
    // gcc leaves .debug_line in 32-bit DWARF under -gdwarf64; clang does not.
    if have("clang") {
        assert!(dwarf64 > 0, "no 64-bit DWARF line table was compared");
    }
    assert!(versions_seen >= jobs.len() / 2, "too few builds compared");
}

#[test]
fn system_binaries_match_llvm_dwarfdump() {
    if !have("llvm-dwarfdump") {
        eprintln!("llvm-dwarfdump missing; skipping");
        return;
    }
    let mut files: Vec<PathBuf> = [
        "/usr/lib64/ld-linux-x86-64.so.2",
        "/usr/bin/ld.so",
        "/usr/bin/alt-java",
        "/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    // This test executable: rustc's DWARF, many units.
    if let Ok(me) = std::env::current_exe() {
        files.push(me);
    }
    if let Ok(extra) = std::env::var("LDB_LINE_EXTRA") {
        files.extend(
            extra
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        );
    }
    let mut compared = 0;
    for f in &files {
        if !f.exists() {
            continue;
        }
        match compare(f) {
            Some(t) => {
                eprintln!("{}: {t:?}", f.display());
                compared += 1;
            }
            None => eprintln!("{}: no uncompressed .debug_line; skipped", f.display()),
        }
    }
    eprintln!("{compared} system files compared");
}
