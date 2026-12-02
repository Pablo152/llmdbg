//! The line-number state machine.
//!
//! `LineProgram::step` decodes one opcode at an offset and applies it to the
//! registers. It is a pure function: the caller keeps the registers and the
//! offset, so the core holds no row table. Every call that succeeds returns
//! a next offset strictly greater than the one it was given, so a loop
//! `while off < program_end` that only calls `step` terminates.
//!
//! Arithmetic choices, all deliberate:
//!
//! - The `address` register wraps modulo 2^64. DWARF gives no overflow
//!   semantics, and linkers write tombstone addresses (0 or all ones) for the
//!   sequences of discarded functions; advancing from `u64::MAX` must not
//!   abort the rest of the program. `llvm-dwarfdump` also wraps. Rows of a
//!   wrapped sequence have meaningless but harmless addresses.
//! - The `line` register wraps modulo 2^64 for the same reason (a
//!   `DW_LNS_advance_line` below 1 in a malformed program).
//! - `line_range == 0` makes special opcodes and `DW_LNS_const_add_pc`
//!   undefined: they fail with `Error::BadLineRange`; the other opcodes of
//!   such a program still work.
//! - `maximum_operations_per_instruction == 0` is treated as 1.

use crate::consts::*;
use crate::{skip_ulebs, sleb, uint_le, uleb, Error, LineHeader, LineProgram};
use ldb_bytes::read;

/// The line-number registers (DWARF 5 section 6.2.2). A row is a copy of the
/// registers at the moment an opcode appends it to the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registers {
    pub address: u64,
    pub op_index: u64,
    pub file: u64,
    pub line: u64,
    pub column: u64,
    pub is_stmt: bool,
    pub basic_block: bool,
    pub end_sequence: bool,
    pub prologue_end: bool,
    pub epilogue_begin: bool,
    pub isa: u64,
    pub discriminator: u64,
}

impl Registers {
    /// The registers at the start of a sequence.
    pub fn initial(default_is_stmt: bool) -> Registers {
        Registers {
            address: 0,
            op_index: 0,
            file: 1,
            line: 1,
            column: 0,
            is_stmt: default_is_stmt,
            basic_block: false,
            end_sequence: false,
            prologue_end: false,
            epilogue_begin: false,
            isa: 0,
            discriminator: 0,
        }
    }
}

/// The result of one opcode. (No `PartialEq`: the derived one would call
/// `PartialEq` for `Option`, which Aeneas does not model.)
#[derive(Debug, Clone, Copy)]
pub struct Step {
    /// The registers after the opcode.
    pub regs: Registers,
    /// Offset in the unit of the next opcode; always greater than the offset
    /// the opcode started at.
    pub next: usize,
    /// The row the opcode appended, if any.
    pub row: Option<Registers>,
}

/// Clears the registers that DWARF resets after appending a row.
fn after_row(r: Registers) -> Registers {
    let mut n = r;
    n.basic_block = false;
    n.prologue_end = false;
    n.epilogue_begin = false;
    n.discriminator = 0;
    n
}

/// Applies an operation advance (DWARF 5 section 6.2.5.1).
fn advance(h: LineHeader, r: Registers, op_advance: u64) -> Registers {
    let min = h.minimum_instruction_length as u64;
    let mut n = r;
    if h.maximum_operations_per_instruction <= 1 {
        n.address = r.address.wrapping_add(min.wrapping_mul(op_advance));
        n.op_index = 0;
    } else {
        let m = h.maximum_operations_per_instruction as u64;
        // op_index + op_advance, split so nothing overflows: s < 2m.
        let s = r.op_index % m + op_advance % m;
        let insns = (op_advance / m).wrapping_add(s / m);
        n.address = r.address.wrapping_add(min.wrapping_mul(insns));
        n.op_index = s % m;
    }
    n
}

fn no_row(regs: Registers, next: usize) -> Result<Step, Error> {
    Ok(Step {
        regs,
        next,
        row: None,
    })
}

fn emit(regs: Registers, next: usize) -> Result<Step, Error> {
    Ok(Step {
        regs: after_row(regs),
        next,
        row: Some(regs),
    })
}

impl<'a> LineProgram<'a> {
    /// Decodes the opcode at `off` (an offset in the unit) and applies it to
    /// `regs`.
    pub fn step(self, regs: Registers, off: usize) -> Result<Step, Error> {
        let unit = self.unit;
        let h = self.header;
        let opcode = read::u8_at(unit, off)?;
        // off < unit.len(), so this cannot overflow.
        let p = off + 1;
        if opcode == 0 {
            return self.extended(regs, p);
        }
        if opcode >= h.opcode_base {
            // The subtraction is here, after the check, so that `special` is
            // total on its own (it used to subtract unchecked).
            return special(h, regs, opcode - h.opcode_base, p);
        }
        let mut r = regs;
        if opcode == DW_LNS_COPY {
            emit(r, p)
        } else if opcode == DW_LNS_ADVANCE_PC {
            let (v, q) = uleb(unit, p)?;
            no_row(advance(h, r, v), q)
        } else if opcode == DW_LNS_ADVANCE_LINE {
            let (v, q) = sleb(unit, p)?;
            r.line = r.line.wrapping_add(v as u64);
            no_row(r, q)
        } else if opcode == DW_LNS_SET_FILE {
            let (v, q) = uleb(unit, p)?;
            r.file = v;
            no_row(r, q)
        } else if opcode == DW_LNS_SET_COLUMN {
            let (v, q) = uleb(unit, p)?;
            r.column = v;
            no_row(r, q)
        } else if opcode == DW_LNS_NEGATE_STMT {
            r.is_stmt = !r.is_stmt;
            no_row(r, p)
        } else if opcode == DW_LNS_SET_BASIC_BLOCK {
            r.basic_block = true;
            no_row(r, p)
        } else if opcode == DW_LNS_CONST_ADD_PC {
            if h.line_range == 0 {
                return Err(Error::BadLineRange);
            }
            let adjusted = 255 - h.opcode_base;
            let adv = (adjusted / h.line_range) as u64;
            no_row(advance(h, r, adv), p)
        } else if opcode == DW_LNS_FIXED_ADVANCE_PC {
            let v = read::u16_le(unit, p)?;
            r.address = r.address.wrapping_add(v as u64);
            r.op_index = 0;
            no_row(r, p + 2)
        } else if opcode == DW_LNS_SET_PROLOGUE_END {
            r.prologue_end = true;
            no_row(r, p)
        } else if opcode == DW_LNS_SET_EPILOGUE_BEGIN {
            r.epilogue_begin = true;
            no_row(r, p)
        } else if opcode == DW_LNS_SET_ISA {
            let (v, q) = uleb(unit, p)?;
            r.isa = v;
            no_row(r, q)
        } else {
            // An opcode this parser does not know: skip its operands, as
            // many ULEB128 numbers as `standard_opcode_lengths` says.
            // `unwrap_or` is modeled by Aeneas; `unwrap_or_default` is untested.
            let n = self.standard_opcode_length(opcode).unwrap_or(0);
            let q = skip_ulebs(unit, p, n)?;
            no_row(r, q)
        }
    }

    /// An extended opcode; `p` is just past its 0 byte.
    fn extended(self, regs: Registers, p: usize) -> Result<Step, Error> {
        let (len64, q) = uleb(self.unit, p)?;
        let len = match read::usize_from_u64(len64) {
            Ok(x) => x,
            Err(_) => return Err(Error::Truncated),
        };
        let end = read::range_end(self.unit, q, len)?;
        if len == 0 {
            return no_row(regs, end);
        }
        // Operands are read from `ops`, so they cannot run past `len`.
        let ops = &self.unit[..end];
        let sub = ops[q];
        let a = q + 1;
        let mut r = regs;
        if sub == DW_LNE_END_SEQUENCE {
            r.end_sequence = true;
            Ok(Step {
                regs: self.initial_registers(),
                next: end,
                row: Some(r),
            })
        } else if sub == DW_LNE_SET_ADDRESS {
            let n = len - 1;
            if n == 0 || n > 8 {
                return Err(Error::BadExtendedOpcode);
            }
            r.address = uint_le(ops, a, n)?;
            r.op_index = 0;
            no_row(r, end)
        } else if sub == DW_LNE_SET_DISCRIMINATOR {
            let (v, _q) = uleb(ops, a)?;
            r.discriminator = v;
            no_row(r, end)
        } else {
            // DW_LNE_define_file changes no register: `LineProgram::file`
            // finds its entry. Unknown opcodes are skipped by their length.
            no_row(r, end)
        }
    }

    /// If the opcode at `off` is `DW_LNE_define_file` (DWARF 2 to 4), the
    /// offset of its file entry.
    pub fn define_file_at(self, off: usize) -> Result<Option<usize>, Error> {
        if self.header.version >= 5 || read::u8_at(self.unit, off)? != 0 {
            return Ok(None);
        }
        let (len, q) = uleb(self.unit, off + 1)?;
        if len < 2 || read::u8_at(self.unit, q)? != DW_LNE_DEFINE_FILE {
            return Ok(None);
        }
        Ok(Some(q + 1))
    }

    /// The offset of the file entry of the `k`th (from 0) `DW_LNE_define_file`
    /// in the program.
    pub(crate) fn find_define_file(self, k: u64) -> Result<Option<usize>, Error> {
        let mut regs = self.initial_registers();
        let mut off = self.header.program_offset;
        let mut left = k;
        let end = self.unit.len();
        while off < end {
            if let Some(e) = self.define_file_at(off)? {
                if left == 0 {
                    return Ok(Some(e));
                }
                left -= 1;
            }
            let s = self.step(regs, off)?;
            if s.next <= off {
                return Err(Error::NoProgress);
            }
            regs = s.regs;
            off = s.next;
        }
        Ok(None)
    }

    /// Runs the program and returns the row that covers `address`: the last
    /// row `r` of a sequence with `r.address <= address < a`, where `a` is the
    /// address of the next row of the same sequence (the end of the sequence
    /// for its last row). The first matching sequence in program order wins.
    /// `Ok(None)` if no sequence covers the address. Allocates nothing.
    pub fn find_row(self, address: u64) -> Result<Option<Registers>, Error> {
        let mut regs = self.initial_registers();
        let mut off = self.header.program_offset;
        let mut prev: Option<Registers> = None;
        let end = self.unit.len();
        while off < end {
            let s = self.step(regs, off)?;
            if s.next <= off {
                return Err(Error::NoProgress);
            }
            if let Some(row) = s.row {
                if let Some(pr) = prev {
                    if pr.address <= address && address < row.address {
                        return Ok(Some(pr));
                    }
                }
                prev = if row.end_sequence { None } else { Some(row) };
            }
            regs = s.regs;
            off = s.next;
        }
        Ok(None)
    }
}

/// A special opcode (DWARF 5 section 6.2.5.1); `adjusted` is the opcode
/// minus `opcode_base`, and `p` is just past the opcode.
fn special(h: LineHeader, regs: Registers, adjusted: u8, p: usize) -> Result<Step, Error> {
    if h.line_range == 0 {
        return Err(Error::BadLineRange);
    }
    let op_advance = (adjusted / h.line_range) as u64;
    let line_inc = (h.line_base as i64) + ((adjusted % h.line_range) as i64);
    let mut r = advance(h, regs, op_advance);
    r.line = r.line.wrapping_add(line_inc as u64);
    emit(r, p)
}
