//! Execution control end to end: breakpoints by function, address and file:line, hit
//! counts, temporary breakpoints, pending breakpoints in a shared library, finish, stepi,
//! until, deadlines on an infinite loop, threads.

mod common;

use common::*;
use std::time::{Duration, Instant};

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

fn head_str(j: &ldb_session::json::Json, path: &[&str]) -> Option<String> {
    let mut cur = j.get("head")?;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str().map(String::from)
}

/// Every thread of `pid` is in a tracing stop.
fn all_stopped(pid: i64) -> bool {
    let Ok(rd) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return false };
    let mut n = 0;
    for e in rd.flatten() {
        let s = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        let st = s.rfind(')').and_then(|i| s[i + 2..].chars().next());
        if st != Some('t') {
            return false;
        }
        n += 1;
    }
    n > 0
}

#[test]
fn breakpoints_hit_counts_and_temporary() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("bp");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "4"]);
            let b1 = l.ok(&["break", "target_fn"]);
            assert!(b1.has("b1 target_fn at "), "{}: {}", p.label, b1.text);
            l.ok(&["tbreak", "main"]);
            let r = l.ok(&["run"]);
            assert!(r.has("breakpoint b2 (hit 1)") && r.has("temporary b2 deleted"), "{}: {}", p.label, r.text);
            for hit in 1..=4 {
                let c = l.ok(&["continue"]);
                assert!(c.has(&format!("breakpoint b1 (hit {hit})")), "{}: {}", p.label, c.text);
                assert!(c.has(" target_fn ("), "{}: {}", p.label, c.text);
            }
            let br = l.ok(&["breaks"]);
            assert!(br.has("hits 4") && !br.has("b2 "), "{}: {}", p.label, br.text);
            let (_, j) = l.json(&["breaks"]);
            let bps = j.get("breakpoints").unwrap().as_arr().unwrap();
            assert_eq!(bps.len(), 1);
            assert_eq!(bps[0].get("hits").unwrap().as_u64(), Some(4));
            let end = l.ok(&["continue"]);
            assert!(end.has("exited with code 0"), "{}: {}", p.label, end.text);
            assert!(end.has("| total 406"), "program output in the report: {}", end.text);
            // Breakpoints survive into the next run.
            let again = l.ok(&["run"]);
            assert!(again.has("breakpoint b1 (hit 5)"), "{}: {}", p.label, again.text);
        });
    });
}

#[test]
fn breakpoint_by_address_and_file_line() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("bp-addr");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "2"]);
            // Line 25 is target_fn's body (one line).
            let b = l.ok(&["break", "prog.c:25"]);
            assert!(b.has("b1 prog.c:25"), "{}", b.text);
            let r = l.ok(&["run"]);
            assert!(r.has("breakpoint b1 (hit 1)") && r.has("prog.c:25"), "{}: {}", p.label, r.text);
            let (_, j) = l.json(&["status"]);
            let pc = j.get("status").unwrap().get("pid").is_some();
            assert!(pc);
            // An address breakpoint at `add`'s entry, from `info add`.
            let (_, info) = l.json(&["info", "add"]);
            let a = info.get("head").and_then(|h| h.get("addr")).and_then(|x| x.as_str()).map(String::from).or_else(|| {
                info.get("matches").and_then(|m| m.as_arr()).and_then(|m| m.first()).and_then(|m| m.get("addr")).and_then(|x| x.as_str()).map(String::from)
            });
            let a = a.unwrap_or_else(|| panic!("{info}"));
            l.ok(&["delete", "b1"]);
            let b2 = l.ok(&["break", &format!("*{a}")]);
            assert!(b2.has("b2 *0x"), "{}", b2.text);
            let c = l.ok(&["continue"]);
            assert!(c.has("breakpoint b2 (hit 1)"), "{}: {}", p.label, c.text);
            let (_, regs) = l.json(&["regs"]);
            let rip = regs.get("registers").unwrap().as_arr().unwrap().iter().find_map(|r| r.get("rip")).unwrap().as_str().unwrap().to_string();
            assert_eq!(hex(&rip), hex(&a), "{}", p.label);
            // A line with no code moves to the next line that has code.
            // (Line 80 declares an array inside main; a line between two functions gets no
            // location at all, as in gdb.)
            let b3 = l.ok(&["break", "prog.c:80"]);
            if !p.optimized {
                assert!(b3.has("line 80 has no code; using 81"), "{}", b3.text);
            }
            assert!(b3.has("b3 prog.c:80") && b3.has(" at 0x"), "{}", b3.text);
        });
    });
}

#[test]
fn finish_returns_to_the_caller() {
    let inf = need_inferiors!();
    let progs: Vec<Prog> = inf.progs.iter().filter(|p| !p.optimized).cloned().collect();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("finish");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "3"]);
            l.ok(&["break", "add"]);
            l.ok(&["run"]);
            let f = l.ok(&["finish"]);
            assert!(f.has("returned from add") && f.has("target_fn ("), "{}: {}", p.label, f.text);
            assert!(f.has("rax=0x64"), "add(0, 100) = 100: {}", f.text);
            let (_, bt) = l.json(&["bt"]);
            let frames = bt.get("frames").unwrap().as_arr().unwrap();
            assert_eq!(frames[0].get("func").unwrap().as_str(), Some("target_fn"));
            let f2 = l.ok(&["finish"]);
            assert!(f2.has("returned from target_fn") && f2.has("main ("), "{}", f2.text);
            // finish of an outer frame: --frame f1 from add returns to main.
            l.ok(&["continue"]);
            let f3 = l.ok(&["finish", "--frame", "f1"]);
            assert!(f3.has("returned from target_fn") && f3.has("main ("), "{}", f3.text);
        });
    });
}

#[test]
fn stepi_counts_instructions() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("stepi");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "1"]);
            l.ok(&["break", "*add"]);
            l.ok(&["run"]);
            let pc0 = {
                let (_, d) = l.json(&["disas", "$pc", "4"]);
                d.get("instructions").unwrap().as_arr().unwrap().iter().map(|i| (hex(i.get("addr").unwrap().as_str().unwrap()), i.get("len").unwrap().as_u64().unwrap(), i.get("flow").unwrap().as_str().unwrap().to_string())).collect::<Vec<_>>()
            };
            // Step over instructions that do not branch and check the pc each time.
            let mut expect = pc0[0].0;
            for (addr, len, flow) in pc0.iter().take(3) {
                assert_eq!(*addr, expect, "{}", p.label);
                if flow != "seq" {
                    break;
                }
                let (_, s) = l.json(&["stepi"]);
                assert_eq!(s.get("head").unwrap().get("stop").unwrap().get("steps").unwrap().as_u64(), Some(1));
                expect = addr + len;
                let pc = hex(&head_str(&s, &["pc"]).unwrap());
                assert_eq!(pc, expect, "{}: stepi from {addr:#x}", p.label);
            }
            let s = l.ok(&["stepi", "3"]);
            assert!(s.has("stepped 3 instructions"), "{}", s.text);
            assert!(s.has("next instruction:"), "{}", s.text);
        });
    });
}

#[test]
fn until_runs_to_a_location() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("until");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "2"]);
        l.ok(&["tbreak", "main"]);
        l.ok(&["run"]);
        let u = l.ok(&["until", "add"]);
        assert!(u.has("reached the until location") && u.has(" add ("), "{}", u.text);
    });
}

/// A pending breakpoint in a library resolves when the library loads.
#[test]
fn breakpoint_in_shared_library() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("lib");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "lib", "5"]);
            let b = l.ok(&["break", "lib_compute"]);
            assert!(b.has("pending"), "{}", b.text);
            let r = l.ok(&["run"]);
            assert!(r.has("breakpoint b1 (hit 1)") && r.has(" lib_compute (") && r.has("libdemo.c:5)"), "{}: {}", p.label, r.text);
            let bt = l.ok(&["bt"]);
            assert!(bt.has("f0 ") && bt.has("lib_compute") && bt.has(" main"), "{}", bt.text);
            let m = l.ok(&["modules"]);
            assert!(m.has("libdemo.so") && m.has("libc.so.6"), "{}", m.text);
            let f = l.ok(&["finish"]);
            assert!(f.has("rax=0xb"), "lib_compute(5) = 11: {}", f.text);
        });
    });
}

#[test]
fn deadline_stops_an_infinite_loop() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("loop");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "loop"]);
            let t = Instant::now();
            let r = l.ok(&["run", "--deadline", "1"]);
            let took = t.elapsed();
            assert!(took >= Duration::from_secs(1) && took < Duration::from_secs(4), "{took:?}");
            assert!(r.has("deadline passed after") && r.has("all 1 thread stopped"), "{}", r.text);
            assert!(r.has("spin_forever"), "{}", r.text);
            let pid = l.inferior_pid().unwrap();
            assert!(all_stopped(pid), "threads not stopped");
            let t = Instant::now();
            let c = l.ok(&["continue", "--deadline", "0.3"]);
            assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
            assert!(c.has("e2 deadline passed"), "{}", c.text);
            assert!(all_stopped(pid));
        });
    });
}

#[test]
fn threads_have_stable_ids() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("threads");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "threads", "4"]);
            let r = l.ok(&["run", "--deadline", "1"]);
            assert!(r.has("all 5 threads stopped"), "{}", r.text);
            let pid = l.inferior_pid().unwrap();
            assert!(all_stopped(pid));
            let (_, t1) = l.json(&["threads"]);
            let ids = |j: &ldb_session::json::Json| -> Vec<(String, i64)> {
                j.get("threads").unwrap().as_arr().unwrap().iter().map(|t| (t.get("id").unwrap().as_str().unwrap().to_string(), t.get("tid").unwrap().as_i64().unwrap())).collect()
            };
            let a = ids(&t1);
            assert_eq!(a.len(), 5);
            assert_eq!(a.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["t1", "t2", "t3", "t4", "t5"]);
            let bt = l.ok(&["bt", "--thread", "t3"]);
            assert!(bt.has("t3.f0 ") && bt.has("worker"), "{}", bt.text);
            l.ok(&["continue", "--deadline", "0.5"]);
            let (_, t2) = l.json(&["threads"]);
            assert_eq!(ids(&t2), a, "thread ids changed across a continue");
            // A frame of t3 by id, at this stop.
            let fr = l.ok(&["regs", "--frame", "t3.f0"]);
            assert!(fr.has("regs e2.t3.f0"), "{}", fr.text);
        });
    });
}
