//! Friction points found in evaluation transcripts, end to end: each test is a command an
//! operator ran that failed, was refused or needed a retry, and now works in one call (or
//! fails with a `fix:` line that is the working command). Inferiors: tests/inferiors/
//! probes.c (built -O2 here, so that arguments live in registers), gaps.c (-O0) and the
//! shared prog.c/libdemo.so of the common harness.
//!
//! - `set` of a variable held in a register, and `set $reg` / `set var` in an experiment;
//! - `output`: the last run, as much as the budget allows, `--all`, `--raw`;
//! - address arguments (`mem`) that are C expressions of frame 0;
//! - `fix:` lines: `ldb call` for a call in `print`, `ldb set` for an assignment, the frame
//!   that has a variable `print` did not find;
//! - `probe *symbol+offset` in a library the program has not loaded yet;
//! - `probe watch` of a heap address when the experiment starts the program;
//! - `disas` from an address inside an instruction;
//! - long conditions and up to 10 captures per probe; capture-less rows on one line.

mod common;

use common::*;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// probes.c -O2 and gaps.c -O0 (non-PIE), built once.
fn bins() -> Option<&'static (PathBuf, PathBuf, PathBuf)> {
    static B: OnceLock<Option<(PathBuf, PathBuf, PathBuf)>> = OnceLock::new();
    B.get_or_init(|| {
        let src = |n: &str| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors").join(n);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-friction-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let build = |out: &PathBuf, opt: &str, name: &str| Command::new("gcc").args(["-g", opt, "-pthread", "-fno-pie", "-no-pie", "-o"]).arg(out).arg(src(name)).status().is_ok_and(|s| s.success());
        let (p2, p0, g) = (dir.join("probes-O2"), dir.join("probes-O0"), dir.join("gaps"));
        (build(&p2, "-O2", "probes.c") && build(&p0, "-O0", "probes.c") && build(&g, "-O0", "gaps.c")).then_some((p2, p0, g))
    })
    .as_ref()
}

macro_rules! need_bins {
    () => {
        match bins() {
            Some(b) => b,
            None => {
                eprintln!("gcc not found: skipping");
                return;
            }
        }
    };
}

fn s(p: &std::path::Path) -> &str {
    p.to_str().unwrap()
}

/// Line `i` of gaps.c's `lines` mode.
fn line(i: u32) -> String {
    format!("line {i} of the report, long enough that 150 of them need more than one answer")
}

/// The `fix:` line of an answer.
fn fix(o: &Out) -> String {
    o.text.lines().find(|l| l.starts_with("fix: ")).unwrap_or_else(|| panic!("no fix line:\n{}", o.text)).to_string()
}

#[test]
fn registers_and_register_variables_are_set() {
    let (p2, _, _) = need_bins!();
    let p2 = p2.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-regs");
        l.ok(&["open", s(&p2), "--", "basic"]);
        let unmodified = l.ok(&["run", "--deadline", "30"]);
        assert!(unmodified.has("total "), "{}", unmodified.text);
        l.ok(&["break", "score"]);
        l.ok(&["run", "--restart", "--deadline", "30"]);
        // At -O2, score's `weight` arrives in a register: `set` writes that register.
        let w = l.ok(&["print", "weight"]);
        assert!(w.has("location register "), "{}", w.text);
        let set = l.ok(&["set", "weight = 0"]);
        assert!(set.has("(in register ") && set.has("MODIFIED"), "{}", set.text);
        assert!(l.ok(&["print", "weight"]).has("weight = 0"));
        // A 32-bit register name writes the low half and clears the high one, as x86 does.
        l.ok(&["set", "$rax = -1"]);
        l.ok(&["set", "$eax = 7"]);
        let rax = l.ok(&["print/x", "$rax"]);
        assert!(rax.has("$rax = 0x7\n"), "{}", rax.text);
        l.ok(&["delete", "b1"]);
        // In an experiment: a register variable, and a register by name.
        for (spec, label) in [("probe score; set weight = 0", "variable"), ("probe score; set $esi = 0", "register")] {
            let x = l.ok(&["experiment", "--restart", spec, "--deadline", "30"]);
            assert!(x.has("written at 200 hits"), "{label}: {}", x.text);
            assert!(!x.has("not an object in memory"), "{label}: {}", x.text);
            let out = l.ok(&["output", "--raw"]);
            assert_eq!(out.text.trim_end(), "total 0 counter 200", "{label}");
        }
    });
}

#[test]
fn output_is_the_last_run_within_the_budget_or_raw() {
    let (_, _, g) = need_bins!();
    let g = g.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-output");
        l.ok(&["open", s(&g), "--", "lines"]);
        l.ok(&["run", "--deadline", "30"]);
        l.ok(&["run", "--restart", "--deadline", "30"]);
        // The default budget shows the last lines; the rest is a `more` away.
        let o = l.ok(&["output"]);
        assert!(o.has("program output of the last run: 151 lines"), "{}", o.text);
        assert!(o.has(&format!("| {}", line(150))) && o.has("earlier lines not shown"), "{}", o.text);
        assert!(o.has("ldb output --raw > FILE") && o.has("ldb output --all"), "{}", o.text);
        assert!(tokens(&o.text) <= 1500, "{} tokens", tokens(&o.text));
        // A larger budget shows the whole run (not just 40 lines), and only the last run.
        let big = l.ok(&["output", "--budget", "20000"]);
        assert_eq!(big.text.matches(&format!("| {}\n", line(1))).count(), 1, "{}", big.text);
        assert!(!big.has("not shown"), "{}", big.text);
        let all = l.ok(&["output", "--all", "--budget", "40000"]);
        assert_eq!(all.text.matches(&format!("| {}\n", line(1))).count(), 2, "{}", all.text);
        let tail = l.ok(&["output", "--tail", "3"]);
        assert!(tail.has("last 3 below") && tail.has("| line 148 of") && !tail.has("| line 147 of"), "{}", tail.text);
        // --raw: the program's text alone, whole, for a file.
        let raw = l.ok(&["output", "--raw"]);
        let lines: Vec<&str> = raw.text.lines().collect();
        assert_eq!(lines.len(), 150, "{}", raw.text);
        assert_eq!(lines[0], line(1));
        assert_eq!(lines[149], line(150));
        let raw2 = l.ok(&["output", "--raw", "--tail", "2"]);
        assert_eq!(raw2.text, format!("{}\n{}\n", line(149), line(150)));
        let rawall = l.ok(&["output", "--raw", "--all"]);
        assert_eq!(rawall.text.lines().filter(|x| x.starts_with("line ")).count(), 300);
    });
}

#[test]
fn addresses_are_c_expressions_and_fixes_name_the_working_command() {
    let (_, _, g) = need_bins!();
    let g = g.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-fixes");
        l.ok(&["open", s(&g), "--", "refs"]);
        l.ok(&["break", "hold"]);
        l.ok(&["run", "--deadline", "30"]);
        // mem takes what print takes: a pointer's value, an object's address.
        let at = l.ok(&["print", "&n->refs"]);
        let addr = at.text.split_whitespace().find(|w| w.starts_with("0x")).unwrap().to_string();
        let m = l.ok(&["mem", "&n->refs", "4"]);
        assert!(m.has(&format!("mem {addr} 4 bytes")), "{}\n{}", at.text, m.text);
        let n = l.ok(&["print", "n"]);
        let naddr = n.text.split_whitespace().find(|w| w.starts_with("0x")).unwrap().to_string();
        assert!(l.ok(&["mem", "n", "8"]).has(&format!("mem {naddr} 8")));
        assert!(l.ok(&["mem", "*n", "8"]).has(&format!("mem {naddr} 8")));
        let bad = l.run(&["mem", "nosuch->x", "8"]);
        assert_eq!(bad.code, 1);
        assert!(bad.has("No symbol \"nosuch\""), "{}", bad.text);
        // A call in print: the fix is the ldb call that runs it.
        let c = l.run(&["print", "add(1, 2)"]);
        assert_eq!(c.code, 1);
        assert_eq!(fix(&c), "fix: ldb call 'add(1, 2)' (runs it in the program: the status line then says MODIFIED)");
        let c2 = l.run(&["print", "g_counter + add(1, 2)"]);
        assert!(fix(&c2).starts_with("fix: ldb call 'add(1, 2)' first"), "{}", c2.text);
        assert!(l.ok(&["call", "add(1, 2)"]).has("3"));
        let a = l.run(&["print", "g_counter = 5"]);
        assert!(fix(&a).starts_with("fix: ldb set 'g_counter = 5'"), "{}", a.text);
        // A variable of another frame: the fix names that frame, and works.
        let v = l.run(&["print", "a->key"]);
        assert_eq!(v.code, 1);
        let f = fix(&v);
        assert!(f.contains("--frame") && f.contains("a is a variable of main"), "{f}");
        let cmd: Vec<String> = f.trim_start_matches("fix: ldb ").split(" (").next().unwrap().split(' ').map(|x| x.trim_matches('\'').to_string()).collect();
        let args: Vec<&str> = cmd.iter().map(String::as_str).collect();
        assert!(l.ok(&args).has("a->key = 7"), "{args:?}");
    });
}

#[test]
fn experiment_places_a_library_address_once_it_loads() {
    let Some(inf) = inferiors() else { return };
    let Some(p) = inf.progs.iter().find(|p| !p.optimized) else { return };
    let path = p.path.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-libaddr");
        l.ok(&["open", s(&path), "--", "lib", "5"]);
        // Not started: libdemo.so is not loaded when the experiment starts the program.
        let x = l.ok(&["experiment", "probe *lib_compute+5; capture $eax", "--deadline", "30"]);
        assert!(x.has("p1 lib_compute (") && x.has("libdemo.c:5): 1 hit"), "{}", x.text);
        assert!(x.has(": 1 hit") && !x.has("not placed"), "{}", x.text);
        let y = l.ok(&["experiment", "--restart", "probe *no_such_symbol_here+5", "--deadline", "30"]);
        assert!(y.has("(not placed)") && y.has("no such symbol in the modules loaded so far"), "{}", y.text);
        // A function probe that does get placed says nothing about not being placed.
        let z = l.ok(&["experiment", "--restart", "probe lib_compute", "--deadline", "30"]);
        assert!(!z.has("loaded so far"), "{}", z.text);
    });
}

#[test]
fn probe_watch_of_a_heap_address_from_the_start() {
    let (_, _, g) = need_bins!();
    let g = g.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-heapw");
        l.ok(&["open", s(&g), "--", "refs"]);
        l.ok(&["break", "stop_here"]);
        l.ok(&["run", "--deadline", "30"]);
        let h = l.ok(&["print", "g_head"]);
        let addr = h.text.split_whitespace().find(|w| w.starts_with("0x")).unwrap().to_string();
        l.ok(&["delete", "b1"]);
        l.ok(&["kill"]);
        // The heap does not exist yet when the experiment starts the program.
        let spec = format!("probe watch ((struct node *){addr})->refs; capture n->key");
        let x = l.ok(&["experiment", &spec, "--deadline", "30"]);
        assert!(!x.has("Cannot access memory"), "{}", x.text);
        assert!(x.has("hold") && x.has("release"), "{}", x.text);
        let hits: u64 = x.text.lines().find(|l| l.starts_with("p1 writes to")).and_then(|l| l.rsplit(": ").next()).and_then(|t| t.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(0);
        assert!(hits >= 6, "{}", x.text);
    });
}

#[test]
fn disas_inside_an_instruction_starts_at_it() {
    let (_, _, g) = need_bins!();
    let g = g.clone();
    with_timeout(120, move || {
        let l = Ldb::new("fr-disas");
        l.ok(&["open", s(&g), "--", "refs"]);
        let d = l.ok(&["disas", "hold", "6"]);
        // The first instruction longer than one byte, and an address inside it.
        let addrs: Vec<u64> = d.text.lines().filter_map(|x| x.trim_start().strip_prefix("0x")).filter_map(|x| u64::from_str_radix(x.split_whitespace().next()?, 16).ok()).collect();
        let k = (0..addrs.len() - 1).find(|&i| addrs[i + 1] - addrs[i] > 1).expect("an instruction of 2 bytes or more");
        let inside = format!("{:#x}", addrs[k] + 1);
        let e = l.ok(&["disas", &inside, "2"]);
        assert!(e.has(&format!("disas {:#x} ", addrs[k])), "{}", e.text);
        assert!(e.has(&format!("note: {inside} is inside the instruction at {:#x}", addrs[k])), "{}", e.text);
        let first = e.text.lines().nth(1).unwrap();
        let orig = d.text.lines().find(|x| x.trim_start().starts_with(&format!("{:#x} ", addrs[k]))).unwrap();
        assert_eq!(first.split('>').nth(1), orig.split('>').nth(1), "{}\n{}", e.text, d.text);
        // Not inside: as asked, no note.
        assert!(!l.ok(&["disas", &format!("{:#x}", addrs[k]), "1"]).has("inside"));
    });
}

#[test]
fn long_conditions_many_captures_and_captureless_rows() {
    let (_, p0, _) = need_bins!();
    let p0 = p0.clone();
    with_timeout(240, move || {
        let l = Ldb::new("fr-limits");
        l.ok(&["open", s(&p0), "--", "basic"]);
        // 25 ids: a condition of 374 bytes (refused at 240 before), about 150 nodes.
        let cond = (0..25).map(|i| format!("r->id == {}", i * 5)).collect::<Vec<_>>().join(" || ");
        assert!(cond.len() > 240 && cond.len() <= 432, "{}", cond.len());
        let n = cond.matches("==").count();
        let spec = format!("probe score; if {cond}; capture r->id, r->value, r->tag, r->ratio, weight, s, total, counter, r->id * 2, r->id + 1");
        let x = l.ok(&["experiment", &spec, "--deadline", "30", "--budget", "6000"]);
        assert_eq!(n, 25);
        assert!(x.has("25 recorded"), "{}", x.text);
        assert!(x.has("r->id + 1 = "), "{}", x.text);
        // Beyond the limits, the fix says how to shorten it.
        let huge = (0..40).map(|i| format!("r->id == {i}")).collect::<Vec<_>>().join(" || ");
        let h = l.run(&["experiment", "--restart", &format!("probe score; if {huge}"), "--deadline", "30"]);
        assert_eq!(h.code, 1, "{}", h.text);
        assert!(fix(&h).starts_with("fix: shorten it: "), "{}", h.text);
        let over = "probe score; capture r->id, r->id, r->id, r->id, r->id, r->id, r->id, r->id, r->id, r->id, r->id";
        let e = l.run(&["experiment", "--restart", over, "--deadline", "30"]);
        assert!(e.code == 1 && e.has("at most 10"), "{}", e.text);
        // A probe without captures: its hits on one line.
        let y = l.ok(&["experiment", "--restart", "probe score", "--deadline", "30"]);
        assert!(y.has("rows p1 (first 8, last 8 of 200): #1 #2 #3"), "{}", y.text);
        assert!(!y.text.lines().any(|x| x.starts_with("  #1 ")), "{}", y.text);
    });
}
