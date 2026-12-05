//! Experiments (PRD F-30 to F-33): what to observe at which locations, when to
//! stop, and the bounded tables an experiment's hits are aggregated into.
//!
//! An experiment is a set of probes and a stop condition. A probe names a
//! location (a function, `file:line`, `*address`; system calls and signals
//! are reserved), an optional condition, expressions to capture and an
//! optional call-path digest of N frames, and may have a limit of hits after
//! which it is disabled. The stop condition is any of: N recorded hits in
//! all, N recorded hits of one probe, the first hit where an expression
//! holds, and the end of the program; the shell adds the deadline and the
//! global hit budget always.
//!
//! Like the other core crates this one never touches the target. The shell
//! sets the breakpoints, and at each hit drives the request/reply state
//! machine of `engine`: it reports the hit (`engine::hit`), and the engine
//! asks in turn for the probe's condition, each capture, the call-path
//! digest and the stop conditions that apply, then says whether to resume,
//! to disable the probe and resume, or to stop. Expressions are evaluated by
//! the shell (with `ldb-cexpr`); the engine sees only their results: a
//! verdict for conditions, and for captures a value class, the value's 64
//! bits and its text.
//!
//! Aggregation allocates nothing per hit: every table has a fixed size.
//! Per probe: hit counts, the first and last `ROWS` rows, the call paths and
//! threads that hit it (`SLOTS` each, Space-Saving counters: exact while
//! there are at most `SLOTS` distinct ones). Per capture: the most frequent
//! values (`TOP`, Space-Saving), the number of distinct values (exact below
//! `KMV`, then a k-minimum-values estimate), and for numbers the smallest
//! and largest `EXT` values with the hits they came from, exact quantiles
//! while at most `EXACT` numbers were seen and a log-scale histogram
//! (`num::NB` buckets) beyond, and outliers (`report`). Every hit recorded
//! gets a sequence number; rows, extremes, top values and call paths name
//! the hit they came from, so the shell can keep the details of those hits
//! (`engine::retained`) and the agent can ask for them later. Everything is
//! a deterministic function of the sequence of inputs.
//!
//! `spec` parses the text form of an experiment:
//!
//! ```text
//! probe walk as w                 # a function, file:line or *address
//!   if n > 3                      # only hits where this holds are recorded
//!   capture it->key, n            # values to aggregate
//!   backtrace 6                   # group hits by their 6 innermost frames
//!   limit 100                     # disable this probe after 100 recorded hits
//! probe prog.c:40
//!   capture total
//! stop after 50 hits of w or when total < 0 at p2 or after 1000 hits
//! ```
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::needless_return,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::implicit_saturating_sub,
    clippy::implicit_saturating_add,
    clippy::manual_saturating_arithmetic,
    clippy::comparison_chain,
    clippy::len_zero,
    clippy::new_ret_no_self,
    clippy::large_enum_variant,
    clippy::match_like_matches_macro,
    clippy::if_same_then_else,
    clippy::needless_bool,
    // Spelled out for Aeneas (`Option::unwrap_or` on a call, `swap` and
    // compound assignment by a shift are not known to translate).
    clippy::manual_unwrap_or,
    clippy::manual_unwrap_or_default,
    clippy::manual_swap,
    clippy::assign_op_pattern,
    // The empty states are consts so that Aeneas sees them as values.
    clippy::large_const_arrays
)]

pub mod engine;
pub mod hash;
pub mod num;
pub mod report;
pub mod spec;
pub mod stats;

/// Probes in one experiment.
pub const MAX_PROBES: usize = 8;
/// Captures of one probe.
pub const MAX_CAPS: usize = 10;
/// `set` actions per probe.
pub const MAX_SETS: usize = 4;
/// `stop when` conditions of one experiment.
pub const MAX_WHEN: usize = 4;
/// Bytes of a value's text kept in rows and tables (longer texts are cut
/// and marked; the shell keeps the full text of retained hits).
pub const TEXT: usize = 40;
/// Most frequent values kept per capture.
pub const TOP: usize = 32;
/// Hashes kept for the distinct-value estimate (exact below this).
pub const KMV: usize = 32;
/// Numbers per capture kept exactly (exact quantiles up to this many).
pub const EXACT: usize = 256;
/// Smallest and largest values kept per capture, each.
pub const EXT: usize = 4;
/// First rows kept per probe, and last rows.
pub const ROWS: usize = 8;
/// Call paths and threads counted per probe.
pub const SLOTS: usize = 8;
/// Deepest call-path digest.
pub const MAX_DEPTH: u8 = 64;
/// Longest experiment text.
pub const MAX_SPEC: usize = 16384;
/// "No probe" / "every probe" in a `u8` probe field.
pub const NO_PROBE: u8 = 255;

// Value classes of captures.
/// Not set.
pub const C_NONE: u8 = 0;
/// A signed integer (bits: two's complement, sign-extended to 64 bits).
pub const C_SIGNED: u8 = 1;
/// An unsigned integer, a boolean, a character code.
pub const C_UNSIGNED: u8 = 2;
/// A pointer (shown in hexadecimal; numbers otherwise like unsigned).
pub const C_POINTER: u8 = 3;
/// An IEEE double (bits: its 64-bit pattern).
pub const C_FLOAT: u8 = 4;
/// A value that is not a number (a structure, an array): text only.
pub const C_TEXT: u8 = 5;
/// The expression failed at this hit; the text says why.
pub const C_ERROR: u8 = 6;

// Verdicts of conditions.
pub const V_FALSE: u8 = 0;
pub const V_TRUE: u8 = 1;
/// The condition could not be evaluated (counted, taken as false).
pub const V_ERROR: u8 = 2;

// Why an experiment ended.
pub const R_NONE: u8 = 0;
/// `stop after N hits`.
pub const R_AFTER: u8 = 1;
/// `stop after N hits of P`.
pub const R_AFTER_OF: u8 = 2;
/// `stop when EXPR`.
pub const R_WHEN: u8 = 3;
/// The global hit budget (every probe hit counts, recorded or not).
pub const R_BUDGET: u8 = 4;
/// Every probe reached its `limit` (and no `stop at exit|crash`).
pub const R_LIMITS: u8 = 5;
/// The program exited.
pub const R_EXITED: u8 = 6;
/// A signal (a crash) stopped the program.
pub const R_SIGNAL: u8 = 7;
/// The deadline passed.
pub const R_DEADLINE: u8 = 8;
/// Interrupted by the operator.
pub const R_INTERRUPTED: u8 = 9;
/// The shell could not go on (a target error).
pub const R_ERROR: u8 = 10;

// Location kinds of probes.
/// A function by name.
pub const LOC_FUNC: u8 = 0;
/// `file:line`.
pub const LOC_LINE: u8 = 1;
/// `*address-expression`.
pub const LOC_ADDR: u8 = 2;
/// `syscall NAME` (reserved: parsed, not run yet).
pub const LOC_SYSCALL: u8 = 3;
/// `signal NAME` (reserved: parsed, not run yet).
pub const LOC_SIGNAL: u8 = 4;
/// `watch EXPRESSION`: every write to the object the expression names (a hardware
/// watchpoint); hits are writes.
pub const LOC_WATCH: u8 = 5;
/// Call-path depth of a `watch` probe without a `backtrace` statement (its writers).
pub const WATCH_DEPTH: u8 = 4;

/// A protocol error: an input the engine did not ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input does not answer the engine's last request.
    Phase,
    /// The experiment has ended.
    Finished,
    /// No such probe.
    BadProbe,
    /// A verdict other than `V_*`, or a class other than `C_*`.
    BadValue,
}
