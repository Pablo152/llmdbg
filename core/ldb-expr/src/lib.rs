//! DWARF expressions (DWARF 2 to 5 plus the GNU and LLVM extensions GCC and
//! Clang emit): a decoder for single operations (`op::op_at`) and an
//! evaluator written as a pure request/reply state machine (`eval`).
//!
//! The evaluator never touches the target. Whenever an operation needs
//! something from outside the expression (target memory, a register, the
//! frame base, the CFA, a TLS address, a `.debug_addr` entry, a base type's
//! size, ...) `eval::step` returns `Outcome::Need(state, request)`; the
//! caller finds the answer and passes it as the `reply` of the next `step`.
//! Each `step` executes at most one operation, so every call terminates;
//! `eval::run` repeats `step` under an explicit fuel bound.
//!
//! Every byte of the expression and every reply is untrusted. No function
//! panics: decoding is bounds-checked, arithmetic is checked or explicitly
//! wrapping, the value stack has a fixed capacity, and a reply of the wrong
//! kind or size is an error.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`.

// The DWARF names (`DW_OP_*`, ...) are kept as the standard spells them.
#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_match,
    clippy::collapsible_else_if,
    clippy::manual_ok_err
)]

pub mod consts;

pub mod eval;
pub mod op;

use ldb_bytes::{leb128, read};

pub use eval::{
    run, step, Finished, Location, Mode, Outcome, Piece, Reply, Request, State, Type, Value,
    CALL_DEPTH, STACK_SIZE,
};
pub use op::{op_at, Op};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// An operation or its operands extend past the end of the expression.
    Truncated,
    /// A LEB128 operand does not fit in 64 bits.
    LebOverflow,
    /// The opcode is not one this crate knows, so its length is unknown.
    UnknownOpcode(u8),
    /// The address size is not 1, 2, 4 or 8, or the offset size not 4 or 8.
    BadEncoding,
    /// A push would exceed `STACK_SIZE` values.
    StackOverflow,
    /// An operation needs more values than the stack holds.
    StackUnderflow,
    /// `DW_OP_div` or `DW_OP_mod` by zero.
    DivisionByZero,
    /// A `DW_OP_bra` or `DW_OP_skip` target lies outside the expression.
    BadBranch,
    /// A size operand is invalid: `deref_size` of 0 or more than an address,
    /// a piece whose size in bits overflows, a typed value of the wrong size.
    BadSize,
    /// The two operands of a binary operation have different types.
    TypeMismatch,
    /// A typed value is used where an integral value is required (an
    /// address, a shift amount, a branch condition of a non-integral type).
    BadType,
    /// A location operation (`DW_OP_reg*`, `stack_value`, `implicit_value`,
    /// `implicit_pointer`) is followed by something other than a piece or
    /// the end; ops follow the last piece; a value expression uses a
    /// location operation; or a called expression leaves a non-memory
    /// location.
    BadLocation,
    /// The opcode is known and decoded but not evaluated: floating-point or
    /// wider-than-64-bit typed values, vendor operations with no defined
    /// evaluation.
    Unsupported(u8),
    /// The reply does not match the outstanding request (or there is none),
    /// or a request is outstanding and no reply was given.
    UnexpectedReply,
    /// The reply has the right kind but an impossible value (memory contents
    /// wider than the bytes requested, a base type of size 0).
    BadReply,
    /// The caller answered a request with `Reply::Unavailable`.
    Unavailable,
    /// `DW_OP_call*` nesting exceeds `CALL_DEPTH`.
    CallDepth,
    /// The step counter would overflow.
    StepLimit,
    /// `eval::run` used up its fuel.
    OutOfFuel,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// Converts a LEB128 error. Not a second `From` impl: Aeneas names the two
/// `From<_> for Error` impls alike and rejects the clash.
fn leb_error(e: leb128::Error) -> Error {
    match e {
        leb128::Error::Truncated => Error::Truncated,
        leb128::Error::Overflow => Error::LebOverflow,
    }
}

/// Reads an unsigned LEB128 number; returns it and the offset after it.
pub fn uleb(buf: &[u8], off: usize) -> Result<(u64, usize), Error> {
    match leb128::read_unsigned(buf, off) {
        Ok(r) => Ok(r),
        Err(e) => Err(leb_error(e)),
    }
}

/// Reads a signed LEB128 number; returns it and the offset after it.
pub fn sleb(buf: &[u8], off: usize) -> Result<(i64, usize), Error> {
    match leb128::read_signed(buf, off) {
        Ok(r) => Ok(r),
        Err(e) => Err(leb_error(e)),
    }
}

/// The parameters of the unit an expression comes from that decide operand
/// sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    /// DWARF version of the unit (2 to 5). Only decides the size of
    /// `DW_OP_call_ref` and implicit-pointer references in version 2.
    pub version: u16,
    /// 1, 2, 4 or 8.
    pub address_size: u8,
    /// 4 for 32-bit DWARF, 8 for 64-bit DWARF.
    pub offset_size: u8,
}

impl Encoding {
    /// True if this crate can decode with these sizes.
    pub fn is_valid(self) -> bool {
        (self.address_size == 1
            || self.address_size == 2
            || self.address_size == 4
            || self.address_size == 8)
            && (self.offset_size == 4 || self.offset_size == 8)
    }

    /// Size of a `.debug_info` reference (`DW_OP_call_ref`,
    /// `DW_OP_implicit_pointer`): the address size in DWARF 2, the offset
    /// size later.
    pub fn ref_size(self) -> u8 {
        if self.version <= 2 {
            self.address_size
        } else {
            self.offset_size
        }
    }
}

/// Reads an unsigned little-endian number of `size` bytes (1, 2, 4 or 8);
/// returns it and the offset after it.
pub fn uint_at(buf: &[u8], off: usize, size: u8) -> Result<(u64, usize), Error> {
    if size == 1 {
        Ok((read::u8_at(buf, off)? as u64, off + 1))
    } else if size == 2 {
        Ok((read::u16_le(buf, off)? as u64, off + 2))
    } else if size == 4 {
        Ok((read::u32_le(buf, off)? as u64, off + 4))
    } else if size == 8 {
        Ok((read::u64_le(buf, off)?, off + 8))
    } else {
        Err(Error::BadEncoding)
    }
}

/// Reads `n` (at most 8) bytes at `off` as a little-endian number.
pub fn le_bytes(buf: &[u8], off: usize, n: u8) -> Result<u64, Error> {
    let end = read::range_end(buf, off, n as usize)?;
    le_bytes_loop(buf, off, end)
}

/// The loop of `le_bytes`, on a checked range. Bytes past the eighth are
/// rejected.
fn le_bytes_loop(buf: &[u8], off: usize, end: usize) -> Result<u64, Error> {
    let mut v: u64 = 0;
    let mut shift: u32 = 0;
    let mut i = off;
    while i < end {
        if shift >= 64 {
            return Err(Error::BadSize);
        }
        let b = read::u8_at(buf, i)? as u64;
        v |= b << shift;
        shift += 8;
        i += 1;
    }
    Ok(v)
}
