//! Line-table sequences: address -> line without running whole programs.
//!
//! `next_seq` walks a line program and returns one `LineSeq` per sequence
//! (the rows from one start to the next `DW_LNE_end_sequence`) with the
//! offset where the sequence starts; the registers are the initial ones
//! there. A lookup then binary-searches the sorted `LineSeq` table
//! (`lookup::line_seq_for_address`) and runs only that sequence
//! (`row_in_seq`). Empty sequences are not returned.

use crate::*;
use ldb_line::{LineProgram, Registers};

/// Position in a line program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeqCursor {
    pub regs: Registers,
    /// Offset (in the program's unit) of the next opcode.
    pub off: usize,
    /// Offset where the current sequence started.
    pub start: usize,
    /// Address of the current sequence's first row.
    pub low: u64,
    pub has_low: bool,
}

/// A cursor at the first opcode of `p`.
pub fn seq_start(p: LineProgram<'_>) -> SeqCursor {
    SeqCursor {
        regs: p.initial_registers(),
        off: p.program_offset(),
        start: p.program_offset(),
        low: 0,
        has_low: false,
    }
}

/// The next non-empty sequence of `p` after `c`, and the cursor after it.
pub fn next_seq(p: LineProgram<'_>, c: SeqCursor) -> Result<Option<(LineSeq, SeqCursor)>, Error> {
    let mut regs = c.regs;
    let mut off = c.off;
    let mut start = c.start;
    let mut low = c.low;
    let mut has_low = c.has_low;
    let end = p.program_end();
    while off < end {
        let s = match p.step(regs, off) {
            Ok(s) => s,
            Err(e) => return Err(line_err(e)),
        };
        if s.next <= off {
            return Err(Error::NoProgress);
        }
        if let Some(row) = s.row {
            if row.end_sequence {
                if has_low && low < row.address {
                    let seq = LineSeq {
                        low,
                        high: row.address,
                        program: p.header().unit_offset as u64,
                        start: start as u64,
                    };
                    let n = SeqCursor {
                        regs: s.regs,
                        off: s.next,
                        start: s.next,
                        low: 0,
                        has_low: false,
                    };
                    return Ok(Some((seq, n)));
                }
                has_low = false;
                start = s.next;
            } else if !has_low {
                low = row.address;
                has_low = true;
            }
        }
        regs = s.regs;
        off = s.next;
    }
    Ok(None)
}

/// The row covering `addr` in the sequence starting at `start` (an offset
/// in `p`'s unit, from a `LineSeq`): the last row `r` with `r.address <=
/// addr` before a row (or the end of the sequence) with a greater address.
pub fn row_in_seq(p: LineProgram<'_>, start: u64, addr: u64) -> Result<Option<Registers>, Error> {
    let off = match ldb_bytes::read::usize_from_u64(start) {
        Ok(o) => o,
        Err(_) => return Ok(None),
    };
    row_loop(p, off, addr)
}

fn row_loop(p: LineProgram<'_>, start: usize, addr: u64) -> Result<Option<Registers>, Error> {
    let mut regs = p.initial_registers();
    let mut off = start;
    let mut prev: Option<Registers> = None;
    let end = p.program_end();
    while off < end {
        let s = match p.step(regs, off) {
            Ok(s) => s,
            Err(e) => return Err(line_err(e)),
        };
        if s.next <= off {
            return Err(Error::NoProgress);
        }
        if let Some(row) = s.row {
            if let Some(pr) = prev {
                if pr.address <= addr && addr < row.address {
                    return Ok(Some(pr));
                }
            }
            if row.end_sequence {
                return Ok(None);
            }
            prev = Some(row);
        }
        regs = s.regs;
        off = s.next;
    }
    Ok(None)
}
