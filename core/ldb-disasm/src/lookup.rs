//! Finding the table entry of an instruction.
//!
//! The entries of `tables` are sorted by a key made of the encoding space,
//! the opcode map, the mandatory-prefix column and the opcode byte
//! (`key`). Several entries can share a key (opcode groups selected by
//! ModRM.reg, register and memory forms, names that depend on the operand
//! size or REX.W, ...); they are tried in table order and the first whose
//! conditions hold (`conds_ok`) is taken.
//!
//! Entry value layout (`u64`, written by `gen/gen.py`):
//!
//! | bits | field |
//! | --- | --- |
//! | 0-11 | mnemonic id |
//! | 12-19 | operand form id |
//! | 20-21 | W: 0 any, 1 W0, 2 W1 |
//! | 22-24 | vector length: 0 any, 1 L0, 2 L1, 3 L2, 4 L1 or L2, 5 L0 or L1 |
//! | 25-26 | ModRM.mod: 0 any, 1 memory, 2 register |
//! | 27-30 | ModRM.reg: 0 any, 8 + reg |
//! | 31-34 | ModRM.rm: 0 any, 8 + rm (register forms) |
//! | 35-36 | operand size: 0 any, 1 16, 2 32, 3 64 |
//! | 37-39 | predicate alias: 0 none, 1 cmp, 2 vpcmp, 3 pclmul, 4 vpcom; 5: no alias, the destination register must differ from the sources; 6: no alias, EVEX masking is invalid |
//! | 40-41 | EVEX broadcast element: 0 none, 1 dword, 2 qword, 3 word |
//! | 42-43 | EVEX rounding: 0 none, 1 sae, 2 rounding control |
//! | 44 | `rep` prefix word (string instructions) |
//! | 45 | `repz`/`repnz` prefix words (cmps, scas) |
//! | 46 | `bnd` prefix word (F2 on branches) |
//! | 47 | `notrack` prefix word (3E on indirect branches) |
//! | 48 | print `{1toN}` after a broadcast operand |
//! | 49-50 | REX.B: 0 any, 1 clear, 2 set |
//! | 51-52 | address size: 0 any, 1 64, 2 32 |
//! | 53 | `{vex}` pseudo-prefix word |
//! | 54 | bit 8 of the operand form id |
//! | 55 | F2/F3 print as `xacquire`/`xrelease` with a memory operand (xchg) |
//! | 56 | the same with a `lock` prefix (lockable instructions) |
//! | 57 | a 66 prefix is consumed even when REX.W sets the operand size |
//! | 58 | F3 prints as `xrelease` with a memory operand (stores) |
//! | 59 | no `{evex}` pseudo-prefix although a VEX form exists |
//! | 60 | print `{1toN}` after any broadcast operand |
//! | 61-62 | EVEX disp8 scale by element: 0 none, 1 byte, 2 word, 3 dword (W0) or qword (W1) |
//! | 63 | a RIP-relative memory operand is invalid |

use crate::tables::{key_at, val_at, NENTRIES};

/// Encoding spaces (bits 14-16 of a key).
pub const SPACE_LEGACY: u8 = 0;
pub const SPACE_VEX: u8 = 1;
pub const SPACE_EVEX: u8 = 2;
pub const SPACE_XOP: u8 = 3;
pub const SPACE_3DNOW: u8 = 4;
/// Entries that apply only to REX2 encodings (tried first for them).
pub const SPACE_REX2: u8 = 5;

/// The prefix column of prefix-insensitive legacy entries.
pub const PP_ANY: u8 = 4;
/// The prefix column of legacy entries that allow 66 (operand size) but
/// not F2/F3.
pub const PP_NOREP: u8 = 5;

/// What the conditions of an entry are checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sel {
    pub w: bool,
    /// Vector length (VEX.L, EVEX.L'L).
    pub l: u8,
    pub mem: bool,
    /// ModRM.reg and ModRM.rm, without extensions.
    pub reg: u8,
    pub rm: u8,
    /// Effective operand size: 1 for 16, 2 for 32, 3 for 64 bits.
    pub osz: u8,
    pub rexb: bool,
    pub a32: bool,
}

pub fn key(space: u8, map: u8, pp: u8, opcode: u8) -> u32 {
    ((space as u32 & 7) << 14) | ((map as u32 & 7) << 11) | ((pp as u32 & 7) << 8) | opcode as u32
}

/// The first entry index whose key is at least `k` (`NENTRIES` if none).
pub fn lower_bound(k: u32) -> usize {
    let mut lo: usize = 0;
    let mut hi: usize = NENTRIES;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if key_at(mid) < k {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn field(v: u64, shift: u32, mask: u64) -> u8 {
    ((v >> shift) & mask) as u8
}

fn w_ok(c: u8, w: bool) -> bool {
    match c {
        1 => !w,
        2 => w,
        _ => true,
    }
}

fn l_ok(c: u8, l: u8) -> bool {
    match c {
        1 => l == 0,
        2 => l == 1,
        3 => l == 2,
        4 => l == 1 || l == 2,
        5 => l == 0 || l == 1,
        _ => true,
    }
}

fn mod_ok(c: u8, mem: bool) -> bool {
    match c {
        1 => mem,
        2 => !mem,
        _ => true,
    }
}

fn sel_ok(c: u8, v: u8) -> bool {
    if c >= 8 {
        (c & 7) == v
    } else {
        true
    }
}

fn osz_ok(c: u8, osz: u8) -> bool {
    if c == 0 {
        true
    } else {
        c == osz
    }
}

fn flag_ok(c: u8, f: bool) -> bool {
    match c {
        1 => !f,
        2 => f,
        _ => true,
    }
}

/// True if the conditions of entry value `v` hold for `s`.
pub fn conds_ok(v: u64, s: Sel) -> bool {
    w_ok(field(v, 20, 3), s.w)
        && l_ok(field(v, 22, 7), s.l)
        && mod_ok(field(v, 25, 3), s.mem)
        && sel_ok(field(v, 27, 15), s.reg)
        && sel_ok(field(v, 31, 15), s.rm)
        && osz_ok(field(v, 35, 3), s.osz)
        && flag_ok(field(v, 49, 3), s.rexb)
        && flag_ok(field(v, 51, 3), s.a32)
}

/// The first entry from index `start` on with key `k` whose conditions
/// hold, or 0.
pub fn scan(start: usize, k: u32, s: Sel) -> u64 {
    let mut i = start;
    while i < NENTRIES {
        if key_at(i) != k {
            return 0;
        }
        let v = val_at(i);
        if conds_ok(v, s) {
            return v;
        }
        i += 1;
    }
    0
}

/// The entry for key `k` under `s`, or 0.
pub fn find(k: u32, s: Sel) -> u64 {
    scan(lower_bound(k), k, s)
}

// Field accessors.

pub fn name_of(v: u64) -> u16 {
    (v & 0xFFF) as u16
}

pub fn form_of(v: u64) -> u16 {
    (field(v, 12, 255) as u16) | ((field(v, 54, 1) as u16) << 8)
}

pub fn wcond_of(v: u64) -> u8 {
    field(v, 20, 3)
}

pub fn osz_cond_of(v: u64) -> u8 {
    field(v, 35, 3)
}

pub fn alias_of(v: u64) -> u8 {
    field(v, 37, 7)
}

pub fn bcst_of(v: u64) -> u8 {
    field(v, 40, 3)
}

pub fn rnd_of(v: u64) -> u8 {
    field(v, 42, 3)
}

pub fn t1s_of(v: u64) -> u8 {
    field(v, 61, 3)
}

pub fn addr_cond_of(v: u64) -> u8 {
    field(v, 51, 3)
}

pub fn has_flag(v: u64, bit: u32) -> bool {
    (v >> bit) & 1 != 0
}

pub const F_REP: u32 = 44;
pub const F_REPZ: u32 = 45;
pub const F_BND: u32 = 46;
pub const F_NOTRACK: u32 = 47;
pub const F_BCST_COUNT: u32 = 48;
pub const F_VEX: u32 = 53;
pub const F_HLE_XCHG: u32 = 55;
pub const F_HLE_LOCK: u32 = 56;
pub const F_D16: u32 = 57;
pub const F_HLE_STORE: u32 = 58;
pub const F_NO_EVEX: u32 = 59;
pub const F_BCST_ALWAYS: u32 = 60;
pub const F_NO_RIP: u32 = 63;
