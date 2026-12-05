//! The daemon and the output contract end to end: lifecycle (survives the client, closes,
//! kills its inferior, stale sockets), concurrent clients (read-only commands during a run,
//! busy errors, interrupt, wait), errors that name the fix, stable and stale identifiers,
//! the token budget with recursion collapsed and `more`, the journal, and JSON for every
//! command (our parser and Python's).

mod common;

use common::*;
use ldb_session::json::Json;
use std::process::Command;
use std::time::{Duration, Instant};

fn python_parses(s: &str) -> bool {
    let mut c = match Command::new("python3")
        .args(["-c", "import json,sys; json.load(sys.stdin)"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return true, // no python: our parser has checked it
    };
    use std::io::Write;
    c.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    c.wait().unwrap().success()
}

fn session_id_of(pid: i32) -> Option<i32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    rest.split(' ').nth(3)?.parse().ok()
}

#[test]
fn daemon_survives_the_client_and_close_kills_the_inferior() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("life");
        let o = l.ok(&["open", p.path.to_str().unwrap(), "--", "loop"]);
        assert!(o.has("not started"), "{}", o.text);
        let d = l.daemon_pid().expect("daemon pid file");
        assert!(alive(d));
        // The daemon leads its own session (setsid), away from the client's.
        assert_eq!(session_id_of(d), Some(d));
        // The client has exited; the daemon still answers with the state.
        let st = l.ok(&["status"]);
        assert!(st.has("not started"), "{}", st.text);
        l.ok(&["run", "--deadline", "0.5"]);
        let ip = l.inferior_pid().unwrap() as i32;
        assert!(alive(ip));
        let c = l.ok(&["close"]);
        assert!(c.has(&format!("killed pid {ip}")), "{}", c.text);
        let t = Instant::now();
        while (alive(d) || alive(ip)) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(d), "daemon still alive after close");
        assert!(!alive(ip), "inferior still alive after close");
        assert!(!l.session_dir().join("sock").exists());
        // Without a daemon, status and the journal still answer (and start nothing).
        let st = l.run(&["status"]);
        assert!(st.has("has no daemon"), "{}", st.text);
        let j = l.ok(&["journal"]);
        assert!(j.has("ldb run --deadline 0.5") && j.has("ldb close"), "{}", j.text);
        assert!(l.daemon_pid().is_none());
    });
}

#[test]
fn stale_socket_is_detected_and_cleaned() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("stale");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "loop"]);
        l.ok(&["run", "--deadline", "0.2"]);
        let d = l.daemon_pid().unwrap();
        let ip = l.inferior_pid().unwrap() as i32;
        ldb_sys::kill(d, ldb_sys::SIGKILL).unwrap();
        let t = Instant::now();
        while (alive(d) || alive(ip)) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(ip), "the inferior dies with its daemon (PTRACE_O_EXITKILL)");
        assert!(l.session_dir().join("sock").exists(), "the crashed daemon left its socket");
        let o = l.ok(&["open", p.path.to_str().unwrap(), "--", "exit", "3"]);
        assert!(o.has("removed a stale socket"), "{}", o.text);
        let r = l.ok(&["run"]);
        assert!(r.has("exited with code 3"), "{}", r.text);
        assert_ne!(l.daemon_pid(), Some(d));
    });
}

#[test]
fn sigterm_kills_the_inferior() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("term");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "loop"]);
        l.ok(&["run", "--deadline", "0.2"]);
        let d = l.daemon_pid().unwrap();
        let ip = l.inferior_pid().unwrap() as i32;
        ldb_sys::kill(d, ldb_sys::SIGTERM).unwrap();
        let t = Instant::now();
        while (alive(d) || alive(ip)) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(d) && !alive(ip));
        assert!(!l.session_dir().join("sock").exists(), "socket removed on SIGTERM");
    });
}

#[test]
fn concurrent_clients_during_a_run() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("conc");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "threads", "3"]);
        // 1 s: the 3 workers exist by then even on a loaded machine (with 0.5 s they once
        // did not, while the whole suite ran).
        let r = l.ok(&["run", "--deadline", "1"]);
        assert!(r.has("all 4 threads stopped"), "{}", r.text);
        // Client A waits in a long continue.
        let a = l.command(&["continue", "--deadline", "20"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // Client B: read-only commands answer at once, from the last stop.
        let t = Instant::now();
        let bt = l.ok(&["bt", "--thread", "t2"]);
        assert!(t.elapsed() < Duration::from_secs(2), "bt waited for the run: {:?}", t.elapsed());
        assert!(bt.has("worker (") && bt.has("the target is running"), "{}", bt.text);
        let th = l.ok(&["threads"]);
        assert!(th.has("t4"), "{}", th.text);
        let st = l.ok(&["status"]);
        assert!(st.status_line().starts_with("[busy: `continue --deadline 20` running"), "{}", st.text);
        // A second control command is refused, naming the running one.
        let b = l.run(&["break", "add"]);
        assert_eq!(b.code, 1);
        assert!(b.has("busy: `ldb continue --deadline 20` is running") && b.has("fix: ldb wait"), "{}", b.text);
        // Memory cannot be read while running.
        let m = l.run(&["mem", "$rsp", "16"]);
        assert_eq!(m.code, 1, "{}", m.text);
        // Interrupt it; A returns with every thread stopped; wait reports the same stop.
        let t = Instant::now();
        l.ok(&["interrupt"]);
        let out = a.wait_with_output().unwrap();
        assert!(t.elapsed() < Duration::from_secs(5));
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(text.contains("e2 interrupted after") && text.contains("all 4 threads stopped"), "{text}");
        let w = l.ok(&["wait"]);
        assert!(w.has("e2 interrupted after"), "{}", w.text);
        // And a control command works again.
        l.ok(&["break", "add"]);
    });
}

#[test]
fn errors_name_the_fix_and_exit_codes() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("errors");
        let e = l.run(&["bt"]);
        assert_eq!(e.code, 1);
        assert!(e.has("error: no program is loaded") && e.has("fix: ldb open"), "{}", e.text);
        let e = l.run(&["frobnicate"]);
        assert_eq!(e.code, 1);
        assert!(e.has("unknown command") && e.has("fix: ldb help"), "{}", e.text);
        let e = l.run(&["bt", "--bogus"]);
        assert!(e.has("unknown option --bogus") && e.has("--thread"), "{}", e.text);
        l.ok(&["open", p.path.to_str().unwrap(), "--", "segv"]);
        let e = l.run(&["regs"]);
        assert!(e.has("the program is not running") && e.has("fix: ldb run"), "{}", e.text);
        let e = l.run(&["continue"]);
        assert!(e.has("fix: ldb run"), "{}", e.text);
        l.ok(&["run"]);
        let e = l.run(&["run"]);
        assert!(e.has("already running") && e.has("ldb run --restart"), "{}", e.text);
        let e = l.run(&["more", "h999"]);
        assert_eq!(e.code, 1);
        let e = l.run(&["bt", "--thread", "t9"]);
        assert!(e.has("no thread t9") && e.has("fix: ldb threads"), "{}", e.text);
        let e = l.run(&["print", "no_such_variable"]);
        assert!(e.has("No symbol \"no_such_variable\" in current context.") && e.has("fix: ldb locals"), "{}", e.text);
        // JSON errors carry the same.
        let (code, j) = l.json(&["frame", "f99"]);
        assert_eq!(code, 1);
        assert!(j.get("error").unwrap().get("fix").is_some(), "{j}");
        // The daemon unreachable: exit code 2.
        let o = Command::new(env!("CARGO_BIN_EXE_ldb"))
            .args(["--session", "nodaemon", "bt"])
            .env("LDB_DIR", base_dir())
            .env("LDB_DAEMON", "/nonexistent/ldbd")
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2), "{}", String::from_utf8_lossy(&o.stdout));
    });
}

#[test]
fn frame_ids_are_scoped_to_their_stop() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("frames");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "3"]);
        l.ok(&["break", "add"]);
        l.ok(&["run"]);
        let r = l.ok(&["regs", "--frame", "e1.f1"]);
        assert!(r.has("regs e1.f1") && r.has("target_fn"), "{}", r.text);
        let f = l.ok(&["frame", "f1"]);
        assert!(f.has("frame e1.f1") && f.has(">   25 |"), "source line shown: {}", f.text);
        l.ok(&["continue"]);
        let e = l.run(&["regs", "--frame", "e1.f1"]);
        assert_eq!(e.code, 1);
        assert!(e.has("belongs to stop e1") && e.has("moved on to e2"), "{}", e.text);
        l.ok(&["regs", "--frame", "e2.f1"]);
    });
}

#[test]
fn deep_recursion_fits_the_budget() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("budget");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "recurse", "5000"]);
            let r = l.ok(&["run"]);
            assert!(tokens(&r.text) <= 1500, "{}", r.text);
            for budget in [1500usize, 300, 120] {
                let b = l.ok(&["bt", "--budget", &budget.to_string()]);
                assert!(tokens(&b.text) <= budget, "{} tokens > {budget}:\n{}", tokens(&b.text), b.text);
                if budget >= 300 {
                    assert!(b.has("(recursion)") && b.has("repeating"), "{}", b.text);
                } else {
                    assert!(b.has("not shown") && b.has("ldb more h"), "{}", b.text);
                }
                if budget == 1500 && !p.optimized {
                    assert!(b.has(" main"), "the outer frames are visible: {}", b.text);
                }
            }
            // The collapsed frames come back through their handle, page by page.
            let b = l.ok(&["bt"]);
            let h = b.text.split("ldb more ").nth(1).unwrap().split_whitespace().next().unwrap().to_string();
            let page = l.ok(&["more", &h]);
            assert!(tokens(&page.text) <= 1500 && page.has("recurse ("), "{}", page.text);
            let mut seen = page.text.lines().filter(|x| x.starts_with('f')).count();
            let mut next = page.text.split("ldb more ").nth(1).map(|x| x.split_whitespace().next().unwrap().to_string());
            let mut pages = 1;
            while let Some(h) = next {
                let pg = l.ok(&["more", &h, "--budget", "20000"]);
                seen += pg.text.lines().filter(|x| x.starts_with('f')).count();
                next = pg.text.split("ldb more ").nth(1).map(|x| x.split_whitespace().next().unwrap().to_string());
                pages += 1;
                assert!(pages < 100);
            }
            let (_, j) = l.json(&["bt"]);
            let rep = j.get("frames").unwrap().as_arr().unwrap().iter().find_map(|f| f.get("frames").and_then(|n| n.as_u64())).unwrap();
            assert_eq!(seen as u64, rep, "{}: every collapsed frame is listed once", p.label);
        });
    });
}

#[test]
fn json_for_every_command() {
    let inf = need_inferiors!();
    let p = inf.progs.iter().find(|p| p.optimized).unwrap_or(&inf.progs[0]).clone();
    with_timeout(300, move || {
        let l = Ldb::new("json");
        let cmds: Vec<Vec<String>> = [
            vec!["help"],
            vec!["help", "bt"],
            vec!["status"],
            vec!["open", p.path.to_str().unwrap(), "--", "bp", "3"],
            vec!["break", "target_fn"],
            vec!["break", "prog.c:23"],
            vec!["tbreak", "main"],
            vec!["breaks"],
            vec!["info", "target_fn"],
            vec!["run"],
            vec!["continue"],
            vec!["bt"],
            vec!["bt", "--full"],
            vec!["frame", "f0"],
            vec!["regs"],
            vec!["regs", "--frame", "f1"],
            vec!["mem", "$rsp", "48"],
            vec!["mem", "counter", "8"],
            vec!["threads"],
            vec!["info", "$pc"],
            vec!["disas", "$pc", "5"],
            vec!["modules"],
            vec!["output"],
            vec!["note", "checking \"json\" output\twith escapes"],
            vec!["stepi", "2"],
            vec!["finish"],
            vec!["until", "add"],
            vec!["delete", "b1"],
            vec!["more", "h1"],
            vec!["args"],
            vec!["journal"],
            vec!["kill"],
            vec!["status"],
        ]
        .iter()
        .map(|v| v.iter().map(|s| s.to_string()).collect())
        .collect();
        for c in &cmds {
            let args: Vec<&str> = c.iter().map(|s| s.as_str()).collect();
            let mut a = vec!["--json"];
            a.extend_from_slice(&args);
            let o = l.run(&a);
            let j = Json::parse(&o.text).unwrap_or_else(|e| panic!("{c:?}: not JSON ({e}):\n{}", o.text));
            assert!(python_parses(&o.text), "{c:?}: python rejects:\n{}", o.text);
            assert!(j.get("status").is_some(), "{c:?}: no status: {}", o.text);
            assert_eq!(j.get("ok").and_then(|x| x.as_bool()), Some(o.code == 0), "{c:?}: {}", o.text);
            assert_eq!(o.text.lines().count(), 1, "{c:?}: one line");
        }
        // Text and JSON carry the same frames.
        l.ok(&["run"]);
        let t = l.ok(&["bt", "--budget", "100000"]);
        let (_, j) = l.json(&["bt", "--budget", "100000"]);
        let frames = j.get("frames").unwrap().as_arr().unwrap();
        let lines: Vec<&str> = t.text.lines().filter(|x| x.starts_with('f')).collect();
        assert_eq!(lines.len(), frames.len());
        for (line, f) in lines.iter().zip(frames) {
            let func = f.get("func").unwrap().as_str().unwrap();
            let pc = f.get("pc").unwrap().as_str().unwrap();
            assert!(line.contains(func) && line.contains(pc), "{line} vs {f}");
            if let (Some(file), Some(n)) = (f.get("file").and_then(|x| x.as_str()), f.get("line").and_then(|x| x.as_u64())) {
                assert!(line.contains(&format!("{file}:{n}")), "{line} vs {f}");
            }
        }
    });
}

#[test]
fn journal_records_commands_and_notes() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("journal");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "segv"]);
        l.ok(&["run"]);
        l.ok(&["note", "the", "crash", "is", "a", "null", "list", "walk", "--", "see", "walk()"]);
        l.ok(&["bt"]);
        let j = l.ok(&["journal"]);
        assert!(j.has("note: the crash is a null list walk -- see walk()"), "{}", j.text);
        assert!(j.has("ldb run -> e1 SIGSEGV"), "{}", j.text);
        // The file itself is JSON lines.
        let file = std::fs::read_to_string(l.session_dir().join("journal.jsonl")).unwrap();
        for line in file.lines() {
            let e = Json::parse(line).unwrap();
            assert!(e.get("seq").is_some());
        }
        // A small budget keeps the newest entries and points at the rest.
        for i in 0..30 {
            l.ok(&["note", &format!("filler note number {i} with some words to take space")]);
        }
        let small = l.ok(&["journal", "--budget", "200"]);
        assert!(tokens(&small.text) <= 200, "{}", small.text);
        assert!(small.has("filler note number 29") && small.has("earlier entries not shown"), "{}", small.text);
    });
}
