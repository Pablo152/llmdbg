//! The session state the daemon holds between commands, and the helpers commands share:
//! stable identifiers (threads `tN`, breakpoints `bN`, stop events `eN`, frames scoped to
//! an event), stop snapshots, backtraces, address expressions and the status line.

use crate::frames::{display_frames, unwind, DisplayFrame, LiveMem, PhysFrame};
use crate::journal::Journal;
use crate::json::{addr, Json};
use crate::modules::{Module, ModuleSet, Symbolized};
use crate::out::{Doc, Failure, Handles, Status};
use crate::paths::SessionPaths;
use ldb_target::{BpId, Regs as UserRegs, SignalInfo, Target, Tid};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// Default `--deadline` of run commands, seconds.
pub const DEFAULT_DEADLINE: f64 = 30.0;
/// Longest `--deadline` accepted, seconds.
pub const MAX_DEADLINE: f64 = 3600.0;
/// Frames unwound by default for `bt`.
pub const DEFAULT_MAX_FRAMES: usize = 10_000;
/// Frames shown in a stop report.
pub const REPORT_FRAMES: usize = 8;

/// The daemon's state: the session, the target (separately locked, see `commands`), and a
/// condition variable signalled whenever a control command finishes.
pub struct Shared {
    pub sess: Mutex<Session>,
    pub target: Mutex<Option<Target>>,
    pub cv: Condvar,
    pub shutdown: AtomicBool,
}

impl Shared {
    pub fn new(s: Session) -> Shared {
        Shared { sess: Mutex::new(s), target: Mutex::new(None), cv: Condvar::new(), shutdown: AtomicBool::new(false) }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Session> {
        self.sess.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn lock_target(&self) -> std::sync::MutexGuard<'_, Option<Target>> {
        self.target.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What `open` loaded.
#[derive(Clone, Debug)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub stdin: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: i32,
    pub launched: bool,
    pub exe: PathBuf,
}

/// Thread ids `t1`, `t2`, ... in order of first sight, never reused in a session.
#[derive(Default, Debug)]
pub struct ThreadIds {
    map: BTreeMap<Tid, u32>,
    next: u32,
}

impl ThreadIds {
    pub fn id(&mut self, tid: Tid) -> u32 {
        if let Some(&n) = self.map.get(&tid) {
            return n;
        }
        self.next += 1;
        self.map.insert(tid, self.next);
        self.next
    }

    pub fn peek(&self, tid: Tid) -> Option<u32> {
        self.map.get(&tid).copied()
    }

    pub fn name(&self, tid: Tid) -> String {
        match self.peek(tid) {
            Some(n) => format!("t{n}"),
            None => format!("tid{tid}"),
        }
    }

    pub fn tid_of(&self, n: u32) -> Option<Tid> {
        self.map.iter().find(|(_, &v)| v == n).map(|(&k, _)| k)
    }

    /// A new process: tids may be reused by the kernel, ids are not.
    pub fn forget_tids(&mut self) {
        self.map.clear();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BpSpec {
    Func(String),
    Line(String, u64),
    Addr(u64),
}

#[derive(Clone, Debug)]
pub struct BpLoc {
    /// The module (by path) the location is in; `None` for an absolute address.
    pub module: Option<PathBuf>,
    /// Link-time address in the module (or the absolute address).
    pub link: u64,
    /// Runtime address once the module is loaded.
    pub addr: Option<u64>,
    /// The target breakpoint inserted there.
    pub target_id: Option<BpId>,
    /// An inlined copy of the function.
    pub inlined: bool,
    pub desc: String,
}

#[derive(Clone, Debug)]
pub struct UserBp {
    pub id: u32,
    pub spec: BpSpec,
    pub text: String,
    pub temporary: bool,
    pub hits: u64,
    pub locs: Vec<BpLoc>,
    /// For `file:line`: the line actually used (the next line with code).
    pub line_used: Option<u64>,
    /// Why an insertion failed, if it did.
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum StopKind {
    Breakpoint { addr: u64, bps: Vec<(u32, u64)>, deleted: Vec<u32> },
    Signal { info: SignalInfo },
    Step { done: u64, asked: u64 },
    Finish { from: String, rax: u64 },
    Until { reached: bool },
    Deadline { secs: f64, unresponsive: Vec<Tid> },
    Interrupted { secs: f64, unresponsive: Vec<Tid> },
    Exited { code: i32 },
    Killed { sig: i32 },
    Exec { path: String },
    Attached,
    Watchpoint { addr: u64 },
    /// A watchpoint of `ldb watch` reported an access (`crate::watch::WatchStop`).
    Watch(Box<crate::watch::WatchStop>),
    /// The frame holding a watched local returned: watchpoint `wid` (`expr`) was deleted.
    WatchScope { wid: u32, expr: String, func: String },
    /// An experiment (`ldb experiment`) ended at a hit of one of its probes: experiment
    /// `xid`, probe `probe` (`p1` or its name), hit sequence number `hit`, and why
    /// (`stop after 50 hits of p1`).
    Probe { addr: u64, xid: u32, probe: String, hit: u64, why: String },
}

impl StopKind {
    pub fn is_exit(&self) -> bool {
        matches!(self, StopKind::Exited { .. } | StopKind::Killed { .. })
    }

    /// Short reason, as used in the status line.
    pub fn reason(&self) -> String {
        match self {
            StopKind::Breakpoint { bps, .. } => match bps.first() {
                Some((b, _)) => format!("breakpoint b{b}"),
                None => "breakpoint".into(),
            },
            StopKind::Signal { info } => signal_name(info.sig),
            StopKind::Step { .. } => "step".into(),
            StopKind::Finish { .. } => "finish".into(),
            StopKind::Until { .. } => "until".into(),
            StopKind::Deadline { .. } => "deadline".into(),
            StopKind::Interrupted { .. } => "interrupted".into(),
            StopKind::Exited { code } => format!("exited {code}"),
            StopKind::Killed { sig } => format!("killed by {}", signal_name(*sig)),
            StopKind::Exec { .. } => "exec".into(),
            StopKind::Attached => "attached".into(),
            StopKind::Watchpoint { .. } => "watchpoint".into(),
            StopKind::Watch(w) => format!("watchpoint w{}", w.wid),
            StopKind::WatchScope { wid, .. } => format!("watchpoint w{wid} out of scope"),
            StopKind::Probe { xid, probe, .. } => format!("probe x{xid}.{probe}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThreadSnap {
    pub tid: Tid,
    pub regs: Option<UserRegs>,
    pub name: String,
}

/// A backtrace of one thread at one stop.
#[derive(Clone, Debug)]
pub struct Bt {
    pub phys: Vec<PhysFrame>,
    pub frames: Vec<DisplayFrame>,
    pub end: String,
    pub limited: bool,
    pub max: usize,
}

/// The current stop: what happened, every thread's registers, backtraces computed so far.
#[derive(Clone, Debug)]
pub struct StopRecord {
    pub id: u32,
    pub kind: StopKind,
    pub tid: Option<Tid>,
    pub threads: Vec<ThreadSnap>,
    pub bts: HashMap<Tid, Arc<Bt>>,
    pub when: Instant,
}

impl StopRecord {
    pub fn regs(&self, tid: Tid) -> Option<UserRegs> {
        self.threads.iter().find(|t| t.tid == tid).and_then(|t| t.regs)
    }
}

/// The control command in progress.
#[derive(Clone, Debug)]
pub struct Busy {
    pub cmd: String,
    pub client: i64,
    pub since: Instant,
    pub deadline: Option<Instant>,
    /// A run command (interruptible).
    pub runs: bool,
}

pub struct Session {
    pub paths: SessionPaths,
    pub program: Option<Program>,
    pub modules: ModuleSet,
    pub proc: Option<ProcInfo>,
    pub threads: ThreadIds,
    pub bps: Vec<UserBp>,
    pub next_bp: u32,
    /// The dynamic loader's `_dl_debug_state` breakpoint (library load events).
    pub solib_bp: Option<(u64, BpId)>,
    pub next_event: u32,
    pub current: Option<StopRecord>,
    pub handles: Handles,
    pub journal: Journal,
    pub busy: Option<Busy>,
    pub interrupt: Arc<AtomicBool>,
    /// Size of `output.log` when the last run started.
    pub output_mark: u64,
    /// Size of `output.log` when the last process was started (before its separator
    /// line): where `ldb output` starts.
    pub output_run: u64,
    /// The report of the last stop (returned by `wait`).
    pub last_report: Option<(u32, Doc)>,
    pub last_activity: Instant,
    /// Set by `close`: the daemon exits after answering.
    pub closing: bool,
    /// Copies the inferior's terminal output to the log.
    pub pump: Option<Arc<crate::pump::Pump>>,
    /// Handles of elided parts of rendered values (`#vN`).
    pub vhandles: crate::vars::ValueHandles,
    /// The live viewer's event bus (disabled outside a daemon).
    pub obs: crate::observe::Obs,
    /// Results of experiments (`ldb experiment`), the last few kept.
    pub experiments: crate::experiment::Store,
    /// Watchpoints (`ldb watch`), `w1`, `w2`, ...
    pub watches: Vec<crate::watch::Watch>,
    pub next_watch: u32,
    /// Notes for the next answer that reports a stop (watchpoints re-armed or deleted
    /// when a process started or ended).
    pub pending_notes: Vec<String>,
    /// Changes `ldb set` and `ldb call` made to this process: (`set` or `call`, what, at
    /// which stop). Shown in the status line, so that later behaviour is never taken for
    /// the unmodified program's.
    pub modified: Vec<(&'static str, String)>,
}

impl Session {
    pub fn new(paths: SessionPaths, journal: Journal) -> Session {
        Session {
            paths,
            program: None,
            modules: ModuleSet::default(),
            proc: None,
            threads: ThreadIds::default(),
            bps: Vec::new(),
            next_bp: 0,
            solib_bp: None,
            next_event: 0,
            current: None,
            handles: Handles::default(),
            journal,
            busy: None,
            interrupt: Arc::new(AtomicBool::new(false)),
            output_mark: 0,
            output_run: 0,
            last_report: None,
            last_activity: Instant::now(),
            closing: false,
            pump: None,
            vhandles: Default::default(),
            obs: Default::default(),
            experiments: Default::default(),
            watches: Vec::new(),
            next_watch: 0,
            pending_notes: Vec::new(),
            modified: Vec::new(),
        }
    }

    pub fn program_name(&self) -> Option<String> {
        self.program.as_ref().map(|p| crate::index::basename(&p.path)).or_else(|| self.proc.as_ref().map(|p| crate::index::basename(&p.exe)))
    }

    /// The process is alive (stopped between commands).
    pub fn alive(&self) -> bool {
        self.proc.is_some()
    }

    // ------------------------------------------------------------------ status line

    pub fn status(&self) -> Status {
        let prog = self.program_name();
        let mut j = Json::obj();
        let mut parts: Vec<String> = Vec::new();
        if let Some(b) = &self.busy {
            let el = b.since.elapsed().as_secs_f64();
            let mut t = format!("busy: `{}` running for {el:.1}s", b.cmd);
            if let Some(d) = b.deadline {
                t.push_str(&format!(", deadline in {:.1}s", d.saturating_duration_since(Instant::now()).as_secs_f64()));
            }
            parts.push(t);
            j.set("state", if b.runs { "running" } else { "busy" });
            j.set("busy", Json::obj().with("cmd", b.cmd.as_str()).with("seconds", (el * 10.0).round() / 10.0));
            if let Some(c) = &self.current {
                parts.push(format!("last stop e{}", c.id));
                j.set("event", format!("e{}", c.id));
            }
        } else if let Some(p) = &self.proc {
            match &self.current {
                Some(c) => {
                    let mut t = format!("stopped e{} {}", c.id, c.kind.reason());
                    if let Some(tid) = c.tid {
                        t.push_str(&format!(" in {}", self.threads.name(tid)));
                        j.set("thread", self.threads.name(tid));
                    }
                    parts.push(t);
                    j.set("state", "stopped");
                    j.set("event", format!("e{}", c.id));
                    j.set("reason", c.kind.reason());
                    let n = c.threads.len();
                    parts.push(format!("{n} thread{}", if n == 1 { "" } else { "s" }));
                    j.set("threads", n);
                }
                None => {
                    parts.push("stopped".into());
                    j.set("state", "stopped");
                }
            }
            parts.push(format!("pid {}", p.pid));
            j.set("pid", p.pid);
            if !self.modified.is_empty() {
                let sets = self.modified.iter().filter(|m| m.0 == "set").count();
                let calls = self.modified.len() - sets;
                let mut what = Vec::new();
                if sets > 0 {
                    what.push(format!("{sets} set{}", if sets == 1 { "" } else { "s" }));
                }
                if calls > 0 {
                    what.push(format!("{calls} call{}", if calls == 1 { "" } else { "s" }));
                }
                parts.push(format!("MODIFIED by {}", what.join(", ")));
                j.set("modified", Json::obj().with("set", sets).with("call", calls));
            }
        } else if let Some(c) = self.current.as_ref().filter(|c| c.kind.is_exit()) {
            parts.push(format!("{} at e{}", c.kind.reason(), c.id));
            j.set("state", "exited");
            j.set("event", format!("e{}", c.id));
            j.set("reason", c.kind.reason());
        } else if self.program.is_some() {
            parts.push("not started".into());
            j.set("state", "loaded");
        } else {
            parts.push("no program (ldb open <binary>)".into());
            j.set("state", "none");
        }
        if let Some(p) = &prog {
            parts.push(p.clone());
            j.set("program", p.as_str());
        }
        let nb = self.bps.len();
        if nb > 0 {
            j.set("breakpoints", nb);
        }
        Status { text: format!("[{}]", parts.join(" | ")), json: j }
    }

    // ------------------------------------------------------------------ failures

    pub fn need_program(&self) -> Result<&Program, Failure> {
        self.program.as_ref().ok_or_else(|| Failure::new("no-program", "no program is loaded").fix("ldb open <binary> [-- args...]"))
    }

    /// The current stop of a live process.
    pub fn need_stop(&self) -> Result<&StopRecord, Failure> {
        if !self.alive() {
            return Err(self.no_process());
        }
        self.current.as_ref().ok_or_else(|| self.no_process())
    }

    pub fn no_process(&self) -> Failure {
        if let Some(c) = self.current.as_ref().filter(|c| c.kind.is_exit()) {
            return Failure::new("no-process", format!("the process is gone ({} at e{})", c.kind.reason(), c.id)).fix("ldb run");
        }
        if self.program.is_some() {
            Failure::new("no-process", "the program is not running").fix("ldb run")
        } else {
            Failure::new("no-process", "no program is loaded").fix("ldb open <binary>")
        }
    }

    // ------------------------------------------------------------------ threads

    /// The thread a command applies to: `--thread tN`, else the event's thread, else the
    /// first thread.
    pub fn pick_thread(&self, flag: Option<&str>) -> Result<Tid, Failure> {
        let stop = self.need_stop()?;
        match flag {
            Some(t) => self.parse_thread(t),
            None => stop
                .tid
                .filter(|t| stop.threads.iter().any(|x| x.tid == *t))
                .or_else(|| stop.threads.iter().min_by_key(|t| self.threads.peek(t.tid).unwrap_or(u32::MAX)).map(|t| t.tid))
                .ok_or_else(|| Failure::new("no-thread", "the process has no threads")),
        }
    }

    pub fn parse_thread(&self, t: &str) -> Result<Tid, Failure> {
        let stop = self.need_stop()?;
        let n: Option<u32> = t.strip_prefix('t').and_then(|x| x.parse().ok());
        let tid = n.and_then(|n| self.threads.tid_of(n));
        match tid {
            Some(tid) if stop.threads.iter().any(|x| x.tid == tid) => Ok(tid),
            Some(_) => Err(Failure::new("not-found", format!("thread {t} has exited")).fix("ldb threads")),
            None => Err(Failure::new("not-found", format!("no thread {t} (threads are t1, t2, ...)")).fix("ldb threads")),
        }
    }

    /// The event's thread is shown with short frame ids (`f3`), others with `t2.f3`.
    pub fn frame_prefix(&self, tid: Tid) -> String {
        match self.current.as_ref().and_then(|c| c.tid) {
            Some(t) if t == tid => String::new(),
            _ => format!("{}.", self.threads.name(tid)),
        }
    }

    /// Canonical frame id: `e7.f3` (event thread) or `e7.t2.f3`.
    pub fn frame_id(&self, tid: Tid, n: usize) -> String {
        let e = self.current.as_ref().map(|c| c.id).unwrap_or(0);
        format!("e{e}.{}f{n}", self.frame_prefix(tid))
    }

    /// Parses `f3`, `t2.f3`, `e7.f3`, `e7.t2.f3`. A frame of another stop event is an
    /// error: the target has moved and frame numbers would mean something else.
    pub fn parse_frame(&self, s: &str, thread_flag: Option<&str>) -> Result<(Tid, usize), Failure> {
        let stop = self.need_stop()?;
        let bad = || Failure::new("usage", format!("bad frame id {s:?}: use f3, t2.f3 or e7.t2.f3 as printed by bt")).fix("ldb bt");
        let mut thread = thread_flag.map(|t| t.to_string());
        let mut frame: Option<usize> = None;
        for part in s.split('.') {
            if let Some(e) = part.strip_prefix('e') {
                let e: u32 = e.parse().map_err(|_| bad())?;
                if e != stop.id {
                    return Err(Failure::new(
                        "stale",
                        format!("frame {s} belongs to stop e{e}, but the target has moved on to e{}; frame numbers are only valid at their stop", stop.id),
                    )
                    .fix("ldb bt (frames of the current stop)"));
                }
            } else if part.starts_with('t') {
                thread = Some(part.to_string());
            } else if let Some(f) = part.strip_prefix('f') {
                frame = Some(f.parse().map_err(|_| bad())?);
            } else if let Ok(n) = part.parse::<usize>() {
                frame = Some(n);
            } else {
                return Err(bad());
            }
        }
        let tid = self.pick_thread(thread.as_deref())?;
        Ok((tid, frame.ok_or_else(bad)?))
    }

    // ------------------------------------------------------------------ backtraces

    /// The backtrace of `tid` at the current stop, computed with `max` frames at least
    /// (cached per stop). Needs the live target unless already cached.
    pub fn bt(&mut self, target: Option<&Target>, tid: Tid, max: usize) -> Result<Arc<Bt>, Failure> {
        let stop = self.need_stop()?;
        if let Some(b) = stop.bts.get(&tid) {
            if b.frames.len() > max {
                return Ok(Arc::new(truncate_bt(b, max)));
            }
            if b.max >= max || !b.limited {
                return Ok(b.clone());
            }
        }
        let Some(t) = target else {
            return Err(Failure::new("busy", "the target is running; only backtraces captured at the last stop are available").fix("ldb wait"));
        };
        let regs = stop.regs(tid).ok_or_else(|| Failure::new("target", format!("cannot read the registers of {}", self.threads.name(tid))))?;
        let mut mem = LiveMem::new(t);
        let u = unwind(&mut mem, &self.modules, &regs, max);
        let keep = self.keep_names();
        let frames = display_frames(&self.modules, &u.frames, &keep);
        let b = Arc::new(Bt { phys: u.frames, frames, end: u.end, limited: u.limited, max });
        if let Some(c) = self.current.as_mut() {
            c.bts.insert(tid, b.clone());
        }
        Ok(b)
    }

    // ------------------------------------------------------------------ addresses

    /// Evaluates an address expression: numbers (hex with 0x), `$reg` (of frame 0 of the
    /// thread, or of `frame`), function or global names, joined by `+` and `-`.
    pub fn eval_addr(&mut self, target: Option<&Target>, expr: &str, thread: Option<&str>) -> Result<u64, Failure> {
        let simple = self.eval_addr_simple(target, expr, thread);
        let Err(f) = simple else { return simple };
        // Not a number, register or symbol sum: a C expression of frame 0 (`&r->part`,
        // `p->buf`, `a + i`), as `print` evaluates it, when the process is stopped.
        match target {
            Some(t) if self.current.is_some() && self.proc.is_some() => match self.eval_addr_c(t, expr, thread) {
                Ok(v) => Ok(v),
                Err(c) if expr.contains(|ch: char| "->.[]()*&".contains(ch)) => Err(c),
                Err(_) => Err(f),
            },
            _ => Err(f),
        }
    }

    /// An address from a C expression in frame 0: a pointer's or an integer's value, else
    /// the address of the object (a structure or an array in memory).
    fn eval_addr_c(&mut self, t: &Target, expr: &str, thread: Option<&str>) -> Result<u64, Failure> {
        let tid = self.pick_thread(thread)?;
        self.bt(Some(t), tid, 2)?;
        let fid = self.frame_id(tid, 0);
        let ev = crate::pexpr::evaluate_in_frame(self, t, tid, 0, &fid, expr.trim())?;
        let v = ev.value;
        use ldb_cexpr::consts::{K_BOOL, K_INT, K_PTR};
        match v.cls.kind {
            K_PTR | K_INT | K_BOOL if v.count == 0 && (v.loaded || !v.in_memory) => Ok(v.as_u64()),
            _ if v.in_memory => Ok(v.addr),
            _ => Err(Failure::new("usage", format!("{expr} is not an address: it is neither a pointer, an integer nor an object in memory"))),
        }
    }

    fn eval_addr_simple(&mut self, target: Option<&Target>, expr: &str, thread: Option<&str>) -> Result<u64, Failure> {
        let e = expr.trim().trim_start_matches('*').trim_start_matches('&');
        let mut total: u64 = 0;
        let mut sign = 1i8;
        let mut tok = String::new();
        let mut terms: Vec<(i8, String)> = Vec::new();
        let mut depth = 0;
        for c in e.chars() {
            match c {
                '<' | '(' => {
                    depth += 1;
                    tok.push(c)
                }
                '>' | ')' => {
                    depth -= 1;
                    tok.push(c)
                }
                '+' | '-' if depth == 0 && !tok.trim().is_empty() => {
                    terms.push((sign, std::mem::take(&mut tok)));
                    sign = if c == '+' { 1 } else { -1 };
                }
                c => tok.push(c),
            }
        }
        terms.push((sign, tok));
        for (sg, t) in terms {
            let t = t.trim();
            let v = self.eval_term(target, t, thread)?;
            total = if sg > 0 { total.wrapping_add(v) } else { total.wrapping_sub(v) };
        }
        Ok(total)
    }

    fn eval_term(&mut self, _target: Option<&Target>, t: &str, thread: Option<&str>) -> Result<u64, Failure> {
        if t.is_empty() {
            return Err(Failure::new("usage", "empty address expression"));
        }
        if let Some(v) = crate::cmdline::parse_u64(t) {
            return Ok(v);
        }
        if let Some(r) = t.strip_prefix('$') {
            let tid = self.pick_thread(thread)?;
            let regs = self.need_stop()?.regs(tid).ok_or_else(|| Failure::new("target", "registers unavailable"))?;
            return reg_value(&regs, r).ok_or_else(|| Failure::new("usage", format!("unknown register ${r} (rax..r15, rip/pc, rsp/sp, rbp/fp, eflags, fs_base, gs_base)")));
        }
        // A function name: its entry (or the only match).
        let found = self.lookup_function(t);
        match found.len() {
            0 => {
                if let Some(a) = self.lookup_global(t) {
                    return Ok(a);
                }
                Err(Failure::new("not-found", format!("no function or global named {t:?} in the loaded modules")).fix("ldb modules (to check what is loaded)"))
            }
            _ => Ok(found[0].0),
        }
    }

    /// Functions matching `name` in every module: (runtime or link address, description).
    /// Before the process exists only the main executable is searched (link-time addresses).
    pub fn lookup_function(&self, name: &str) -> Vec<(u64, String, bool)> {
        let mut out = Vec::new();
        for (m, bias) in self.searchable_modules() {
            for x in m.index.lookup_function(&m.elf, name) {
                out.push((x.addr.wrapping_add(bias), x.name, x.inlined));
            }
        }
        // Real functions first: an address expression means the function's entry.
        out.sort_by_key(|x| x.2);
        out
    }

    /// A global variable's address from ELF symbols (objects).
    pub fn lookup_global(&self, name: &str) -> Option<u64> {
        for (m, bias) in self.searchable_modules() {
            if let Ok(e) = ldb_elf::Elf::parse(m.elf.data()) {
                for t in [e.symtab(), e.dynsym()].into_iter().flatten().flatten() {
                    for i in 0..t.count() {
                        let Ok(s) = t.symbol(i) else { continue };
                        if (s.kind() == 1 || s.kind() == 6) && s.st_shndx != 0 && t.symbol_name(&s).ok() == Some(name.as_bytes()) {
                            return Some(s.st_value.wrapping_add(bias));
                        }
                    }
                }
            }
        }
        None
    }

    /// (module, bias) pairs to search by name.
    pub fn searchable_modules(&self) -> Vec<(Arc<Module>, u64)> {
        if !self.modules.loaded.is_empty() {
            self.modules.loaded.iter().map(|l| (l.module.clone(), l.bias)).collect()
        } else if let Some(m) = &self.modules.main {
            vec![(m.clone(), 0)]
        } else {
            Vec::new()
        }
    }

    pub fn symbolize(&self, a: u64) -> Symbolized {
        self.modules.symbolize(a)
    }

    /// `func (file:line)` or `func` or `module+0x..` or `??`.
    pub fn describe(&self, a: u64) -> String {
        let s = self.symbolize(a);
        let mut d = match (&s.func, s.chain.first()) {
            (_, Some(c)) if c.inlined => format!("{} [inlined in {}]", c.name, s.chain.last().map(|l| l.name.as_str()).unwrap_or("?")),
            (_, Some(c)) => c.name.clone(),
            (Some(_), None) => s.func_text(a),
            _ => match (&s.module, s.link_addr) {
                (Some(m), Some(l)) => format!("{m}+{l:#x}"),
                _ => match self.modules.mapping(a) {
                    Some(m) => {
                        let perms = format!("{}{}{}", if m.read { "r" } else { "-" }, if m.write { "w" } else { "-" }, if m.exec { "x" } else { "-" });
                        let name = if m.path.is_empty() { "anonymous mapping".to_string() } else { m.path.clone() };
                        format!("{name}+{:#x} {perms}", a - m.start)
                    }
                    None if self.proc.is_some() => "unmapped".into(),
                    None => "??".into(),
                },
            },
        };
        if let Some(l) = &s.line {
            d.push_str(&format!(" ({}:{})", l.file, l.line));
        } else if s.func.is_some() {
            if let Some(m) = &s.module {
                d.push_str(&format!(" ({m})"));
            }
        }
        d
    }

    /// Functions a breakpoint of the current stop was set on: inlined calls of them stay
    /// visible at their first instruction (`display_frames`, `describe_stop_pc`).
    pub fn keep_names(&self) -> Vec<String> {
        let mut keep = Vec::new();
        if let Some(StopKind::Breakpoint { bps, .. }) = self.current.as_ref().map(|c| &c.kind) {
            for (id, _) in bps {
                if let Some(BpSpec::Func(n)) = self.bps.iter().find(|b| b.id == *id).map(|b| &b.spec) {
                    keep.push(crate::index::last_component(n).to_string());
                }
            }
        }
        keep
    }

    /// How a thread's pc at the current stop is named (frame 0): `describe`, choosing the
    /// inline level by the rule of the backtrace (`display_frames`) and the stop report,
    /// which is gdb's: an inlined call that starts exactly at the pc is not entered yet,
    /// unless a breakpoint of this stop names it. Every command naming a stopped thread's
    /// position uses this, so `bt`, the stop report, `regs`, `threads` and the viewer agree.
    pub fn describe_stop_pc(&self, pc: u64) -> String {
        self.describe_at(pc, &self.keep_names())
    }

    /// Like `describe`, for the first instruction of a function or inlined call: inlined
    /// calls that start exactly at `a` count as not entered yet (gdb's rule), except the
    /// one named `keep` (the function a breakpoint was set on).
    pub fn describe_entry(&self, a: u64, keep: Option<&str>) -> String {
        let keep: Vec<String> = keep.map(|k| vec![k.to_string()]).unwrap_or_default();
        self.describe_at(a, &keep)
    }

    fn describe_at(&self, a: u64, keep: &[String]) -> String {
        let s = self.symbolize(a);
        if s.chain.len() < 2 {
            return self.describe(a);
        }
        let mut loc = s.line.clone();
        let mut i = 0;
        while i + 1 < s.chain.len() {
            let l = &s.chain[i];
            let kept = keep.iter().any(|k| l.name == *k || l.name.ends_with(&format!("::{k}")));
            if !l.inlined || Some(l.low) != s.link_addr || kept {
                break;
            }
            loc = l.call.clone();
            i += 1;
        }
        let lvl = &s.chain[i];
        let mut d = if lvl.inlined {
            format!("{} [inlined in {}]", lvl.name, s.chain.last().map(|x| x.name.as_str()).unwrap_or("?"))
        } else {
            lvl.name.clone()
        };
        if let Some(l) = loc {
            d.push_str(&format!(" ({}:{})", l.file, l.line));
        }
        d
    }

    /// Breakpoints (user ids) located at runtime address `a`.
    pub fn bps_at(&self, a: u64) -> Vec<u32> {
        self.bps.iter().filter(|b| b.locs.iter().any(|l| l.addr == Some(a))).map(|b| b.id).collect()
    }

    /// The program output written since `from` (last lines, bounded).
    pub fn output_since(&self, from: u64, max_lines: usize, max_bytes: usize) -> (usize, Vec<String>) {
        if let Some(p) = &self.pump {
            p.settle(std::time::Duration::from_millis(50));
        }
        let Ok(data) = std::fs::read(&self.paths.output) else { return (0, Vec::new()) };
        let from = (from as usize).min(data.len());
        let new = String::from_utf8_lossy(&data[from..]).into_owned();
        let lines: Vec<&str> = new.lines().collect();
        let total = lines.len();
        // A sanitizer report says what happened in its first lines, not its last.
        let report = lines.iter().position(|l| sanitizer_line(l));
        let picked: Vec<&str> = match report {
            Some(i) => lines[i..].iter().take(max_lines).copied().collect(),
            None => lines[lines.len().saturating_sub(max_lines)..].to_vec(),
        };
        let mut out: Vec<String> = Vec::new();
        let mut bytes = 0;
        for l in picked {
            let l = crate::journal::clip(l, 200);
            bytes += l.len() + 1;
            if bytes > max_bytes && !out.is_empty() {
                if report.is_none() {
                    out.remove(0);
                } else {
                    break;
                }
            }
            out.push(l);
        }
        (total, out)
    }

    /// The program output written since offset `from` of the log, whole: (bytes, text).
    pub fn output_text(&self, from: u64) -> (usize, String) {
        if let Some(p) = &self.pump {
            p.settle(std::time::Duration::from_millis(50));
        }
        let Ok(data) = std::fs::read(&self.paths.output) else { return (0, String::new()) };
        let from = (from as usize).min(data.len());
        (data.len() - from, String::from_utf8_lossy(&data[from..]).into_owned())
    }

    pub fn output_len(&self) -> u64 {
        if let Some(p) = &self.pump {
            p.drain();
        }
        std::fs::metadata(&self.paths.output).map(|m| m.len()).unwrap_or(0)
    }
}

/// The first line of a sanitizer report.
pub fn sanitizer_line(l: &str) -> bool {
    l.contains("ERROR: AddressSanitizer") || l.contains("ERROR: LeakSanitizer") || l.contains("runtime error:") || l.contains("WARNING: ThreadSanitizer")
}

/// The first `max` display frames of a backtrace (whole physical frames).
fn truncate_bt(b: &Bt, max: usize) -> Bt {
    let frames: Vec<_> = b.frames.iter().take(max).cloned().collect();
    let nphys = frames.last().map(|f| f.phys + 1).unwrap_or(0);
    Bt {
        phys: b.phys.iter().take(nphys).copied().collect(),
        frames,
        end: format!("stopped at the frame limit ({max}); raise it with --max"),
        limited: true,
        max,
    }
}

/// A register of a user register set by name.
pub fn reg_value(r: &UserRegs, name: &str) -> Option<u64> {
    Some(match name {
        "rax" => r.rax,
        "rbx" => r.rbx,
        "rcx" => r.rcx,
        "rdx" => r.rdx,
        "rsi" => r.rsi,
        "rdi" => r.rdi,
        "rbp" | "fp" => r.rbp,
        "rsp" | "sp" => r.rsp,
        "r8" => r.r8,
        "r9" => r.r9,
        "r10" => r.r10,
        "r11" => r.r11,
        "r12" => r.r12,
        "r13" => r.r13,
        "r14" => r.r14,
        "r15" => r.r15,
        "rip" | "pc" => r.rip,
        "eflags" | "rflags" => r.eflags,
        "fs_base" => r.fs_base,
        "gs_base" => r.gs_base,
        "orig_rax" => r.orig_rax,
        _ => return None,
    })
}

pub fn signal_name(sig: i32) -> String {
    const N: [&str; 32] = [
        "0", "SIGHUP", "SIGINT", "SIGQUIT", "SIGILL", "SIGTRAP", "SIGABRT", "SIGBUS", "SIGFPE", "SIGKILL", "SIGUSR1", "SIGSEGV", "SIGUSR2", "SIGPIPE", "SIGALRM",
        "SIGTERM", "SIGSTKFLT", "SIGCHLD", "SIGCONT", "SIGSTOP", "SIGTSTP", "SIGTTIN", "SIGTTOU", "SIGURG", "SIGXCPU", "SIGXFSZ", "SIGVTALRM", "SIGPROF", "SIGWINCH",
        "SIGIO", "SIGPWR", "SIGSYS",
    ];
    if (1..32).contains(&sig) {
        N[sig as usize].to_string()
    } else if (34..=64).contains(&sig) {
        format!("SIGRTMIN+{}", sig - 34)
    } else {
        format!("signal {sig}")
    }
}

pub fn parse_signal(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return (0..=64).contains(&n).then_some(n);
    }
    let up = s.to_ascii_uppercase();
    let up = if up.starts_with("SIG") { up } else { format!("SIG{up}") };
    (1..32).find(|&i| signal_name(i) == up)
}

/// What `si_code` means for the signal, when the kernel sent it.
pub fn signal_code_text(sig: i32, code: i32) -> Option<&'static str> {
    Some(match (sig, code) {
        (_, 0) => "sent by kill",
        (_, -6) => "sent by tkill/tgkill (raise, abort)",
        (_, -1) => "sent by sigqueue",
        (11, 1) => "SEGV_MAPERR: address not mapped",
        (11, 2) => "SEGV_ACCERR: no permission for the access",
        (11, 3) => "SEGV_BNDERR: bounds check failed",
        (11, 4) => "SEGV_PKUERR: protection key",
        (11, 128) => "general protection fault (non-canonical address or privileged instruction; fault address not reported)",
        (7, 1) => "BUS_ADRALN: misaligned address",
        (7, 2) => "BUS_ADRERR: nonexistent physical address (past the end of a mapped file?)",
        (7, 3) => "BUS_OBJERR: hardware error",
        (8, 1) => "FPE_INTDIV: integer divide by zero",
        (8, 2) => "FPE_INTOVF: integer overflow",
        (8, 3) => "FPE_FLTDIV: floating-point divide by zero",
        (8, 4) => "FPE_FLTOVF",
        (8, 5) => "FPE_FLTUND",
        (8, 6) => "FPE_FLTRES",
        (8, 7) => "FPE_FLTINV",
        (4, 1) => "ILL_ILLOPC: illegal opcode",
        (4, 2) => "ILL_ILLOPN: illegal operand",
        (4, 5) => "ILL_PRVOPC: privileged opcode",
        (4, 128) => "illegal instruction (ud2 or invalid opcode)",
        (5, 128) => "int3 not set by the debugger",
        _ => return None,
    })
}

/// A JSON description of a stop kind.
pub fn kind_json(s: &Session, k: &StopKind) -> Json {
    let mut j = Json::obj().with("reason", match k {
        StopKind::Breakpoint { .. } => "breakpoint",
        StopKind::Signal { .. } => "signal",
        StopKind::Step { .. } => "step",
        StopKind::Finish { .. } => "finish",
        StopKind::Until { .. } => "until",
        StopKind::Deadline { .. } => "deadline",
        StopKind::Interrupted { .. } => "interrupted",
        StopKind::Exited { .. } => "exited",
        StopKind::Killed { .. } => "killed",
        StopKind::Exec { .. } => "exec",
        StopKind::Attached => "attached",
        StopKind::Watchpoint { .. } | StopKind::Watch(_) => "watchpoint",
        StopKind::WatchScope { .. } => "watchpoint-scope",
        StopKind::Probe { .. } => "probe",
    });
    match k {
        StopKind::Breakpoint { addr: a, bps, deleted } => {
            j.set("addr", addr(*a));
            j.set("breakpoints", bps.iter().map(|(b, h)| Json::obj().with("id", format!("b{b}")).with("hits", *h)).collect::<Vec<_>>());
            if !deleted.is_empty() {
                j.set("deleted", deleted.iter().map(|b| format!("b{b}")).collect::<Vec<_>>());
            }
        }
        StopKind::Signal { info } => {
            j.set("signal", signal_name(info.sig));
            j.set("code", info.code);
            if let Some(t) = signal_code_text(info.sig, info.code) {
                j.set("meaning", t);
            }
            if let Some(f) = info.fault_addr.filter(|_| info.code != 128) {
                j.set("fault_addr", addr(f));
            }
            if let Some((pid, _)) = info.sender {
                j.set("sender_pid", pid);
            }
        }
        StopKind::Step { done, asked } => {
            j.set("steps", *done);
            j.set("asked", *asked);
        }
        StopKind::Finish { from, rax } => {
            j.set("from", from.as_str());
            j.set("rax", addr(*rax));
        }
        StopKind::Until { reached } => j.set("reached", *reached),
        StopKind::Deadline { secs, unresponsive } | StopKind::Interrupted { secs, unresponsive } => {
            j.set("seconds", (*secs * 100.0).round() / 100.0);
            if !unresponsive.is_empty() {
                j.set("unresponsive", unresponsive.iter().map(|t| s.threads.name(*t)).collect::<Vec<_>>());
            }
        }
        StopKind::Exited { code } => j.set("code", *code),
        StopKind::Killed { sig } => j.set("signal", signal_name(*sig)),
        StopKind::Exec { path } => j.set("path", path.as_str()),
        StopKind::Attached => {}
        StopKind::Watchpoint { addr: a } => j.set("addr", addr(*a)),
        StopKind::Watch(w) => {
            if let Json::Obj(m) = w.json() {
                for (k, v) in m {
                    j.set(&k, v);
                }
            }
        }
        StopKind::WatchScope { wid, expr, func } => {
            j.set("watch", format!("w{wid}"));
            j.set("expr", expr.as_str());
            j.set("function", func.as_str());
            j.set("deleted", true);
        }
        StopKind::Probe { addr: a, xid, probe, hit, why } => {
            j.set("addr", addr(*a));
            j.set("experiment", format!("x{xid}"));
            j.set("probe", probe.as_str());
            j.set("hit", format!("x{xid}.{hit}"));
            j.set("why", why.as_str());
        }
    }
    j
}
