//! Shared test harness: builds the C inferior with gcc (tests skip when gcc is missing),
//! looks up symbols with ldb-elf, and runs every test body under a hard timeout.

#![allow(dead_code)]

use ldb_target::{LaunchOptions, Stdio, StopEvent, Target};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Generous: other builds and test suites may be loading every core.
pub const EVENT_TIMEOUT: Duration = Duration::from_secs(60);

/// The test inferior, built once per test process into a per-process directory (test
/// binaries of concurrent `cargo test` runs must not overwrite each other's executables).
/// `None` if gcc is unavailable.
pub fn inferior() -> Option<&'static Path> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors/inferior.c");
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("inferiors-{}", std::process::id()));
            std::fs::create_dir_all(&dir).ok()?;
            let out = dir.join("inferior");
            let status = std::process::Command::new("gcc")
                .args(["-g", "-O0", "-no-pie", "-fno-pie", "-pthread", "-o"])
                .arg(&out)
                .arg(&src)
                .status();
            match status {
                Ok(s) if s.success() => Some(out),
                Ok(s) => panic!("gcc failed on {}: {s}", src.display()),
                Err(_) => {
                    eprintln!("gcc not found: skipping the ldb-target integration tests");
                    None
                }
            }
        })
        .as_deref()
}

/// Skips the test (returns) when the inferior cannot be built.
#[macro_export]
macro_rules! need_inferior {
    () => {
        match common::inferior() {
            Some(p) => p,
            None => return,
        }
    };
}

/// Address of a symbol of the (non-PIE) inferior, from its ELF symbol table.
pub fn sym(exe: &Path, name: &str) -> u64 {
    let data = std::fs::read(exe).unwrap();
    let elf = ldb_elf::Elf::parse(&data).unwrap();
    let tab = elf.symtab().unwrap().expect("symtab");
    for i in 0..tab.count() {
        let s = tab.symbol(i).unwrap();
        if tab.symbol_name(&s).unwrap() == name.as_bytes() {
            return s.st_value;
        }
    }
    panic!("symbol {name} not found");
}

/// Size of a symbol.
pub fn sym_size(exe: &Path, name: &str) -> u64 {
    let data = std::fs::read(exe).unwrap();
    let elf = ldb_elf::Elf::parse(&data).unwrap();
    let tab = elf.symtab().unwrap().expect("symtab");
    for i in 0..tab.count() {
        let s = tab.symbol(i).unwrap();
        if tab.symbol_name(&s).unwrap() == name.as_bytes() {
            return s.st_size;
        }
    }
    panic!("symbol {name} not found");
}

/// Runs `f` on its own thread and fails the test if it does not finish in `secs`
/// seconds. (A timed-out body is abandoned; its tracer thread dies with the test process,
/// and PTRACE_O_EXITKILL then kills the inferior.)
pub fn with_timeout<F: FnOnce() + Send + 'static>(secs: u64, f: F) {
    let (tx, rx) = std::sync::mpsc::channel();
    let h = std::thread::spawn(move || {
        f();
        let _ = tx.send(());
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(()) => h.join().unwrap(),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            // The body panicked: re-raise its panic.
            if let Err(p) = h.join() {
                std::panic::resume_unwind(p);
            }
        }
        Err(_) => panic!("test body did not finish within {secs} s"),
    }
}

pub fn deadline() -> Instant {
    Instant::now() + EVENT_TIMEOUT
}

pub fn launch(exe: &Path, args: &[&str]) -> Target {
    let mut o = LaunchOptions::new(exe);
    o.args = args.iter().map(|a| a.into()).collect();
    o.stdout = Stdio::Null;
    Target::launch(o).expect("launch")
}

pub fn launch_with(exe: &Path, args: &[&str], f: impl FnOnce(&mut LaunchOptions)) -> Target {
    let mut o = LaunchOptions::new(exe);
    o.args = args.iter().map(|a| a.into()).collect();
    o.stdout = Stdio::Null;
    f(&mut o);
    Target::launch(o).expect("launch")
}

pub fn resume(t: &mut Target) -> StopEvent {
    t.resume(deadline()).expect("resume")
}

/// Resumes until the process exits; fails on any other event.
pub fn run_to_exit(t: &mut Target) -> i32 {
    match resume(t) {
        StopEvent::Exited { code } => code,
        other => panic!("expected exit, got {other:?}"),
    }
}

/// Every thread of `pid` is in a tracing stop (`t`), per /proc.
pub fn all_traced_stopped(pid: i32) -> bool {
    let tids = ldb_target::procfs::list_tids(pid).unwrap_or_default();
    !tids.is_empty() && tids.iter().all(|&t| ldb_target::procfs::thread_state(pid, t) == Some('t'))
}

/// /proc state letters of all threads of `pid`.
pub fn thread_states(pid: i32) -> Vec<(i32, Option<char>)> {
    ldb_target::procfs::list_tids(pid)
        .unwrap_or_default()
        .into_iter()
        .map(|t| (t, ldb_target::procfs::thread_state(pid, t)))
        .collect()
}

/// Processes whose parent is this test process (children of any of its threads).
pub fn children_of_self() -> Vec<(i32, char)> {
    let me = std::process::id() as i32;
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some(close) = stat.rfind(')') else { continue };
        let rest: Vec<&str> = stat[close + 2..].split(' ').collect();
        if rest.len() > 1 && rest[1].parse::<i32>() == Ok(me) {
            out.push((pid, rest[0].chars().next().unwrap_or('?')));
        }
    }
    out
}

/// True if `gdb` is available.
pub fn have_gdb() -> bool {
    std::process::Command::new("gdb").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}
