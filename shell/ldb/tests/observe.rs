//! The live viewer's daemon side, end to end (docs/viz-protocol.md, PRD F-80 to F-84):
//! every event type checked against the protocol document and parsed by our parser and
//! Python's; replay from `since` and resync after the ring overflows; a lagging subscriber
//! dropped; a subscriber that never reads leaving the agent's command latency unchanged;
//! snapshots that leave the target unchanged, are not built without a subscriber and are
//! abandoned when the next command arrives; bytes written to `observe.sock` ignored;
//! `events.jsonl` capped; a snapshot agreeing with `regs`, `bt`, `mem`, `locals`, `disas`
//! and the crash report at the same stop; the same frame-0 name in every command.
//!
//! Gated, longer runs:
//!
//! ```sh
//! LDB_VIZ_LATENCY_ROUNDS=20 cargo test -p ldb --test observe latency -- --nocapture
//! LDB_WRITE_VIZ_FIXTURES=1 cargo test -p ldb --test observe fixtures
//! ```
//!
//! The second writes `docs/examples/viz/{crash,hang}-triage.events.jsonl`, the event
//! streams of the two example sessions (paths rewritten like the transcripts).

mod common;

use common::*;
use ldb_session::json::Json;
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Harness

/// The example programs of docs/examples, built once (gcc -g; inventory -O2 -no-pie,
/// deadlock -O0 -pthread), in a directory of their own.
struct Examples {
    dir: PathBuf,
}

fn examples() -> Option<&'static Examples> {
    static E: OnceLock<Option<Examples>> = OnceLock::new();
    E.get_or_init(|| {
        inferiors()?;
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-observe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        for (src, out, flags) in [("inventory.c", "inventory", &["-O2", "-no-pie"][..]), ("deadlock.c", "deadlock", &["-O0", "-pthread"][..])] {
            std::fs::copy(repo().join("docs/examples").join(src), dir.join(src)).ok()?;
            let ok = Command::new("gcc").current_dir(&dir).arg("-g").args(flags).args(["-o", out, src]).status().map(|s| s.success()).unwrap_or(false);
            assert!(ok, "cannot build {src}");
        }
        Some(Examples { dir })
    })
    .as_ref()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// A session in the examples' directory, with extra environment for its daemon.
fn session(tag: &str, env: &[(&str, &str)]) -> (Ldb, Vec<(String, String)>) {
    let e = examples().unwrap();
    let mut l = Ldb::new(tag);
    l.cwd = e.dir.clone();
    (l, env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

/// Runs `ldb` with extra environment (it reaches a daemon this call starts).
fn run_env(l: &Ldb, env: &[(String, String)], args: &[&str]) -> Out {
    let mut c = l.command(args);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().expect("ldb");
    let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&o.stderr));
    Out { code: o.status.code().unwrap_or(-1), text }
}

fn sock(l: &Ldb) -> PathBuf {
    l.session_dir().join("observe.sock")
}

/// A subscriber of `observe.sock` that collects every line in a thread of its own.
struct Sub {
    lines: Arc<Mutex<Vec<String>>>,
    stream: UnixStream,
    eof: Arc<AtomicBool>,
}

impl Sub {
    fn connect_raw(l: &Ldb) -> UnixStream {
        let t = Instant::now();
        loop {
            match UnixStream::connect(sock(l)) {
                Ok(s) => return s,
                Err(e) if t.elapsed() > Duration::from_secs(10) => panic!("cannot connect to {}: {e}", sock(l).display()),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn with_line(l: &Ldb, line: &str) -> Sub {
        let mut s = Sub::connect_raw(l);
        s.write_all(line.as_bytes()).unwrap();
        s.write_all(b"\n").unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let eof = Arc::new(AtomicBool::new(false));
        let (ls, e2) = (lines.clone(), eof.clone());
        let r = s.try_clone().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(r).lines() {
                match line {
                    Ok(x) => ls.lock().unwrap().push(x),
                    Err(_) => break,
                }
            }
            e2.store(true, Ordering::SeqCst);
        });
        Sub { lines, stream: s, eof }
    }

    fn connect(l: &Ldb, since: u64) -> Sub {
        Sub::with_line(l, &format!("{{\"v\":1,\"since\":{since}}}"))
    }

    fn raw(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    fn all(&self) -> Vec<Json> {
        self.raw().iter().map(|l| Json::parse(l).unwrap_or_else(|e| panic!("bad line ({e}): {l}"))).collect()
    }

    /// The first line (after `skip` lines) satisfying `pred`, waiting up to `secs`.
    fn wait(&self, secs: f64, pred: impl Fn(&Json) -> bool) -> Option<Json> {
        let t = Instant::now();
        loop {
            if let Some(j) = self.all().into_iter().find(|j| pred(j)) {
                return Some(j);
            }
            if t.elapsed().as_secs_f64() > secs || self.eof.load(Ordering::SeqCst) {
                return self.all().into_iter().find(|j| pred(j));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn snapshot(&self, event: &str, secs: f64) -> Json {
        let j = self.wait(secs, |j| ty(j) == "snapshot" && data(j).get("event").and_then(|e| e.as_str()) == Some(event));
        j.map(|j| data(&j).clone()).unwrap_or_else(|| panic!("no snapshot of {event}; got types {:?}", self.all().iter().map(ty).collect::<Vec<_>>()))
    }
}

impl Drop for Sub {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn ty(j: &Json) -> String {
    j.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string()
}

fn data(j: &Json) -> &Json {
    j.get("data").unwrap_or_else(|| panic!("no data: {j}"))
}

fn seq(j: &Json) -> u64 {
    j.get("seq").and_then(|s| s.as_u64()).unwrap()
}

fn s<'a>(j: &'a Json, k: &str) -> &'a str {
    j.get(k).and_then(|v| v.as_str()).unwrap_or_else(|| panic!("no string {k} in {j}"))
}

fn arr<'a>(j: &'a Json, k: &str) -> &'a [Json] {
    j.get(k).and_then(|v| v.as_arr()).unwrap_or_else(|| panic!("no array {k} in {j}"))
}

fn keys(j: &Json) -> BTreeSet<String> {
    match j {
        Json::Obj(m) => m.iter().map(|(k, _)| k.clone()).collect(),
        _ => panic!("not an object: {j}"),
    }
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("not hex: {s}"))
}

/// Python's json module parses every line.
fn python_parses(lines: &[String]) -> bool {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-observe-py-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join(format!("lines-{}.jsonl", lines.len()));
    std::fs::write(&f, lines.join("\n") + "\n").unwrap();
    match Command::new("python3").arg("-c").arg("import json,sys\nfor l in open(sys.argv[1]):\n    json.loads(l)\n").arg(&f).status() {
        Ok(s) => s.success(),
        Err(_) => true, // no python: our parser has checked them
    }
}

// ---------------------------------------------------------------------------
// The protocol document as the reference

/// Documented fields per table in docs/viz-protocol.md: (required, optional).
fn documented() -> HashMap<String, (BTreeSet<String>, BTreeSet<String>)> {
    let doc = std::fs::read_to_string(repo().join("docs/viz-protocol.md")).unwrap();
    let mut out: HashMap<String, (BTreeSet<String>, BTreeSet<String>)> = HashMap::new();
    let mut section: Option<String> = None;
    for line in doc.lines() {
        if let Some(h) = line.strip_prefix("### ") {
            section = match h {
                "Top level" => Some("snapshot".into()),
                "Frames" => Some("frame".into()),
                "Fault" => Some("fault".into()),
                "Pointer annotation" => Some("ann".into()),
                h if h.starts_with("Code ") => Some("insn".into()),
                h if h.starts_with('`') => h.split('`').nth(1).map(String::from),
                _ => None,
            };
            continue;
        }
        if line.starts_with("## ") {
            section = None;
            continue;
        }
        let Some(sec) = &section else { continue };
        if !line.starts_with("| `") {
            continue;
        }
        let cells: Vec<&str> = line.split(" | ").collect();
        let names: Vec<String> = cells[0].split('`').skip(1).step_by(2).map(String::from).collect();
        let opt = cells.get(2).is_some_and(|c| c.contains("`opt`")) || sec == "ann";
        let e = out.entry(sec.clone()).or_default();
        for n in names {
            if opt {
                e.1.insert(n);
            } else {
                e.0.insert(n);
            }
        }
    }
    out
}

fn check_fields(doc: &HashMap<String, (BTreeSet<String>, BTreeSet<String>)>, table: &str, j: &Json, extra: &[&str]) {
    let (req, opt) = doc.get(table).unwrap_or_else(|| panic!("no table for {table} in docs/viz-protocol.md"));
    let k = keys(j);
    for r in req {
        assert!(k.contains(r), "{table}: documented field {r} missing in {j}");
    }
    for x in &k {
        assert!(req.contains(x) || opt.contains(x) || extra.contains(&x.as_str()), "{table}: field {x} is not documented: {j}");
    }
}

/// Checks one line against the document; returns its type.
fn check_line(doc: &HashMap<String, (BTreeSet<String>, BTreeSet<String>)>, line: &str) -> String {
    let j = Json::parse(line).unwrap_or_else(|e| panic!("our parser rejects ({e}): {line}"));
    assert!(line.len() < 1 << 20, "line over 1 MiB");
    assert_eq!(keys(&j), ["daemon", "data", "seq", "session", "ts", "type", "v"].iter().map(|x| x.to_string()).collect::<BTreeSet<_>>(), "envelope: {line}");
    assert_eq!(j.get("v").and_then(|v| v.as_u64()), Some(1));
    assert!(matches!(j.get("ts"), Some(Json::Float(_)) | Some(Json::UInt(_)) | Some(Json::Int(_))));
    let t = ty(&j);
    let d = data(&j);
    let zero = matches!(t.as_str(), "hello" | "resync" | "heartbeat" | "capped");
    assert_eq!(seq(&j) == 0, zero, "seq 0 exactly for connection-level lines: {line}");
    match t.as_str() {
        "hello" | "state" | "run" | "command.start" | "command.end" | "stop" | "heartbeat" | "modules" | "output" => check_fields(doc, &t, d, &[]),
        "breakpoints" => {
            // `watchpoints` is absent from recordings made before `ldb watch` existed.
            let k = keys(d);
            assert!(k.contains("breakpoints") && k.iter().all(|x| x == "breakpoints" || x == "watchpoints"), "{d}");
            for w in d.get("watchpoints").and_then(|w| w.as_arr()).unwrap_or(&[]) {
                let k = keys(w);
                for x in ["id", "expr", "access", "addr", "size", "slots", "temporary", "scope", "armed", "hits"] {
                    assert!(k.contains(x), "watchpoint without {x}: {w}");
                }
            }
            for b in arr(d, "breakpoints") {
                let k = keys(b);
                for x in ["id", "spec", "temporary", "hits", "pending", "locations"] {
                    assert!(k.contains(x), "breakpoint without {x}: {b}");
                }
                for x in &k {
                    assert!(["id", "spec", "temporary", "hits", "pending", "line_used", "error", "locations"].contains(&x.as_str()), "undocumented {x}: {b}");
                }
                for l in arr(b, "locations") {
                    for x in keys(l) {
                        assert!(["addr", "where", "inserted", "inlined", "module"].contains(&x.as_str()), "undocumented {x}: {l}");
                    }
                }
            }
        }
        "note" => assert_eq!(keys(d), BTreeSet::from(["entry".to_string(), "text".to_string()])),
        "resync" => assert_eq!(keys(d), ["asked", "newest", "oldest"].iter().map(|x| x.to_string()).collect()),
        "capped" => assert_eq!(keys(d), ["bytes", "next_seq"].iter().map(|x| x.to_string()).collect()),
        "snapshot" => check_snapshot(doc, d),
        other => panic!("undocumented event type {other}"),
    }
    if t == "modules" {
        for m in arr(d, "modules") {
            assert_eq!(keys(m), ["bias", "debug", "hi", "lo", "name", "path", "summary"].iter().map(|x| x.to_string()).collect::<BTreeSet<_>>());
        }
    }
    if t == "stop" && !d.get("fault").unwrap().is_null() {
        check_fields(doc, "fault", d.get("fault").unwrap(), &[]);
    }
    t
}

const REGS: [&str; 21] = ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip", "eflags", "fs_base", "gs_base", "orig_rax"];

fn check_ann(doc: &HashMap<String, (BTreeSet<String>, BTreeSet<String>)>, a: &Json, extra: &[&str]) {
    check_fields(doc, "ann", a, extra);
}

fn check_snapshot(doc: &HashMap<String, (BTreeSet<String>, BTreeSet<String>)>, d: &Json) {
    check_fields(doc, "snapshot", d, &[]);
    for t in arr(d, "threads") {
        check_fields(doc, "threads[]", t, &[]);
        if let Some(sc) = t.get("syscall").filter(|x| !x.is_null()) {
            assert_eq!(keys(sc), ["args", "name", "nr", "raw", "rax", "text"].iter().map(|x| x.to_string()).collect::<BTreeSet<_>>());
        }
    }
    let Json::Obj(frames) = d.get("frames").unwrap() else { panic!() };
    for (_, list) in frames {
        for f in list.as_arr().unwrap() {
            check_fields(doc, "frame", f, &[]);
        }
    }
    let Json::Obj(regs) = d.get("regs").unwrap() else { panic!() };
    for (k, list) in regs {
        let l = list.as_arr().unwrap();
        assert_eq!(l.len(), 21, "{k}");
        for (r, name) in l.iter().zip(REGS) {
            let r = r.as_arr().unwrap();
            assert_eq!(r.len(), 3, "{k}: three elements");
            assert_eq!(r[0].as_str(), Some(name));
            assert!(r[1].is_null() || r[1].as_str().is_some_and(|v| v.starts_with("0x")));
            check_ann(doc, &r[2], &["flags", "syscall"]);
        }
    }
    let Json::Obj(stack) = d.get("stack").unwrap() else { panic!() };
    for (_, st) in stack {
        assert_eq!(keys(st), BTreeSet::from(["sp".to_string(), "words".to_string()]));
        assert_eq!(arr(st, "words").len(), 32);
        for w in arr(st, "words") {
            let w = w.as_arr().unwrap();
            assert_eq!(w.len(), 3);
            check_ann(doc, &w[2], &["phys", "frame", "ret"]);
        }
    }
    let Json::Obj(code) = d.get("code").unwrap() else { panic!() };
    for (_, c) in code {
        assert_eq!(keys(c), ["error", "insns", "pc"].iter().map(|x| x.to_string()).collect::<BTreeSet<_>>());
        let insns = arr(c, "insns");
        assert!(insns.len() <= 24);
        assert_eq!(insns.iter().filter(|i| i.get("pc") == Some(&Json::Bool(true))).count(), 1, "one instruction at the pc");
        for i in insns {
            check_fields(doc, "insn", i, &[]);
            // Set when the instruction is known (ldb-disasm), null otherwise.
            let t = i.get("text").unwrap();
            assert!(t.is_null() || t.as_str().is_some_and(|x| !x.is_empty() && !x.contains("  ")), "{i}");
        }
    }
    let Json::Obj(source) = d.get("source").unwrap() else { panic!() };
    for (_, x) in source {
        for k in keys(x) {
            assert!(["frame", "file", "path", "line", "first", "lines", "error"].contains(&k.as_str()), "source: {k}");
        }
        if let Some(l) = x.get("lines").and_then(|l| l.as_arr()) {
            assert!(l.len() <= 15);
        }
    }
    let Json::Obj(vars) = d.get("vars").unwrap() else { panic!() };
    for (_, v) in vars {
        for k in keys(v) {
            assert!(["function", "args", "locals", "more_args", "more_locals", "error"].contains(&k.as_str()), "vars: {k}");
        }
        for p in arr(v, "args").iter().chain(arr(v, "locals")) {
            let p = p.as_arr().unwrap();
            assert_eq!(p.len(), 2);
            assert!(p[1].as_str().unwrap().len() <= 2048 + 16);
            assert!(!p[1].as_str().unwrap().contains("#v"), "no session handles in snapshots");
        }
    }
    if let Some(f) = d.get("fault").filter(|f| !f.is_null()) {
        check_fields(doc, "fault", f, &[]);
    }
}

/// Checks a whole stream: every line against the document; `seq` contiguous until a
/// `resync` (after it, the latest copies and the live stream: increasing, with gaps).
fn check_stream(doc: &HashMap<String, (BTreeSet<String>, BTreeSet<String>)>, lines: &[String]) -> BTreeSet<String> {
    let mut types = BTreeSet::new();
    let mut last = 0u64;
    let mut contiguous = true;
    for l in lines {
        let t = check_line(doc, l);
        let n = seq(&Json::parse(l).unwrap());
        if t == "resync" {
            contiguous = false;
            last = 0;
        }
        if n > 0 {
            if contiguous && last > 0 {
                assert_eq!(n, last + 1, "a gap in the sequence: {l}");
            } else {
                assert!(n > last, "seq goes back: {n} after {last}");
            }
            last = n;
        }
        types.insert(t);
    }
    assert!(python_parses(lines), "python's json rejects a line");
    types
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn every_event_matches_the_protocol_document() {
    if examples().is_none() {
        return;
    }
    with_timeout(240, || {
        let doc = documented();
        for t in ["hello", "state", "run", "command.start", "command.end", "stop", "heartbeat", "modules", "output", "snapshot", "threads[]", "frame", "fault", "insn", "ann"] {
            assert!(doc.contains_key(t), "docs/viz-protocol.md has no field table for {t}");
        }
        let mut types = BTreeSet::new();
        // A crash: output, breakpoints, a fault, notes.
        let (l, env) = session("golden-inv", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        l.ok(&["break", "restock"]);
        l.ok(&["run"]);
        sub.snapshot("e1", 20.0);
        l.ok(&["bt"]);
        let c = l.ok(&["continue"]);
        assert!(c.has("SIGSEGV") && c.has("fault: read DWORD PTR [rax+0x18]"), "{}", c.text);
        let snap = sub.snapshot("e2", 20.0);
        assert!(!snap.get("fault").unwrap().is_null());
        l.ok(&["note", "the", "golden", "test"]);
        l.ok(&["--budget", "40", "bt"]);
        l.ok(&["close"]);
        assert!(sub.wait(10.0, |j| ty(j) == "state" && s(data(j), "state") == "closed").is_some());
        types.extend(check_stream(&doc, &sub.raw()));
        // The same events, from the file (it starts with a hello).
        let file: Vec<String> = std::fs::read_to_string(l.session_dir().join("events.jsonl")).unwrap().lines().map(String::from).collect();
        check_stream(&doc, &file);
        assert_eq!(ty(&Json::parse(&file[0]).unwrap()), "hello");
        let ends: Vec<Json> = sub.all().into_iter().filter(|j| ty(j) == "command.end").collect();
        let cut: Vec<&Json> = ends.iter().filter(|j| data(j).get("cut") == Some(&Json::Bool(true))).collect();
        assert_eq!(cut.len(), 1, "the --budget 40 bt was cut, nothing else");
        assert!(arr(data(cut[0]), "handles").iter().any(|h| h.as_str().is_some_and(|h| h.starts_with('h'))));
        // A hang: heartbeats, threads in system calls.
        let (l, env) = session("golden-dl", &[]);
        run_env(&l, &env, &["open", "./deadlock"]).ok();
        let sub = Sub::connect(&l, 0);
        l.ok(&["run", "--deadline", "2.5"]);
        let snap = sub.snapshot("e1", 20.0);
        let blocked: Vec<String> = arr(&snap, "threads").iter().filter_map(|t| t.get("syscall").and_then(|x| x.get("text")).and_then(|x| x.as_str()).map(String::from)).collect();
        assert!(blocked.iter().any(|t| t.starts_with("futex(0x") && t.contains("<audit>") && t.contains("FUTEX_WAIT_PRIVATE")), "{blocked:?}");
        assert!(blocked.iter().any(|t| t.contains("<accounts>")), "{blocked:?}");
        assert_eq!(arr(&snap, "detail").len(), 3);
        // A resync on another connection: a `since` ahead of this daemon.
        let rs = Sub::connect(&l, 1 << 40);
        assert!(rs.wait(10.0, |j| ty(j) == "resync").is_some());
        l.ok(&["close"]);
        rs.wait(10.0, |j| ty(j) == "state" && s(data(j), "state") == "closed");
        sub.wait(10.0, |j| ty(j) == "state" && s(data(j), "state") == "closed");
        types.extend(check_stream(&doc, &sub.raw()));
        types.extend(check_stream(&doc, &rs.raw()));
        let all: BTreeSet<String> =
            ["hello", "state", "run", "command.start", "command.end", "stop", "snapshot", "heartbeat", "breakpoints", "modules", "output", "note", "resync"].iter().map(|x| x.to_string()).collect();
        assert_eq!(types, all, "every event type seen");
        // The recorded fixtures follow the same document.
        for f in ["crash-triage", "hang-triage"] {
            let p = repo().join(format!("docs/examples/viz/{f}.events.jsonl"));
            if let Ok(t) = std::fs::read_to_string(&p) {
                let lines: Vec<String> = t.lines().map(String::from).collect();
                check_stream(&doc, &lines);
            }
        }
    });
}

#[test]
fn replay_from_since_and_resync_after_the_ring_overflows() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let (l, env) = session("replay", &[("LDB_VIZ_RING_EVENTS", "40")]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        l.ok(&["break", "main"]);
        l.ok(&["run"]);
        // Everything still held: a replay from the start.
        let a = Sub::connect(&l, 0);
        let hello = a.wait(10.0, |j| ty(j) == "hello").unwrap();
        assert_eq!(s(data(&hello), "follows"), "replay");
        let newest = data(&hello).get("newest").unwrap().as_u64().unwrap();
        assert_eq!(data(&hello).get("oldest").unwrap().as_u64(), Some(1));
        assert_eq!(data(&hello).get("replay").unwrap().as_u64(), Some(newest));
        a.wait(10.0, |j| seq(j) == newest).expect("replayed up to newest");
        let seqs: Vec<u64> = a.all().iter().map(seq).filter(|n| *n > 0 && *n <= newest).collect();
        assert_eq!(seqs, (1..=newest).collect::<Vec<_>>(), "replay is complete and in order");
        // (The subscription starts the stop's snapshot: let it be published.)
        a.snapshot("e1", 20.0);
        // From the middle: exactly what came after.
        let from = newest - 3;
        let b = Sub::connect(&l, from);
        let h = b.wait(10.0, |j| ty(j) == "hello").unwrap();
        let newest = data(&h).get("newest").unwrap().as_u64().unwrap();
        assert_eq!(data(&h).get("replay").unwrap().as_u64(), Some(newest - from));
        b.wait(10.0, |j| seq(j) == newest);
        let got: Vec<u64> = b.all().iter().map(seq).filter(|n| *n > 0 && *n <= newest).collect();
        assert_eq!(got, (from + 1..=newest).collect::<Vec<_>>());
        // Overflow the 40-event ring with cheap commands.
        for _ in 0..30 {
            l.ok(&["status"]);
        }
        let c = Sub::connect(&l, 2);
        let h = c.wait(10.0, |j| ty(j) == "hello").unwrap();
        assert_eq!(s(data(&h), "follows"), "resync");
        let r = c.wait(10.0, |j| ty(j) == "resync").unwrap();
        assert_eq!(data(&r).get("asked").unwrap().as_u64(), Some(2));
        let newest = data(&r).get("newest").unwrap().as_u64().unwrap();
        assert!(data(&r).get("oldest").unwrap().as_u64().unwrap() > 3);
        // The latest state, breakpoints, modules, run, stop and the snapshot follow.
        let snap = c.snapshot("e1", 20.0);
        assert_eq!(s(&snap, "event"), "e1");
        let after: Vec<String> = c.all().iter().skip_while(|j| ty(j) != "resync").skip(1).take(5).map(ty).collect();
        for t in ["state", "breakpoints", "modules", "run", "stop"] {
            assert!(after.contains(&t.to_string()), "{t} after resync: {after:?}");
        }
        l.ok(&["status"]);
        let live = c.wait(10.0, |j| ty(j) == "command.start" && seq(j) > newest).expect("live events after the resync");
        assert!(seq(&live) > newest);
    });
}

#[test]
fn a_lagging_subscriber_is_dropped_and_resynchronises() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let (l, env) = session("lag", &[("LDB_VIZ_QUEUE_EVENTS", "20")]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        l.ok(&["break", "main"]);
        l.ok(&["run"]);
        // A subscriber that reads nothing: its socket buffer fills with snapshots, then
        // its queue (20 events here) overflows.
        let mut stuck = Sub::connect_raw(&l);
        stuck.write_all(b"{\"v\":1,\"since\":0}\n").unwrap();
        let t = Instant::now();
        for _ in 0..60 {
            let o = l.ok(&["stepi"]);
            assert!(o.has("stepped"), "{}", o.text);
            if t.elapsed() > Duration::from_secs(60) {
                break;
            }
        }
        // Dropped: once what was buffered is read, the connection ends.
        stuck.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut got = Vec::new();
        let n = stuck.read_to_end(&mut got);
        assert!(n.is_ok(), "the daemon closed the lagging subscriber's connection: {n:?}");
        let text = String::from_utf8_lossy(&got);
        let last = text.lines().filter_map(|x| Json::parse(x).ok()).map(|j| seq(&j)).max().unwrap();
        // It reconnects from where it was: a resync (or a replay) and the live stream again.
        let again = Sub::connect(&l, last);
        let h = again.wait(10.0, |j| ty(j) == "hello").unwrap();
        assert!(matches!(s(data(&h), "follows"), "replay" | "resync" | "live"));
        l.ok(&["stepi"]);
        assert!(again.wait(20.0, |j| ty(j) == "snapshot").is_some(), "snapshots again after reconnecting");
    });
}

/// Median and 90th percentile, seconds.
fn stats(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (v[v.len() / 2], v[(v.len() * 9 / 10).min(v.len() - 1)])
}

#[test]
fn latency_unchanged_by_a_subscriber_that_never_reads() {
    if examples().is_none() {
        return;
    }
    let rounds: usize = std::env::var("LDB_VIZ_LATENCY_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    with_timeout(60 + rounds as u64 * 60, move || {
        let (l, env) = session("latency", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        l.ok(&["break", "main"]);
        l.ok(&["run"]);
        let per = 15;
        let time = |l: &Ldb| {
            let t = Instant::now();
            let o = l.run(&["stepi"]);
            assert_eq!(o.code, 0, "{}", o.text);
            t.elapsed().as_secs_f64()
        };
        let snapshot_stats = |l: &Ldb| {
            let h = Sub::connect(l, 1 << 40);
            let hello = h.wait(10.0, |j| ty(j) == "hello").unwrap();
            let st = data(&hello).get("snapshots").unwrap().clone();
            (st.get("built").unwrap().as_u64().unwrap(), st.get("abandoned").unwrap().as_u64().unwrap())
        };
        // Back to back (each new stop's snapshot is mostly abandoned when the next command
        // arrives), then paced like an agent that reads its answers (25 ms between commands,
        // not timed: the snapshots complete).
        for (mode, pause) in [("back to back", 0u64), ("25 ms apart", 25)] {
            let mut without = Vec::new();
            let mut with = Vec::new();
            let (b0, a0) = snapshot_stats(&l);
            for _ in 0..rounds {
                for _ in 0..per {
                    std::thread::sleep(Duration::from_millis(pause));
                    without.push(time(&l));
                }
                // Every stop gets a snapshot while it is connected; it never reads.
                let mut stuck = Sub::connect_raw(&l);
                stuck.write_all(b"{\"v\":1,\"since\":0}\n").unwrap();
                std::thread::sleep(Duration::from_millis(50));
                for _ in 0..per {
                    std::thread::sleep(Duration::from_millis(pause));
                    with.push(time(&l));
                }
                // The daemon notices the closed connection at its next write (within 50 ms).
                drop(stuck);
                std::thread::sleep(Duration::from_millis(150));
            }
            let (b1, a1) = snapshot_stats(&l);
            let (m0, p0) = stats(&mut without);
            let (m1, p1) = stats(&mut with);
            eprintln!(
                "latency of `ldb stepi`, {mode}, {} commands each: without a subscriber median {:.2} ms p90 {:.2} ms; with one that never reads median {:.2} ms p90 {:.2} ms; snapshots built {}, abandoned {}",
                without.len(),
                m0 * 1e3,
                p0 * 1e3,
                m1 * 1e3,
                p1 * 1e3,
                b1 - b0,
                a1 - a0
            );
            assert!(b1 > b0, "snapshots were built while the subscriber was connected");
            assert!(m1 <= m0 * 1.25 + 0.003, "{mode}: median latency {:.2} ms with a stuck subscriber vs {:.2} ms without", m1 * 1e3, m0 * 1e3);
        }
    });
}

/// The state of the stopped process as the CLI and /proc show it.
fn target_state(l: &Ldb, pid: i64) -> Vec<String> {
    let mut v = Vec::new();
    for args in [&["--json", "threads"][..], &["--json", "regs"], &["--json", "mem", "$rsp-64", "320"], &["--json", "breaks"], &["--json", "disas", "$pc", "8"]] {
        let o = l.ok(args);
        let j = o.json();
        // Everything but the status line (it is the same anyway) and timings.
        v.push(format!("{}", j.get("head").cloned().unwrap_or(Json::Null)));
        for k in ["threads", "registers", "lines", "breakpoints", "instructions"] {
            if let Some(x) = j.get(k) {
                v.push(format!("{x}"));
            }
        }
    }
    // Context switches and states of every thread: a resumed thread would have run.
    let mut tasks: Vec<_> = std::fs::read_dir(format!("/proc/{pid}/task")).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
    tasks.sort();
    for t in tasks {
        let status = std::fs::read_to_string(t.join("status")).unwrap();
        for line in status.lines().filter(|x| x.starts_with("State:") || x.contains("ctxt_switches")) {
            v.push(format!("{}: {line}", t.display()));
        }
        let stat = std::fs::read_to_string(t.join("stat")).unwrap();
        let rest = &stat[stat.rfind(')').unwrap() + 2..];
        let f: Vec<&str> = rest.split(' ').collect();
        v.push(format!("utime {} stime {}", f[11], f[12]));
    }
    v
}

#[test]
fn snapshots_need_a_subscriber_and_leave_the_target_unchanged() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let (l, env) = session("readonly", &[]);
        run_env(&l, &env, &["open", "./deadlock"]).ok();
        l.ok(&["break", "transfer"]);
        l.ok(&["run"]);
        l.ok(&["bt"]);
        l.ok(&["locals"]);
        // No subscriber: no snapshot.
        let ev = std::fs::read_to_string(l.session_dir().join("events.jsonl")).unwrap();
        assert!(!ev.contains("\"type\":\"snapshot\""), "no snapshot without a subscriber");
        let pid = l.inferior_pid().unwrap();
        let before = target_state(&l, pid);
        // A subscriber connects: the current stop's snapshot is built for it.
        let sub = Sub::connect(&l, 0);
        let snap = sub.snapshot("e1", 20.0);
        assert!(arr(&snap, "threads").len() >= 2);
        let hello = sub.wait(5.0, |j| ty(j) == "hello").unwrap();
        assert_eq!(data(&hello).get("snapshots").unwrap().get("built").unwrap().as_u64(), Some(0));
        let after = target_state(&l, pid);
        assert_eq!(before.len(), after.len());
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a, b, "the snapshot changed the target");
        }
        // It still runs on as before: the breakpoint is intact.
        let c = l.ok(&["continue", "--deadline", "3"]);
        assert!(c.has("deadline passed") || c.has("breakpoint"), "{}", c.text);
    });
}

#[test]
fn a_snapshot_is_abandoned_when_the_next_command_arrives() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        // Every build takes 3 s here, unless a command arrives.
        let (l, env) = session("abandon", &[("LDB_VIZ_SNAPSHOT_DELAY_MS", "3000")]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        l.ok(&["run"]);
        let t = Instant::now();
        l.ok(&["status"]);
        let el = t.elapsed();
        assert!(el < Duration::from_millis(1500), "status waited {el:?} for the snapshot");
        // The abandoned build is tried again after that answer, and completes.
        let snap = sub.snapshot("e1", 20.0);
        assert_eq!(s(&snap, "event"), "e1");
        let h = Sub::connect(&l, 1 << 40);
        let hello = h.wait(10.0, |j| ty(j) == "hello").unwrap();
        let st = data(&hello).get("snapshots").unwrap();
        assert!(st.get("abandoned").unwrap().as_u64().unwrap() >= 1, "{hello}");
        assert_eq!(st.get("built").unwrap().as_u64(), Some(1), "{hello}");
    });
}

#[test]
fn bytes_written_to_observe_sock_are_ignored() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let (l, env) = session("ignore", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        l.ok(&["break", "main"]);
        l.ok(&["run"]);
        let pid = l.inferior_pid().unwrap();
        let sub = Sub::connect(&l, 0);
        sub.snapshot("e1", 20.0);
        // Commands, garbage and a lot of it, after the subscription line (blocking writes
        // that give up after a while: the daemon never reads them).
        let mut w = sub.stream.try_clone().unwrap();
        w.set_write_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut junk = Vec::new();
        for line in ["{\"v\":1,\"argv\":[\"kill\"]}", "{\"v\":1,\"since\":0}", "kill", "close", "\u{0}\u{1}\u{2}"] {
            junk.extend_from_slice(line.as_bytes());
            junk.push(b'\n');
        }
        junk.extend(std::iter::repeat_n(b'x', 1 << 20));
        let mut off = 0;
        let t = Instant::now();
        while off < junk.len() && t.elapsed() < Duration::from_secs(2) {
            match w.write(&junk[off..]) {
                Ok(n) => off += n,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert!(alive(pid as i32), "the program is alive");
        let st = l.ok(&["status"]);
        assert!(st.has("stopped e1"), "{}", st.text);
        // The stream goes on.
        l.ok(&["stepi"]);
        assert!(sub.snapshot("e2", 20.0).get("event").is_some());
        assert_eq!(l.inferior_pid(), Some(pid));
    });
}

#[test]
fn events_jsonl_stops_at_its_cap() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let cap = 24_000u64;
        let (l, env) = session("cap", &[("LDB_VIZ_FILE_CAP", "24000")]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        l.ok(&["run"]);
        sub.snapshot("e1", 20.0);
        for _ in 0..10 {
            l.ok(&["bt"]);
        }
        let p = l.session_dir().join("events.jsonl");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.len() as u64 <= cap, "{} bytes over the cap {cap}", text.len());
        let lines: Vec<&str> = text.lines().collect();
        let last = Json::parse(lines.last().unwrap()).unwrap();
        assert_eq!(ty(&last), "capped", "the file ends with the capped line");
        let next = data(&last).get("next_seq").unwrap().as_u64().unwrap();
        let before = Json::parse(lines[lines.len() - 2]).unwrap();
        assert_eq!(seq(&before) + 1, next, "complete up to the cap");
        // The socket stream is not affected.
        l.ok(&["status"]);
        assert!(sub.wait(10.0, |j| ty(j) == "command.end" && seq(j) > next + 3).is_some());
        let doc = documented();
        let ls: Vec<String> = lines.iter().map(|x| x.to_string()).collect();
        check_stream(&doc, &ls);
    });
}

#[test]
fn snapshot_agrees_with_the_cli_at_the_inventory_crash() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        let (l, env) = session("agree", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        let crash = l.ok(&["run"]);
        let snap = sub.snapshot("e1", 20.0);
        // The crash report's fault line is the snapshot's fault text.
        let fault = snap.get("fault").unwrap();
        assert_eq!(s(fault, "text"), "read DWORD PTR [rax+0x18] = 0xddddddddddddddf5 (not canonical)");
        assert!(crash.has(&format!("fault: {}", s(fault, "text"))), "{}", crash.text);
        // The faulting instruction: the report's `insn:` line, the fault's `insn_text`.
        assert!(crash.has(&format!("\ninsn: {}\n", s(fault, "insn_text"))), "{}", crash.text);
        assert!(s(fault, "insn_text").contains("DWORD PTR [rax+0x18]"), "{fault}");
        assert_eq!(fault.get("canonical"), Some(&Json::Bool(false)));
        // Registers of frame 0 = `ldb regs`.
        let (_, regs) = l.json(&["regs"]);
        let snap_regs: HashMap<String, Option<String>> =
            arr(snap.get("regs").unwrap(), "t1.f0").iter().map(|r| { let r = r.as_arr().unwrap(); (r[0].as_str().unwrap().to_string(), r[1].as_str().map(String::from)) }).collect();
        let mut n = 0;
        for row in arr(&regs, "registers") {
            if let Json::Obj(m) = row {
                for (k, v) in m {
                    if let Some(sv) = snap_regs.get(k) {
                        assert_eq!(sv.as_deref(), v.as_str(), "register {k}");
                        n += 1;
                    }
                }
            }
        }
        assert_eq!(n, 21, "all 21 registers compared");
        // A caller's registers = `ldb regs --frame f2` (null where `?`).
        let (_, r2) = l.json(&["regs", "--frame", "f2"]);
        let snap2: HashMap<String, Option<String>> =
            arr(snap.get("regs").unwrap(), "t1.f2").iter().map(|r| { let r = r.as_arr().unwrap(); (r[0].as_str().unwrap().to_string(), r[1].as_str().map(String::from)) }).collect();
        for row in arr(&r2, "registers") {
            if let Json::Obj(m) = row {
                for (k, v) in m {
                    if let Some(sv) = snap2.get(k) {
                        assert_eq!(sv.as_deref(), v.as_str(), "f2 register {k}");
                    }
                }
            }
        }
        // Frames = `ldb bt --full`.
        let (_, bt) = l.json(&["bt", "--full"]);
        let frames = arr(snap.get("frames").unwrap(), "t1");
        let ours = arr(&bt, "frames");
        assert_eq!(frames.len(), ours.len());
        for (f, b) in frames.iter().zip(ours) {
            assert_eq!(f.get("pc"), b.get("pc"));
            assert_eq!(f.get("fn"), b.get("func"));
            assert_eq!(f.get("line").and_then(|x| x.as_u64()), b.get("line").and_then(|x| x.as_u64()));
            assert_eq!(f.get("inlined") == Some(&Json::Bool(true)), b.get("inlined") == Some(&Json::Bool(true)));
            assert_eq!(f.get("unwind"), b.get("unwind"));
            assert_eq!(f.get("cfa"), b.get("cfa"));
        }
        assert_eq!(s(&frames[0], "args"), "n=4, items=0x403080");
        // Stack words = `ldb mem $rsp 256`.
        let (_, mem) = l.json(&["mem", "$rsp", "256"]);
        let mut bytes = Vec::new();
        for line in arr(&mem, "lines") {
            let h = s(line, "hex");
            for i in (0..h.len()).step_by(2) {
                bytes.push(u8::from_str_radix(&h[i..i + 2], 16).unwrap());
            }
        }
        let words = arr(snap.get("stack").unwrap().get("t1").unwrap(), "words");
        for (i, w) in words.iter().enumerate() {
            let w = w.as_arr().unwrap();
            let v = u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
            assert_eq!(hex(w[1].as_str().unwrap()), v, "stack word {i}");
        }
        let w0 = words[0].as_arr().unwrap();
        assert_eq!(w0[2].get("ret").and_then(|r| r.as_str()), Some("f0"), "the return address of f0: {}", words[0]);
        assert_eq!(w0[2].get("sym").and_then(|r| r.as_str()), Some("main+0x16c"));
        // Locals and arguments = `ldb locals` / `ldb args`.
        let (_, lo) = l.json(&["locals"]);
        let (_, ar) = l.json(&["args"]);
        let v = snap.get("vars").unwrap().get("t1.f0").unwrap();
        let pairs = |list: &[Json]| list.iter().map(|p| { let p = p.as_arr().unwrap(); (p[0].as_str().unwrap().to_string(), p[1].as_str().unwrap().to_string()) }).collect::<Vec<_>>();
        let cli = |j: &Json| arr(j, "variables").iter().map(|x| (s(x, "name").to_string(), s(x, "value").to_string())).collect::<Vec<_>>();
        assert_eq!(pairs(arr(v, "locals")), cli(&lo));
        assert_eq!(pairs(arr(v, "args")), cli(&ar));
        // Code = `ldb disas` from the first instruction shown.
        let insns = arr(snap.get("code").unwrap().get("t1").unwrap(), "insns");
        let (_, dis) = l.json(&["disas", s(&insns[0], "addr"), &insns.len().to_string()]);
        for (i, d) in insns.iter().zip(arr(&dis, "instructions")) {
            assert_eq!(i.get("addr"), d.get("addr"));
            assert_eq!(i.get("bytes"), d.get("bytes"));
            assert_eq!(i.get("flow"), d.get("flow"));
            // The instruction text: known for every instruction of this function.
            assert_eq!(i.get("text"), d.get("text"));
            assert!(i.get("text").and_then(|t| t.as_str()).is_some_and(|t| !t.is_empty()), "{i}");
        }
        let at_pc = insns.iter().find(|i| i.get("pc") == Some(&Json::Bool(true))).unwrap();
        assert_eq!(at_pc.get("text"), snap.get("fault").unwrap().get("insn_text"));
        assert!(insns.iter().any(|i| s(i, "addr") == "0x401420" && i.get("pc") == Some(&Json::Bool(true))));
        // Source around inventory.c:63.
        let src = snap.get("source").unwrap().get("t1").unwrap();
        assert_eq!(src.get("line").and_then(|x| x.as_u64()), Some(63));
        let first = src.get("first").unwrap().as_u64().unwrap();
        assert!(arr(src, "lines")[(63 - first) as usize].as_str().unwrap().contains("sum += it->count"));
    });
}

#[test]
fn a_null_dereference_names_its_operand() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(60, move || {
        let l = Ldb::new("fault");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "segv"]);
        let o = l.ok(&["run"]);
        // walk(0x18) reads it->key: the computed address is the reported one.
        let line = o.text.lines().find(|x| x.starts_with("fault: ")).unwrap_or_else(|| panic!("{}", o.text));
        assert!(line.starts_with("fault: read DWORD PTR [") && line.ends_with("= 0x18 (unmapped)"), "{line}");
        // The next line is the instruction, which holds that operand.
        let operand = line.strip_prefix("fault: read ").unwrap().split(" = ").next().unwrap();
        let insn = o.text.lines().skip_while(|x| !x.starts_with("fault: ")).nth(1).unwrap();
        assert!(insn.starts_with("insn: ") && insn.contains(operand), "{insn} / {operand}");
        let (_, j) = l.json(&["wait"]);
        let f = j.get("head").unwrap().get("fault").unwrap();
        assert_eq!(s(f, "kernel_addr"), "0x18");
        assert_eq!(s(f, "address"), "0x18");
    });
}

#[test]
fn frame_zero_is_named_the_same_by_every_command() {
    if examples().is_none() {
        return;
    }
    with_timeout(120, || {
        // gcc -O2 -g -no-pie: at the breakpoint on `restock` (inlined into main), the
        // inlined call to `hash` starts at the same instruction.
        let (l, env) = session("naming", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        l.ok(&["break", "restock"]);
        let r = l.ok(&["run"]);
        let want = "restock [inlined in main] (inventory.c:49)";
        let head = r.text.lines().next().unwrap();
        assert!(head.ends_with(&format!("at 0x40113d {want}")), "{head}");
        let bt = l.ok(&["bt"]);
        assert!(bt.text.lines().nth(1).unwrap().contains("restock(name=") && bt.text.lines().nth(1).unwrap().contains("(inventory.c:49)"), "{}", bt.text);
        let regs = l.ok(&["regs"]);
        assert!(regs.text.lines().next().unwrap().contains(&format!("at 0x40113d {want})")), "regs names f0 differently:\n{}", regs.text);
        let th = l.ok(&["threads"]);
        assert!(th.has(&format!("0x40113d {want}")), "{}", th.text);
        let snap = sub.snapshot("e1", 20.0);
        let t = &arr(&snap, "threads")[0];
        assert_eq!(s(t, "where"), want);
        assert_eq!(s(&arr(snap.get("frames").unwrap(), s(t, "id"))[0], "fn"), "restock");
        let stop = sub.wait(5.0, |j| ty(j) == "stop").unwrap();
        assert_eq!(s(data(&stop), "where"), want);
        // `info` still describes the address itself, every inline level included.
        let info = l.ok(&["info", "0x40113d"]);
        assert!(info.has("inline[0] hash (inlined)"), "{}", info.text);
        // gdb agrees at the breakpoint.
        if have_gdb() {
            let g = gdb_at(&examples().unwrap().dir.join("inventory"), &[], Some("restock"), &["bt 1"]);
            let f0 = g.lines().find(|x| x.starts_with("#0")).unwrap_or_else(|| panic!("{g}"));
            assert!(f0.contains("restock") && f0.contains("inventory.c:49"), "gdb: {f0}");
        }
    });
}

// ---------------------------------------------------------------------------
// Recorded event streams for the hub (LDB_WRITE_VIZ_FIXTURES=1)

struct Recorder {
    l: Ldb,
    sub: Sub,
    events: u32,
}

impl Recorder {
    /// Runs a command; after one that stops the program, waits for its snapshot (an agent
    /// reading the answer gives the daemon that time).
    fn cmd(&mut self, args: &[&str]) -> Out {
        let o = self.l.run(args);
        let e = o.text.lines().next().and_then(|x| x.split(' ').next()).filter(|x| x.starts_with('e') && x[1..].chars().all(|c| c.is_ascii_digit()) && x.len() > 1);
        if let Some(e) = e {
            if !o.has("exited") && !o.has("killed by") {
                let n: u32 = e[1..].parse().unwrap();
                if n > self.events {
                    self.events = n;
                    self.sub.snapshot(e, 30.0);
                }
            }
        }
        o
    }

    fn finish(self, file: &str) {
        let Recorder { l, sub, .. } = self;
        sub.wait(10.0, |j| ty(j) == "state" && s(data(j), "state") == "closed").expect("closed");
        let work = examples().unwrap().dir.to_str().unwrap().to_string();
        let ldb_dir = l.dir.to_str().unwrap().to_string();
        let repo = repo().to_str().unwrap().to_string();
        let name = l.session.split('-').next().unwrap().to_string();
        let lines: Vec<String> = sub
            .raw()
            .iter()
            .map(|x| x.replace(&work, "/work").replace(&ldb_dir, "$LDB_DIR").replace(&repo, "/src/llmdbg").replace(&l.session, &name))
            .collect();
        let doc = documented();
        check_stream(&doc, &lines);
        let dir = repo_path("docs/examples/viz");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), lines.join("\n") + "\n").unwrap();
    }
}

fn repo_path(p: &str) -> PathBuf {
    repo().join(p)
}

#[test]
fn fixtures() {
    if std::env::var("LDB_WRITE_VIZ_FIXTURES").ok().as_deref() != Some("1") || examples().is_none() {
        return;
    }
    with_timeout(300, || {
        // The crash-triage session of docs/examples/crash-triage.txt.
        let (l, env) = session("inventory", &[]);
        run_env(&l, &env, &["open", "./inventory"]).ok();
        let sub = Sub::connect(&l, 0);
        let mut r = Recorder { l, sub, events: 0 };
        r.cmd(&["run"]);
        r.cmd(&["bt", "--args"]);
        r.cmd(&["locals"]);
        r.cmd(&["print", "items[2]"]);
        let m = r.cmd(&["print", "recent"]);
        let p2 = m.text.split('{').nth(1).unwrap().split([',', '}']).nth(2).unwrap().trim().to_string();
        r.cmd(&["mem", &p2, "40"]);
        let init = r.cmd(&["print", "initial"]);
        let h = init.text.split("#v").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
        r.cmd(&["more", &format!("v{h}")]);
        r.cmd(&["note", "crash: total() walks recent[2], the old \"bolts\" item freed (poisoned 0xdd) by restock(); recent[] keeps dangling pointers"]);
        r.cmd(&["break", "restock"]);
        r.cmd(&["run", "--restart"]);
        r.cmd(&["args"]);
        r.cmd(&["print", "recent"]);
        r.cmd(&["break", "free"]);
        r.cmd(&["continue"]);
        r.cmd(&["regs"]);
        r.cmd(&["note", "confirmed: restock() frees the old item (rdi == recent[2]) without removing it from recent[]; fix: drop it from recent[] in restock()"]);
        r.cmd(&["journal"]);
        r.cmd(&["close"]);
        r.finish("crash-triage.events.jsonl");
        // The hang-triage session of docs/examples/hang-triage.txt.
        let (l, env) = session("deadlock", &[]);
        run_env(&l, &env, &["open", "./deadlock"]).ok();
        let sub = Sub::connect(&l, 0);
        let mut r = Recorder { l, sub, events: 0 };
        r.cmd(&["run", "--deadline", "2"]);
        r.cmd(&["bt", "--thread", "t2"]);
        r.cmd(&["bt", "--thread", "t3"]);
        r.cmd(&["frame", "t2.f2"]);
        r.cmd(&["frame", "t3.f2"]);
        r.cmd(&["continue", "--deadline", "1"]);
        r.cmd(&["note", "deadlock: transfer() holds accounts and wants audit; auditor() holds audit and wants accounts (lock order inversion)"]);
        r.cmd(&["close"]);
        r.finish("hang-triage.events.jsonl");
    });
}

// ---------------------------------------------------------------------------
// `ldb viz` and the hub's start-up handshake (docs/viz-protocol.md, section 7)

/// A stand-in for `ldb-viz` that follows the handshake: takes `hub.lock`, listens on
/// 127.0.0.1, announces itself in `hub.json`, exits with 3 when another hub holds the lock.
const FAKE_HUB: &str = r#"#!/usr/bin/env python3
import fcntl, json, os, socket, sys, time
base = os.environ["LDB_DIR"]
# `ldb viz` starts the hub in its own process group, where setsid() (the real hub's first
# call) succeeds: record whether we are a process group leader.
with open(os.path.join(base, "fake-hub-pgid"), "w") as f:
    f.write("leader" if os.getpgid(0) == os.getpid() else "member")
lk = open(os.path.join(base, "hub.lock"), "a")
try:
    fcntl.flock(lk, fcntl.LOCK_EX | fcntl.LOCK_NB)
except OSError:
    sys.exit(3)
s = socket.socket()
s.bind(("127.0.0.1", 0))
s.listen(16)
port = s.getsockname()[1]
token = os.urandom(16).hex()
hub = {"v": 1, "pid": os.getpid(), "port": port, "token": token, "url": "http://127.0.0.1:%d/?token=%s" % (port, token), "started": time.time()}
tmp = os.path.join(base, "hub.json.tmp")
fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
os.write(fd, json.dumps(hub).encode())
os.close(fd)
os.rename(tmp, os.path.join(base, "hub.json"))
s.settimeout(1)
end = time.time() + 60
while time.time() < end:
    try:
        c, _ = s.accept()
        c.close()
    except OSError:
        pass
"#;

#[test]
fn ldb_viz_starts_the_hub_once_and_prints_its_url() {
    if Command::new("python3").arg("--version").output().is_err() {
        return;
    }
    with_timeout(60, || {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-viz-{}", std::process::id()));
        let base = dir.join("base");
        std::fs::create_dir_all(&base).unwrap();
        let fake = dir.join("fake-ldb-viz");
        std::fs::write(&fake, FAKE_HUB).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let viz = |args: &[&str], hub: &Path| {
            let o = Command::new(env!("CARGO_BIN_EXE_ldb")).args(args).env("LDB_DIR", &base).env("LDB_VIZ", hub).output().unwrap();
            Out { code: o.status.code().unwrap_or(-1), text: String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr) }
        };
        let first = viz(&["viz"], &fake);
        assert_eq!(first.code, 0, "{}", first.text);
        let url = first.text.lines().next().unwrap().strip_prefix("viewer: ").unwrap().to_string();
        assert!(url.starts_with("http://127.0.0.1:") && url.contains("/?token="), "{url}");
        let token = url.split("token=").nth(1).unwrap();
        assert_eq!(token.len(), 32);
        assert!(first.has("started now"), "{}", first.text);
        assert!(first.status_line().starts_with("[viz | hub pid "), "{}", first.text);
        let hub: Json = Json::parse(&std::fs::read_to_string(base.join("hub.json")).unwrap()).unwrap();
        let pid = hub.get("pid").unwrap().as_i64().unwrap() as i32;
        // hub.log holds the URL with the token: private. The hub is not made a process
        // group leader (its own setsid() must succeed).
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(base.join("hub.log")).unwrap().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(base.join("fake-hub-pgid")).unwrap(), "member");
        // Again: the same hub, not a second one.
        let again = viz(&["--json", "viz"], &fake);
        assert_eq!(again.code, 0, "{}", again.text);
        let j = again.json();
        assert_eq!(s(j.get("head").unwrap(), "url"), url);
        assert_eq!(j.get("head").unwrap().get("started"), Some(&Json::Bool(false)));
        assert_eq!(j.get("head").unwrap().get("hub_pid").and_then(|p| p.as_i64()), Some(pid as i64));
        // A dead hub is replaced.
        let _ = ldb_sys::kill(pid, ldb_sys::SIGKILL);
        let t = Instant::now();
        while alive(pid) && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let third = viz(&["viz"], &fake);
        assert_eq!(third.code, 0, "{}", third.text);
        assert!(third.has("started now") && !third.has(&url), "{}", third.text);
        let hub: Json = Json::parse(&std::fs::read_to_string(base.join("hub.json")).unwrap()).unwrap();
        let pid = hub.get("pid").unwrap().as_i64().unwrap() as i32;
        let _ = ldb_sys::kill(pid, ldb_sys::SIGKILL);
        let t = Instant::now();
        while alive(pid) && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        // No hub binary: a clear error naming the fix.
        let missing = viz(&["viz"], &dir.join("no-such-ldb-viz"));
        assert_eq!(missing.code, 1, "{}", missing.text);
        assert!(missing.has("error: LDB_VIZ names") && missing.has("fix:"), "{}", missing.text);
        let ldb_dir = Path::new(env!("CARGO_BIN_EXE_ldb")).parent().unwrap().to_path_buf();
        if !ldb_dir.join("ldb-viz").exists() {
            let o = Command::new(env!("CARGO_BIN_EXE_ldb")).arg("viz").env("LDB_DIR", &base).env_remove("LDB_VIZ").env("PATH", &dir).output().unwrap();
            let t = String::from_utf8_lossy(&o.stdout);
            assert_eq!(o.status.code(), Some(1), "{t}");
            assert!(t.contains("the viewer hub ldb-viz is not installed") && t.contains("fix: cargo build --release -p ldb-viz"), "{t}");
        }
    });
}
