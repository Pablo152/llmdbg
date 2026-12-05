//! Multi-threaded behaviour: concurrent breakpoint hits, thread storms, blocked threads,
//! deadlines, zombie leaders, stress.

mod common;

use common::*;
use ldb_target::{EventOptions, StopEvent, Target};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// N-7 asks for deadline + 1 s; the tests allow more because other test suites may be
/// saturating every core. Measured latencies are printed.
const DEADLINE_SLACK: Duration = Duration::from_secs(5);

/// `threads` threads each call thread_hit(idx, j) for j in 0..iters. Every hit must be
/// reported exactly once and in program order per thread.
fn concurrent_hits(exe: &std::path::Path, threads: usize, iters: u64) -> usize {
    let f = sym(exe, "thread_hit");
    let mut t = launch(exe, &["threads", &threads.to_string(), &iters.to_string()]);
    let id = t.insert_breakpoint(f).unwrap();
    let mut next: BTreeMap<u64, u64> = BTreeMap::new();
    let mut max_queued = 0;
    let mut tids = std::collections::BTreeSet::new();
    loop {
        match resume(&mut t) {
            StopEvent::Breakpoint { tid, id: b, addr } => {
                assert_eq!((b, addr), (id, f));
                let r = t.regs(tid).unwrap();
                assert_eq!(r.rip, f);
                let (idx, j) = (r.rdi, r.rsi);
                let want = next.entry(idx).or_insert(0);
                assert_eq!(j, *want, "thread {idx}: hit {j} reported, expected {want}");
                *want += 1;
                tids.insert(tid);
                max_queued = max_queued.max(t.queued_events().unwrap());
            }
            StopEvent::Exited { code } => {
                assert_eq!(code, 0, "the inferior's per-thread checksums");
                if std::env::var_os("LDB_STATS").is_some() {
                    eprintln!("concurrent_hits {threads}x{iters}: {:?}", t.stats().unwrap());
                }
                break;
            }
            e => panic!("{e:?}"),
        }
    }
    assert_eq!(next.len(), threads);
    assert!(next.values().all(|&n| n == iters), "{next:?}");
    assert_eq!(tids.len(), threads);
    assert_eq!(t.breakpoints().map(|b| b.len()).unwrap_or(0), 0, "gone with the process");
    max_queued
}

#[test]
fn eight_threads_same_breakpoint() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let q = concurrent_hits(&exe, 8, 40);
        eprintln!("eight_threads_same_breakpoint: up to {q} events queued at once");
    });
}

#[test]
fn sixteen_threads_all_stopped_at_each_hit() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let f = sym(&exe, "thread_hit");
        let mut t = launch(&exe, &["threads", "16", "10"]);
        t.insert_breakpoint(f).unwrap();
        let mut hits = 0;
        loop {
            match resume(&mut t) {
                StopEvent::Breakpoint { .. } => {
                    hits += 1;
                    let states = thread_states(t.pid());
                    assert!(
                        states.iter().all(|(_, s)| matches!(s, Some('t') | Some('Z') | Some('X') | None)),
                        "not all stopped: {states:?}"
                    );
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(hits, 160);
    });
}

#[test]
fn thread_storm_breakpoint_counts() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let f = sym(&exe, "storm_fn");
        let mut t = launch(&exe, &["storm", "30", "8"]);
        t.insert_breakpoint(f).unwrap();
        let mut hits = 0;
        loop {
            match resume(&mut t) {
                StopEvent::Breakpoint { .. } => hits += 1,
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(hits, 240);
    });
}

#[test]
fn thread_storm_with_short_deadlines() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        // Threads are created and exit continuously while the debugger keeps stopping
        // everything on 2 ms deadlines: every stop must leave every thread stopped.
        let mut t = launch(&exe, &["storm", "300", "8"]);
        let mut stops = 0;
        loop {
            match t.resume(Instant::now() + Duration::from_millis(2)).unwrap() {
                StopEvent::DeadlineExpired { unresponsive } => {
                    assert!(unresponsive.is_empty(), "{unresponsive:?}");
                    stops += 1;
                    let ours = t.tids().unwrap();
                    for (tid, s) in thread_states(t.pid()) {
                        assert!(matches!(s, Some('t') | Some('Z') | Some('X') | None), "thread {tid} in state {s:?}");
                        if s == Some('t') {
                            assert!(ours.contains(&tid), "thread {tid} stopped but unknown to the debugger");
                        }
                    }
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        eprintln!("thread_storm_with_short_deadlines: {stops} deadline stops");
        assert!(stops > 0);
    });
}

#[test]
fn thread_events_reported() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let mut t = launch_with(&exe, &["storm", "5", "4"], |o| {
            o.events = EventOptions { thread_events: true, ..Default::default() };
        });
        let (mut created, mut exited) = (0, 0);
        let mut live = std::collections::BTreeSet::new();
        loop {
            match resume(&mut t) {
                StopEvent::ThreadCreated { tid, new_tid } => {
                    assert_eq!(tid, t.pid());
                    assert!(live.insert(new_tid));
                    created += 1;
                    assert!(all_traced_stopped(t.pid()));
                }
                StopEvent::ThreadExited { tid, code } => {
                    assert!(live.remove(&tid), "exit of unknown thread {tid}");
                    assert_eq!(code, 0);
                    exited += 1;
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        // Every exit is reported, including those of threads still exiting when main
        // returns (pthread_join returns when the kernel clears the thread id, before the
        // exit is reported): they are queued before the process's own exit.
        assert_eq!((created, exited), (20, 20), "live {live:?}");
    });
}

#[test]
fn thread_blocked_in_syscall_while_another_hits() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        let f = sym(&exe, "hit");
        let mut t = launch(&exe, &["blocked", "20"]);
        t.insert_breakpoint(f).unwrap();
        for i in 0..20u64 {
            match resume(&mut t) {
                StopEvent::Breakpoint { tid, .. } => {
                    assert_eq!(tid, t.pid());
                    assert_eq!(t.regs(tid).unwrap().rdi, i);
                    let th = t.threads().unwrap();
                    assert_eq!(th.len(), 2);
                    assert!(th.iter().all(|x| x.state == 't'), "{th:?}");
                }
                e => panic!("{e:?}"),
            }
        }
        // The read() of the blocked thread was interrupted 20 times and restarted.
        assert_eq!(run_to_exit(&mut t), 0);
    });
}

fn deadline_case(exe: &std::path::Path, args: &[&str]) {
    let mut t = launch(exe, args);
    for round in 0..3 {
        let d = Duration::from_millis(300);
        let start = Instant::now();
        match t.resume(start + d).unwrap() {
            StopEvent::DeadlineExpired { unresponsive } => assert!(unresponsive.is_empty()),
            e => panic!("{args:?}: {e:?}"),
        }
        let took = start.elapsed();
        eprintln!("deadline {args:?} round {round}: returned after {took:?} (deadline {d:?})");
        assert!(took >= d);
        assert!(took < d + DEADLINE_SLACK, "{args:?}: {took:?}");
        assert!(all_traced_stopped(t.pid()), "{:?}", thread_states(t.pid()));
    }
    // A single step of a blocked or spinning thread also honours its deadline.
    let tid = t.pid();
    let start = Instant::now();
    match t.step(tid, start + Duration::from_millis(200)).unwrap() {
        StopEvent::Step { .. } | StopEvent::DeadlineExpired { .. } => {}
        e => panic!("{e:?}"),
    }
    assert!(start.elapsed() < Duration::from_millis(200) + DEADLINE_SLACK);
    assert!(all_traced_stopped(t.pid()));
    t.kill().unwrap();
}

#[test]
fn deadline_on_tight_loop() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || deadline_case(&exe, &["spin"]));
}

#[test]
fn deadline_on_pause() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || deadline_case(&exe, &["pause"]));
}

#[test]
fn deadline_with_all_signals_blocked() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        deadline_case(&exe, &["blockall_spin"]);
        deadline_case(&exe, &["blockall_pause"]);
    });
}

#[test]
fn deadline_on_spinning_threads() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || deadline_case(&exe, &["spin_threads", "6"]));
}

#[test]
fn step_blocked_in_syscall_hits_deadline() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        // Stop inside pause(), then single-step: the system call restarts and blocks.
        let mut t = launch(&exe, &["pause"]);
        let StopEvent::DeadlineExpired { .. } = t.resume(Instant::now() + Duration::from_millis(200)).unwrap() else {
            panic!()
        };
        let tid = t.pid();
        let start = Instant::now();
        match t.step(tid, start + Duration::from_millis(300)).unwrap() {
            StopEvent::DeadlineExpired { unresponsive } => assert!(unresponsive.is_empty()),
            e => panic!("{e:?}"),
        }
        assert!(start.elapsed() < Duration::from_millis(300) + DEADLINE_SLACK);
        assert!(all_traced_stopped(t.pid()));
    });
}

#[test]
fn zombie_leader() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        // main() calls pthread_exit; another thread calls hit(5) after 200 ms, then exit(3).
        let f = sym(&exe, "hit");
        let mut t = launch(&exe, &["leader_exit"]);
        t.insert_breakpoint(f).unwrap();
        // Short deadlines while the leader is a zombie must still return promptly.
        let mut stops = 0;
        let tid = loop {
            let start = Instant::now();
            match t.resume(start + Duration::from_millis(20)).unwrap() {
                StopEvent::DeadlineExpired { unresponsive } => {
                    assert!(unresponsive.is_empty(), "{unresponsive:?}");
                    assert!(start.elapsed() < Duration::from_millis(20) + DEADLINE_SLACK);
                    stops += 1;
                }
                StopEvent::Breakpoint { tid, .. } => break tid,
                e => panic!("{e:?}"),
            }
        };
        assert_ne!(tid, t.pid());
        assert_eq!(t.regs(tid).unwrap().rdi, 5);
        assert!(stops > 0);
        assert_eq!(run_to_exit(&mut t), 3);
    });
}

#[test]
fn stress_concurrent_breakpoints() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(600, move || {
        let n = std::env::var("LDB_STRESS_ITERS").ok().and_then(|s| s.parse().ok()).unwrap_or(25);
        let start = Instant::now();
        for _ in 0..n {
            concurrent_hits(&exe, 8, 15);
        }
        eprintln!("stress_concurrent_breakpoints: {n} iterations in {:?}", start.elapsed());
    });
}

#[test]
fn breakpoint_removed_while_hits_are_queued() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        // Remove the breakpoint at the first hit, while hits of other threads may be
        // queued: they must be dropped, and their threads must not see a stray SIGTRAP.
        let f = sym(&exe, "thread_hit");
        let n = std::env::var("LDB_REMOVE_ITERS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        let mut flushes = 0;
        for _ in 0..n {
            let mut t = launch(&exe, &["threads", "8", "30"]);
            let id = t.insert_breakpoint(f).unwrap();
            // Let a few rounds of hits happen first, so threads are hitting it at random
            // moments rather than right after the barrier.
            for _ in 0..5 {
                let StopEvent::Breakpoint { .. } = resume(&mut t) else { panic!() };
            }
            t.remove_breakpoint(id).unwrap();
            assert_eq!(t.queued_events().unwrap(), 0);
            flushes += t.stats().unwrap().trap_flushes;
            assert_eq!(run_to_exit(&mut t), 0);
        }
        eprintln!("breakpoint_removed_while_hits_are_queued: {n} runs, {flushes} SIGTRAPs collected behind interrupt stops");
    });
}

#[test]
fn hardware_watchpoint_applies_to_new_threads() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        // Watch per_thread[3] (written only by thread 3, created after the watchpoint).
        let arr = sym(&exe, "per_thread");
        let mut t: Target = launch(&exe, &["threads", "6", "5"]);
        let id = t.insert_watchpoint(arr + 3 * 8, 8, ldb_target::WatchKind::Write).unwrap();
        let mut n = 0;
        loop {
            match resume(&mut t) {
                StopEvent::Watchpoint { id: w, tid, .. } => {
                    assert_eq!(w, id);
                    assert_ne!(tid, t.pid());
                    n += 1;
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(n, 5);
    });
}

#[test]
fn signals_during_breakpoint_step_overs() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        // SIGALRM every 100 us (passed silently) races with every step-over of the
        // breakpoint in hit(); every 10th hit the test also sends SIGUSR1 (reported, then
        // passed to the handler). Each hit must be reported exactly once, in order.
        let f = sym(&exe, "hit");
        let n = 150u64;
        let mut t = launch(&exe, &["sigloop", &n.to_string()]);
        t.insert_breakpoint(f).unwrap();
        let (mut next, mut sent, mut got) = (0u64, 0, 0);
        loop {
            match resume(&mut t) {
                StopEvent::Breakpoint { tid, .. } => {
                    assert_eq!(t.regs(tid).unwrap().rdi, next, "hit reported twice or lost");
                    next += 1;
                    if next % 10 == 0 {
                        ldb_sys::tgkill(t.pid(), tid, ldb_sys::SIGUSR1).unwrap();
                        sent += 1;
                    }
                }
                StopEvent::Signal { info, .. } => {
                    assert_eq!(info.sig, ldb_sys::SIGUSR1);
                    got += 1;
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, sent, "handler ran once per SIGUSR1 (100+: inferior check failed)");
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(next, n);
        assert_eq!(got, sent);
        eprintln!("signals_during_breakpoint_step_overs: {:?}", t.stats().ok());
    });
}

#[test]
fn exec_from_non_leader_thread() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["thread_exec"]);
        let pid = t.pid();
        match resume(&mut t) {
            StopEvent::Exec { tid, former_tid } => {
                assert_eq!(tid, pid);
                assert_ne!(former_tid, pid, "exec'd by another thread");
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(t.tids().unwrap(), vec![pid]);
        assert!(all_traced_stopped(pid));
        assert_eq!(ldb_target::procfs::list_tids(pid).unwrap(), vec![pid]);
        assert_eq!(run_to_exit(&mut t), 6);
    });
}

#[test]
fn job_control_stop_and_continue() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(300, move || {
        use std::io::BufRead;
        use std::sync::{Arc, Mutex};
        // The "attach" mode prints a tick line every 10 ms from main, with 4 ticker threads.
        let (r, w) = std::io::pipe().unwrap();
        let mut t = launch_with(&exe, &["attach"], |o| o.stdout = ldb_target::Stdio::Fd(w.into()));
        let lines = Arc::new(Mutex::new(0usize));
        let l2 = lines.clone();
        let reader = std::thread::spawn(move || {
            for _ in std::io::BufReader::new(r).lines() {
                *l2.lock().unwrap() += 1;
            }
        });
        let count = || *lines.lock().unwrap();
        let ms = |n| Instant::now() + Duration::from_millis(n);
        assert!(matches!(t.resume(ms(300)).unwrap(), StopEvent::DeadlineExpired { .. }));
        std::thread::sleep(Duration::from_millis(50));
        let c0 = count();
        assert!(c0 > 0, "running prints ticks");
        // SIGSTOP from outside: reported, then passed: the process enters group-stop.
        ldb_sys::kill(t.pid(), ldb_sys::SIGSTOP).unwrap();
        match resume(&mut t) {
            StopEvent::Signal { info, .. } => assert_eq!(info.sig, ldb_sys::SIGSTOP),
            e => panic!("{e:?}"),
        }
        assert!(matches!(t.resume(ms(300)).unwrap(), StopEvent::DeadlineExpired { .. }));
        assert!(all_traced_stopped(t.pid()));
        std::thread::sleep(Duration::from_millis(50));
        let c1 = count();
        assert!(matches!(t.resume(ms(300)).unwrap(), StopEvent::DeadlineExpired { .. }));
        std::thread::sleep(Duration::from_millis(50));
        assert!(count() <= c1 + 1, "job-control stopped: no ticks ({c1} -> {})", count());
        // SIGCONT from outside ends the group-stop (passed silently by default).
        ldb_sys::kill(t.pid(), ldb_sys::SIGCONT).unwrap();
        assert!(matches!(t.resume(ms(300)).unwrap(), StopEvent::DeadlineExpired { .. }));
        assert!(all_traced_stopped(t.pid()));
        std::thread::sleep(Duration::from_millis(50));
        let c2 = count();
        assert!(c2 > c1 + 5, "running again: {c1} -> {c2}");
        t.kill().unwrap();
        reader.join().unwrap();
    });
}

/// The interrupt flag ends a run long before its deadline, with every thread stopped, and
/// once cleared the next run honours its own deadline again.
#[test]
fn interrupt_flag_ends_run() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["spin_threads", "4"]);
        let flag = t.interrupt_flag();
        let setter = {
            let flag = flag.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            })
        };
        let start = Instant::now();
        match t.resume(start + Duration::from_secs(60)).unwrap() {
            StopEvent::DeadlineExpired { unresponsive } => assert!(unresponsive.is_empty()),
            e => panic!("{e:?}"),
        }
        let took = start.elapsed();
        eprintln!("interrupted after {took:?}");
        assert!(took >= Duration::from_millis(200) && took < Duration::from_millis(200) + DEADLINE_SLACK, "{took:?}");
        assert!(all_traced_stopped(t.pid()), "{:?}", thread_states(t.pid()));
        setter.join().unwrap();
        // Still set: a step returns at once.
        let tid = t.pid();
        let s = Instant::now();
        let _ = t.step(tid, s + Duration::from_secs(60)).unwrap();
        assert!(s.elapsed() < DEADLINE_SLACK);
        flag.store(false, std::sync::atomic::Ordering::Relaxed);
        let s = Instant::now();
        match t.resume(s + Duration::from_millis(300)).unwrap() {
            StopEvent::DeadlineExpired { .. } => {}
            e => panic!("{e:?}"),
        }
        assert!(s.elapsed() >= Duration::from_millis(300));
        t.kill().unwrap();
    });
}

/// `run_alone` runs one thread while the others stay stopped: their work does not
/// advance, events queued for them stay queued, the run ends at the deadline with every
/// thread stopped, and the program then finishes normally.
#[test]
fn run_alone_keeps_the_other_threads_stopped() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let f = sym(&exe, "thread_hit");
        let arr = sym(&exe, "per_thread");
        let mut t = launch(&exe, &["threads", "4", "3000000"]);
        let id = t.insert_breakpoint(f).unwrap();
        let tid = match resume(&mut t) {
            StopEvent::Breakpoint { tid, .. } => tid,
            e => panic!("{e:?}"),
        };
        let idx = t.regs(tid).unwrap().rdi as usize;
        t.remove_breakpoint(id).unwrap();
        let read = |t: &Target| -> Vec<u64> {
            let m = t.read_memory(arr, 4 * 8).unwrap();
            m.data.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect()
        };
        let before = read(&t);
        let others: Vec<i32> = t.tids().unwrap().into_iter().filter(|x| *x != tid).collect();
        let regs_before: Vec<_> = others.iter().map(|o| t.regs(*o).unwrap().rip).collect();
        let queued = t.queued_events().unwrap();
        let start = Instant::now();
        match t.run_alone(tid, start + Duration::from_millis(300)).unwrap() {
            StopEvent::DeadlineExpired { unresponsive } => assert!(unresponsive.is_empty()),
            e => panic!("{e:?}"),
        }
        assert!(start.elapsed() < Duration::from_millis(300) + DEADLINE_SLACK);
        assert!(all_traced_stopped(t.pid()), "{:?}", thread_states(t.pid()));
        let after = read(&t);
        for i in 0..4 {
            if i == idx {
                assert!(after[i] > before[i], "thread {i} ran: {before:?} -> {after:?}");
            } else {
                assert_eq!(after[i], before[i], "thread {i} stayed stopped: {before:?} -> {after:?}");
            }
        }
        let regs_after: Vec<_> = others.iter().map(|o| t.regs(*o).unwrap().rip).collect();
        assert_eq!(regs_before, regs_after);
        assert_eq!(t.queued_events().unwrap(), queued);
        assert_eq!(run_to_exit(&mut t), 0);
    });
}
