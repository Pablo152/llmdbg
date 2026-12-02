//! Pure bookkeeping of the debugger's view of the target: the breakpoint table (software
//! sites with their original bytes, hardware slots and DR7 encoding), the stop-event queue,
//! the signal policy table and the classification of SIGTRAP stops.
//!
//! Nothing in this module performs I/O or system calls: the engine asks it what to do,
//! performs the reads and writes, and tells it what happened. It is written to move into
//! the verified core (`ldb-ctl` in the PRD) later: plain data, no closures, no trait
//! objects, no interior mutability, no threads. (It still uses `BTreeMap`/`VecDeque`/`Vec`,
//! which a translation to Lean would replace by models or simpler arrays.)

use std::collections::{BTreeMap, VecDeque};

/// A thread id.
pub type Tid = i32;

/// The int3 opcode.
pub const INT3: u8 = 0xCC;

/// A breakpoint or watchpoint identifier, stable for the target's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BpId(pub u32);

/// What a watchpoint traps on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchKind {
    Write,
    ReadWrite,
}

/// The kind of a breakpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BpKind {
    /// `int3` written into the code.
    Software,
    /// Debug-register instruction breakpoint.
    Hardware,
    /// Debug-register data watchpoint of `len` bytes (1, 2, 4 or 8).
    Watch { len: u8, kind: WatchKind },
}

/// A user breakpoint as listed by `Target::breakpoints`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakpointInfo {
    pub id: BpId,
    pub addr: u64,
    pub kind: BpKind,
    /// Number of hits observed (including hits whose report was later dropped because the
    /// breakpoint was removed first).
    pub hits: u64,
}

/// One `int3` site in memory. Several user breakpoints (and the internal temporary
/// breakpoint of step-over-call) may share a site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub addr: u64,
    /// The byte the `int3` replaced.
    pub orig: u8,
    /// User breakpoints at this site, in creation order.
    pub owners: Vec<BpId>,
    /// The internal temporary breakpoint is at this site.
    pub internal: bool,
}

/// One of the four debug-register slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HwSlot {
    pub id: BpId,
    pub addr: u64,
    pub kind: BpKind,
}

/// Number of debug-register slots (DR0-DR3).
pub const HW_SLOTS: usize = 4;

/// Breakpoints and watchpoints.
#[derive(Clone, Debug, Default)]
pub struct BreakpointTable {
    next_id: u32,
    sites: BTreeMap<u64, Site>,
    user: BTreeMap<BpId, BreakpointInfo>,
    hw: [Option<HwSlot>; HW_SLOTS],
}

/// What the engine must do to add a software breakpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteAction {
    /// The site already has an `int3`; nothing to write.
    Exists,
    /// New site: read the original byte, write `INT3`, then call `commit_site`.
    Insert,
}

/// What the engine must do after a removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveAction {
    /// Nothing to write (the site still has other owners).
    None,
    /// The site is gone: write `orig` back at `addr`.
    RestoreByte { addr: u64, orig: u8 },
    /// A debug-register slot was freed: rewrite the debug registers of every thread.
    UpdateDebugRegs,
}

impl BreakpointTable {
    pub fn new() -> BreakpointTable {
        BreakpointTable::default()
    }

    fn alloc_id(&mut self) -> BpId {
        self.next_id += 1;
        BpId(self.next_id)
    }

    pub fn site(&self, addr: u64) -> Option<&Site> {
        self.sites.get(&addr)
    }

    pub fn has_site(&self, addr: u64) -> bool {
        self.sites.contains_key(&addr)
    }

    pub fn sites(&self) -> impl Iterator<Item = &Site> {
        self.sites.values()
    }

    /// Plans a software breakpoint at `addr`.
    pub fn plan_software(&self, addr: u64) -> SiteAction {
        if self.sites.contains_key(&addr) {
            SiteAction::Exists
        } else {
            SiteAction::Insert
        }
    }

    /// Records a new `int3` site at `addr` whose original byte was `orig` (after the
    /// engine wrote `INT3`). Does nothing if the site exists.
    pub fn commit_site(&mut self, addr: u64, orig: u8) {
        self.sites.entry(addr).or_insert(Site { addr, orig, owners: Vec::new(), internal: false });
    }

    /// Adds a user software breakpoint at an existing site.
    pub fn add_software(&mut self, addr: u64) -> Option<BpId> {
        let id = self.alloc_id();
        let site = self.sites.get_mut(&addr)?;
        site.owners.push(id);
        self.user.insert(id, BreakpointInfo { id, addr, kind: BpKind::Software, hits: 0 });
        Some(id)
    }

    /// Marks the internal temporary breakpoint at an existing site.
    pub fn set_internal(&mut self, addr: u64) -> bool {
        match self.sites.get_mut(&addr) {
            Some(s) => {
                s.internal = true;
                true
            }
            None => false,
        }
    }

    /// Clears the internal temporary breakpoint at `addr`.
    pub fn clear_internal(&mut self, addr: u64) -> RemoveAction {
        let Some(s) = self.sites.get_mut(&addr) else { return RemoveAction::None };
        s.internal = false;
        self.prune_site(addr)
    }

    fn prune_site(&mut self, addr: u64) -> RemoveAction {
        match self.sites.get(&addr) {
            Some(s) if s.owners.is_empty() && !s.internal => {
                let orig = s.orig;
                self.sites.remove(&addr);
                RemoveAction::RestoreByte { addr, orig }
            }
            _ => RemoveAction::None,
        }
    }

    /// Checks a debug-register breakpoint or watchpoint request and finds a free slot.
    pub fn plan_hardware(&self, addr: u64, kind: BpKind) -> Result<usize, HwError> {
        match kind {
            BpKind::Software => return Err(HwError::BadKind),
            BpKind::Hardware => {}
            BpKind::Watch { len, .. } => {
                if !matches!(len, 1 | 2 | 4 | 8) {
                    return Err(HwError::BadLength);
                }
                if !addr.is_multiple_of(len as u64) {
                    return Err(HwError::Misaligned);
                }
            }
        }
        if addr >= USER_ADDR_LIMIT {
            return Err(HwError::BadAddress);
        }
        match self.hw.iter().position(|s| s.is_none()) {
            Some(i) => Ok(i),
            None => Err(HwError::NoFreeSlot),
        }
    }

    /// Occupies slot `slot` (from `plan_hardware`), returning the new id.
    pub fn add_hardware(&mut self, slot: usize, addr: u64, kind: BpKind) -> BpId {
        let id = self.alloc_id();
        self.hw[slot] = Some(HwSlot { id, addr, kind });
        self.user.insert(id, BreakpointInfo { id, addr, kind, hits: 0 });
        id
    }

    /// Undoes `add_hardware` (when writing the debug registers failed).
    pub fn rollback_hardware(&mut self, id: BpId) {
        for s in self.hw.iter_mut() {
            if s.map(|h| h.id) == Some(id) {
                *s = None;
            }
        }
        self.user.remove(&id);
    }

    /// Removes a user breakpoint.
    pub fn remove(&mut self, id: BpId) -> Option<RemoveAction> {
        let info = self.user.remove(&id)?;
        match info.kind {
            BpKind::Software => {
                if let Some(s) = self.sites.get_mut(&info.addr) {
                    s.owners.retain(|&o| o != id);
                }
                Some(self.prune_site(info.addr))
            }
            _ => {
                for s in self.hw.iter_mut() {
                    if s.map(|h| h.id) == Some(id) {
                        *s = None;
                    }
                }
                Some(RemoveAction::UpdateDebugRegs)
            }
        }
    }

    /// Forgets everything (the address space was replaced by exec). Returns nothing to
    /// write: the old memory is gone.
    pub fn clear(&mut self) {
        self.sites.clear();
        self.user.clear();
        self.hw = [None; HW_SLOTS];
    }

    pub fn get(&self, id: BpId) -> Option<BreakpointInfo> {
        self.user.get(&id).copied()
    }

    pub fn list(&self) -> Vec<BreakpointInfo> {
        self.user.values().copied().collect()
    }

    /// Counts a hit of user breakpoint `id`.
    pub fn count_hit(&mut self, id: BpId) {
        if let Some(b) = self.user.get_mut(&id) {
            b.hits += 1;
        }
    }

    pub fn hw_slots(&self) -> [Option<HwSlot>; HW_SLOTS] {
        self.hw
    }

    /// Bit mask of the occupied slots.
    pub fn hw_active_mask(&self) -> u8 {
        let mut m = 0;
        for (i, s) in self.hw.iter().enumerate() {
            if s.is_some() {
                m |= 1 << i;
            }
        }
        m
    }

    /// The DR0-DR3 values and DR7 for the current slots.
    pub fn debug_regs(&self) -> ([u64; HW_SLOTS], u64) {
        let mut addrs = [0u64; HW_SLOTS];
        for (i, s) in self.hw.iter().enumerate() {
            if let Some(h) = s {
                addrs[i] = h.addr;
            }
        }
        (addrs, dr7_value(&self.hw))
    }

    /// Replaces the bytes of `buf` (read from `addr`) that lie under an `int3` site by
    /// the original bytes, so reads through the API never show the debugger's breakpoints.
    pub fn patch_read(&self, addr: u64, buf: &mut [u8]) {
        let end = addr.saturating_add(buf.len() as u64);
        for (&a, s) in self.sites.range(addr..end) {
            buf[(a - addr) as usize] = s.orig;
        }
    }

    /// For a write of `data` at `addr`: the bytes to actually write (an `int3` stays at
    /// each site) and the sites' new original bytes. Apply the latter with
    /// `commit_write` once the write succeeded.
    pub fn plan_write(&self, addr: u64, data: &[u8]) -> (Vec<u8>, Vec<(u64, u8)>) {
        let mut out = data.to_vec();
        let mut origs = Vec::new();
        let end = addr.saturating_add(data.len() as u64);
        for (&a, _) in self.sites.range(addr..end) {
            let i = (a - addr) as usize;
            origs.push((a, data[i]));
            out[i] = INT3;
        }
        (out, origs)
    }

    pub fn commit_write(&mut self, origs: &[(u64, u8)]) {
        for &(a, b) in origs {
            if let Some(s) = self.sites.get_mut(&a) {
                s.orig = b;
            }
        }
    }
}

/// First address above user space on x86-64 (47-bit).
pub const USER_ADDR_LIMIT: u64 = 0x0000_8000_0000_0000;

/// Why a debug-register request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwError {
    BadKind,
    BadLength,
    Misaligned,
    BadAddress,
    NoFreeSlot,
}

/// DR7 for a set of slots: local-enable bit `2i`, R/W bits at `16 + 4i` (00 execute, 01
/// write, 11 read/write), LEN bits at `18 + 4i` (00 = 1 byte, 01 = 2, 11 = 4, 10 = 8).
pub fn dr7_value(slots: &[Option<HwSlot>; HW_SLOTS]) -> u64 {
    let mut v = 0u64;
    for (i, s) in slots.iter().enumerate() {
        let Some(h) = s else { continue };
        let (rw, len) = match h.kind {
            BpKind::Software | BpKind::Hardware => (0b00, 0b00),
            BpKind::Watch { len, kind } => {
                let rw = match kind {
                    WatchKind::Write => 0b01,
                    WatchKind::ReadWrite => 0b11,
                };
                let l = match len {
                    1 => 0b00,
                    2 => 0b01,
                    8 => 0b10,
                    _ => 0b11,
                };
                (rw, l)
            }
        };
        v |= 1 << (2 * i);
        v |= rw << (16 + 4 * i);
        v |= len << (18 + 4 * i);
    }
    v
}

// ---------------------------------------------------------------------------------------
// SIGTRAP classification
// ---------------------------------------------------------------------------------------

/// What caused a SIGTRAP signal-delivery-stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapCause {
    /// One of our `int3` sites, at `pc - 1`.
    Software,
    /// Debug-register slots (bit mask of DR6.B0-B3 restricted to occupied slots).
    Hardware(u8),
    /// The single step the engine asked for completed.
    Step,
    /// A single-step trap nobody asked for (left over): swallow it.
    StaleStep,
    /// Not the debugger's: the program's own `int3`, a SIGTRAP sent by `kill`, etc.
    Genuine,
}

/// Whether DR6 must be read to classify a SIGTRAP with this `si_code`: the codes the
/// kernel's #DB handler uses (and the step-into-signal-handler report).
pub fn trap_needs_dr6(si_code: i32) -> bool {
    matches!(si_code, ldb_sys::TRAP_BRKPT | ldb_sys::TRAP_TRACE | ldb_sys::TRAP_HWBKPT)
}

/// Classifies a SIGTRAP stop. `site_before_pc`: an `int3` site of ours is at `pc - 1`.
/// `dr6`: the virtual DR6 the kernel reports (0 if not read). `stepping`: the engine
/// single-stepped this thread. `active`: mask of occupied debug-register slots.
pub fn classify_sigtrap(si_code: i32, site_before_pc: bool, dr6: u64, stepping: bool, active: u8) -> TrapCause {
    if si_code == ldb_sys::SI_KERNEL {
        return if site_before_pc { TrapCause::Software } else { TrapCause::Genuine };
    }
    if trap_needs_dr6(si_code) {
        let hits = (dr6 as u8) & 0xf & active;
        if hits != 0 {
            return TrapCause::Hardware(hits);
        }
        let bs = dr6 & ldb_sys::DR6_BS != 0;
        if stepping && (bs || si_code == ldb_sys::TRAP_TRACE || si_code == ldb_sys::TRAP_BRKPT) {
            return TrapCause::Step;
        }
        if bs || si_code == ldb_sys::TRAP_TRACE {
            return TrapCause::StaleStep;
        }
        if si_code == ldb_sys::TRAP_HWBKPT {
            // A slot that was freed after the hit: nobody asked for it any more.
            return TrapCause::StaleStep;
        }
    }
    TrapCause::Genuine
}

// ---------------------------------------------------------------------------------------
// Signal policy
// ---------------------------------------------------------------------------------------

/// What to do with a signal the inferior receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalAction {
    /// Stop all threads and report the signal.
    pub stop: bool,
    /// Deliver the signal to the inferior when it resumes.
    pub pass: bool,
}

/// Per-signal actions, indexed by signal number (1 to 64).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalPolicy {
    actions: [SignalAction; 65],
}

impl Default for SignalPolicy {
    /// Every signal is reported and passed, except: SIGTRAP is reported and not passed (it
    /// is the debugger's own); signals programs use routinely (SIGCHLD, SIGALRM, SIGURG,
    /// SIGWINCH, SIGPROF, SIGVTALRM, SIGIO, SIGCONT) and glibc's internal real-time signals
    /// 32 and 33 (thread cancellation, setxid) are passed silently.
    fn default() -> SignalPolicy {
        let mut actions = [SignalAction { stop: true, pass: true }; 65];
        actions[0] = SignalAction { stop: false, pass: false };
        actions[ldb_sys::SIGTRAP as usize] = SignalAction { stop: true, pass: false };
        for s in [
            ldb_sys::SIGCHLD,
            ldb_sys::SIGALRM,
            ldb_sys::SIGURG,
            ldb_sys::SIGWINCH,
            ldb_sys::SIGPROF,
            ldb_sys::SIGVTALRM,
            ldb_sys::SIGIO,
            ldb_sys::SIGCONT,
            32,
            33,
        ] {
            actions[s as usize] = SignalAction { stop: false, pass: true };
        }
        SignalPolicy { actions }
    }
}

impl SignalPolicy {
    pub fn get(&self, sig: i32) -> SignalAction {
        if (1..=64).contains(&sig) {
            self.actions[sig as usize]
        } else {
            SignalAction { stop: true, pass: true }
        }
    }

    /// Sets the action for `sig` (1 to 64). Returns false for an invalid signal number.
    pub fn set(&mut self, sig: i32, action: SignalAction) -> bool {
        if (1..=64).contains(&sig) && sig != ldb_sys::SIGKILL {
            self.actions[sig as usize] = action;
            true
        } else {
            false
        }
    }
}

/// A signal caused by the instruction the thread executes (a fault or trap the kernel
/// raised for it), as opposed to one sent asynchronously. Deferring a synchronous signal
/// would only re-execute the instruction and raise it again.
pub fn is_synchronous(sig: i32, si_code: i32) -> bool {
    si_code > 0
        && matches!(
            sig,
            ldb_sys::SIGSEGV | ldb_sys::SIGBUS | ldb_sys::SIGILL | ldb_sys::SIGFPE | ldb_sys::SIGTRAP | ldb_sys::SIGSYS
        )
}

/// A job-control stop signal (group-stop).
pub fn is_stop_signal(sig: i32) -> bool {
    matches!(sig, ldb_sys::SIGSTOP | ldb_sys::SIGTSTP | ldb_sys::SIGTTIN | ldb_sys::SIGTTOU)
}

// ---------------------------------------------------------------------------------------
// Stop events and the queue
// ---------------------------------------------------------------------------------------

/// The fields of a received signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalInfo {
    pub sig: i32,
    /// `si_code`: `SI_USER`, `SI_TKILL`, `SI_KERNEL`, `SEGV_MAPERR`, ...
    pub code: i32,
    pub errno: i32,
    /// Sender pid and uid, for signals sent by `kill`/`tgkill`/`sigqueue` (`code <= 0`).
    pub sender: Option<(i32, u32)>,
    /// Fault address, for SIGSEGV, SIGBUS, SIGILL, SIGFPE and SIGTRAP sent by the kernel.
    pub fault_addr: Option<u64>,
}

impl SignalInfo {
    /// Interprets a raw `siginfo_t`.
    pub fn from_raw(si: &ldb_sys::SigInfo) -> SignalInfo {
        let sig = si.si_signo;
        let code = si.si_code;
        let kernel_fault = code > 0
            && matches!(sig, ldb_sys::SIGSEGV | ldb_sys::SIGBUS | ldb_sys::SIGILL | ldb_sys::SIGFPE | ldb_sys::SIGTRAP);
        let sender = if code <= 0 { Some((si.pid(), si.uid())) } else { None };
        SignalInfo {
            sig,
            code,
            errno: si.si_errno,
            sender,
            fault_addr: if kernel_fault { Some(si.addr()) } else { None },
        }
    }
}

/// Why the target stopped. Whenever an operation returns one of these, every thread of the
/// target is stopped (or the process is gone).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopEvent {
    /// Thread `tid` hit breakpoint `id` (software or hardware) at `addr`; its pc is `addr`
    /// (rewound past the `int3`).
    Breakpoint { tid: Tid, id: BpId, addr: u64 },
    /// The single step of `tid` completed.
    Step { tid: Tid },
    /// Thread `tid` triggered watchpoint `id` (watching `addr`); `pc` is after the access.
    Watchpoint { tid: Tid, id: BpId, addr: u64, pc: u64 },
    /// Thread `tid` received a signal. If the policy passes it, it is delivered when the
    /// thread resumes (see `Target::set_pending_signal`).
    Signal { tid: Tid, info: SignalInfo },
    /// Thread `tid` created thread `new_tid` (only with `report_thread_events`).
    ThreadCreated { tid: Tid, new_tid: Tid },
    /// Thread `tid` exited (only with `report_thread_events`). Not reported for the last
    /// thread: that is `Exited`/`Killed`.
    ThreadExited { tid: Tid, code: i32 },
    /// Thread `tid` forked (or vforked) `child`, which was detached and runs freely.
    Forked { tid: Tid, child: i32, vfork: bool },
    /// The process exec'd; breakpoints and watchpoints were cleared.
    Exec { tid: Tid, former_tid: Tid },
    /// The process exited with `code`.
    Exited { code: i32 },
    /// The process was killed by signal `sig`.
    Killed { sig: i32, core_dumped: bool },
    /// The deadline passed; every thread was stopped, except those listed (threads that did
    /// not stop within the grace period, e.g. in uninterruptible sleep).
    DeadlineExpired { unresponsive: Vec<Tid> },
}

impl StopEvent {
    /// The thread the event belongs to, if any.
    pub fn tid(&self) -> Option<Tid> {
        match *self {
            StopEvent::Breakpoint { tid, .. }
            | StopEvent::Step { tid }
            | StopEvent::Watchpoint { tid, .. }
            | StopEvent::Signal { tid, .. }
            | StopEvent::ThreadCreated { tid, .. }
            | StopEvent::ThreadExited { tid, .. }
            | StopEvent::Forked { tid, .. }
            | StopEvent::Exec { tid, .. } => Some(tid),
            _ => None,
        }
    }

    /// The process is gone.
    pub fn is_exit(&self) -> bool {
        matches!(self, StopEvent::Exited { .. } | StopEvent::Killed { .. })
    }
}

/// An event as the engine sees it: a public stop event, or an internal one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    Public(StopEvent),
    /// The single step of `tid` the engine asked for completed.
    StepDone(Tid),
    /// `tid` hit the internal temporary breakpoint at `addr` (no user breakpoint there).
    TempHit(Tid, u64),
}

/// Events collected while stopping all threads, reported one per `resume`.
#[derive(Clone, Debug, Default)]
pub struct EventQueue {
    q: VecDeque<Ev>,
}

impl EventQueue {
    pub fn push(&mut self, e: Ev) {
        self.q.push_back(e);
    }
    pub fn push_front(&mut self, e: Ev) {
        self.q.push_front(e);
    }
    pub fn pop(&mut self) -> Option<Ev> {
        self.q.pop_front()
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
    pub fn clear(&mut self) {
        self.q.clear();
    }
    pub fn iter(&self) -> impl Iterator<Item = &Ev> {
        self.q.iter()
    }

    /// Drops queued hits of a removed user breakpoint (their thread's pc was already
    /// rewound, so the thread simply executes the original instruction).
    pub fn drop_breakpoint(&mut self, id: BpId) {
        self.q.retain(|e| {
            !matches!(e, Ev::Public(StopEvent::Breakpoint { id: i, .. }) | Ev::Public(StopEvent::Watchpoint { id: i, .. }) if *i == id)
        });
    }

    /// Drops queued hits of the internal temporary breakpoint at `addr`.
    pub fn drop_temp(&mut self, addr: u64) {
        self.q.retain(|e| !matches!(e, Ev::TempHit(_, a) if *a == addr));
    }

    /// Drops every event of thread `tid` (it exited or was replaced by exec).
    pub fn drop_thread(&mut self, tid: Tid) {
        self.q.retain(|e| match e {
            Ev::Public(p) => p.tid() != Some(tid),
            Ev::StepDone(t) | Ev::TempHit(t, _) => *t != tid,
        });
    }

    /// Keeps only `ThreadExited` events (the process exited: everything else is moot).
    pub fn retain_thread_exits(&mut self) {
        self.q.retain(|e| matches!(e, Ev::Public(StopEvent::ThreadExited { .. })));
    }

    /// Removes and returns the first queued event of thread `tid`.
    pub fn take_thread(&mut self, tid: Tid) -> Option<Ev> {
        let i = self.q.iter().position(|e| match e {
            Ev::Public(p) => p.tid() == Some(tid),
            Ev::StepDone(t) | Ev::TempHit(t, _) => *t == tid,
        })?;
        self.q.remove(i)
    }
}

// ---------------------------------------------------------------------------------------
// Memory ranges
// ---------------------------------------------------------------------------------------

/// Page size used to split reads so that faults are located per page.
pub const PAGE: u64 = 4096;

/// Splits `[addr, addr + len)` at page boundaries.
pub fn page_chunks(addr: u64, len: usize) -> Vec<(u64, usize)> {
    let mut out = Vec::new();
    let mut a = addr;
    let end = addr.saturating_add(len as u64);
    while a < end {
        let next = ((a / PAGE) + 1).saturating_mul(PAGE).min(end);
        out.push((a, (next - a) as usize));
        a = next;
    }
    out
}

/// Adds `[start, end)` to a sorted list of disjoint ranges, merging with the last range
/// when adjacent.
pub fn push_range(ranges: &mut Vec<(u64, u64)>, start: u64, end: u64) {
    if let Some(last) = ranges.last_mut() {
        if last.1 == start {
            last.1 = end;
            return;
        }
    }
    ranges.push((start, end));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dr7_encoding() {
        let mut slots = [None; HW_SLOTS];
        slots[0] = Some(HwSlot { id: BpId(1), addr: 0x1000, kind: BpKind::Hardware });
        assert_eq!(dr7_value(&slots), 0b01);
        slots[1] = Some(HwSlot { id: BpId(2), addr: 0x2000, kind: BpKind::Watch { len: 8, kind: WatchKind::Write } });
        // slot 1: L1 (bit 2), RW1 = 01 at bit 20, LEN1 = 10 at bit 22.
        assert_eq!(dr7_value(&slots), 0b0101 | (0b01 << 20) | (0b10 << 22));
        slots[3] = Some(HwSlot { id: BpId(3), addr: 0x3000, kind: BpKind::Watch { len: 4, kind: WatchKind::ReadWrite } });
        assert_eq!(dr7_value(&slots), 0b0100_0101 | (0b01 << 20) | (0b10 << 22) | (0b11 << 28) | (0b11 << 30));
        slots[0] = None;
        slots[1] = None;
        slots[2] = Some(HwSlot { id: BpId(4), addr: 0x4000, kind: BpKind::Watch { len: 2, kind: WatchKind::Write } });
        assert_eq!(dr7_value(&slots), 0b0101_0000 | (0b01 << 24) | (0b01 << 26) | (0b11 << 28) | (0b11 << 30));
    }

    #[test]
    fn hw_plan_checks() {
        let mut t = BreakpointTable::new();
        assert_eq!(t.plan_hardware(0x1001, BpKind::Watch { len: 2, kind: WatchKind::Write }), Err(HwError::Misaligned));
        assert_eq!(t.plan_hardware(0x1000, BpKind::Watch { len: 3, kind: WatchKind::Write }), Err(HwError::BadLength));
        assert_eq!(t.plan_hardware(USER_ADDR_LIMIT, BpKind::Hardware), Err(HwError::BadAddress));
        for i in 0..4 {
            let s = t.plan_hardware(0x1000 + i * 8, BpKind::Hardware).unwrap();
            assert_eq!(s, i as usize);
            t.add_hardware(s, 0x1000 + i * 8, BpKind::Hardware);
        }
        assert_eq!(t.plan_hardware(0x2000, BpKind::Hardware), Err(HwError::NoFreeSlot));
        let id = t.list()[1].id;
        assert_eq!(t.remove(id), Some(RemoveAction::UpdateDebugRegs));
        assert_eq!(t.plan_hardware(0x2000, BpKind::Hardware), Ok(1));
        assert_eq!(t.hw_active_mask(), 0b1101);
    }

    #[test]
    fn sites_shared_and_restored() {
        let mut t = BreakpointTable::new();
        assert_eq!(t.plan_software(0x400), SiteAction::Insert);
        t.commit_site(0x400, 0x55);
        let a = t.add_software(0x400).unwrap();
        assert_eq!(t.plan_software(0x400), SiteAction::Exists);
        let b = t.add_software(0x400).unwrap();
        assert!(t.set_internal(0x400));
        assert_eq!(t.remove(a), Some(RemoveAction::None));
        assert_eq!(t.clear_internal(0x400), RemoveAction::None);
        assert_eq!(t.remove(b), Some(RemoveAction::RestoreByte { addr: 0x400, orig: 0x55 }));
        assert!(!t.has_site(0x400));
        assert_eq!(t.remove(b), None);
    }

    #[test]
    fn read_and_write_patching() {
        let mut t = BreakpointTable::new();
        t.commit_site(0x1002, 0xAA);
        t.commit_site(0x1005, 0xBB);
        t.commit_site(0x2000, 0xCC);
        let mut buf = [0x90, 0x90, INT3, 0x90, 0x90, INT3];
        t.patch_read(0x1000, &mut buf);
        assert_eq!(buf, [0x90, 0x90, 0xAA, 0x90, 0x90, 0xBB]);
        // A read starting exactly at a site and one ending before it.
        let mut one = [INT3];
        t.patch_read(0x1005, &mut one);
        assert_eq!(one, [0xBB]);
        let mut two = [INT3, INT3];
        t.patch_read(0x1003, &mut two);
        assert_eq!(two, [INT3, INT3]);
        let (out, origs) = t.plan_write(0x1001, &[1, 2, 3, 4, 5]);
        assert_eq!(out, vec![1, INT3, 3, 4, INT3]);
        assert_eq!(origs, vec![(0x1002, 2), (0x1005, 5)]);
        t.commit_write(&origs);
        assert_eq!(t.site(0x1002).unwrap().orig, 2);
        // Reads near the top of the address space do not overflow.
        let mut top = [0u8; 4];
        t.patch_read(u64::MAX - 1, &mut top);
    }

    #[test]
    fn sigtrap_classes() {
        use ldb_sys::*;
        assert_eq!(classify_sigtrap(SI_KERNEL, true, 0, false, 0), TrapCause::Software);
        assert_eq!(classify_sigtrap(SI_KERNEL, false, 0, false, 0), TrapCause::Genuine);
        assert_eq!(classify_sigtrap(TRAP_TRACE, false, DR6_BS, true, 0), TrapCause::Step);
        assert_eq!(classify_sigtrap(TRAP_TRACE, false, DR6_BS, false, 0), TrapCause::StaleStep);
        assert_eq!(classify_sigtrap(TRAP_HWBKPT, false, 0b0010, false, 0b0011), TrapCause::Hardware(0b0010));
        // A watchpoint during a single step is reported as the watchpoint.
        assert_eq!(classify_sigtrap(TRAP_TRACE, false, DR6_BS | 1, true, 1), TrapCause::Hardware(1));
        // DR6 bits of a slot no longer occupied are ignored.
        assert_eq!(classify_sigtrap(TRAP_HWBKPT, false, 0b0100, false, 0b0001), TrapCause::StaleStep);
        // Step into a signal handler reports TRAP_BRKPT without DR6.BS.
        assert_eq!(classify_sigtrap(TRAP_BRKPT, false, 0, true, 0), TrapCause::Step);
        assert_eq!(classify_sigtrap(SI_USER, true, 0, false, 0), TrapCause::Genuine);
        assert_eq!(classify_sigtrap(SI_TKILL, false, 0, true, 0), TrapCause::Genuine);
    }

    #[test]
    fn synchronous_signals() {
        use ldb_sys::*;
        assert!(is_synchronous(SIGSEGV, SEGV_MAPERR));
        assert!(is_synchronous(SIGSEGV, SI_KERNEL));
        assert!(!is_synchronous(SIGSEGV, SI_USER), "kill -SEGV is asynchronous");
        assert!(!is_synchronous(SIGSEGV, SI_TKILL));
        assert!(!is_synchronous(SIGALRM, SI_KERNEL));
        assert!(!is_synchronous(SIGCHLD, 1));
    }

    #[test]
    fn policy_defaults() {
        let p = SignalPolicy::default();
        assert_eq!(p.get(ldb_sys::SIGTRAP), SignalAction { stop: true, pass: false });
        assert_eq!(p.get(ldb_sys::SIGSEGV), SignalAction { stop: true, pass: true });
        assert_eq!(p.get(ldb_sys::SIGCHLD), SignalAction { stop: false, pass: true });
        assert_eq!(p.get(32), SignalAction { stop: false, pass: true });
        let mut p = p;
        assert!(!p.set(ldb_sys::SIGKILL, SignalAction { stop: false, pass: false }));
        assert!(!p.set(65, SignalAction { stop: false, pass: false }));
        assert!(p.set(ldb_sys::SIGUSR1, SignalAction { stop: false, pass: true }));
        assert_eq!(p.get(ldb_sys::SIGUSR1), SignalAction { stop: false, pass: true });
    }

    #[test]
    fn queue_drops() {
        let mut q = EventQueue::default();
        q.push(Ev::Public(StopEvent::Breakpoint { tid: 1, id: BpId(1), addr: 0x10 }));
        q.push(Ev::Public(StopEvent::Breakpoint { tid: 2, id: BpId(2), addr: 0x20 }));
        q.push(Ev::TempHit(3, 0x30));
        q.push(Ev::Public(StopEvent::Breakpoint { tid: 4, id: BpId(1), addr: 0x10 }));
        q.drop_breakpoint(BpId(1));
        assert_eq!(q.len(), 2);
        q.drop_temp(0x30);
        assert_eq!(q.len(), 1);
        assert_eq!(q.take_thread(2), Some(Ev::Public(StopEvent::Breakpoint { tid: 2, id: BpId(2), addr: 0x20 })));
        assert!(q.is_empty());
    }

    #[test]
    fn chunks_and_ranges() {
        assert_eq!(page_chunks(0x0ff0, 0x20), vec![(0x0ff0, 0x10), (0x1000, 0x10)]);
        assert_eq!(page_chunks(0x1000, 0x2000), vec![(0x1000, 0x1000), (0x2000, 0x1000)]);
        assert_eq!(page_chunks(0x1000, 0), vec![]);
        let mut r = Vec::new();
        push_range(&mut r, 0x1000, 0x2000);
        push_range(&mut r, 0x2000, 0x3000);
        push_range(&mut r, 0x5000, 0x6000);
        assert_eq!(r, vec![(0x1000, 0x3000), (0x5000, 0x6000)]);
    }

    #[test]
    fn siginfo_interpretation() {
        let mut si = ldb_sys::SigInfo::default();
        si.si_signo = ldb_sys::SIGSEGV;
        si.si_code = ldb_sys::SEGV_MAPERR;
        si.fields[0] = 0x1234;
        let i = SignalInfo::from_raw(&si);
        assert_eq!(i.fault_addr, Some(0x1234));
        assert_eq!(i.sender, None);
        si.si_signo = ldb_sys::SIGUSR1;
        si.si_code = ldb_sys::SI_TKILL;
        si.fields[0] = (1000u64 << 32) | 4242;
        let i = SignalInfo::from_raw(&si);
        assert_eq!(i.fault_addr, None);
        assert_eq!(i.sender, Some((4242, 1000)));
    }
}
