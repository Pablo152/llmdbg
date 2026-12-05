//! Run control: launching and attaching, breakpoints in the target, the run loop (internal
//! breakpoints handled without a round trip), stop snapshots and stop reports.

use crate::frames::find_repeats;
use crate::json::{addr, Json};
use crate::modules::Loaded;
use crate::out::{Doc, Failure};
use crate::session::*;
use ldb_target::{EventOptions, LaunchOptions, StopEvent, Target, Tid};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn target_failure(e: ldb_target::Error) -> Failure {
    match e {
        ldb_target::Error::ProcessGone => Failure::new("no-process", "the process is gone").fix("ldb run"),
        e => Failure::new("target", format!("{e}")),
    }
}

// ---------------------------------------------------------------------------
// Starting

/// Starts the loaded program, stopped at its first instruction (the dynamic loader's).
pub fn launch(s: &mut Session) -> Result<Target, Failure> {
    let p = s.need_program()?.clone();
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&s.paths.output)
        .map_err(|e| Failure::new("io", format!("cannot open {}: {e}", s.paths.output.display())))?;
    let err = out.try_clone().map_err(|e| Failure::new("io", format!("{e}")))?;
    s.output_run = s.output_len();
    {
        use std::io::Write;
        let _ = writeln!(&out, "--- ldb: {} started at {} ---", crate::index::basename(&p.path), crate::journal::clock(crate::journal::now_secs()));
    }
    let mut o = LaunchOptions::new(&p.path);
    o.args = p.args.iter().map(Into::into).collect();
    let mut env = p.env.clone();
    let asan = |m: &crate::modules::Module| {
        let has = |sec: &[u8]| sec.windows(11).any(|w| w == b"__asan_init");
        has(m.elf.sec(".dynstr")) || has(m.elf.sec(".strtab"))
    };
    if s.modules.main.as_ref().is_some_and(|m| asan(m)) {
        // AddressSanitizer: make a report end in abort() (a stop with a backtrace) rather
        // than _exit(1), and leak checking off (it cannot run under ptrace).
        let mut v = env.iter().find(|(k, _)| k == "ASAN_OPTIONS").map(|(_, v)| v.clone()).unwrap_or_default();
        for (k, d) in [("abort_on_error", "1"), ("detect_leaks", "0")] {
            if !v.split(':').any(|x| x.starts_with(&format!("{k}="))) {
                if !v.is_empty() {
                    v.push(':');
                }
                v.push_str(&format!("{k}={d}"));
            }
        }
        env.retain(|(k, _)| k != "ASAN_OPTIONS");
        env.push(("ASAN_OPTIONS".into(), v));
    }
    o.env = Some(env.into_iter().map(|(k, v)| (k.into(), v.into())).collect());
    o.cwd = Some(p.cwd.clone());
    o.stdin = match &p.stdin {
        Some(f) => ldb_target::Stdio::Fd(
            std::fs::File::open(f).map_err(|e| Failure::new("io", format!("cannot open stdin file {}: {e}", f.display())))?.into(),
        ),
        None => ldb_target::Stdio::Null,
    };
    // stdout and stderr on a pseudo-terminal (line-buffered by libc), copied to the log;
    // straight into the log file if no pty can be had.
    if let Some(p) = s.pump.take() {
        p.stop();
    }
    match ldb_sys::open_pty() {
        Ok((master, slave)) => {
            let slave2 = slave.try_clone().map_err(|e| Failure::new("io", format!("{e}")))?;
            o.stdout = ldb_target::Stdio::Fd(slave);
            o.stderr = ldb_target::Stdio::Fd(slave2);
            drop((out, err));
            s.pump = crate::pump::Pump::start(master, &s.paths.output).ok();
        }
        Err(_) => {
            o.stdout = ldb_target::Stdio::Fd(out.into());
            o.stderr = ldb_target::Stdio::Fd(err.into());
        }
    }
    o.events = EventOptions { thread_events: false, fork_events: false, exec_events: true };
    let mut t = Target::launch(o).map_err(|e| match e {
        ldb_target::Error::Spawn(errno) => {
            Failure::new("target", format!("cannot start {}: {errno}", p.path.display())).fix("check the path with `ldb open <binary>`")
        }
        e => target_failure(e),
    })?;
    new_process(s, &t, true);
    crate::watch::rearm(s, &mut t);
    Ok(t)
}

pub fn attach(s: &mut Session, pid: i32) -> Result<Target, Failure> {
    let t = Target::attach_with(pid, EventOptions { thread_events: false, fork_events: false, exec_events: true }).map_err(|e| {
        Failure::new("target", format!("cannot attach to pid {pid}: {e}")).fix("check the pid and that it is yours (ptrace permission)")
    })?;
    let exe = t.exe_path().unwrap_or_default();
    if s.program.as_ref().is_none_or(|p| p.path != exe) {
        match s.modules.get_or_load(&exe) {
            Ok(m) => s.modules.main = Some(m),
            Err(_) => s.modules.main = None,
        }
        s.program = Some(Program { path: exe, args: Vec::new(), env: Vec::new(), cwd: PathBuf::from("/"), stdin: None });
    }
    new_process(s, &t, false);
    Ok(t)
}

fn new_process(s: &mut Session, t: &Target, launched: bool) {
    let exe = t.exe_path().unwrap_or_default();
    s.proc = Some(ProcInfo { pid: t.pid(), launched, exe });
    s.interrupt = t.interrupt_flag();
    s.modified.clear();
    s.threads.forget_tids();
    // The main thread (its tid is the pid) gets the next id first, then the others in tid
    // order, whatever command started the process: an experiment's first probe hit in a
    // worker must not number the workers before it.
    s.threads.id(t.pid());
    let mut tids = t.tids().unwrap_or_default();
    tids.sort_unstable();
    for tid in tids {
        s.threads.id(tid);
    }
    s.modules.clear_process();
    s.solib_bp = None;
    for b in &mut s.bps {
        for l in &mut b.locs {
            l.target_id = None;
            l.addr = None;
        }
    }
    crate::observe::on_run_start(s, launched);
}

/// The process is gone: forget its state (breakpoints stay, unplaced).
pub fn process_gone(s: &mut Session) {
    let gone = s.proc.take();
    s.solib_bp = None;
    s.modules.clear_process();
    for b in &mut s.bps {
        for l in &mut b.locs {
            l.target_id = None;
            l.addr = None;
        }
    }
    place_without_process(s);
    crate::watch::process_gone(s);
    crate::observe::on_process_gone(s, gone.as_ref());
}

// ---------------------------------------------------------------------------
// Modules and breakpoints

/// Re-reads the module list; resolves breakpoints in new modules, inserts what can be
/// inserted, and (re)sets the library-load breakpoint. Returns the new modules' names.
pub fn sync_process(s: &mut Session, t: &mut Target) -> Vec<String> {
    let maps = t.memory_map().unwrap_or_default();
    let added: Vec<Loaded> = {
        let tr: &Target = t;
        let mut rd = |a: u64, n: usize| tr.read_memory(a, n).ok().filter(|m| m.is_complete()).map(|m| m.data);
        s.modules.refresh(&maps, &mut rd)
    };
    if s.modules.main.is_none() {
        if let Some(p) = &s.proc {
            if let Ok(m) = s.modules.get_or_load(&p.exe.clone()) {
                s.modules.main = Some(m);
            }
        }
    }
    for l in &added {
        let mut bps = std::mem::take(&mut s.bps);
        for b in &mut bps {
            resolve_in(b, l.module.clone(), l.path.clone());
        }
        s.bps = bps;
    }
    if !added.is_empty() {
        let mut bps = std::mem::take(&mut s.bps);
        for b in &mut bps {
            prune_inlined(b, Some(&mut *t));
        }
        s.bps = bps;
    }
    place(s);
    insert_all(s, t);
    if s.solib_bp.is_none() {
        set_solib_bp(s, t);
    }
    crate::observe::sync(s);
    added.iter().map(|l| l.name()).collect()
}

fn set_solib_bp(s: &mut Session, t: &mut Target) {
    let interp = s.modules.main.as_ref().and_then(|m| {
        let ph = m.elf.phdrs.iter().find(|p| p.p_type == 3)?;
        let b = m.elf.data().get(ph.p_offset as usize..(ph.p_offset + ph.p_filesz) as usize)?;
        let p = String::from_utf8_lossy(b).trim_end_matches('\0').to_string();
        std::fs::canonicalize(p).ok()
    });
    let ld = s.modules.loaded.iter().find(|l| {
        Some(&l.path) == interp.as_ref() || l.name().starts_with("ld-linux") || l.name().starts_with("ld.so")
    });
    let Some(ld) = ld else { return };
    let Some(m) = ld.module.index.lookup_function(&ld.module.elf, "_dl_debug_state").into_iter().next() else { return };
    let a = m.addr.wrapping_add(ld.bias);
    if let Ok(id) = t.insert_breakpoint(a) {
        s.solib_bp = Some((a, id));
    }
}

/// Adds the locations of `b` found in `module` (loaded from `path`).
pub fn resolve_in(b: &mut UserBp, module: Arc<crate::modules::Module>, path: PathBuf) {
    // The dynamic loader inlines its own helpers named like libc functions (`free`,
    // `malloc`): never a location for a breakpoint by name.
    let loader = crate::index::basename(&path).starts_with("ld-linux") || crate::index::basename(&path).starts_with("ld.so");
    let found: Vec<(u64, bool)> = match &b.spec {
        BpSpec::Func(name) => module
            .index
            .lookup_function(&module.elf, name)
            .into_iter()
            .filter(|m| !(loader && m.inlined))
            .map(|m| if m.inlined || !m.from_dwarf { (m.addr, m.inlined) } else { (module.index.after_prologue(&module.elf, m.addr), false) })
            .collect(),
        BpSpec::Line(file, line) => {
            let (used, v) = module.index.lines_for(&module.elf, file, *line);
            if !v.is_empty() {
                b.line_used = Some(used);
            }
            v.into_iter().map(|a| (a, false)).collect()
        }
        BpSpec::Addr(_) => Vec::new(),
    };
    for (link, inlined) in found {
        if b.locs.iter().any(|l| l.module.as_ref() == Some(&path) && l.link == link) {
            continue;
        }
        b.locs.push(BpLoc { module: Some(path.clone()), link, addr: None, target_id: None, inlined, desc: String::new() });
    }
}

/// When a name has a real (out-of-line) function in some module, inlined copies in
/// modules without one are a different function of the same name (a library's private
/// inline helper): drop them, removing what was inserted.
pub fn prune_inlined(b: &mut UserBp, mut t: Option<&mut Target>) {
    if !matches!(b.spec, BpSpec::Func(_)) || !b.locs.iter().any(|l| !l.inlined) {
        return;
    }
    let real: Vec<Option<PathBuf>> = b.locs.iter().filter(|l| !l.inlined).map(|l| l.module.clone()).collect();
    b.locs.retain(|l| {
        let keep = !l.inlined || real.contains(&l.module);
        if !keep {
            if let (Some(id), Some(t)) = (l.target_id, t.as_deref_mut()) {
                let _ = t.remove_breakpoint(id);
            }
        }
        keep
    });
}

/// Computes runtime addresses of every location from the loaded modules.
pub fn place(s: &mut Session) {
    if s.proc.is_none() {
        place_without_process(s);
        return;
    }
    let mut bps = std::mem::take(&mut s.bps);
    for b in &mut bps {
        let keep = bp_function(b);
        for l in &mut b.locs {
            if l.addr.is_none() {
                l.addr = match &l.module {
                    None => Some(l.link),
                    Some(p) => s.modules.loaded.iter().find(|m| &m.path == p).map(|m| l.link.wrapping_add(m.bias)),
                };
            }
            if l.desc.is_empty() {
                if let Some(a) = l.addr {
                    l.desc = s.describe_entry(a, keep.as_deref());
                }
            }
        }
    }
    s.bps = bps;
}

/// The function a breakpoint names (last component), if it names one.
pub fn bp_function(b: &UserBp) -> Option<String> {
    match &b.spec {
        BpSpec::Func(n) => Some(crate::index::last_component(n).to_string()),
        _ => None,
    }
}

/// Before the process exists: addresses of a non-PIE main executable are final.
fn place_without_process(s: &mut Session) {
    let main = s.modules.main.clone();
    let mut bps = std::mem::take(&mut s.bps);
    for b in &mut bps {
        let keep = bp_function(b);
        for l in &mut b.locs {
            let fixed = match (&l.module, &main) {
                (None, _) => true,
                (Some(p), Some(m)) => &m.elf.path == p && !m.elf.is_pie(),
                _ => false,
            };
            l.addr = if fixed { Some(l.link) } else { None };
            if l.desc.is_empty() {
                l.desc = s.describe_entry(l.link, keep.as_deref());
            }
        }
    }
    s.bps = bps;
}

/// Inserts every placed, not yet inserted location.
pub fn insert_all(s: &mut Session, t: &mut Target) {
    for b in &mut s.bps {
        for l in &mut b.locs {
            if let (Some(a), None) = (l.addr, l.target_id) {
                match t.insert_breakpoint(a) {
                    Ok(id) => {
                        l.target_id = Some(id);
                        b.error = None;
                    }
                    Err(e) => b.error = Some(format!("cannot insert at {a:#x}: {e}")),
                }
            }
        }
    }
}

/// Removes a user breakpoint's locations from the target.
pub fn remove_bp(b: &UserBp, t: Option<&mut Target>) {
    if let Some(t) = t {
        for l in &b.locs {
            if let Some(id) = l.target_id {
                let _ = t.remove_breakpoint(id);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Running

/// What a run waits for besides user breakpoints and signals.
#[derive(Clone, Debug)]
pub enum Goal {
    Continue,
    /// `tid` returns to `ret` with its stack pointer at `sp` (above the finished frame).
    Finish { tid: Tid, ret: u64, sp: u64, from: String },
    /// `tid` reaches one of `targets`, or returns from its current frame (`ret`, `sp`).
    Until { tid: Tid, targets: Vec<u64>, ret: Option<(u64, u64)> },
}

/// The outcome of a run: the stop and notes about what happened on the way.
pub struct RunEnd {
    pub kind: StopKind,
    pub tid: Option<Tid>,
    pub notes: Vec<String>,
}

/// Runs until something the caller must see. Internal breakpoints (library loads, the
/// goal's temporary breakpoints at other frames) are handled here without returning.
/// The session lock is taken only briefly, so read-only clients run meanwhile.
pub fn run_loop(shared: &Shared, t: &mut Target, goal: &Goal, deadline: Instant) -> Result<RunEnd, Failure> {
    let started = Instant::now();
    let mut notes: Vec<String> = Vec::new();
    // Temporary breakpoints of the goal.
    let mut temps: Vec<(u64, ldb_target::BpId)> = Vec::new();
    let temp_addrs: Vec<u64> = match goal {
        Goal::Continue => Vec::new(),
        Goal::Finish { ret, .. } => vec![*ret],
        Goal::Until { targets, ret, .. } => targets.iter().copied().chain(ret.map(|r| r.0)).collect(),
    };
    for a in temp_addrs {
        match t.insert_breakpoint(a) {
            Ok(id) => temps.push((a, id)),
            Err(e) => return Err(Failure::new("target", format!("cannot set a temporary breakpoint at {a:#x}: {e}"))),
        }
    }
    let interrupt = shared.lock().interrupt.clone();
    let result = loop {
        let ev = match t.resume(deadline) {
            Ok(ev) => ev,
            Err(e) => break Err(target_failure(e)),
        };
        match ev {
            StopEvent::Breakpoint { tid, addr: a, .. } => {
                let mut s = shared.lock();
                // The return of a frame holding a watched local deletes that watchpoint.
                let gone = crate::watch::frame_returned(&mut s, t, tid, a);
                if let Some((_, n)) = &gone {
                    notes.push(n.clone());
                }
                let users = s.bps_at(a);
                if !users.is_empty() {
                    let mut hit = Vec::new();
                    let mut deleted = Vec::new();
                    for id in users {
                        if let Some(b) = s.bps.iter_mut().find(|b| b.id == id) {
                            b.hits += 1;
                            hit.push((id, b.hits));
                            if b.temporary {
                                deleted.push(id);
                            }
                        }
                    }
                    for id in &deleted {
                        if let Some(i) = s.bps.iter().position(|b| b.id == *id) {
                            let b = s.bps.remove(i);
                            remove_bp(&b, Some(t));
                        }
                    }
                    break Ok(RunEnd { kind: StopKind::Breakpoint { addr: a, bps: hit, deleted }, tid: Some(tid), notes });
                }
                if temps.iter().any(|(x, _)| *x == a) {
                    let regs = t.regs(tid).ok();
                    let sp = regs.map(|r| r.rsp).unwrap_or(0);
                    match goal {
                        Goal::Finish { tid: want, ret, sp: want_sp, from } if tid == *want && a == *ret && sp >= *want_sp => {
                            break Ok(RunEnd {
                                kind: StopKind::Finish { from: from.clone(), rax: regs.map(|r| r.rax).unwrap_or(0) },
                                tid: Some(tid),
                                notes,
                            });
                        }
                        Goal::Until { tid: want, targets, ret } if tid == *want => {
                            if targets.contains(&a) {
                                break Ok(RunEnd { kind: StopKind::Until { reached: true }, tid: Some(tid), notes });
                            }
                            if let Some((r, rsp)) = ret {
                                if a == *r && sp >= *rsp {
                                    break Ok(RunEnd { kind: StopKind::Until { reached: false }, tid: Some(tid), notes });
                                }
                            }
                        }
                        _ => {}
                    }
                    if let Some((k, _)) = gone {
                        notes.pop();
                        break Ok(RunEnd { kind: k, tid: Some(tid), notes });
                    }
                    continue;
                }
                if let Some((k, _)) = gone {
                    notes.pop();
                    break Ok(RunEnd { kind: k, tid: Some(tid), notes });
                }
                if s.solib_bp.is_some_and(|(x, _)| x == a) {
                    let added = sync_process(&mut s, t);
                    if !added.is_empty() && notes.len() < 6 {
                        notes.push(format!("loaded at {:.2}s: {}", started.elapsed().as_secs_f64(), added.join(", ")));
                    }
                    continue;
                }
                // A breakpoint nobody owns any more (deleted while a hit was queued).
                continue;
            }
            StopEvent::Signal { tid, info } => break Ok(RunEnd { kind: StopKind::Signal { info }, tid: Some(tid), notes }),
            StopEvent::Watchpoint { tid, id, addr: a, pc } => {
                let mut s = shared.lock();
                match crate::watch::on_trigger(&mut s, t, tid, id, pc, a) {
                    crate::watch::Trigger::Report(kind) => break Ok(RunEnd { kind, tid: Some(tid), notes }),
                    crate::watch::Trigger::Pass => continue,
                }
            }
            StopEvent::Step { tid } => break Ok(RunEnd { kind: StopKind::Step { done: 1, asked: 1 }, tid: Some(tid), notes }),
            StopEvent::ThreadCreated { .. } | StopEvent::ThreadExited { .. } | StopEvent::Forked { .. } => continue,
            StopEvent::Exec { tid, .. } => {
                let mut s = shared.lock();
                let path = t.exe_path().map(|p| p.display().to_string()).unwrap_or_default();
                s.solib_bp = None;
                s.modules.clear_process();
                if let Ok(m) = s.modules.get_or_load(&PathBuf::from(&path)) {
                    s.modules.main = Some(m);
                }
                for b in &mut s.bps {
                    for l in &mut b.locs {
                        l.target_id = None;
                        l.addr = None;
                    }
                }
                let _ = tid;
                crate::watch::exec_happened(&mut s);
                sync_process(&mut s, t);
                temps.clear(); // exec removed them
                notes.push(format!("the process exec'd {path} at {:.2}s; breakpoints were re-resolved", started.elapsed().as_secs_f64()));
                continue;
            }
            StopEvent::Exited { code } => break Ok(RunEnd { kind: StopKind::Exited { code }, tid: None, notes }),
            StopEvent::Killed { sig, .. } => break Ok(RunEnd { kind: StopKind::Killed { sig }, tid: None, notes }),
            StopEvent::DeadlineExpired { unresponsive } => {
                let secs = started.elapsed().as_secs_f64();
                let kind = if interrupt.load(Ordering::Relaxed) {
                    StopKind::Interrupted { secs, unresponsive }
                } else {
                    StopKind::Deadline { secs, unresponsive }
                };
                break Ok(RunEnd { kind, tid: None, notes });
            }
        }
    };
    if let Ok(r) = &result {
        if !r.kind.is_exit() {
            for (_, id) in temps {
                let _ = t.remove_breakpoint(id);
            }
        }
    }
    result
}

/// Single-steps `tid` `n` times (others stay stopped); stops early on any other event.
pub fn stepi(shared: &Shared, t: &mut Target, tid: Tid, n: u64, deadline: Instant, interrupt: &std::sync::atomic::AtomicBool) -> Result<RunEnd, Failure> {
    let started = Instant::now();
    let mut done = 0;
    while done < n {
        match t.step(tid, deadline).map_err(target_failure)? {
            StopEvent::Step { .. } => done += 1,
            StopEvent::Watchpoint { tid: wt, id, addr, pc } => {
                done += 1;
                let mut s = shared.lock();
                if let crate::watch::Trigger::Report(kind) = crate::watch::on_trigger(&mut s, t, wt, id, pc, addr) {
                    return Ok(RunEnd { kind, tid: Some(wt), notes: vec![format!("after {done} instruction(s)")] });
                }
            }
            StopEvent::Breakpoint { tid, .. } => {
                done += 1;
                let _ = tid;
            }
            StopEvent::Signal { tid, info } => return Ok(RunEnd { kind: StopKind::Signal { info }, tid: Some(tid), notes: vec![format!("after {done} instruction(s)")] }),
            StopEvent::Exited { code } => return Ok(RunEnd { kind: StopKind::Exited { code }, tid: None, notes: Vec::new() }),
            StopEvent::Killed { sig, .. } => return Ok(RunEnd { kind: StopKind::Killed { sig }, tid: None, notes: Vec::new() }),
            StopEvent::DeadlineExpired { unresponsive } => {
                let secs = started.elapsed().as_secs_f64();
                let kind = if interrupt.load(Ordering::Relaxed) {
                    StopKind::Interrupted { secs, unresponsive }
                } else {
                    StopKind::Deadline { secs, unresponsive }
                };
                return Ok(RunEnd { kind, tid: Some(tid), notes: vec![format!("after {done} of {n} instruction(s)")] });
            }
            other => {
                return Ok(RunEnd { kind: StopKind::Step { done, asked: n }, tid: Some(tid), notes: vec![format!("stopped early: {other:?}")] });
            }
        }
    }
    Ok(RunEnd { kind: StopKind::Step { done, asked: n }, tid: Some(tid), notes: Vec::new() })
}

// ---------------------------------------------------------------------------
// Stops

/// Records a stop: a new event id, every thread's registers, the event thread's
/// backtrace (eagerly, so readers can see it while the next run is in progress).
pub fn record_stop(s: &mut Session, t: Option<&mut Target>, kind: StopKind, tid: Option<Tid>) -> u32 {
    s.next_event += 1;
    let id = s.next_event;
    let mut threads = Vec::new();
    let mut t = t;
    if kind.is_exit() {
        crate::observe::on_run_exit(s, &kind);
        process_gone(s);
    } else if let Some(t) = t.as_deref_mut() {
        sync_process(s, t);
        let infos = t.threads().unwrap_or_default();
        for ti in infos {
            s.threads.id(ti.tid);
            threads.push(ThreadSnap { tid: ti.tid, regs: t.regs(ti.tid).ok(), name: ti.name });
        }
        threads.sort_by_key(|x| s.threads.peek(x.tid).unwrap_or(u32::MAX));
    }
    s.current = Some(StopRecord { id, kind, tid, threads, bts: Default::default(), when: Instant::now() });
    if let (Some(tid), Some(t)) = (tid, t.as_deref()) {
        let _ = s.bt(Some(t), tid, 256);
    }
    crate::observe::on_stop(s, t.as_deref());
    id
}

fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

/// The one-line description of the current stop.
pub fn stop_headline(s: &Session) -> String {
    let Some(c) = &s.current else { return "no stop yet".into() };
    let th = c.tid.map(|t| s.threads.name(t));
    let in_t = th.as_ref().map(|t| format!(" in {t}")).unwrap_or_default();
    let here = c.tid.and_then(|t| c.regs(t)).map(|r| format!(" at {:#x} {}", r.rip, s.describe_stop_pc(r.rip))).unwrap_or_default();
    match &c.kind {
        StopKind::Breakpoint { bps, deleted, .. } => {
            let b: Vec<String> = bps.iter().map(|(b, h)| format!("b{b} (hit {h})")).collect();
            // Where the breakpoint is, as its frame 0 shows it (not inside an inlined
            // call that merely starts at the same instruction).
            let here = match (c.tid, c.tid.and_then(|t| c.bts.get(&t))) {
                (Some(_), Some(bt)) if !bt.frames.is_empty() => format!(" at {:#x} {}", bt.frames[0].pc, frame_desc(&bt.frames, 0)),
                _ => here,
            };
            let mut x = format!("e{} breakpoint {}{in_t}{here}", c.id, b.join(", "));
            if !deleted.is_empty() {
                x.push_str(&format!("; temporary {} deleted", deleted.iter().map(|d| format!("b{d}")).collect::<Vec<_>>().join(", ")));
            }
            x
        }
        StopKind::Signal { info } => {
            let mut x = format!("e{} {}", c.id, signal_name(info.sig));
            if let Some(m) = signal_code_text(info.sig, info.code) {
                x.push_str(&format!(" ({m})"));
            }
            if let Some(f) = info.fault_addr.filter(|_| info.code != 128) {
                x.push_str(&format!(" fault address {f:#x}"));
            }
            format!("{x}{in_t}{here}")
        }
        StopKind::Step { done, asked } => {
            let extra = if done < asked { format!(" of {asked}") } else { String::new() };
            format!("e{} stepped {}{extra}{in_t}{here}", c.id, plural(*done as usize, "instruction"))
        }
        StopKind::Finish { from, rax } => format!("e{} returned from {from}{in_t}{here}; rax={rax:#x}", c.id),
        StopKind::Until { reached } => {
            if *reached {
                format!("e{} reached the until location{in_t}{here}", c.id)
            } else {
                format!("e{} the function returned before the until location{in_t}{here}", c.id)
            }
        }
        StopKind::Deadline { secs, unresponsive } | StopKind::Interrupted { secs, unresponsive } => {
            let what = if matches!(c.kind, StopKind::Interrupted { .. }) { "interrupted" } else { "deadline passed" };
            let mut x = format!("e{} {what} after {secs:.1}s; all {} stopped", c.id, plural(c.threads.len(), "thread"));
            if !unresponsive.is_empty() {
                x = format!(
                    "e{} {what} after {secs:.1}s; NOT stopped (uninterruptible): {}",
                    c.id,
                    unresponsive.iter().map(|t| s.threads.name(*t)).collect::<Vec<_>>().join(", ")
                );
            }
            x
        }
        StopKind::Exited { code } => format!("e{} the process exited with code {code}", c.id),
        StopKind::Killed { sig } => format!("e{} the process was killed by {}", c.id, signal_name(*sig)),
        StopKind::Exec { path } => format!("e{} exec {path}{in_t}", c.id),
        StopKind::Attached => format!("e{} attached to pid {}, {} stopped", c.id, s.proc.as_ref().map(|p| p.pid).unwrap_or(0), plural(c.threads.len(), "thread")),
        StopKind::Watchpoint { addr: a } => format!("e{} watchpoint {a:#x}{in_t}{here}", c.id),
        StopKind::Watch(w) => format!("e{} watchpoint w{} (hit {}){in_t}{here}: {}", c.id, w.wid, w.hit, crate::watch::headline(w)),
        StopKind::WatchScope { wid, expr, func } => {
            format!("e{} watchpoint w{wid} ({expr}) deleted{in_t}{here}: {func} returned, the frame holding it is gone", c.id)
        }
        StopKind::Probe { xid, probe, hit, why, .. } => format!("e{} experiment x{xid} stopped at {probe} hit x{xid}.{hit} ({why}){in_t}{here}", c.id),
    }
}

/// Frames shown by default: up to and including the outermost `main` (as gdb does; the
/// C runtime's frames below it are noise). All frames when there is no `main`.
pub fn shown_frames(bt: &crate::session::Bt) -> usize {
    match bt.frames.iter().rposition(|f| f.func.as_deref() == Some("main")) {
        Some(i) if !bt.limited => i + 1,
        _ => bt.frames.len(),
    }
}

/// `func [inlined in outer] (file:line)` of display frame `i`.
pub fn frame_desc(frames: &[crate::frames::DisplayFrame], i: usize) -> String {
    let f = &frames[i];
    let outer = if f.inlined { frames[i..].iter().find(|x| x.phys == f.phys && !x.inlined).map(|x| x.func_text.clone()) } else { None };
    match outer {
        Some(o) => format!("{} [inlined in {o}] ({})", f.func_text, f.location()),
        None => format!("{} ({})", f.func_text, f.location()),
    }
}

/// Frame items of a backtrace with recursion collapsed. Repeated frames are stored under
/// a handle. `limit`: at most this many items (then a line saying how to see the rest).
/// Arguments of the frames `frame_items` will show individually (at most `limit` items,
/// at most 64 frames), as (text, JSON), from ldb-scope/ldb-expr/ldb-fmt. Empty without a
/// live target.
pub fn frame_args(s: &mut Session, t: Option<&Target>, tid: Tid, bt: &crate::session::Bt, full: bool, limit: usize) -> std::collections::HashMap<usize, (String, Json)> {
    let mut out = std::collections::HashMap::new();
    let Some(t) = t else { return out };
    let end = if full { bt.frames.len() } else { shown_frames(bt) };
    let reps = find_repeats(&bt.frames[..end]);
    let mut shown = Vec::new();
    let mut i = 0;
    let mut r = 0;
    while i < end && shown.len() < limit.min(64) {
        if let Some(rep) = reps.get(r).filter(|x| x.start == i) {
            i = rep.start + rep.len;
            r += 1;
            shown.push(usize::MAX);
            continue;
        }
        shown.push(i);
        i += 1;
    }
    for idx in shown.into_iter().filter(|x| *x != usize::MAX) {
        if let Some(vars) = crate::vars::bt_args(s, t, tid, idx, 160) {
            let pairs: Vec<(String, String)> =
                vars.iter().map(|v| (v.name.clone(), crate::vars::register_handles(&mut s.vhandles, &v.value, v.ctx.as_ref()))).collect();
            let text = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
            let j = Json::Arr(pairs.into_iter().map(|(k, v)| Json::obj().with("name", k).with("value", v)).collect());
            out.insert(idx, (text, j));
        }
    }
    out
}

pub fn frame_items(
    s: &mut Session,
    tid: Tid,
    bt: &crate::session::Bt,
    full: bool,
    limit: usize,
    args: &std::collections::HashMap<usize, (String, Json)>,
) -> Vec<crate::out::Item> {
    let prefix = s.frame_prefix(tid);
    let end = if full { bt.frames.len() } else { shown_frames(bt) };
    let reps = find_repeats(&bt.frames[..end]);
    let mut items = Vec::new();
    let mut i = 0;
    let mut r = 0;
    while i < end {
        if items.len() >= limit {
            let rest = end - i;
            items.push(crate::out::Item::new(
                format!("... {} more (ldb bt{})", plural(rest, "frame"), if prefix.is_empty() { String::new() } else { format!(" --thread {}", prefix.trim_end_matches('.')) }),
                Json::obj().with("more_frames", rest),
            ));
            break;
        }
        if let Some(rep) = reps.get(r).filter(|x| x.start == i) {
            let first = rep.start - rep.period;
            let pattern: Vec<String> = bt.frames[first..rep.start].iter().map(|f| format!("{} ({})", f.func_text, f.location())).collect();
            let stored: Vec<crate::out::Item> = bt.frames[rep.start..rep.start + rep.len]
                .iter()
                .map(|f| {
                    let id = format!("{prefix}f{}", f.idx);
                    crate::out::Item::new(f.text(&id, full), f.json(&s.frame_id(tid, f.idx), full))
                })
                .collect();
            let title = format!("bt {} frames {prefix}f{}-{prefix}f{} (recursion)", s.threads.name(tid), rep.start, rep.start + rep.len - 1);
            let h = s.handles.store(crate::out::Elided {
                kind: "bt".into(),
                title,
                item_key: "frames".into(),
                items: stored,
                first: rep.start,
                total: bt.frames.len(),
            });
            let text = format!(
                "{prefix}f{}-{prefix}f{}: {} repeating {} (recursion); list them: ldb more {h}",
                rep.start,
                rep.start + rep.len - 1,
                plural(rep.len, "frame"),
                if rep.period == 1 { format!("{prefix}f{first}: {}", pattern[0]) } else { format!("{prefix}f{first}-{prefix}f{}: {}", rep.start - 1, pattern.join(" > ")) }
            );
            items.push(crate::out::Item::new(
                text,
                Json::obj()
                    .with("repeat", Json::obj().with("from", s.frame_id(tid, rep.start)).with("to", s.frame_id(tid, rep.start + rep.len - 1)))
                    .with("frames", rep.len)
                    .with("period", rep.period)
                    .with("pattern_from", s.frame_id(tid, first))
                    .with("handle", h.as_str())
                    .with("next", format!("ldb more {h}")),
            ));
            i = rep.start + rep.len;
            r += 1;
            continue;
        }
        let f = &bt.frames[i];
        let id = format!("{prefix}f{}", f.idx);
        let a = args.get(&f.idx);
        let mut j = f.json(&s.frame_id(tid, f.idx), full);
        if let Some((_, aj)) = a {
            j.set("args", aj.clone());
        }
        items.push(crate::out::Item::new(f.text_args(&id, full, a.map(|x| x.0.as_str())), j));
        i += 1;
    }
    items
}

/// The report of the current stop: what happened, where, the top of the stack, the
/// program's new output.
pub fn stop_report(s: &mut Session, t: Option<&Target>, notes: Vec<String>, out_from: Option<u64>) -> Doc {
    let head = stop_headline(s);
    let Some(c) = s.current.clone() else {
        return Doc::new("stop", head, Json::obj());
    };
    let mut hj = Json::obj().with("event", format!("e{}", c.id)).with("stop", kind_json(s, &c.kind));
    if let Some(tid) = c.tid {
        hj.set("thread", s.threads.name(tid));
        if let Some(r) = c.regs(tid) {
            hj.set("pc", addr(r.rip));
        }
    }
    hj.set("threads", c.threads.len());
    // A memory fault: the operand and the address it computed (as the viewer shows it).
    let mut head = head;
    if let (Some(t), Some(tid)) = (t, c.tid) {
        let mut mem = crate::frames::LiveMem::new(t);
        if let Some(f) = crate::inspect::fault(s, &mut mem, tid) {
            head.push_str(&format!("\nfault: {}", f.text()));
            if let Some(i) = &f.insn_text {
                head.push_str(&format!("\ninsn: {i}"));
                hj.set("insn", i.as_str());
            }
            hj.set("fault", f.json());
        } else if let (StopKind::Signal { info }, Some(r)) = (&c.kind, c.regs(tid)) {
            // An illegal instruction or an arithmetic fault: the instruction at the pc.
            if info.sig == 4 || info.sig == 8 {
                if let Some(i) = (1..=15usize).rev().find_map(|n| crate::frames::Mem::read(&mut mem, r.rip, n)).and_then(|b| crate::inspect::insn_text(s, &b, 0, r.rip).text) {
                    head.push_str(&format!("\ninsn: {i}"));
                    hj.set("insn", i.as_str());
                }
            }
        }
    }
    if let StopKind::Watch(w) = &c.kind {
        for l in crate::watch::report_lines(w) {
            head.push_str(&format!("\n{l}"));
        }
    }
    let mut d = Doc::new("stop", head, hj).key("frames");
    match (&c.kind, c.tid) {
        (StopKind::Deadline { .. } | StopKind::Interrupted { .. } | StopKind::Attached, _) | (_, None) => {
            // Where every thread is.
            d.item_key = "threads".into();
            let main_name = c.threads.first().map(|t| t.name.clone()).unwrap_or_default();
            for th in c.threads.iter().take(16) {
                let pc = th.regs.map(|r| r.rip).unwrap_or(0);
                let name = s.threads.name(th.tid);
                let mut desc = s.describe_stop_pc(pc);
                // The innermost frame with source is more telling than a libc wait.
                if let Ok(bt) = s.bt(t, th.tid, 64) {
                    if let Some(f) = bt.frames.iter().find(|f| f.line.is_some()) {
                        if f.idx > 0 {
                            desc.push_str(&format!(" < ... < f{} {} ({})", f.idx, f.func_text, f.location()));
                        }
                    }
                }
                let tname = if th.name != main_name { format!(" \"{}\"", th.name) } else { String::new() };
                d.push(
                    format!("{name} {:#x} {desc}{tname}", pc),
                    Json::obj().with("id", name.as_str()).with("tid", th.tid).with("name", th.name.as_str()).with("pc", addr(pc)).with("where", desc.as_str()),
                );
            }
            if c.threads.len() > 16 {
                d.push(format!("... {} more threads: ldb threads", c.threads.len() - 16), Json::obj().with("more_threads", c.threads.len() - 16));
            }
        }
        (_, Some(tid)) => {
            if let Ok(bt) = s.bt(t, tid, 256) {
                let args = frame_args(s, t, tid, &bt, false, REPORT_FRAMES);
                let items = frame_items(s, tid, &bt, false, REPORT_FRAMES, &args);
                d.items = items;
            }
        }
    }
    for n in notes.into_iter().chain(std::mem::take(&mut s.pending_notes)) {
        d.note(format!("note: {n}"));
    }
    if let Some(from) = out_from {
        let (total, lines) = s.output_since(from, 8, 900);
        if total > 0 {
            d.note(format!("program output: {} new line{} (last {} below; all: ldb output)", total, if total == 1 { "" } else { "s" }, lines.len()));
            for l in lines {
                d.note(format!("| {l}"));
            }
        }
    }
    let hint = next_hint(&c);
    if let Some(h) = hint {
        d.note(h);
    }
    d
}

/// The `next:` line of a stop report: the 3 or 4 commands an operator most likely wants
/// at this kind of stop.
fn next_hint(c: &crate::session::StopRecord) -> Option<String> {
    // The innermost frame with source (a crash inside libc is explained by its caller).
    let src = c.tid.and_then(|t| c.bts.get(&t)).and_then(|bt| bt.frames.iter().find(|f| f.line.is_some()).map(|f| f.idx));
    let look = match src {
        Some(0) => "ldb frame f0 (source and variables) | ldb print '<expr>' (e.g. 'p->next->key', 'a[i]')".to_string(),
        Some(k) => format!("ldb regs (f0 has no source; arguments in rdi rsi rdx) | ldb frame f{k} | ldb print '<expr>' --frame f{k}"),
        None => "ldb regs (arguments in rdi rsi rdx) | ldb bt".to_string(),
    };
    match &c.kind {
        StopKind::Signal { info } => Some(format!("next: {look} | ldb disas | ldb continue (delivers {}; --signal none to discard)", signal_name(info.sig))),
        StopKind::Breakpoint { .. } | StopKind::Watchpoint { .. } | StopKind::Probe { .. } | StopKind::WatchScope { .. } => Some(format!("next: {look} | ldb continue | ldb finish")),
        StopKind::Watch(w) => Some(format!("next: {look} | ldb continue (to the next {}) | ldb delete w{}", match w.access {
            crate::watch::Access::Read => "read",
            crate::watch::Access::Access => "read or change",
            crate::watch::Access::Write => "change",
        }, w.wid)),
        StopKind::Finish { .. } | StopKind::Until { .. } => Some(format!("next: {look} | ldb continue")),
        StopKind::Step { .. } => Some("next: ldb stepi [N] | ldb disas | ldb regs".to_string()),
        StopKind::Exited { .. } | StopKind::Killed { .. } => Some("next: ldb run (start again; breakpoints are kept) | ldb output".into()),
        StopKind::Deadline { .. } | StopKind::Interrupted { .. } => Some("next: ldb bt --thread tN | ldb continue --deadline S | ldb threads".into()),
        StopKind::Attached => Some("next: ldb threads | ldb bt --thread tN | ldb continue --deadline S".into()),
        StopKind::Exec { .. } => None,
    }
}

/// Waits up to `d` for the inferior's stdout writes to reach the log (they are
/// synchronous; this only covers exit races).
pub fn settle_output(_d: Duration) {}
