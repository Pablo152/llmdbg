//! Watchpoints, batches, calls, `set` and `find` end to end on tests/inferiors/gaps.c
//! (built here, gcc -O0, without and with PIE): watch hits against gdb's `watch -l`
//! (gdb as a test oracle only, decision D3), re-arming across `run --restart`,
//! `--read`/`--access`, a watched local's frame returning, the experiment's `probe watch`
//! with several writers and its `set` action; batches with a stop in the middle, errors,
//! the shared budget and JSON; calls returning integers, pointers, structure pointers,
//! doubles, printing, interrupted by a crash, a breakpoint and the deadline (registers
//! restored each time); `set` with C's conversion rules; `find`.

mod common;

use common::*;
use ldb_session::json::Json;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// gaps.c built without and with PIE.
fn bins() -> Option<&'static Vec<PathBuf>> {
    static B: OnceLock<Option<Vec<PathBuf>>> = OnceLock::new();
    B.get_or_init(|| {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors/gaps.c");
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-gaps-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let mut out = Vec::new();
        for (name, flags) in [("gaps", &["-fno-pie", "-no-pie"][..]), ("gaps-pie", &["-fpie", "-pie"][..])] {
            let p = dir.join(name);
            let ok = Command::new("gcc").args(["-g", "-O0", "-pthread"]).args(flags).arg("-o").arg(&p).arg(&src).status().ok()?.success();
            if ok {
                out.push(p);
            }
        }
        (!out.is_empty()).then_some(out)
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

fn get<'a>(j: &'a Json, path: &[&str]) -> &'a Json {
    let mut x = j;
    for k in path {
        x = x.get(k).unwrap_or_else(|| panic!("no {k} in {j}"));
    }
    x
}

fn gs(j: &Json, path: &[&str]) -> String {
    let v = get(j, path);
    v.as_str().map(String::from).unwrap_or_else(|| v.to_string())
}

/// A session stopped at `stop_here` (first hit) in `mode`.
fn at_stop_here(tag: &str, prog: &std::path::Path, mode: &str) -> Ldb {
    let l = Ldb::new(tag);
    l.ok(&["open", s(prog), "--", mode]);
    l.ok(&["break", "stop_here"]);
    let r = l.ok(&["run", "--deadline", "20"]);
    assert!(r.has("breakpoint b1"), "{}", r.text);
    l
}

/// One watchpoint hit: (expression, old, new, function of frame 0, its line).
type Hit = (String, String, String, String, u64);

fn ldb_hit(j: &Json) -> Option<Hit> {
    let st = get(j, &["head", "stop"]);
    if st.get("reason")?.as_str()? != "watchpoint" {
        return None;
    }
    let f0 = &j.get("frames")?.as_arr()?[0];
    Some((gs(st, &["expr"]), gs(st, &["old"]), gs(st, &["new"]), gs(f0, &["func"]), f0.get("line")?.as_u64()?))
}

/// gdb's `watch -l` hits after stopping at `stop_here`, for `exprs`.
fn gdb_hits(prog: &std::path::Path, exprs: &[&str], n: usize) -> Vec<Hit> {
    let mut c = Command::new("gdb");
    c.args(["-batch", "-nx", "-ex", "set debuginfod enabled off", "-ex", "break stop_here", "-ex", "run"]);
    for e in exprs {
        c.args(["-ex", &format!("watch -l {e}")]);
    }
    for _ in 0..n {
        c.args(["-ex", "continue"]);
    }
    c.arg(prog);
    let text = String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(rest) = l.strip_prefix("Hardware watchpoint ") else { continue };
        let Some((_, expr)) = rest.split_once(": -location ") else { continue };
        let (Some(o), Some(nv), Some(at)) = (lines.get(i + 2), lines.get(i + 3), lines.get(i + 4)) else { continue };
        let (Some(o), Some(nv)) = (o.strip_prefix("Old value = "), nv.strip_prefix("New value = ")) else { continue };
        let func = at.split(" (").next().unwrap_or("").to_string();
        let line = at.rsplit(':').next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
        out.push((expr.to_string(), o.to_string(), nv.to_string(), func, line));
    }
    out
}

#[test]
fn watch_hits_match_gdb() {
    let bins = need_bins!();
    if !have_gdb() {
        eprintln!("gdb not found: skipping");
        return;
    }
    with_timeout(240, move || {
        for prog in bins {
            let exprs = ["g_head->refs", "g_counter", "g_pair.hi"];
            let want = gdb_hits(prog, &exprs, 11);
            assert!(want.len() >= 10, "gdb gave {want:?}");
            let l = at_stop_here("watchgdb", prog, "refs");
            for e in exprs {
                l.ok(&["watch", e]);
            }
            let mut got = Vec::new();
            while got.len() < want.len() {
                let (code, j) = l.json(&["continue"]);
                assert_eq!(code, 0, "{j}");
                match ldb_hit(&j) {
                    Some(h) => got.push(h),
                    None => break,
                }
            }
            assert_eq!(got, want, "{}", prog.display());
            // The text report names the writing instruction and its line.
            let b = l.ok(&["breaks"]);
            assert!(b.has("w1 watch g_head->refs (write): 4 bytes") && b.has("hits 4"), "{}", b.text);
        }
    });
}

#[test]
fn watch_report_text_and_too_large_objects() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("watchtext", &bins[0], "refs");
        let w = l.ok(&["watch", "((struct node *)g_head)->refs"]);
        assert!(w.has("w1 watch ((struct node *)g_head)->refs (write): 4 bytes at 0x") && w.has("value 1"), "{}", w.text);
        let r = l.ok(&["continue"]);
        let lines: Vec<&str> = r.text.lines().collect();
        assert!(lines[0].starts_with("e2 watchpoint w1 (hit 1) in t1 at 0x") && lines[0].ends_with("gaps.c:43): ((struct node *)g_head)->refs changed 1 -> 2"), "{}", r.text);
        assert!(lines[0].contains(" hold ("), "{}", r.text);
        assert!(lines[1].starts_with("written by 0x") && lines[1].contains("<hold+0x") && lines[1].ends_with("gaps.c:42)"), "{}", r.text);
        assert!(r.has("f0 0x") && r.has("hold(n=0x") && r.has("f1 0x") && r.has("main("), "{}", r.text);
        assert!(r.status_line().contains("watchpoint w1 in t1"), "{}", r.text);
        // 48 bytes need 6 registers; a misaligned or partial object is split.
        let big = l.run(&["watch", "g_big"]);
        assert_eq!(big.code, 1);
        assert!(big.has("48 bytes") && big.has("needs 6 debug registers") && big.has("fix: watch one part of it"), "{}", big.text);
        let pair = l.ok(&["watch", "g_pair"]);
        assert!(pair.has("4 bytes") && pair.has("1 debug register"), "{}", pair.text);
        let nomem = l.run(&["watch", "g_counter + 1"]);
        assert!(nomem.code == 1 && nomem.has("not an object in memory"), "{}", nomem.text);
        // Deleting frees the registers.
        assert!(l.ok(&["delete", "w1", "w2"]).has("deleted w1 w2"));
        assert!(!l.ok(&["breaks"]).has("w1 watch"));
    });
}

#[test]
fn watch_survives_restart_and_reads() {
    let bins = need_bins!();
    with_timeout(180, move || {
        for prog in bins {
            let l = at_stop_here("watchrestart", prog, "refs");
            l.ok(&["watch", "g_counter"]);
            l.ok(&["watch", "g_table[3]", "--read"]);
            l.ok(&["watch", "g_pair", "--access"]);
            l.ok(&["delete", "b1"]);
            // The first stop: bump()'s g_counter++.
            let (_, j) = l.json(&["run", "--restart"]);
            let notes = j.get("notes").map(|n| n.to_string()).unwrap_or_default();
            assert!(notes.contains("watchpoint w1 (g_counter) re-armed at 0x") && notes.contains("w3 (g_pair) re-armed"), "{j}");
            assert_eq!(ldb_hit(&j).map(|h| (h.0, h.1, h.2)), Some(("g_counter".into(), "0".into(), "1".into())), "{j}");
            // Then g_table[3] += 2: the read is reported; the write after it changes the
            // value and is passed.
            let (_, j) = l.json(&["continue"]);
            let st = get(&j, &["head", "stop"]);
            assert_eq!((gs(st, &["expr"]), gs(st, &["what"]), gs(st, &["new"])), ("g_table[3]".into(), "read".into(), "0".into()), "{j}");
            assert!(gs(st, &["insn"]).contains("mov eax,DWORD PTR [rip+"), "{j}");
            let (_, j) = l.json(&["continue"]);
            assert_eq!(ldb_hit(&j).map(|h| (h.0, h.2)), Some(("g_counter".into(), "2".into())), "{j}");
            let (_, j) = l.json(&["continue"]);
            let st = get(&j, &["head", "stop"]);
            assert_eq!((gs(st, &["what"]), gs(st, &["new"]), get(st, &["passed"]).as_u64()), ("read".into(), "2".into(), Some(1)), "{j}");
            l.ok(&["delete", "w1", "w2"]);
            let r = l.ok(&["continue"]);
            assert!(r.has("g_pair changed {lo = 0, hi = 0} -> {lo = 0, hi = 3}"), "{}", r.text);
            let r = l.ok(&["continue"]);
            assert!(r.has("g_pair changed {lo = 0, hi = 3} -> {lo = 4, hi = 3}"), "{}", r.text);
            let r = l.ok(&["continue"]);
            assert!(r.has("exited with code 0"), "{}", r.text);
        }
    });
}

#[test]
fn watched_local_is_deleted_when_its_frame_returns() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("watchscope", &bins[0], "refs");
        l.ok(&["break", "local_watch"]);
        l.ok(&["continue"]);
        let w = l.ok(&["watch", "acc"]);
        assert!(w.has("[until local_watch returns]") && w.has("deleted when that frame returns"), "{}", w.text);
        // acc: 0 -> 1 -> 3 -> 6 (0 + 0 writes of the same value are passed).
        let mut seen = Vec::new();
        loop {
            let (_, j) = l.json(&["continue"]);
            let reason = gs(&j, &["head", "stop", "reason"]);
            if reason != "watchpoint" {
                assert_eq!(reason, "watchpoint-scope", "{j}");
                assert_eq!(gs(&j, &["head", "stop", "function"]), "local_watch");
                assert!(gs(&j, &["frames"]).contains("main"));
                break;
            }
            seen.push(gs(&j, &["head", "stop", "new"]));
            assert!(seen.len() < 10);
        }
        assert_eq!(seen, ["1", "3", "6"]);
        assert!(!l.ok(&["breaks"]).has("w1 watch"));
        // A frame-scoped watchpoint does not survive a restart; a process-scoped one
        // (found through a local, on the heap) neither, with a note.
        l.ok(&["delete", "all"]);
        l.ok(&["break", "hold"]);
        l.ok(&["run", "--restart"]);
        let w = l.ok(&["watch", "n->refs"]);
        assert!(w.has("[this process]"), "{}", w.text);
        let r = l.ok(&["run", "--restart"]);
        assert!(r.has("watchpoint w2 (n->refs) was deleted with the process") && r.has("ldb watch '*(int *)0x"), "{}", r.text);
    });
}

fn items(j: &Json) -> Vec<Json> {
    j.get("items").and_then(|i| i.as_arr()).map(|a| a.to_vec()).unwrap_or_default()
}

#[test]
fn experiment_watch_probe_groups_writers() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("expwatch", &bins[0], "threads");
        let (code, j) = l.json(&["experiment", "probe watch g_head->refs as refs; capture g_head->refs"]);
        assert_eq!(code, 0, "{j}");
        assert_eq!(get(&j, &["head", "hits"]).as_u64(), Some(15), "{j}");
        // Call paths, outermost first, ending in the writer: worker > hold (6), worker >
        // release (6), main > hold (1), main > release (2).
        let mut paths: Vec<(String, u64)> = Vec::new();
        for it in items(&j) {
            if let (Some(f), Some(c)) = (it.get("frames").and_then(|f| f.as_arr()), it.get("count").and_then(|c| c.as_u64())) {
                let names: Vec<String> = f.iter().filter_map(|x| x.get("fn").and_then(|v| v.as_str()).map(String::from)).collect();
                let k = names.len();
                paths.push((format!("{} > {}", names[k - 2], names[k - 1]), c));
            }
        }
        let count = |p: &str| paths.iter().filter(|x| x.0 == p).map(|x| x.1).sum::<u64>();
        assert_eq!((count("worker > hold"), count("worker > release"), count("main > hold"), count("main > release")), (6, 6, 1, 2), "{paths:?}\n{j}");
        let cap = items(&j).into_iter().find(|i| i.get("capture").is_some()).unwrap();
        assert_eq!(gs(&cap, &["min", "value"]), "0", "{cap}");
        // The text names the probe by what it watches.
        let t = l.ok(&["experiment", "show"]);
        assert!(t.has("p1 (refs) writes to g_head->refs (4 bytes at 0x") && t.has("call paths"), "{}", t.text);
    });
}

#[test]
fn experiment_set_action_emulates_a_fix() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = Ldb::new("expset");
        l.ok(&["open", s(&bins[0])]);
        let r = l.ok(&["experiment", "probe check_depth; capture depth_limit; set depth_limit = 10"]);
        assert!(r.has("depth_limit = 3 (all 1") && r.has("p1 set depth_limit = 10: written at 1 hit"), "{}", r.text);
        assert!(r.has("| depth ok: 5") && r.has("| result 6 15 0"), "{}", r.text);
        let bad = l.run(&["experiment", "probe check_depth; set nosuch = 1"]);
        assert!(bad.code == 1 && bad.has("`set nosuch = 1` of p1") && bad.has("No symbol \"nosuch\""), "{}", bad.text);
        // Kept running: the status line says the process was modified.
        l.ok(&["break", "stop_here"]);
        l.ok(&["run"]);
        let r = l.ok(&["experiment", "probe bump; set g_counter = 100; stop after 2 hits"]);
        assert!(r.status_line().contains("MODIFIED by 1 set"), "{}", r.text);
        assert_eq!(gs(&l.json(&["print", "g_counter"]).1, &["head", "value"]), "100");
    });
}

// ---------------------------------------------------------------------------
// Batches

fn batch(l: &Ldb, args: &[&str], script: &str) -> Out {
    use std::io::Write;
    let mut c = l.command(args);
    c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut ch = c.spawn().unwrap();
    ch.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    let o = ch.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&o.stderr));
    Out { code: o.status.code().unwrap_or(-1), text }
}

#[test]
fn batch_runs_commands_against_each_new_stop() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = Ldb::new("batch");
        let prog = s(&bins[0]).to_string();
        let script = format!("ldb open {prog}\nbreak hold\nrun --deadline 20\nprint n->refs  # at the first hold\ncontinue\nprint n->refs\nbt\n");
        let o = batch(&l, &["batch"], &script);
        assert_eq!(o.code, 0, "{}", o.text);
        let heads: Vec<&str> = o.text.lines().filter(|x| x.starts_with(">>> ")).collect();
        assert_eq!(heads, [format!(">>> ldb open {prog}").as_str(), ">>> ldb break hold", ">>> ldb run --deadline 20", ">>> ldb print n->refs", ">>> ldb continue", ">>> ldb print n->refs", ">>> ldb bt"], "{}", o.text);
        // The second print sees the second stop.
        let parts: Vec<&str> = o.text.split(">>> ").collect();
        assert!(parts[3].contains("e1 breakpoint b1 (hit 1)"), "{}", o.text);
        assert!(parts[4].contains("n->refs = 1"), "{}", parts[4]);
        assert!(parts[5].contains("e2 breakpoint b1 (hit 2)"), "{}", parts[5]);
        assert!(parts[6].contains("n->refs = 1") && parts[7].contains("bt t1 at e2"), "{}", o.text);
        // Status lines: when the state changed, and last.
        assert!(o.status_line().starts_with("[stopped e2 breakpoint b1"), "{}", o.text);
        assert_eq!(o.text.lines().filter(|x| x.starts_with("[stopped e1")).count(), 1, "{}", o.text);
        // Each command is in the journal.
        let jr = l.ok(&["journal", "--budget", "4000"]);
        assert!(jr.has("ldb continue -> e2 breakpoint b1 (hit 2)") && jr.has("ldb print n->refs"), "{}", jr.text);
        // Arguments as commands; `;` and `&&` separate.
        let o = l.ok(&["batch", "print g_counter; print depth_limit && print g_small"]);
        assert_eq!(o.text.matches(">>> ldb print").count(), 3, "{}", o.text);
    });
}

#[test]
fn batch_errors_budget_and_json() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("batcherr", &bins[0], "refs");
        // Stops at the first error.
        let o = l.run(&["batch", "print g_counter", "print nosuch", "print depth_limit"]);
        assert_eq!(o.code, 1, "{}", o.text);
        assert!(o.has("No symbol \"nosuch\"") && o.has(">>> batch stopped at command 2 of 3") && o.has("not run: ldb print depth_limit"), "{}", o.text);
        assert!(!o.has("depth_limit = 3"));
        assert!(o.status_line().starts_with("[stopped e1"), "{}", o.text);
        let o = l.run(&["batch", "--keep-going", "print nosuch", "print depth_limit"]);
        assert!(o.code == 1 && o.has("depth_limit = 3"), "{}", o.text);
        // A mistake anywhere runs nothing.
        let before = l.ok(&["journal", "--budget", "4000"]).text.lines().count();
        let o = l.run(&["batch", "continue", "frobnicate"]);
        assert!(o.code == 1 && o.has("line 2 (frobnicate): unknown command") && o.has("nothing was run"), "{}", o.text);
        assert!(l.ok(&["status"]).has("e1 breakpoint"));
        let o = l.run(&["batch", "print 'unterminated"]);
        assert!(o.code == 1 && o.has("not closed"), "{}", o.text);
        let _ = before;
        // One budget for the batch: a huge answer is cut, the next one is whole.
        let o = l.ok(&["--budget", "800", "batch", "disas main 300", "print depth_limit", "print g_small"]);
        assert!(o.has("more instructions not shown") && o.has("ldb more h"), "{}", o.text);
        assert!(o.has("depth_limit = 3") && o.has("g_small = 7 '\\a'"), "{}", o.text);
        assert!(tokens(&o.text) <= 900, "{} tokens:\n{}", tokens(&o.text), o.text);
        // JSON: one object with each answer.
        let (code, j) = l.json(&["batch", "print depth_limit", "bt"]);
        assert_eq!(code, 0, "{j}");
        let res = get(&j, &["results"]).as_arr().unwrap();
        assert_eq!(res.len(), 2);
        assert_eq!(gs(&res[0], &["answer", "cmd"]), "print");
        assert_eq!(gs(&res[0], &["answer", "head", "value"]), "3");
        assert_eq!(gs(&res[1], &["answer", "cmd"]), "bt");
        assert_eq!(gs(&j, &["status", "state"]), "stopped");
        assert_eq!(get(&j, &["head", "ran"]).as_u64(), Some(2));
    });
}

// ---------------------------------------------------------------------------
// Calls and set

fn regs_of(l: &Ldb) -> String {
    l.ok(&["regs"]).text.lines().skip(1).take(7).collect::<Vec<_>>().join("\n")
}

#[test]
fn call_returns_values_and_output() {
    let bins = need_bins!();
    with_timeout(120, move || {
        for prog in bins {
            let l = at_stop_here("call", prog, "refs");
            let before = regs_of(&l);
            let c = l.ok(&["call", "add(2, 40)"]);
            assert!(c.text.starts_with("call add(2, 40) = 42\n"), "{}", c.text);
            assert!(c.has("warning: the call ran the program's code") && c.status_line().contains("MODIFIED by 1 call"), "{}", c.text);
            assert_eq!(gs(&l.json(&["call", "neg_short()"]).1, &["head", "value"]), "-5");
            assert_eq!(gs(&l.json(&["call", "sum6(1, 2, 3, 4, 5, 6)"]).1, &["head", "value"]), "21");
            assert_eq!(gs(&l.json(&["call", "half(9)"]).1, &["head", "value"]), "4.5");
            assert_eq!(gs(&l.json(&["call", "count_chars(g_tag, 'e')"]).1, &["head", "value"]), "3");
            let c = l.ok(&["call", "name_of(g_head)"]);
            assert!(c.text.starts_with("call name_of(g_head) = (char *) 0x") && c.has("\"node7\""), "{}", c.text);
            let c = l.ok(&["call", "make_node(g_counter + 100)"]);
            assert!(c.text.starts_with("call make_node(g_counter + 100) = (struct node *) 0x"), "{}", c.text);
            assert!(c.has("program output during the call: 1 line") && c.has("| made node 100"), "{}", c.text);
            let hint = c.text.lines().find(|x| x.starts_with("next: ldb print '*(struct node *)0x")).unwrap_or_else(|| panic!("{}", c.text)).to_string();
            let expr = hint.split('\'').nth(1).unwrap();
            assert!(l.ok(&["print", expr]).has("key = 100, refs = 1"));
            // Registers are as before; the program runs on as if nothing happened.
            assert_eq!(regs_of(&l), before);
            assert!(l.ok(&["status"]).has("MODIFIED this process was changed by ldb set/call"));
            l.ok(&["delete", "all"]);
            let r = l.ok(&["continue"]);
            assert!(r.has("| result 6 15 1") && r.has("exited with code 0"), "{}", r.text);
        }
    });
}

#[test]
fn interrupted_calls_restore_the_thread() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("callbad", &bins[0], "refs");
        let before = regs_of(&l);
        let c = l.run(&["call", "crash_it(0)"]);
        assert_eq!(c.code, 1, "{}", c.text);
        assert!(c.has("did not return: stopped by SIGSEGV") && c.has("crash_it (") && c.has("gaps.c:64)") && c.has("(the call made by ldb)"), "{}", c.text);
        assert_eq!(regs_of(&l), before);
        l.ok(&["break", "add"]);
        let c = l.run(&["call", "add(1, 2)"]);
        assert!(c.code == 1 && c.has("stopped by breakpoint b2") && c.has("fix: ldb delete bN"), "{}", c.text);
        assert_eq!(regs_of(&l), before);
        assert!(l.ok(&["breaks"]).has("b2 add at") && l.ok(&["breaks"]).has("hits 0"));
        let t0 = Instant::now();
        let c = l.run(&["call", "spin(1)", "--deadline", "1"]);
        assert!(c.code == 1 && c.has("stopped by the deadline"), "{}", c.text);
        assert!(t0.elapsed() < Duration::from_secs(6), "{:?}", t0.elapsed());
        assert_eq!(regs_of(&l), before);
        // Refusals before anything runs.
        let r = l.run(&["call", "add(1)"]);
        assert!(r.code == 1 && r.has("add takes 2 arguments (a, b), not 1"), "{}", r.text);
        assert!(l.run(&["call", "half(1.5)"]).has("floating-point"));
        assert!(l.run(&["call", "nosuch()"]).has("no function \"nosuch\""));
        assert!(l.run(&["call", "add"]).has("cannot read \"add\" as a function call"));
        // The program still runs to its end normally.
        l.ok(&["delete", "all"]);
        let r = l.ok(&["continue"]);
        assert!(r.has("| result 6 15 1"), "{}", r.text);
        assert!(l.run(&["call", "add(1, 2)"]).has("the program is not running") || l.run(&["call", "add(1, 2)"]).has("the process is gone"));
        // At a crash: the call runs, and the crash's signal is still delivered after it.
        let l = Ldb::new("callsegv");
        l.ok(&["open", s(&bins[0]), "--", "segv"]);
        assert!(l.ok(&["run"]).has("SIGSEGV"));
        assert!(l.ok(&["call", "add(20, 22)"]).text.starts_with("call add(20, 22) = 42"));
        let r = l.ok(&["continue"]);
        assert!(r.has("killed by SIGSEGV"), "{}", r.text);
    });
}

#[test]
fn set_writes_with_c_conversions() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("set", &bins[0], "refs");
        let r = l.ok(&["set", "depth_limit = 10"]);
        assert!(r.text.starts_with("set depth_limit = 10: 3 -> 10"), "{}", r.text);
        assert!(r.status_line().contains("MODIFIED by 1 set"));
        let bad = l.run(&["set", "g_small = 300"]);
        assert!(bad.code == 1 && bad.has("300 does not fit in a 1-byte unsigned integer") && bad.has("(unsigned char)300"), "{}", bad.text);
        assert!(l.ok(&["set", "g_small = (unsigned char)300"]).has("-> 44 ','"));
        assert!(l.run(&["set", "g_head = 5"]).has("needs a cast"));
        assert!(l.ok(&["set", "g_ratio = 3"]).has("0.5 -> 3"));
        assert!(l.run(&["set", "g_ratio = 0.1"]).code == 0);
        assert!(l.ok(&["set", "g_head->refs = g_head->refs + 1"]).has("1 -> 2"));
        assert!(l.ok(&["set", "g_table[2] = -4"]).has("0 -> -4"));
        assert!(l.run(&["set", "g_table = 1"]).has("an array cannot be assigned"));
        assert!(l.run(&["set", "g_counter == 1"]).has("set needs an assignment"));
        assert!(l.ok(&["set", "$rax = 0x1234"]).has("-> 0x1234"));
        assert!(l.ok(&["regs"]).has("rax 0x1234"));
        // The fix shows in the program's output.
        l.ok(&["delete", "all"]);
        let r = l.ok(&["continue"]);
        assert!(r.has("| depth ok: 5"), "{}", r.text);
    });
}

// ---------------------------------------------------------------------------
// find

#[test]
fn find_searches_bounded_ranges() {
    let bins = need_bins!();
    with_timeout(120, move || {
        let l = at_stop_here("find", &bins[0], "refs");
        let (_, j) = l.json(&["print", "&g_stats[2]"]);
        let want = gs(&j, &["head", "value"]);
        let want = want.split_whitespace().find(|w| w.starts_with("0x")).unwrap().to_string();
        let (code, j) = l.json(&["find", "0x5eed1234", "in", "gaps"]);
        assert_eq!(code, 0, "{j}");
        let m = get(&j, &["matches"]).as_arr().unwrap();
        assert_eq!(m.len(), 1, "{j}");
        assert_eq!(gs(&m[0], &["addr"]), want);
        assert_eq!(gs(&m[0], &["ann", "sym"]), "g_stats+0x10");
        let t = l.ok(&["find", "0x5eed1234", "in", "gaps"]);
        assert!(t.has(&format!("{want} g_stats+0x10 (data rw-)")) && t.has("next: ldb watch '*(int *)"), "{}", t.text);
        let t = l.ok(&["find", "\"needle-in\"", "in", "gaps"]);
        assert!(t.has("1 match"), "{}", t.text);
        // The node's key (7) is the first word of its heap block.
        let head = gs(&l.json(&["print", "g_head"]).1, &["head", "value"]);
        let t = l.ok(&["find", "7", "in", "[heap]"]);
        assert!(head.contains(t.text.lines().nth(1).unwrap().split(' ').next().unwrap()), "{head}\n{}", t.text);
        assert!(l.ok(&["find", "bytes:6e 6f 64 65 37", "in", "heap"]).has("1 match"));
        // Bounded only.
        let e = l.run(&["find", "42"]);
        assert!(e.code == 1 && e.has("needs a bounded range") && e.has("ldb modules"), "{}", e.text);
        let e = l.run(&["find", "42", "0x400000", "0x40000000"]);
        assert!(e.code == 1 && e.has("over the limit"), "{}", e.text);
        let e = l.run(&["find", "1", "in", "nosuch.so"]);
        assert!(e.code == 1 && e.has("no mapping named"), "{}", e.text);
        // Many matches are cut by the budget with a handle.
        let t = l.ok(&["--budget", "200", "find", "0", "in", "libc.so.6", "--size", "8"]);
        assert!(t.has("more matches not shown") && t.has("ldb more h"), "{}", t.text);
    });
}
