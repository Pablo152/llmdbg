//! Command execution: locking rules, every command, rendering and the journal.
//!
//! Locking. The session (`Shared::sess`) and the target (`Shared::target`) have separate
//! locks. A control command first marks the session busy (under the session lock), then
//! takes the target lock and keeps it for its whole run, taking the session lock only
//! briefly. Read commands hold the session lock and only *try* the target lock: while a
//! control command runs they answer from the snapshot of the last stop (registers,
//! backtraces computed at that stop) or say the target is running. The target lock is
//! never waited for while holding the session lock, so the two cannot deadlock.

use crate::cmdline::{self, Args, Class, Spec};
use crate::exec::{self, Goal, RunEnd};
use crate::frames::REG_NAMES;
use crate::json::{addr, Json};
use crate::modules::Module;
use crate::out::{self, CmdResult, Doc, Failure};
use crate::proto::{Request, Response, EXIT_ERROR, EXIT_OK};
use crate::session::*;
use ldb_target::Target;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Margin over a run's deadline before the client gives up waiting.
pub const WAIT_MARGIN_MS: u64 = 60_000;

/// How long the client should wait for this request at most.
pub fn expected_ms(argv: &[String]) -> u64 {
    let Some(spec) = argv.first().and_then(|c| cmdline::find(c)) else { return WAIT_MARGIN_MS };
    let dl = cmdline::parse(spec, &argv[1..])
        .ok()
        .and_then(|a| a.deadline(DEFAULT_DEADLINE, MAX_DEADLINE).ok())
        .unwrap_or(Duration::from_secs_f64(DEFAULT_DEADLINE));
    match spec.name {
        "run" | "continue" | "stepi" | "finish" | "until" | "wait" | "experiment" | "call" => dl.as_millis() as u64 + WAIT_MARGIN_MS,
        "open" | "attach" | "close" => 30 * 60_000,
        _ => 10 * 60_000,
    }
}

/// Executes one request and renders its response.
pub fn execute(shared: &Shared, req: &Request) -> Response {
    let Some(name) = req.argv.first() else {
        let mut s = shared.lock();
        let r = cmd_help(&Args::default());
        return finish(&mut s, req, None, r, None);
    };
    let Some(spec) = cmdline::find(name) else {
        let mut s = shared.lock();
        let r = Err(Failure::new("usage", format!("unknown command {name:?}")).fix("ldb help (lists the commands)"));
        return finish(&mut s, req, None, r, None);
    };
    let args = match cmdline::parse(spec, &req.argv[1..]) {
        Ok(a) => a,
        Err(f) => {
            let mut s = shared.lock();
            return finish(&mut s, req, Some(spec), Err(f), None);
        }
    };
    // `experiment show` only reads results: it runs while another command does.
    let class = if spec.name == "experiment" && args.pos.first().map(String::as_str) == Some("show") { Class::Read } else { spec.class };
    match class {
        Class::Read => {
            let mut s = shared.lock();
            s.last_activity = Instant::now();
            let tg = if s.busy.is_none() { shared.target.try_lock().ok() } else { None };
            let t = tg.as_ref().and_then(|g| g.as_ref());
            let r = read_cmd(&mut s, t, spec, &args, req);
            drop(tg);
            finish(&mut s, req, Some(spec), r, None)
        }
        Class::Control => control(shared, req, spec, &args),
        Class::Special => match spec.name {
            "interrupt" => {
                let mut s = shared.lock();
                let r = cmd_interrupt(&mut s);
                finish(&mut s, req, Some(spec), r, None)
            }
            "wait" => cmd_wait(shared, req, spec, &args),
            "close" => cmd_close(shared, req, spec),
            "viz" => {
                // `ldb viz` is answered by the client; a daemon only sees it from an old client.
                let mut s = shared.lock();
                let r = Err(Failure::new("usage", "ldb viz runs in the client (it starts the viewer hub, not a debugger command)").fix("ldb viz (with an ldb that has it)"));
                finish(&mut s, req, Some(spec), r, None)
            }
            "batch" => {
                // Also the client's: it sends each command of the batch on its own.
                let mut s = shared.lock();
                let r = Err(Failure::new("usage", "ldb batch runs in the client (it sends each command to the daemon); a batch cannot contain a batch").fix("ldb batch <<'EOF' ... EOF (from a shell)"));
                finish(&mut s, req, Some(spec), r, None)
            }
            _ => unreachable!(),
        },
    }
}

/// Renders a result, journals it, and builds the response (session locked).
fn finish(s: &mut Session, req: &Request, spec: Option<&Spec>, r: CmdResult, event: Option<u32>) -> Response {
    crate::observe::sync(s);
    let st = s.status();
    let cuts = s.handles.cuts;
    let body = out::render(&r, &st, req.format, req.budget, &mut s.handles);
    let cut = s.handles.cuts != cuts;
    let (ok, digest) = match &r {
        Ok(d) => (true, d.head_text.lines().next().unwrap_or("").to_string()),
        Err(f) => (false, f.message.clone()),
    };
    let journal_it = !matches!(spec.map(|s| s.name), Some("journal") | Some("note") | Some("help"));
    if journal_it {
        let ev = event.or_else(|| s.current.as_ref().map(|c| c.id)).map(|e| format!("e{e}"));
        s.journal.command(req.client, &req.argv, ok, &digest, ev);
    }
    Response { exit: if ok { EXIT_OK } else { EXIT_ERROR }, body, cut }
}

fn busy_failure(b: &Busy) -> Failure {
    let mut m = format!("busy: `ldb {}` is running (for {:.1}s", b.cmd, b.since.elapsed().as_secs_f64());
    if let Some(d) = b.deadline {
        m.push_str(&format!(", deadline in {:.1}s", d.saturating_duration_since(Instant::now()).as_secs_f64()));
    }
    m.push_str("); read-only commands (bt, threads, regs, status, journal) still work");
    Failure::new("busy", m).fix(if b.runs { "ldb wait (for its result) or ldb interrupt (stop it now)" } else { "ldb wait" })
}

/// Runs a control command: marks the session busy, takes the target.
fn control(shared: &Shared, req: &Request, spec: &Spec, args: &Args) -> Response {
    let runs = matches!(spec.name, "run" | "continue" | "stepi" | "finish" | "until" | "experiment" | "call");
    let deadline = if runs {
        let def = if spec.name == "call" { crate::call::DEFAULT_DEADLINE } else { DEFAULT_DEADLINE };
        match args.deadline(def, MAX_DEADLINE) {
            Ok(d) => Some(d),
            Err(f) => {
                let mut s = shared.lock();
                return finish(&mut s, req, Some(spec), Err(f), None);
            }
        }
    } else {
        None
    };
    {
        let mut s = shared.lock();
        if let Some(b) = &s.busy {
            let f = busy_failure(b);
            return finish(&mut s, req, Some(spec), Err(f), None);
        }
        s.interrupt.store(false, Ordering::Relaxed);
        s.busy = Some(Busy {
            // One line (an experiment's text has several).
            cmd: req.argv.join(" ").replace('\n', "; "),
            client: req.client,
            since: Instant::now(),
            deadline: deadline.map(|d| Instant::now() + d),
            runs,
        });
        s.last_activity = Instant::now();
        crate::observe::on_busy(&s);
    }
    let mut tg = shared.lock_target();
    let dl = deadline.map(|d| Instant::now() + d);
    let r = match spec.name {
        "open" => cmd_open(shared, &mut tg, args, req),
        "attach" => cmd_attach(shared, &mut tg, args),
        "run" => cmd_run(shared, &mut tg, args, dl.unwrap()),
        "continue" => cmd_continue(shared, &mut tg, args, dl.unwrap()),
        "stepi" => cmd_stepi(shared, &mut tg, args, dl.unwrap()),
        "finish" => cmd_finish(shared, &mut tg, args, dl.unwrap()),
        "until" => cmd_until(shared, &mut tg, args, dl.unwrap()),
        "kill" => cmd_kill(shared, &mut tg),
        "detach" => cmd_detach(shared, &mut tg),
        "break" | "tbreak" => cmd_break(shared, &mut tg, args, spec.name == "tbreak"),
        "delete" => cmd_delete(shared, &mut tg, args),
        "experiment" => crate::experiment::cmd_experiment(shared, &mut tg, args, dl.unwrap(), req),
        "watch" => crate::watch::cmd_watch(shared, &mut tg, args),
        "call" => crate::call::cmd_call(shared, &mut tg, args, dl.unwrap()),
        "set" => crate::call::cmd_set(shared, &mut tg, args),
        _ => Err(Failure::new("internal", format!("no handler for {}", spec.name))),
    };
    drop(tg);
    let mut s = shared.lock();
    s.busy = None;
    s.last_activity = Instant::now();
    if let Ok(d) = &r {
        if d.kind == "stop" {
            if let Some(c) = &s.current {
                s.last_report = Some((c.id, d.clone()));
            }
        }
    }
    let resp = finish(&mut s, req, Some(spec), r, None);
    drop(s);
    shared.cv.notify_all();
    resp
}

fn read_cmd(s: &mut Session, t: Option<&Target>, spec: &Spec, a: &Args, req: &Request) -> CmdResult {
    match spec.name {
        "status" => cmd_status(s),
        "bt" => cmd_bt(s, t, a),
        "frame" => cmd_frame(s, t, a),
        "regs" => cmd_regs(s, t, a),
        "mem" => cmd_mem(s, t, a),
        "threads" => cmd_threads(s, t),
        "info" => cmd_info(s, t, a),
        "disas" => cmd_disas(s, t, a),
        "breaks" => cmd_breaks(s),
        "modules" => cmd_modules(s),
        "output" => cmd_output(s, a),
        "find" => crate::find::cmd_find(s, t, a, req.budget),
        "args" | "locals" | "print" => {
            let fmt = match cmdline::format_suffix(req.argv.first().map(|x| x.as_str()).unwrap_or("")) {
                Some(f) => crate::pexpr::PrintFormat::parse(f)?,
                None => Default::default(),
            };
            cmd_vars(s, t, spec.name, a, req.budget, fmt)
        }
        "more" => cmd_more(s, t, a, req.budget),
        "experiment" => crate::experiment::cmd_show(s, a),
        "note" => cmd_note(s, a),
        "journal" => cmd_journal(s, a),
        "help" => cmd_help(a),
        _ => {
            let _ = req;
            Err(Failure::new("internal", format!("no handler for {}", spec.name)))
        }
    }
}

// ---------------------------------------------------------------------------
// Session commands

fn resolve_program(p: &str, req: &Request) -> Result<PathBuf, Failure> {
    let cand: Vec<PathBuf> = if p.contains('/') {
        vec![Path::new(&req.cwd).join(p)]
    } else {
        let path = req.env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone()).unwrap_or_default();
        let mut v = vec![Path::new(&req.cwd).join(p)];
        v.extend(path.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(p)));
        v
    };
    for c in &cand {
        if c.is_file() {
            return std::fs::canonicalize(c).map_err(|e| Failure::new("io", format!("{}: {e}", c.display())));
        }
    }
    Err(Failure::new("not-found", format!("no such program: {p} (looked in {} and PATH)", req.cwd)).fix("ldb open <path-to-binary>"))
}

fn module_line(m: &Module) -> String {
    let e = &m.elf;
    let kind = match e.e_type {
        2 => "executable",
        3 if e.sec_addr(".interp").is_some() => "PIE executable",
        3 => "shared object",
        _ => "ELF file",
    };
    format!("{kind}, {}; {}", m.debug_summary(), m.index_summary())
}

fn cmd_open(shared: &Shared, tg: &mut Option<Target>, a: &Args, req: &Request) -> CmdResult {
    {
        let s = shared.lock();
        if let (Some(p), Some(_)) = (&s.proc, tg.as_ref()) {
            return Err(Failure::new("busy", format!("a process is running (pid {}); open would abandon it", p.pid)).fix("ldb kill (then ldb open ...)"));
        }
    }
    let path = resolve_program(&a.pos[0], req)?;
    let cached = shared.lock().modules.cache.get(&path).cloned().filter(|m| m.fresh());
    let m = match cached {
        Some(m) => m,
        None => Arc::new(Module::load(&path).map_err(|e| Failure::new("symbols", e))?),
    };
    let cwd = match a.get("cwd") {
        Some(c) => Path::new(&req.cwd).join(c),
        None => PathBuf::from(&req.cwd),
    };
    let stdin = a.get("stdin").map(|f| Path::new(&req.cwd).join(f));
    let mut s = shared.lock();
    s.modules.cache.insert(path.clone(), m.clone());
    s.modules.main = Some(m.clone());
    let dropped: Vec<String> = s.watches.drain(..).map(|w| format!("w{}", w.id)).collect();
    s.program = Some(Program { path: path.clone(), args: a.rest.clone(), env: req.env.clone(), cwd, stdin });
    // Breakpoints from before: resolve again in the new program.
    let mut bps = std::mem::take(&mut s.bps);
    for b in &mut bps {
        b.locs.retain(|l| l.module.is_none());
        exec::resolve_in(b, m.clone(), path.clone());
    }
    s.bps = bps;
    exec::place(&mut s);
    let mut d = Doc::new(
        "open",
        format!("opened {} ({}); not started", path.display(), module_line(&m)),
        Json::obj()
            .with("program", path.display().to_string())
            .with("args", a.rest.clone())
            .with("pie", m.elf.is_pie())
            .with("dwarf", m.elf.has_dwarf())
            .with("units", m.index.stats.units)
            .with("skeleton_units", m.index.stats.skeleton_units)
            .with("split_units_resolved", m.index.stats.split.resolved())
            .with("split_units_missing", m.index.stats.split.failed())
            .with("index_cache", m.index.cache.status.as_str())
            .with("functions_and_types", m.index.stats.entities)
            .with("elf_symbols", m.index.stats.elf_symbols)
            .with("index_ms", m.load_ms as u64)
            .with("index_threads", m.index.stats.threads),
    );
    if !a.rest.is_empty() {
        d.note(format!("args: {}", a.rest.join(" ")));
    }
    if !m.elf.inflated.is_empty() {
        d.note(format!("inflated compressed sections: {}", m.elf.inflated.join(" ")));
    }
    for w in m.elf.warnings.iter().chain(m.index.stats.first_errors.iter()).take(4) {
        d.note(format!("warning: {w}"));
    }
    crate::modules::split_notes(&m, &mut d);
    if !m.elf.has_dwarf() {
        d.note("warning: no DWARF: functions come from the ELF symbol table; no file:line".to_string());
    }
    if !dropped.is_empty() {
        d.note(format!("note: watchpoints {} were deleted (their addresses belong to the previous program)", dropped.join(" ")));
    }
    d.note("next: ldb run [--deadline S] (to a crash or breakpoint) | ldb break <function|file:line> | ldb help (quick reference)".to_string());
    Ok(d)
}

fn cmd_attach(shared: &Shared, tg: &mut Option<Target>, a: &Args) -> CmdResult {
    let pid: i32 = a.pos[0].parse().map_err(|_| Failure::new("usage", format!("attach takes a process id, not {:?}", a.pos[0])))?;
    let mut s = shared.lock();
    if s.proc.is_some() && tg.is_some() {
        return Err(Failure::new("busy", "a process is already being debugged").fix("ldb detach or ldb kill"));
    }
    let mut t = exec::attach(&mut s, pid)?;
    exec::sync_process(&mut s, &mut t);
    exec::record_stop(&mut s, Some(&mut t), StopKind::Attached, None);
    let d = exec::stop_report(&mut s, Some(&t), Vec::new(), None);
    *tg = Some(t);
    Ok(d)
}

/// Common end of a run command: record the stop, release a dead target, report.
fn end_run(shared: &Shared, tg: &mut Option<Target>, r: Result<RunEnd, Failure>, out_from: u64) -> CmdResult {
    let mut s = shared.lock();
    let end = match r {
        Ok(e) => e,
        Err(f) => {
            // The target may be unusable; if the process is gone, record it.
            if let Some(t) = tg.as_ref() {
                if let Ok(ldb_target::ProcState::Exited(_) | ldb_target::ProcState::Killed(_)) = t.state() {
                    exec::process_gone(&mut s);
                    *tg = None;
                }
            }
            return Err(f);
        }
    };
    let exited = end.kind.is_exit();
    exec::record_stop(&mut s, tg.as_mut(), end.kind, end.tid);
    if exited {
        *tg = None;
    }
    Ok(exec::stop_report(&mut s, tg.as_ref(), end.notes, Some(out_from)))
}

fn cmd_run(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let mut s = shared.lock();
    s.need_program()?;
    if s.proc.is_some() && tg.is_some() {
        if !a.has("restart") {
            let at = s.current.as_ref().map(|c| format!(" (stopped at e{})", c.id)).unwrap_or_default();
            return Err(Failure::new("already-running", format!("the program is already running{at}")).fix("ldb continue, or ldb run --restart to start over"));
        }
        if let Some(t) = tg.take() {
            let _ = t.kill();
        }
        exec::process_gone(&mut s);
    }
    let mut t = exec::launch(&mut s)?;
    exec::sync_process(&mut s, &mut t);
    let out_from = s.output_len();
    s.output_mark = out_from;
    drop(s);
    let r = exec::run_loop(shared, &mut t, &Goal::Continue, deadline);
    *tg = Some(t);
    end_run(shared, tg, r, out_from)
}

fn live<'a>(s: &Session, tg: &'a mut Option<Target>) -> Result<&'a mut Target, Failure> {
    match tg.as_mut() {
        Some(t) if s.proc.is_some() => Ok(t),
        _ => Err(s.no_process()),
    }
}

fn cmd_continue(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let mut s = shared.lock();
    let t = live(&s, tg)?;
    if let Some(sig) = a.get("signal") {
        let n = if sig == "none" || sig == "0" { 0 } else { parse_signal(sig).ok_or_else(|| Failure::new("usage", format!("unknown signal {sig:?}")))? };
        if let Some(tid) = s.current.as_ref().and_then(|c| c.tid) {
            t.set_pending_signal(tid, n).map_err(exec::target_failure)?;
        }
    }
    let out_from = s.output_len();
    s.output_mark = out_from;
    drop(s);
    let r = exec::run_loop(shared, t, &Goal::Continue, deadline);
    end_run(shared, tg, r, out_from)
}

fn cmd_stepi(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let s = shared.lock();
    let n = match a.pos.first() {
        Some(x) => cmdline::parse_u64(x).filter(|n| *n >= 1).ok_or_else(|| Failure::new("usage", format!("stepi takes a positive count, not {x:?}")))?,
        None => 1,
    };
    let tid = s.pick_thread(a.get("thread"))?;
    let flag = s.interrupt.clone();
    let out_from = s.output_len();
    let t = live(&s, tg)?;
    drop(s);
    let r = exec::stepi(shared, t, tid, n, deadline, &flag);
    let d = end_run(shared, tg, r, out_from)?;
    // Show the instruction now at the pc.
    let mut d = d;
    let mut s = shared.lock();
    if let (Some(t), Ok(tid)) = (tg.as_ref(), s.pick_thread(None)) {
        if let Some(pc) = s.current.as_ref().and_then(|c| c.regs(tid)).map(|r| r.rip) {
            if let Some(line) = disas_lines(&mut s, Some(t), pc, 1, pc).into_iter().next() {
                d.note(format!("next instruction: {}", line.text.trim_start_matches("=> ")));
            }
        }
    }
    Ok(d)
}

/// The physical frame for display frame `n` of `tid`, and its caller.
fn frame_and_caller(s: &mut Session, t: Option<&Target>, tid: ldb_target::Tid, n: usize) -> Result<(crate::frames::DisplayFrame, Option<crate::frames::PhysFrame>), Failure> {
    let bt = s.bt(t, tid, (n + 8).max(64))?;
    let f = bt.frames.get(n).cloned().ok_or_else(|| Failure::new("not-found", format!("no frame f{n}: {} has {} frames", s.threads.name(tid), bt.frames.len())).fix("ldb bt"))?;
    let caller = bt.phys.get(f.phys + 1).copied();
    Ok((f, caller))
}

fn cmd_finish(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let mut s = shared.lock();
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, None)?,
        None => (s.pick_thread(None)?, 0),
    };
    let t = live(&s, tg)?;
    let (f, caller) = frame_and_caller(&mut s, Some(t), tid, n)?;
    let caller = caller.ok_or_else(|| Failure::new("not-found", format!("f{n} has no caller to return to (outermost frame)")))?;
    let ret = caller.pc();
    let sp = caller.regs.sp().ok_or_else(|| Failure::new("target", "the caller's stack pointer is unknown"))?;
    let mut notes = Vec::new();
    if f.inlined {
        notes.push(format!("f{n} {} is an inlined call; ran to the return of the real frame containing it", f.func_text));
    }
    let from = f.func_text.clone();
    let out_from = s.output_len();
    drop(s);
    let r = exec::run_loop(shared, t, &Goal::Finish { tid, ret, sp, from }, deadline).map(|mut e| {
        e.notes.extend(notes);
        e
    });
    end_run(shared, tg, r, out_from)
}

/// Runtime addresses of a location spec in the loaded modules.
fn locate(s: &mut Session, t: Option<&Target>, loc: &str) -> Result<Vec<u64>, Failure> {
    let spec = parse_location(s, t, loc)?;
    if let BpSpec::Addr(a) = spec {
        return Ok(vec![a]);
    }
    let mut b = UserBp { id: 0, spec, text: loc.into(), temporary: true, hits: 0, locs: Vec::new(), line_used: None, error: None };
    for l in s.modules.loaded.clone() {
        exec::resolve_in(&mut b, l.module.clone(), l.path.clone());
    }
    let mut out = Vec::new();
    for l in &b.locs {
        if let Some(m) = s.modules.loaded.iter().find(|m| Some(&m.path) == l.module.as_ref()) {
            out.push(l.link.wrapping_add(m.bias));
        }
    }
    if out.is_empty() {
        return Err(Failure::new("not-found", format!("no code for {loc} in the loaded modules")).fix("ldb info <name> | ldb modules"));
    }
    Ok(out)
}

fn cmd_until(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let mut s = shared.lock();
    let tid = s.pick_thread(None)?;
    let t = live(&s, tg)?;
    let targets = locate(&mut s, Some(t), &a.pos[0])?;
    let (_, caller) = frame_and_caller(&mut s, Some(t), tid, 0)?;
    let ret = caller.and_then(|c| Some((c.pc(), c.regs.sp()?)));
    let out_from = s.output_len();
    drop(s);
    let r = exec::run_loop(shared, t, &Goal::Until { tid, targets, ret }, deadline);
    end_run(shared, tg, r, out_from)
}

fn cmd_kill(shared: &Shared, tg: &mut Option<Target>) -> CmdResult {
    let mut s = shared.lock();
    let pid = s.proc.as_ref().map(|p| p.pid);
    let Some(t) = tg.take().filter(|_| pid.is_some()) else { return Err(s.no_process()) };
    let r = t.kill();
    exec::record_stop(&mut s, None, StopKind::Killed { sig: 9 }, None);
    exec::process_gone(&mut s);
    let mut d = Doc::new("kill", format!("killed pid {}; breakpoints are kept for the next run", pid.unwrap_or(0)), Json::obj().with("pid", pid.unwrap_or(0)));
    if let Err(e) = r {
        d.note(format!("warning: {e}"));
    }
    for n in std::mem::take(&mut s.pending_notes) {
        d.note(format!("note: {n}"));
    }
    Ok(d)
}

fn cmd_detach(shared: &Shared, tg: &mut Option<Target>) -> CmdResult {
    let mut s = shared.lock();
    let Some(p) = s.proc.clone() else { return Err(s.no_process()) };
    if p.launched {
        return Err(Failure::new("usage", "the process was started by the debugger and cannot run on without it").fix("ldb kill"));
    }
    let t = tg.take().ok_or_else(|| s.no_process())?;
    t.detach().map_err(exec::target_failure)?;
    exec::process_gone(&mut s);
    s.current = None;
    Ok(Doc::new("detach", format!("detached from pid {}; it keeps running", p.pid), Json::obj().with("pid", p.pid)))
}

// ---------------------------------------------------------------------------
// Breakpoints

pub(crate) fn parse_location(s: &mut Session, t: Option<&Target>, loc: &str) -> Result<BpSpec, Failure> {
    if let Some(e) = loc.strip_prefix('*') {
        return Ok(BpSpec::Addr(s.eval_addr(t, e, None)?));
    }
    if let Some((file, line)) = loc.rsplit_once(':') {
        if !file.ends_with(':') && !file.is_empty() {
            if let Ok(n) = line.parse::<u64>() {
                return Ok(BpSpec::Line(file.to_string(), n));
            }
        }
    }
    if loc.starts_with("0x") {
        return Err(Failure::new("usage", format!("{loc} looks like an address")).fix(format!("ldb break *{loc}")));
    }
    Ok(BpSpec::Func(loc.to_string()))
}

fn loc_json(l: &BpLoc) -> Json {
    Json::obj()
        .with("addr", Json::from(l.addr.map(addr)))
        .with("where", l.desc.as_str())
        .with("inserted", l.target_id.is_some())
        .with_opt("inlined", l.inlined.then_some(true))
        .with_opt("module", l.module.as_ref().map(|m| crate::index::basename(m)))
}

fn loc_text(l: &BpLoc) -> String {
    let a = match l.addr {
        Some(a) => format!("{a:#x}"),
        None => format!("link {:#x} (placed at run)", l.link),
    };
    format!("{a} {}{}", l.desc, if l.inlined { " [inlined copy]" } else { "" })
}

fn bp_text(b: &UserBp) -> String {
    let mut t = format!("b{} {}", b.id, b.text);
    if b.temporary {
        t.push_str(" [temp]");
    }
    if let Some(u) = b.line_used {
        if let BpSpec::Line(_, l) = b.spec {
            if u != l {
                t.push_str(&format!(" (line {l} has no code; using {u})"));
            }
        }
    }
    match b.locs.len() {
        0 => t.push_str(" pending: no location yet (resolved when a library that has it loads)"),
        1 => t.push_str(&format!(" at {}", loc_text(&b.locs[0]))),
        n => t.push_str(&format!(" at {n} locations")),
    }
    t.push_str(&format!(" hits {}", b.hits));
    if let Some(e) = &b.error {
        t.push_str(&format!(" ERROR {e}"));
    }
    t
}

pub(crate) fn bp_json(b: &UserBp) -> Json {
    Json::obj()
        .with("id", format!("b{}", b.id))
        .with("spec", b.text.as_str())
        .with("temporary", b.temporary)
        .with("hits", b.hits)
        .with("pending", b.locs.is_empty())
        .with_opt("line_used", b.line_used)
        .with("locations", b.locs.iter().map(loc_json).collect::<Vec<_>>())
        .with_opt("error", b.error.clone())
}

fn cmd_break(shared: &Shared, tg: &mut Option<Target>, a: &Args, tbreak: bool) -> CmdResult {
    let mut s = shared.lock();
    if s.program.is_none() && s.proc.is_none() {
        return Err(Failure::new("no-program", "no program is loaded").fix("ldb open <binary>"));
    }
    let text = a.pos[0].clone();
    let spec = parse_location(&mut s, tg.as_ref(), &text)?;
    s.next_bp += 1;
    let mut b = UserBp { id: s.next_bp, spec: spec.clone(), text: text.clone(), temporary: tbreak || a.has("temp"), hits: 0, locs: Vec::new(), line_used: None, error: None };
    if let BpSpec::Addr(x) = spec {
        // Before a PIE program runs, its addresses are link-time addresses: keep the
        // location relative to the program so it moves with the load address.
        let rel = match (&s.proc, &s.modules.main) {
            (None, Some(m)) if m.elf.is_pie() => {
                let (lo, hi) = m.elf.load_range();
                (x >= lo && x < hi).then(|| m.elf.path.clone())
            }
            _ => None,
        };
        b.locs.push(BpLoc { module: rel, link: x, addr: None, target_id: None, inlined: false, desc: String::new() });
    } else if s.proc.is_some() {
        for l in s.modules.loaded.clone() {
            exec::resolve_in(&mut b, l.module.clone(), l.path.clone());
        }
    } else if let Some(m) = s.modules.main.clone() {
        let p = m.elf.path.clone();
        exec::resolve_in(&mut b, m, p);
    }
    exec::prune_inlined(&mut b, None);
    let id = b.id;
    s.bps.push(b);
    exec::place(&mut s);
    if s.proc.is_some() {
        if let Some(t) = tg.as_mut() {
            exec::insert_all(&mut s, t);
        }
    }
    let b = s.bps.iter().find(|b| b.id == id).cloned().unwrap();
    let mut d = Doc::new("break", bp_text(&b), bp_json(&b)).key("locations");
    if b.locs.len() > 1 {
        for (i, l) in b.locs.iter().enumerate() {
            d.push(format!("b{id}.{} {}", i + 1, loc_text(l)), loc_json(l));
        }
    }
    if b.locs.is_empty() && s.proc.is_some() {
        if let BpSpec::Func(name) = &b.spec {
            d.note(format!("note: no function {name:?} in the loaded modules; if that is a typo: ldb delete b{id}"));
        }
    }
    Ok(d)
}

fn cmd_delete(shared: &Shared, tg: &mut Option<Target>, a: &Args) -> CmdResult {
    let mut s = shared.lock();
    let mut watches: Vec<u32> = Vec::new();
    let ids: Vec<u32> = if a.pos.iter().any(|p| p == "all") {
        watches = s.watches.iter().map(|w| w.id).collect();
        s.bps.iter().map(|b| b.id).collect()
    } else {
        let mut v = Vec::new();
        for p in &a.pos {
            if let Some(w) = p.strip_prefix('w').and_then(|x| x.parse::<u32>().ok()) {
                watches.push(w);
                continue;
            }
            v.push(p.trim_start_matches('b').parse::<u32>().map_err(|_| Failure::new("usage", format!("not a breakpoint or watchpoint id: {p:?} (use b1, w1, ... or all)")))?);
        }
        v
    };
    let mut gone = Vec::new();
    for id in &watches {
        let alive = s.proc.is_some();
        crate::watch::delete(&mut s, if alive { tg.as_mut() } else { None }, *id)?;
        gone.push(format!("w{id}"));
    }
    for id in &ids {
        let Some(i) = s.bps.iter().position(|b| b.id == *id) else {
            return Err(Failure::new("not-found", format!("no breakpoint b{id}")).fix("ldb breaks"));
        };
        let b = s.bps.remove(i);
        exec::remove_bp(&b, tg.as_mut());
        gone.push(format!("b{id}"));
    }
    Ok(Doc::new("delete", format!("deleted {}", if gone.is_empty() { "nothing".to_string() } else { gone.join(" ") }), Json::obj().with("deleted", gone)))
}

fn cmd_breaks(s: &mut Session) -> CmdResult {
    let mut head = format!("{} breakpoint{}", s.bps.len(), if s.bps.len() == 1 { "" } else { "s" });
    if !s.watches.is_empty() {
        head.push_str(&format!(", {} watchpoint{}", s.watches.len(), if s.watches.len() == 1 { "" } else { "s" }));
    }
    let mut d = Doc::new("breaks", head, Json::obj().with("count", s.bps.len()).with("watchpoints", s.watches.len())).key("breakpoints");
    for b in &s.bps {
        d.push(bp_text(b), bp_json(b));
        if b.locs.len() > 1 {
            for (i, l) in b.locs.iter().enumerate() {
                d.push(format!("  b{}.{} {}", b.id, i + 1, loc_text(l)), Json::obj().with("location_of", format!("b{}", b.id)).with("loc", loc_json(l)));
            }
        }
    }
    for w in &s.watches {
        d.push(crate::watch::watch_text(w), crate::watch::watch_json(w));
    }
    Ok(d)
}

// ---------------------------------------------------------------------------
// Special commands

fn cmd_interrupt(s: &mut Session) -> CmdResult {
    match &s.busy {
        Some(b) if b.runs => {
            s.interrupt.store(true, Ordering::Relaxed);
            Ok(Doc::new(
                "interrupt",
                format!("interrupt sent to `ldb {}` (running for {:.1}s); it returns with every thread stopped", b.cmd, b.since.elapsed().as_secs_f64()),
                Json::obj().with("interrupted", b.cmd.as_str()),
            ))
        }
        Some(b) => Err(Failure::new("usage", format!("`ldb {}` is not a run and cannot be interrupted", b.cmd)).fix("ldb wait")),
        None => Err(Failure::new("usage", "nothing is running").fix("ldb status")),
    }
}

fn cmd_wait(shared: &Shared, req: &Request, spec: &Spec, a: &Args) -> Response {
    let d = a.deadline(DEFAULT_DEADLINE, MAX_DEADLINE);
    let mut s = shared.lock();
    let d = match d {
        Ok(d) => d,
        Err(f) => return finish(&mut s, req, Some(spec), Err(f), None),
    };
    let end = Instant::now() + d;
    let waited = s.busy.is_some();
    while s.busy.is_some() {
        let now = Instant::now();
        if now >= end {
            break;
        }
        s = shared.cv.wait_timeout(s, end - now).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
    }
    let r = if let Some(b) = &s.busy {
        Err(Failure::new("timeout", format!("`ldb {}` is still running after the wait ({:.1}s so far)", b.cmd, b.since.elapsed().as_secs_f64())).fix("ldb wait --deadline S, or ldb interrupt"))
    } else {
        match (&s.last_report, &s.current) {
            (Some((e, doc)), Some(c)) if *e == c.id => {
                let mut doc = doc.clone();
                if !waited {
                    doc.notes.insert(0, "note: nothing was running; this is the report of the current stop".into());
                }
                Ok(doc)
            }
            _ => {
                let t = shared.target.try_lock().ok();
                let tr = t.as_ref().and_then(|g| g.as_ref());
                let doc = exec::stop_report(&mut s, tr, Vec::new(), None);
                drop(t);
                Ok(doc)
            }
        }
    };
    finish(&mut s, req, Some(spec), r, None)
}

fn cmd_close(shared: &Shared, req: &Request, spec: &Spec) -> Response {
    {
        let s = shared.lock();
        if s.busy.as_ref().is_some_and(|b| b.runs) {
            s.interrupt.store(true, Ordering::Relaxed);
        }
    }
    let mut tg = shared.lock_target();
    let mut s = shared.lock();
    let what = match (tg.take(), &s.proc) {
        (Some(t), Some(p)) if p.launched => {
            let pid = p.pid;
            let _ = t.kill();
            format!("killed pid {pid}")
        }
        (Some(t), Some(p)) => {
            let pid = p.pid;
            let _ = t.detach();
            format!("detached from pid {pid}")
        }
        _ => "no process".to_string(),
    };
    exec::process_gone(&mut s);
    s.closing = true;
    let r = Ok(Doc::new("close", format!("session {} closed ({what}); the daemon exits", s.paths.name), Json::obj().with("closed", s.paths.name.as_str())));
    let resp = finish(&mut s, req, Some(spec), r, None);
    drop(s);
    drop(tg);
    shared.cv.notify_all();
    resp
}

// ---------------------------------------------------------------------------
// Read commands

fn cmd_status(s: &mut Session) -> CmdResult {
    let mut j = Json::obj();
    let head = match &s.current {
        Some(_) if s.proc.is_some() || s.current.as_ref().is_some_and(|c| c.kind.is_exit()) => exec::stop_headline(s),
        _ => s.status().text,
    };
    let mut d = Doc::new("status", head, Json::obj());
    if let Some(p) = &s.program {
        d.push(format!("program {}", p.path.display()), Json::obj().with("program", p.path.display().to_string()));
        if !p.args.is_empty() {
            d.push(format!("args {}", p.args.join(" ")), Json::obj().with("args", p.args.clone()));
        }
        j.set("program", p.path.display().to_string());
    }
    if let Some(m) = &s.modules.main {
        d.push(format!("symbols {}", module_line(m)), Json::obj().with("symbols", module_line(m)));
    }
    if let Some(p) = &s.proc {
        d.push(
            format!("process pid {} ({})", p.pid, if p.launched { "launched" } else { "attached" }),
            Json::obj().with("pid", p.pid).with("launched", p.launched),
        );
    }
    if let Some(b) = &s.busy {
        d.push(format!("busy `ldb {}` for {:.1}s", b.cmd, b.since.elapsed().as_secs_f64()), Json::obj().with("busy", b.cmd.as_str()));
    }
    d.push(
        format!("breakpoints {} ({} pending)", s.bps.len(), s.bps.iter().filter(|b| b.locs.is_empty()).count()),
        Json::obj().with("breakpoints", s.bps.len()),
    );
    if !s.watches.is_empty() {
        d.push(format!("watchpoints {}", s.watches.iter().map(|w| format!("w{} {}", w.id, w.expr)).collect::<Vec<_>>().join(", ")), Json::obj().with("watchpoints", s.watches.len()));
    }
    if s.proc.is_some() && !s.modified.is_empty() {
        let list: Vec<String> = s.modified.iter().map(|m| m.1.clone()).collect();
        let shown: Vec<String> = list.iter().rev().take(8).rev().cloned().collect();
        let more = if list.len() > shown.len() { format!(" (and {} earlier)", list.len() - shown.len()) } else { String::new() };
        d.push(
            format!("MODIFIED this process was changed by ldb set/call{more}: {}", shown.join("; ")),
            Json::obj().with("modified", list),
        );
    }
    d.push(format!("modules {} loaded", s.modules.loaded.len()), Json::obj().with("modules", s.modules.loaded.len()));
    d.push(format!("session {} in {}", s.paths.name, s.paths.dir.display()), Json::obj().with("session", s.paths.name.as_str()).with("dir", s.paths.dir.display().to_string()));
    d.push(format!("journal {} ({} entries)", s.paths.journal.display(), s.journal.seq), Json::obj().with("journal", s.paths.journal.display().to_string()));
    d.push(format!("output {} ({} bytes)", s.paths.output.display(), s.output_len()), Json::obj().with("output", s.paths.output.display().to_string()));
    d.head = j;
    Ok(d)
}

fn snapshot_note(s: &Session, t: Option<&Target>) -> Option<String> {
    match (&s.busy, t) {
        (Some(b), None) => {
            let e = s.current.as_ref().map(|c| c.id).unwrap_or(0);
            Some(format!("note: the target is running (`ldb {}`); this is the state captured at e{e}", b.cmd))
        }
        _ => None,
    }
}

fn cmd_bt(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let tid = s.pick_thread(a.get("thread"))?;
    let max = a.num("max")?.map(|m| m.clamp(1, 1_000_000) as usize).unwrap_or(DEFAULT_MAX_FRAMES);
    let bt = match s.bt(t, tid, max) {
        Ok(b) => b,
        Err(f) if t.is_none() => {
            // While running: whatever was captured at the stop.
            match s.current.as_ref().and_then(|c| c.bts.get(&tid).cloned()) {
                Some(b) => b,
                None => return Err(f),
            }
        }
        Err(f) => return Err(f),
    };
    let full = a.has("full");
    let e = s.current.as_ref().map(|c| c.id).unwrap_or(0);
    let name = s.threads.name(tid);
    let nphys = bt.phys.len();
    let ninl = bt.frames.iter().filter(|f| f.inlined).count();
    let ids = format!("e{e}.{}fN", s.frame_prefix(tid));
    let mut head = format!("bt {name} at e{e}: {} frames", bt.frames.len());
    if ninl > 0 {
        head.push_str(&format!(" ({nphys} physical, {ninl} inlined)"));
    }
    let shown = exec::shown_frames(&bt);
    if !full && shown < bt.frames.len() {
        head.push_str(&format!(", {} below main hidden (--full shows them)", bt.frames.len() - shown));
    }
    head.push_str(&format!("; ids {ids}"));
    let args = if a.has("no-args") { Default::default() } else { exec::frame_args(s, t, tid, &bt, full, 256) };
    let items = exec::frame_items(s, tid, &bt, full, usize::MAX, &args);
    let mut d = Doc::new(
        "bt",
        head,
        Json::obj()
            .with("thread", name.as_str())
            .with("event", format!("e{e}"))
            .with("frames", bt.frames.len())
            .with("physical", nphys)
            .with("inlined", ninl)
            .with("end", bt.end.as_str())
            .with("limited", bt.limited)
            .with("hidden_below_main", if full { 0 } else { bt.frames.len() - shown }),
    )
    .key("frames");
    d.items = items;
    if bt.limited {
        d.note(format!("note: {}", bt.end));
    } else if !bt.end.starts_with("outermost") && !bt.end.starts_with("return address is 0") {
        d.note(format!("note: unwinding stopped: {}", bt.end));
    }
    if bt.frames.iter().any(|f| f.strategy.is_heuristic()) {
        d.note("note: frames marked [... heuristic] were found without unwind information and may be wrong".to_string());
    }
    if t.is_none() && !a.has("no-args") {
        d.note("note: arguments are shown only while the process is stopped".to_string());
    }
    if let Some(n) = snapshot_note(s, t) {
        d.note(n);
    }
    Ok(d)
}

fn source_lines(path: &str, line: u64, ctx: u64) -> Option<Vec<(u64, String)>> {
    let text = std::fs::read_to_string(path).ok()?;
    let lo = line.saturating_sub(ctx).max(1);
    let hi = line + ctx;
    Some(
        text.lines()
            .enumerate()
            .map(|(i, l)| (i as u64 + 1, l))
            .filter(|(n, _)| *n >= lo && *n <= hi)
            .map(|(n, l)| (n, crate::journal::clip(l, 160)))
            .collect(),
    )
}

fn cmd_frame(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let spec = a.pos.first().map(|x| x.as_str()).unwrap_or("f0");
    let (tid, n) = s.parse_frame(spec, a.get("thread"))?;
    let (f, caller) = frame_and_caller(s, t, tid, n)?;
    let id = s.frame_id(tid, n);
    let mut d = Doc::new(
        "frame",
        format!("frame {id}: {:#x} {}{} ({})", f.pc, f.func_text, if f.inlined { " [inlined]" } else { "" }, f.location()),
        f.json(&id, true),
    )
    .key("lines");
    let sym = s.symbolize(if n == 0 || f.inlined && f.phys == 0 { f.pc } else { f.pc.wrapping_sub(1) });
    if let Some(m) = &sym.module_path {
        let bias = s.modules.find(f.pc).map(|l| l.bias).unwrap_or(0);
        d.push(format!("module {m} (load bias {bias:#x}, link address {:#x})", f.pc.wrapping_sub(bias)), Json::obj().with("module", m.as_str()).with("bias", addr(bias)));
    }
    if let Some(p) = &f.path {
        d.push(format!("source {p}:{}", f.line.unwrap_or(0)), Json::obj().with("source", p.as_str()).with_opt("line", f.line));
    }
    d.push(
        format!(
            "unwind {} cfa {} sp {}",
            f.strategy_name(),
            f.cfa.map(|c| format!("{c:#x}")).unwrap_or("?".into()),
            f.sp.map(|c| format!("{c:#x}")).unwrap_or("?".into())
        ),
        Json::obj().with("unwind", f.strategy_name()).with("cfa", Json::from(f.cfa.map(addr))).with("sp", Json::from(f.sp.map(addr))),
    );
    if let Some(c) = caller {
        d.push(format!("returns to {:#x}", c.pc()), Json::obj().with("return_address", addr(c.pc())));
    }
    if sym.chain.len() > 1 {
        let chain: Vec<String> = sym.chain.iter().map(|c| format!("{}{}", c.name, c.call.as_ref().map(|l| format!(" (called at {}:{})", l.file, l.line)).unwrap_or_default())).collect();
        d.push(format!("inline chain {}", chain.join(" < ")), Json::obj().with("inline_chain", chain));
    }
    if let (Some(p), Some(l)) = (&f.path, f.line) {
        match source_lines(p, l, 3) {
            Some(lines) => {
                for (k, text) in lines {
                    d.push(format!("{}{k:5} | {text}", if k == l { ">" } else { " " }), Json::obj().with("line", k).with("text", text.as_str()).with("current", k == l));
                }
            }
            None => d.note(format!("note: source file {p} is not readable here")),
        }
    }
    if let Some(t) = t {
        if let Ok((_, vars)) = crate::vars::frame_vars(s, t, tid, n, crate::vars::Which::All, 200) {
            for v in vars.iter().take(24) {
                let mut it = var_item(s, v);
                it.text = format!("var {}", it.text);
                d.items.push(it);
            }
            let all: Vec<&str> = d.items.iter().map(|i| i.text.as_str()).collect();
            if all.iter().any(|t| t.contains("#v")) {
                d.note(elision_note(&all.join("\n")));
            }
        }
    }
    if let Some(n) = snapshot_note(s, t) {
        d.note(n);
    }
    Ok(d)
}

fn eflags_text(v: u64) -> String {
    let bits = [(0, "CF"), (2, "PF"), (4, "AF"), (6, "ZF"), (7, "SF"), (8, "TF"), (9, "IF"), (10, "DF"), (11, "OF")];
    let f: Vec<&str> = bits.iter().filter(|(b, _)| v >> b & 1 == 1).map(|(_, n)| *n).collect();
    format!("[{}]", f.join(" "))
}

fn cmd_regs(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, a.get("thread"))?,
        None => (s.pick_thread(a.get("thread"))?, 0),
    };
    let id = s.frame_id(tid, n);
    let mut d = Doc::new("regs", String::new(), Json::obj()).key("registers");
    let mut row: Vec<String> = Vec::new();
    let mut jrow = Json::obj();
    let flush = |d: &mut Doc, row: &mut Vec<String>, jrow: &mut Json| {
        if !row.is_empty() {
            d.push(row.join("  "), std::mem::replace(jrow, Json::obj()));
            row.clear();
        }
    };
    if n == 0 {
        let r = s.need_stop()?.regs(tid).ok_or_else(|| Failure::new("target", "registers unavailable"))?;
        d.head_text = format!("regs {id} ({} at {:#x} {}): all registers known", s.threads.name(tid), r.rip, s.describe_stop_pc(r.rip));
        let names = ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip", "eflags", "fs_base", "gs_base", "orig_rax"];
        for (i, nm) in names.iter().enumerate() {
            let v = reg_value(&r, nm).unwrap_or(0);
            let txt = if *nm == "eflags" { format!("{nm} {v:#x} {}", eflags_text(v)) } else { format!("{nm} {v:#x}") };
            row.push(txt);
            jrow.set(nm, addr(v));
            if row.len() == 4 || i + 1 == names.len() {
                flush(&mut d, &mut row, &mut jrow);
            }
        }
        d.push(
            format!("cs {:#x}  ss {:#x}  ds {:#x}  es {:#x}  fs {:#x}  gs {:#x}", r.cs, r.ss, r.ds, r.es, r.fs, r.gs),
            Json::obj().with("cs", addr(r.cs)).with("ss", addr(r.ss)).with("ds", addr(r.ds)).with("es", addr(r.es)).with("fs", addr(r.fs)).with("gs", addr(r.gs)),
        );
    } else {
        let bt = s.bt(t, tid, n + 2)?;
        let f = bt.frames.get(n).cloned().ok_or_else(|| Failure::new("not-found", format!("no frame f{n}")).fix("ldb bt"))?;
        let p = bt.phys[f.phys];
        let known = (0..17u64).filter(|r| p.regs.is_known(*r)).count();
        d.head_text = format!(
            "regs {id} ({} {}): {known} of 17 recovered by the unwinder ({}); ? = unknown in this frame (not saved by the callee)",
            f.func_text,
            f.location(),
            f.strategy_name()
        );
        let order = [0u64, 3, 2, 1, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        for (i, r) in order.iter().enumerate() {
            let nm = REG_NAMES[*r as usize];
            match p.regs.get(*r) {
                Some(v) => {
                    row.push(format!("{nm} {v:#x}"));
                    jrow.set(nm, addr(v));
                }
                None => {
                    row.push(format!("{nm} ?"));
                    jrow.set(nm, Json::Null);
                }
            }
            if row.len() == 4 || i + 1 == order.len() {
                flush(&mut d, &mut row, &mut jrow);
            }
        }
        if let Some(c) = p.cfa {
            d.push(format!("cfa {c:#x}"), Json::obj().with("cfa", addr(c)));
        }
    }
    d.head = Json::obj().with("frame", id.as_str()).with("thread", s.threads.name(tid));
    if let Some(n) = snapshot_note(s, t) {
        d.note(n);
    }
    Ok(d)
}

fn cmd_mem(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let start = s.eval_addr(t, &a.pos[0], a.get("thread"))?;
    let len = match a.pos.get(1) {
        Some(x) => s.eval_addr(t, x, a.get("thread"))?,
        None => 64,
    };
    if len == 0 || len > 1 << 20 {
        return Err(Failure::new("usage", format!("length {len} out of range (1 to 1 MiB)")));
    }
    let t = t.ok_or_else(|| {
        if s.busy.is_some() {
            Failure::new("busy", "the target is running; memory cannot be read until it stops").fix("ldb wait or ldb interrupt")
        } else {
            s.no_process()
        }
    })?;
    s.need_stop()?;
    let m = t.read_memory(start, len as usize).map_err(exec::target_failure)?;
    let bad = |x: u64| m.unreadable.iter().any(|(lo, hi)| x >= *lo && x < *hi);
    let mut d = Doc::new(
        "mem",
        format!(
            "mem {start:#x} {len} bytes ({}){}",
            s.describe(start),
            if m.unreadable.is_empty() { String::new() } else { format!("; unreadable: {}", m.unreadable.iter().map(|(a, b)| format!("{a:#x}-{b:#x}")).collect::<Vec<_>>().join(" ")) }
        ),
        Json::obj().with("addr", addr(start)).with("len", len).with("unreadable", m.unreadable.iter().map(|(a, b)| Json::Arr(vec![addr(*a), addr(*b)])).collect::<Vec<_>>()),
    )
    .key("lines");
    let mut off = 0usize;
    while off < m.data.len() {
        let n = 16.min(m.data.len() - off);
        let a0 = start + off as u64;
        let mut hex = String::new();
        let mut asc = String::new();
        let mut jhex = String::new();
        for i in 0..16 {
            if i < n {
                let x = a0 + i as u64;
                if bad(x) {
                    hex.push_str("?? ");
                    asc.push('?');
                    jhex.push_str("??");
                } else {
                    let b = m.data[off + i];
                    hex.push_str(&format!("{b:02x} "));
                    jhex.push_str(&format!("{b:02x}"));
                    asc.push(if (0x20..0x7f).contains(&b) { b as char } else { '.' });
                }
            } else {
                hex.push_str("   ");
            }
            if i == 7 {
                hex.push(' ');
            }
        }
        d.push(format!("{a0:#x}: {hex} {asc}"), Json::obj().with("addr", addr(a0)).with("hex", jhex).with("ascii", asc.as_str()));
        off += n;
    }
    Ok(d)
}

fn cmd_threads(s: &mut Session, t: Option<&Target>) -> CmdResult {
    let stop = s.need_stop()?.clone();
    let mut d = Doc::new(
        "threads",
        format!("{} thread{} at e{} (* = the thread that stopped)", stop.threads.len(), if stop.threads.len() == 1 { "" } else { "s" }, stop.id),
        Json::obj().with("event", format!("e{}", stop.id)).with("count", stop.threads.len()),
    )
    .key("threads");
    for th in &stop.threads {
        let name = s.threads.name(th.tid);
        let pc = th.regs.map(|r| r.rip).unwrap_or(0);
        let mut desc = s.describe_stop_pc(pc);
        if let Ok(bt) = s.bt(t, th.tid, 64) {
            if let Some(f) = bt.frames.iter().find(|f| f.line.is_some()).filter(|f| f.idx > 0) {
                desc.push_str(&format!(" < ... < f{} {} ({})", f.idx, f.func_text, f.location()));
            }
        }
        let star = if Some(th.tid) == stop.tid { "*" } else { "" };
        d.push(
            format!("{name}{star} tid {} \"{}\" {pc:#x} {desc}", th.tid, th.name),
            Json::obj().with("id", name.as_str()).with("tid", th.tid).with("name", th.name.as_str()).with("pc", addr(pc)).with("where", desc.as_str()).with("event_thread", Some(th.tid) == stop.tid),
        );
    }
    if let Some(n) = snapshot_note(s, t) {
        d.note(n);
    }
    Ok(d)
}

fn cmd_info(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let q = &a.pos[0];
    let is_expr = q.starts_with('$') || q.starts_with("0x") || q.starts_with('*') || q.chars().all(|c| c.is_ascii_digit()) || q.contains('+');
    if !is_expr {
        let found = s.lookup_function(q);
        if found.len() > 1 || (found.len() == 1 && s.proc.is_none()) {
            let mut d = Doc::new("info", format!("{q}: {} function location{}", found.len(), if found.len() == 1 { "" } else { "s" }), Json::obj().with("query", q.as_str()).with("matches", found.len())).key("matches");
            for (x, name, inlined) in &found {
                let sym = s.symbolize(*x);
                let line = sym.line.as_ref().map(|l| format!(" ({}:{})", l.file, l.line)).unwrap_or_default();
                let outer = sym.chain.last().map(|c| c.name.clone()).or(sym.func.clone()).unwrap_or_default();
                let what = if *inlined { format!(" [inlined copy in {outer}]") } else { String::new() };
                d.push(
                    format!("{x:#x} {name}{what}{line}"),
                    Json::obj().with("addr", addr(*x)).with("name", name.as_str()).with("inlined", *inlined).with_opt("in", inlined.then(|| outer.clone())).with_opt("file", sym.line.as_ref().map(|l| l.file.clone())).with_opt("line", sym.line.as_ref().map(|l| l.line)),
                );
            }
            if s.proc.is_none() && s.modules.main.as_ref().is_some_and(|m| m.elf.is_pie()) {
                d.note("note: PIE program not started: these are link-time addresses".to_string());
            }
            return Ok(d);
        }
    }
    let x = s.eval_addr(t, q, a.get("thread"))?;
    let sym = s.symbolize(x);
    let mut d = Doc::new("info", format!("{x:#x}: {}", s.describe(x)), Json::obj().with("addr", addr(x))).key("facts");
    match (&sym.module_path, sym.link_addr) {
        (Some(m), Some(l)) => d.push(format!("module {m} link address {l:#x}"), Json::obj().with("module", m.as_str()).with("link_addr", addr(l))),
        _ => d.push("module none (not in a loaded file mapping)", Json::obj().with("module", Json::Null)),
    }
    if let Some(f) = &sym.func {
        let off = x.wrapping_sub(sym.func_low.unwrap_or(x));
        let what = if sym.data { "data symbol" } else { "function" };
        // A GOT slot (`malloc@got`, `errno@gottpoff`; crate::plt) is named from its
        // relocation.
        let slot = |suffix: &str| f.strip_suffix(suffix).filter(|_| sym.data && !sym.from_dwarf);
        let (text, source) = match (slot("@got"), slot("@gottpoff")) {
            (Some(g), _) => (format!("GOT slot {f}+{off:#x} (holds the address of {g}, from its relocation)"), "relocation"),
            (_, Some(g)) => (format!("GOT slot {f}+{off:#x} (holds the offset of TLS {g} from the thread pointer, from its relocation)"), "relocation"),
            _ => (format!("{what} {f}+{off:#x} (from {})", if sym.from_dwarf { "DWARF" } else { "the ELF symbol table" }), if sym.from_dwarf { "dwarf" } else { "elf" }),
        };
        d.push(text, Json::obj().with(if sym.data { "data" } else { "function" }, f.as_str()).with("offset", off).with("source", source));
    }
    if let Some(l) = &sym.line {
        d.push(format!("line {}:{} column {} ({})", l.file, l.line, l.column, l.path), Json::obj().with("file", l.file.as_str()).with("line", l.line).with("column", l.column).with("path", l.path.as_str()));
    }
    if sym.chain.len() > 1 {
        for (i, c) in sym.chain.iter().enumerate() {
            let call = c.call.as_ref().map(|l| format!(", called at {}:{}", l.file, l.line)).unwrap_or_default();
            d.push(
                format!("inline[{i}] {}{}{call}", c.name, if c.inlined { " (inlined)" } else { " (the function)" }),
                Json::obj().with("level", i).with("name", c.name.as_str()).with("inlined", c.inlined).with_opt("call_file", c.call.as_ref().map(|l| l.file.clone())).with_opt("call_line", c.call.as_ref().map(|l| l.line)),
            );
        }
    }
    let bps = s.bps_at(x);
    if !bps.is_empty() {
        d.push(format!("breakpoints {}", bps.iter().map(|b| format!("b{b}")).collect::<Vec<_>>().join(" ")), Json::obj().with("breakpoints", bps.iter().map(|b| format!("b{b}")).collect::<Vec<_>>()));
    }
    Ok(d)
}

/// Up to `n` bytes of code at `a`: from the process (breakpoint bytes hidden), else from
/// the file of the module (or of the program before it runs).
fn code_bytes(s: &Session, t: Option<&Target>, a: u64, n: usize) -> Vec<u8> {
    let live = match t {
        Some(t) if s.proc.is_some() => t.read_memory(a, n).ok().map(|m| {
            let end = m.unreadable.first().map(|(lo, _)| lo.saturating_sub(a) as usize).unwrap_or(m.data.len()).min(m.data.len());
            m.data[..end].to_vec()
        }),
        _ => None,
    };
    live.or_else(|| {
        let (m, bias) = match s.modules.find(a) {
            Some(l) => (l.module.clone(), l.bias),
            None => (s.modules.main.clone()?, 0),
        };
        m.elf.read_link(a.wrapping_sub(bias), n).map(|b| b.to_vec())
    })
    .unwrap_or_default()
}

/// Decodes `n` instructions from `start`, marking `pc`: `=> 0x401275 <walk+0x15> mov
/// eax,DWORD PTR [rax]` (Intel syntax; `<+0x17>` while the function stays the same).
fn disas_lines(s: &mut Session, t: Option<&Target>, start: u64, n: usize, pc: u64) -> Vec<out::Item> {
    let bytes = code_bytes(s, t, start, n * 15 + 16);
    let mut items = Vec::new();
    let mut off = 0usize;
    let mut last_fn: Option<String> = None;
    while items.len() < n && off < bytes.len() {
        let a = start + off as u64;
        let sym = s.symbolize(a);
        let (loc, full) = match (&sym.func, sym.func_low) {
            (Some(f), Some(lo)) => {
                let o = a.wrapping_sub(lo);
                let full = if o == 0 { f.clone() } else { format!("{f}+{o:#x}") };
                let short = if last_fn.as_deref() == Some(f.as_str()) { format!("<+{o:#x}>") } else { format!("<{full}>") };
                last_fn = Some(f.clone());
                (short, Some(full))
            }
            _ => {
                last_fn = None;
                (String::new(), None)
            }
        };
        let mark = if a == pc { "=> " } else { "   " };
        let bps = s.bps_at(a);
        let bp = if bps.is_empty() { String::new() } else { format!(" [{}]", bps.iter().map(|b| format!("b{b}")).collect::<Vec<_>>().join(",")) };
        let x = crate::inspect::insn_text(s, &bytes, off, a);
        let len = x.len.min(bytes.len() - off).max(1);
        let raw: Vec<String> = bytes[off..off + len].iter().map(|b| format!("{b:02x}")).collect();
        let text = match &x.text {
            Some(t) => t.clone(),
            None => format!("(bad) [{}]", raw.join(" ")),
        };
        let sep = if loc.is_empty() { "" } else { " " };
        items.push(out::Item::new(
            format!("{mark}{a:#x}{sep}{loc} {text}{bp}"),
            Json::obj()
                .with("addr", addr(a))
                .with("text", Json::from(x.text.clone()))
                .with("bytes", raw.join(""))
                .with("len", len)
                .with("flow", x.flow)
                .with_opt("target", x.target.map(addr))
                .with_opt("symbol", full.map(|f| format!("<{f}>")))
                .with("pc", a == pc),
        ));
        off += len;
    }
    items
}

pub(crate) fn flow_text(f: ldb_x86::Flow) -> (&'static str, Option<u64>) {
    use ldb_x86::Flow::*;
    match f {
        Sequential => ("seq", None),
        Jump(t) => ("jmp", Some(t)),
        CondJump(t) => ("jcc", Some(t)),
        Call(t) => ("call", Some(t)),
        Loop(t) => ("loop", Some(t)),
        XBegin(t) => ("xbegin", Some(t)),
        XAbort(_) => ("xabort", None),
        JumpAbs(t) => ("jmp", Some(t)),
        JumpIndirect(_) => ("jmp-indirect", None),
        CallIndirect(_) => ("call-indirect", None),
        JumpFar(_) => ("jmp-far", None),
        CallFar(_) => ("call-far", None),
        Ret(_) => ("ret", None),
        RetFar(_) => ("retf", None),
        Iret => ("iret", None),
        Syscall => ("syscall", None),
        Sysret => ("sysret", None),
        Sysenter => ("sysenter", None),
        Sysexit => ("sysexit", None),
        Int3 => ("int3", None),
        Int1 => ("int1", None),
        Int(_) => ("int", None),
        Ud => ("ud", None),
        Hlt => ("hlt", None),
    }
}

fn cmd_disas(s: &mut Session, t: Option<&Target>, a: &Args) -> CmdResult {
    let pc = s.pick_thread(a.get("thread")).ok().and_then(|tid| s.current.as_ref()?.regs(tid)).map(|r| r.rip);
    let n = match a.pos.get(1) {
        Some(x) => cmdline::parse_u64(x).filter(|n| (1..=2000).contains(n)).ok_or_else(|| Failure::new("usage", "count must be 1 to 2000"))? as usize,
        None => 16,
    };
    let mut inside = None;
    let start = match a.pos.first() {
        Some(e) => {
            // Decoding from inside an instruction shows garbage: start at the instruction
            // that holds the address.
            let at = s.eval_addr(t, e, a.get("thread"))?;
            let st = crate::inspect::insn_start(s, &mut |x, k| code_bytes(s, t, x, k), at);
            if st != at {
                inside = Some(at);
            }
            st
        }
        None => {
            // At the pc: a few instructions before it too (how the operands were computed).
            let pc = pc.ok_or_else(|| s.no_process())?;
            let before = crate::inspect::before_pc(s, &mut |x, k| code_bytes(s, t, x, k), pc);
            before.get(before.len().saturating_sub(DISAS_BEFORE.min(n - 1))).copied().unwrap_or(pc)
        }
    };
    let items = disas_lines(s, t, start, n, pc.unwrap_or(0));
    if items.is_empty() {
        return Err(Failure::new("target", format!("cannot read code at {start:#x}")).fix("ldb info <address> (is it mapped?)"));
    }
    let mut d = Doc::new(
        "disas",
        format!("disas {start:#x} ({}), {} instructions (Intel syntax)", s.describe(start), items.len()),
        Json::obj().with("addr", addr(start)).with("count", items.len()).with("mnemonics", true),
    )
    .key("instructions");
    d.items = items;
    if let Some(at) = inside {
        d.note(format!("note: {at:#x} is inside the instruction at {start:#x} (decoded from the function's start): shown from there"));
    }
    Ok(d)
}

/// Instructions `ldb disas` (no address) shows before the pc.
const DISAS_BEFORE: usize = 4;

fn cmd_modules(s: &mut Session) -> CmdResult {
    let mut d = Doc::new("modules", String::new(), Json::obj()).key("modules");
    if s.modules.loaded.is_empty() {
        d.head_text = "no process: only the program's own symbols are loaded".into();
        if let Some(m) = &s.modules.main {
            d.push(format!("{} {}", m.elf.path.display(), module_line(m)), Json::obj().with("path", m.elf.path.display().to_string()).with("symbols", m.debug_summary()));
        }
        return Ok(d);
    }
    d.head_text = format!("{} modules loaded", s.modules.loaded.len());
    for l in &s.modules.loaded {
        d.push(
            format!("{} {:#x}-{:#x} bias {:#x}: {} ({} ms)", l.name(), l.lo, l.hi, l.bias, l.module.debug_summary(), l.module.load_ms),
            Json::obj()
                .with("name", l.name())
                .with("path", l.path.display().to_string())
                .with("lo", addr(l.lo))
                .with("hi", addr(l.hi))
                .with("bias", addr(l.bias))
                .with("symbols", l.module.debug_summary())
                .with("index_ms", l.module.load_ms as u64),
        );
    }
    Ok(d)
}

fn cmd_output(s: &mut Session, a: &Args) -> CmdResult {
    let all = a.has("all");
    let raw = a.has("raw");
    let tail = a.num("tail")?.map(|n| n.clamp(1, 1_000_000) as usize);
    let from = if all { 0 } else { s.output_run };
    let path = s.paths.output.display().to_string();
    if raw {
        // The program's own text, unclipped and without any line of ldb's: for `> file`.
        let (_, text) = s.output_text(from);
        let mut lines: Vec<&str> = text.lines().collect();
        if !all && lines.first().is_some_and(|l| l.starts_with("--- ldb: ")) {
            lines.remove(0);
        }
        let k = tail.unwrap_or(usize::MAX).min(lines.len());
        let mut d = Doc::new("output", String::new(), Json::obj().with("lines", lines.len()).with("file", path)).key("lines");
        d.raw = true;
        for l in &lines[lines.len() - k..] {
            d.push(l.to_string(), Json::Str(l.to_string()));
        }
        return Ok(d);
    }
    let (total, lines) = s.output_since(from, tail.unwrap_or(1_000_000), usize::MAX);
    let which = if all { "every run" } else { "the last run" };
    let shown = if lines.len() < total { format!(", last {} below", lines.len()) } else { String::new() };
    let mut d = Doc::new("output", format!("program output of {which}: {total} lines{shown} ({path})"), Json::obj().with("lines", total).with("file", path.as_str())).key("lines");
    // The last lines fit the budget, except a sanitizer report: its first lines say what
    // happened (`output_since` starts there).
    d.keep_tail = !lines.first().is_some_and(|l| sanitizer_line(l));
    for l in lines {
        d.push(format!("| {l}"), Json::Str(l));
    }
    let mut hints = Vec::new();
    if !all && from > 0 {
        hints.push("earlier runs: ldb output --all");
    }
    if total > 40 {
        hints.push("the program's text alone, whole (no `| `): ldb output --raw > FILE");
    }
    if !hints.is_empty() {
        d.note(format!("note: {}", hints.join("; ")));
    }
    Ok(d)
}

/// A `No symbol "x"` failure of `print` in frame `n`: when another frame of the thread has
/// a variable of that name, the fix names that frame (nearest callers first).
fn other_frame_hint(s: &mut Session, t: &Target, tid: ldb_target::Tid, n: usize, text: &str, fmt: crate::pexpr::PrintFormat, f: Failure) -> Failure {
    let Some(name) = f.message.strip_prefix("No symbol \"").and_then(|m| m.split('"').next()).map(str::to_string) else { return f };
    let Ok(bt) = s.bt(Some(t), tid, 64) else { return f };
    let order = (n + 1..bt.frames.len()).chain((0..n).rev());
    for k in order {
        let Ok(fs) = crate::vars::frame_scope(s, tid, k) else { continue };
        let Some(view) = fs.ux.view(&fs.module.index, &fs.module.elf) else { continue };
        if fs.vars.iter().any(|v| view.name(v.name).is_some_and(|x| x == name)) {
            let fmt_s = format!("{}{}{}", if fmt.is_default() { "" } else { "/" }, if fmt.hex { "x" } else { "" }, if fmt.raw { "r" } else { "" });
            let fid = s.frame_id(tid, k);
            return f.fix(format!("ldb print{fmt_s} '{}' --frame {fid} ({name} is a variable of {} in {fid})", text.trim(), bt.frames[k].func_text));
        }
    }
    f
}

fn var_item(s: &mut Session, v: &crate::vars::VarOut) -> out::Item {
    let k = if v.kind == "param" || v.kind == "local" { String::new() } else { format!(" [{}]", v.kind) };
    let value = crate::vars::register_handles(&mut s.vhandles, &v.value, v.ctx.as_ref());
    out::Item::new(
        format!("{} = {value}{k}", v.name),
        Json::obj()
            .with("name", v.name.as_str())
            .with("kind", v.kind)
            .with("value", value.as_str())
            .with("location", v.location.as_str())
            .with("truncated", v.truncated),
    )
}

/// Bytes for one value under the response budget: what is left after the header and
/// status lines (the same rule as `out::render`).
fn value_bytes(budget: usize) -> usize {
    // At least room for a few elements and the `...cut#<handle>` marker.
    out::bytes_for(budget).saturating_sub(300).clamp(128, 1 << 20)
}

/// The note after values with elided parts: the command for each part (`vars::elision_note`).
fn elision_note(text: &str) -> String {
    crate::vars::elision_note(text)
}

fn cmd_vars(s: &mut Session, t: Option<&Target>, which: &str, a: &Args, budget: usize, fmt: crate::pexpr::PrintFormat) -> CmdResult {
    let Some(t) = t.filter(|_| s.proc.is_some()) else {
        if s.busy.is_none() {
            return Err(s.no_process());
        }
        return Err(Failure::new("busy", "the target is running; variables are read from the stopped process").fix("ldb wait or ldb interrupt"));
    };
    if which == "print" {
        if let Some(h) = a.get("from") {
            return value_more(s, t, h, budget);
        }
        if a.pos.is_empty() {
            return Err(cmdline::usage_failure(cmdline::find("print").unwrap(), "print needs an expression or --from vN".into()));
        }
    }
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, a.get("thread"))?,
        None => (s.pick_thread(a.get("thread"))?, 0),
    };
    let bt = s.bt(Some(t), tid, n + 2)?;
    let f = bt.frames.get(n).cloned().ok_or_else(|| Failure::new("not-found", format!("no frame f{n}: {} has {} frames", s.threads.name(tid), bt.frames.len())).fix("ldb bt"))?;
    let id = s.frame_id(tid, n);
    let w = match which {
        "args" => crate::vars::Which::Args,
        "locals" => crate::vars::Which::Locals,
        _ => crate::vars::Which::All,
    };
    if which == "print" {
        let text = a.pos.join(" ");
        let vb = value_bytes(budget);
        if crate::pexpr::plain_name(&text) && fmt.is_default() {
            // A name: exactly as before expressions (the frame's variables, innermost scope
            // first, then a global), with where the variable lives.
            let found = crate::vars::frame_vars(s, t, tid, n, w, vb).ok().and_then(|(_, vs)| vs.into_iter().find(|v| v.name == text));
            if let Some(v) = found.or_else(|| crate::vars::print_global(s, t, &text, vb)) {
                let value = crate::vars::register_handles(&mut s.vhandles, &v.value, v.ctx.as_ref());
                let mut d = Doc::new("print", format!("{} = {value}", v.name), Json::obj()).key("facts");
                d.head = Json::obj().with("frame", id.as_str()).with("name", v.name.as_str()).with("kind", v.kind).with("value", value.as_str()).with("location", v.location.as_str()).with("truncated", v.truncated);
                d.push(format!("location {}", v.location), Json::obj().with("location", v.location.as_str()));
                if value.contains("#v") {
                    d.note(elision_note(&value));
                }
                return Ok(d);
            }
        }
        // An expression (or a name that is not a variable: an enumerator, a function, a
        // member of `this`).
        let _ = &f;
        let p = crate::pexpr::print(s, t, tid, n, &id, &text, fmt, vb).map_err(|f| other_frame_hint(s, t, tid, n, &text, fmt, f))?;
        let mut d = Doc::new("print", format!("{text} = {}", p.value), Json::obj()).key("facts");
        d.head = Json::obj()
            .with("frame", id.as_str())
            .with("name", text.as_str())
            .with("kind", "expression")
            .with("value", p.value.as_str())
            .with("location", Json::from(p.location.clone()))
            .with("truncated", p.truncated);
        if let Some(l) = &p.location {
            d.push(format!("location {l}"), Json::obj().with("location", l.as_str()));
        }
        for x in p.notes {
            d.note(x);
        }
        if p.value.contains("#v") {
            d.note(elision_note(&p.value));
        }
        return Ok(d);
    }
    // Each variable gets a share of the budget (at least 160 bytes, at most 1000); the
    // list itself is cut by the renderer like any other.
    let (fname, vars) = crate::vars::frame_vars(s, t, tid, n, w, 1000)?;
    let what = if which == "args" { "arguments" } else { "locals" };
    let per = (out::bytes_for(budget) / vars.len().max(1)).clamp(160, 1000);
    let vars = if per < 1000 { crate::vars::frame_vars(s, t, tid, n, w, per)?.1 } else { vars };
    let mut d = Doc::new(
        which,
        format!("{what} of {id} {fname} ({}): {}", f.location(), vars.len()),
        Json::obj().with("frame", id.as_str()).with("function", fname.as_str()).with("count", vars.len()),
    )
    .key("variables");
    for v in &vars {
        let it = var_item(s, v);
        d.items.push(it);
    }
    if vars.iter().any(|v| v.value.contains("optimized out") || v.value.starts_with("<register")) {
        d.note("note: <optimized out>/<register ... not recovered> values are not recoverable at this pc".to_string());
    }
    let all: Vec<&str> = d.items.iter().map(|i| i.text.as_str()).collect();
    if all.iter().any(|t| t.contains("#v")) {
        d.note(elision_note(&all.join("\n")));
    }
    Ok(d)
}

/// The part of a value a handle `vN` names (`ldb more vN`, `ldb print --from vN`).
fn value_more(s: &mut Session, t: &Target, h: &str, budget: usize) -> CmdResult {
    let (text, cut) = crate::vars::resume(s, t, h, value_bytes(budget))?;
    let mut d = Doc::new("print", format!("{h} = {text}"), Json::obj().with("handle", h).with("value", text.as_str()).with("truncated", cut)).key("facts");
    if text.contains("#v") {
        d.note(elision_note(&text));
    }
    Ok(d)
}

fn cmd_more(s: &mut Session, t: Option<&Target>, a: &Args, budget: usize) -> CmdResult {
    let h = &a.pos[0];
    if h.starts_with('v') {
        let t = t.ok_or_else(|| {
            if s.busy.is_some() {
                Failure::new("busy", "the target is running; values are read from the stopped process").fix("ldb wait or ldb interrupt")
            } else {
                s.no_process()
            }
        })?;
        return value_more(s, t, h, budget);
    }
    match s.handles.get(h) {
        Some(e) => Ok(out::continuation(h, &e.clone())),
        None if s.handles.was_issued(h) => Err(Failure::new("not-found", format!("handle {h} has expired (only the last {} are kept)", out::MAX_HANDLES)).fix("run the original command again")),
        None => Err(Failure::new("not-found", format!("no handle {h}; handles are printed as `ldb more hN` when output is cut"))),
    }
}

fn cmd_note(s: &mut Session, a: &Args) -> CmdResult {
    let text = a.pos.join(" ");
    let seq = s.journal.note(&text);
    crate::observe::on_note(s, seq, &text);
    Ok(Doc::new("note", format!("noted as journal entry #{seq}"), Json::obj().with("seq", seq)))
}

fn cmd_journal(s: &mut Session, a: &Args) -> CmdResult {
    let path = if a.has("prev") { s.paths.journal_prev.clone() } else { s.paths.journal.clone() };
    let entries = crate::journal::read(&path);
    let notes = entries.iter().filter(|e| e.get("note").is_some()).count();
    let mut d = Doc::new(
        "journal",
        format!("journal {}: {} entries ({notes} notes), oldest first", path.display(), entries.len()),
        Json::obj().with("file", path.display().to_string()).with("entries", entries.len()).with("notes", notes),
    )
    .key("entries");
    d.keep_tail = true;
    for e in entries {
        d.push(crate::journal::entry_text(&e), e);
    }
    Ok(d)
}

pub use crate::help::{cmd_help, QUICK_REFERENCE};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elision_notes_name_each_handle() {
        let n = crate::vars::elision_note("{a = 1, ...+4#v1} {...#v2} \"abc\"...#v3 x...cut#v4");
        assert_eq!(n, "elided: ldb more v1 (4 more) | ldb more v2 (a deeper level) | ldb more v3 (the rest) | ldb more v4 (cut by the budget)");
        let many: String = (1..=6).map(|i| format!("{{...#v{i}}}")).collect();
        assert!(crate::vars::elision_note(&many).ends_with("| ... (6 parts in all, each #vN: ldb more vN)"));
    }
}
