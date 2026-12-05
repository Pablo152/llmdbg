//! The ptrace engine. It runs on the target's dedicated tracer thread (ptrace requests are
//! only accepted from the thread that attached), drives the system calls, and keeps the
//! all-stop invariant: whenever a public operation returns, every thread is in a
//! ptrace-stop, or the process is gone. The bookkeeping decisions are delegated to the pure
//! functions of `model`.
//!
//! See `docs/shell-notes.md` for the design (wait loop, deadlines, stop bookkeeping).

use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ldb_sys::{self as sys, Errno, UserFpRegs, UserRegs};

use crate::model::*;
use crate::procfs;
use crate::{Error, EventOptions, LaunchOptions, MemRead, ProcState, Stats, Stdio};

/// ptrace options for every tracee: follow threads, see forks (to detach the children
/// cleanly) and execs. No syscall stops.
const OPTIONS: u64 = sys::PTRACE_O_TRACECLONE
    | sys::PTRACE_O_TRACEFORK
    | sys::PTRACE_O_TRACEVFORK
    | sys::PTRACE_O_TRACEVFORKDONE
    | sys::PTRACE_O_TRACEEXEC;

/// How long `launch` waits for the child to reach `execve` (it is our own code until then).
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);
/// How long `kill` waits for the process to be reaped.
const KILL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TState {
    /// Running (we restarted it, or seized it running).
    Running,
    /// In a ptrace-stop we have collected.
    Stopped,
    /// Created by a traced thread; its initial stop has not been collected yet.
    NewPending,
    /// Restarted with PTRACE_LISTEN: in group-stop (job control), not executing.
    Listening,
    /// Exited but not reaped (a group leader that called `pthread_exit` while other
    /// threads run). Never restarted or waited for.
    Zombie,
}

#[derive(Clone, Debug)]
struct Thread {
    state: TState,
    /// A PTRACE_INTERRUPT was sent since the thread last stopped.
    interrupted: bool,
    /// Signal to deliver when the thread is next restarted.
    pending_sig: i32,
    /// `pending_sig` was raised by the thread's current instruction (a fault).
    pending_sync: bool,
    /// Further asynchronous signals intercepted (during a breakpoint step-over) and not yet
    /// delivered. The first goes with the next restart, the rest are re-sent with tgkill.
    deferred: Vec<i32>,
    /// The process is in group-stop (job control): restart with PTRACE_LISTEN.
    group_stop: bool,
    /// Register cache, valid while stopped.
    regs: Option<UserRegs>,
    /// The engine single-stepped this thread and has not seen it stop since.
    stepping: bool,
    /// The last stop was a PTRACE_EVENT_STOP (interrupt), behind which a SIGTRAP may be
    /// queued.
    last_was_interrupt: bool,
}

impl Thread {
    fn new(state: TState) -> Thread {
        Thread {
            state,
            interrupted: false,
            pending_sig: 0,
            pending_sync: false,
            deferred: Vec::new(),
            group_stop: false,
            regs: None,
            stepping: false,
            last_was_interrupt: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Between operations: everything stopped.
    Idle,
    /// All threads run; internal stops restart the thread.
    Running,
    /// Collecting stops: every thread that stops stays stopped.
    Stopping,
    /// Only this thread runs (single step); internal stops re-step it.
    Stepping(Tid),
    /// Only this thread runs freely (`run_alone`); internal stops restart it, the other
    /// threads stay stopped.
    Alone(Tid),
    /// Tearing down: only exits matter.
    Killing,
}

/// Polling back-off for the wait loop: spin with `sched_yield` first (stops after a single
/// step or an interrupt arrive within microseconds), then sleep 10 us doubling to 1 ms.
struct Backoff {
    n: u32,
}

impl Backoff {
    fn new() -> Backoff {
        Backoff { n: 0 }
    }
    fn reset(&mut self) {
        self.n = 0;
    }
    fn wait(&mut self, until: Instant) {
        self.n = self.n.saturating_add(1);
        if self.n < 50 {
            std::thread::yield_now();
            return;
        }
        let us = (10u64 << ((self.n - 50) / 10).min(7)).min(1000);
        let d = Duration::from_micros(us).min(until.saturating_duration_since(Instant::now()));
        if !d.is_zero() {
            std::thread::sleep(d);
        }
    }
}

fn syserr(op: &'static str) -> impl Fn(Errno) -> Error {
    move |errno| Error::Sys { op, errno }
}

pub(crate) struct Engine {
    pub(crate) pid: Tid,
    pub(crate) launched: bool,
    threads: BTreeMap<Tid, Thread>,
    /// Stops of ids we do not know yet (a new thread or fork child whose creation event has
    /// not been collected).
    early: HashMap<Tid, i32>,
    bps: BreakpointTable,
    queue: EventQueue,
    policy: SignalPolicy,
    events: EventOptions,
    mem: Option<File>,
    pub(crate) state: ProcState,
    mode: Mode,
    /// The internal temporary breakpoint of step-over-call.
    temp: Option<u64>,
    grace: Duration,
    /// Breakpoints were lifted from memory shared with a vfork child.
    vfork_lifted: bool,
    /// The current single step is a breakpoint step-over.
    stepping_over: bool,
    pub(crate) stats: Stats,
    /// Set from another thread (`Target::interrupt_flag`): the run in progress ends as if
    /// its deadline had passed. Read only; the owner of the flag clears it.
    pub(crate) interrupt: Arc<AtomicBool>,
}

impl Engine {
    fn new(pid: Tid, launched: bool, events: EventOptions) -> Engine {
        Engine {
            pid,
            launched,
            threads: BTreeMap::new(),
            early: HashMap::new(),
            bps: BreakpointTable::new(),
            queue: EventQueue::default(),
            policy: SignalPolicy::default(),
            events,
            mem: None,
            state: ProcState::Alive,
            mode: Mode::Idle,
            temp: None,
            grace: Duration::from_secs(1),
            vfork_lifted: false,
            stepping_over: false,
            stats: Stats::default(),
            interrupt: Arc::new(AtomicBool::new(false)),
        }
    }

    // -----------------------------------------------------------------------------------
    // Launch and attach
    // -----------------------------------------------------------------------------------

    pub(crate) fn launch(opts: LaunchOptions) -> Result<Engine, Error> {
        let path = resolve_program(&opts.program)?;
        let cpath = cstring(path.as_os_str())?;
        let mut argv = vec![cstring(opts.argv0.as_deref().unwrap_or(opts.program.as_os_str()))?];
        for a in &opts.args {
            argv.push(cstring(a)?);
        }
        let env: Vec<(OsString, OsString)> = match &opts.env {
            Some(e) => e.clone(),
            None => std::env::vars_os().collect(),
        };
        let mut envp = Vec::with_capacity(env.len());
        for (k, v) in &env {
            let mut kv = k.clone();
            kv.push("=");
            kv.push(v);
            envp.push(cstring(&kv)?);
        }
        let cwd = match &opts.cwd {
            Some(c) => Some(cstring(c.as_os_str())?),
            None => None,
        };
        // Keep the descriptors alive until the child has dup'ed them (after the fork).
        let mut keep: Vec<OwnedFd> = Vec::new();
        let mut stdio = [None; 3];
        for (i, s) in [opts.stdin, opts.stdout, opts.stderr].into_iter().enumerate() {
            match s {
                Stdio::Inherit => {}
                Stdio::Null => {
                    let f = File::options().read(true).write(true).open("/dev/null").map_err(Error::Io)?;
                    stdio[i] = Some(f.as_raw_fd());
                    keep.push(f.into());
                }
                Stdio::Fd(fd) => {
                    stdio[i] = Some(fd.as_raw_fd());
                    keep.push(fd);
                }
            }
        }
        let spec = sys::SpawnSpec {
            path: &cpath,
            argv: &argv,
            envp: &envp,
            cwd: cwd.as_deref(),
            stdio,
            disable_aslr: !opts.aslr,
        };
        let mut child = sys::spawn_paused(&spec).map_err(syserr("fork"))?;
        drop(keep);
        let pid = child.pid();
        if let Err(e) = sys::ptrace_seize(pid, OPTIONS | sys::PTRACE_O_EXITKILL) {
            drop(child); // the child sees end-of-file and exits
            reap_blocking(pid, LAUNCH_TIMEOUT);
            return Err(Error::Sys { op: "PTRACE_SEIZE", errno: e });
        }
        if let Err(e) = child.release() {
            let _ = sys::kill(pid, sys::SIGKILL);
            reap_blocking(pid, LAUNCH_TIMEOUT);
            return Err(Error::Io(e));
        }
        let end = Instant::now() + LAUNCH_TIMEOUT;
        let mut bo = Backoff::new();
        loop {
            match sys::waitpid(pid, sys::__WALL | sys::WNOHANG) {
                Ok(Some((_, st))) => {
                    if sys::wifexited(st) || sys::wifsignaled(st) {
                        let errno = child.exec_error().unwrap_or(Errno::ENOSYS);
                        return Err(Error::Spawn(errno));
                    }
                    if sys::wifstopped(st) && sys::wptrace_event(st) == sys::PTRACE_EVENT_EXEC {
                        break;
                    }
                    // Anything else before exec (a signal from outside): let it go on.
                    let sig = if sys::wptrace_event(st) == 0 { sys::wstopsig(st) } else { 0 };
                    let _ = sys::ptrace_cont(pid, sig);
                }
                Ok(None) => {
                    if Instant::now() >= end {
                        let _ = sys::kill(pid, sys::SIGKILL);
                        reap_blocking(pid, LAUNCH_TIMEOUT);
                        return Err(Error::Timeout("launch"));
                    }
                    bo.wait(end);
                }
                Err(e) => return Err(Error::Sys { op: "waitpid", errno: e }),
            }
        }
        let _ = child.exec_error();
        let mut eng = Engine::new(pid, true, opts.events);
        eng.threads.insert(pid, Thread::new(TState::Stopped));
        Ok(eng)
    }

    pub(crate) fn attach(pid: Tid, events: EventOptions) -> Result<Engine, Error> {
        let mut eng = Engine::new(pid, false, events);
        sys::ptrace_seize(pid, OPTIONS).map_err(syserr("PTRACE_SEIZE"))?;
        eng.threads.insert(pid, Thread::new(TState::Running));
        let me = sys::gettid();
        // Seize every thread; repeat until a pass finds no new one (threads created by
        // an already-seized thread are attached automatically and report a clone event).
        loop {
            let tids = match procfs::list_tids(pid) {
                Ok(t) => t,
                Err(e) => {
                    eng.emergency_cleanup();
                    return Err(Error::Io(e));
                }
            };
            let mut added = false;
            for tid in tids {
                if eng.threads.contains_key(&tid) {
                    continue;
                }
                match sys::ptrace_seize(tid, OPTIONS) {
                    Ok(()) => {
                        eng.threads.insert(tid, Thread::new(TState::Running));
                        added = true;
                    }
                    Err(Errno::EPERM) if procfs::tracer_pid(pid, tid) == Some(me) => {
                        // Auto-attached through a clone of a seized thread.
                        eng.threads.insert(tid, Thread::new(TState::NewPending));
                        added = true;
                    }
                    Err(Errno::ESRCH) => {}
                    Err(e) => {
                        eng.emergency_cleanup();
                        return Err(Error::Sys { op: "PTRACE_SEIZE", errno: e });
                    }
                }
            }
            if !added {
                break;
            }
        }
        eng.stop_all()?;
        eng.mode = Mode::Idle;
        if eng.state != ProcState::Alive {
            return Err(Error::ProcessGone);
        }
        Ok(eng)
    }

    // -----------------------------------------------------------------------------------
    // Small helpers
    // -----------------------------------------------------------------------------------

    fn check_alive(&self) -> Result<(), Error> {
        if self.state == ProcState::Alive {
            Ok(())
        } else {
            Err(Error::ProcessGone)
        }
    }

    fn stopped_thread(&self, tid: Tid) -> Result<&Thread, Error> {
        self.check_alive()?;
        let t = self.threads.get(&tid).ok_or(Error::NoSuchThread(tid))?;
        if t.state != TState::Stopped {
            return Err(Error::ThreadRunning(tid));
        }
        Ok(t)
    }

    pub(crate) fn tids(&self) -> Vec<Tid> {
        self.threads.keys().copied().collect()
    }

    fn interrupted(&self) -> bool {
        self.interrupt.load(Ordering::Relaxed)
    }

    pub(crate) fn set_grace(&mut self, d: Duration) {
        self.grace = d;
    }

    fn poll(&mut self) -> Result<Option<(Tid, i32)>, Errno> {
        sys::waitpid(-1, sys::__WALL | sys::__WNOTHREAD | sys::WNOHANG)
    }

    /// The process vanished without our seeing its exit status (should not happen).
    fn vanished(&mut self) -> Ev {
        self.threads.clear();
        self.queue.clear();
        self.state = ProcState::Exited(-1);
        Ev::Public(StopEvent::Exited { code: -1 })
    }

    // -----------------------------------------------------------------------------------
    // Registers
    // -----------------------------------------------------------------------------------

    pub(crate) fn regs(&mut self, tid: Tid) -> Result<UserRegs, Error> {
        self.stopped_thread(tid)?;
        if let Some(r) = self.threads[&tid].regs {
            return Ok(r);
        }
        let r = sys::get_regs(tid).map_err(syserr("PTRACE_GETREGSET"))?;
        if let Some(t) = self.threads.get_mut(&tid) {
            t.regs = Some(r);
        }
        Ok(r)
    }

    pub(crate) fn set_regs(&mut self, tid: Tid, regs: &UserRegs) -> Result<(), Error> {
        self.stopped_thread(tid)?;
        sys::set_regs(tid, regs).map_err(syserr("PTRACE_SETREGSET"))?;
        if let Some(t) = self.threads.get_mut(&tid) {
            // Re-read lazily: the kernel may adjust some bits (flags, segments).
            t.regs = None;
        }
        Ok(())
    }

    fn set_pc(&mut self, tid: Tid, pc: u64) -> Result<(), Error> {
        let mut r = self.regs(tid)?;
        r.rip = pc;
        sys::set_regs(tid, &r).map_err(syserr("PTRACE_SETREGSET"))?;
        if let Some(t) = self.threads.get_mut(&tid) {
            t.regs = Some(r);
        }
        Ok(())
    }

    pub(crate) fn fpregs(&mut self, tid: Tid) -> Result<UserFpRegs, Error> {
        self.stopped_thread(tid)?;
        sys::get_fpregs(tid).map_err(syserr("PTRACE_GETREGSET"))
    }

    pub(crate) fn set_fpregs(&mut self, tid: Tid, r: &UserFpRegs) -> Result<(), Error> {
        self.stopped_thread(tid)?;
        sys::set_fpregs(tid, r).map_err(syserr("PTRACE_SETREGSET"))
    }

    pub(crate) fn xstate(&mut self, tid: Tid) -> Result<Vec<u8>, Error> {
        self.stopped_thread(tid)?;
        sys::get_xstate(tid).map_err(syserr("PTRACE_GETREGSET"))
    }

    pub(crate) fn set_xstate(&mut self, tid: Tid, area: &[u8]) -> Result<(), Error> {
        self.stopped_thread(tid)?;
        sys::set_xstate(tid, area).map_err(syserr("PTRACE_SETREGSET"))
    }

    pub(crate) fn debug_reg(&mut self, tid: Tid, n: usize) -> Result<u64, Error> {
        self.stopped_thread(tid)?;
        if n > 7 {
            return Err(Error::InvalidArgument("debug register number"));
        }
        sys::get_debugreg(tid, n).map_err(syserr("PTRACE_PEEKUSER"))
    }

    // -----------------------------------------------------------------------------------
    // Memory
    // -----------------------------------------------------------------------------------

    fn mem_file(&mut self) -> Result<&File, Error> {
        if self.mem.is_none() {
            let f = File::options()
                .read(true)
                .write(true)
                .open(format!("/proc/{}/mem", self.pid))
                .map_err(Error::Io)?;
            self.mem = Some(f);
        }
        Ok(self.mem.as_ref().expect("opened above"))
    }

    /// Reads memory as it is (breakpoint bytes included). Unreadable pages are zero and
    /// listed in `unreadable`.
    fn read_raw(&mut self, addr: u64, len: usize) -> Result<MemRead, Error> {
        let mut data = vec![0u8; len];
        let mut unreadable = Vec::new();
        let chunks = page_chunks(addr, len);
        let mut i = 0;
        let mut off = 0usize;
        let mut use_proc = false;
        while i < chunks.len() {
            if use_proc {
                let (a, n) = chunks[i];
                let f = self.mem_file()?;
                if f.read_exact_at(&mut data[off..off + n], a).is_err() {
                    data[off..off + n].fill(0);
                    push_range(&mut unreadable, a, a + n as u64);
                }
                off += n;
                i += 1;
                continue;
            }
            let batch = &chunks[i..chunks.len().min(i + sys::IOV_MAX)];
            let blen: usize = batch.iter().map(|c| c.1).sum();
            match sys::process_vm_readv(self.pid, &mut data[off..off + blen], batch) {
                Ok(mut n) => {
                    // Whole chunks were read up to the first one that faulted (each chunk
                    // lies within one page, so a fault ends the transfer at its start).
                    let batch_end = i + batch.len();
                    while i < batch_end && n >= chunks[i].1 {
                        n -= chunks[i].1;
                        off += chunks[i].1;
                        i += 1;
                    }
                    if i < batch_end {
                        let (a, clen) = chunks[i];
                        data[off + n..off + clen].fill(0);
                        push_range(&mut unreadable, a + n as u64, a + clen as u64);
                        off += clen;
                        i += 1;
                    }
                }
                Err(Errno::EFAULT) | Err(Errno::EIO) => {
                    let (a, n) = chunks[i];
                    push_range(&mut unreadable, a, a + n as u64);
                    off += n;
                    i += 1;
                }
                Err(Errno::ESRCH) => return Err(Error::ProcessGone),
                Err(_) => use_proc = true,
            }
        }
        Ok(MemRead { data, unreadable })
    }

    /// Reads memory with the original bytes shown under breakpoints.
    pub(crate) fn read_memory(&mut self, addr: u64, len: usize) -> Result<MemRead, Error> {
        self.check_alive()?;
        if len > crate::MAX_READ {
            return Err(Error::InvalidArgument("read longer than MAX_READ"));
        }
        let mut r = self.read_raw(addr, len)?;
        self.bps.patch_read(addr, &mut r.data);
        Ok(r)
    }

    /// Writes memory as given (process_vm_writev, falling back to /proc/<pid>/mem, which
    /// can write read-only pages of a tracee).
    fn write_raw(&mut self, addr: u64, data: &[u8]) -> Result<(), Error> {
        if data.is_empty() {
            return Ok(());
        }
        if let Ok(n) = sys::process_vm_writev(self.pid, data, &[(addr, data.len())]) {
            if n == data.len() {
                return Ok(());
            }
        }
        let f = self.mem_file()?;
        f.write_all_at(data, addr).map_err(|e| match e.raw_os_error() {
            Some(5) | Some(14) => Error::Unwritable(addr),
            // /proc/<pid>/mem writes nothing once the address space is gone.
            _ if e.kind() == std::io::ErrorKind::WriteZero => Error::ProcessGone,
            _ => Error::Io(e),
        })
    }

    pub(crate) fn write_memory(&mut self, addr: u64, data: &[u8]) -> Result<(), Error> {
        self.check_alive()?;
        let (out, origs) = self.bps.plan_write(addr, data);
        self.write_raw(addr, &out)?;
        self.bps.commit_write(&origs);
        Ok(())
    }

    // -----------------------------------------------------------------------------------
    // Breakpoints
    // -----------------------------------------------------------------------------------

    fn ensure_site(&mut self, addr: u64) -> Result<(), Error> {
        if self.bps.plan_software(addr) == SiteAction::Insert {
            let r = self.read_raw(addr, 1)?;
            if !r.unreadable.is_empty() {
                return Err(Error::Unwritable(addr));
            }
            self.write_raw(addr, &[INT3])?;
            self.bps.commit_site(addr, r.data[0]);
        }
        Ok(())
    }

    pub(crate) fn insert_breakpoint(&mut self, addr: u64) -> Result<BpId, Error> {
        self.check_alive()?;
        self.ensure_site(addr)?;
        Ok(self.bps.add_software(addr).expect("site ensured"))
    }

    pub(crate) fn insert_hardware(&mut self, addr: u64, kind: BpKind) -> Result<BpId, Error> {
        self.check_alive()?;
        let slot = self.bps.plan_hardware(addr, kind).map_err(Error::Hardware)?;
        let id = self.bps.add_hardware(slot, addr, kind);
        if let Err(e) = self.apply_hw_all() {
            self.bps.rollback_hardware(id);
            let _ = self.apply_hw_all();
            return Err(e);
        }
        Ok(id)
    }

    pub(crate) fn remove_breakpoint(&mut self, id: BpId) -> Result<(), Error> {
        self.check_alive()?;
        match self.bps.remove(id).ok_or(Error::NoSuchBreakpoint(id))? {
            RemoveAction::None => {}
            RemoveAction::RestoreByte { addr, orig } => self.write_raw(addr, &[orig])?,
            RemoveAction::UpdateDebugRegs => self.apply_hw_all()?,
        }
        self.queue.drop_breakpoint(id);
        Ok(())
    }

    pub(crate) fn breakpoints(&self) -> Vec<BreakpointInfo> {
        self.bps.list()
    }

    /// Writes DR0-DR3 and DR7 of one stopped thread from the table.
    fn apply_hw(&self, tid: Tid) -> Result<(), Errno> {
        let (addrs, dr7) = self.bps.debug_regs();
        sys::set_debugreg(tid, 7, 0)?;
        for (i, a) in addrs.iter().enumerate() {
            sys::set_debugreg(tid, i, *a)?;
        }
        if dr7 != 0 {
            sys::set_debugreg(tid, 7, dr7)?;
        }
        Ok(())
    }

    fn apply_hw_all(&mut self) -> Result<(), Error> {
        let tids: Vec<Tid> =
            self.threads.iter().filter(|(_, t)| t.state == TState::Stopped).map(|(&k, _)| k).collect();
        for tid in tids {
            match self.apply_hw(tid) {
                Ok(()) | Err(Errno::ESRCH) => {}
                Err(e) => return Err(Error::Sys { op: "PTRACE_POKEUSER (debug registers)", errno: e }),
            }
        }
        Ok(())
    }

    fn set_temp(&mut self, addr: u64) -> Result<(), Error> {
        self.ensure_site(addr)?;
        self.bps.set_internal(addr);
        self.temp = Some(addr);
        Ok(())
    }

    fn clear_temp(&mut self) {
        if let Some(addr) = self.temp.take() {
            if let RemoveAction::RestoreByte { addr, orig } = self.bps.clear_internal(addr) {
                if self.state == ProcState::Alive {
                    let _ = self.write_raw(addr, &[orig]);
                }
            }
            self.queue.drop_temp(addr);
        }
    }

    // -----------------------------------------------------------------------------------
    // Restarting threads
    // -----------------------------------------------------------------------------------

    fn restart(&mut self, tid: Tid, sig: i32) {
        let Some(t) = self.threads.get_mut(&tid) else { return };
        if t.state != TState::Stopped {
            return;
        }
        let mut sig = if sig != 0 { sig } else { std::mem::take(&mut t.pending_sig) };
        t.pending_sync = false;
        if !t.deferred.is_empty() {
            if sig == 0 {
                sig = t.deferred.remove(0);
            }
            // PTRACE_CONT delivers one signal; queue the others to the thread again.
            for s in std::mem::take(&mut t.deferred) {
                let _ = sys::tgkill(self.pid, tid, s);
            }
        }
        t.regs = None;
        t.interrupted = false;
        if t.group_stop && sig == 0 {
            if sys::ptrace_listen(tid).is_ok() {
                t.state = TState::Listening;
                return;
            }
            t.group_stop = false;
        }
        // On ESRCH the thread was killed: its exit status will be collected.
        let _ = sys::ptrace_cont(tid, sig);
        t.state = TState::Running;
    }

    fn singlestep(&mut self, tid: Tid, sig: i32) {
        let Some(t) = self.threads.get_mut(&tid) else { return };
        let sig = if sig != 0 { sig } else { std::mem::take(&mut t.pending_sig) };
        t.pending_sync = false;
        t.regs = None;
        t.interrupted = false;
        t.stepping = true;
        t.state = TState::Running;
        let _ = sys::ptrace_singlestep(tid, sig);
    }

    /// After a stop that is not reported: continue as the mode requires.
    fn after_internal(&mut self, tid: Tid, sig: i32) {
        self.after_internal_sig(tid, sig, false)
    }

    /// As `after_internal`, for a stop on signal `sig` (0: none) to pass on; `sync`: it is
    /// a fault of the current instruction.
    fn after_internal_sig(&mut self, tid: Tid, sig: i32, sync: bool) {
        match self.mode {
            Mode::Running => self.restart(tid, sig),
            Mode::Alone(s) if s == tid => self.restart(tid, sig),
            Mode::Stepping(s) if s == tid => {
                if sig != 0 && self.stepping_over && !sync {
                    // Delivering it now would enter the handler with the breakpoint's
                    // instruction not executed; the handler's return would then hit the
                    // breakpoint a second time. Deliver it after the step-over instead.
                    if let Some(t) = self.threads.get_mut(&tid) {
                        t.deferred.push(sig);
                    }
                    self.stats.deferred_signals += 1;
                    self.singlestep(tid, 0);
                } else {
                    self.singlestep(tid, sig);
                }
            }
            _ => {
                if sig != 0 {
                    if let Some(t) = self.threads.get_mut(&tid) {
                        if t.pending_sig == 0 {
                            t.pending_sig = sig;
                            t.pending_sync = sync;
                        } else {
                            t.deferred.push(sig);
                        }
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------
    // Interpreting wait statuses
    // -----------------------------------------------------------------------------------

    /// Processes one wait status. Returns the event to report, if any; the thread of a
    /// reported event stays stopped.
    fn dispatch(&mut self, tid: Tid, status: i32) -> Result<Option<Ev>, Error> {
        if sys::wifexited(status) || sys::wifsignaled(status) {
            return Ok(self.on_exit(tid, status));
        }
        if !sys::wifstopped(status) {
            return Ok(None);
        }
        if self.mode == Mode::Killing {
            // SIGKILL is on its way; a stop of an unknown id is a fork child or new thread
            // that kill(pid) does not reach.
            if !self.threads.contains_key(&tid) {
                let _ = sys::kill(tid, sys::SIGKILL);
            }
            return Ok(None);
        }
        let Some(t) = self.threads.get_mut(&tid) else {
            self.stats.early_stops += 1;
            self.early.insert(tid, status);
            return Ok(None);
        };
        let sig = sys::wstopsig(status);
        let event = sys::wptrace_event(status);
        let was_new = t.state == TState::NewPending;
        let was_interrupted = t.interrupted;
        let was_stepping = t.stepping;
        t.state = TState::Stopped;
        t.regs = None;
        t.interrupted = false;
        t.stepping = false;
        t.last_was_interrupt = false;

        if was_new {
            // The initial stop of an auto-attached thread. Debug registers are not inherited
            // by clone: install ours.
            let _ = self.apply_hw(tid);
            if self.mode == Mode::Running {
                self.restart(tid, 0);
            }
            return Ok(None);
        }
        match event {
            sys::PTRACE_EVENT_CLONE | sys::PTRACE_EVENT_FORK | sys::PTRACE_EVENT_VFORK => {
                self.on_spawn(tid, event)
            }
            sys::PTRACE_EVENT_EXEC => self.on_exec(tid),
            sys::PTRACE_EVENT_VFORK_DONE => {
                self.relift_after_vfork();
                self.after_internal(tid, 0);
                Ok(None)
            }
            sys::PTRACE_EVENT_STOP => {
                let t = self.threads.get_mut(&tid).expect("present");
                if is_stop_signal(sig) {
                    // Group-stop (job control). Keep it: restart with LISTEN.
                    t.group_stop = true;
                    if self.mode == Mode::Running {
                        self.restart(tid, 0);
                    } else {
                        self.after_internal(tid, 0);
                    }
                    return Ok(None);
                }
                // Interrupt stop, group-stop-ended notification, or a stale interrupt.
                if !was_interrupted {
                    t.group_stop = false;
                    self.stats.spurious_stops += 1;
                }
                let t = self.threads.get_mut(&tid).expect("present");
                t.last_was_interrupt = true;
                if was_stepping && self.mode == Mode::Stepping(tid) {
                    // The step did not execute: re-issue it.
                    self.singlestep(tid, 0);
                } else {
                    self.after_internal(tid, 0);
                }
                Ok(None)
            }
            0 => self.on_signal(tid, sig, was_stepping),
            _ => {
                self.after_internal(tid, 0);
                Ok(None)
            }
        }
    }

    fn on_exit(&mut self, tid: Tid, status: i32) -> Option<Ev> {
        let ev = if sys::wifexited(status) {
            StopEvent::Exited { code: sys::wexitstatus(status) }
        } else {
            StopEvent::Killed { sig: sys::wtermsig(status), core_dumped: sys::wcoredump(status) }
        };
        if tid == self.pid {
            self.threads.clear();
            // Exits of other threads collected in the same pass stay reportable, before
            // the process's own exit.
            self.queue.retain_thread_exits();
            self.early.clear();
            self.bps.clear();
            self.temp = None;
            self.mem = None;
            self.state = match ev {
                StopEvent::Exited { code } => ProcState::Exited(code),
                StopEvent::Killed { sig, .. } => ProcState::Killed(sig),
                _ => unreachable!(),
            };
            return Some(Ev::Public(ev));
        }
        if self.threads.remove(&tid).is_some() {
            self.queue.drop_thread(tid);
            if self.events.thread_events && self.mode != Mode::Killing {
                let code = if sys::wifexited(status) { sys::wexitstatus(status) } else { -sys::wtermsig(status) };
                return Some(Ev::Public(StopEvent::ThreadExited { tid, code }));
            }
            return None;
        }
        self.early.remove(&tid);
        None
    }

    fn on_spawn(&mut self, tid: Tid, event: i32) -> Result<Option<Ev>, Error> {
        let new = match sys::ptrace_geteventmsg(tid) {
            Ok(m) => m as Tid,
            Err(_) => return Ok(None),
        };
        if event == sys::PTRACE_EVENT_CLONE {
            self.threads.entry(new).or_insert_with(|| Thread::new(TState::NewPending));
            if let Some(st) = self.early.remove(&new) {
                self.dispatch(new, st)?;
            }
            if self.events.thread_events {
                return Ok(Some(Ev::Public(StopEvent::ThreadCreated { tid, new_tid: new })));
            }
            self.after_internal(tid, 0);
            return Ok(None);
        }
        let vfork = event == sys::PTRACE_EVENT_VFORK;
        self.release_child(new, vfork);
        if self.events.fork_events {
            return Ok(Some(Ev::Public(StopEvent::Forked { tid, child: new, vfork })));
        }
        self.after_internal(tid, 0);
        Ok(None)
    }

    /// Detaches a fork/vfork child (auto-attached by PTRACE_O_TRACEFORK) after removing our
    /// breakpoints from its memory. Following forked children as separate targets is a
    /// TODO; for now they run freely.
    fn release_child(&mut self, child: Tid, vfork: bool) {
        // Collect the child's initial stop.
        let mut stopped = false;
        if let Some(st) = self.early.remove(&child) {
            stopped = sys::wifstopped(st);
        } else {
            let end = Instant::now() + self.grace.max(Duration::from_secs(10));
            let mut bo = Backoff::new();
            loop {
                match sys::waitpid(child, sys::__WALL | sys::WNOHANG) {
                    Ok(Some((_, st))) => {
                        stopped = sys::wifstopped(st);
                        break;
                    }
                    Ok(None) if Instant::now() < end => bo.wait(end),
                    _ => break,
                }
            }
        }
        if !stopped {
            return;
        }
        let sites: Vec<(u64, u8)> = self.bps.sites().map(|s| (s.addr, s.orig)).collect();
        if vfork {
            // The child shares our memory: lift the breakpoints until VFORK_DONE.
            for &(a, o) in &sites {
                let _ = self.write_raw(a, &[o]);
            }
            self.vfork_lifted = !sites.is_empty();
        } else if !sites.is_empty() {
            if let Ok(f) = File::options().write(true).open(format!("/proc/{child}/mem")) {
                for &(a, o) in &sites {
                    let _ = f.write_all_at(&[o], a);
                }
            }
        }
        let _ = sys::ptrace_detach(child, 0);
    }

    fn relift_after_vfork(&mut self) {
        if self.vfork_lifted {
            self.vfork_lifted = false;
            let addrs: Vec<u64> = self.bps.sites().map(|s| s.addr).collect();
            for a in addrs {
                let _ = self.write_raw(a, &[INT3]);
            }
        }
    }

    fn on_exec(&mut self, tid: Tid) -> Result<Option<Ev>, Error> {
        let former = sys::ptrace_geteventmsg(tid).map(|m| m as Tid).unwrap_or(tid);
        // Only the exec'ing thread survives, now with the leader's id.
        let keep = self.threads.remove(&tid).unwrap_or_else(|| Thread::new(TState::Stopped));
        self.threads.clear();
        self.threads.insert(tid, keep);
        self.queue.clear();
        self.early.clear();
        // The old address space is gone, and the kernel flushes ptrace debug registers
        // on exec.
        self.bps.clear();
        self.temp = None;
        self.vfork_lifted = false;
        self.mem = None;
        if self.events.exec_events {
            return Ok(Some(Ev::Public(StopEvent::Exec { tid, former_tid: former })));
        }
        self.after_internal(tid, 0);
        Ok(None)
    }

    fn on_signal(&mut self, tid: Tid, sig: i32, was_stepping: bool) -> Result<Option<Ev>, Error> {
        let si = match sys::ptrace_getsiginfo(tid) {
            Ok(s) => s,
            Err(_) => return Ok(None), // killed meanwhile; the exit will be collected
        };
        if sig == sys::SIGTRAP {
            let pc = match self.regs(tid) {
                Ok(r) => r.rip,
                Err(_) => return Ok(None),
            };
            let site_before = pc > 0 && self.bps.has_site(pc - 1);
            let mut dr6 = 0;
            if trap_needs_dr6(si.si_code) {
                dr6 = sys::get_debugreg(tid, 6).unwrap_or(0);
                let _ = sys::set_debugreg(tid, 6, 0);
            }
            match classify_sigtrap(si.si_code, site_before, dr6, was_stepping, self.bps.hw_active_mask()) {
                TrapCause::Software => {
                    let addr = pc - 1;
                    self.set_pc(tid, addr)?;
                    let site = self.bps.site(addr).cloned().expect("site checked");
                    for &o in &site.owners {
                        self.bps.count_hit(o);
                    }
                    if let Some(&id) = site.owners.first() {
                        return Ok(Some(Ev::Public(StopEvent::Breakpoint { tid, id, addr })));
                    }
                    return Ok(Some(Ev::TempHit(tid, addr)));
                }
                TrapCause::Hardware(mask) => {
                    let i = mask.trailing_zeros() as usize;
                    let slot = self.bps.hw_slots()[i].expect("active slot");
                    self.bps.count_hit(slot.id);
                    return Ok(Some(Ev::Public(match slot.kind {
                        BpKind::Hardware | BpKind::Software => {
                            StopEvent::Breakpoint { tid, id: slot.id, addr: slot.addr }
                        }
                        BpKind::Watch { .. } => StopEvent::Watchpoint { tid, id: slot.id, addr: slot.addr, pc },
                    })));
                }
                TrapCause::Step => return Ok(Some(Ev::StepDone(tid))),
                TrapCause::StaleStep => {
                    self.stats.stale_traps += 1;
                    self.after_internal(tid, 0);
                    return Ok(None);
                }
                TrapCause::Genuine => {}
            }
        }
        if sig == sys::SIGCONT {
            for t in self.threads.values_mut() {
                t.group_stop = false;
            }
        }
        let act = self.policy.get(sig);
        let deliver = if act.pass { sig } else { 0 };
        let sync = is_synchronous(sig, si.si_code);
        if act.stop {
            if let Some(t) = self.threads.get_mut(&tid) {
                t.pending_sig = deliver;
                t.pending_sync = sync;
            }
            return Ok(Some(Ev::Public(StopEvent::Signal { tid, info: SignalInfo::from_raw(&si) })));
        }
        // Passed silently. During a user single step it is delivered with the step (which
        // then ends at the handler's first instruction); see after_internal_sig for
        // step-overs.
        self.after_internal_sig(tid, deliver, sync);
        Ok(None)
    }

    // -----------------------------------------------------------------------------------
    // Stopping everything
    // -----------------------------------------------------------------------------------

    fn unstopped(&self) -> Vec<Tid> {
        self.threads
            .iter()
            .filter(|(_, t)| matches!(t.state, TState::Running | TState::Listening | TState::NewPending))
            .map(|(&k, _)| k)
            .collect()
    }

    /// Interrupts every running thread and collects the stops; extra events go to the
    /// queue. Returns the threads that did not stop within the grace period.
    fn stop_all(&mut self) -> Result<Vec<Tid>, Error> {
        self.mode = Mode::Stopping;
        let end = Instant::now() + self.grace;
        // Collect the stops that already happened first: an interrupt sent to a thread that
        // is already trapped stays pending and causes an extra stop after its next restart.
        while let Ok(Some((tid, st))) = self.poll() {
            if let Some(ev) = self.dispatch(tid, st)? {
                self.queue.push(ev);
            }
        }
        if self.state != ProcState::Alive {
            return Ok(Vec::new());
        }
        for (&tid, t) in self.threads.iter_mut() {
            if matches!(t.state, TState::Running | TState::Listening) && !t.interrupted {
                // An error means the thread is exiting; its status will be collected.
                let _ = sys::ptrace_interrupt(tid);
                t.interrupted = true;
                self.stats.interrupts += 1;
            }
        }
        let left = self.collect_until_stopped(end)?;
        if !left.is_empty() || self.state != ProcState::Alive {
            return Ok(left);
        }
        self.flush_pending_traps(end)?;
        Ok(self.unstopped())
    }

    /// Polls until no thread is running (or `end`). In Stopping mode.
    fn collect_until_stopped(&mut self, end: Instant) -> Result<Vec<Tid>, Error> {
        let mut bo = Backoff::new();
        let mut last_check = Instant::now();
        loop {
            if self.state != ProcState::Alive {
                return Ok(Vec::new());
            }
            let pending = self.unstopped();
            if pending.is_empty() {
                return Ok(pending);
            }
            match self.poll() {
                Ok(Some((tid, st))) => {
                    bo.reset();
                    if let Some(ev) = self.dispatch(tid, st)? {
                        self.queue.push(ev);
                    }
                }
                Ok(None) => {
                    let now = Instant::now();
                    if now.duration_since(last_check) >= Duration::from_millis(20) {
                        last_check = now;
                        self.mark_zombies(&pending);
                    }
                    if now >= end {
                        return Ok(self.unstopped());
                    }
                    bo.wait(end);
                }
                Err(Errno::ECHILD) => {
                    let ev = self.vanished();
                    self.queue.push(ev);
                    return Ok(Vec::new());
                }
                Err(e) => return Err(Error::Sys { op: "waitpid", errno: e }),
            }
        }
    }

    /// Threads that will never report a stop: zombies (a leader that called
    /// `pthread_exit`), or ids that no longer exist.
    fn mark_zombies(&mut self, pending: &[Tid]) {
        for &tid in pending {
            match procfs::thread_state(self.pid, tid) {
                Some('Z') | Some('X') | None => {
                    if let Some(t) = self.threads.get_mut(&tid) {
                        t.state = TState::Zombie;
                        self.stats.zombies += 1;
                    }
                }
                _ => {}
            }
        }
    }

    /// A thread that reported an interrupt stop may have a SIGTRAP (breakpoint or step)
    /// queued behind it, with its pc already past the `int3`. Let each such thread take
    /// its SIGTRAP now, so the hit is reported (and the pc rewound) while the breakpoint
    /// table still matches; otherwise a later removal would turn it into a stray SIGTRAP.
    fn flush_pending_traps(&mut self, end: Instant) -> Result<(), Error> {
        let bit = 1u64 << (sys::SIGTRAP - 1);
        let cands: Vec<Tid> = self
            .threads
            .iter()
            .filter(|(_, t)| t.state == TState::Stopped && t.last_was_interrupt)
            .map(|(&k, _)| k)
            .collect();
        let mut any = false;
        for tid in cands {
            if procfs::thread_sigpnd(self.pid, tid).is_some_and(|m| m & bit != 0) {
                let t = self.threads.get_mut(&tid).expect("present");
                t.state = TState::Running;
                t.regs = None;
                let _ = sys::ptrace_cont(tid, 0);
                any = true;
                self.stats.trap_flushes += 1;
            }
        }
        if any {
            let end = end.max(Instant::now() + self.grace);
            self.collect_until_stopped(end)?;
        }
        Ok(())
    }

    /// Waits for the initial stops of new threads (so no thread is left running).
    fn settle(&mut self) -> Result<(), Error> {
        if self.state == ProcState::Alive && !self.unstopped().is_empty() {
            self.mode = Mode::Stopping;
            let end = Instant::now() + self.grace;
            // Anything not new that runs (should not happen) is interrupted too.
            self.stop_all_inner(end)?;
        }
        self.mode = Mode::Idle;
        Ok(())
    }

    fn stop_all_inner(&mut self, end: Instant) -> Result<(), Error> {
        for (&tid, t) in self.threads.iter_mut() {
            if matches!(t.state, TState::Running | TState::Listening) && !t.interrupted {
                let _ = sys::ptrace_interrupt(tid);
                t.interrupted = true;
            }
        }
        self.collect_until_stopped(end)?;
        Ok(())
    }

    // -----------------------------------------------------------------------------------
    // Running
    // -----------------------------------------------------------------------------------

    /// Pops the next queued event that is still meaningful.
    fn next_queued(&mut self) -> Option<Ev> {
        while let Some(ev) = self.queue.pop() {
            match ev {
                Ev::TempHit(_, a) if self.temp != Some(a) => continue,
                Ev::StepDone(_) => continue,
                Ev::Public(StopEvent::DeadlineExpired { .. }) => return Some(ev),
                Ev::Public(ref p) => {
                    if let Some(t) = p.tid() {
                        if !self.threads.contains_key(&t) && !matches!(p, StopEvent::ThreadExited { .. }) {
                            continue;
                        }
                    }
                    return Some(ev);
                }
                _ => return Some(ev),
            }
        }
        None
    }

    /// If the process is gone: the next event to report (queued thread exits, then the
    /// process exit, which callers push to the queue when they collect it).
    fn exit_event(&mut self) -> Option<Ev> {
        let synth = match self.state {
            ProcState::Alive | ProcState::Detached => return None,
            ProcState::Exited(code) => Ev::Public(StopEvent::Exited { code }),
            ProcState::Killed(sig) => Ev::Public(StopEvent::Killed { sig, core_dumped: false }),
        };
        Some(self.next_queued().unwrap_or(synth))
    }

    /// Resumes every thread until an event or the deadline. Returns internal events too.
    fn resume_ev(&mut self, deadline: Instant) -> Result<Ev, Error> {
        if let Some(ev) = self.next_queued() {
            return Ok(ev);
        }
        self.check_alive()?;
        // Step every thread that sits on a breakpoint site over it, one at a time, while
        // the others stay stopped (so none can run through the lifted site).
        let tids: Vec<Tid> =
            self.threads.iter().filter(|(_, t)| t.state == TState::Stopped).map(|(&k, _)| k).collect();
        for tid in tids {
            if !self.threads.get(&tid).is_some_and(|t| t.state == TState::Stopped) {
                continue;
            }
            let pc = match self.regs(tid) {
                Ok(r) => r.rip,
                Err(_) => continue,
            };
            if self.bps.has_site(pc) {
                let ev = self.step_over_site(tid, deadline)?;
                if self.state != ProcState::Alive {
                    // `ev` came from exit_event: the next of the final events.
                    self.mode = Mode::Idle;
                    return Ok(ev);
                }
                match ev {
                    Ev::StepDone(_) => {}
                    other => self.queue.push(other),
                }
            }
        }
        if let Some(ev) = self.next_queued() {
            return Ok(ev);
        }
        self.mode = Mode::Running;
        let tids: Vec<Tid> = self.threads.keys().copied().collect();
        for tid in tids {
            self.restart(tid, 0);
        }
        self.run_until_event(deadline)
    }

    fn run_until_event(&mut self, deadline: Instant) -> Result<Ev, Error> {
        let mut bo = Backoff::new();
        let mut first: Option<Ev> = None;
        let mut last_check = Instant::now();
        loop {
            match self.poll() {
                Ok(Some((tid, st))) => {
                    bo.reset();
                    if let Some(ev) = self.dispatch(tid, st)? {
                        first = Some(ev);
                        break;
                    }
                }
                Ok(None) => {
                    let now = Instant::now();
                    if now >= deadline || self.interrupted() {
                        break;
                    }
                    if now.duration_since(last_check) >= Duration::from_millis(200) {
                        // A thread waiting for its initial stop that is gone.
                        last_check = now;
                        let pending: Vec<Tid> = self
                            .threads
                            .iter()
                            .filter(|(_, t)| t.state == TState::NewPending)
                            .map(|(&k, _)| k)
                            .collect();
                        if !pending.is_empty() {
                            self.mark_zombies(&pending);
                        }
                    }
                    bo.wait(deadline);
                }
                Err(Errno::ECHILD) => {
                    first = Some(self.vanished());
                    break;
                }
                Err(e) => return Err(Error::Sys { op: "waitpid", errno: e }),
            }
        }
        if let Some(ev) = first {
            self.queue.push(ev);
        }
        if let Some(e) = self.exit_event() {
            self.mode = Mode::Idle;
            return Ok(e);
        }
        let unresponsive = self.stop_all()?;
        self.mode = Mode::Idle;
        if let Some(e) = self.exit_event() {
            return Ok(e);
        }
        Ok(self.next_queued().unwrap_or(Ev::Public(StopEvent::DeadlineExpired { unresponsive })))
    }

    pub(crate) fn resume(&mut self, deadline: Instant) -> Result<StopEvent, Error> {
        loop {
            match self.resume_ev(deadline) {
                Ok(Ev::Public(e)) => return Ok(e),
                Ok(_) => continue,
                Err(e) => return self.death_or(e),
            }
        }
    }

    /// An operation failed. If that is because the process is dying (killed from outside
    /// while stopped: its memory and threads vanish under us), collect and report its exit
    /// instead of the error.
    fn death_or(&mut self, err: Error) -> Result<StopEvent, Error> {
        if matches!(err, Error::ProcessGone) && self.state != ProcState::Alive {
            // Called on a process already known to be gone.
            return Err(err);
        }
        if self.state == ProcState::Alive {
            self.mode = Mode::Stopping;
            let end = Instant::now() + self.grace;
            let mut bo = Backoff::new();
            while self.state == ProcState::Alive && Instant::now() < end {
                match self.poll() {
                    Ok(Some((tid, st))) => {
                        bo.reset();
                        if let Ok(Some(ev)) = self.dispatch(tid, st) {
                            self.queue.push(ev);
                        }
                    }
                    Ok(None) => bo.wait(end),
                    Err(_) => break,
                }
            }
            self.mode = Mode::Idle;
        }
        match self.exit_event() {
            Some(Ev::Public(e)) => Ok(e),
            _ => Err(err),
        }
    }

    /// Single-steps `tid` with everything else stopped, delivering `sig` (0: the thread's
    /// pending signal, if any).
    fn step_thread(&mut self, tid: Tid, deadline: Instant, sig: i32) -> Result<Ev, Error> {
        self.mode = Mode::Stepping(tid);
        self.singlestep(tid, sig);
        let mut bo = Backoff::new();
        let result = loop {
            if let Some(e) = self.exit_event() {
                break e;
            }
            match self.poll() {
                Ok(Some((p, st))) => {
                    bo.reset();
                    if let Some(ev) = self.dispatch(p, st)? {
                        if matches!(&ev, Ev::Public(e) if e.is_exit()) {
                            self.queue.push(ev);
                            continue; // reported through exit_event, after queued exits
                        }
                        let mine = match &ev {
                            Ev::StepDone(t) | Ev::TempHit(t, _) => *t == tid,
                            Ev::Public(e) => e.tid() == Some(tid),
                        };
                        if mine {
                            break ev;
                        }
                        self.queue.push(ev);
                    }
                }
                Ok(None) => {
                    if Instant::now() >= deadline || self.interrupted() {
                        // Stop the stepping thread (it may be blocked in a system call).
                        self.mode = Mode::Stopping;
                        let end = Instant::now() + self.grace;
                        self.stop_all_inner(end)?;
                        if let Some(e) = self.exit_event() {
                            break e;
                        }
                        if let Some(ev) = self.queue.take_thread(tid) {
                            break ev;
                        }
                        break Ev::Public(StopEvent::DeadlineExpired { unresponsive: self.unstopped() });
                    }
                    bo.wait(deadline);
                }
                Err(Errno::ECHILD) => break self.vanished(),
                Err(e) => return Err(Error::Sys { op: "waitpid", errno: e }),
            }
        };
        if let Some(t) = self.threads.get_mut(&tid) {
            t.stepping = false;
        }
        self.settle()?;
        Ok(result)
    }

    /// Steps `tid`, which sits on a breakpoint site, over it: lift the `int3`, step with
    /// the other threads stopped, put the `int3` back.
    fn step_over_site(&mut self, tid: Tid, deadline: Instant) -> Result<Ev, Error> {
        let pc = self.regs(tid)?.rip;
        let orig = self.bps.site(pc).map(|s| s.orig).ok_or(Error::InvalidArgument("no site"))?;
        self.stats.step_overs += 1;
        // A pending fault of this instruction goes with the step (into its handler, or the
        // process dies); an asynchronous signal is delivered after the step-over, so that a
        // handler's return does not hit this breakpoint a second time.
        let t = self.threads.get_mut(&tid).expect("stopped");
        let (p, sync) = (std::mem::take(&mut t.pending_sig), t.pending_sync);
        t.pending_sync = false;
        let step_sig = if sync { p } else { 0 };
        if p != 0 && !sync {
            t.deferred.insert(0, p);
        }
        self.write_raw(pc, &[orig])?;
        self.stepping_over = true;
        let r = self.step_thread(tid, deadline, step_sig);
        self.stepping_over = false;
        if self.state == ProcState::Alive && self.bps.has_site(pc) && !self.vfork_lifted {
            let _ = self.write_raw(pc, &[INT3]);
        }
        r
    }

    pub(crate) fn step(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.stopped_thread(tid)?;
        if let Some(Ev::Public(e)) = self.queue.take_thread(tid) {
            return Ok(e);
        }
        let pc = self.regs(tid)?.rip;
        let ev = if self.bps.has_site(pc) { self.step_over_site(tid, deadline) } else { self.step_thread(tid, deadline, 0) };
        let ev = match ev {
            Ok(ev) => ev,
            Err(e) => return self.death_or(e),
        };
        Ok(match ev {
            Ev::Public(e) => e,
            Ev::StepDone(t) | Ev::TempHit(t, _) => StopEvent::Step { tid: t },
        })
    }

    /// Runs `tid` alone (every other thread stays stopped) until it stops: a breakpoint,
    /// a watchpoint, a reported signal, the process's exit, or the deadline (or the
    /// interrupt flag). The thread's pending signal is not delivered: it is kept, with its
    /// deferred signals, for the next ordinary resume, and a signal the run itself
    /// raises (a fault) is not kept: the caller is expected to restore the registers it
    /// changed (an inferior function call). Events of other threads queued before stay
    /// queued.
    pub(crate) fn run_alone(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.stopped_thread(tid)?;
        // Events of this thread queued at an earlier stop are put back afterwards.
        let mut mine = Vec::new();
        while let Some(e) = self.queue.take_thread(tid) {
            mine.push(e);
        }
        let t = self.threads.get_mut(&tid).expect("stopped");
        let saved = (std::mem::take(&mut t.pending_sig), std::mem::take(&mut t.pending_sync), std::mem::take(&mut t.deferred), std::mem::take(&mut t.group_stop));
        let r = self.alone(tid, deadline);
        if let Some(t) = self.threads.get_mut(&tid) {
            t.pending_sig = saved.0;
            t.pending_sync = saved.1;
            t.deferred = saved.2;
            t.group_stop = saved.3;
        }
        if self.state == ProcState::Alive {
            for e in mine.into_iter().rev() {
                self.queue.push_front(e);
            }
        }
        let ev = match r {
            Ok(ev) => ev,
            Err(e) => return self.death_or(e),
        };
        Ok(match ev {
            Ev::Public(e) => e,
            Ev::StepDone(t) | Ev::TempHit(t, _) => StopEvent::Step { tid: t },
        })
    }

    fn alone(&mut self, tid: Tid, deadline: Instant) -> Result<Ev, Error> {
        self.mode = Mode::Alone(tid);
        self.restart(tid, 0);
        let mut bo = Backoff::new();
        let result = loop {
            if let Some(e) = self.exit_event() {
                break e;
            }
            match self.poll() {
                Ok(Some((p, st))) => {
                    bo.reset();
                    if let Some(ev) = self.dispatch(p, st)? {
                        if matches!(&ev, Ev::Public(e) if e.is_exit()) {
                            self.queue.push(ev);
                            continue; // reported through exit_event, after queued exits
                        }
                        let ours = match &ev {
                            Ev::StepDone(t) | Ev::TempHit(t, _) => *t == tid,
                            Ev::Public(e) => e.tid() == Some(tid),
                        };
                        if ours {
                            break ev;
                        }
                        self.queue.push(ev);
                    }
                }
                Ok(None) => {
                    if Instant::now() >= deadline || self.interrupted() {
                        // Stop the thread (it may be blocked in a system call).
                        self.mode = Mode::Stopping;
                        let end = Instant::now() + self.grace;
                        self.stop_all_inner(end)?;
                        if let Some(e) = self.exit_event() {
                            break e;
                        }
                        if let Some(ev) = self.queue.take_thread(tid) {
                            break ev;
                        }
                        break Ev::Public(StopEvent::DeadlineExpired { unresponsive: self.unstopped() });
                    }
                    bo.wait(deadline);
                }
                Err(Errno::ECHILD) => break self.vanished(),
                Err(e) => return Err(Error::Sys { op: "waitpid", errno: e }),
            }
        };
        self.settle()?;
        Ok(result)
    }

    /// Steps one instruction, but runs a `call` to completion: a temporary breakpoint at
    /// the return address, then all threads resume until this thread reaches it in the
    /// same frame (or anything else is reported).
    pub(crate) fn step_over_call(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.stopped_thread(tid)?;
        if let Some(Ev::Public(e)) = self.queue.take_thread(tid) {
            return Ok(e);
        }
        let regs = self.regs(tid)?;
        let pc = regs.rip;
        let code = self.read_memory(pc, ldb_x86::MAX_LEN)?;
        let avail = code.unreadable.first().map_or(code.data.len(), |r| (r.0 - pc) as usize);
        let insn = match ldb_x86::decode(&code.data[..avail], 0) {
            Ok(i) => i,
            Err(_) => return self.step(tid, deadline),
        };
        match ldb_x86::flow(insn, pc) {
            ldb_x86::Flow::Call(_) | ldb_x86::Flow::CallIndirect(_) | ldb_x86::Flow::CallFar(_) => {}
            _ => return self.step(tid, deadline),
        }
        let ret = ldb_x86::flow::next_address(insn, pc);
        let sp0 = regs.rsp;
        self.set_temp(ret)?;
        let result = loop {
            match self.resume_ev(deadline) {
                Err(e) => break Err(e),
                Ok(Ev::TempHit(t, a)) if a == ret => {
                    if t == tid && self.regs(t).map(|r| r.rsp >= sp0).unwrap_or(true) {
                        break Ok(StopEvent::Step { tid });
                    }
                    // Another thread, or a deeper recursive frame: keep going.
                }
                Ok(Ev::Public(e)) => break Ok(e),
                Ok(_) => {}
            }
        };
        self.clear_temp();
        result
    }

    // -----------------------------------------------------------------------------------
    // Signals
    // -----------------------------------------------------------------------------------

    pub(crate) fn set_signal_action(&mut self, sig: i32, a: SignalAction) -> Result<(), Error> {
        if self.policy.set(sig, a) {
            Ok(())
        } else {
            Err(Error::InvalidArgument("signal number"))
        }
    }

    pub(crate) fn signal_action(&self, sig: i32) -> SignalAction {
        self.policy.get(sig)
    }

    pub(crate) fn set_pending_signal(&mut self, tid: Tid, sig: i32) -> Result<(), Error> {
        self.stopped_thread(tid)?;
        if !(0..=64).contains(&sig) {
            return Err(Error::InvalidArgument("signal number"));
        }
        let t = self.threads.get_mut(&tid).expect("checked");
        t.pending_sig = sig;
        t.pending_sync = false;
        if sig == 0 {
            t.deferred.clear();
        }
        Ok(())
    }

    pub(crate) fn pending_signal(&self, tid: Tid) -> Result<i32, Error> {
        Ok(self.threads.get(&tid).ok_or(Error::NoSuchThread(tid))?.pending_sig)
    }

    // -----------------------------------------------------------------------------------
    // Teardown
    // -----------------------------------------------------------------------------------

    /// SIGKILL and reap. Idempotent.
    pub(crate) fn kill(&mut self) -> Result<(), Error> {
        if self.state != ProcState::Alive {
            return Ok(());
        }
        self.mode = Mode::Killing;
        let _ = sys::kill(self.pid, sys::SIGKILL);
        let end = Instant::now() + KILL_TIMEOUT;
        let mut bo = Backoff::new();
        while self.state == ProcState::Alive {
            match self.poll() {
                Ok(Some((tid, st))) => {
                    bo.reset();
                    let _ = self.dispatch(tid, st);
                }
                Ok(None) => {
                    if Instant::now() >= end {
                        break;
                    }
                    bo.wait(end);
                }
                Err(_) => break,
            }
        }
        if self.state == ProcState::Alive {
            self.state = ProcState::Killed(sys::SIGKILL);
        }
        // Reap whatever else is ours (detached children are not).
        while let Ok(Some(_)) = self.poll() {}
        self.threads.clear();
        self.queue.clear();
        self.mode = Mode::Idle;
        Ok(())
    }

    /// Removes every breakpoint and detaches every thread, delivering pending signals.
    pub(crate) fn detach(&mut self) -> Result<(), Error> {
        if self.state != ProcState::Alive {
            return Ok(());
        }
        // Threads that did not stop earlier: try once more.
        if !self.unstopped().is_empty() {
            let end = Instant::now() + self.grace;
            self.mode = Mode::Stopping;
            self.stop_all_inner(end)?;
        }
        let sites: Vec<(u64, u8)> = self.bps.sites().map(|s| (s.addr, s.orig)).collect();
        for (a, o) in sites {
            let _ = self.write_raw(a, &[o]);
        }
        self.bps.clear();
        self.temp = None;
        let tids: Vec<Tid> = self.threads.keys().copied().collect();
        for tid in tids {
            let t = self.threads[&tid].clone();
            if t.state == TState::Stopped || t.state == TState::Listening {
                let _ = sys::set_debugreg(tid, 7, 0);
                let mut sig = t.pending_sig;
                for &s in &t.deferred {
                    if sig == 0 {
                        sig = s;
                    } else {
                        let _ = sys::tgkill(self.pid, tid, s);
                    }
                }
                let _ = sys::ptrace_detach(tid, sig);
            }
        }
        self.threads.clear();
        self.queue.clear();
        self.mem = None;
        self.state = ProcState::Detached;
        self.mode = Mode::Idle;
        Ok(())
    }

    /// Last-resort cleanup (a panic on the tracer thread): kill a launched process,
    /// detach an attached one.
    pub(crate) fn emergency_cleanup(&mut self) {
        if self.launched {
            let _ = self.kill();
        } else {
            let _ = self.detach();
        }
    }

    pub(crate) fn queued(&self) -> usize {
        self.queue.len()
    }
}

fn cstring(s: &OsStr) -> Result<CString, Error> {
    CString::new(s.as_bytes()).map_err(|_| Error::InvalidArgument("NUL byte in a string"))
}

/// The program path: as given if it contains a `/`, else searched in `PATH`.
fn resolve_program(p: &Path) -> Result<PathBuf, Error> {
    if p.as_os_str().as_bytes().contains(&b'/') {
        return Ok(p.to_path_buf());
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let cand = dir.join(p);
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    Err(Error::Spawn(Errno(2)))
}

/// Reaps one child (used only on launch failure paths).
fn reap_blocking(pid: Tid, timeout: Duration) {
    let end = Instant::now() + timeout;
    let mut bo = Backoff::new();
    loop {
        match sys::waitpid(pid, sys::__WALL | sys::WNOHANG) {
            Ok(Some((_, st))) if sys::wifexited(st) || sys::wifsignaled(st) => return,
            Ok(Some(_)) => {
                let _ = sys::kill(pid, sys::SIGKILL);
            }
            Ok(None) if Instant::now() < end => bo.wait(end),
            _ => return,
        }
    }
}
