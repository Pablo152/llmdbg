//! `ldb experiment` end to end on small C and C++ inferiors of its own
//! (tests/inferiors/probes.c, probes.cc): hit counts and captured values against a
//! gdb-scripted equivalent (gdb as a test oracle only, decision D3), conditions, `stop
//! after` / `stop when` leaving the program at that hit, limits, call-path grouping,
//! threads, a deadline in the middle of an experiment, a crash during one, `show`, the
//! JSON form, the budget and determinism.

mod common;

use common::*;
use ldb_session::json::Json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// probes.c and probes.cc, built once (gcc and g++ -O0 -g).
fn bins() -> Option<&'static (PathBuf, Option<PathBuf>)> {
    static B: OnceLock<Option<(PathBuf, Option<PathBuf>)>> = OnceLock::new();
    B.get_or_init(|| {
        let src = |n: &str| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors").join(n);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-exp-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let c = dir.join("probes");
        let ok = Command::new("gcc").args(["-g", "-O0", "-pthread", "-o"]).arg(&c).arg(src("probes.c")).status().ok()?.success();
        if !ok {
            return None;
        }
        let cc = dir.join("probes-cxx");
        let cxx = Command::new("g++").args(["-g", "-O0", "-o"]).arg(&cc).arg(src("probes.cc")).status().is_ok_and(|s| s.success()).then_some(cc);
        Some((c, cxx))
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

fn items(j: &Json) -> Vec<Json> {
    j.get("items").and_then(|i| i.as_arr()).map(|a| a.to_vec()).unwrap_or_default()
}

/// The item of capture `name` of probe `p`.
fn capture(j: &Json, p: &str, name: &str) -> Json {
    items(j)
        .into_iter()
        .find(|i| i.get("probe").and_then(|x| x.as_str()) == Some(p) && i.get("capture").and_then(|x| x.as_str()) == Some(name))
        .unwrap_or_else(|| panic!("no capture {name} of {p} in {j}"))
}

fn probe_item(j: &Json, p: &str) -> Json {
    items(j)
        .into_iter()
        .find(|i| i.get("probe").and_then(|x| x.as_str()) == Some(p) && i.get("hits").is_some())
        .unwrap_or_else(|| panic!("no probe {p} in {j}"))
}

/// Value -> count of a capture's frequent values.
fn top_counts(c: &Json) -> BTreeMap<String, u64> {
    c.get("top").unwrap().as_arr().unwrap().iter().map(|t| (t.get("value").unwrap().as_str().unwrap().to_string(), t.get("count").unwrap().as_u64().unwrap())).collect()
}

fn head_u64(j: &Json, k: &str) -> u64 {
    j.get("head").and_then(|h| h.get(k)).and_then(|v| v.as_u64()).unwrap_or_else(|| panic!("no head.{k} in {j}"))
}

fn head_str(j: &Json, k: &str) -> String {
    j.get("head").and_then(|h| h.get(k)).and_then(|v| v.as_str()).map(String::from).unwrap_or_default()
}

/// gdb runs the program with a breakpoint at `at` (and `condition` if given) printing
/// `HIT` and the printf arguments at each hit, continuing; returns the fields of each hit.
fn gdb_hits(prog: &std::path::Path, args: &[&str], at: &str, condition: Option<&str>, fmt: &str, exprs: &str) -> Vec<Vec<String>> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let script = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("gdb-exp-{}-{n}.gdb", std::process::id()));
    let mut s = String::from("set pagination off\nset debuginfod enabled off\nset confirm off\n");
    s.push_str(&format!("break {at}\n"));
    if let Some(c) = condition {
        s.push_str(&format!("condition 1 {c}\n"));
    }
    s.push_str(&format!("commands 1\nsilent\nprintf \"HIT {fmt}\\n\", {exprs}\ncontinue\nend\nrun\nquit\n"));
    std::fs::write(&script, s).unwrap();
    let mut a: Vec<String> = Vec::new();
    for x in args {
        a.push(x.to_string());
    }
    let o = Command::new("gdb").args(["-batch", "-nx", "-x"]).arg(&script).arg("--args").arg(prog).args(&a).output().expect("gdb");
    String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.strip_prefix("HIT ")).map(|l| l.split('|').map(|x| x.trim().to_string()).collect()).collect()
}

#[test]
fn counts_values_and_call_paths_match_gdb() {
    let (prog, _) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-gdb");
        l.ok(&["open", prog.to_str().unwrap(), "--", "basic"]);
        let (code, j) = l.json(&["experiment", "probe score\n  capture r->value, weight\n  backtrace 3\nstop at exit"]);
        assert_eq!(code, 0, "{j}");
        assert_eq!(head_str(&j, "reason"), "exited");
        assert_eq!(head_u64(&j, "hits"), 200);
        assert_eq!(head_u64(&j, "recorded"), 200);
        let v = capture(&j, "p1", "r->value");
        let w = capture(&j, "p1", "weight");
        if have_gdb() {
            let g = gdb_hits(&prog, &["basic"], "score", None, "%ld|%d", "r->value, weight");
            assert_eq!(g.len(), 200, "gdb saw {} hits", g.len());
            let mut want: BTreeMap<String, u64> = BTreeMap::new();
            let mut wants_w: BTreeMap<String, u64> = BTreeMap::new();
            for h in &g {
                *want.entry(h[0].clone()).or_default() += 1;
                *wants_w.entry(h[1].clone()).or_default() += 1;
            }
            assert_eq!(top_counts(&v), want, "r->value counts against gdb");
            assert_eq!(top_counts(&w), wants_w, "weight counts against gdb");
            assert_eq!(v.get("distinct").unwrap().as_u64(), Some(want.len() as u64));
            // Extremes and the (lower) median against gdb's values.
            let mut nums: Vec<i64> = g.iter().map(|h| h[0].parse().unwrap()).collect();
            let max_hit = nums.iter().position(|&x| x == 99999).unwrap() + 1;
            nums.sort();
            assert_eq!(v.get("min").unwrap().get("value").unwrap().as_str(), Some(nums[0].to_string().as_str()));
            assert_eq!(v.get("max").unwrap().get("value").unwrap().as_str(), Some("99999"));
            assert_eq!(v.get("max").unwrap().get("hit").unwrap().as_str(), Some(format!("x1.{max_hit}").as_str()));
            assert_eq!(v.get("median").unwrap().get("value").unwrap().as_str(), Some(nums[(nums.len() - 1) / 2].to_string().as_str()));
            // The rows are gdb's first hits, in order.
            let rows: Vec<Json> = items(&j).into_iter().filter(|i| i.get("row").is_some()).collect();
            for (k, r) in rows.iter().take(8).enumerate() {
                assert_eq!(r.get("values").unwrap().get("r->value").unwrap().as_str(), Some(g[k][0].as_str()), "row {k}");
            }
        }
        // 99999 at hit 138 is the outlier.
        let o = v.get("outliers").unwrap().as_arr().unwrap();
        assert_eq!(o.len(), 1, "{v}");
        assert_eq!(o[0].get("hit").unwrap().as_str(), Some("x1.138"));
        // Call paths: through from_c (100), from_a (50) and from_b (50) called by main.
        let paths: Vec<Json> = items(&j).into_iter().filter(|i| i.get("frames").and_then(|f| f.as_arr()).is_some_and(|f| !f.is_empty())).collect();
        let mut counts: Vec<u64> = paths.iter().map(|p| p.get("count").unwrap().as_u64().unwrap()).collect();
        counts.sort();
        assert_eq!(counts, vec![50, 50, 100], "{j}");
        let fns = |p: &Json| -> Vec<String> { p.get("frames").unwrap().as_arr().unwrap().iter().map(|f| f.get("fn").unwrap().as_str().unwrap().to_string()).collect() };
        let via_c = paths.iter().find(|p| p.get("count").unwrap().as_u64() == Some(100)).unwrap();
        assert_eq!(fns(via_c), vec!["from_c", "from_b", "score"]);
        // The same in text, and the journal has the summary.
        let t = l.ok(&["experiment", "show", "x1"]);
        assert!(t.has("call paths (3 frames, 3 distinct):") && t.has("×100 #3: from_c:"), "{}", t.text);
        assert!(t.has("outliers 99999 #138"), "{}", t.text);
        let jl = l.ok(&["journal"]);
        assert!(jl.has("experiment x1: 200 hits (200 recorded)"), "{}", jl.text);
        // The live viewer's stream has the experiment, with its call paths for the
        // explored-paths tree (docs/viz-protocol.md).
        let ev = std::fs::read_to_string(l.session_dir().join("events.jsonl")).unwrap();
        let x = ev.lines().filter_map(|l| Json::parse(l).ok()).find(|e| e.get("type").and_then(|t| t.as_str()) == Some("experiment")).expect("an experiment event");
        let probes = x.get("data").unwrap().get("probes").unwrap().as_arr().unwrap();
        let counts: u64 = probes[0].get("paths").unwrap().as_arr().unwrap().iter().map(|p| p.get("count").unwrap().as_u64().unwrap()).sum();
        assert_eq!(counts, 200);
        let stop = ev.lines().filter_map(|l| Json::parse(l).ok()).filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("stop")).last().unwrap();
        assert_eq!(stop.get("data").unwrap().get("reason").and_then(|r| r.as_str()), Some("exited"));
    });
}

#[test]
fn condition_matches_gdb_and_stops_leave_the_program_there() {
    let (prog, _) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-cond");
        l.ok(&["open", prog.to_str().unwrap(), "--", "basic"]);
        let (code, j) = l.json(&["experiment", "probe score; if r->value > 10; capture r->id; stop at exit"]);
        assert_eq!(code, 0, "{j}");
        let p = probe_item(&j, "p1");
        let rec = p.get("recorded").unwrap().as_u64().unwrap();
        assert_eq!(p.get("hits").unwrap().as_u64(), Some(200));
        assert_eq!(p.get("condition_false").unwrap().as_u64(), Some(200 - rec));
        if have_gdb() {
            let g = gdb_hits(&prog, &["basic"], "score", Some("r->value > 10"), "%d", "r->id");
            assert_eq!(g.len() as u64, rec, "gdb's conditional hits");
            let rows: Vec<String> = items(&j).into_iter().filter(|i| i.get("row").is_some()).map(|r| r.get("values").unwrap().get("r->id").unwrap().as_str().unwrap().to_string()).collect();
            let gi: Vec<String> = g.iter().map(|h| h[0].clone()).collect();
            assert_eq!(&rows[..8], &gi[..8]);
            assert_eq!(&rows[8..], &gi[gi.len() - 8..]);
        }
        // `stop after`: the program is left at the 5th recorded hit.
        let r = l.ok(&["experiment", "--restart", "probe score; if r->value > 10; capture r->id; stop after 5 hits"]);
        assert!(r.has("ended: stop after 5 hits") && r.has("experiment x2 stopped at p1 hit x2.5"), "{}", r.text);
        assert!(r.status_line().contains("stopped") && r.status_line().contains("probe x2.p1"), "{}", r.text);
        let (_, j) = l.json(&["experiment", "show", "x2"]);
        let last = items(&j).into_iter().filter(|i| i.get("row").is_some()).last().unwrap();
        let id5 = last.get("values").unwrap().get("r->id").unwrap().as_str().unwrap().to_string();
        assert!(l.ok(&["print", "r->id"]).has(&format!("r->id = {id5}")));
        // `stop when` from there: the program goes on and stops where it holds.
        let r = l.ok(&["experiment", "probe score; capture r->id; stop when r->id == 150"]);
        assert!(r.has("ended: stop when r->id == 150"), "{}", r.text);
        assert!(l.ok(&["print", "r->id"]).has("r->id = 150"));
        // The probes are gone: continue runs to the end.
        let c = l.ok(&["continue"]);
        assert!(c.has("exited with code 0"), "{}", c.text);
    });
}

#[test]
fn limits_shared_sites_and_run_on() {
    let (prog, _) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-limit");
        l.ok(&["open", prog.to_str().unwrap(), "--", "basic"]);
        let (code, j) = l.json(&["experiment", "probe from_a; limit 3\nprobe from_b as b; limit 2"]);
        assert_eq!(code, 0, "{j}");
        assert_eq!(head_str(&j, "reason"), "limits");
        assert_eq!(probe_item(&j, "p1").get("recorded").unwrap().as_u64(), Some(3));
        assert_eq!(probe_item(&j, "p2").get("recorded").unwrap().as_u64(), Some(2));
        // With `stop at exit` it runs on to the end once both are done.
        let (_, j) = l.json(&["experiment", "--restart", "probe from_a; limit 3\nprobe from_b; limit 2\nstop at exit"]);
        assert_eq!(head_str(&j, "reason"), "exited");
        // Two probes on one function: each sees every hit, with its own condition.
        let (_, j) = l.json(&["experiment", "--restart", "probe score; capture weight\nprobe score as ones; if weight == 1"]);
        assert_eq!(probe_item(&j, "p1").get("recorded").unwrap().as_u64(), Some(200));
        assert_eq!(probe_item(&j, "p2").get("recorded").unwrap().as_u64(), Some(50));
        assert_eq!(probe_item(&j, "p2").get("hits").unwrap().as_u64(), Some(200));
    });
}

#[test]
fn threads_are_counted() {
    let (prog, _) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-threads");
        l.ok(&["open", prog.to_str().unwrap(), "--", "threads"]);
        let (code, j) = l.json(&["experiment", "probe score; capture r->id / 1000, weight; bt 2"]);
        assert_eq!(code, 0, "{j}");
        assert_eq!(head_u64(&j, "hits"), 200);
        let th = items(&j).into_iter().find(|i| i.get("threads").is_some()).unwrap_or_else(|| panic!("{j}"));
        let th = th.get("threads").unwrap().as_arr().unwrap();
        assert_eq!(th.len(), 4, "{j}");
        assert!(th.iter().all(|t| t.get("count").unwrap().as_u64() == Some(50)));
        // The main thread is t1 when an experiment starts the program, as under `run`
        // (it got the first id before any worker hit the probe): the workers are t2-t5.
        let mut ids: Vec<String> = th.iter().map(|t| t.get("thread").unwrap().as_str().unwrap().to_string()).collect();
        ids.sort();
        assert_eq!(ids, ["t2", "t3", "t4", "t5"], "{j}");
        // Each worker k's ids are 1000 k + i: 4 values of 50 hits.
        let k = top_counts(&capture(&j, "p1", "r->id / 1000"));
        assert_eq!(k, [("0", 50), ("1", 50), ("2", 50), ("3", 50)].into_iter().map(|(a, b)| (a.to_string(), b)).collect());
        assert_eq!(top_counts(&capture(&j, "p1", "weight")).get("3"), Some(&200));
    });
}

/// A function re-entered by a tail call from a helper it tail-jumped to (as glibc 2.44's
/// free is on the first free of a thread) is one call: `guard` runs its first instruction
/// 4 times for 3 calls (gdb, as an oracle, stops 4 times), the probe counts 3 hits and
/// reports the re-entry apart. Its call paths start at `main`: frames below it are left
/// out, as `bt` hides them.
#[test]
fn a_reentry_by_a_tail_call_is_the_same_call() {
    let (prog, _) = need_bins!().clone();
    with_timeout(120, move || {
        let l = Ldb::new("exp-reenter");
        l.ok(&["open", prog.to_str().unwrap(), "--", "reenter"]);
        let (code, j) = l.json(&["experiment", "probe guard; capture *(long *)$rdi; bt 8"]);
        assert_eq!(code, 0, "{j}");
        let p = probe_item(&j, "p1");
        assert_eq!(p.get("hits").unwrap().as_u64(), Some(3), "{j}");
        assert_eq!(p.get("reentries").and_then(|x| x.as_u64()), Some(1), "{j}");
        assert_eq!(p.get("reentered_from").unwrap().to_string(), r#"["guard_init"]"#);
        assert_eq!(top_counts(&capture(&j, "p1", "*(long *)$rdi")), [("0", 1), ("1", 1), ("2", 1)].into_iter().map(|(a, b)| (a.to_string(), b)).collect());
        if have_gdb() {
            assert_eq!(gdb_hits(&prog, &["reenter"], "guard", None, "%d", "1").len(), 4, "gdb stops at every entry");
        }
        let t = l.ok(&["experiment", "show", "x1"]);
        assert!(t.has("p1 guard") && t.has(": 3 hits (and 1 re-entry by a tail call from guard_init: the same call, not counted)"), "{}", t.text);
        let paths: Vec<Json> = items(&j).into_iter().filter(|i| i.get("frames").and_then(|f| f.as_arr()).is_some_and(|f| !f.is_empty())).collect();
        assert_eq!(paths.len(), 1, "{j}");
        let fns: Vec<String> = paths[0].get("frames").unwrap().as_arr().unwrap().iter().map(|f| f.get("fn").unwrap().as_str().unwrap().to_string()).collect();
        assert_eq!(fns, ["main", "guard"], "no frames below main: {j}");
        assert!(t.has("×3 #1: main:") && !t.has("__libc_start"), "{}", t.text);
    });
}

#[test]
fn deadline_in_the_middle() {
    let (prog, _) = need_bins!().clone();
    with_timeout(120, move || {
        let l = Ldb::new("exp-deadline");
        l.ok(&["open", prog.to_str().unwrap(), "--", "slow"]);
        let t0 = Instant::now();
        let (code, j) = l.json(&["experiment", "--deadline", "1", "probe score; capture r->value"]);
        let took = t0.elapsed();
        assert_eq!(code, 0, "{j}");
        assert!(took < Duration::from_secs(4), "took {took:?}");
        assert_eq!(head_str(&j, "reason"), "deadline");
        let hits = head_u64(&j, "hits");
        assert!(hits > 50, "{hits} hits in a second");
        assert_eq!(top_counts(&capture(&j, "p1", "r->value")).len(), 7);
        let st = l.ok(&["status"]);
        assert!(st.status_line().contains("stopped") && st.status_line().contains("deadline"), "{}", st.text);
        // The probes were removed: the program runs on unobserved.
        let c = l.ok(&["continue", "--deadline", "0.3"]);
        assert!(c.has("deadline passed"), "{}", c.text);
    });
}

#[test]
fn crash_during_an_experiment() {
    let (prog, _) = need_bins!().clone();
    with_timeout(120, move || {
        let l = Ldb::new("exp-crash");
        l.ok(&["open", prog.to_str().unwrap(), "--", "crash"]);
        let r = l.ok(&["experiment", "probe from_a; capture r->id"]);
        assert!(r.has("30 hits (30 recorded)") && r.has("ended: SIGSEGV"), "{}", r.text);
        assert!(r.has("fault: write DWORD PTR [rax] = 0x0 (unmapped)"), "{}", r.text);
        assert!(r.has("max 29 #30"), "{}", r.text);
        assert!(r.status_line().contains("SIGSEGV"), "{}", r.text);
        assert!(l.ok(&["bt"]).has("main"));
    });
}

#[test]
fn show_errors_json_form_budget_and_determinism() {
    let (prog, cxx) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-show");
        l.ok(&["open", prog.to_str().unwrap(), "--", "basic"]);
        // Parse errors point at the statement; nothing runs.
        let e = l.run(&["experiment", "probe score\ncapture r->value\nstop sometimes"]);
        assert_eq!(e.code, 1);
        assert!(e.has("unknown stop condition") && e.has("  stop sometimes\n       ^^^^^^^^^"), "{}", e.text);
        assert!(e.status_line().contains("not started"), "{}", e.text);
        // An expression that compiles nowhere is refused before the program runs.
        let e = l.run(&["experiment", "probe score; capture r->nosuch"]);
        assert_eq!(e.code, 1);
        assert!(e.has("capture \"r->nosuch\" of p1 at score") && e.has("There is no member named nosuch."), "{}", e.text);
        assert!(e.status_line().contains("not started"), "{}", e.text);
        let e = l.run(&["experiment", "probe score; stop when nosuch > 1"]);
        assert_eq!(e.code, 1);
        assert!(e.has("the stop condition `nosuch > 1` cannot be evaluated"), "{}", e.text);
        // Text and JSON forms give the same tables; two runs give the same tables.
        let text = "probe score as s\n  capture r->value, r->tag\n  backtrace 2\nstop after 120 hits of s";
        let json = r#"{"probes":[{"at":"score","as":"s","capture":["r->value","r->tag"],"backtrace":2}],"stop":"after 120 hits of s"}"#;
        let (_, a) = l.json(&["experiment", text]);
        let (_, b) = l.json(&["experiment", "--restart", json]);
        let (_, c) = l.json(&["experiment", "--restart", text]);
        // Probe, capture and call-path items (rows name threads, numbered anew per run).
        let strip = |j: &Json| -> Vec<String> {
            items(j)
                .iter()
                .filter(|i| i.get("capture").is_some() || i.get("frames").is_some() || i.get("hits").is_some())
                .map(|i| i.to_string().replace("x1.", "xN.").replace("x2.", "xN.").replace("x3.", "xN."))
                .collect()
        };
        assert_eq!(head_u64(&a, "recorded"), 120);
        assert_eq!(strip(&a), strip(&b), "text and JSON forms");
        assert_eq!(strip(&a), strip(&c), "two runs");
        // One hit in full, with its call path.
        let h = l.ok(&["experiment", "show", "x1.120"]);
        assert!(h.has("x1.120: p1 (s) score") && h.has("r->value = ") && h.has("call path (2 frames, innermost first):"), "{}", h.text);
        assert!(h.has("kept as: a row of p1 (s)"), "{}", h.text);
        let e = l.run(&["experiment", "show", "x1.60"]);
        assert_eq!(e.code, 1);
        assert!(e.has("hit x1.60 was not kept"), "{}", e.text);
        let e = l.run(&["experiment", "show", "x9"]);
        assert!(e.has("no experiment x9 (kept: x1 x2 x3)"), "{}", e.text);
        // A small budget cuts the tables and gives a handle for the rest.
        let r = l.ok(&["--budget", "250", "experiment", "show", "x3"]);
        assert!(tokens(&r.text) <= 250 + 60, "{} tokens:\n{}", tokens(&r.text), r.text);
        let h = r.text.lines().find_map(|x| x.split("ldb more ").nth(1)).map(|x| x.split_whitespace().next().unwrap().to_string()).expect("a more handle");
        let m = l.ok(&["more", &h]);
        assert!(m.has("rows p1 (s)") || m.has("#120"), "{}", m.text);
        // C++: a method, a member and a std::string.
        if let Some(cxx) = &cxx {
            let l = Ldb::new("exp-cxx");
            l.ok(&["open", cxx.to_str().unwrap()]);
            let (code, j) = l.json(&["experiment", "probe Shape::area; capture w, name"]);
            assert_eq!(code, 0, "{j}");
            assert_eq!(head_u64(&j, "hits"), 60);
            let w = top_counts(&capture(&j, "p1", "w"));
            assert_eq!(w, [("1", 15), ("2", 15), ("3", 15), ("4", 15)].into_iter().map(|(a, b)| (a.to_string(), b)).collect());
            let n = top_counts(&capture(&j, "p1", "name"));
            assert_eq!(n.get("\"square\""), Some(&20), "{n:?}");
            if have_gdb() {
                let g = gdb_hits(cxx, &[], "Shape::area", None, "%d", "w");
                assert_eq!(g.len(), 60);
            }
        }
    });
}

#[test]
fn large_experiments_respect_the_budget() {
    let (prog, _) = need_bins!().clone();
    with_timeout(300, move || {
        let l = Ldb::new("exp-budget");
        l.ok(&["open", prog.to_str().unwrap(), "--", "basic"]);
        let spec = "probe score\n  capture r->id, r->value, r->tag, r->ratio, weight, r->value * weight\n  bt 4\n\
                    probe score as heavy\n  if weight == 2\n  capture r->id, r->value, r->tag, r->ratio, weight, *r\n  bt 3\n\
                    probe from_a\n  capture r->id, r->value, r->tag, r->ratio, *r, r->id % 7\n\
                    probe from_b\n  capture r->id, r->value, r->tag, r->ratio, *r, r->id % 5\n  bt 2\n\
                    probe from_c\n  capture r->id, r->value, r->tag, r->ratio, *r, r->id % 3\n\
                    probe probes.c:31\n  capture s, r->value, weight, total, counter, r->tag\n\
                    probe probes.c:37\n  capture r->id\n\
                    probe main\nstop at exit";
        let (code, full) = l.json(&["--budget", "100000", "experiment", spec]);
        assert_eq!(code, 0, "{full}");
        let n_items = items(&full).len();
        assert!(n_items > 100, "{n_items} items");
        for budget in [300usize, 500, 800, 1500, 3000] {
            for json in [false, true] {
                let mut a: Vec<String> = Vec::new();
                if json {
                    a.push("--json".into());
                }
                a.extend(["--budget".into(), budget.to_string(), "experiment".into(), "show".into(), "x1".into()]);
                let a: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
                let o = l.ok(&a);
                assert!(tokens(&o.text) <= budget, "budget {budget} json {json}: {} tokens", tokens(&o.text));
            }
        }
        // Following the handles gives every item back, in order.
        let mut seen = 0;
        let (_, mut j) = l.json(&["--budget", "400", "experiment", "show", "x1"]);
        loop {
            seen += items(&j).len().max(j.get("lines").and_then(|x| x.as_arr()).map_or(0, |a| a.len()));
            let next = j.get("more").and_then(|m| m.get("handle")).and_then(|h| h.as_str()).map(String::from);
            match next {
                Some(h) => j = l.json(&["--budget", "400", "more", &h]).1,
                None => break,
            }
        }
        assert_eq!(seen, n_items);
    });
}
