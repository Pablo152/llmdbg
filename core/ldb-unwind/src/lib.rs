//! The stack unwinder (x86-64 System V): one unwind step, from a frame's
//! registers to its caller's, written as a pure request/reply state machine.
//! The core never reads the target, the module map or files; whenever the
//! step needs something from outside, `step` returns `Outcome::Need(state,
//! request)` and the caller passes the answer as the `reply` of the next
//! `step`. See `machine` for the protocol.
//!
//! Strategies, tried in this order, each recorded in the produced frame
//! (`Frame::strategy`) so the caller can tell how far to trust it:
//!
//! 1. Call-frame information (`Strategy::CfiEhFrame`,
//!    `Strategy::CfiDebugFrame`): the FDE for the lookup PC from
//!    `.eh_frame` (through `.eh_frame_hdr` when present) or `.debug_frame`,
//!    its row (ldb-cfi), the CFA, then every register by its rule; DWARF
//!    expressions run on ldb-expr's evaluator, driven inside this machine.
//! 2. Only when no FDE covers the PC (or the PC is in no known module):
//!    - frame 0 (or a frame interrupted by a signal) at a function's first
//!      instruction, as the caller says from its symbols
//!      (`Strategy::EntryPoint`): return address at `[sp]`;
//!    - frame 0 or an interrupted frame (heuristic,
//!      `Strategy::ReturnAddressAtSp`): the word at `[sp]` is taken as the
//!      return address if the bytes before it decode as a call instruction
//!      ending there;
//!    - the frame-pointer chain (`Strategy::FramePointer`): saved frame
//!      pointer at `[fp]`, return address at `[fp + 8]`, with sanity checks.
//!
//! Termination is reported as `Outcome::Stop(Stop)`, one variant per
//! reason; protocol violations by the caller as `Error`.
//!
//! Everything x86-64-specific is in `x86_64`.
//!
//! Every reply, register value and section byte is untrusted. No function
//! here panics: section data goes through ldb-cfi and ldb-expr (both
//! total), register indices are checked, address arithmetic wraps modulo
//! 2^64 (its meaning for target addresses), and a reply of the wrong kind or
//! size is an error.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`.

#![allow(
    clippy::len_zero,
    clippy::manual_range_contains,
    clippy::manual_filter,
    clippy::manual_is_multiple_of
)]

pub mod lookup;
pub mod machine;
pub mod regs;
pub mod x86_64;

pub use lookup::Source;
pub use machine::{run, step, Outcome, Reply, Request, State};
pub use regs::Regs;

/// A protocol violation by the caller. Malformed target data is never an
/// `Error`: it ends the unwind with a `Stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The reply does not answer the outstanding request: wrong kind, a
    /// reply when nothing was asked, or `Reply::None` when something was.
    UnexpectedReply,
    /// The reply has the right kind but an impossible value: memory
    /// contents wider than the size requested.
    BadReply,
    /// An expression of the row lies outside the sections passed now: the
    /// caller passed different sections than the ones it described.
    SectionsChanged,
    /// The step counter would overflow.
    StepLimit,
    /// `run` used up its fuel.
    OutOfFuel,
}

/// How a frame's registers were obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// From the thread's context: the innermost frame, given by the caller.
    Context,
    /// Call-frame information from `.eh_frame`.
    CfiEhFrame,
    /// Call-frame information from `.debug_frame`.
    CfiDebugFrame,
    /// The frame-pointer chain (no CFI for the callee's PC). Callee-saved
    /// registers other than the frame pointer are unknown.
    FramePointer,
    /// Frame 0 (or a frame interrupted by a signal) was at the first
    /// instruction of a function, as the caller's symbols say: return
    /// address at `[sp]`. Callee-saved registers are
    /// taken as unchanged.
    EntryPoint,
    /// Heuristic for frame 0 (or a frame interrupted by a signal): `[sp]`
    /// holds an address just after a call instruction. Callee-saved registers are taken as unchanged.
    ReturnAddressAtSp,
}

impl Strategy {
    /// True for strategies that guess (no unwind information and no
    /// symbol says it is right).
    pub fn is_heuristic(self) -> bool {
        matches!(self, Strategy::FramePointer | Strategy::ReturnAddressAtSp)
    }
}

/// Why unwinding stops at this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The CFI marks the return address undefined (or gives it no rule):
    /// this is the outermost frame.
    Outermost,
    /// The caller's PC would be 0.
    PcZero,
    /// The CFA (or the frame pointer chain) did not move up the stack: a
    /// loop or a corrupt stack.
    CfaNotIncreasing,
    /// A memory read needed for the CFA or the return address failed, at
    /// this address.
    MemoryUnreadable(u64),
    /// A register needed for the PC, the CFA or the return address is
    /// unknown in this frame (its DWARF number).
    RegisterUnknown(u64),
    /// No CFI covers the PC and no fallback applies.
    NoStrategy,
    /// The call-frame information is malformed (or has no CFA rule).
    BadCfi(ldb_cfi::Error),
    /// A CFA or return-address expression failed.
    BadExpression(ldb_expr::Error),
}

/// A frame: its registers, and how it was obtained.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub regs: Regs,
    /// The PC is not a return address (the innermost frame, or a frame
    /// interrupted by a signal): look up `pc`, not `pc - 1`, and the
    /// fallbacks for frame 0 apply (the frame may be anywhere in its
    /// function, as frame 0 is).
    pub pc_exact: bool,
    /// The CFA of the frame this one was unwound from (its callee), for the
    /// stack-growth check; `false` for the innermost frame.
    pub has_callee_cfa: bool,
    pub callee_cfa: u64,
    pub strategy: Strategy,
}

impl Frame {
    /// The innermost frame of a stopped thread.
    pub fn innermost(regs: Regs) -> Frame {
        Frame {
            regs,
            pc_exact: true,
            has_callee_cfa: false,
            callee_cfa: 0,
            strategy: Strategy::Context,
        }
    }

    /// The address to look up unwind information and symbols for: the PC,
    /// or the PC minus 1 when the PC is a return address (it may be the
    /// first address after the calling function).
    pub fn lookup_pc(self, pc: u64) -> u64 {
        if self.pc_exact {
            pc
        } else {
            pc.wrapping_sub(1)
        }
    }
}

/// What the caller knows about the module containing the lookup PC: the
/// load addresses of its unwind sections and what encoded pointers and
/// link-time addresses need. Plain data; the bytes themselves are passed
/// as `Sections` with every `step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionInfo {
    /// Load address of `.eh_frame_hdr` (if `Sections::eh_frame_hdr` is not
    /// empty).
    pub eh_frame_hdr_addr: u64,
    /// Load address of `.eh_frame` (if `Sections::eh_frame` is not empty).
    pub eh_frame_addr: u64,
    /// `DW_EH_PE_textrel` base, if known.
    pub has_text_base: bool,
    pub text_base: u64,
    /// `DW_EH_PE_datarel` base (the GOT on x86-64), if known.
    pub has_data_base: bool,
    pub data_base: u64,
    /// Load address minus link-time address of the module: subtracted from
    /// the PC for `.debug_frame`, added by `DW_OP_addr` in expressions.
    pub load_bias: u64,
    /// The start of the function containing the lookup PC, from symbols,
    /// if known (for `Strategy::EntryPoint`).
    pub has_function_start: bool,
    pub function_start: u64,
}

/// The unwind sections of the module described by the last
/// `Reply::Sections`. Empty slices for absent sections. Borrowed by each
/// `step` call only, never kept in the state.
#[derive(Debug, Clone, Copy)]
pub struct Sections<'a> {
    pub eh_frame_hdr: &'a [u8],
    pub eh_frame: &'a [u8],
    pub debug_frame: &'a [u8],
}

impl<'a> Sections<'a> {
    /// No sections (before the `Sections` reply, or for a PC in no module).
    pub fn none() -> Sections<'a> {
        Sections {
            eh_frame_hdr: &[],
            eh_frame: &[],
            debug_frame: &[],
        }
    }
}
