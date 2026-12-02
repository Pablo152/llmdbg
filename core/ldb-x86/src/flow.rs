//! What a decoded instruction does to control flow, the stack pointer and
//! memory, as far as a debugger needs it to step, place breakpoints, and
//! later unwind and trace.
//!
//! Everything here is a function of an `Insn` (and, for targets, the
//! instruction's address); nothing reads the instruction bytes again.

use crate::{Encoding, Insn};

/// Marks the absence of a base or index register.
pub const NO_REG: u8 = 0xFF;

/// A memory operand given by ModRM (and SIB). The effective address is
/// `base + index * scale + disp` (registers absent as `NO_REG` count as 0),
/// or `rip_target` when `rip_relative`; with `addr32` it is truncated to
/// 32 bits; with `seg` = `0x64`/`0x65` the FS/GS base is added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemOperand {
    /// General register number 0-15 (16-31 with APX), or `NO_REG`.
    pub base: u8,
    /// General register number, or `NO_REG`; a vector register number when
    /// `vsib`.
    pub index: u8,
    /// 1, 2, 4 or 8.
    pub scale: u8,
    /// The displacement as encoded, sign-extended. For EVEX with an 8-bit
    /// displacement (`disp8_scaled`) the processor multiplies it by a factor
    /// that depends on the instruction (`disp8*N`), which is not computed
    /// here.
    pub disp: i64,
    pub disp8_scaled: bool,
    pub rip_relative: bool,
    /// The effective address of a RIP-relative operand: the address of the
    /// next instruction plus `disp`, wrapping (and truncated to 32 bits with
    /// `addr32`). 0 when not RIP-relative.
    pub rip_target: u64,
    /// Address size 32 (`67` prefix).
    pub addr32: bool,
    /// `0x64` (FS), `0x65` (GS) or 0.
    pub seg: u8,
    /// Vector SIB (gathers and scatters): `index` names a vector register.
    pub vsib: bool,
}

/// The operand of an indirect near branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    /// General register number (0 = rax ... 15 = r15, 16-31 with APX).
    Reg(u8),
    /// The target is read from memory (8 bytes, or 2 with operand size 16).
    Mem(MemOperand),
}

/// Control-flow class. Targets are absolute, computed from the
/// instruction's address as the processor does (64-bit wrapping; truncated
/// to 16 bits when a `66` prefix makes the operand size 16, as AMD
/// processors do).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Falls through to the next instruction (or faults).
    Sequential,
    /// `jmp rel8/rel32`.
    Jump(u64),
    /// `jcc rel8/rel32`.
    CondJump(u64),
    /// `call rel32`.
    Call(u64),
    /// `loop`, `loope`, `loopne`, `jrcxz`/`jecxz`: conditional on rcx.
    Loop(u64),
    /// `xbegin rel32`: falls through, the target is the abort handler.
    XBegin(u64),
    /// `xabort ib`.
    XAbort(u8),
    /// `jmpabs imm64` (APX).
    JumpAbs(u64),
    /// `jmp r/m64` (`FF /4`).
    JumpIndirect(Operand),
    /// `call r/m64` (`FF /2`).
    CallIndirect(Operand),
    /// `jmp far m16:64` (`FF /5`).
    JumpFar(MemOperand),
    /// `call far m16:64` (`FF /3`).
    CallFar(MemOperand),
    /// `ret` / `ret imm16` (bytes popped after the return address).
    Ret(u16),
    /// `retf` / `retf imm16`.
    RetFar(u16),
    /// `iret`/`iretq`.
    Iret,
    Syscall,
    Sysret,
    Sysenter,
    Sysexit,
    /// `int3` (`CC`).
    Int3,
    /// `int1`/`icebp` (`F1`).
    Int1,
    /// `int ib` (`CD`), including `CD 03`.
    Int(u8),
    /// `ud0`, `ud1`, `ud2`, `udb` (`D6`).
    Ud,
    Hlt,
}

/// How an instruction uses its ModRM memory operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemAccess {
    /// No memory operand through ModRM (register form, or no ModRM).
    None,
    /// The address is computed but memory is not accessed (`lea`, `nop`
    /// r/m, prefetch and other hints).
    AddressOnly,
    Read,
    Write,
    ReadWrite,
    /// Accesses memory in a way this classifier does not record (SSE, x87,
    /// system instructions, ...).
    Unknown,
}

fn is_legacy(x: Insn, map: u8) -> bool {
    (x.encoding == Encoding::Legacy || x.encoding == Encoding::Rex2) && x.map == map
}

/// The address of the next instruction.
pub fn next_address(x: Insn, addr: u64) -> u64 {
    addr.wrapping_add(x.len as u64)
}

/// Operand size 16 for a near branch: `66` without `REX.W`.
fn short_branch(x: Insn) -> bool {
    x.opsize && !x.w
}

/// The target of a relative branch whose displacement is the immediate.
pub fn relative_target(x: Insn, addr: u64) -> u64 {
    let rel: i64 = if x.imm_size == 1 {
        (x.imm as u8 as i8) as i64
    } else if x.imm_size == 2 {
        (x.imm as u16 as i16) as i64
    } else {
        (x.imm as u32 as i32) as i64
    };
    let t = next_address(x, addr).wrapping_add(rel as u64);
    if short_branch(x) {
        t & 0xFFFF
    } else {
        t
    }
}

/// True if the instruction has a ModRM memory operand (not a register
/// form; not the ModRM of `mov` to/from control and debug registers).
pub fn has_memory_operand(x: Insn) -> bool {
    x.has_modrm && x.modrm >> 6 != 3 && !crate::decode::mod_ignored(x)
}

/// VEX/EVEX gathers, scatters and their prefetches use a vector index.
fn is_vsib(x: Insn) -> bool {
    (x.encoding == Encoding::Vex3 || x.encoding == Encoding::Evex)
        && x.map == 2
        && ((x.opcode >= 0x90 && x.opcode <= 0x93)
            || (x.opcode >= 0xA0 && x.opcode <= 0xA3)
            || x.opcode == 0xC6
            || x.opcode == 0xC7)
}

/// The ModRM memory operand, assuming there is one (`has_memory_operand`).
pub fn memory_operand_unchecked(x: Insn, addr: u64) -> MemOperand {
    let md = x.modrm >> 6;
    let rm = x.modrm & 7;
    let vsib = is_vsib(x);
    let mut m = MemOperand {
        base: NO_REG,
        index: NO_REG,
        scale: 1,
        disp: x.disp,
        disp8_scaled: x.encoding == Encoding::Evex && x.disp_size == 1,
        rip_relative: false,
        rip_target: 0,
        addr32: x.addrsize,
        seg: x.seg,
        vsib,
    };
    if x.has_sib {
        let ss = x.sib >> 6;
        m.scale = if ss == 0 {
            1
        } else if ss == 1 {
            2
        } else if ss == 2 {
            4
        } else {
            8
        };
        let idx = (x.sib >> 3) & 7;
        if vsib {
            m.index = idx | (x.ext_x & 8) | (x.vvvv & 16);
        } else if idx != 4 || x.ext_x != 0 {
            m.index = idx | x.ext_x;
        }
        let b = x.sib & 7;
        if !(b == 5 && md == 0) {
            m.base = b | x.ext_b;
        }
    } else if md == 0 && rm == 5 {
        m.rip_relative = true;
        let t = next_address(x, addr).wrapping_add(x.disp as u64);
        m.rip_target = if x.addrsize { t & 0xFFFF_FFFF } else { t };
    } else {
        m.base = rm | x.ext_b;
    }
    m
}

/// The ModRM memory operand, if the instruction has one. `addr` is the
/// instruction's address (used for RIP-relative operands).
pub fn memory_operand(x: Insn, addr: u64) -> Option<MemOperand> {
    if has_memory_operand(x) {
        Some(memory_operand_unchecked(x, addr))
    } else {
        None
    }
}

/// The r/m operand of an indirect branch.
fn rm_operand(x: Insn, addr: u64) -> Operand {
    if x.modrm >> 6 == 3 {
        Operand::Reg((x.modrm & 7) | x.ext_b)
    } else {
        Operand::Mem(memory_operand_unchecked(x, addr))
    }
}

/// The control-flow class of `x`, located at `addr`.
pub fn flow(x: Insn, addr: u64) -> Flow {
    if is_legacy(x, 0) {
        return flow_one_byte(x, addr);
    }
    if is_legacy(x, 1) {
        return flow_0f(x, addr);
    }
    Flow::Sequential
}

fn flow_one_byte(x: Insn, addr: u64) -> Flow {
    let reg = (x.modrm >> 3) & 7;
    match x.opcode {
        0x70..=0x7F => Flow::CondJump(relative_target(x, addr)),
        0xE0..=0xE3 => Flow::Loop(relative_target(x, addr)),
        0xE8 => Flow::Call(relative_target(x, addr)),
        0xE9 | 0xEB => Flow::Jump(relative_target(x, addr)),
        0xC2 => Flow::Ret(x.imm as u16),
        0xC3 => Flow::Ret(0),
        0xCA => Flow::RetFar(x.imm as u16),
        0xCB => Flow::RetFar(0),
        0xCF => Flow::Iret,
        0xCC => Flow::Int3,
        0xCD => Flow::Int(x.imm as u8),
        0xF1 => Flow::Int1,
        0xD6 => Flow::Ud,
        0xF4 => Flow::Hlt,
        0xC6 => {
            if x.modrm == 0xF8 {
                Flow::XAbort(x.imm as u8)
            } else {
                Flow::Sequential
            }
        }
        0xC7 => {
            if x.modrm == 0xF8 {
                Flow::XBegin(relative_target(x, addr))
            } else {
                Flow::Sequential
            }
        }
        0xA1 => {
            if x.encoding == Encoding::Rex2 {
                Flow::JumpAbs(x.imm)
            } else {
                Flow::Sequential
            }
        }
        0xFF => {
            if reg == 2 {
                Flow::CallIndirect(rm_operand(x, addr))
            } else if reg == 4 {
                Flow::JumpIndirect(rm_operand(x, addr))
            } else if reg == 3 {
                Flow::CallFar(memory_operand_unchecked(x, addr))
            } else if reg == 5 {
                Flow::JumpFar(memory_operand_unchecked(x, addr))
            } else {
                Flow::Sequential
            }
        }
        _ => Flow::Sequential,
    }
}

fn flow_0f(x: Insn, addr: u64) -> Flow {
    match x.opcode {
        0x05 => Flow::Syscall,
        0x07 => Flow::Sysret,
        0x34 => Flow::Sysenter,
        0x35 => Flow::Sysexit,
        0x0B | 0xB9 | 0xFF => Flow::Ud,
        0x80..=0x8F => Flow::CondJump(relative_target(x, addr)),
        _ => Flow::Sequential,
    }
}

/// True if the instruction changes rsp implicitly: push, pop, call, ret,
/// enter, leave, pushf, popf, iret (and APX push2/pop2). Not `int`,
/// `syscall` and other privilege transitions.
pub fn writes_rsp(x: Insn) -> bool {
    let reg = (x.modrm >> 3) & 7;
    if is_legacy(x, 0) {
        return match x.opcode {
            0x50..=0x5F => true,
            0x68 | 0x6A | 0x8F | 0x9C | 0x9D => true,
            0xC2 | 0xC3 | 0xC8 | 0xC9 | 0xCA | 0xCB | 0xCF | 0xE8 => true,
            0xFF => reg == 2 || reg == 3 || reg == 6,
            _ => false,
        };
    }
    if is_legacy(x, 1) {
        return x.opcode == 0xA0 || x.opcode == 0xA1 || x.opcode == 0xA8 || x.opcode == 0xA9;
    }
    if x.encoding == Encoding::Evex && x.map == 4 {
        return (x.opcode == 0x8F && reg == 0) || (x.opcode == 0xFF && reg == 6);
    }
    false
}

/// A string instruction (`movs`, `cmps`, `stos`, `lods`, `scas`, `ins`,
/// `outs`) with a `rep`/`repe`/`repne` prefix.
pub fn is_rep_string(x: Insn) -> bool {
    is_legacy(x, 0)
        && x.rep != 0
        && ((x.opcode >= 0xA4 && x.opcode <= 0xA7)
            || (x.opcode >= 0xAA && x.opcode <= 0xAF)
            || (x.opcode >= 0x6C && x.opcode <= 0x6F))
}

/// `endbr64` (`F3 0F 1E FA`).
pub fn is_endbr64(x: Insn) -> bool {
    is_legacy(x, 1) && x.opcode == 0x1E && x.rep == 0xF3 && x.has_modrm && x.modrm == 0xFA
}

/// `endbr32` (`F3 0F 1E FB`).
pub fn is_endbr32(x: Insn) -> bool {
    is_legacy(x, 1) && x.opcode == 0x1E && x.rep == 0xF3 && x.has_modrm && x.modrm == 0xFB
}

/// A NOP form: `90` (not `pause`, not `xchg` with r8) and `0F 1F /0`.
pub fn is_nop(x: Insn) -> bool {
    if is_legacy(x, 0) {
        return x.opcode == 0x90 && x.ext_b == 0 && x.rep != 0xF3;
    }
    is_legacy(x, 1) && x.opcode == 0x1F && (x.modrm >> 3) & 7 == 0
}

fn access_code(c: u8) -> MemAccess {
    match c {
        1 => MemAccess::AddressOnly,
        2 => MemAccess::Read,
        3 => MemAccess::Write,
        4 => MemAccess::ReadWrite,
        _ => MemAccess::Unknown,
    }
}

/// How the ModRM memory operand is used. Recorded for the common integer
/// instructions of the one-byte and `0F` maps; `Unknown` elsewhere. For
/// `bt`/`bts`/`btr`/`btc` with a register bit offset the access may lie
/// beyond the operand address.
pub fn mem_access(x: Insn) -> MemAccess {
    if !has_memory_operand(x) {
        return MemAccess::None;
    }
    let reg = (x.modrm >> 3) & 7;
    if is_legacy(x, 0) {
        let c = crate::tables::ONE_BYTE_ACCESS[x.opcode as usize];
        if c != 6 {
            return access_code(c);
        }
        return match x.opcode {
            0x80 | 0x81 | 0x83 => {
                if reg == 7 {
                    MemAccess::Read
                } else {
                    MemAccess::ReadWrite
                }
            }
            0xF6 | 0xF7 => {
                if reg == 2 || reg == 3 {
                    MemAccess::ReadWrite
                } else {
                    MemAccess::Read
                }
            }
            0xFE => MemAccess::ReadWrite,
            _ => {
                if reg < 2 {
                    MemAccess::ReadWrite
                } else {
                    MemAccess::Read
                }
            }
        };
    }
    if is_legacy(x, 1) {
        return match x.opcode {
            0x40..=0x4F => MemAccess::Read,
            0x90..=0x9F => MemAccess::Write,
            0xA3 | 0xAF | 0xB6 | 0xB7 | 0xBE | 0xBF | 0xBC | 0xBD | 0xB8 => MemAccess::Read,
            0xAB | 0xB3 | 0xBB | 0xA4 | 0xA5 | 0xAC | 0xAD | 0xB0 | 0xB1 | 0xC0 | 0xC1 => {
                MemAccess::ReadWrite
            }
            0xBA => {
                if reg == 4 {
                    MemAccess::Read
                } else {
                    MemAccess::ReadWrite
                }
            }
            0xC7 => {
                if reg == 1 {
                    MemAccess::ReadWrite
                } else {
                    MemAccess::Unknown
                }
            }
            0x0D | 0x18 | 0x19 | 0x1C | 0x1D | 0x1E | 0x1F => MemAccess::AddressOnly,
            _ => MemAccess::Unknown,
        };
    }
    MemAccess::Unknown
}
