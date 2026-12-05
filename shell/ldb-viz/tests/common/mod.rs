//! Test helpers: a fake daemon publishing on `observe.sock` as `docs/viz-protocol.md`
//! describes, a hub started in-process against a temporary base directory, and small HTTP
//! and Server-Sent Events clients written on the standard library.

#![allow(dead_code)]

use ldb_viz::json::Json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// The recorded fixtures of `docs/examples/viz` when the daemon side has produced them,
/// else the hand-written ones of `tests/fixtures`.
pub fn recorded_or_hand() -> Vec<PathBuf> {
    let rec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/viz");
    let mut v: Vec<PathBuf> = ["crash-triage.events.jsonl", "hang-triage.events.jsonl"].iter().map(|n| rec.join(n)).filter(|p| p.is_file()).collect();
    if v.is_empty() {
        v = vec![fixture_path("hand-inventory.events.jsonl"), fixture_path("hand-deadlock.events.jsonl")];
    }
    v
}

pub fn lines_of(p: &Path) -> Vec<Json> {
    std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.trim().is_empty()).map(|l| Json::parse(l).unwrap()).collect()
}

/// A fresh, private, short directory (Unix socket paths are limited to 107 bytes).
pub fn temp_base(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("v{}-{}-{}", std::process::id(), tag, N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    ldb_viz::base::ensure_private_dir(&d).unwrap();
    d
}

pub fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

// ------------------------------------------------------------------------------------
// The fake daemon.

struct FdInner {
    /// Every event of the sequence published so far: (seq, type, line).
    events: Vec<(u64, String, String)>,
    /// Oldest seq the "ring" still holds (older ones are gone: a subscriber asking for
    /// them gets a resync).
    ring_from: u64,
    subs: Vec<UnixStream>,
    /// The subscription lines received, in order.
    sub_lines: Vec<String>,
    /// Bytes received from subscribers after their subscription line (must stay 0).
    extra_bytes: Arc<AtomicUsize>,
    file: Option<std::fs::File>,
    seq: u64,
    t: f64,
}

pub struct FakeDaemon {
    pub name: String,
    pub dir: PathBuf,
    pub id: String,
    inner: Arc<Mutex<FdInner>>,
    /// Held by a test to make new subscriptions wait.
    pub gate: Arc<Mutex<()>>,
    stop: Arc<AtomicBool>,
}

fn envelope(name: &str, id: &str, seq: u64, ts: f64, ty: &str, data: Json) -> String {
    Json::obj().with("v", 1u64).with("session", name).with("daemon", id).with("seq", seq).with("ts", ts).with("type", ty).with("data", data).to_line()
}

impl FakeDaemon {
    /// Starts listening on `<base>/<name>/observe.sock`; with `file`, also writes
    /// `events.jsonl` as the daemon does.
    pub fn start(base: &Path, name: &str, id: &str, file: bool) -> FakeDaemon {
        let dir = base.join(name);
        ldb_viz::base::ensure_private_dir(&dir).unwrap();
        let sock = dir.join("observe.sock");
        let _ = std::fs::remove_file(&sock);
        let l = UnixListener::bind(&sock).unwrap();
        l.set_nonblocking(true).unwrap();
        let mut f = None;
        if file {
            let mut fh = std::fs::File::create(dir.join("events.jsonl")).unwrap();
            let hello = Json::obj().with("protocol", 1u64).with("daemon_pid", 1u64).with("started", 1.0).with("program", Json::Null).with("build_id", Json::Null).with("oldest", 0u64).with("newest", 0u64).with("follows", "file").with("replay", 0u64);
            writeln!(fh, "{}", envelope(name, id, 0, 1764932690.0, "hello", hello)).unwrap();
            f = Some(fh);
        }
        let inner = Arc::new(Mutex::new(FdInner { events: Vec::new(), ring_from: 1, subs: Vec::new(), sub_lines: Vec::new(), extra_bytes: Arc::new(AtomicUsize::new(0)), file: f, seq: 0, t: 1764932690.0 }));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(Mutex::new(()));
        let (i2, s2, g2, n2, id2) = (inner.clone(), stop.clone(), gate.clone(), name.to_string(), id.to_string());
        std::thread::spawn(move || {
            while !s2.load(Ordering::SeqCst) {
                match l.accept() {
                    Ok((c, _)) => {
                        let (i3, g3, n3, id3) = (i2.clone(), g2.clone(), n2.clone(), id2.clone());
                        std::thread::spawn(move || serve_sub(c, &i3, &g3, &n3, &id3));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        FakeDaemon { name: name.to_string(), dir, id: id.to_string(), inner, gate, stop }
    }

    /// Publishes an event of the sequence (next seq) or, for `seq0` types, a
    /// connection-level one (heartbeat).
    pub fn publish(&self, ty: &str, data: Json) -> u64 {
        let mut g = self.inner.lock().unwrap();
        g.t += 0.01;
        let seq0 = matches!(ty, "hello" | "resync" | "heartbeat" | "capped");
        let seq = if seq0 { 0 } else { g.seq + 1 };
        if !seq0 {
            g.seq = seq;
        }
        let line = envelope(&self.name, &self.id, seq, g.t, ty, data);
        if !seq0 {
            g.events.push((seq, ty.to_string(), line.clone()));
            if let Some(f) = g.file.as_mut() {
                writeln!(f, "{line}").unwrap();
            }
        }
        let mut keep = Vec::new();
        for mut s in g.subs.drain(..) {
            if s.write_all(format!("{line}\n").as_bytes()).is_ok() {
                keep.push(s);
            }
        }
        g.subs = keep;
        seq
    }

    /// Publishes every event of a recording (rewriting session, daemon and seq; the
    /// recording's `hello` lines are skipped, the fake daemon sends its own).
    pub fn publish_recording(&self, path: &Path) -> usize {
        let mut n = 0;
        for ev in lines_of(path) {
            let ty = ev.str_of("type").unwrap().to_string();
            if ty == "hello" || ty == "capped" {
                continue;
            }
            self.publish(&ty, ev.get("data").cloned().unwrap_or(Json::obj()));
            n += 1;
        }
        n
    }

    pub fn seq(&self) -> u64 {
        self.inner.lock().unwrap().seq
    }

    pub fn subscription_lines(&self) -> Vec<String> {
        self.inner.lock().unwrap().sub_lines.clone()
    }

    pub fn subscribers(&self) -> usize {
        self.inner.lock().unwrap().subs.len()
    }

    pub fn extra_bytes(&self) -> usize {
        self.inner.lock().unwrap().extra_bytes.load(Ordering::SeqCst)
    }

    /// Forgets events older than `seq` (as a ring that wrapped).
    pub fn set_ring_from(&self, seq: u64) {
        self.inner.lock().unwrap().ring_from = seq;
    }

    /// Drops every subscriber (what the daemon does to one that fell behind).
    pub fn drop_subscribers(&self) {
        let mut g = self.inner.lock().unwrap();
        for s in g.subs.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    /// The daemon exits: last `state: closed`, then the socket goes away.
    pub fn exit(&self) {
        let st = Json::obj().with("state", "closed").with("program", Json::Null).with("pid", Json::Null).with("run", 0u64).with("event", Json::Null).with("reason", Json::Null).with("thread", Json::Null).with("threads", 0u64).with("breakpoints", 0u64).with("busy", Json::Null);
        self.publish("state", st);
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_file(self.dir.join("observe.sock"));
        self.drop_subscribers();
    }

    /// The daemon dies without a word (killed): the socket file stays, nobody listens.
    pub fn crash(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.drop_subscribers();
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn serve_sub(c: UnixStream, inner: &Arc<Mutex<FdInner>>, gate: &Arc<Mutex<()>>, name: &str, id: &str) {
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let Ok(sub) = Json::parse(line.trim()) else { return };
    let _g = gate.lock().unwrap();
    let mut g = inner.lock().unwrap();
    g.sub_lines.push(line.trim().to_string());
    let mut since = sub.u64_of("since").unwrap_or(0);
    if sub.str_of("daemon").is_some_and(|d| d != id) {
        since = 0;
    }
    let newest = g.seq;
    let oldest = g.events.iter().find(|e| e.0 >= g.ring_from).map_or(0, |e| e.0);
    let replay = g.events.is_empty() || since + 1 >= oldest.max(1) && since <= newest;
    let mut out = String::new();
    g.t += 0.001;
    let follows = if replay { if since < newest { "replay" } else { "live" } } else { "resync" };
    let hello = Json::obj().with("protocol", 1u64).with("daemon_pid", 1u64).with("started", 1.0).with("program", Json::Null).with("build_id", Json::Null).with("oldest", oldest).with("newest", newest).with("follows", follows).with("replay", if replay { newest.saturating_sub(since) } else { 0 });
    out.push_str(&envelope(name, id, 0, g.t, "hello", hello));
    out.push('\n');
    if replay {
        for (s, _, l) in &g.events {
            if *s > since {
                out.push_str(l);
                out.push('\n');
            }
        }
    } else {
        let rs = Json::obj().with("asked", since).with("oldest", oldest).with("newest", newest);
        out.push_str(&envelope(name, id, 0, g.t, "resync", rs));
        out.push('\n');
        let mut copies: Vec<&(u64, String, String)> = Vec::new();
        for ty in ["state", "run", "breakpoints", "modules", "stop", "snapshot"] {
            if let Some(e) = g.events.iter().rev().find(|e| e.1 == ty) {
                copies.push(e);
            }
        }
        copies.sort_by_key(|e| e.0);
        for e in copies {
            out.push_str(&e.2);
            out.push('\n');
        }
    }
    let mut w = c.try_clone().unwrap();
    if w.write_all(out.as_bytes()).is_err() {
        return;
    }
    g.subs.push(w);
    let extra = g.extra_bytes.clone();
    drop(g);
    drop(_g);
    // The daemon never reads after the subscription line; the fake counts what arrives,
    // to check that the hub never sends anything more.
    let _ = c.set_read_timeout(None);
    let mut buf = [0u8; 256];
    let _ = r.get_ref().set_read_timeout(None);
    loop {
        let pending = r.buffer().len();
        if pending > 0 {
            extra.fetch_add(pending, Ordering::SeqCst);
            r.consume(pending);
        }
        match r.get_mut().read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                extra.fetch_add(n, Ordering::SeqCst);
            }
        }
    }
}

// ------------------------------------------------------------------------------------
// The hub, HTTP and SSE.

pub struct TestHub {
    pub run: ldb_viz::Running,
    pub base: PathBuf,
}

impl TestHub {
    pub fn start(base: &Path, fixtures: Vec<PathBuf>, limits: ldb_viz::server::Limits) -> TestHub {
        let l = ldb_viz::bind(Some(0)).unwrap();
        let opts = ldb_viz::Options { port: None, base: base.to_path_buf(), fixtures, discover: true, limits };
        TestHub { run: ldb_viz::start(l, &opts).unwrap(), base: base.to_path_buf() }
    }

    pub fn port(&self) -> u16 {
        self.run.port
    }

    pub fn tok(&self) -> String {
        format!("token={}", self.run.token)
    }

    /// GET `path` (the token is added to the query).
    pub fn get(&self, path: &str) -> Resp {
        let sep = if path.contains('?') { '&' } else { '?' };
        request(self.port(), &format!("GET {path}{sep}{} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", self.tok(), self.port()))
    }

    pub fn get_json(&self, path: &str) -> Json {
        let r = self.get(path);
        assert_eq!(r.status, 200, "GET {path}: {}", r.body);
        Json::parse(&r.body).unwrap()
    }

    pub fn sessions(&self) -> Vec<Json> {
        self.get_json("/api/v1/sessions").get("sessions").and_then(Json::as_arr).unwrap().to_vec()
    }

    pub fn session(&self, name: &str) -> Option<Json> {
        self.sessions().into_iter().find(|s| s.str_of("name") == Some(name))
    }

    pub fn state(&self, id: &str) -> Json {
        self.get_json(&format!("/api/v1/sessions/{id}/state"))
    }
}

impl Drop for TestHub {
    fn drop(&mut self) {
        self.run.stop.store(true, Ordering::SeqCst);
        self.run.hub.shutdown();
        // The temporary base directory is this test's own (see `temp_base`).
        if self.base.starts_with(env!("CARGO_TARGET_TMPDIR")) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }
}

#[derive(Debug)]
pub struct Resp {
    pub status: u16,
    pub head: String,
    pub body: String,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

/// Sends raw bytes and reads the whole response (the hub closes after each).
pub fn request(port: u16, raw: &str) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let _ = s.write_all(raw.as_bytes());
    read_response(s)
}

pub fn read_response(mut s: TcpStream) -> Resp {
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Resp { status, head: head.to_string(), body: body.to_string() }
}

/// One Server-Sent Event.
#[derive(Debug, Clone)]
pub struct Sse {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
}

impl Sse {
    pub fn json(&self) -> Json {
        Json::parse(&self.data).unwrap()
    }
}

pub struct SseClient {
    pub r: BufReader<TcpStream>,
    pub status: u16,
    pub head: String,
}

impl SseClient {
    /// Opens the stream; `extra` are additional header lines (`Last-Event-ID: 3\r\n`).
    pub fn open(port: u16, query: &str, extra: &str) -> SseClient {
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut w = s.try_clone().unwrap();
        write!(w, "GET /api/v1/stream?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n{extra}\r\n").unwrap();
        let mut r = BufReader::new(s);
        let mut head = String::new();
        loop {
            let mut l = String::new();
            if r.read_line(&mut l).unwrap() == 0 || l == "\r\n" {
                break;
            }
            head.push_str(&l);
        }
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        SseClient { r, status, head }
    }

    /// The next event (comments and `retry:` skipped); `None` at the end of the stream.
    pub fn next(&mut self) -> Option<Sse> {
        let (mut id, mut event, mut data): (Option<String>, String, Vec<String>) = (None, "message".into(), Vec::new());
        let mut any = false;
        loop {
            let mut l = String::new();
            match self.r.read_line(&mut l) {
                Ok(0) | Err(_) => return None,
                Ok(_) => {}
            }
            let l = l.trim_end_matches(['\n', '\r']);
            if l.is_empty() {
                if any && !data.is_empty() {
                    return Some(Sse { id, event, data: data.join("\n") });
                }
                any = false;
                continue;
            }
            if l.starts_with(':') {
                continue;
            }
            let (k, v) = l.split_once(':').map(|(k, v)| (k, v.strip_prefix(' ').unwrap_or(v))).unwrap_or((l, ""));
            any = true;
            match k {
                "id" => id = Some(v.to_string()),
                "event" => event = v.to_string(),
                "data" => data.push(v.to_string()),
                _ => {}
            }
        }
    }

    /// Reads events until `f` accepts one; panics at the end of the stream.
    pub fn until(&mut self, mut f: impl FnMut(&Sse) -> bool) -> Sse {
        loop {
            let e = self.next().expect("stream ended");
            if f(&e) {
                return e;
            }
        }
    }
}

pub fn quick_limits() -> ldb_viz::server::Limits {
    ldb_viz::server::Limits { head_deadline: Duration::from_millis(1500), write_timeout: Duration::from_secs(1), keepalive: Duration::from_millis(500), max_conns: 64 }
}
