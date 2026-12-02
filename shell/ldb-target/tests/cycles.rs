//! 200 launch/kill cycles in varied states: no process, zombie, file descriptor or thread
//! may leak. Alone in its test binary so the process-wide counts are not disturbed by
//! other tests.

mod common;

use common::*;
use ldb_target::StopEvent;
use std::time::{Duration, Instant};

fn fd_count() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

fn thread_count() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

#[test]
fn launch_kill_cycles_leak_nothing() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(600, move || {
        let hit = sym(&exe, "hit");
        // Keep the deliberate panics of case 4 out of the output.
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !info.to_string().contains("simulated test failure") {
                default_hook(info);
            }
        }));
        // Warm up (lazy statics, the harness's own threads).
        drop(launch(&exe, &["exit"]));
        let fds = fd_count();
        let threads = thread_count();
        assert!(children_of_self().is_empty(), "{:?}", children_of_self());
        let n = 200;
        let start = Instant::now();
        for i in 0..n {
            match i % 6 {
                // Dropped while stopped at exec.
                0 => drop(launch(&exe, &["loop", "1000"])),
                // Killed after running into a deadline.
                1 => {
                    let mut t = launch(&exe, &["spin_threads", "2"]);
                    let ev = t.resume(Instant::now() + Duration::from_millis(5)).unwrap();
                    assert!(matches!(ev, StopEvent::DeadlineExpired { .. }), "{ev:?}");
                    t.kill().unwrap();
                }
                // Killed at a breakpoint with several threads.
                2 => {
                    let mut t = launch(&exe, &["threads", "4", "100"]);
                    t.insert_breakpoint(sym(&exe, "thread_hit")).unwrap();
                    assert!(matches!(resume(&mut t), StopEvent::Breakpoint { .. }));
                    t.kill().unwrap();
                }
                // Run to exit, then dropped.
                3 => {
                    let mut t = launch(&exe, &["loop", "3"]);
                    t.insert_breakpoint(hit).unwrap();
                    for _ in 0..3 {
                        assert!(matches!(resume(&mut t), StopEvent::Breakpoint { .. }));
                    }
                    assert_eq!(run_to_exit(&mut t), 0);
                }
                // The owning code panics: unwinding drops (kills) the target.
                4 => {
                    let exe2 = exe.clone();
                    let r = std::panic::catch_unwind(move || {
                        let mut t = launch(&exe2, &["spin"]);
                        let _ = t.resume(Instant::now() + Duration::from_millis(2));
                        panic!("simulated test failure");
                    });
                    assert!(r.is_err());
                }
                // Killed from outside while running, then dropped.
                _ => {
                    let mut t = launch(&exe, &["spin"]);
                    let pid = t.pid();
                    let k = std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(3));
                        let _ = ldb_sys::kill(pid, ldb_sys::SIGKILL);
                    });
                    let ev = t.resume(Instant::now() + Duration::from_secs(60)).unwrap();
                    assert!(matches!(ev, StopEvent::Killed { sig: 9, .. }), "{ev:?}");
                    k.join().unwrap();
                }
            }
            let kids = children_of_self();
            assert!(kids.is_empty(), "cycle {i}: children left: {kids:?}");
        }
        eprintln!("{n} launch/kill cycles in {:?}", start.elapsed());
        assert_eq!(fd_count(), fds, "file descriptors leaked");
        // Tracer threads are joined on kill/drop; allow a moment for the OS to drop them.
        let end = Instant::now() + Duration::from_secs(10);
        while thread_count() != threads && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(thread_count(), threads, "threads leaked");
    });
}
