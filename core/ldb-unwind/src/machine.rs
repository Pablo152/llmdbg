//! One unwind step as a request/reply state machine.
//!
//! # Protocol
//!
//! ```text
//! let mut ctx = UnwindContext::new();          // caller-owned scratch, reused
//! let mut st = State::new(frame);              // frame 0: Frame::innermost(regs)
//! let mut reply = Reply::None;
//! let mut secs = Sections::none();
//! loop {
//!     match step(secs, st, reply, &mut ctx)? {
//!         Outcome::Continue(s) => { st = s; reply = Reply::None; }
//!         Outcome::Need(s, req) => { st = s; reply = answer(req, &mut secs); }
//!         Outcome::Done(caller) => break caller,   // unwind `caller` next
//!         Outcome::Stop(why) => ..,                // no caller frame
//!     }
//! }
//! ```
//!
//! * `step` consumes exactly one reply, or does one action (one request,
//!   one register rule, one operation of a DWARF expression, or the whole
//!   FDE search and row computation). It never loops over replies, so every
//!   call terminates; `run` repeats it under explicit fuel.
//! * Requests and their replies:
//!   - `Request::Sections { pc }`: the unwind sections of the module
//!     containing `pc` (the lookup PC). Answer `Reply::Sections(info)`
//!     describing them and, from that `step` on, pass their bytes as
//!     `secs` to every `step` of this unwind; or `Reply::NoSections`.
//!     Before this reply, and after `NoSections`, `secs` is ignored.
//!   - `Request::Memory { addr, size }`: `size` (1 to 8) bytes at `addr` as
//!     a little-endian number, `Reply::Memory(v)`, or `Reply::Unreadable`.
//!     The unwinder's own reads are 8 bytes; smaller ones come from
//!     expressions (`DW_OP_deref_size`).
//!   - `Request::Code { addr }`: the `CODE_WINDOW` bytes at `addr`,
//!     `Reply::Code(bytes)`, or `Reply::Unreadable`.
//!   - `Request::Expr(r)`: a request of a CFI DWARF expression that the
//!     unwinder cannot answer itself (`DW_OP_xderef`, TLS, `.debug_addr`,
//!     base types, ...), forwarded as is: `Reply::Expr(answer)` as for
//!     ldb-expr, or `Reply::Unreadable`. Register, CFA and plain memory
//!     requests of expressions are not forwarded: registers and the CFA are
//!     answered from the frame, memory becomes `Request::Memory`.
//! * A reply of the wrong kind, a reply when nothing was asked, or
//!   `Reply::None` when something was, is `Error::UnexpectedReply`; memory
//!   contents wider than the size asked are `Error::BadReply`.
//!
//! # The `UnwindContext`
//!
//! ldb-cfi's interpreter state is about 28 KB. It is owned by the caller
//! and passed as `&mut` to every `step`, but only the one step that computes
//! the row uses it; that step resets it first and copies the 17 rules this
//! frame needs into the `State`. So the state stays small (about 2 KB, most
//! of it the expression evaluator's stack) and `Copy`, no 28 KB value is
//! copied per step, and nothing flows between calls through the context: a
//! caller may pass a different context to every step and get the same
//! results.
//!
//! # Register rules (x86-64)
//!
//! The return address column's rule gives the caller's PC; `undefined` (or
//! no rule) there means the outermost frame. Unspecified rules: rsp is the
//! CFA, callee-saved registers keep their value, the other registers are
//! unknown in the caller. A register whose saved slot cannot be read, or
//! whose expression fails, is unknown; the same failure for the CFA or the
//! return address stops the unwind.

use crate::lookup::{find_row, slot_reg, Source};
use crate::x86_64::{
    call_ends_at, is_callee_saved, slot_aligned, ADDRESS_SIZE, CODE_WINDOW, ENTRY_CFA, FP, FP_CFA,
    FP_RETURN_ADDRESS, FP_SAVED_FP, NREGS, PC, SP,
};
use crate::{Error, Frame, Regs, SectionInfo, Sections, Stop, Strategy};
use ldb_bytes::read;
use ldb_cfi::{CfaRule, RegRule, UnwindContext};
use ldb_expr::eval::mask;
use ldb_expr::{Encoding, Location};

/// Something the unwinder needs from outside. See the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// The unwind sections of the module containing `pc`.
    Sections { pc: u64 },
    /// `size` bytes of memory at `addr`, little-endian.
    Memory { addr: u64, size: u8 },
    /// `CODE_WINDOW` bytes of memory at `addr` (for the return-address
    /// heuristic).
    Code { addr: u64 },
    /// A request of a DWARF expression, forwarded.
    Expr(ldb_expr::Request),
}

/// The answer to the previous request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// No request is outstanding.
    None,
    /// The module's unwind sections are these; their bytes come with every
    /// following `step`.
    Sections(SectionInfo),
    /// The PC is in no module the caller knows.
    NoSections,
    /// Memory contents.
    Memory(u64),
    /// Code bytes.
    Code([u8; CODE_WINDOW]),
    /// The memory cannot be read (or the forwarded request not answered).
    Unreadable,
    /// The answer to a forwarded expression request.
    Expr(ldb_expr::Reply),
}

/// The result of one `step`.
#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    /// Call `step` again with `Reply::None`.
    Continue(State),
    /// Answer the request in the next `step`.
    Need(State, Request),
    /// The caller's frame.
    Done(Frame),
    /// No caller frame, for this reason.
    Stop(Stop),
}

/// Where the step is. Phases ending in a wait take a reply.
#[derive(Debug, Clone, Copy)]
enum Phase {
    /// Ask for the sections.
    Start,
    WaitSections,
    /// Find the FDE and the row.
    Lookup,
    /// No CFI: try the fallbacks.
    Fallback,
    /// Compute the CFA.
    Cfa,
    /// An expression is running; the reply to feed its next step.
    Expr(ldb_expr::State, ldb_expr::Reply),
    /// Waiting for memory on behalf of an expression, of this size.
    ExprMemory(ldb_expr::State, u8),
    /// Waiting for the answer to a forwarded expression request.
    ExprForward(ldb_expr::State),
    /// Apply the rule of slot `slot`.
    Slot,
    /// Waiting for the saved value of slot `slot` (at `addr`).
    SlotMemory,
    /// Waiting for `[sp]` at a function's entry.
    EntryRa,
    /// Waiting for `[sp]`, a candidate return address.
    SpRa,
    /// Waiting for the code before the candidate (in `saved`).
    SpCode,
    /// Waiting for the saved frame pointer.
    FpSaved,
    /// Waiting for the return address of a frame-pointer frame.
    FpRa,
}

/// The state of one unwind step. Fixed size, `Copy`; fields are private.
#[derive(Debug, Clone, Copy)]
pub struct State {
    frame: Frame,
    phase: Phase,
    info: SectionInfo,
    has_info: bool,
    source: Source,
    cfa_rule: CfaRule,
    rules: [RegRule; NREGS],
    signal: bool,
    offset_size: u8,
    /// The running expression: (offset, length) in the row's section;
    /// whether it computes the CFA; whether it is a value expression.
    ex_off: usize,
    ex_len: usize,
    ex_cfa: bool,
    ex_val: bool,
    /// Why the expression's last request went unanswered.
    miss: Stop,
    cfa: u64,
    slot: usize,
    out: Regs,
    /// The address of the last memory request.
    addr: u64,
    /// The saved frame pointer, or the candidate return address.
    saved: u64,
    steps: u64,
}

const NO_INFO: SectionInfo = SectionInfo {
    eh_frame_hdr_addr: 0,
    eh_frame_addr: 0,
    has_text_base: false,
    text_base: 0,
    has_data_base: false,
    data_base: 0,
    load_bias: 0,
    has_function_start: false,
    function_start: 0,
};

impl State {
    /// A step that unwinds `frame`.
    pub fn new(frame: Frame) -> State {
        State {
            frame,
            phase: Phase::Start,
            info: NO_INFO,
            has_info: false,
            source: Source::EhFrame,
            cfa_rule: CfaRule::Unspecified,
            rules: [RegRule::Unspecified; NREGS],
            signal: false,
            offset_size: 4,
            ex_off: 0,
            ex_len: 0,
            ex_cfa: false,
            ex_val: false,
            miss: Stop::NoStrategy,
            cfa: 0,
            slot: 0,
            out: Regs::empty(),
            addr: 0,
            saved: 0,
            steps: 0,
        }
    }

    /// The frame being unwound.
    pub fn frame(self) -> Frame {
        self.frame
    }

    /// Number of `step` calls so far.
    pub fn steps(self) -> u64 {
        self.steps
    }

    /// True if a request is outstanding.
    pub fn waiting(self) -> bool {
        matches!(
            self.phase,
            Phase::WaitSections
                | Phase::ExprMemory(_, _)
                | Phase::ExprForward(_)
                | Phase::SlotMemory
                | Phase::EntryRa
                | Phase::SpRa
                | Phase::SpCode
                | Phase::FpSaved
                | Phase::FpRa
        )
    }

    /// The CFA, once computed (0 before).
    pub fn cfa(self) -> u64 {
        self.cfa
    }
}

fn proceed(s: State) -> Result<Outcome, Error> {
    Ok(Outcome::Continue(s))
}

fn stop(why: Stop) -> Result<Outcome, Error> {
    Ok(Outcome::Stop(why))
}

/// A memory reply for a request of `size` bytes: `Some(v)`, or `None` if
/// unreadable.
fn memory_value(reply: Reply, size: u8) -> Result<Option<u64>, Error> {
    match reply {
        Reply::Memory(v) => {
            if mask(v, size) == v {
                Ok(Some(v))
            } else {
                Err(Error::BadReply)
            }
        }
        Reply::Unreadable => Ok(None),
        _ => Err(Error::UnexpectedReply),
    }
}

/// True if `cfa` may be the CFA of `f`: above its callee's. Not checked
/// across a signal frame (`pc_exact` below frame 0), whose handler may run
/// on another stack.
fn increasing(f: Frame, cfa: u64) -> bool {
    if f.has_callee_cfa && !f.pc_exact {
        cfa > f.callee_cfa
    } else {
        true
    }
}

fn frame_pc(f: Frame) -> u64 {
    f.regs.pc().unwrap_or(0)
}

fn cfi_strategy(src: Source) -> Strategy {
    match src {
        Source::EhFrame => Strategy::CfiEhFrame,
        Source::DebugFrame => Strategy::CfiDebugFrame,
    }
}

// ------------------------------------------------------------------ start

fn start(s: State) -> Result<Outcome, Error> {
    match s.frame.regs.pc() {
        None => stop(Stop::RegisterUnknown(PC)),
        Some(pc) => {
            let mut n = s;
            n.phase = Phase::WaitSections;
            Ok(Outcome::Need(
                n,
                Request::Sections {
                    pc: s.frame.lookup_pc(pc),
                },
            ))
        }
    }
}

fn on_sections(s: State, reply: Reply) -> Result<Outcome, Error> {
    let mut n = s;
    match reply {
        Reply::Sections(info) => {
            n.info = info;
            n.has_info = true;
            n.phase = Phase::Lookup;
            proceed(n)
        }
        Reply::NoSections => {
            n.phase = Phase::Fallback;
            proceed(n)
        }
        _ => Err(Error::UnexpectedReply),
    }
}

fn lookup(secs: Sections, s: State, ctx: &mut UnwindContext) -> Result<Outcome, Error> {
    let lpc = s.frame.lookup_pc(frame_pc(s.frame));
    let mut n = s;
    match find_row(secs, s.info, lpc, ctx) {
        Err(e) => stop(Stop::BadCfi(e)),
        Ok(None) => {
            n.phase = Phase::Fallback;
            proceed(n)
        }
        Ok(Some(row)) => {
            n.source = row.source;
            n.cfa_rule = row.cfa;
            n.rules = row.rules;
            n.signal = row.signal;
            n.offset_size = row.offset_size;
            n.phase = Phase::Cfa;
            proceed(n)
        }
    }
}

// -------------------------------------------------------------------- CFA

fn cfa(s: State) -> Result<Outcome, Error> {
    match s.cfa_rule {
        CfaRule::RegisterOffset(r, o) => match s.frame.regs.get(r) {
            Some(v) => cfa_known(s, v.wrapping_add(o as u64)),
            None => stop(Stop::RegisterUnknown(r)),
        },
        CfaRule::Expression(off, len) => start_expr(s, off, len, true, true),
        CfaRule::Unspecified => stop(Stop::BadCfi(ldb_cfi::Error::BadCfaRule)),
    }
}

fn cfa_known(s: State, c: u64) -> Result<Outcome, Error> {
    if !increasing(s.frame, c) {
        return stop(Stop::CfaNotIncreasing);
    }
    let mut n = s;
    n.cfa = c;
    n.slot = 0;
    n.out = Regs::empty();
    n.phase = Phase::Slot;
    proceed(n)
}

// ------------------------------------------------------------ expressions

/// Starts the expression at (`off`, `len`) of the row's section: for the
/// CFA (`is_cfa`), or for the current slot as an address or a value
/// (`is_val`). Register rules get the CFA pushed first.
fn start_expr(
    s: State,
    off: usize,
    len: usize,
    is_cfa: bool,
    is_val: bool,
) -> Result<Outcome, Error> {
    let mut n = s;
    n.ex_off = off;
    n.ex_len = len;
    n.ex_cfa = is_cfa;
    n.ex_val = is_val;
    n.miss = Stop::BadExpression(ldb_expr::Error::Unavailable);
    let enc = Encoding {
        version: 5,
        address_size: ADDRESS_SIZE,
        offset_size: s.offset_size,
    };
    match ldb_expr::State::value(enc, s.info.load_bias) {
        Ok(e) => push_initial(n, e),
        Err(err) => expr_error(n, err),
    }
}

fn push_initial(s: State, e: ldb_expr::State) -> Result<Outcome, Error> {
    let mut n = s;
    if s.ex_cfa {
        n.phase = Phase::Expr(e, ldb_expr::Reply::None);
        return proceed(n);
    }
    match e.with_value(s.cfa) {
        Ok(e2) => {
            n.phase = Phase::Expr(e2, ldb_expr::Reply::None);
            proceed(n)
        }
        Err(err) => expr_error(n, err),
    }
}

/// The bytes of the running expression.
fn expr_bytes<'a>(secs: Sections<'a>, s: State) -> Result<&'a [u8], Error> {
    let data = match s.source {
        Source::EhFrame => secs.eh_frame,
        Source::DebugFrame => secs.debug_frame,
    };
    match read::sub(data, s.ex_off, s.ex_len) {
        Ok(b) => Ok(b),
        Err(_) => Err(Error::SectionsChanged),
    }
}

fn expr_step(
    secs: Sections,
    s: State,
    e: ldb_expr::State,
    r: ldb_expr::Reply,
) -> Result<Outcome, Error> {
    let bytes = expr_bytes(secs, s)?;
    match ldb_expr::step(bytes, e, r) {
        Ok(o) => expr_outcome(s, o),
        Err(err) => expr_error(s, err),
    }
}

fn expr_outcome(s: State, o: ldb_expr::Outcome) -> Result<Outcome, Error> {
    match o {
        ldb_expr::Outcome::Continue(e) => answer_internal(s, e, ldb_expr::Reply::None),
        ldb_expr::Outcome::Need(e, req) => expr_need(s, e, req),
        ldb_expr::Outcome::Piece(_, _) => expr_error(s, ldb_expr::Error::BadLocation),
        ldb_expr::Outcome::Done(f) => match f.location {
            Location::Value(v) => expr_value(s, v.bits),
            _ => expr_error(s, ldb_expr::Error::BadLocation),
        },
    }
}

/// Continues the expression with `r` as the reply to its next step.
fn answer_internal(s: State, e: ldb_expr::State, r: ldb_expr::Reply) -> Result<Outcome, Error> {
    let mut n = s;
    n.phase = Phase::Expr(e, r);
    proceed(n)
}

/// An internal answer that is not available, for this reason.
fn answer_missing(s: State, e: ldb_expr::State, why: Stop) -> Result<Outcome, Error> {
    let mut n = s;
    n.miss = why;
    n.phase = Phase::Expr(e, ldb_expr::Reply::Unavailable);
    proceed(n)
}

fn answer_register(s: State, e: ldb_expr::State, reg: u64) -> Result<Outcome, Error> {
    match s.frame.regs.get(reg) {
        Some(v) => answer_internal(s, e, ldb_expr::Reply::Value(v)),
        None => answer_missing(s, e, Stop::RegisterUnknown(reg)),
    }
}

fn answer_cfa(s: State, e: ldb_expr::State) -> Result<Outcome, Error> {
    if s.ex_cfa {
        answer_missing(s, e, Stop::BadExpression(ldb_expr::Error::Unavailable))
    } else {
        answer_internal(s, e, ldb_expr::Reply::Value(s.cfa))
    }
}

fn expr_need(s: State, e: ldb_expr::State, req: ldb_expr::Request) -> Result<Outcome, Error> {
    let mut n = s;
    match req {
        ldb_expr::Request::Register { reg } => answer_register(s, e, reg),
        ldb_expr::Request::Cfa => answer_cfa(s, e),
        // The called expression would have to come from `.debug_info`; CFI
        // expressions have no unit to call into.
        ldb_expr::Request::CallUnit { die: _ } | ldb_expr::Request::CallRef { die: _ } => {
            answer_missing(s, e, Stop::BadExpression(ldb_expr::Error::Unavailable))
        }
        ldb_expr::Request::Memory { addr, size } => {
            n.addr = addr;
            n.phase = Phase::ExprMemory(e, size);
            Ok(Outcome::Need(n, Request::Memory { addr, size }))
        }
        _ => {
            n.phase = Phase::ExprForward(e);
            Ok(Outcome::Need(n, Request::Expr(req)))
        }
    }
}

fn on_expr_memory(s: State, e: ldb_expr::State, size: u8, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, size)?;
    match m {
        Some(v) => answer_internal(s, e, ldb_expr::Reply::Value(v)),
        None => answer_missing(s, e, Stop::MemoryUnreadable(s.addr)),
    }
}

fn on_expr_forward(s: State, e: ldb_expr::State, reply: Reply) -> Result<Outcome, Error> {
    match reply {
        Reply::Expr(r) => answer_internal(s, e, r),
        Reply::Unreadable => {
            answer_missing(s, e, Stop::BadExpression(ldb_expr::Error::Unavailable))
        }
        _ => Err(Error::UnexpectedReply),
    }
}

/// An evaluator error: the caller's fault for reply errors, otherwise the
/// expression failed.
fn expr_error(s: State, err: ldb_expr::Error) -> Result<Outcome, Error> {
    match err {
        ldb_expr::Error::UnexpectedReply => Err(Error::UnexpectedReply),
        ldb_expr::Error::BadReply => Err(Error::BadReply),
        ldb_expr::Error::Unavailable => expr_failed(s, s.miss),
        _ => expr_failed(s, Stop::BadExpression(err)),
    }
}

/// The expression failed: fatal for the CFA and the return address, the
/// register is unknown otherwise.
fn expr_failed(s: State, why: Stop) -> Result<Outcome, Error> {
    if s.ex_cfa {
        return stop(why);
    }
    slot_missing(s, why)
}

fn expr_value(s: State, v: u64) -> Result<Outcome, Error> {
    if s.ex_cfa {
        cfa_known(s, v)
    } else if s.ex_val {
        slot_set(s, v)
    } else {
        read_slot(s, v)
    }
}

// ------------------------------------------------------------- registers

fn slot(s: State) -> Result<Outcome, Error> {
    if s.slot >= NREGS {
        return finish(s);
    }
    let reg = slot_reg(s.slot);
    // A local copy: a `match` on the array element itself makes Aeneas fail
    // ("Not allowed to expand enumerations with several variants").
    let rule = s.rules[s.slot];
    match rule {
        RegRule::Unspecified => slot_unspecified(s, reg),
        RegRule::Undefined => slot_undefined(s),
        RegRule::SameValue => slot_from(s, reg),
        RegRule::Offset(o) => read_slot(s, s.cfa.wrapping_add(o as u64)),
        RegRule::ValOffset(o) => slot_set(s, s.cfa.wrapping_add(o as u64)),
        RegRule::Register(r) => slot_from(s, r),
        RegRule::Expression(off, len) => start_expr(s, off, len, false, false),
        RegRule::ValExpression(off, len) => start_expr(s, off, len, false, true),
        RegRule::Architectural => slot_unknown(s),
    }
}

/// The ABI default: rsp is the CFA, callee-saved registers keep their
/// value, others are lost. No rule for the return address: outermost.
fn slot_unspecified(s: State, reg: u64) -> Result<Outcome, Error> {
    if s.slot == 0 {
        stop(Stop::Outermost)
    } else if reg == SP {
        slot_set(s, s.cfa)
    } else if is_callee_saved(reg) {
        slot_from(s, reg)
    } else {
        slot_unknown(s)
    }
}

fn slot_undefined(s: State) -> Result<Outcome, Error> {
    if s.slot == 0 {
        stop(Stop::Outermost)
    } else {
        slot_unknown(s)
    }
}

/// The slot takes the current frame's value of `reg`.
fn slot_from(s: State, reg: u64) -> Result<Outcome, Error> {
    match s.frame.regs.get(reg) {
        Some(v) => slot_set(s, v),
        None => slot_missing(s, Stop::RegisterUnknown(reg)),
    }
}

fn read_slot(s: State, addr: u64) -> Result<Outcome, Error> {
    let mut n = s;
    n.addr = addr;
    n.phase = Phase::SlotMemory;
    Ok(Outcome::Need(n, Request::Memory { addr, size: 8 }))
}

fn on_slot_memory(s: State, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, 8)?;
    match m {
        Some(v) => slot_set(s, v),
        None => slot_missing(s, Stop::MemoryUnreadable(s.addr)),
    }
}

/// The slot's value cannot be had: fatal for the return address.
fn slot_missing(s: State, why: Stop) -> Result<Outcome, Error> {
    if s.slot == 0 {
        stop(why)
    } else {
        slot_unknown(s)
    }
}

fn slot_set(s: State, v: u64) -> Result<Outcome, Error> {
    let mut n = s;
    n.out = s.out.with(slot_reg(s.slot), v);
    next_slot(n)
}

fn slot_unknown(s: State) -> Result<Outcome, Error> {
    let mut n = s;
    n.out = s.out.without(slot_reg(s.slot));
    next_slot(n)
}

fn next_slot(s: State) -> Result<Outcome, Error> {
    let mut n = s;
    if s.slot < NREGS {
        n.slot = s.slot + 1;
    }
    n.phase = Phase::Slot;
    proceed(n)
}

fn finish(s: State) -> Result<Outcome, Error> {
    let pc = s.out.pc().unwrap_or(0);
    if pc == 0 {
        return stop(Stop::PcZero);
    }
    Ok(Outcome::Done(Frame {
        regs: s.out,
        pc_exact: s.signal,
        has_callee_cfa: true,
        callee_cfa: s.cfa,
        strategy: cfi_strategy(s.source),
    }))
}

// ------------------------------------------------------------- fallbacks

fn fallback(s: State) -> Result<Outcome, Error> {
    let f = s.frame;
    if f.pc_exact && s.has_info && s.info.has_function_start && s.info.function_start == frame_pc(f)
    {
        return entry(s);
    }
    if f.pc_exact {
        return sp_try(s);
    }
    fp_try(s)
}

/// The stack pointer, if known, slot-aligned and not near the top of the
/// address space.
fn usable_sp(f: Frame) -> Option<u64> {
    match f.regs.sp() {
        Some(sp) => {
            if slot_aligned(sp) && sp <= u64::MAX - FP_CFA {
                Some(sp)
            } else {
                None
            }
        }
        None => None,
    }
}

fn entry(s: State) -> Result<Outcome, Error> {
    match usable_sp(s.frame) {
        Some(sp) => {
            let mut n = s;
            n.addr = sp;
            n.phase = Phase::EntryRa;
            Ok(Outcome::Need(n, Request::Memory { addr: sp, size: 8 }))
        }
        None => fp_try(s),
    }
}

fn on_entry_ra(s: State, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, 8)?;
    match m {
        Some(ra) => sp_frame(s, ra, Strategy::EntryPoint),
        None => stop(Stop::MemoryUnreadable(s.addr)),
    }
}

fn sp_try(s: State) -> Result<Outcome, Error> {
    match usable_sp(s.frame) {
        Some(sp) => {
            let mut n = s;
            n.addr = sp;
            n.phase = Phase::SpRa;
            Ok(Outcome::Need(n, Request::Memory { addr: sp, size: 8 }))
        }
        None => fp_try(s),
    }
}

fn on_sp_ra(s: State, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, 8)?;
    match m {
        Some(ra) => sp_code(s, ra),
        None => fp_try(s),
    }
}

fn sp_code(s: State, ra: u64) -> Result<Outcome, Error> {
    if ra < CODE_WINDOW as u64 {
        return fp_try(s);
    }
    let mut n = s;
    n.saved = ra;
    n.phase = Phase::SpCode;
    Ok(Outcome::Need(
        n,
        Request::Code {
            addr: ra - CODE_WINDOW as u64,
        },
    ))
}

fn on_sp_code(s: State, reply: Reply) -> Result<Outcome, Error> {
    match reply {
        Reply::Code(bytes) => {
            if call_ends_at(bytes, s.saved) {
                sp_frame(s, s.saved, Strategy::ReturnAddressAtSp)
            } else {
                fp_try(s)
            }
        }
        Reply::Unreadable => fp_try(s),
        _ => Err(Error::UnexpectedReply),
    }
}

/// Callee-saved registers of `r`, nothing else.
fn callee_saved(r: Regs) -> Regs {
    let mut out = Regs::empty();
    let mut i: u64 = 0;
    while i < NREGS as u64 {
        if is_callee_saved(i) {
            if let Some(v) = r.get(i) {
                out = out.with(i, v);
            }
        }
        i += 1;
    }
    out
}

/// The caller of a frame whose return address is at `[sp]`: CFA and
/// caller's sp are `sp + 8`, callee-saved registers unchanged.
fn sp_frame(s: State, ra: u64, strategy: Strategy) -> Result<Outcome, Error> {
    let sp = s.frame.regs.sp().unwrap_or(0);
    let c = sp.wrapping_add(ENTRY_CFA);
    if !increasing(s.frame, c) {
        return stop(Stop::CfaNotIncreasing);
    }
    if ra == 0 {
        return stop(Stop::PcZero);
    }
    let regs = callee_saved(s.frame.regs).with(SP, c).with(PC, ra);
    Ok(Outcome::Done(Frame {
        regs,
        pc_exact: false,
        has_callee_cfa: true,
        callee_cfa: c,
        strategy,
    }))
}

fn fp_try(s: State) -> Result<Outcome, Error> {
    match s.frame.regs.get(FP) {
        Some(fp) => fp_check(s, fp),
        None => stop(Stop::NoStrategy),
    }
}

/// True if the frame pointer is at or above the stack pointer (when that
/// is known).
fn fp_above_sp(f: Frame, fp: u64) -> bool {
    match f.regs.sp() {
        Some(sp) => fp >= sp,
        None => true,
    }
}

fn fp_check(s: State, fp: u64) -> Result<Outcome, Error> {
    if fp == 0 || !slot_aligned(fp) || fp > u64::MAX - FP_CFA || !fp_above_sp(s.frame, fp) {
        return stop(Stop::NoStrategy);
    }
    let c = fp + FP_CFA;
    if !increasing(s.frame, c) {
        return stop(Stop::CfaNotIncreasing);
    }
    let mut n = s;
    n.cfa = c;
    n.addr = fp + FP_SAVED_FP;
    n.phase = Phase::FpSaved;
    Ok(Outcome::Need(
        n,
        Request::Memory {
            addr: fp + FP_SAVED_FP,
            size: 8,
        },
    ))
}

fn on_fp_saved(s: State, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, 8)?;
    match m {
        Some(v) => fp_ra(s, v),
        None => stop(Stop::MemoryUnreadable(s.addr)),
    }
}

fn fp_ra(s: State, saved: u64) -> Result<Outcome, Error> {
    let fp = s.cfa.wrapping_sub(FP_CFA);
    let a = fp.wrapping_add(FP_RETURN_ADDRESS);
    let mut n = s;
    n.saved = saved;
    n.addr = a;
    n.phase = Phase::FpRa;
    Ok(Outcome::Need(n, Request::Memory { addr: a, size: 8 }))
}

fn on_fp_ra(s: State, reply: Reply) -> Result<Outcome, Error> {
    let m = memory_value(reply, 8)?;
    match m {
        Some(ra) => fp_frame(s, ra),
        None => stop(Stop::MemoryUnreadable(s.addr)),
    }
}

/// The caller of a frame-pointer frame: sp = CFA = fp + 16, the saved
/// frame pointer, the return address; nothing else is known.
fn fp_frame(s: State, ra: u64) -> Result<Outcome, Error> {
    if ra == 0 {
        return stop(Stop::PcZero);
    }
    let regs = Regs::empty().with(SP, s.cfa).with(FP, s.saved).with(PC, ra);
    Ok(Outcome::Done(Frame {
        regs,
        pc_exact: false,
        has_callee_cfa: true,
        callee_cfa: s.cfa,
        strategy: Strategy::FramePointer,
    }))
}

// ---------------------------------------------------------------- driver

/// Phases that take no reply.
fn act(secs: Sections, s: State, reply: Reply, ctx: &mut UnwindContext) -> Result<Outcome, Error> {
    match reply {
        Reply::None => {}
        _ => return Err(Error::UnexpectedReply),
    }
    match s.phase {
        Phase::Start => start(s),
        Phase::Lookup => lookup(secs, s, ctx),
        Phase::Fallback => fallback(s),
        Phase::Cfa => cfa(s),
        Phase::Expr(e, r) => expr_step(secs, s, e, r),
        Phase::Slot => slot(s),
        _ => Err(Error::UnexpectedReply),
    }
}

/// Consumes `reply` to the outstanding request, or does one action. See
/// the module documentation for the protocol. `secs` must hold the bytes
/// of the sections described by the `Reply::Sections` of this unwind (any
/// value before it). `ctx` is scratch for the call-frame interpreter.
pub fn step(
    secs: Sections,
    st: State,
    reply: Reply,
    ctx: &mut UnwindContext,
) -> Result<Outcome, Error> {
    let steps = match st.steps.checked_add(1) {
        Some(n) => n,
        None => return Err(Error::StepLimit),
    };
    let mut s = st;
    s.steps = steps;
    match s.phase {
        Phase::WaitSections => on_sections(s, reply),
        Phase::ExprMemory(e, size) => on_expr_memory(s, e, size, reply),
        Phase::ExprForward(e) => on_expr_forward(s, e, reply),
        Phase::SlotMemory => on_slot_memory(s, reply),
        Phase::EntryRa => on_entry_ra(s, reply),
        Phase::SpRa => on_sp_ra(s, reply),
        Phase::SpCode => on_sp_code(s, reply),
        Phase::FpSaved => on_fp_saved(s, reply),
        Phase::FpRa => on_fp_ra(s, reply),
        _ => act(secs, s, reply, ctx),
    }
}

/// Calls `step` until it returns anything but `Continue`, at most `fuel`
/// times; passes `reply` to the first call and `Reply::None` after that.
/// `Error::OutOfFuel` when the fuel is used up (a CFI expression can loop
/// forever with a backward `DW_OP_skip`).
pub fn run(
    secs: Sections,
    st: State,
    reply: Reply,
    ctx: &mut UnwindContext,
    fuel: u64,
) -> Result<Outcome, Error> {
    let mut s = st;
    let mut r = reply;
    let mut left = fuel;
    while left > 0 {
        match step(secs, s, r, ctx)? {
            Outcome::Continue(n) => {
                s = n;
                r = Reply::None;
                left -= 1;
            }
            other => return Ok(other),
        }
    }
    Err(Error::OutOfFuel)
}
