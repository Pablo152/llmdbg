//! Folding daemon events (`docs/viz-protocol.md`) into per-session state, and the messages
//! the page gets.
//!
//! A session here is one life of a daemon: (`session` name, `daemon` id) from the event
//! envelope. When a session's daemon is restarted the old life stays listed, closed.
//! Per session the hub keeps the last `MAX_SNAPSHOTS` snapshots and `MAX_COMMANDS`
//! commands, every stop (up to `MAX_STOPS`), the latest state, breakpoints, modules and
//! heartbeat, recent program output and notes, the last `MAX_EXPERIMENTS` experiments, and
//! two trees built from the stream: the execution tree (session, run, stop, commands) and
//! the explored paths (every backtrace of every stop with a snapshot, merged from the
//! outermost frame inwards, with counts; and the call paths of every experiment's probe
//! hits, with hit counts, PRD F-89).
//!
//! Events are folded at most once: `seq` counts 1, 2, 3, ... per daemon life, so an event
//! at or below the last folded `seq` is a replay overlap and is skipped. `seq` 0 marks the
//! connection-level `hello`, `resync`, `heartbeat` and `capped`. After a `resync` the daemon
//! sends copies of its latest `state`, `run`, `breakpoints`, `modules`, `stop` and
//! `snapshot` with their original (older) `seq`; those are folded (all are idempotent here).

use crate::hub::Msg;
use crate::json::Json;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

pub const MAX_SNAPSHOTS: usize = 50;
pub const MAX_COMMANDS: usize = 2000;
pub const MAX_STOPS: usize = 10_000;
pub const MAX_OUTPUT: usize = 2000;
pub const MAX_NOTES: usize = 500;
pub const MAX_PATH_NODES: usize = 20_000;
pub const MAX_EXPERIMENTS: usize = 64;
/// Probe marks and stop marks kept per explored-paths node.
pub const MAX_MARKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A subscriber connected to a live daemon's `observe.sock`.
    Live,
    /// `events.jsonl` of a session whose daemon is gone (or read before subscribing).
    History,
    /// A fixture recording replayed by `--fixture`.
    Replay,
}

/// Where events come from: one session directory (or one recording).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub dir: String,
    pub kind: Kind,
}

impl Origin {
    pub fn live(dir: &str) -> Origin {
        Origin { dir: dir.to_string(), kind: Kind::Live }
    }
    pub fn history(dir: &str) -> Origin {
        Origin { dir: dir.to_string(), kind: Kind::History }
    }
    pub fn replay(name: &str) -> Origin {
        Origin { dir: name.to_string(), kind: Kind::Replay }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Connected to the daemon (or a replay in progress).
    Live,
    /// The connection dropped; the hub is reconnecting.
    Reconnecting,
    /// The daemon is gone, or this is history.
    Closed,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Live => "live",
            Status::Reconnecting => "reconnecting",
            Status::Closed => "closed",
        }
    }
}

pub struct Run {
    pub n: u64,
    pub ts: f64,
    pub start: Json,
    pub end: Json,
}

pub struct Stop {
    pub event: String,
    pub run: Option<u64>,
    pub ts: f64,
    pub data: Json,
    /// The command during which the program stopped (`continue` -> e3).
    pub cmd: Option<String>,
    pub snapshot: bool,
}

pub struct Command {
    pub id: String,
    pub ts: f64,
    pub run: Option<u64>,
    /// The stop current when the command started: it was issued "at" that stop.
    pub at: Option<String>,
    pub start: Json,
    pub end: Option<Json>,
    pub end_ts: Option<f64>,
    /// Stops that happened while it ran.
    pub stops: Vec<String>,
}

#[derive(Default)]
pub struct PathNode {
    pub func: String,
    pub place: String,
    pub inlined: bool,
    pub lines: BTreeSet<u64>,
    /// Stop backtraces through this frame.
    pub n: u64,
    pub stops: Vec<String>,
    /// Probe hits whose call path goes through this frame (experiments).
    pub hits: u64,
    /// Probes whose call paths end here: `"x1.p1 ×30"`.
    pub probes: Vec<String>,
    pub kids: Vec<PathNode>,
}

pub struct Session {
    pub id: String,
    pub name: String,
    pub daemon: String,
    pub dir: String,
    pub kind: Kind,
    pub status: Status,
    pub last_seq: Option<u64>,
    /// After a `resync` with this `newest`: copies with older `seq` are still folded.
    resync_newest: Option<u64>,
    pub first_ts: f64,
    pub last_ts: f64,
    pub hello: Json,
    pub state: Json,
    pub heartbeat: Json,
    pub capped: Json,
    pub runs: Vec<Run>,
    pub stops: VecDeque<Stop>,
    pub stops_dropped: u64,
    pub commands: VecDeque<Command>,
    pub commands_dropped: u64,
    pub snapshots: VecDeque<(String, Arc<str>)>,
    pub breakpoints: Json,
    pub modules: Json,
    pub output: VecDeque<Json>,
    pub output_dropped: u64,
    pub notes: VecDeque<Json>,
    pub resyncs: u64,
    pub paths: Vec<PathNode>,
    pub path_nodes: usize,
    /// Finished experiments (summaries without their call paths, which went into
    /// `paths`), the newest last.
    pub experiments: VecDeque<Json>,
    /// Ids of the experiments folded (an experiment is folded once).
    experiment_ids: BTreeSet<String>,
    /// The latest `experiment.progress` of an experiment still running (`Null`: none).
    pub progress: Json,
    /// Commands started and not ended: (id, class).
    running: Vec<(String, String)>,
    cur_stop: Option<String>,
    cur_run: Option<u64>,
}

#[derive(Default)]
pub struct State {
    pub sessions: Vec<Session>,
    /// Lines that were not valid events (bad JSON, wrong version or envelope).
    pub rejected: u64,
}

fn ts_of(ev: &Json) -> f64 {
    ev.get("ts").and_then(Json::as_f64).unwrap_or(0.0)
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Live => "live",
        Kind::History => "history",
        Kind::Replay => "replay",
    }
}

fn strs(v: &[String]) -> Json {
    Json::Arr(v.iter().map(|s| Json::from(s.as_str())).collect())
}

impl Session {
    fn new(name: &str, daemon: &str, origin: &Origin, ts: f64) -> Session {
        Session {
            id: format!("{name}~{daemon}"),
            name: name.to_string(),
            daemon: daemon.to_string(),
            dir: origin.dir.clone(),
            kind: origin.kind,
            status: if origin.kind == Kind::History { Status::Closed } else { Status::Live },
            last_seq: None,
            resync_newest: None,
            first_ts: ts,
            last_ts: ts,
            hello: Json::Null,
            state: Json::Null,
            heartbeat: Json::Null,
            capped: Json::Null,
            runs: Vec::new(),
            stops: VecDeque::new(),
            stops_dropped: 0,
            commands: VecDeque::new(),
            commands_dropped: 0,
            snapshots: VecDeque::new(),
            breakpoints: Json::Null,
            modules: Json::Null,
            output: VecDeque::new(),
            output_dropped: 0,
            notes: VecDeque::new(),
            resyncs: 0,
            paths: Vec::new(),
            path_nodes: 0,
            experiments: VecDeque::new(),
            experiment_ids: BTreeSet::new(),
            progress: Json::Null,
            running: Vec::new(),
            cur_stop: None,
            cur_run: None,
        }
    }

    /// The small part of a session the rail and the stop line need; sent when it changes.
    pub fn header(&self) -> Json {
        Json::obj()
            .with("id", self.id.as_str())
            .with("name", self.name.as_str())
            .with("daemon", self.daemon.as_str())
            .with("dir", self.dir.as_str())
            .with("source", kind_name(self.kind))
            .with("status", self.status.name())
            .with("seq", self.last_seq)
            .with("first_ts", self.first_ts)
            .with("last_ts", self.last_ts)
            .with("hello", self.hello.clone())
            .with("state", self.state.clone())
            .with("heartbeat", self.heartbeat.clone())
            .with("capped", self.capped.clone())
            .with("current_stop", self.cur_stop.as_deref())
            .with("current_run", self.cur_run)
            .with("running", Json::Arr(self.running.iter().map(|(id, _)| Json::from(id.as_str())).collect()))
            .with("latest_stop", self.stops.back().map(|s| s.event.as_str()))
            .with("stops_total", self.stops.len() as u64 + self.stops_dropped)
            .with("commands_total", self.commands.len() as u64 + self.commands_dropped)
            .with("notes_total", self.notes.len())
            .with("experiments_total", self.experiment_ids.len())
            .with("experiment_running", self.progress.clone())
            .with("resyncs", self.resyncs)
    }

    fn run_json(r: &Run) -> Json {
        Json::obj().with("n", r.n).with("ts", r.ts).with("start", r.start.clone()).with("end", r.end.clone())
    }

    fn stop_json(s: &Stop) -> Json {
        Json::obj()
            .with("event", s.event.as_str())
            .with("run", s.run)
            .with("ts", s.ts)
            .with("cmd", s.cmd.as_deref())
            .with("snapshot", s.snapshot)
            .with("data", s.data.clone())
    }

    fn command_json(c: &Command) -> Json {
        Json::obj()
            .with("id", c.id.as_str())
            .with("ts", c.ts)
            .with("run", c.run)
            .with("at", c.at.as_deref())
            .with("stops", strs(&c.stops))
            .with("start", c.start.clone())
            .with("end", c.end.clone().unwrap_or(Json::Null))
            .with("end_ts", c.end_ts)
    }

    /// Everything the hub holds about the session, except stored snapshots other than the
    /// newest one (the page fetches those one by one).
    pub fn full(&self) -> Json {
        let latest = self.snapshots.back().map(|(e, d)| Json::obj().with("event", e.as_str()).with("snapshot", Json::parse(d).unwrap_or(Json::Null)));
        self.header()
            .with("runs", Json::Arr(self.runs.iter().map(Session::run_json).collect()))
            .with("stops", Json::Arr(self.stops.iter().map(Session::stop_json).collect()))
            .with("stops_dropped", self.stops_dropped)
            .with("commands", Json::Arr(self.commands.iter().map(Session::command_json).collect()))
            .with("commands_dropped", self.commands_dropped)
            .with("breakpoints", self.breakpoints.clone())
            .with("modules", self.modules.clone())
            .with("output", Json::Arr(self.output.iter().cloned().collect()))
            .with("output_dropped", self.output_dropped)
            .with("notes", Json::Arr(self.notes.iter().cloned().collect()))
            .with("snapshots", Json::Arr(self.snapshots.iter().map(|(e, _)| Json::from(e.as_str())).collect()))
            .with("latest_snapshot", latest.unwrap_or(Json::Null))
            .with("paths", paths_json(&self.paths))
            .with("experiments", Json::Arr(self.experiments.iter().cloned().collect()))
    }

    /// The execution tree as data: before any run, then each run with its stops; each stop
    /// names the command that produced it (`via`) and the commands issued while there.
    pub fn exec_tree(&self) -> Json {
        let ids = |f: &dyn Fn(&Command) -> bool| Json::Arr(self.commands.iter().filter(|c| f(c)).map(|c| Json::from(c.id.as_str())).collect());
        let mut run_ns: Vec<u64> = self.runs.iter().map(|r| r.n).collect();
        for s in &self.stops {
            if let Some(n) = s.run {
                if !run_ns.contains(&n) {
                    run_ns.push(n);
                }
            }
        }
        let runs: Vec<Json> = run_ns
            .iter()
            .map(|&n| {
                let stops: Vec<Json> = self
                    .stops
                    .iter()
                    .filter(|s| s.run == Some(n))
                    .map(|s| {
                        Json::obj()
                            .with("event", s.event.as_str())
                            .with("via", s.cmd.as_deref())
                            .with("snapshot", s.snapshot)
                            .with("commands", ids(&|c: &Command| c.at.as_deref() == Some(s.event.as_str()) && s.cmd.as_deref() != Some(c.id.as_str())))
                    })
                    .collect();
                let r = self.runs.iter().find(|r| r.n == n);
                Json::obj()
                    .with("n", n)
                    .with("start", r.map(|r| r.start.clone()))
                    .with("end", r.map(|r| r.end.clone()))
                    .with("before_first_stop", ids(&|c: &Command| c.run == Some(n) && c.at.is_none() && c.stops.is_empty()))
                    .with("stops", Json::Arr(stops))
            })
            .collect();
        Json::obj()
            .with("session", self.name.as_str())
            .with("before_any_run", ids(&|c: &Command| c.run.is_none() && c.at.is_none() && c.stops.is_empty()))
            .with("runs", Json::Arr(runs))
    }

    fn command_mut(&mut self, id: &str) -> Option<&mut Command> {
        self.commands.iter_mut().rev().find(|c| c.id == id)
    }

    fn stop_mut(&mut self, ev: &str) -> Option<&mut Stop> {
        self.stops.iter_mut().rev().find(|s| s.event == ev)
    }

    fn push_command(&mut self, c: Command) {
        self.commands.push_back(c);
        if self.commands.len() > MAX_COMMANDS {
            self.commands.pop_front();
            self.commands_dropped += 1;
        }
    }

    /// The command a stop belongs to when its `stop` event does not say (recordings made
    /// before `stop.command` existed): the control command in progress (the `busy` one of
    /// the latest state if it is still running), else the newest command still running.
    fn stopping_command(&self) -> Option<String> {
        let busy = self.state.get("busy").and_then(|b| b.str_of("id"));
        if let Some(b) = busy {
            if self.running.iter().any(|(id, _)| id == b) {
                return Some(b.to_string());
            }
        }
        self.running.iter().rev().find(|(_, class)| class == "control").or(self.running.last()).map(|(id, _)| id.clone())
    }

    /// Merges every unwound thread's backtrace of a snapshot into the explored-paths tree.
    fn add_paths(&mut self, event: &str, snap: &Json) {
        let backtraces = ev_backtraces(snap);
        let several = backtraces.len() > 1;
        for (thread, frames) in backtraces {
            if frames.is_empty() {
                continue;
            }
            let mark = if several { format!("{event} {thread}") } else { event.to_string() };
            let mut level = &mut self.paths;
            let last = frames.len() - 1;
            for (i, f) in frames.iter().enumerate() {
                let idx = match level.iter().position(|n| n.func == f.func && n.place == f.place && n.inlined == f.inlined) {
                    Some(p) => p,
                    None => {
                        if self.path_nodes >= MAX_PATH_NODES {
                            break;
                        }
                        self.path_nodes += 1;
                        level.push(PathNode { func: f.func.clone(), place: f.place.clone(), inlined: f.inlined, ..PathNode::default() });
                        level.len() - 1
                    }
                };
                let node = &mut level[idx];
                node.n += 1;
                if let Some(l) = f.line {
                    if node.lines.len() < 16 {
                        node.lines.insert(l);
                    }
                }
                if i == last && node.stops.len() < MAX_MARKS {
                    node.stops.push(mark.clone());
                }
                level = &mut node.kids;
            }
        }
    }
}

impl Session {
    /// Merges the call paths of an experiment's probes into the explored-paths tree:
    /// each path's frames (outermost first, from the outermost `main` when it has one, as
    /// for backtraces) by the same key as backtraces, adding the
    /// path's hit count to every node on it (`hits`, not `n`, which counts stops) and
    /// marking its innermost node with the probe. Returns whether the tree changed.
    fn add_experiment_paths(&mut self, xid: &str, data: &Json) -> bool {
        let mut changed = false;
        for p in data.get("probes").and_then(Json::as_arr).unwrap_or(&[]) {
            let pid = p.str_of("id").unwrap_or("p?");
            let mark_of = |count: u64| format!("{xid}.{pid} ×{count}");
            for path in p.get("paths").and_then(Json::as_arr).unwrap_or(&[]) {
                let count = path.u64_of("count").unwrap_or(0);
                let mut frames: Vec<PathFrame> = path.get("frames").and_then(Json::as_arr).unwrap_or(&[]).iter().map(probe_frame).collect();
                // Frames below the outermost `main` are left out, as from stop backtraces
                // (`below_main`), so that both merge under the same root. Daemons since
                // 2026-12-05 leave them out themselves; older recordings have them.
                if let Some(i) = frames.iter().position(|f| f.func == "main") {
                    frames.drain(..i);
                }
                if count == 0 || frames.is_empty() {
                    continue;
                }
                let mut level = &mut self.paths;
                let last = frames.len() - 1;
                for (i, f) in frames.iter().enumerate() {
                    let idx = match level.iter().position(|n| n.func == f.func && n.place == f.place && n.inlined == f.inlined) {
                        Some(p) => p,
                        None => {
                            if self.path_nodes >= MAX_PATH_NODES {
                                break;
                            }
                            self.path_nodes += 1;
                            level.push(PathNode { func: f.func.clone(), place: f.place.clone(), inlined: f.inlined, ..PathNode::default() });
                            level.len() - 1
                        }
                    };
                    let node = &mut level[idx];
                    node.hits = node.hits.saturating_add(count);
                    if let Some(l) = f.line {
                        if node.lines.len() < 16 {
                            node.lines.insert(l);
                        }
                    }
                    if i == last && node.probes.len() < MAX_MARKS {
                        node.probes.push(mark_of(count));
                    }
                    changed = true;
                    level = &mut node.kids;
                }
            }
        }
        changed
    }
}

/// A frame of an experiment's call path, keyed as backtrace frames are: `place` is the
/// source file's name, else the module's.
fn probe_frame(f: &Json) -> PathFrame {
    let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    let file = f.str_of("file").map(base);
    PathFrame {
        func: f.str_of("fn").unwrap_or("??").to_string(),
        place: file.clone().or_else(|| f.str_of("module").map(base)).unwrap_or_default(),
        inlined: f.get("inlined").and_then(Json::as_bool).unwrap_or(false),
        line: if file.is_some() { f.u64_of("line") } else { None },
    }
}

/// An experiment as kept per session: its `experiment` event without the call paths.
fn experiment_summary(data: &Json, ts: f64) -> Json {
    let probes: Vec<Json> = data
        .get("probes")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|p| {
            let mut q = p.clone();
            let n = p.get("paths").and_then(Json::as_arr).map_or(0, |a| a.len());
            if let Json::Obj(m) = &mut q {
                m.retain(|(k, _)| k != "paths");
            }
            q.with("paths", n)
        })
        .collect();
    let mut d = data.clone();
    if let Json::Obj(m) = &mut d {
        m.retain(|(k, _)| k != "probes");
    }
    d.with("probes", Json::Arr(probes)).with("ts", ts)
}

pub fn paths_json(nodes: &[PathNode]) -> Json {
    Json::Arr(
        nodes
            .iter()
            .map(|n| {
                Json::obj()
                    .with("fn", n.func.as_str())
                    .with("place", n.place.as_str())
                    .with("inlined", n.inlined)
                    .with("lines", Json::Arr(n.lines.iter().map(|l| Json::from(*l)).collect()))
                    .with("n", n.n)
                    .with("stops", strs(&n.stops))
                    .with("hits", n.hits)
                    .with("probes", strs(&n.probes))
                    .with("kids", paths_json(&n.kids))
            })
            .collect(),
    )
}

fn patch(kind: &'static str, sid: &str, key: &str, v: Json) -> Msg {
    Msg::new(kind, Json::obj().with("s", sid).with(key, v))
}

impl State {
    pub fn find(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// The session currently fed from `origin`'s directory (its newest life), if any.
    fn current_of(&self, origin: &Origin) -> Option<usize> {
        self.sessions.iter().rposition(|s| s.dir == origin.dir && (s.kind == Kind::Replay) == (origin.kind == Kind::Replay))
    }

    /// The daemon and last `seq` folded from `origin`'s directory: what to subscribe with.
    pub fn resume_point(&self, origin: &Origin) -> Option<(String, u64)> {
        let s = &self.sessions[self.current_of(origin)?];
        Some((s.daemon.clone(), s.last_seq.unwrap_or(0)))
    }

    /// Whether anything was folded from `origin`'s directory yet.
    pub fn knows(&self, origin: &Origin) -> bool {
        self.current_of(origin).is_some()
    }

    pub fn sessions(&self, hub_seq: u64) -> Json {
        Json::obj().with("seq", hub_seq).with("sessions", Json::Arr(self.sessions.iter().map(Session::header).collect()))
    }

    pub fn session_state(&self, id: &str, hub_seq: u64) -> Option<Json> {
        let s = self.find(id)?;
        Some(s.full().with("tree", s.exec_tree()).with("hub_seq", hub_seq))
    }

    pub fn snapshot(&self, id: &str, event: &str) -> Option<Arc<str>> {
        self.find(id)?.snapshots.iter().rev().find(|(e, _)| e == event).map(|(_, d)| d.clone())
    }

    /// The `reset` message: every session in full, as of hub sequence `hub_seq`.
    pub fn bootstrap(&self, hub_seq: u64) -> Json {
        Json::obj().with("seq", hub_seq).with("sessions", Json::Arr(self.sessions.iter().map(Session::full).collect()))
    }

    fn set_status(&mut self, origin: &Origin, st: Status) -> Vec<Msg> {
        let Some(i) = self.current_of(origin) else { return Vec::new() };
        let s = &mut self.sessions[i];
        // A life that ended (`state: closed`) stays closed.
        if s.status == st || (s.status == Status::Closed && s.state.str_of("state") == Some("closed")) {
            return Vec::new();
        }
        s.status = st;
        vec![patch("session", &s.id.clone(), "session", s.header())]
    }

    /// The connection to `origin` dropped: reconnecting (if `retrying`) or closed.
    pub fn disconnected(&mut self, origin: &Origin, retrying: bool) -> Vec<Msg> {
        self.set_status(origin, if retrying { Status::Reconnecting } else { Status::Closed })
    }

    /// The connection to `origin` is up.
    pub fn connected(&mut self, origin: &Origin) -> Vec<Msg> {
        self.set_status(origin, Status::Live)
    }

    /// Folds one event line. Lines that are not valid events are counted and ignored.
    pub fn ingest_line(&mut self, origin: &Origin, line: &str) -> Vec<Msg> {
        match Json::parse(line) {
            Ok(ev) => self.ingest(origin, &ev),
            Err(_) => {
                self.rejected += 1;
                Vec::new()
            }
        }
    }

    /// Folds one event.
    pub fn ingest(&mut self, origin: &Origin, ev: &Json) -> Vec<Msg> {
        let (Some(name), Some(daemon), Some(ty)) = (ev.str_of("session"), ev.str_of("daemon"), ev.str_of("type")) else {
            self.rejected += 1;
            return Vec::new();
        };
        if ev.u64_of("v") != Some(1) || !crate::base::valid_session_name(name) || daemon.is_empty() || daemon.len() > 64 || daemon.bytes().any(|b| !b.is_ascii_graphic() || b == b'/') {
            self.rejected += 1;
            return Vec::new();
        }
        let seq = ev.u64_of("seq").unwrap_or(0);
        let ts = ts_of(ev);
        let empty = Json::obj();
        let data = match ev.get("data") {
            Some(d @ Json::Obj(_)) => d,
            _ => &empty,
        };
        let mut msgs = Vec::new();

        // This life of the session, or a new one (closing the previous life of the same
        // directory: its daemon was replaced).
        let idx = match self.sessions.iter().position(|s| s.name == name && s.daemon == daemon && s.dir == origin.dir && (s.kind == Kind::Replay) == (origin.kind == Kind::Replay)) {
            Some(i) => i,
            None => {
                if let Some(prev) = self.current_of(origin) {
                    let p = &mut self.sessions[prev];
                    if p.status != Status::Closed {
                        p.status = Status::Closed;
                        msgs.push(patch("session", &p.id.clone(), "session", p.header()));
                    }
                }
                let mut s = Session::new(name, daemon, origin, ts);
                let mut k = 2;
                while self.sessions.iter().any(|o| o.id == s.id) {
                    s.id = format!("{name}~{daemon}~{k}");
                    k += 1;
                }
                self.sessions.push(s);
                self.sessions.len() - 1
            }
        };
        let s = &mut self.sessions[idx];
        if seq > 0 {
            match (s.last_seq, s.resync_newest) {
                (_, Some(rn)) if seq <= rn => {} // a copy after a resync: fold it
                (Some(last), _) if seq <= last => return msgs, // already folded
                _ => {}
            }
            if s.resync_newest.is_some_and(|rn| seq > rn) {
                s.resync_newest = None;
            }
            s.last_seq = Some(s.last_seq.map_or(seq, |l| l.max(seq)));
        }
        if origin.kind != Kind::History {
            s.kind = origin.kind;
            if s.status != Status::Live && s.state.str_of("state") != Some("closed") {
                s.status = Status::Live;
            }
        }
        if ts > 0.0 {
            s.last_ts = s.last_ts.max(ts);
            if s.first_ts == 0.0 {
                s.first_ts = ts;
            }
        }
        let sid = s.id.clone();
        let mut header = true;
        match ty {
            "hello" => s.hello = data.clone(),
            "state" => {
                if let Some(r) = data.u64_of("run").filter(|r| *r > 0) {
                    s.cur_run = Some(r);
                }
                if let Some(e) = data.str_of("event") {
                    s.cur_stop = Some(e.to_string());
                }
                if data.str_of("state") == Some("closed") {
                    s.status = Status::Closed;
                    s.running.clear();
                }
                s.state = data.clone();
            }
            "run" => {
                let n = data.u64_of("run").unwrap_or_else(|| s.runs.last().map_or(1, |r| r.n + 1));
                let starting = data.str_of("event") != Some("end");
                if starting && s.cur_run != Some(n) {
                    s.cur_stop = None; // a new run has no stop until it stops
                }
                if starting {
                    s.cur_run = Some(n);
                }
                let i = match s.runs.iter().position(|r| r.n == n) {
                    Some(i) => i,
                    None => {
                        s.runs.push(Run { n, ts, start: Json::Null, end: Json::Null });
                        s.runs.len() - 1
                    }
                };
                if starting {
                    s.runs[i].start = data.clone();
                    s.runs[i].ts = ts;
                } else {
                    s.runs[i].end = data.clone();
                }
                msgs.push(patch("run", &sid, "run", Session::run_json(&s.runs[i])));
            }
            "command.start" => {
                let id = data.str_of("id").map(str::to_string).unwrap_or_else(|| format!("q{seq}"));
                let class = data.str_of("class").unwrap_or("unknown").to_string();
                if s.command_mut(&id).is_none() {
                    let c = Command { id: id.clone(), ts, run: s.cur_run, at: s.cur_stop.clone(), start: data.clone(), end: None, end_ts: None, stops: Vec::new() };
                    msgs.push(patch("command", &sid, "command", Session::command_json(&c)));
                    s.push_command(c);
                    s.running.push((id, class));
                }
            }
            "command.end" => {
                let id = data.str_of("id").map(str::to_string).or_else(|| s.running.last().map(|r| r.0.clone())).unwrap_or_default();
                s.running.retain(|(r, _)| *r != id);
                if s.command_mut(&id).is_none() {
                    // Its start is before what we hold (a resync, or a capped file).
                    let (run, at) = (s.cur_run, s.cur_stop.clone());
                    s.push_command(Command { id: id.clone(), ts, run, at, start: Json::Null, end: None, end_ts: None, stops: Vec::new() });
                }
                if let Some(c) = s.command_mut(&id) {
                    c.end = Some(data.clone());
                    c.end_ts = Some(ts);
                    let j = Session::command_json(c);
                    msgs.push(patch("command", &sid, "command", j));
                }
            }
            "stop" => {
                let event = data.str_of("event").map(str::to_string).unwrap_or_else(|| format!("e?{seq}"));
                if let Some(r) = data.u64_of("run").filter(|r| *r > 0) {
                    s.cur_run = Some(r);
                }
                s.cur_stop = Some(event.clone());
                if s.stop_mut(&event).is_none() {
                    // The daemon names the command that made the stop; recordings from
                    // before it did are matched to the control command in progress.
                    let cmd = data.str_of("command").map(str::to_string).or_else(|| s.stopping_command());
                    let st = Stop { event: event.clone(), run: s.cur_run, ts, data: data.clone(), cmd: cmd.clone(), snapshot: false };
                    msgs.push(patch("stop", &sid, "stop", Session::stop_json(&st)));
                    s.stops.push_back(st);
                    if s.stops.len() > MAX_STOPS {
                        s.stops.pop_front();
                        s.stops_dropped += 1;
                    }
                    if let Some(c) = cmd.and_then(|c| s.command_mut(&c)) {
                        c.stops.push(event);
                        let j = Session::command_json(c);
                        msgs.push(patch("command", &sid, "command", j));
                    }
                }
            }
            "snapshot" => {
                header = false;
                let event = data.str_of("event").map(str::to_string).or_else(|| s.cur_stop.clone()).unwrap_or_default();
                let text: Arc<str> = data.to_line().into();
                if let Some(i) = s.snapshots.iter().position(|(e, _)| *e == event) {
                    s.snapshots.remove(i);
                }
                let first = match s.stop_mut(&event) {
                    Some(st) => !std::mem::replace(&mut st.snapshot, true),
                    None => !s.snapshots.iter().any(|(e, _)| *e == event),
                };
                s.snapshots.push_back((event.clone(), text));
                while s.snapshots.len() > MAX_SNAPSHOTS {
                    s.snapshots.pop_front();
                }
                if first {
                    s.add_paths(&event, data);
                }
                msgs.push(Msg::new("snapshot", Json::obj().with("s", sid.as_str()).with("event", event.as_str()).with("snapshot", data.clone())));
                if first {
                    msgs.push(patch("paths", &sid, "paths", paths_json(&s.paths)));
                }
            }
            "heartbeat" => s.heartbeat = data.clone(),
            "experiment" => {
                // Folded once per experiment id, whatever replays or resyncs send again.
                let xid = data.str_of("id").map(str::to_string).unwrap_or_else(|| format!("x?{seq}"));
                if s.progress.str_of("id") == Some(xid.as_str()) {
                    s.progress = Json::Null;
                }
                if s.experiment_ids.insert(xid.clone()) {
                    let sum = experiment_summary(data, ts);
                    s.experiments.push_back(sum.clone());
                    while s.experiments.len() > MAX_EXPERIMENTS {
                        s.experiments.pop_front();
                    }
                    msgs.push(patch("experiment", &sid, "experiment", sum));
                    if s.add_experiment_paths(&xid, data) {
                        msgs.push(patch("paths", &sid, "paths", paths_json(&s.paths)));
                    }
                }
            }
            "experiment.progress" => {
                // Only the latest, for an experiment not finished yet.
                let done = data.str_of("id").is_some_and(|x| s.experiment_ids.contains(x));
                s.progress = if done { Json::Null } else { data.clone() };
            }
            "breakpoints" => {
                header = false;
                s.breakpoints = data.clone();
                msgs.push(patch("breakpoints", &sid, "breakpoints", data.clone()));
            }
            "modules" => {
                header = false;
                s.modules = data.clone();
                msgs.push(patch("modules", &sid, "modules", data.clone()));
            }
            "output" => {
                header = false;
                let item = Json::obj().with("ts", ts).with("data", data.clone());
                s.output.push_back(item.clone());
                if s.output.len() > MAX_OUTPUT {
                    s.output.pop_front();
                    s.output_dropped += 1;
                }
                msgs.push(patch("output", &sid, "output", item));
            }
            "note" => {
                let item = Json::obj().with("ts", ts).with("at", s.cur_stop.as_deref()).with("data", data.clone());
                s.notes.push_back(item.clone());
                if s.notes.len() > MAX_NOTES {
                    s.notes.pop_front();
                }
                msgs.push(patch("note", &sid, "note", item));
            }
            "resync" => {
                s.resyncs += 1;
                if let Some(n) = data.u64_of("newest") {
                    s.resync_newest = Some(n);
                    s.last_seq = Some(s.last_seq.map_or(n, |l| l.max(n)));
                }
            }
            "capped" => s.capped = data.clone(),
            _ => header = false, // unknown types are ignored (newer daemons)
        }
        if header {
            msgs.push(patch("session", &sid, "session", self.sessions[idx].header()));
        }
        msgs
    }
}

pub struct PathFrame {
    pub func: String,
    pub place: String,
    pub inlined: bool,
    pub line: Option<u64>,
}

/// Each unwound thread's frames in a snapshot, outermost first, without the frames below
/// `main`. A backtrace cut by the frame limit starts with a `...` node, so it is not
/// mistaken for one that starts at the program's outermost frame.
fn ev_backtraces(snap: &Json) -> Vec<(String, Vec<PathFrame>)> {
    let mut out = Vec::new();
    let Some(frames) = snap.get("frames").and_then(Json::as_obj) else { return out };
    let threads = snap.get("threads").and_then(Json::as_arr).unwrap_or(&[]);
    for (thread, list) in frames {
        let Some(list) = list.as_arr() else { continue };
        let cut = threads.iter().any(|t| t.str_of("id") == Some(thread) && t.get("more_frames").and_then(Json::as_bool) == Some(true));
        let mut fs: Vec<PathFrame> = list
            .iter()
            .filter(|f| f.get("below_main").and_then(Json::as_bool) != Some(true))
            .map(|f| {
                let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
                let file = f.str_of("file").map(base);
                PathFrame {
                    func: f.str_of("fn").unwrap_or("??").to_string(),
                    place: file.clone().or_else(|| f.str_of("module").map(base)).unwrap_or_default(),
                    inlined: f.get("inlined").and_then(Json::as_bool).unwrap_or(false),
                    line: if file.is_some() { f.u64_of("line") } else { None },
                }
            })
            .collect();
        fs.reverse();
        if cut && !fs.is_empty() {
            fs.insert(0, PathFrame { func: "...".into(), place: "outer frames not captured".into(), inlined: false, line: None });
        }
        out.push((thread.clone(), fs));
    }
    out
}
