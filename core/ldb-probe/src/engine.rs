//! The per-hit state machine of an experiment.
//!
//! At each breakpoint hit of a probe the shell calls `hit`, then answers
//! what the returned `Ask` requests until it is `Resume`, `Disable` or
//! `Stop`:
//!
//! ```text
//! hit(probe) -> Cond?            the probe's condition: cond(V_*)
//!            -> Capture{k}...    each capture: capture(class, bits, text)
//!            -> Path?            the call-path digest: path(digest)
//!            -> When{k}...       each stop condition evaluated at this probe: when(V_*)
//!            -> Resume | Disable{probe} | Stop{reason}
//! ```
//!
//! A hit whose condition is false (or fails) is counted and not recorded.
//! A recorded hit gets the next sequence number and goes into the probe's
//! tables; then the stop conditions are checked in this order: a `stop
//! when` that held, `stop after N hits of P`, `stop after N hits`, the
//! global hit budget (every hit counts, recorded or not), the probe's
//! limit (it is disabled; if that was the last enabled probe and the spec
//! did not ask to run on, the experiment stops). `end` records why an
//! experiment ended without a probe deciding it (the program exited or
//! crashed, the deadline passed).
//!
//! Inputs out of turn are errors (`Error::Phase`) and change nothing.

use crate::spec::{is_empty, Spec};
use crate::stats::{add, cell, count, inc, Cell, Counter, Stats, EMPTY_CELL, EMPTY_COUNTER, EMPTY_STATS};
use crate::{
    Error, C_ERROR, C_FLOAT, C_NONE, C_POINTER, C_SIGNED, C_TEXT, C_UNSIGNED, MAX_CAPS, MAX_PROBES, MAX_WHEN, NO_PROBE, R_AFTER, R_AFTER_OF, R_BUDGET,
    R_LIMITS, R_NONE, R_WHEN, ROWS, V_ERROR, V_FALSE, V_TRUE,
};

/// What the experiment needs from the shell next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Evaluate the probe's condition; answer `cond`.
    Cond { probe: u8 },
    /// Evaluate capture `k` of the probe; answer `capture`.
    Capture { probe: u8, k: u8 },
    /// Digest the `depth` innermost frames; answer `path`.
    Path { probe: u8, depth: u8 },
    /// Evaluate `stop when` condition `k`; answer `when`.
    When { probe: u8, k: u8 },
    /// Resume the program.
    Resume,
    /// Remove the probe's breakpoints, then resume.
    Disable { probe: u8 },
    /// The experiment is over (`R_*`); leave the program stopped here.
    Stop { reason: u8 },
}

/// What the engine runs: the numbers of a `Spec`, without the text.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub n: usize,
    pub has_cond: [bool; MAX_PROBES],
    pub ncaps: [usize; MAX_PROBES],
    pub depth: [u8; MAX_PROBES],
    pub limit: [u64; MAX_PROBES],
    pub after_of: [u64; MAX_PROBES],
    pub after: u64,
    pub nwhen: usize,
    pub when_at: [u8; MAX_WHEN],
    pub run_on: bool,
    /// The global hit budget (0: none).
    pub max_hits: u64,
}

pub const EMPTY_PLAN: Plan = Plan {
    n: 0,
    has_cond: [false; MAX_PROBES],
    ncaps: [0; MAX_PROBES],
    depth: [0; MAX_PROBES],
    limit: [0; MAX_PROBES],
    after_of: [0; MAX_PROBES],
    after: 0,
    nwhen: 0,
    when_at: [NO_PROBE; MAX_WHEN],
    run_on: false,
    max_hits: 0,
};

/// The plan of a parsed spec, with a global budget of `max_hits` hits.
pub fn plan_of(spec: &Spec, max_hits: u64) -> Plan {
    let mut p = EMPTY_PLAN;
    p.n = if spec.n <= MAX_PROBES { spec.n } else { MAX_PROBES };
    p.after = spec.after;
    p.nwhen = if spec.nwhen <= MAX_WHEN { spec.nwhen } else { MAX_WHEN };
    p.when_at = spec.when_at;
    p.run_on = spec.run_on;
    p.max_hits = max_hits;
    p.after_of = spec.after_of;
    plan_probes(spec, p)
}

fn plan_probes(spec: &Spec, plan: Plan) -> Plan {
    let mut p = plan;
    let mut i = 0;
    while i < MAX_PROBES {
        let pr = spec.probes[i];
        p.has_cond[i] = !is_empty(pr.cond);
        p.ncaps[i] = if pr.ncaps <= MAX_CAPS { pr.ncaps } else { MAX_CAPS };
        p.depth[i] = pr.depth;
        p.limit[i] = pr.limit;
        i += 1;
    }
    p
}

/// A recorded hit.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// Sequence number of the hit in the experiment (1, 2, ...).
    pub seq: u64,
    /// The how-manyth hit of its probe this was (conditions false included).
    pub nth: u64,
    pub thread: u32,
    pub pc: u64,
    /// Call-path digest (0: none asked).
    pub path: u64,
    pub ncells: usize,
    pub cells: [Cell; MAX_CAPS],
}

pub const EMPTY_ROW: Row = Row { seq: 0, nth: 0, thread: 0, pc: 0, path: 0, ncells: 0, cells: [EMPTY_CELL; MAX_CAPS] };

/// Everything about one probe.
#[derive(Clone, Copy, Debug)]
pub struct ProbeState {
    /// Hits seen (recorded or not).
    pub hits: u64,
    /// Hits recorded (condition true, or none).
    pub recorded: u64,
    pub cond_false: u64,
    pub cond_errors: u64,
    pub when_errors: u64,
    /// Hits reported after the probe was disabled (queued before removal).
    pub late: u64,
    pub disabled: bool,
    /// The sequence number at which it was disabled.
    pub disabled_at: u64,
    pub stats: [Stats; MAX_CAPS],
    pub paths: Counter,
    pub threads: Counter,
    pub first: [Row; ROWS],
    pub nfirst: usize,
    /// The last rows, a ring: row `i` of the `nlast` written is at `i % ROWS`.
    pub last: [Row; ROWS],
    pub nlast: u64,
}

pub const EMPTY_PROBE_STATE: ProbeState = ProbeState {
    hits: 0,
    recorded: 0,
    cond_false: 0,
    cond_errors: 0,
    when_errors: 0,
    late: 0,
    disabled: false,
    disabled_at: 0,
    stats: [EMPTY_STATS; MAX_CAPS],
    paths: EMPTY_COUNTER,
    threads: EMPTY_COUNTER,
    first: [EMPTY_ROW; ROWS],
    nfirst: 0,
    last: [EMPTY_ROW; ROWS],
    nlast: 0,
};

// Phases: what the engine waits for.
pub const PH_IDLE: u8 = 0;
pub const PH_COND: u8 = 1;
pub const PH_CAP: u8 = 2;
pub const PH_PATH: u8 = 3;
pub const PH_WHEN: u8 = 4;
pub const PH_ENDED: u8 = 5;

/// An experiment in progress (or ended).
#[derive(Clone, Copy, Debug)]
pub struct Engine {
    pub plan: Plan,
    pub probes: [ProbeState; MAX_PROBES],
    /// Hits recorded so far (the last sequence number given).
    pub seq: u64,
    /// Hits seen so far, all probes, recorded or not.
    pub hits: u64,
    pub phase: u8,
    /// The probe of the hit in progress.
    pub cur: usize,
    /// The capture or `stop when` asked for.
    pub k: usize,
    /// The row being filled.
    pub row: Row,
    /// A `stop when` held at this hit.
    pub when_held: bool,
    /// Why the experiment ended (`R_*`; `R_NONE` while it runs).
    pub reason: u8,
    /// The probe whose hit ended it (`NO_PROBE` if none).
    pub stop_probe: u8,
    /// The `stop when` that held (`NO_PROBE` if none).
    pub stop_when: u8,
    /// The sequence number of the last hit recorded when it ended.
    pub stop_seq: u64,
}

/// A new experiment.
pub fn new(plan: Plan) -> Engine {
    Engine {
        plan,
        probes: [EMPTY_PROBE_STATE; MAX_PROBES],
        seq: 0,
        hits: 0,
        phase: PH_IDLE,
        cur: 0,
        k: 0,
        row: EMPTY_ROW,
        when_held: false,
        reason: R_NONE,
        stop_probe: NO_PROBE,
        stop_when: NO_PROBE,
        stop_seq: 0,
    }
}

/// The experiment has ended.
pub fn ended(e: &Engine) -> bool {
    e.phase == PH_ENDED
}

fn valid_class(cls: u8) -> bool {
    cls == C_SIGNED || cls == C_UNSIGNED || cls == C_POINTER || cls == C_FLOAT || cls == C_TEXT || cls == C_ERROR
}

fn valid_verdict(v: u8) -> bool {
    v == V_TRUE || v == V_FALSE || v == V_ERROR
}

/// A hit of probe `probe` by thread `thread` at `pc`.
pub fn hit(e: &mut Engine, probe: usize, thread: u32, pc: u64) -> Result<Ask, Error> {
    if e.phase == PH_ENDED {
        return Err(Error::Finished);
    }
    if e.phase != PH_IDLE {
        return Err(Error::Phase);
    }
    if probe >= e.plan.n || probe >= MAX_PROBES {
        return Err(Error::BadProbe);
    }
    if e.probes[probe].disabled {
        e.probes[probe].late = inc(e.probes[probe].late);
        return Ok(Ask::Resume);
    }
    e.hits = inc(e.hits);
    e.probes[probe].hits = inc(e.probes[probe].hits);
    e.cur = probe;
    e.k = 0;
    e.when_held = false;
    e.row = EMPTY_ROW;
    e.row.nth = e.probes[probe].hits;
    e.row.thread = thread;
    e.row.pc = pc;
    if e.plan.has_cond[probe] {
        e.phase = PH_COND;
        return Ok(Ask::Cond { probe: probe as u8 });
    }
    Ok(begin_record(e))
}

/// The verdict of the probe's condition.
pub fn cond(e: &mut Engine, verdict: u8) -> Result<Ask, Error> {
    if e.phase == PH_ENDED {
        return Err(Error::Finished);
    }
    if e.phase != PH_COND || e.cur >= MAX_PROBES {
        return Err(Error::Phase);
    }
    if !valid_verdict(verdict) {
        return Err(Error::BadValue);
    }
    let p = e.cur;
    if verdict == V_TRUE {
        return Ok(begin_record(e));
    }
    if verdict == V_ERROR {
        e.probes[p].cond_errors = inc(e.probes[p].cond_errors);
    } else {
        e.probes[p].cond_false = inc(e.probes[p].cond_false);
    }
    e.phase = PH_IDLE;
    if e.plan.max_hits > 0 && e.hits >= e.plan.max_hits {
        return Ok(stop(e, R_BUDGET, NO_PROBE));
    }
    Ok(Ask::Resume)
}

fn begin_record(e: &mut Engine) -> Ask {
    let p = e.cur;
    if p >= MAX_PROBES {
        e.phase = PH_IDLE;
        return Ask::Resume;
    }
    e.row.seq = inc(e.seq);
    e.k = 0;
    if e.plan.ncaps[p] > 0 {
        e.phase = PH_CAP;
        return Ask::Capture { probe: p as u8, k: 0 };
    }
    after_captures(e)
}

/// The value of the capture asked for: its class (`C_*`), bits, text, and
/// whether the shell already cut the text.
pub fn capture(e: &mut Engine, cls: u8, bits: u64, text: &[u8], cut: bool) -> Result<Ask, Error> {
    if e.phase == PH_ENDED {
        return Err(Error::Finished);
    }
    if e.phase != PH_CAP || e.cur >= MAX_PROBES || e.k >= MAX_CAPS {
        return Err(Error::Phase);
    }
    if !valid_class(cls) {
        return Err(Error::BadValue);
    }
    let p = e.cur;
    let k = e.k;
    let c = cell(cls, bits, text, cut);
    e.row.cells[k] = c;
    e.row.ncells = k + 1;
    e.k = k + 1;
    if e.k < e.plan.ncaps[p] && e.k < MAX_CAPS {
        return Ok(Ask::Capture { probe: p as u8, k: e.k as u8 });
    }
    Ok(after_captures(e))
}

fn after_captures(e: &mut Engine) -> Ask {
    let p = e.cur;
    if p >= MAX_PROBES {
        e.phase = PH_IDLE;
        return Ask::Resume;
    }
    if e.plan.depth[p] > 0 {
        e.phase = PH_PATH;
        return Ask::Path { probe: p as u8, depth: e.plan.depth[p] };
    }
    commit(e)
}

/// The call-path digest of the hit.
pub fn path(e: &mut Engine, digest: u64) -> Result<Ask, Error> {
    if e.phase == PH_ENDED {
        return Err(Error::Finished);
    }
    if e.phase != PH_PATH || e.cur >= MAX_PROBES {
        return Err(Error::Phase);
    }
    e.row.path = digest;
    Ok(commit(e))
}

/// Records the row of the hit in progress, then asks for the stop
/// conditions.
fn commit(e: &mut Engine) -> Ask {
    let p = e.cur;
    if p >= MAX_PROBES {
        e.phase = PH_IDLE;
        return Ask::Resume;
    }
    e.seq = e.row.seq;
    let row = e.row;
    let depth = e.plan.depth[p];
    record_row(&mut e.probes[p], row, depth);
    next_when(e, 0)
}

/// Adds a recorded row to the probe's rows and counters.
fn record_row(ps: &mut ProbeState, row: Row, depth: u8) {
    ps.recorded = inc(ps.recorded);
    if ps.nfirst < ROWS {
        ps.first[ps.nfirst] = row;
        ps.nfirst += 1;
    }
    let at = (ps.nlast % ROWS as u64) as usize;
    ps.last[at] = row;
    ps.nlast = inc(ps.nlast);
    count(&mut ps.threads, row.seq, row.thread as u64);
    if depth > 0 {
        count(&mut ps.paths, row.seq, row.path);
    }
    add_cells(ps, row);
}

/// Adds the captured values of a recorded row to the capture tables (only
/// now: a hit dropped half-way changes nothing).
fn add_cells(ps: &mut ProbeState, row: Row) {
    let mut k = 0;
    while k < row.ncells && k < MAX_CAPS {
        add(&mut ps.stats[k], row.seq, row.cells[k]);
        k += 1;
    }
}

/// Whether `stop when` condition `k` is evaluated at probe `p`.
fn when_applies(e: &Engine, k: usize, p: usize) -> bool {
    if k >= MAX_WHEN {
        return false;
    }
    let at = e.plan.when_at[k];
    at == NO_PROBE || at as usize == p
}

/// The first `stop when` at or after `from` evaluated at probe `p` (or
/// `nwhen`).
fn find_when(e: &Engine, from: usize, p: usize) -> usize {
    let n = if e.plan.nwhen <= MAX_WHEN { e.plan.nwhen } else { MAX_WHEN };
    let mut k = from;
    while k < n {
        if when_applies(e, k, p) {
            return k;
        }
        k += 1;
    }
    n
}

fn next_when(e: &mut Engine, from: usize) -> Ask {
    let p = e.cur;
    let n = if e.plan.nwhen <= MAX_WHEN { e.plan.nwhen } else { MAX_WHEN };
    let k = find_when(e, from, p);
    if k < n {
        e.k = k;
        e.phase = PH_WHEN;
        return Ask::When { probe: p as u8, k: k as u8 };
    }
    decide(e)
}

/// The verdict of the `stop when` condition asked for.
pub fn when(e: &mut Engine, verdict: u8) -> Result<Ask, Error> {
    if e.phase == PH_ENDED {
        return Err(Error::Finished);
    }
    if e.phase != PH_WHEN || e.cur >= MAX_PROBES || e.k >= MAX_WHEN {
        return Err(Error::Phase);
    }
    if !valid_verdict(verdict) {
        return Err(Error::BadValue);
    }
    let p = e.cur;
    if verdict == V_TRUE {
        if !e.when_held {
            e.when_held = true;
            e.stop_when = e.k as u8;
        }
        return Ok(decide(e));
    }
    if verdict == V_ERROR {
        e.probes[p].when_errors = inc(e.probes[p].when_errors);
    }
    let from = e.k + 1;
    Ok(next_when(e, from))
}

/// Every probe is disabled.
fn all_disabled(e: &Engine) -> bool {
    let n = if e.plan.n <= MAX_PROBES { e.plan.n } else { MAX_PROBES };
    let mut i = 0;
    while i < n {
        if !e.probes[i].disabled {
            return false;
        }
        i += 1;
    }
    true
}

/// After a recorded hit: stop, disable the probe, or resume.
fn decide(e: &mut Engine) -> Ask {
    let p = e.cur;
    e.phase = PH_IDLE;
    if p >= MAX_PROBES {
        return Ask::Resume;
    }
    let pu = p as u8;
    if e.when_held {
        return stop(e, R_WHEN, pu);
    }
    let rec = e.probes[p].recorded;
    if e.plan.after_of[p] > 0 && rec >= e.plan.after_of[p] {
        return stop(e, R_AFTER_OF, pu);
    }
    if e.plan.after > 0 && e.seq >= e.plan.after {
        return stop(e, R_AFTER, pu);
    }
    if e.plan.max_hits > 0 && e.hits >= e.plan.max_hits {
        return stop(e, R_BUDGET, pu);
    }
    if e.plan.limit[p] > 0 && rec >= e.plan.limit[p] {
        e.probes[p].disabled = true;
        e.probes[p].disabled_at = e.seq;
        if all_disabled(e) && !e.plan.run_on {
            return stop(e, R_LIMITS, pu);
        }
        return Ask::Disable { probe: pu };
    }
    Ask::Resume
}

fn stop(e: &mut Engine, reason: u8, probe: u8) -> Ask {
    e.phase = PH_ENDED;
    e.reason = reason;
    e.stop_probe = probe;
    e.stop_seq = e.seq;
    Ask::Stop { reason }
}

/// The experiment ends for `reason` (`R_EXITED`, `R_SIGNAL`, `R_DEADLINE`,
/// `R_INTERRUPTED`, `R_ERROR`), whatever it was waiting for. A hit in
/// progress is dropped (not recorded). Ending an ended experiment keeps its
/// first reason.
pub fn end(e: &mut Engine, reason: u8) -> Ask {
    if e.phase == PH_ENDED {
        return Ask::Stop { reason: e.reason };
    }
    stop(e, reason, NO_PROBE)
}

// ---------------------------------------------------------------------------
// What is worth keeping details of

/// Hit `seq` is one the tables name: a first or last row of a probe, the
/// hit of an extreme value, the first hit of a frequent value, of a call
/// path or of a thread. The shell keeps the details (full value texts,
/// frames) of these hits only.
pub fn retained(e: &Engine, seq: u64) -> bool {
    if seq == 0 {
        return false;
    }
    let n = if e.plan.n <= MAX_PROBES { e.plan.n } else { MAX_PROBES };
    let mut i = 0;
    while i < n {
        if probe_retains(&e.probes[i], seq) {
            return true;
        }
        i += 1;
    }
    false
}

fn probe_retains(ps: &ProbeState, seq: u64) -> bool {
    let nl = if ps.nlast < ROWS as u64 { ps.nlast as usize } else { ROWS };
    if rows_have(&ps.first, ps.nfirst, seq) {
        return true;
    }
    if rows_have(&ps.last, nl, seq) {
        return true;
    }
    if counter_has(&ps.paths, seq) {
        return true;
    }
    if counter_has(&ps.threads, seq) {
        return true;
    }
    stats_have(&ps.stats, seq)
}

fn rows_have(rows: &[Row; ROWS], n: usize, seq: u64) -> bool {
    let mut i = 0;
    while i < n && i < ROWS {
        if rows[i].seq == seq {
            return true;
        }
        i += 1;
    }
    false
}

fn counter_has(c: &Counter, seq: u64) -> bool {
    let mut i = 0;
    while i < c.n && i < crate::SLOTS {
        if c.slots[i].first == seq {
            return true;
        }
        i += 1;
    }
    false
}

fn stats_have(st: &[Stats; MAX_CAPS], seq: u64) -> bool {
    let mut k = 0;
    while k < MAX_CAPS {
        if crate::report::stats_names(&st[k], seq) {
            return true;
        }
        k += 1;
    }
    false
}

/// The class of capture `k` of probe `p` so far: its numbers' class, or
/// `C_TEXT` / `C_ERROR` when it had none, `C_NONE` before any value.
pub fn capture_class(e: &Engine, p: usize, k: usize) -> u8 {
    if p >= MAX_PROBES || k >= MAX_CAPS {
        return C_NONE;
    }
    let st = &e.probes[p].stats[k];
    if st.num_cls != C_NONE {
        st.num_cls
    } else if st.n == 0 {
        C_NONE
    } else if st.errors >= st.n {
        C_ERROR
    } else {
        C_TEXT
    }
}
