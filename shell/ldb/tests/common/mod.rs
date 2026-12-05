//! Shared harness of the end-to-end tests: builds the C and C++ inferiors once per test
//! process, runs the real `ldb` binary (which starts `ldbd`) in isolated sessions, cleans
//! up every daemon and inferior even when a test panics, and runs gdb as an oracle.

#![allow(dead_code)]

use ldb_session::json::Json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// One build of `prog.c`.
#[derive(Clone, Debug)]
pub struct Prog {
    pub label: String,
    pub path: PathBuf,
    pub optimized: bool,
    pub pie: bool,
}

pub struct Inferiors {
    pub dir: PathBuf,
    pub progs: Vec<Prog>,
    pub cxx: Vec<Prog>,
    pub asan: Option<PathBuf>,
}

fn src(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors").join(name)
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

fn compile(cmd: &mut Command) -> bool {
    match cmd.output() {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            eprintln!("compile failed: {cmd:?}\n{}", String::from_utf8_lossy(&o.stderr));
            false
        }
        Err(_) => false,
    }
}

/// The inferiors, built once into a per-process directory. `None` without gcc.
pub fn inferiors() -> Option<&'static Inferiors> {
    static BUILT: OnceLock<Option<Inferiors>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            if !have("gcc") {
                eprintln!("gcc not found: skipping the ldb end-to-end tests");
                return None;
            }
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-e2e-bin-{}", std::process::id()));
            std::fs::create_dir_all(&dir).ok()?;
            let lib = dir.join("libdemo.so");
            assert!(compile(Command::new("gcc").args(["-g", "-O2", "-fPIC", "-shared", "-o"]).arg(&lib).arg(src("libdemo.c"))));
            let mut progs = Vec::new();
            let configs: &[(&str, &str, &str, bool)] =
                &[("gcc", "gcc", "-O0", false), ("gcc", "gcc", "-O2", true), ("clang", "clang", "-O0", true), ("clang", "clang", "-O2", false)];
            for &(label, cc, opt, pie) in configs {
                if !have(cc) {
                    continue;
                }
                let name = format!("prog-{label}{opt}-{}", if pie { "pie" } else { "nopie" });
                let out = dir.join(&name);
                let mut c = Command::new(cc);
                c.args(["-g", opt, "-pthread"]);
                if pie {
                    c.args(["-fpie", "-pie"]);
                } else {
                    c.args(["-fno-pie", "-no-pie"]);
                }
                c.arg("-o").arg(&out).arg(src("prog.c")).arg("-L").arg(&dir).args(["-ldemo", "-Wl,-rpath,$ORIGIN"]);
                if compile(&mut c) {
                    progs.push(Prog { label: name, path: out, optimized: opt != "-O0", pie });
                }
            }
            let mut cxx = Vec::new();
            for (cc, opt) in [("g++", "-O0"), ("clang++", "-O2")] {
                if !have(cc) {
                    continue;
                }
                let name = format!("cxx-{cc}{opt}");
                let out = dir.join(&name);
                if compile(Command::new(cc).args(["-g", opt, "-o"]).arg(&out).arg(src("cxx.cc"))) {
                    cxx.push(Prog { label: name, path: out, optimized: opt != "-O0", pie: true });
                }
            }
            let asan = dir.join("prog-asan");
            let asan = compile(
                Command::new("gcc")
                    .args(["-g", "-O0", "-fsanitize=address", "-pthread", "-o"])
                    .arg(&asan)
                    .arg(src("prog.c"))
                    .arg("-L")
                    .arg(&dir)
                    .args(["-ldemo", "-Wl,-rpath,$ORIGIN"]),
            )
            .then_some(asan);
            Some(Inferiors { dir, progs, cxx, asan })
        })
        .as_ref()
}

#[macro_export]
macro_rules! need_inferiors {
    () => {
        match common::inferiors() {
            Some(i) => i,
            None => return,
        }
    };
}

/// The result of one `ldb` invocation.
#[derive(Clone, Debug)]
pub struct Out {
    pub code: i32,
    pub text: String,
}

impl Out {
    pub fn ok(&self) -> &Out {
        assert_eq!(self.code, 0, "ldb failed:\n{}", self.text);
        self
    }

    pub fn has(&self, s: &str) -> bool {
        self.text.contains(s)
    }

    /// The JSON document (for `--json` calls), parsed with our parser.
    pub fn json(&self) -> Json {
        Json::parse(&self.text).unwrap_or_else(|e| panic!("bad JSON ({e}):\n{}", self.text))
    }

    pub fn status_line(&self) -> &str {
        self.text.lines().last().unwrap_or("")
    }
}

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The base directory of this test process's sessions (`LDB_DIR`).
pub fn base_dir() -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A session of its own, closed (daemon and inferior gone) when dropped, even on panic.
pub struct Ldb {
    pub session: String,
    pub dir: PathBuf,
    pub cwd: PathBuf,
}

impl Ldb {
    pub fn new(tag: &str) -> Ldb {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let tag: String = tag.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(24).collect();
        let session = format!("{tag}-{n}");
        let dir = base_dir();
        Ldb { session, dir, cwd: std::env::temp_dir() }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ldb"));
        // Global flags before the command: everything after `--` belongs to the program.
        c.arg("--session")
            .arg(&self.session)
            .args(args)
            .env("LDB_DIR", &self.dir)
            .env("LDB_IDLE_TIMEOUT", "600")
            .env("LDB_INDEX_CACHE", self.dir.join("index-cache"))
            .current_dir(&self.cwd);
        c
    }

    pub fn run(&self, args: &[&str]) -> Out {
        let o = self.command(args).output().expect("cannot run ldb");
        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
        if !o.stderr.is_empty() {
            text.push_str(&String::from_utf8_lossy(&o.stderr));
        }
        Out { code: o.status.code().unwrap_or(-1), text }
    }

    /// Runs and requires success.
    pub fn ok(&self, args: &[&str]) -> Out {
        let o = self.run(args);
        o.ok();
        o
    }

    /// `--json`, requiring that the output parses (our parser) and returning it.
    pub fn json(&self, args: &[&str]) -> (i32, Json) {
        // Before the command: after `--` it would be the program's argument.
        let mut a: Vec<&str> = vec!["--json"];
        a.extend_from_slice(args);
        let o = self.run(&a);
        (o.code, o.json())
    }

    pub fn session_dir(&self) -> PathBuf {
        self.dir.join(&self.session)
    }

    pub fn daemon_pid(&self) -> Option<i32> {
        std::fs::read_to_string(self.session_dir().join("pid")).ok()?.trim().parse().ok()
    }

    /// The inferior's pid from `status --json`.
    pub fn inferior_pid(&self) -> Option<i64> {
        let (_, j) = self.json(&["status"]);
        j.get("status")?.get("pid")?.as_i64()
    }
}

impl Drop for Ldb {
    fn drop(&mut self) {
        let pid = self.daemon_pid();
        let _ = self.command(&["close"]).output();
        if let Some(pid) = pid {
            let t = Instant::now();
            while alive(pid) && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            if alive(pid) {
                // The kernel kills its launched inferiors (PTRACE_O_EXITKILL).
                let _ = ldb_sys::kill(pid, ldb_sys::SIGKILL);
            }
        }
    }
}

/// The process exists and is not a zombie.
pub fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => {
            let st = s.rfind(')').and_then(|i| s[i + 2..].chars().next());
            st != Some('Z') && st != Some('X')
        }
        Err(_) => false,
    }
}

/// Runs `f` on its own thread; fails the test if it takes longer than `secs`.
pub fn with_timeout<F: FnOnce() + Send + 'static>(secs: u64, f: F) {
    let (tx, rx) = std::sync::mpsc::channel();
    let h = std::thread::spawn(move || {
        f();
        let _ = tx.send(());
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(()) => h.join().unwrap(),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(p) = h.join() {
                std::panic::resume_unwind(p);
            }
        }
        Err(_) => panic!("test body did not finish within {secs} s"),
    }
}

/// Estimated tokens of a response (the rule of `out`).
pub fn tokens(s: &str) -> usize {
    s.len().div_ceil(3)
}

// ---------------------------------------------------------------------------
// gdb as an oracle (decision D3: tests only)

pub fn have_gdb() -> bool {
    have("gdb")
}

/// One frame as gdb prints it.
#[derive(Clone, Debug)]
pub struct GFrame {
    pub pc: Option<u64>,
    pub func: String,
    pub file: Option<String>,
    pub line: Option<u64>,
}

/// gdb's backtrace after running `prog args` to its first stop.
pub fn gdb_bt(prog: &Path, args: &[&str]) -> Vec<GFrame> {
    let o = Command::new("gdb")
        .args(["-batch", "-nx", "-ex", "set debuginfod enabled off", "-ex", "run", "-ex", "bt", "--args"])
        .arg(prog)
        .args(args)
        .env("ASAN_OPTIONS", "abort_on_error=1:detect_leaks=0")
        .output()
        .expect("gdb");
    let text = String::from_utf8_lossy(&o.stdout);
    let mut out = Vec::new();
    for l in text.lines() {
        let Some(rest) = l.strip_prefix('#') else { continue };
        let Some((_, rest)) = rest.split_once("  ") else { continue };
        let (pc, rest) = match rest.strip_prefix("0x") {
            Some(r) => {
                let (h, r) = r.split_once(" in ").unwrap_or((r, ""));
                (u64::from_str_radix(h, 16).ok(), r)
            }
            None => (None, rest),
        };
        let func = rest.split(" (").next().unwrap_or("").trim().to_string();
        let (file, line) = match rest.rsplit_once(" at ") {
            Some((_, fl)) => match fl.rsplit_once(':') {
                Some((f, n)) => (Some(f.rsplit('/').next().unwrap_or(f).to_string()), n.trim().parse().ok()),
                None => (None, None),
            },
            None => (None, None),
        };
        out.push(GFrame { pc, func, file, line });
    }
    out
}

/// A function name without compiler clone suffixes (`.part.0`, `.isra.0`, `.cold`).
pub fn norm(f: &str) -> String {
    let mut s = f.to_string();
    loop {
        let t = s.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
        if t.len() < s.len() && t.ends_with('.') {
            s = t.trim_end_matches('.').to_string();
            continue;
        }
        break;
    }
    s
}

/// Compares `ldb bt --json` frames with gdb's: same number of frames (up to `main`), the
/// same pc where gdb prints one, the same file and line where gdb has them, the same
/// function names for frames with source (aliases are allowed where only ELF symbols
/// name the code).
pub fn compare_bt(tag: &str, ours: &Json, gdb: &[GFrame]) {
    let frames = ours.get("frames").and_then(|f| f.as_arr()).unwrap_or_else(|| panic!("{tag}: no frames in {ours}"));
    let frames: Vec<&Json> = frames.iter().filter(|f| f.get("id").is_some()).collect();
    let desc = || format!("{tag}\nours: {}\ngdb: {gdb:#?}", Json::Arr(frames.iter().map(|f| (*f).clone()).collect()));
    assert_eq!(frames.len(), gdb.len(), "frame count differs: {}", desc());
    for (i, (o, g)) in frames.iter().zip(gdb).enumerate() {
        let pc = o.get("pc").and_then(|p| p.as_str()).and_then(|p| u64::from_str_radix(p.trim_start_matches("0x"), 16).ok());
        if let Some(gpc) = g.pc {
            assert_eq!(pc, Some(gpc), "frame {i} pc: {}", desc());
        }
        let func = o.get("func").and_then(|f| f.as_str()).unwrap_or("");
        if g.file.is_some() {
            assert_eq!(norm(func), norm(&g.func), "frame {i} function: {}", desc());
            let file = o.get("file").and_then(|f| f.as_str()).map(|f| f.rsplit('/').next().unwrap_or(f).to_string());
            assert_eq!(file, g.file, "frame {i} file: {}", desc());
            assert_eq!(o.get("line").and_then(|l| l.as_u64()), g.line, "frame {i} line: {}", desc());
        } else if norm(func) != norm(&g.func) {
            assert!(g.pc.is_some(), "frame {i}: names differ and gdb gave no pc: {}", desc());
        }
    }
}

// ---------------------------------------------------------------------------
// Values compared with gdb's (vars, split)

/// gdb's backtrace lines and the output of extra commands after stopping at `brk`.
pub fn gdb_at(prog: &std::path::Path, args: &[&str], brk: Option<&str>, cmds: &[&str]) -> String {
    let mut c = Command::new("gdb");
    c.args(["-batch", "-nx", "-ex", "set debuginfod enabled off", "-ex", "set print frame-arguments all"]);
    if let Some(b) = brk {
        c.args(["-ex", &format!("break {b}")]);
    }
    c.args(["-ex", "run"]);
    for x in cmds {
        c.args(["-ex", x]);
    }
    c.arg("--args").arg(prog).args(args);
    String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned()
}

/// `(name, value)` pairs of a gdb frame line `#1  0x... in f (a=1, b=0x2) at x.c:3`.
pub fn gdb_frame_args(line: &str) -> Vec<(String, String)> {
    let Some(open) = line.find(" (") else { return Vec::new() };
    let Some(close) = line.rfind(") at ").or_else(|| line.rfind(") from ")).or_else(|| line.rfind(')')) else { return Vec::new() };
    let inner = &line[open + 2..close];
    split_args(inner)
}

pub fn split_args(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for ch in s.chars() {
        match ch {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                if let Some((k, v)) = cur.split_once('=') {
                    out.push((k.trim().to_string(), v.trim().to_string()));
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    if let Some((k, v)) = cur.split_once('=') {
        out.push((k.trim().to_string(), v.trim().to_string()));
    }
    // gdb's `a=a@entry=0`: the value at entry, equal to the current one.
    out.into_iter()
        .map(|(k, v)| {
            let p = format!("{k}@entry=");
            let v = v.strip_prefix(&p).map(String::from).unwrap_or(v);
            (k, v)
        })
        .collect()
}

pub fn unavailable(v: &str) -> bool {
    v.starts_with("<optimized out") || v.starts_with("<register") || v.starts_with("<unavailable")
}

/// Values agree: equal (ignoring a leading `(type *)`), both say the value is not
/// available, or both are stack addresses (gdb runs the program with a slightly different
/// environment, which moves the stack).
pub fn same_value(ours: &str, gdb: &str) -> bool {
    let unavailable = |v: &str| v.starts_with("<optimized out") || v.starts_with("<register") || v.starts_with("<unavailable");
    let strip = |v: &str| -> String {
        let v = v.trim();
        if v.starts_with('(') {
            if let Some(i) = v.find(") ") {
                return v[i + 2..].to_string();
            }
        }
        v.to_string()
    };
    let stack = |v: &str| {
        let h = v.split_whitespace().next().unwrap_or("");
        h.strip_prefix("0x").and_then(|x| u64::from_str_radix(x, 16).ok()).is_some_and(|a| a >= 0x7ff000000000)
    };
    let (o, g) = (strip(ours), strip(gdb));
    let tail = |v: &str| v.split_once(' ').map(|x| x.1.to_string()).unwrap_or_default();
    o == g || (unavailable(&o) && unavailable(&g)) || (stack(&o) && stack(&g) && tail(&o) == tail(&g))
}

/// Runs `f` on every item at once, one thread each, and re-raises the first panic with
/// its message. For loops over the inferiors whose iterations are independent (each
/// opens its own session): the iterations wait on deadlines and on gdb, not on the CPU.
pub fn par_each<T: Sync>(items: &[T], f: impl Fn(&T) + Sync) {
    std::thread::scope(|s| {
        let hs: Vec<_> = items.iter().map(|x| s.spawn(|| f(x))).collect();
        let mut first = None;
        for h in hs {
            if let Err(e) = h.join() {
                first.get_or_insert(e);
            }
        }
        if let Some(e) = first {
            std::panic::resume_unwind(e);
        }
    });
}
