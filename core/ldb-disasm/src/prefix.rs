//! The prefix words printed before a mnemonic (`lock`, `rep`, `repz`,
//! `repnz`, `bnd`, `notrack`, `data16`, `addr32`, segment names, `rex.WB`
//! and so on).
//!
//! The rule follows the GNU disassembler: every prefix byte is printed as
//! a word unless the instruction consumed it. A mandatory prefix (66, F2,
//! F3 selecting an SSE instruction) is consumed; 66 is consumed when an
//! operand's size depends on it, 67 when an address does, FS/GS when a
//! memory operand prints them, a REX prefix when every bit it sets is
//! used (and a bare REX when it renames a byte register). Of repeated
//! prefixes only the last can be consumed. ES, CS, SS and DS overrides do
//! nothing in 64-bit mode and are always printed; 3E on an indirect branch
//! prints `notrack`. A REX byte followed by another prefix is ignored by
//! the processor and printed.

use ldb_x86::{Encoding, Insn};

use crate::lookup::{
    has_flag, F_BND, F_D16, F_HLE_LOCK, F_HLE_STORE, F_HLE_XCHG, F_NOTRACK, F_REP,
};
use crate::operand::{U_ADDR, U_B, U_OSZ, U_R, U_REX, U_SEG, U_W, U_X};

pub const PW_NONE: u8 = 0;
pub const PW_LOCK: u8 = 1;
pub const PW_REP: u8 = 2;
pub const PW_REPZ: u8 = 3;
pub const PW_REPNZ: u8 = 4;
pub const PW_BND: u8 = 5;
pub const PW_NOTRACK: u8 = 6;
pub const PW_DATA16: u8 = 7;
pub const PW_ADDR32: u8 = 8;
pub const PW_ES: u8 = 9;
pub const PW_CS: u8 = 10;
pub const PW_SS: u8 = 11;
pub const PW_DS: u8 = 12;
pub const PW_FS: u8 = 13;
pub const PW_GS: u8 = 14;
/// `{evex}`: an EVEX encoding of an instruction that has a VEX form.
pub const PW_EVEX: u8 = 15;
/// `{vex}`: a VEX encoding of an instruction whose EVEX form has the same
/// mnemonic (AVX-VNNI, AVX-IFMA).
pub const PW_VEX: u8 = 16;
pub const PW_XACQUIRE: u8 = 17;
pub const PW_XRELEASE: u8 = 18;
/// `{rex2 0xNN}`: a REX2 prefix where a REX prefix would do (no register
/// above 15).
pub const PW_REX2: u8 = 19;
// 0x40-0x4F: a REX prefix, printed as `rex` with its bits (`rex.WRXB`).

/// Up to 14 prefix words (an instruction has at most 14 prefix bytes)
/// and a pseudo-prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Words {
    pub w: [u8; 16],
    pub n: u8,
    /// The REX2 payload, for `PW_REX2`.
    pub rex2: u8,
}

pub fn no_words() -> Words {
    Words {
        w: [0; 16],
        n: 0,
        rex2: 0,
    }
}

/// The number of legacy and REX prefix bytes before the opcode (or before
/// the VEX, EVEX, XOP or REX2 prefix).
pub fn prefix_len(x: Insn) -> usize {
    let k: usize = match x.encoding {
        Encoding::Legacy => {
            if x.map == 0 {
                0
            } else if x.map == 1 {
                1
            } else {
                2
            }
        }
        Encoding::Rex2 | Encoding::Vex2 => 2,
        Encoding::Vex3 | Encoding::Xop => 3,
        Encoding::Evex => 4,
    };
    if x.opcode_pos >= k {
        x.opcode_pos - k
    } else {
        0
    }
}

/// Positions of the last prefix of each kind (15: none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Last {
    pub opsize: usize,
    pub addrsize: usize,
    /// The last F2 or F3; the last F2; the last F3.
    pub rep: usize,
    pub f2: usize,
    pub f3: usize,
    pub fsgs: usize,
}

/// Finds the last 66, 67, F2/F3 and 64/65 among the first `n` bytes.
pub fn last_prefixes(code: &[u8], n: usize) -> Last {
    let mut l = Last {
        opsize: 15,
        addrsize: 15,
        rep: 15,
        f2: 15,
        f3: 15,
        fsgs: 15,
    };
    let mut i: usize = 0;
    while i < n && i < code.len() && i < 15 {
        let b = code[i];
        if b == 0x66 {
            l.opsize = i;
        }
        if b == 0x67 {
            l.addrsize = i;
        }
        if b == 0xF2 || b == 0xF3 {
            l.rep = i;
        }
        if b == 0xF2 {
            l.f2 = i;
        }
        if b == 0xF3 {
            l.f3 = i;
        }
        if b == 0x64 || b == 0x65 {
            l.fsgs = i;
        }
        i += 1;
    }
    l
}

/// The REX bits (W, R, X, B as 8, 4, 2, 1) consumed according to `used`.
fn rex_bits_used(used: u8) -> u8 {
    let mut r: u8 = 0;
    if used & U_W != 0 {
        r |= 8;
    }
    if used & U_R != 0 {
        r |= 4;
    }
    if used & U_X != 0 {
        r |= 2;
    }
    if used & U_B != 0 {
        r |= 1;
    }
    r
}

/// True if the REX prefix `rex` (the last prefix) is fully consumed.
fn rex_consumed(rex: u8, used: u8) -> bool {
    let bits = rex & 15;
    if bits & !rex_bits_used(used) != 0 {
        return false;
    }
    bits != 0 || used & U_REX != 0
}

/// `xacquire`/`xrelease` (hardware lock elision hints) for F2/F3 on an
/// xchg with memory, on a lockable instruction with `lock` and memory,
/// and F3 on a store; `PW_NONE` if they do not apply.
fn hle_word(b: u8, u: Use) -> u8 {
    let applies = u.mem
        && (has_flag(u.v, F_HLE_XCHG)
            || (u.lock && has_flag(u.v, F_HLE_LOCK))
            || (b == 0xF3 && has_flag(u.v, F_HLE_STORE)));
    if !applies {
        return PW_NONE;
    }
    if b == 0xF2 {
        PW_XACQUIRE
    } else {
        PW_XRELEASE
    }
}

/// The word for F2/F3 byte `b`; `last`: it is the last byte of its value
/// (only that one prints as rep, bnd, xacquire or xrelease).
fn rep_word(b: u8, u: Use, last: bool) -> u8 {
    if !last {
        return if b == 0xF3 { PW_REPZ } else { PW_REPNZ };
    }
    let h = hle_word(b, u);
    if h != PW_NONE {
        return h;
    }
    let v = u.v;
    if b == 0xF3 {
        if has_flag(v, F_REP) {
            PW_REP
        } else {
            PW_REPZ
        }
    } else if has_flag(v, F_BND) {
        PW_BND
    } else {
        PW_REPNZ
    }
}

/// True if position `i` holds the last F2 or the last F3. (A function, not
/// an inline argument: Aeneas makes a comparison bound to a value a
/// `Prop`.)
fn last_of_its_value(i: usize, l: Last) -> bool {
    i == l.f2 || i == l.f3
}

/// What the instruction consumed, for `word_for`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Use {
    /// Entry value (prefix-word flags).
    pub v: u64,
    /// Mandatory prefix consumed (1: 66, 2: F3, 3: F2).
    pub mand: u8,
    /// `U_*` bits.
    pub used: u8,
    /// Number of prefix bytes.
    pub n: usize,
    /// The instruction has a memory operand; a `lock` prefix is present.
    pub mem: bool,
    pub lock: bool,
    /// The mandatory-prefix selector of the prefixes (`Insn::pp`).
    pub pp: u8,
}

/// The word printed for prefix byte `b` at position `i` (`PW_NONE` if it
/// was consumed).
fn word_for(b: u8, i: usize, l: Last, u: Use) -> u8 {
    match b {
        0xF0 => PW_LOCK,
        0xF2 | 0xF3 => {
            if i == l.rep && u.mand >= 2 {
                PW_NONE
            } else {
                rep_word(b, u, last_of_its_value(i, l))
            }
        }
        0x66 => {
            if i == l.opsize
                && (u.mand == 1 || u.used & U_OSZ != 0 || (has_flag(u.v, F_D16) && u.pp == 1))
            {
                PW_NONE
            } else {
                PW_DATA16
            }
        }
        0x67 => {
            if i == l.addrsize && u.used & U_ADDR != 0 {
                PW_NONE
            } else {
                PW_ADDR32
            }
        }
        0x26 => PW_ES,
        0x2E => PW_CS,
        0x36 => PW_SS,
        0x3E => {
            if has_flag(u.v, F_NOTRACK) {
                PW_NOTRACK
            } else {
                PW_DS
            }
        }
        0x64 => {
            if i == l.fsgs && u.used & U_SEG != 0 {
                PW_NONE
            } else {
                PW_FS
            }
        }
        0x65 => {
            if i == l.fsgs && u.used & U_SEG != 0 {
                PW_NONE
            } else {
                PW_GS
            }
        }
        _ => {
            if b >= 0x40 && b <= 0x4F {
                if i + 1 == u.n && rex_consumed(b, u.used) {
                    PW_NONE
                } else {
                    b
                }
            } else {
                PW_NONE
            }
        }
    }
}

/// Collects the words for the first `u.n` bytes of `code`.
fn collect(code: &[u8], l: Last, u: Use) -> Words {
    let mut w = no_words();
    let mut i: usize = 0;
    while i < u.n && i < code.len() && i < 15 {
        let word = word_for(code[i], i, l, u);
        if word != PW_NONE && (w.n as usize) < 16 {
            w.w[w.n as usize] = word;
            w.n += 1;
        }
        i += 1;
    }
    w
}

/// The prefix words of instruction `x` (bytes `code`), whose table entry
/// is `v`, given the mandatory prefix and the `U_*` bits it consumed.
pub fn prefix_words(code: &[u8], x: Insn, v: u64, mand: u8, used: u8) -> Words {
    let n = prefix_len(x);
    let l = last_prefixes(code, n);
    let mem = x.has_modrm && (x.modrm >> 6) != 3;
    collect(
        code,
        l,
        Use {
            v,
            mand,
            used,
            n,
            mem,
            lock: x.lock,
            pp: x.pp,
        },
    )
}
