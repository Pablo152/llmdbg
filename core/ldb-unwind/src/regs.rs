//! The registers a frame carries, indexed by DWARF register number, each
//! with a validity flag. A register that cannot be recovered is unknown,
//! never zero.

use crate::x86_64::{NREGS, PC, SP};

/// Register values by DWARF number (`0..NREGS`) and which of them are
/// known. Plain `Copy` data.
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    vals: [u64; NREGS],
    /// Bit `r` set: register `r` is known.
    known: u32,
}

impl Regs {
    /// No register known.
    pub fn empty() -> Regs {
        Regs {
            vals: [0; NREGS],
            known: 0,
        }
    }

    /// True if `r` is a register slot of this set and its value is known.
    pub fn is_known(self, r: u64) -> bool {
        r < NREGS as u64 && (self.known >> (r as u32)) & 1 == 1
    }

    /// The value of `r`, if known.
    pub fn get(self, r: u64) -> Option<u64> {
        if self.is_known(r) {
            Some(self.vals[r as usize])
        } else {
            None
        }
    }

    /// `r` set to `v` (and known). Registers outside the set are ignored.
    pub fn with(self, r: u64, v: u64) -> Regs {
        if r >= NREGS as u64 {
            return self;
        }
        let mut s = self;
        s.vals[r as usize] = v;
        s.known |= 1u32 << (r as u32);
        s
    }

    /// `r` marked unknown (its value reset to 0).
    pub fn without(self, r: u64) -> Regs {
        if r >= NREGS as u64 {
            return self;
        }
        let mut s = self;
        s.vals[r as usize] = 0;
        s.known &= !(1u32 << (r as u32));
        s
    }

    /// Bit `r` set for each known register `r`.
    pub fn known_mask(self) -> u32 {
        self.known
    }

    /// The program counter, if known.
    pub fn pc(self) -> Option<u64> {
        self.get(PC)
    }

    /// The stack pointer, if known.
    pub fn sp(self) -> Option<u64> {
        self.get(SP)
    }
}
