//! Everything specific to x86-64 System V: DWARF register numbers, which
//! registers survive a call, the frame-pointer layout and the instruction
//! check of the return-address heuristic. Nothing else in the crate names
//! an x86-64 register or offset; another architecture would replace this
//! module.

use ldb_x86::{decode, flow, Flow, MAX_LEN};

/// Number of register slots a frame carries: the 16 general-purpose
/// registers and the return address / instruction pointer, indexed by their
/// DWARF numbers (System V psABI, figure 3.36).
pub const NREGS: usize = 17;

pub const RAX: u64 = 0;
pub const RDX: u64 = 1;
pub const RCX: u64 = 2;
pub const RBX: u64 = 3;
pub const RSI: u64 = 4;
pub const RDI: u64 = 5;
pub const RBP: u64 = 6;
pub const RSP: u64 = 7;
pub const R8: u64 = 8;
pub const R9: u64 = 9;
pub const R10: u64 = 10;
pub const R11: u64 = 11;
pub const R12: u64 = 12;
pub const R13: u64 = 13;
pub const R14: u64 = 14;
pub const R15: u64 = 15;
/// The return address column, used as `rip`.
pub const RIP: u64 = 16;

/// The stack pointer: the caller's value is the CFA unless a rule says
/// otherwise.
pub const SP: u64 = RSP;
/// The frame pointer of the frame-pointer chain.
pub const FP: u64 = RBP;
/// The program counter slot.
pub const PC: u64 = RIP;

/// Size of an address and of a stack slot, in bytes.
pub const ADDRESS_SIZE: u8 = 8;
pub const WORD: u64 = 8;

/// Where a frame-pointer frame keeps things, relative to the frame pointer:
/// the caller's frame pointer at `[fp]`, the return address at `[fp + 8]`;
/// the caller's stack pointer (and the CFA) is `fp + 16`.
pub const FP_SAVED_FP: u64 = 0;
pub const FP_RETURN_ADDRESS: u64 = 8;
pub const FP_CFA: u64 = 16;

/// At a function's first instruction the return address is at `[sp]` and
/// the CFA is `sp + 8`.
pub const ENTRY_CFA: u64 = 8;

/// Bytes of code before a candidate return address that the heuristic
/// looks at for a call instruction ending there.
pub const CODE_WINDOW: usize = 16;

/// True for the registers a callee must preserve (rbx, rbp, r12 to r15).
/// rsp is preserved too, but recovered from the CFA, and rip is the return
/// address.
pub fn is_callee_saved(r: u64) -> bool {
    r == RBX || r == RBP || r == R12 || r == R13 || r == R14 || r == R15
}

/// True if `a` is aligned to a stack slot.
pub fn slot_aligned(a: u64) -> bool {
    a % WORD == 0
}

fn is_call(f: Flow) -> bool {
    matches!(f, Flow::Call(_) | Flow::CallIndirect(_) | Flow::CallFar(_))
}

/// True if some call instruction occupies exactly the last `k` bytes of
/// `code` (the bytes just before `ra`), for some `k` from 2 to 15: then `ra`
/// can be a return address. A heuristic: unrelated bytes can decode as a
/// call too.
pub fn call_ends_at(code: [u8; CODE_WINDOW], ra: u64) -> bool {
    call_before(&code, ra)
}

fn call_before(code: &[u8], ra: u64) -> bool {
    let mut k: usize = 2;
    while k <= MAX_LEN && k <= code.len() {
        let off = code.len() - k;
        if let Ok(x) = decode(code, off) {
            if x.len == k && is_call(flow(x, ra.wrapping_sub(k as u64))) {
                return true;
            }
        }
        k += 1;
    }
    false
}
