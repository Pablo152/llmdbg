//! The live viewer's event bus (PRD F-80 to F-84; wire format in `docs/viz-protocol.md`).
//!
//! The daemon publishes what happens in the session as events: one JSON line each,
//! `{v, session, daemon, seq, ts, type, data}`. Publishing (`Obs::emit`) assigns the next
//! `seq`, appends the line to an in-memory ring (4,096 events, 64 MiB), to `events.jsonl`
//! in the session directory (capped at 64 MiB) and to the queue of each subscriber, and
//! never waits for anyone: each subscriber of `observe.sock` has its own writer thread
//! that drains its queue with non-blocking writes, and a subscriber whose queue would
//! exceed 1,000 events or 4 MiB is dropped (it reconnects and gets a replay or a resync).
//!
//! The socket is publish-only: after the one subscription line `{"v":1,"since":N}` the
//! daemon never reads from it again.
//!
//! Snapshots (`snapshot.rs`) are built here, after a command's answer has been written,
//! only while a subscriber is connected, holding the session lock but giving it up as
//! soon as another command arrives (`arrivals` changes): the snapshot is then abandoned
//! and tried again after that command's answer.
//!
//! The hooks the rest of the session calls (`on_*`, `sync`) are no-ops when the bus is
//! disabled (in-process tests, `Obs::default()`).

use crate::json::{addr, Json};
use crate::paths::SessionPaths;
use crate::session::{Session, Shared};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

pub const VERSION: u64 = 1;
pub const RING_EVENTS: usize = 4096;
pub const RING_BYTES: usize = 64 << 20;
pub const QUEUE_EVENTS: usize = 1000;
pub const QUEUE_BYTES: usize = 4 << 20;
pub const FILE_CAP: u64 = 64 << 20;
/// Room kept below the cap for the `capped` line.
pub const FILE_RESERVE: u64 = 4096;
pub const MAX_LINE: usize = 1 << 20;
/// Longest `command.end` text.
pub const MAX_TEXT: usize = 256 << 10;
/// Longest subscription line.
pub const MAX_SUBSCRIPTION: usize = 4096;
/// Output events: at most this many lines and bytes per tick (5 ticks a second).
const OUT_LINES: usize = 50;
const OUT_BYTES: usize = 8 << 10;
const OUT_LINE_CHARS: usize = 400;
const TICK: Duration = Duration::from_millis(200);

fn now_ts() -> f64 {
    (crate::journal::now_secs() * 1000.0).round() / 1000.0
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// One published line (ends with `\n`).
pub struct Line {
    pub seq: u64,
    pub kind: &'static str,
    pub text: String,
}

type Ev = Arc<Line>;

/// Registers of every thread at one stop, for `changed` in the next snapshot.
#[derive(Clone, Debug)]
pub struct StopRegs {
    pub run: u32,
    pub event: u32,
    pub regs: Vec<(String, ldb_target::Regs)>,
}

struct Sub {
    q: Mutex<SubQ>,
    cv: Condvar,
    stream: UnixStream,
}

#[derive(Default)]
struct SubQ {
    initial: Vec<Ev>,
    items: VecDeque<Ev>,
    bytes: usize,
    dropped: bool,
}

#[derive(Clone)]
struct Running {
    id: Option<String>,
    cmd: String,
    client: i64,
    since: f64,
    started: Instant,
    deadline: Option<f64>,
    runs: bool,
}

#[derive(Clone)]
struct RunLive {
    pid: i32,
}

#[derive(Default)]
struct OutTail {
    offset: u64,
    partial: Vec<u8>,
    partial_since: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    seq: u64,
    ring: VecDeque<Ev>,
    ring_bytes: usize,
    subs: Vec<Arc<Sub>>,
    file: Option<File>,
    file_bytes: u64,
    file_capped: bool,
    /// The latest event of each kind that a resync repeats.
    latest: Vec<(&'static str, Ev)>,
    last_state: String,
    last_bps: String,
    last_mods: String,
    program: Option<String>,
    build_id: Option<String>,
    run: u32,
    run_live: Option<RunLive>,
    run_ended_at: Option<Instant>,
    /// Registers at the previous and the last stop.
    prev_stop: Option<StopRegs>,
    last_stop: Option<StopRegs>,
    cur_event: Option<u32>,
    /// The stop whose snapshot was published last.
    snap_for: Option<u32>,
    running: Option<Running>,
    cmd_seq: u64,
    /// Commands in progress: id, client, argv joined.
    inflight: Vec<(String, i64, String)>,
    out: OutTail,
}

/// The bus of one daemon.
pub struct Bus {
    session: String,
    daemon: String,
    started: f64,
    paths: SessionPaths,
    inner: Mutex<Inner>,
    /// Counts command arrivals: a snapshot build gives up when it changes.
    arrivals: AtomicU64,
    building: AtomicBool,
    live_subs: AtomicUsize,
    shutdown: AtomicBool,
    built: AtomicU64,
    abandoned: AtomicU64,
    /// Test hook: extra time a snapshot build takes (`LDB_VIZ_SNAPSHOT_DELAY_MS`).
    delay: Duration,
    /// The ring's size and the file's cap (`LDB_VIZ_RING_EVENTS`, `LDB_VIZ_FILE_CAP`: test
    /// hooks; `RING_EVENTS` and `FILE_CAP` otherwise).
    ring_events: usize,
    file_cap: u64,
    /// A subscriber's queue limit in events (`LDB_VIZ_QUEUE_EVENTS`: test hook).
    queue_events: usize,
    /// Held while reading new program output (the ticker and the end of a command).
    out_lock: Mutex<()>,
    shared: Mutex<Weak<Shared>>,
}

/// A handle on the bus; disabled (`Obs::default()`) it does nothing.
#[derive(Clone, Default)]
pub struct Obs(Option<Arc<Bus>>);

impl Obs {
    /// Starts the bus of a daemon: rotates `events.jsonl`, binds `observe.sock`, starts the
    /// output and heartbeat ticker. Without a usable socket path the bus still writes the
    /// file.
    pub fn start(paths: &SessionPaths) -> Obs {
        let events = paths.dir.join("events.jsonl");
        if events.exists() {
            let _ = std::fs::rename(&events, paths.dir.join("events.prev.jsonl"));
        }
        let file = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&events).ok();
        let started = now_ts();
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
        let delay = env("LDB_VIZ_SNAPSHOT_DELAY_MS").map(Duration::from_millis).unwrap_or_default();
        let ring_events = env("LDB_VIZ_RING_EVENTS").map(|n| n.clamp(1, RING_EVENTS as u64) as usize).unwrap_or(RING_EVENTS);
        let queue_events = env("LDB_VIZ_QUEUE_EVENTS").map(|n| n.clamp(1, QUEUE_EVENTS as u64) as usize).unwrap_or(QUEUE_EVENTS);
        let file_cap = env("LDB_VIZ_FILE_CAP").map(|n| n.clamp(2 * FILE_RESERVE, FILE_CAP)).unwrap_or(FILE_CAP);
        let out_offset = std::fs::metadata(&paths.output).map(|m| m.len()).unwrap_or(0);
        let bus = Arc::new(Bus {
            session: paths.name.clone(),
            daemon: format!("{}-{}", std::process::id(), (started * 1000.0) as u64),
            started,
            paths: paths.clone(),
            inner: Mutex::new(Inner { file, out: OutTail { offset: out_offset, ..Default::default() }, ..Default::default() }),
            arrivals: AtomicU64::new(0),
            building: AtomicBool::new(false),
            live_subs: AtomicUsize::new(0),
            shutdown: AtomicBool::new(false),
            built: AtomicU64::new(0),
            abandoned: AtomicU64::new(0),
            delay,
            ring_events,
            file_cap,
            queue_events,
            out_lock: Mutex::new(()),
            shared: Mutex::new(Weak::new()),
        });
        {
            let mut g = bus.lock();
            let hello = bus.hello_line(&g, 0, 0, "file", 0);
            let n = hello.text.len() as u64;
            if let Some(f) = &mut g.file {
                let _ = f.write_all(hello.text.as_bytes());
            }
            g.file_bytes += n;
        }
        let obs = Obs(Some(bus.clone()));
        let b = Arc::downgrade(&bus);
        let _ = std::thread::Builder::new().name("ldb-observe-tick".into()).spawn(move || ticker(b));
        obs
    }

    pub fn enabled(&self) -> bool {
        self.0.is_some()
    }

    /// Binds `observe.sock` and starts accepting subscribers (after `Shared` exists, so that
    /// a subscription can start a snapshot). Returns an error message when it cannot.
    pub fn listen(&self, shared: &Arc<Shared>) -> Result<(), String> {
        let Some(bus) = &self.0 else { return Ok(()) };
        *bus.shared.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(shared);
        let path = bus.paths.dir.join("observe.sock");
        if path.as_os_str().len() > crate::paths::MAX_SOCKET_PATH {
            return Err(format!("{} is longer than {} bytes: no live viewer for this session", path.display(), crate::paths::MAX_SOCKET_PATH));
        }
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).map_err(|e| format!("cannot listen on {}: {e}", path.display()))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let b = bus.clone();
        std::thread::Builder::new()
            .name("ldb-observe".into())
            .spawn(move || {
                for c in l.incoming() {
                    if b.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(c) = c else { continue };
                    let b = b.clone();
                    let _ = std::thread::Builder::new().name("ldb-observe-sub".into()).spawn(move || subscriber(b, c));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Publishes an event; returns its `seq` (0 when disabled).
    pub fn emit(&self, kind: &'static str, data: Json) -> u64 {
        match &self.0 {
            Some(b) => b.emit(kind, data),
            None => 0,
        }
    }

    /// A command arrived (before anything else happens to it).
    pub fn arrival(&self) {
        if let Some(b) = &self.0 {
            b.arrivals.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// `command.start`; returns the command id.
    pub fn command_start(&self, req: &crate::proto::Request) -> Option<String> {
        let b = self.0.as_ref()?;
        let class = match req.argv.first().and_then(|c| crate::cmdline::find(c)).map(|s| s.class) {
            Some(crate::cmdline::Class::Read) => "read",
            Some(crate::cmdline::Class::Control) => "control",
            Some(crate::cmdline::Class::Special) => "special",
            None => "unknown",
        };
        let id = {
            let mut g = b.lock();
            g.cmd_seq += 1;
            let id = format!("c{}", g.cmd_seq);
            g.inflight.push((id.clone(), req.client, req.argv.join(" ")));
            if g.inflight.len() > 64 {
                g.inflight.remove(0);
            }
            id
        };
        b.emit(
            "command.start",
            Json::obj()
                .with("id", id.as_str())
                .with("client", req.client)
                .with("argv", req.argv.clone())
                .with("budget", req.budget)
                .with("format", if req.format == crate::out::Format::Json { "json" } else { "text" })
                .with("class", class),
        );
        Some(id)
    }

    /// `command.end`, after the answer was written.
    pub fn command_end(&self, id: Option<String>, resp: &crate::proto::Response, started: Instant) {
        let Some(b) = &self.0 else { return };
        let Some(id) = id else { return };
        let event = {
            let mut g = b.lock();
            g.inflight.retain(|x| x.0 != id);
            g.cur_event
        };
        let body = &resp.body;
        let (text, text_cut) = if body.len() > MAX_TEXT {
            let mut n = MAX_TEXT;
            while !body.is_char_boundary(n) {
                n -= 1;
            }
            (&body[..n], true)
        } else {
            (body.as_str(), false)
        };
        b.emit(
            "command.end",
            Json::obj()
                .with("id", id.as_str())
                .with("exit", resp.exit)
                .with("text", text)
                .with("text_cut", text_cut)
                .with("tokens", crate::out::tokens(body.len()))
                .with("cut", resp.cut)
                .with("handles", handles_offered(body))
                .with("ms", round3(started.elapsed().as_secs_f64() * 1000.0))
                .with("event", Json::from(event.map(|e| format!("e{e}")))),
        );
    }

    /// After an answer was written: builds the current stop's snapshot if someone watches.
    pub fn after_answer(&self) {
        if let Some(b) = &self.0 {
            b.try_build();
        }
    }

    /// The daemon is exiting: a last `state`, a moment for the writers, the socket removed.
    pub fn shutdown(&self) {
        let Some(b) = &self.0 else { return };
        tail_output(b);
        let mut st = Json::obj().with("state", "closed");
        {
            let g = b.lock();
            st.set("program", Json::from(g.program.clone()));
            st.set("pid", Json::Null);
            st.set("run", g.run);
            st.set("event", Json::from(g.cur_event.map(|e| format!("e{e}"))));
            st.set("reason", Json::Null);
            st.set("thread", Json::Null);
            st.set("threads", 0u64);
            st.set("breakpoints", 0u64);
            st.set("busy", Json::Null);
        }
        b.emit("state", st);
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(300) {
            let pending = {
                let g = b.lock();
                g.subs.iter().any(|s| {
                    let q = s.q.lock().unwrap_or_else(|e| e.into_inner());
                    !q.dropped && (!q.items.is_empty() || !q.initial.is_empty())
                })
            };
            if !pending {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        b.shutdown.store(true, Ordering::SeqCst);
        let subs = std::mem::take(&mut b.lock().subs);
        for s in subs {
            b.drop_sub(&s);
        }
        let _ = std::fs::remove_file(b.paths.dir.join("observe.sock"));
    }

    /// Snapshot counters: (built, abandoned).
    pub fn snapshot_stats(&self) -> (u64, u64) {
        match &self.0 {
            Some(b) => (b.built.load(Ordering::SeqCst), b.abandoned.load(Ordering::SeqCst)),
            None => (0, 0),
        }
    }

    pub fn subscribers(&self) -> usize {
        self.0.as_ref().map(|b| b.live_subs.load(Ordering::SeqCst)).unwrap_or(0)
    }
}

/// The handles an answer offers: `ldb more hN` and `#vN` in it.
fn handles_offered(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let b = body.as_bytes();
    let mut push = |h: String| {
        if !out.contains(&h) {
            out.push(h);
        }
    };
    let digits = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"ldb more h") {
            let n = digits(i + 10);
            if n > 0 {
                push(format!("h{}", &body[i + 10..i + 10 + n]));
            }
            i += 10 + n;
            continue;
        }
        if b[i..].starts_with(b"#v") {
            let n = digits(i + 2);
            if n > 0 {
                push(format!("v{}", &body[i + 2..i + 2 + n]));
            }
            i += 2 + n;
            continue;
        }
        i += 1;
    }
    out
}

impl Bus {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn envelope(&self, seq: u64, kind: &'static str, data: Json) -> Line {
        let j = Json::obj()
            .with("v", VERSION)
            .with("session", self.session.as_str())
            .with("daemon", self.daemon.as_str())
            .with("seq", seq)
            .with("ts", Json::Float(now_ts()))
            .with("type", kind)
            .with("data", data);
        let mut text = j.to_string();
        text.push('\n');
        Line { seq, kind, text }
    }

    fn hello_line(&self, g: &Inner, oldest: u64, newest: u64, follows: &str, replay: usize) -> Line {
        let (program, build_id) = (g.program.clone(), g.build_id.clone());
        self.envelope(
            0,
            "hello",
            Json::obj()
                .with("protocol", VERSION)
                .with("daemon_pid", std::process::id())
                .with("started", Json::Float(self.started))
                .with("program", Json::from(program))
                .with("build_id", Json::from(build_id))
                .with("oldest", oldest)
                .with("newest", newest)
                .with("follows", follows)
                .with("replay", replay)
                .with(
                    "limits",
                    Json::obj()
                        .with("ring_events", self.ring_events)
                        .with("ring_bytes", RING_BYTES)
                        .with("queue_events", self.queue_events)
                        .with("queue_bytes", QUEUE_BYTES)
                        .with("file_bytes", self.file_cap)
                        .with("max_line", MAX_LINE),
                )
                .with("snapshots", Json::obj().with("built", self.built.load(Ordering::SeqCst)).with("abandoned", self.abandoned.load(Ordering::SeqCst))),
        )
    }

    fn emit(&self, kind: &'static str, data: Json) -> u64 {
        let mut g = self.lock();
        g.seq += 1;
        let seq = g.seq;
        let ev: Ev = Arc::new(self.envelope(seq, kind, data));
        self.publish(&mut g, ev);
        seq
    }

    /// Ring, file, latest, subscribers (the bus locked).
    fn publish(&self, g: &mut Inner, ev: Ev) {
        let n = ev.text.len();
        g.ring.push_back(ev.clone());
        g.ring_bytes += n;
        while g.ring.len() > self.ring_events || (g.ring_bytes > RING_BYTES && g.ring.len() > 1) {
            if let Some(x) = g.ring.pop_front() {
                g.ring_bytes -= x.text.len();
            }
        }
        if !g.file_capped && g.file.is_some() {
            if g.file_bytes + n as u64 > self.file_cap - FILE_RESERVE {
                g.file_capped = true;
                let line = self.envelope(0, "capped", Json::obj().with("next_seq", ev.seq).with("bytes", g.file_bytes));
                if let Some(f) = &mut g.file {
                    let _ = f.write_all(line.text.as_bytes());
                }
                g.file_bytes += line.text.len() as u64;
            } else {
                if let Some(f) = &mut g.file {
                    let _ = f.write_all(ev.text.as_bytes());
                }
                g.file_bytes += n as u64;
            }
        }
        if matches!(ev.kind, "state" | "run" | "breakpoints" | "modules" | "stop" | "snapshot") {
            match g.latest.iter_mut().find(|x| x.0 == ev.kind) {
                Some(x) => x.1 = ev.clone(),
                None => g.latest.push((ev.kind, ev.clone())),
            }
        }
        self.fan_out(g, &ev);
    }

    /// Queues a line for every subscriber, dropping those that fall behind.
    fn fan_out(&self, g: &mut Inner, ev: &Ev) {
        let n = ev.text.len();
        let mut gone = false;
        for s in &g.subs {
            let mut q = s.q.lock().unwrap_or_else(|e| e.into_inner());
            if q.dropped {
                gone = true;
                continue;
            }
            if q.items.len() + 1 > self.queue_events || q.bytes + n > QUEUE_BYTES {
                drop(q);
                self.drop_sub(s);
                gone = true;
                continue;
            }
            q.items.push_back(ev.clone());
            q.bytes += n;
            drop(q);
            s.cv.notify_one();
        }
        if gone {
            g.subs.retain(|s| !s.q.lock().unwrap_or_else(|e| e.into_inner()).dropped);
        }
    }

    fn drop_sub(&self, s: &Sub) {
        let mut q = s.q.lock().unwrap_or_else(|e| e.into_inner());
        if !q.dropped {
            q.dropped = true;
            q.items.clear();
            q.initial.clear();
            q.bytes = 0;
            self.live_subs.fetch_sub(1, Ordering::SeqCst);
            let _ = s.stream.shutdown(std::net::Shutdown::Both);
        }
        drop(q);
        s.cv.notify_all();
    }

    /// Registers a subscriber that asked for events after `since`: its first lines are the
    /// hello and the replay (or the resync and the latest state), then live events.
    fn register(&self, stream: UnixStream, since: u64) -> Arc<Sub> {
        let mut g = self.lock();
        let newest = g.seq;
        let oldest = g.ring.front().map(|e| e.seq).unwrap_or(newest + 1);
        let mut initial: Vec<Ev> = Vec::new();
        let complete = since <= newest && (since + 1 >= oldest || newest == 0);
        if complete {
            let replay: Vec<Ev> = g.ring.iter().filter(|e| e.seq > since).cloned().collect();
            let follows = if replay.is_empty() { "live" } else { "replay" };
            initial.push(Arc::new(self.hello_line(&g, if oldest > newest { 0 } else { oldest }, newest, follows, replay.len())));
            initial.extend(replay);
        } else {
            let mut latest: Vec<Ev> = g.latest.iter().map(|x| x.1.clone()).collect();
            latest.sort_by_key(|e| e.seq);
            initial.push(Arc::new(self.hello_line(&g, oldest, newest, "resync", 0)));
            initial.push(Arc::new(self.envelope(0, "resync", Json::obj().with("asked", since).with("oldest", oldest).with("newest", newest))));
            initial.extend(latest);
        }
        let sub = Arc::new(Sub { q: Mutex::new(SubQ { initial, ..Default::default() }), cv: Condvar::new(), stream });
        self.live_subs.fetch_add(1, Ordering::SeqCst);
        g.subs.push(sub.clone());
        sub
    }

    /// Builds and publishes the current stop's snapshot when one is wanted.
    fn try_build(self: &Arc<Self>) {
        if self.live_subs.load(Ordering::SeqCst) == 0 || self.shutdown.load(Ordering::SeqCst) {
            return;
        }
        if self.building.swap(true, Ordering::SeqCst) {
            return;
        }
        let gen = self.arrivals.load(Ordering::SeqCst);
        let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
        if let Some(shared) = shared {
            self.build_with(&shared, gen);
        }
        self.building.store(false, Ordering::SeqCst);
    }

    fn build_with(&self, shared: &Shared, gen: u64) {
        let cancelled = || self.arrivals.load(Ordering::SeqCst) != gen || self.shutdown.load(Ordering::SeqCst);
        let mut s = shared.lock();
        if cancelled() {
            self.abandoned.fetch_add(1, Ordering::SeqCst);
            return;
        }
        let Some(c) = s.current.as_ref() else { return };
        let id = c.id;
        if s.busy.is_some() || s.proc.is_none() || c.kind.is_exit() || s.closing {
            return;
        }
        let (prev, run) = {
            let g = self.lock();
            if g.snap_for == Some(id) {
                return;
            }
            let prev = match (&g.prev_stop, &g.last_stop) {
                (Some(p), Some(l)) if l.event == id && p.run == l.run => Some(p.clone()),
                _ => None,
            };
            (prev, g.run)
        };
        let tg = match shared.target.try_lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(t) = tg.as_ref() else { return };
        // Test hook: a slow build, still giving up when a command arrives.
        let end = Instant::now() + self.delay;
        while Instant::now() < end {
            if cancelled() {
                self.abandoned.fetch_add(1, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        match crate::snapshot::build(&mut s, t, run, prev.as_ref(), &cancelled) {
            Some(j) => {
                self.emit("snapshot", j);
                self.lock().snap_for = Some(id);
                self.built.fetch_add(1, Ordering::SeqCst);
            }
            None => {
                self.abandoned.fetch_add(1, Ordering::SeqCst);
            }
        }
        drop(tg);
        drop(s);
    }
}

/// Reads the subscription line, registers the subscriber, then writes its stream.
fn subscriber(bus: Arc<Bus>, stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let since = {
        let Ok(rs) = stream.try_clone() else { return };
        let mut r = BufReader::new(rs);
        let Ok(line) = crate::daemon::read_line(&mut r, MAX_SUBSCRIPTION) else { return };
        let Ok(j) = Json::parse(line.trim_end()) else { return };
        if j.get("v").and_then(|v| v.as_u64()) != Some(VERSION) {
            return;
        }
        let mut since = j.get("since").and_then(|v| v.as_u64()).unwrap_or(0);
        if let Some(d) = j.get("daemon").and_then(|d| d.as_str()) {
            if d != bus.daemon {
                since = 0;
            }
        }
        since
        // The reader is dropped here: nothing else is ever read from the socket.
    };
    let Ok(w) = stream.try_clone() else { return };
    if w.set_nonblocking(true).is_err() {
        return;
    }
    let sub = bus.register(stream, since);
    {
        let b = bus.clone();
        let _ = std::thread::Builder::new().name("ldb-observe-snap".into()).spawn(move || b.try_build());
    }
    writer(&bus, &sub, w);
}

/// Writes `line` with non-blocking writes, waiting (briefly, repeatedly) while the socket
/// is full. False when the subscriber is gone or dropped.
fn write_nb(bus: &Bus, sub: &Sub, w: &mut UnixStream, line: &[u8]) -> bool {
    let mut off = 0;
    let mut nap = Duration::from_millis(1);
    while off < line.len() {
        match w.write(&line[off..]) {
            Ok(0) => return false,
            Ok(n) => {
                off += n;
                nap = Duration::from_millis(1);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if sub.q.lock().unwrap_or_else(|e| e.into_inner()).dropped || bus.shutdown.load(Ordering::SeqCst) {
                    return false;
                }
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(50));
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    true
}

fn writer(bus: &Arc<Bus>, sub: &Arc<Sub>, mut w: UnixStream) {
    let initial = std::mem::take(&mut sub.q.lock().unwrap_or_else(|e| e.into_inner()).initial);
    for e in initial {
        if !write_nb(bus, sub, &mut w, e.text.as_bytes()) {
            bus.drop_sub(sub);
            return;
        }
    }
    loop {
        let next = {
            let mut q = sub.q.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if q.dropped {
                    return;
                }
                if let Some(e) = q.items.pop_front() {
                    q.bytes -= e.text.len();
                    break e;
                }
                q = sub.cv.wait_timeout(q, Duration::from_secs(1)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
        };
        if !write_nb(bus, sub, &mut w, next.text.as_bytes()) {
            bus.drop_sub(sub);
            return;
        }
    }
}

/// Sends a connection-level line (seq 0) to every subscriber.
fn broadcast(bus: &Bus, line: Line) {
    let ev: Ev = Arc::new(line);
    let mut g = bus.lock();
    bus.fan_out(&mut g, &ev);
}

/// Heartbeats while a run command is in progress; the program's output.
fn ticker(b: Weak<Bus>) {
    let mut n: u64 = 0;
    loop {
        std::thread::sleep(TICK);
        let Some(bus) = b.upgrade() else { return };
        if bus.shutdown.load(Ordering::SeqCst) {
            return;
        }
        n += 1;
        tail_output(&bus);
        if n.is_multiple_of(5) {
            let (running, run, pid) = {
                let g = bus.lock();
                (g.running.clone(), g.run, g.run_live.as_ref().map(|r| r.pid))
            };
            if let Some(r) = running.filter(|r| r.runs) {
                if bus.live_subs.load(Ordering::SeqCst) > 0 {
                    let now = now_ts();
                    let elapsed = round3(r.started.elapsed().as_secs_f64());
                    let cpu = pid.and_then(cpu_seconds);
                    let line = bus.envelope(
                        0,
                        "heartbeat",
                        Json::obj()
                            .with("cmd", r.cmd.as_str())
                            .with("id", Json::from(r.id.clone()))
                            .with("run", run)
                            .with("pid", Json::from(pid))
                            .with("elapsed", Json::Float(elapsed))
                            .with("deadline", Json::from(r.deadline.map(Json::Float)))
                            .with("remaining", Json::from(r.deadline.map(|d| Json::Float(round3((d - now).max(0.0))))))
                            .with("cpu", Json::from(cpu.map(Json::Float))),
                    );
                    broadcast(&bus, line);
                }
            }
        }
    }
}

/// CPU seconds (user + system, all threads) of a process, from `/proc/<pid>/stat`.
fn cpu_seconds(pid: i32) -> Option<f64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split(' ').collect();
    // Fields 14 and 15 of the file (utime, stime) are 12 and 13 after the state field.
    let ut: f64 = f.get(11)?.parse().ok()?;
    let st: f64 = f.get(12)?.parse().ok()?;
    Some(round3((ut + st) / 100.0))
}

/// Publishes what the program wrote to `output.log` since the last call (each tick, and
/// the end of each command), at most 50 lines and 8 KiB at a time.
fn tail_output(bus: &Bus) {
    let _one = bus.out_lock.lock().unwrap_or_else(|e| e.into_inner());
    let path = &bus.paths.output;
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let (offset, run) = {
        let g = bus.lock();
        (g.out.offset, g.run)
    };
    let mut data = Vec::new();
    if len < offset {
        // Rotated or truncated: start over.
        bus.lock().out = OutTail { offset: 0, ..Default::default() };
        return;
    }
    if len > offset {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut f) = File::open(path) else { return };
        if f.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let want = (len - offset).min(1 << 20) as usize;
        data.resize(want, 0);
        let got = f.read(&mut data).unwrap_or(0);
        data.truncate(got);
    }
    let mut g = bus.lock();
    g.out.offset = offset + data.len() as u64;
    let mut buf = std::mem::take(&mut g.out.partial);
    buf.extend_from_slice(&data);
    let mut lines: Vec<String> = Vec::new();
    let mut start = 0;
    for (i, &c) in buf.iter().enumerate() {
        if c == b'\n' {
            lines.push(String::from_utf8_lossy(&buf[start..i]).trim_end_matches('\r').to_string());
            start = i + 1;
        }
    }
    let rest = buf[start..].to_vec();
    if rest.is_empty() {
        g.out.partial_since = None;
    } else {
        let since = *g.out.partial_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_secs(1) || rest.len() > OUT_BYTES {
            lines.push(String::from_utf8_lossy(&rest).to_string());
            g.out.partial_since = None;
        } else {
            g.out.partial = rest;
        }
    }
    // The separator line `launch` writes before each run is not program output.
    lines.retain(|l| !(l.starts_with("--- ldb: ") && l.ends_with(" ---")));
    if lines.is_empty() {
        return;
    }
    let mut shown: Vec<String> = Vec::new();
    let mut bytes = 0;
    let mut dropped = 0u64;
    for l in lines {
        let l = crate::journal::clip(&l, OUT_LINE_CHARS);
        if shown.len() >= OUT_LINES || bytes + l.len() > OUT_BYTES {
            dropped += 1;
            continue;
        }
        bytes += l.len() + 1;
        shown.push(l);
    }
    drop(g);
    bus.emit("output", Json::obj().with("run", run).with("lines", shown).with("dropped", dropped));
}

// ---------------------------------------------------------------------------
// Hooks called by the session (no-ops when the bus is disabled)

fn bus(s: &Session) -> Option<&Arc<Bus>> {
    s.obs.0.as_ref()
}

/// The state, breakpoint table and module list: publishes those that changed.
pub fn sync(s: &Session) {
    let Some(b) = bus(s) else { return };
    let state = state_json(s, b);
    let bps = Json::obj()
        .with("breakpoints", s.bps.iter().map(crate::commands::bp_json).collect::<Vec<_>>())
        .with("watchpoints", s.watches.iter().map(crate::watch::watch_json).collect::<Vec<_>>());
    let mods = modules_json(s);
    let (st, bt, mt) = (state.to_string(), bps.to_string(), mods.to_string());
    let (cs, cb, cm) = {
        let mut g = b.lock();
        g.cur_event = s.current.as_ref().map(|c| c.id);
        g.program = s.program.as_ref().map(|p| p.path.display().to_string());
        g.build_id = s.modules.main.as_ref().and_then(|m| m.elf.build_id.as_ref()).map(|v| v.iter().map(|x| format!("{x:02x}")).collect());
        if s.busy.is_none() {
            g.running = None;
        }
        let cs = g.last_state != st;
        let cb = g.last_bps != bt;
        let cm = g.last_mods != mt;
        if cs {
            g.last_state = st;
        }
        if cb {
            g.last_bps = bt;
        }
        if cm {
            g.last_mods = mt;
        }
        (cs, cb, cm)
    };
    if cm {
        b.emit("modules", mods);
    }
    if cb {
        b.emit("breakpoints", bps);
    }
    if cs {
        // Busy timing is added after the comparison: it does not make a new state.
        b.emit("state", with_busy(state, b));
    }
    // What the program printed, before the answer that reports it.
    tail_output(b);
}

fn with_busy(mut st: Json, b: &Bus) -> Json {
    let r = b.lock().running.clone();
    if let (Some(r), Some("running" | "busy")) = (r, st.get("state").and_then(|x| x.as_str()).map(|x| x.to_string()).as_deref()) {
        st.set(
            "busy",
            Json::obj()
                .with("id", Json::from(r.id))
                .with("cmd", r.cmd.as_str())
                .with("client", r.client)
                .with("since", Json::Float(r.since))
                .with("deadline", Json::from(r.deadline.map(Json::Float))),
        );
    }
    st
}

fn state_json(s: &Session, b: &Bus) -> Json {
    let run = b.lock().run;
    let c = s.current.as_ref();
    let state = if let Some(x) = &s.busy {
        if x.runs {
            "running"
        } else {
            "busy"
        }
    } else if s.proc.is_some() {
        "stopped"
    } else if c.is_some_and(|c| c.kind.is_exit()) {
        "exited"
    } else if s.program.is_some() {
        "loaded"
    } else {
        "none"
    };
    let has_stop = s.proc.is_some() || c.is_some_and(|c| c.kind.is_exit());
    let c = c.filter(|_| has_stop);
    Json::obj()
        .with("state", state)
        .with("program", Json::from(s.program.as_ref().map(|p| p.path.display().to_string())))
        .with("pid", Json::from(s.proc.as_ref().map(|p| p.pid)))
        .with("run", run)
        .with("event", Json::from(c.map(|c| format!("e{}", c.id))))
        .with("reason", Json::from(c.map(|c| c.kind.reason())))
        .with("thread", Json::from(c.and_then(|c| c.tid).map(|t| s.threads.name(t))))
        .with("threads", if s.proc.is_some() { c.map(|c| c.threads.len()).unwrap_or(0) } else { 0 })
        .with("breakpoints", s.bps.len())
        .with_opt("modified", (!s.modified.is_empty() && s.proc.is_some()).then(|| {
            let sets = s.modified.iter().filter(|m| m.0 == "set").count();
            Json::obj().with("set", sets).with("call", s.modified.len() - sets)
        }))
        .with("busy", Json::Null)
}

fn modules_json(s: &Session) -> Json {
    let kind = |m: &crate::modules::Module| {
        let st = &m.index.stats;
        if st.units == 0 {
            if st.elf_symbols == 0 {
                "none"
            } else {
                "elf"
            }
        } else if st.skeleton_units > 0 && st.skeleton_units == st.units - st.type_units {
            "split-dwarf"
        } else {
            "dwarf"
        }
    };
    let mut list = Vec::new();
    if s.modules.loaded.is_empty() {
        if let Some(m) = &s.modules.main {
            let (lo, hi) = m.elf.load_range();
            list.push(
                Json::obj()
                    .with("name", m.name())
                    .with("path", m.elf.path.display().to_string())
                    .with("lo", addr(lo))
                    .with("hi", addr(hi))
                    .with("bias", addr(0))
                    .with("debug", kind(m))
                    .with("summary", m.debug_summary()),
            );
        }
    }
    for l in &s.modules.loaded {
        list.push(
            Json::obj()
                .with("name", l.name())
                .with("path", l.path.display().to_string())
                .with("lo", addr(l.lo))
                .with("hi", addr(l.hi))
                .with("bias", addr(l.bias))
                .with("debug", kind(&l.module))
                .with("summary", l.module.debug_summary()),
        );
    }
    Json::obj().with("process", !s.modules.loaded.is_empty()).with("modules", list)
}

/// A control command marked the session busy.
pub fn on_busy(s: &Session) {
    let Some(b) = bus(s) else { return };
    let Some(x) = &s.busy else { return };
    {
        let mut g = b.lock();
        let id = g.inflight.iter().rev().find(|f| f.1 == x.client && f.2 == x.cmd).map(|f| f.0.clone());
        let now = now_ts();
        g.running = Some(Running {
            id,
            cmd: x.cmd.clone(),
            client: x.client,
            since: round3(now - x.since.elapsed().as_secs_f64()),
            started: x.since,
            deadline: x.deadline.map(|d| round3(now + d.saturating_duration_since(Instant::now()).as_secs_f64())),
            runs: x.runs,
        });
    }
    sync(s);
}

/// A process was launched or attached.
pub fn on_run_start(s: &Session, launched: bool) {
    let Some(b) = bus(s) else { return };
    let Some(p) = &s.proc else { return };
    let how = {
        let mut g = b.lock();
        let restart = launched
            && s.busy.as_ref().is_some_and(|x| x.cmd.split(' ').any(|w| w == "--restart") && g.run_ended_at.is_some_and(|t| t >= x.since));
        g.run += 1;
        g.run_live = Some(RunLive { pid: p.pid });
        g.prev_stop = None;
        g.last_stop = None;
        if !launched {
            "attach"
        } else if restart {
            "restart"
        } else {
            "launch"
        }
    };
    let run = b.lock().run;
    b.emit(
        "run",
        Json::obj()
            .with("run", run)
            .with("event", "start")
            .with("pid", p.pid)
            .with("how", how)
            .with("program", Json::from(s.program.as_ref().map(|x| x.path.display().to_string())))
            .with("args", if launched { s.program.as_ref().map(|x| x.args.clone()).unwrap_or_default() } else { Vec::new() }),
    );
}

fn run_end(b: &Bus, how: &str, code: Option<i32>, signal: Option<String>, by_debugger: bool) {
    let (run, pid) = {
        let mut g = b.lock();
        let Some(r) = g.run_live.take() else { return };
        g.run_ended_at = Some(Instant::now());
        (g.run, r.pid)
    };
    b.emit(
        "run",
        Json::obj()
            .with("run", run)
            .with("event", "end")
            .with("pid", pid)
            .with("how", how)
            .with_opt("code", code)
            .with_opt("signal", signal)
            .with_opt("by_debugger", by_debugger.then_some(true)),
    );
}

/// The process ended with a recorded exit (`exited` or `killed` stop).
pub fn on_run_exit(s: &Session, kind: &crate::session::StopKind) {
    let Some(b) = bus(s) else { return };
    let by = s.busy.as_ref().is_some_and(|x| x.cmd == "kill");
    match kind {
        crate::session::StopKind::Exited { code } => run_end(b, "exited", Some(*code), None, false),
        crate::session::StopKind::Killed { sig } => run_end(b, "killed", None, Some(crate::session::signal_name(*sig)), by),
        _ => {}
    }
}

/// The process is gone without a recorded exit (killed by `close`, `run --restart`,
/// detached, or lost).
pub fn on_process_gone(s: &Session, gone: Option<&crate::session::ProcInfo>) {
    let Some(b) = bus(s) else { return };
    let Some(p) = gone else { return };
    // `close` runs without marking the session busy; `run --restart` kills the old process.
    let busy = s.busy.as_ref().map(|x| x.cmd.as_str());
    if !p.launched {
        run_end(b, "detached", None, None, true);
    } else if busy.is_none() || busy.is_some_and(|c| c.starts_with("run")) {
        run_end(b, "killed", None, Some("SIGKILL".into()), true);
    } else {
        run_end(b, "gone", None, None, false);
    }
}

/// A stop was recorded: the `stop` event, the registers for the next `changed`.
pub fn on_stop(s: &Session, t: Option<&ldb_target::Target>) {
    let Some(b) = bus(s) else { return };
    let Some(c) = &s.current else { return };
    let regs: Vec<(String, ldb_target::Regs)> = c.threads.iter().filter_map(|t| Some((s.threads.name(t.tid), t.regs?))).collect();
    let (run, command) = {
        let mut g = b.lock();
        let run = g.run;
        if !c.kind.is_exit() {
            let last = g.last_stop.take();
            g.prev_stop = last;
            g.last_stop = Some(StopRegs { run, event: c.id, regs });
        }
        g.cur_event = Some(c.id);
        // The control command in progress made this stop (`on_busy` noted its id).
        let command = g.running.as_ref().and_then(|r| r.id.clone());
        (run, command)
    };
    let kj = crate::session::kind_json(s, &c.kind);
    let reason = kj.get("reason").and_then(|r| r.as_str()).unwrap_or("").to_string();
    let pc = c.tid.and_then(|t| c.regs(t)).map(|r| r.rip);
    let where_ = c.tid.and_then(|t| crate::snapshot::frame0_where(s, t));
    let fault = match (c.tid, t) {
        (Some(tid), Some(t)) => crate::snapshot::fault_json(s, t, tid),
        _ => None,
    };
    b.emit(
        "stop",
        Json::obj()
            .with("event", format!("e{}", c.id))
            .with("run", run)
            .with("command", Json::from(command))
            .with("pid", Json::from(s.proc.as_ref().map(|p| p.pid)))
            .with("reason", reason)
            .with("text", crate::exec::stop_headline(s))
            .with("thread", Json::from(c.tid.map(|t| s.threads.name(t))))
            .with("pc", Json::from(pc.map(addr)))
            .with("where", Json::from(where_))
            .with("threads", c.threads.len())
            .with("detail", kj)
            .with("fault", fault.unwrap_or(Json::Null)),
    );
    sync(s);
}

/// `ldb note`.
pub fn on_note(s: &Session, entry: u64, text: &str) {
    if let Some(b) = bus(s) {
        b.emit("note", Json::obj().with("entry", entry).with("text", text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_found_in_answers() {
        let t = "f0 ...\n... 12 more frames not shown (~300 tokens): ldb more h3\nx = {1, 2, ...+4#v7}\nv2 = {...}\n";
        assert_eq!(handles_offered(t), vec!["h3".to_string(), "v7".to_string()]);
        assert!(handles_offered("nothing here").is_empty());
    }
}
