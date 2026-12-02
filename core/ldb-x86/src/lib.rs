//! x86-64 instruction length decoder and control-flow classifier, 64-bit
//! mode only.
//!
//! `decode(bytes, offset)` reads one instruction and returns its structure
//! (`Insn`): prefixes, encoding (legacy, REX2, VEX, EVEX, XOP), opcode map
//! and byte, ModRM, SIB, displacement and immediate, and the total length.
//! The functions of `flow` classify a decoded instruction for a debugger:
//! control-flow kind with absolute targets (`flow`), the memory operand
//! (`memory_operand`, `mem_access`), and flags (`writes_rsp`,
//! `is_rep_string`, `is_endbr64`, `is_nop`; `Insn::lock`). Operand decoding
//! and assembly text are out of scope; the coarse identity of an
//! instruction is (`encoding`, `map`, `opcode`, `pp`, ModRM.reg where it
//! selects the instruction).
//!
//! The opcode tables (`tables`) are written by hand from the Intel and AMD
//! opcode maps. What `Invalid` covers: opcodes invalid in 64-bit mode
//! (`06`, `27`, `60`, `82`, `9A`, `C4`/`C5` as LES/LDS, `CE`, `D4`, `EA`,
//! ...); opcode bytes no prefix combination defines in the legacy `0F`,
//! `0F 38`, `0F 3A` maps and 3DNow!; reserved members of the opcode groups
//! listed in `decode::modrm_ok`; VEX, EVEX and XOP after `66`/`F2`/`F3`/
//! `F0`/REX; REX2 on the opcode rows APX excludes. Not checked: whether a
//! defined opcode is defined with the given mandatory prefix, vector
//! length or W bit, which opcodes exist in the VEX, EVEX and XOP maps (every
//! opcode of a supported map is accepted with the map's ModRM/immediate
//! layout), register-only or memory-only forms beyond the listed groups,
//! and `lock` on instructions that do not allow it (`Insn::lock` reports
//! the prefix).
//!
//! Every byte is untrusted. No function here panics: the decoder looks at
//! no more than 15 bytes from `offset`, the prefix loop is bounded by 15,
//! and every read is bounds-checked.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`:
//! one loop in the whole crate (`scan_prefixes`), no iterators or closures,
//! plain `Copy` structs passed by value, tables as literal `const` arrays.
//! (Hence also `a >= x && a <= y` rather than `RangeInclusive::contains`.)
//!
//! # Architectural choices
//!
//! - A REX byte followed by another prefix is ignored, as the SDM says
//!   (vol. 2, 2.2.1) and as this machine's processor does
//!   (`tests/hardware.rs`); both GNU objdump and llvm-objdump apply it.
//! - `66` on a near relative branch (`jmp`, `call`, `jcc`, `loop`,
//!   `jrcxz`, `xbegin`) without `REX.W` gives a 16-bit displacement and a
//!   target truncated to 16 bits. That is AMD's behaviour (checked on this
//!   machine) and GNU objdump's; Intel processors ignore `66` there except
//!   for `xbegin`. llvm-objdump reads `66 E8` as `call rel32` and `66 E9`
//!   as `jmp rel16`.
//! - `F1` (`int1`), `F6`/`F7 /1` (`test`), group 2 `/6` (`sal`), `0F FF /r`
//!   (`ud0`) and `D6` (`udb`) are decoded, as GNU objdump does;
//!   llvm-objdump rejects them.
//! - `0F 19`-`0F 1F` are decoded with any ModRM (hint NOPs; MPX operand
//!   constraints of `0F 1A`/`0F 1B` are not checked).
//! - REX2 on map 0 rows 4, 7, A, E (except `jmpabs`) and map 1 rows 3, 8,
//!   REX before REX2, and a prefix or escape byte after REX2 are invalid
//!   (APX); both disassemblers decode some of these.
//! - VEX/EVEX/XOP after `66`, `F2`, `F3`, `F0` or REX are invalid (#UD);
//!   GNU objdump ignores the legacy prefix and llvm-objdump the REX.
//! - With `66`/`F2` and a memory operand, `0F 78` has no immediate (both
//!   disassemblers read it as `vmread`); `extrq`/`insertq` take `ib ib`
//!   only in the register form.
//!
//! The tests compare the decoder with both disassemblers on about 107
//! million instructions of system binaries and on about a million generated
//! encodings; every difference is in a named class (`tests/common`,
//! `tests/encodings.rs`).

#![allow(clippy::manual_range_contains)]

pub mod decode;
pub mod flow;
pub mod tables;

pub use decode::{decode, MAX_LEN};
pub use flow::{
    flow, has_memory_operand, is_endbr32, is_endbr64, is_nop, is_rep_string, mem_access,
    memory_operand, writes_rsp, Flow, MemAccess, MemOperand, Operand, NO_REG,
};

use ldb_bytes::read;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The input ends before the instruction does.
    Truncated,
    /// The instruction would be longer than 15 bytes (the processor raises
    /// #GP).
    TooLong,
    /// Undefined, or invalid in 64-bit mode (see the crate documentation
    /// for what is checked).
    Invalid,
    /// A VEX opcode map this decoder does not know (VEX maps 4 to 6).
    Unsupported,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// How the opcode is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Legacy and REX prefixes, escape bytes `0F`, `0F 38`, `0F 3A`.
    Legacy,
    /// The APX `D5` prefix (maps 0 and 1).
    Rex2,
    /// Two-byte VEX (`C5`).
    Vex2,
    /// Three-byte VEX (`C4`).
    Vex3,
    /// EVEX (`62`).
    Evex,
    /// AMD XOP (`8F` with map 8 to 10).
    Xop,
}

/// One decoded instruction. Positions (`*_pos`) are byte offsets from the
/// start of the instruction; a field whose `has_*` flag is false or whose
/// size is 0 is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insn {
    /// Total length in bytes, 1 to 15.
    pub len: usize,
    pub encoding: Encoding,
    /// Opcode map: 0 one-byte, 1 `0F`, 2 `0F 38`, 3 `0F 3A` for legacy and
    /// REX2 encodings; the `mmmmm`/`mmm` field for VEX, EVEX and XOP. A
    /// 3DNow! instruction is map 1, opcode `0F`, and its trailing opcode
    /// byte is the immediate.
    pub map: u8,
    pub opcode: u8,
    pub opcode_pos: usize,
    /// Mandatory-prefix selector: 0 none, 1 `66`, 2 `F3`, 3 `F2` (VEX
    /// `pp`; for legacy encodings derived from the prefixes, `F2`/`F3`
    /// over `66`).
    pub pp: u8,
    /// `F0` is present.
    pub lock: bool,
    /// The last `F2`/`F3` prefix byte, or 0.
    pub rep: u8,
    /// The last FS/GS override (`0x64`/`0x65`), or 0.
    pub seg: u8,
    /// A `3E` prefix is present (`notrack` on indirect branches).
    pub ds: bool,
    /// `66` is present (for EVEX map 4: `pp` = 1).
    pub opsize: bool,
    /// `67` is present.
    pub addrsize: bool,
    /// The REX prefix in effect (`0x40`-`0x4F`), or 0.
    pub rex: u8,
    /// REX.W, REX2.W, VEX.W, EVEX.W or XOP.W.
    pub w: bool,
    /// Added to ModRM.reg, SIB.index and ModRM.rm/SIB.base to form register
    /// numbers: 0, 8, 16 or 24 (REX, REX2, VEX, EVEX register extensions).
    pub ext_r: u8,
    pub ext_x: u8,
    pub ext_b: u8,
    /// VEX.L, or EVEX.L'L.
    pub vex_l: u8,
    /// The VEX/EVEX/XOP extra register operand (already un-inverted; bit 4
    /// is EVEX.V').
    pub vvvv: u8,
    pub has_modrm: bool,
    pub modrm: u8,
    pub modrm_pos: usize,
    pub has_sib: bool,
    pub sib: u8,
    /// 0, 1 or 4.
    pub disp_size: usize,
    pub disp_pos: usize,
    /// Sign-extended displacement as encoded.
    pub disp: i64,
    /// 0, 1, 2, 3 (`enter`), 4 or 8.
    pub imm_size: usize,
    pub imm_pos: usize,
    /// The immediate bytes, little-endian, zero-extended. For `enter` it
    /// holds `iw | ib << 16`, for `extrq`/`insertq` both bytes, for
    /// `A0`-`A3` the absolute address.
    pub imm: u64,
}

impl Insn {
    /// ModRM.mod (0 if there is no ModRM).
    pub fn modrm_mod(self) -> u8 {
        self.modrm >> 6
    }

    /// ModRM.reg without extension (0 if there is no ModRM). Selects the
    /// instruction in the opcode groups.
    pub fn modrm_reg(self) -> u8 {
        (self.modrm >> 3) & 7
    }

    /// ModRM.rm without extension.
    pub fn modrm_rm(self) -> u8 {
        self.modrm & 7
    }
}
