//! Attaching to a running multi-threaded process, and detaching so it runs on normally.

mod common;

use common::*;
use ldb_target::{Error, StopEvent, Target};
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Victim {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Victim {
    fn start(exe: &std::path::Path) -> Victim {
        let mut child = Command::new(exe).arg("attach").stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert!(line.starts_with("ready"), "{line}");
        Victim { child, out }
    }

    fn pid(&self) -> i32 {
        self.child.id() as i32
    }

    /// The (line number, ticks) of the next "tick" line.
    fn next_tick(&mut self) -> (u64, u64) {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Vec<u64> = line.split_whitespace().skip(1).map(|x| x.parse().unwrap()).collect();
        assert_eq!(v.len(), 2, "{line:?}");
        (v[0], v[1])
    }

    /// The process keeps printing ticks with increasing counters for a while.
    fn assert_alive_and_running(&mut self) {
        let (n0, t0) = self.next_tick();
        let mut last = (n0, t0);
        for _ in 0..20 {
            let (n, t) = self.next_tick();
            assert_eq!(n, last.0 + 1);
            assert!(t >= last.1);
            last = (n, t);
        }
        assert!(last.1 > t0, "ticker threads make progress");
        assert!(self.child.try_wait().unwrap().is_none(), "still running");
        let st: Vec<char> = thread_states(self.pid()).into_iter().filter_map(|x| x.1).collect();
        assert!(st.iter().all(|s| !matches!(s, 't' | 'T' | 'Z')), "{st:?}");
    }
}

impl Drop for Victim {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn attach_breakpoint_detach() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let mut v = Victim::start(&exe);
        let tick = sym(&exe, "tick_fn");
        for round in 0..3 {
            let mut t = Target::attach(v.pid()).unwrap();
            assert!(!t.launched());
            let th = t.threads().unwrap();
            assert_eq!(th.len(), 5, "{th:?}");
            assert!(th.iter().all(|x| x.state == 't'), "{th:?}");
            assert!(all_traced_stopped(v.pid()));
            let id = t.insert_breakpoint(tick).unwrap();
            let mut tids = std::collections::BTreeSet::new();
            for _ in 0..20 {
                match resume(&mut t) {
                    StopEvent::Breakpoint { tid, id: b, .. } => {
                        assert_eq!(b, id);
                        assert_ne!(tid, v.pid(), "only the ticker threads call tick_fn");
                        tids.insert(tid);
                    }
                    e => panic!("{e:?}"),
                }
            }
            assert!(!tids.is_empty());
            // Detach right after a hit: other threads' hits may be queued; they must not
            // turn into stray SIGTRAPs once the breakpoint is gone.
            if round == 0 {
                t.detach().unwrap();
            } else {
                drop(t); // detaches too
            }
            v.assert_alive_and_running();
        }
    });
}

#[test]
fn attach_deadline_and_watch() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let mut v = Victim::start(&exe);
        let mut t = Target::attach(v.pid()).unwrap();
        // Runs freely (no breakpoints): deadline stops it again.
        let start = Instant::now();
        match t.resume(start + Duration::from_millis(200)).unwrap() {
            StopEvent::DeadlineExpired { unresponsive } => assert!(unresponsive.is_empty()),
            e => panic!("{e:?}"),
        }
        assert!(all_traced_stopped(v.pid()));
        // A watchpoint on `ticks` (written by every ticker thread).
        let w = t.insert_watchpoint(sym(&exe, "ticks"), 8, ldb_target::WatchKind::Write).unwrap();
        match resume(&mut t) {
            StopEvent::Watchpoint { id, .. } => assert_eq!(id, w),
            e => panic!("{e:?}"),
        }
        t.detach().unwrap();
        v.assert_alive_and_running();
        // Debug registers were cleared: a new attach sees DR7 = 0 on every thread.
        let t = Target::attach(v.pid()).unwrap();
        for tid in t.tids().unwrap() {
            assert_eq!(t.debug_reg(tid, 7).unwrap(), 0);
        }
        t.detach().unwrap();
        v.assert_alive_and_running();
    });
}

#[test]
fn attach_errors() {
    with_timeout(60, || {
        // No such process.
        assert!(matches!(Target::attach(0x3fff_fff0), Err(Error::Sys { .. })));
        // Our own process cannot be traced by one of its threads.
        assert!(Target::attach(std::process::id() as i32).is_err());
    });
}
