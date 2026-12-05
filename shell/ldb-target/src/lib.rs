//! The ptrace backend: controls one Linux x86-64 process (the inferior) and all its
//! threads, in the all-stop model the PRD requires (section 4): whenever a call returns,
//! every thread of the inferior is stopped (or the process is gone), and no call blocks
//! past its deadline.
//!
//! ```no_run
//! use ldb_target::{LaunchOptions, StopEvent, Target};
//! use std::time::{Duration, Instant};
//! let mut t = Target::launch(LaunchOptions::new("/usr/bin/true")).unwrap();
//! match t.resume(Instant::now() + Duration::from_secs(5)).unwrap() {
//!     StopEvent::Exited { code } => assert_eq!(code, 0),
//!     other => panic!("{other:?}"),
//! }
//! ```
//!
//! # Structure
//!
//! A `Target` is a handle to a dedicated tracer thread: Linux accepts ptrace requests for
//! a tracee only from the thread that attached it, and that thread's
//! `waitpid(-1, __WALL | __WNOTHREAD)` then sees exactly this target's threads and
//! children, never another target's or the host program's own children. Each method sends
//! a closure to the tracer thread and waits for its answer (bounded by the deadline plus a
//! margin for run calls).
//!
//! - `model`: pure bookkeeping (breakpoint table, debug-register encoding, event queue,
//!   signal policy, SIGTRAP classification). No I/O; movable to the verified core.
//! - `procfs`: `/proc` parsers (pure) and readers.
//! - `engine`: the system-call-driving state machine on the tracer thread.
//!
//! This crate contains no `unsafe` code; every system call goes through `ldb-sys`.

use std::ffi::OsString;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod engine;
pub mod model;
pub mod procfs;

pub use ldb_sys::{Errno, SigInfo, UserFpRegs as FpRegs, UserRegs as Regs};
pub use model::{
    BpId, BpKind, BreakpointInfo, HwError, SignalAction, SignalInfo, SignalPolicy, StopEvent, Tid, WatchKind,
};
pub use procfs::{MapEntry, ThreadInfo};

use engine::Engine;

/// Longest single memory read.
pub const MAX_READ: usize = 256 << 20;

/// How long a non-run call may take before the tracer thread is considered hung.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// Errors of target operations.
#[derive(Debug)]
pub enum Error {
    /// A system call failed.
    Sys { op: &'static str, errno: Errno },
    Io(std::io::Error),
    /// The program could not be started (`execve` or path lookup failed).
    Spawn(Errno),
    NoSuchThread(Tid),
    /// The thread is not stopped (it did not respond to the last stop request).
    ThreadRunning(Tid),
    NoSuchBreakpoint(BpId),
    /// A debug-register breakpoint or watchpoint was refused.
    Hardware(HwError),
    /// Memory at this address cannot be read or written.
    Unwritable(u64),
    InvalidArgument(&'static str),
    /// The process has exited, was killed, or was detached.
    ProcessGone,
    /// The tracer thread is gone (it panicked); the target is unusable.
    TracerGone,
    /// The tracer thread did not answer in time.
    TracerHung,
    Timeout(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Sys { op, errno } => write!(f, "{op}: {errno}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::Spawn(e) => write!(f, "cannot start the program: {e}"),
            Error::NoSuchThread(t) => write!(f, "no thread {t}"),
            Error::ThreadRunning(t) => write!(f, "thread {t} is not stopped"),
            Error::NoSuchBreakpoint(b) => write!(f, "no breakpoint {}", b.0),
            Error::Hardware(e) => write!(f, "hardware breakpoint refused: {e:?}"),
            Error::Unwritable(a) => write!(f, "memory at {a:#x} is not accessible"),
            Error::InvalidArgument(s) => write!(f, "invalid argument: {s}"),
            Error::ProcessGone => write!(f, "the process is gone"),
            Error::TracerGone => write!(f, "the tracer thread is gone"),
            Error::TracerHung => write!(f, "the tracer thread did not answer"),
            Error::Timeout(s) => write!(f, "timed out: {s}"),
        }
    }
}

impl std::error::Error for Error {}

/// Where a standard stream of the inferior goes.
#[derive(Debug, Default)]
pub enum Stdio {
    /// The debugger's own.
    #[default]
    Inherit,
    /// `/dev/null`.
    Null,
    /// This descriptor (a file, a pipe end, ...).
    Fd(OwnedFd),
}

/// Which process events stop the target and are reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventOptions {
    /// Report `ThreadCreated` and `ThreadExited` (default: off; threads are still followed).
    pub thread_events: bool,
    /// Report `Forked` (default: on).
    pub fork_events: bool,
    /// Report `Exec` (default: on).
    pub exec_events: bool,
}

impl Default for EventOptions {
    fn default() -> EventOptions {
        EventOptions { thread_events: false, fork_events: true, exec_events: true }
    }
}

/// How to start a program.
#[derive(Debug, Default)]
pub struct LaunchOptions {
    /// The executable; searched in `PATH` if it contains no `/`.
    pub program: PathBuf,
    /// `argv[0]` (default: `program` as given).
    pub argv0: Option<OsString>,
    /// `argv[1..]`.
    pub args: Vec<OsString>,
    /// The environment (default: the debugger's).
    pub env: Option<Vec<(OsString, OsString)>>,
    pub cwd: Option<PathBuf>,
    /// Leave address-space randomisation on (default: off, as debuggers usually do, so
    /// addresses are reproducible).
    pub aslr: bool,
    pub stdin: Stdio,
    pub stdout: Stdio,
    pub stderr: Stdio,
    pub events: EventOptions,
}

impl LaunchOptions {
    pub fn new(program: impl Into<PathBuf>) -> LaunchOptions {
        LaunchOptions { program: program.into(), ..Default::default() }
    }

    pub fn arg(mut self, a: impl Into<OsString>) -> LaunchOptions {
        self.args.push(a.into());
        self
    }
}

/// The result of a memory read: `data` has the requested length; bytes in `unreadable`
/// ranges (`[start, end)`, sorted, page-granular) are zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemRead {
    pub data: Vec<u8>,
    pub unreadable: Vec<(u64, u64)>,
}

impl MemRead {
    pub fn is_complete(&self) -> bool {
        self.unreadable.is_empty()
    }
}

/// The process's state as the debugger last saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcState {
    Alive,
    Exited(i32),
    Killed(i32),
    Detached,
}

/// Counters of the engine's internal paths, for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// PTRACE_INTERRUPT requests sent to stop running threads.
    pub interrupts: u64,
    /// Threads whose queued SIGTRAP was collected after an interrupt stop.
    pub trap_flushes: u64,
    /// Interrupt stops nobody waited for (an interrupt that raced with another stop).
    pub spurious_stops: u64,
    /// Single-step or debug-register traps nobody asked for, swallowed.
    pub stale_traps: u64,
    /// Stops of new threads seen before their creator's clone event.
    pub early_stops: u64,
    /// Breakpoint step-overs.
    pub step_overs: u64,
    /// Threads found to be zombies while stopping.
    pub zombies: u64,
    /// Asynchronous signals held back during a breakpoint step-over.
    pub deferred_signals: u64,
}

type Job = Box<dyn FnOnce(&mut Engine) + Send>;

/// A traced process. Dropping it kills a launched process and detaches an attached one
/// (after removing breakpoints).
pub struct Target {
    pid: Tid,
    launched: bool,
    interrupt: Arc<AtomicBool>,
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    finished: bool,
}

enum Init {
    Launch(LaunchOptions),
    Attach(Tid, EventOptions),
}

impl Target {
    /// Starts a program, stopped at its first instruction after `execve` (the dynamic
    /// loader's entry, or the program's for a static executable).
    pub fn launch(opts: LaunchOptions) -> Result<Target, Error> {
        Target::start(Init::Launch(opts))
    }

    /// Attaches to a running process and all its threads, and stops them.
    pub fn attach(pid: Tid) -> Result<Target, Error> {
        Target::start(Init::Attach(pid, EventOptions::default()))
    }

    pub fn attach_with(pid: Tid, events: EventOptions) -> Result<Target, Error> {
        Target::start(Init::Attach(pid, events))
    }

    fn start(init: Init) -> Result<Target, Error> {
        let launched = matches!(init, Init::Launch(_));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<Tid, Error>>(1);
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let interrupt = Arc::new(AtomicBool::new(false));
        let flag = interrupt.clone();
        let thread = std::thread::Builder::new()
            .name("ldb-tracer".into())
            .spawn(move || tracer_main(init, ready_tx, jobs_rx, flag))
            .map_err(Error::Io)?;
        match ready_rx.recv() {
            Ok(Ok(pid)) => {
                Ok(Target { pid, launched, interrupt, jobs: Some(jobs_tx), thread: Some(thread), finished: false })
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(Error::TracerGone)
            }
        }
    }

    /// Runs `f` on the tracer thread.
    fn call<R: Send + 'static>(
        &self,
        timeout: Duration,
        f: impl FnOnce(&mut Engine) -> R + Send + 'static,
    ) -> Result<R, Error> {
        let jobs = self.jobs.as_ref().ok_or(Error::ProcessGone)?;
        let (tx, rx) = mpsc::sync_channel(1);
        jobs.send(Box::new(move |e: &mut Engine| {
            let _ = tx.send(f(e));
        }))
        .map_err(|_| Error::TracerGone)?;
        // Most answers come within microseconds; waking a thread blocked on a channel
        // costs tens of them on some hosts (55 us a round trip on WSL2, against 4 when
        // both threads spin). Spin a little before blocking.
        let spin_end = Instant::now() + SPIN;
        loop {
            match rx.try_recv() {
                Ok(r) => return Ok(r),
                Err(mpsc::TryRecvError::Disconnected) => return Err(Error::TracerGone),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if Instant::now() >= spin_end {
                break;
            }
            std::hint::spin_loop();
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => Ok(r),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::TracerHung),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::TracerGone),
        }
    }

    fn call_r<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Engine) -> Result<R, Error> + Send + 'static,
    ) -> Result<R, Error> {
        self.call(CALL_TIMEOUT, f)?
    }

    fn run_timeout(deadline: Instant) -> Duration {
        deadline.saturating_duration_since(Instant::now()) + CALL_TIMEOUT
    }

    /// The process id.
    pub fn pid(&self) -> Tid {
        self.pid
    }

    /// Whether the debugger started the process (rather than attaching to it).
    pub fn launched(&self) -> bool {
        self.launched
    }

    /// The interrupt flag of this target. While it is set, run calls (`resume`, `step`,
    /// `step_over_call`) end as if their deadline had passed: every thread is stopped and
    /// `DeadlineExpired` is returned, within about a millisecond of the flag being set
    /// (plus the stop grace). It can be set from any thread, including while a run call is
    /// in progress on another; the target never clears it, the caller does (before the
    /// next run).
    pub fn interrupt_flag(&self) -> Arc<AtomicBool> {
        self.interrupt.clone()
    }

    /// Resumes all threads until a stop event or `deadline`. Signals reported earlier are
    /// delivered per the policy (or as overridden with `set_pending_signal`). If events
    /// from several threads were collected at the last stop, the next one is returned
    /// without running.
    pub fn resume(&mut self, deadline: Instant) -> Result<StopEvent, Error> {
        self.call(Self::run_timeout(deadline), move |e| e.resume(deadline))?
    }

    /// `resume`, and with a breakpoint event the registers of the thread that hit it, in
    /// one call to the tracer thread (the engine has them already: it rewound the pc).
    /// For probes, where each hit costs a round trip to the tracer thread.
    pub fn resume_regs(&mut self, deadline: Instant) -> Result<(StopEvent, Option<Regs>), Error> {
        self.call(Self::run_timeout(deadline), move |e| {
            let ev = e.resume(deadline)?;
            let regs = match &ev {
                StopEvent::Breakpoint { tid, .. } => e.regs(*tid).ok(),
                _ => None,
            };
            Ok((ev, regs))
        })?
    }

    /// Single-steps one thread; the others stay stopped.
    pub fn step(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.call(Self::run_timeout(deadline), move |e| e.step(tid, deadline))?
    }

    /// Steps one instruction of `tid`; a call instruction is run to its return (all
    /// threads run meanwhile). Reports `Step` when done, or whatever stopped it first.
    pub fn step_over_call(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.call(Self::run_timeout(deadline), move |e| e.step_over_call(tid, deadline))?
    }

    /// Runs one thread while every other thread stays stopped, until it stops (a
    /// breakpoint, a watchpoint, a reported signal, the process's exit) or the deadline
    /// (or the interrupt flag) passes. Its pending signal is neither delivered nor lost:
    /// it is kept for the next `resume`; a signal the run itself raises is not kept. For
    /// calling functions in the target: the caller sets the registers before and restores
    /// them after.
    pub fn run_alone(&mut self, tid: Tid, deadline: Instant) -> Result<StopEvent, Error> {
        self.call(Self::run_timeout(deadline), move |e| e.run_alone(tid, deadline))?
    }

    /// A software (`int3`) breakpoint.
    pub fn insert_breakpoint(&mut self, addr: u64) -> Result<BpId, Error> {
        self.call_r(move |e| e.insert_breakpoint(addr))
    }

    /// A debug-register instruction breakpoint (4 slots shared with watchpoints).
    pub fn insert_hw_breakpoint(&mut self, addr: u64) -> Result<BpId, Error> {
        self.call_r(move |e| e.insert_hardware(addr, BpKind::Hardware))
    }

    /// A debug-register watchpoint of `len` (1, 2, 4, 8) bytes at `addr` (aligned to `len`).
    pub fn insert_watchpoint(&mut self, addr: u64, len: u8, kind: WatchKind) -> Result<BpId, Error> {
        self.call_r(move |e| e.insert_hardware(addr, BpKind::Watch { len, kind }))
    }

    pub fn remove_breakpoint(&mut self, id: BpId) -> Result<(), Error> {
        self.call_r(move |e| e.remove_breakpoint(id))
    }

    pub fn breakpoints(&self) -> Result<Vec<BreakpointInfo>, Error> {
        self.call(CALL_TIMEOUT, |e| e.breakpoints())
    }

    /// Reads memory; breakpoint bytes show the original contents.
    pub fn read_memory(&self, addr: u64, len: usize) -> Result<MemRead, Error> {
        self.call_r(move |e| e.read_memory(addr, len))
    }

    /// Writes memory, including read-only pages such as code. Bytes under breakpoints
    /// update the saved original bytes; the breakpoints stay.
    pub fn write_memory(&mut self, addr: u64, data: &[u8]) -> Result<(), Error> {
        let data = data.to_vec();
        self.call_r(move |e| e.write_memory(addr, &data))
    }

    pub fn regs(&self, tid: Tid) -> Result<Regs, Error> {
        self.call_r(move |e| e.regs(tid))
    }

    pub fn set_regs(&mut self, tid: Tid, regs: &Regs) -> Result<(), Error> {
        let r = *regs;
        self.call_r(move |e| e.set_regs(tid, &r))
    }

    pub fn fpregs(&self, tid: Tid) -> Result<FpRegs, Error> {
        self.call_r(move |e| e.fpregs(tid))
    }

    pub fn set_fpregs(&mut self, tid: Tid, regs: &FpRegs) -> Result<(), Error> {
        let r = *regs;
        self.call_r(move |e| e.set_fpregs(tid, &r))
    }

    /// The XSAVE area, raw (`NT_X86_XSTATE`).
    pub fn xstate(&self, tid: Tid) -> Result<Vec<u8>, Error> {
        self.call_r(move |e| e.xstate(tid))
    }

    pub fn set_xstate(&mut self, tid: Tid, area: &[u8]) -> Result<(), Error> {
        let a = area.to_vec();
        self.call_r(move |e| e.set_xstate(tid, &a))
    }

    /// Debug register `n` (0-7) of a thread.
    pub fn debug_reg(&self, tid: Tid, n: usize) -> Result<u64, Error> {
        self.call_r(move |e| e.debug_reg(tid, n))
    }

    /// The thread ids the debugger follows.
    pub fn tids(&self) -> Result<Vec<Tid>, Error> {
        self.call(CALL_TIMEOUT, |e| e.tids())
    }

    /// The threads with their names and `/proc` states.
    pub fn threads(&self) -> Result<Vec<ThreadInfo>, Error> {
        self.call(CALL_TIMEOUT, |e| {
            let pid = e.pid;
            e.tids().into_iter().filter_map(|t| procfs::thread_info(pid, t)).collect()
        })
    }

    pub fn memory_map(&self) -> Result<Vec<MapEntry>, Error> {
        procfs::read_maps(self.pid).map_err(Error::Io)
    }

    pub fn auxv(&self) -> Result<Vec<(u64, u64)>, Error> {
        procfs::read_auxv(self.pid).map_err(Error::Io)
    }

    pub fn exe_path(&self) -> Result<PathBuf, Error> {
        procfs::read_exe(self.pid).map_err(Error::Io)
    }

    pub fn set_signal_action(&mut self, sig: i32, action: SignalAction) -> Result<(), Error> {
        self.call_r(move |e| e.set_signal_action(sig, action))
    }

    pub fn signal_action(&self, sig: i32) -> Result<SignalAction, Error> {
        self.call(CALL_TIMEOUT, move |e| e.signal_action(sig))
    }

    /// The signal `tid` will receive when resumed (0: none). Set after a `Signal` event
    /// according to the policy.
    pub fn pending_signal(&self, tid: Tid) -> Result<i32, Error> {
        self.call_r(move |e| e.pending_signal(tid))
    }

    /// Changes or (with 0) cancels the signal `tid` receives when resumed.
    pub fn set_pending_signal(&mut self, tid: Tid, sig: i32) -> Result<(), Error> {
        self.call_r(move |e| e.set_pending_signal(tid, sig))
    }

    /// How long a stop request may take after a deadline or event before the stragglers
    /// are reported as unresponsive (default 1 s, matching PRD N-7).
    pub fn set_stop_grace(&mut self, grace: Duration) -> Result<(), Error> {
        self.call(CALL_TIMEOUT, move |e| e.set_grace(grace))
    }

    pub fn state(&self) -> Result<ProcState, Error> {
        self.call(CALL_TIMEOUT, |e| e.state)
    }

    /// Number of events collected but not yet reported.
    pub fn queued_events(&self) -> Result<usize, Error> {
        self.call(CALL_TIMEOUT, |e| e.queued())
    }

    /// Counters of internal paths taken so far.
    pub fn stats(&self) -> Result<Stats, Error> {
        self.call(CALL_TIMEOUT, |e| e.stats)
    }

    /// Kills the process (SIGKILL) and reaps it.
    pub fn kill(mut self) -> Result<(), Error> {
        self.finish(true)
    }

    /// Removes all breakpoints and lets the process run on untraced. Only for attached
    /// processes: a launched process is a child of the debugger, which would have to reap
    /// it; it is killed instead (the error is returned after the kill).
    pub fn detach(mut self) -> Result<(), Error> {
        if self.launched {
            self.finish(true)?;
            return Err(Error::InvalidArgument("detach of a launched process (it was killed)"));
        }
        self.finish(false)
    }

    fn finish(&mut self, kill: bool) -> Result<(), Error> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        let r = self.call(CALL_TIMEOUT, move |e| if kill { e.kill() } else { e.detach() });
        if r.is_err() && self.launched {
            // The tracer thread is gone or hung: make sure the process dies anyway.
            let _ = ldb_sys::kill(self.pid, ldb_sys::SIGKILL);
        }
        // Closing the job channel ends the tracer thread.
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            if r.is_ok() {
                let _ = t.join();
            }
        }
        r?
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        let launched = self.launched;
        let _ = self.finish(launched);
    }
}

/// How long the caller and the tracer thread spin waiting for each other before they
/// block: a burst of calls (a probe's hits) then never pays for a thread wake-up.
const SPIN: Duration = Duration::from_micros(200);

/// The next job for the tracer thread: spins for `SPIN` after the last one, then blocks.
/// `None` once the handle is gone.
fn next_job(jobs: &mpsc::Receiver<Job>) -> Option<Job> {
    let spin_end = Instant::now() + SPIN;
    loop {
        match jobs.try_recv() {
            Ok(j) => return Some(j),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= spin_end {
            return jobs.recv().ok();
        }
        std::hint::spin_loop();
    }
}

fn tracer_main(
    init: Init,
    ready: mpsc::SyncSender<Result<Tid, Error>>,
    jobs: mpsc::Receiver<Job>,
    interrupt: Arc<AtomicBool>,
) {
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match init {
        Init::Launch(o) => Engine::launch(o),
        Init::Attach(pid, ev) => Engine::attach(pid, ev),
    }));
    let mut eng = match started {
        Ok(Ok(mut e)) => {
            e.interrupt = interrupt;
            let _ = ready.send(Ok(e.pid));
            e
        }
        Ok(Err(e)) => {
            let _ = ready.send(Err(e));
            return;
        }
        Err(_) => return, // the tracer thread's exit kills (EXITKILL) or detaches tracees
    };
    while let Some(job) = next_job(&jobs) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut eng)));
        if r.is_err() {
            eng.emergency_cleanup();
            return;
        }
    }
    // The handle went away without kill/detach (it always calls one, so this is a
    // leftover safety net).
    eng.emergency_cleanup();
}
