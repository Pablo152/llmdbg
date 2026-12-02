//! Instruction structure: prefixes, opcode map, ModRM, SIB, displacement
//! and immediate, and so the length.
//!
//! The decoder works on `code = &bytes[offset..]` and only ever looks at
//! its first `MAX_LEN` bytes: every position is below 15 plus the size of
//! the last field read, so positions never overflow. `byte_at` reports
//! `TooLong` for a position at or past 15 before it reports `Truncated` for
//! a position past the input, so an instruction that is too long is
//! reported as such even when the input also ends early.

use ldb_bytes::read;

use crate::tables::*;
use crate::{Encoding, Error, Insn};

/// The architectural limit on instruction length.
pub const MAX_LEN: usize = 15;

/// Legacy and REX prefixes in front of the opcode (or in front of a VEX,
/// EVEX, XOP or REX2 prefix).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefixes {
    /// Number of prefix bytes; the next byte is at this position.
    pub len: usize,
    pub lock: bool,
    /// The last `F2` or `F3` byte, or 0.
    pub rep: u8,
    /// The last `64` (FS) or `65` (GS) byte, or 0. The other segment
    /// overrides have no effect in 64-bit mode.
    pub seg: u8,
    /// A `3E` byte is present (`notrack` on indirect branches under CET).
    pub ds: bool,
    /// `66` is present.
    pub opsize: bool,
    /// `67` is present.
    pub addrsize: bool,
    /// The REX byte (`40`-`4F`) if it is the last prefix, else 0. A REX
    /// byte followed by a legacy prefix is ignored by the processor.
    pub rex: u8,
}

/// Reads the prefixes at the start of `code`. At most 14 prefix bytes fit
/// in an instruction; a 15th is `TooLong`.
pub fn scan_prefixes(code: &[u8]) -> Result<Prefixes, Error> {
    let mut p = Prefixes {
        len: 0,
        lock: false,
        rep: 0,
        seg: 0,
        ds: false,
        opsize: false,
        addrsize: false,
        rex: 0,
    };
    let mut i: usize = 0;
    while i < MAX_LEN {
        if i >= code.len() {
            return Err(Error::Truncated);
        }
        let b = code[i];
        if b == 0xF0 {
            p.lock = true;
            p.rex = 0;
        } else if b == 0xF2 || b == 0xF3 {
            p.rep = b;
            p.rex = 0;
        } else if b == 0x66 {
            p.opsize = true;
            p.rex = 0;
        } else if b == 0x67 {
            p.addrsize = true;
            p.rex = 0;
        } else if b == 0x64 || b == 0x65 {
            p.seg = b;
            p.rex = 0;
        } else if b == 0x3E {
            p.ds = true;
            p.rex = 0;
        } else if b == 0x26 || b == 0x2E || b == 0x36 {
            p.rex = 0;
        } else if b >= 0x40 && b <= 0x4F {
            p.rex = b;
        } else {
            p.len = i;
            return Ok(p);
        }
        i += 1;
    }
    Err(Error::TooLong)
}

/// The byte at position `i` of the instruction.
pub fn byte_at(code: &[u8], i: usize) -> Result<u8, Error> {
    if i >= MAX_LEN {
        return Err(Error::TooLong);
    }
    if i >= code.len() {
        return Err(Error::Truncated);
    }
    Ok(code[i])
}

/// The mandatory-prefix selector of a legacy encoding, in VEX `pp` terms:
/// the last of `F2`/`F3` wins over `66`.
fn legacy_pp(p: Prefixes) -> u8 {
    if p.rep == 0xF3 {
        2
    } else if p.rep == 0xF2 {
        3
    } else if p.opsize {
        1
    } else {
        0
    }
}

/// An instruction with its prefixes and opcode filled in and everything
/// after the opcode still empty. Register extensions come from REX.
fn start(p: Prefixes, encoding: Encoding, map: u8, opcode: u8, opcode_pos: usize) -> Insn {
    let rex = p.rex;
    Insn {
        len: 0,
        encoding,
        map,
        opcode,
        opcode_pos,
        pp: legacy_pp(p),
        lock: p.lock,
        rep: p.rep,
        seg: p.seg,
        ds: p.ds,
        opsize: p.opsize,
        addrsize: p.addrsize,
        rex,
        w: rex & 8 != 0,
        ext_r: (rex & 4) << 1,
        ext_x: (rex & 2) << 2,
        ext_b: (rex & 1) << 3,
        vex_l: 0,
        vvvv: 0,
        has_modrm: false,
        modrm: 0,
        modrm_pos: 0,
        has_sib: false,
        sib: 0,
        disp_size: 0,
        disp_pos: 0,
        disp: 0,
        imm_size: 0,
        imm_pos: 0,
        imm: 0,
    }
}

/// Decodes the instruction at `bytes[offset..]`.
///
/// Errors: `Truncated` if the input ends before the instruction does (or
/// `offset` is past the end), `TooLong` if the instruction would exceed 15
/// bytes, `Invalid` for an opcode that is undefined or invalid in 64-bit
/// mode (see the crate documentation for what is checked), `Unsupported`
/// for VEX/EVEX opcode maps this decoder does not know.
pub fn decode(bytes: &[u8], offset: usize) -> Result<Insn, Error> {
    if offset > bytes.len() {
        return Err(Error::Truncated);
    }
    let code = &bytes[offset..];
    let p = scan_prefixes(code)?;
    after_prefixes(code, p)
}

fn after_prefixes(code: &[u8], p: Prefixes) -> Result<Insn, Error> {
    let pos = p.len;
    let b = byte_at(code, pos)?;
    if b == 0x0F {
        return two_byte(code, p);
    }
    if b == 0xC4 || b == 0xC5 {
        return vex(code, p, b);
    }
    if b == 0x62 {
        return evex(code, p);
    }
    if b == 0xD5 {
        return rex2(code, p);
    }
    if b == 0x8F {
        let b1 = byte_at(code, pos + 1)?;
        if b1 & 0x1F >= 8 {
            return xop(code, p);
        }
    }
    let x = start(p, Encoding::Legacy, 0, b, pos);
    finish(code, x, ONE_BYTE[b as usize])
}

/// `0F xx`, `0F 38 xx`, `0F 3A xx` and 3DNow! `0F 0F /r ib`.
fn two_byte(code: &[u8], p: Prefixes) -> Result<Insn, Error> {
    // The caller has read the byte at `p.len`; checked again so that this
    // function is total on its own (`p.len + k` cannot overflow).
    if p.len >= MAX_LEN {
        return Err(Error::TooLong);
    }
    let pos = p.len + 1;
    let b = byte_at(code, pos)?;
    if b == 0x38 {
        let op = byte_at(code, pos + 1)?;
        return finish(code, start(p, Encoding::Legacy, 2, op, pos + 1), MAP_0F38[op as usize]);
    }
    if b == 0x3A {
        let op = byte_at(code, pos + 1)?;
        return finish(code, start(p, Encoding::Legacy, 3, op, pos + 1), MAP_0F3A[op as usize]);
    }
    if b == 0x0F {
        // 3DNow!: ModRM, then the opcode proper as a trailing byte, kept
        // here as the immediate.
        let x = finish(code, start(p, Encoding::Legacy, 1, b, pos), 3)?;
        if is_3dnow(x.imm as u8) {
            return Ok(x);
        }
        return Err(Error::Invalid);
    }
    finish(code, start(p, Encoding::Legacy, 1, b, pos), MAP_0F[b as usize])
}

/// The 3DNow! opcodes (the byte after ModRM and displacement).
pub fn is_3dnow(s: u8) -> bool {
    matches!(
        s,
        0x0C | 0x0D
            | 0x1C
            | 0x1D
            | 0x8A
            | 0x8E
            | 0x90
            | 0x94
            | 0x96
            | 0x97
            | 0x9A
            | 0x9E
            | 0xA0
            | 0xA4
            | 0xA6
            | 0xA7
            | 0xAA
            | 0xAE
            | 0xB0
            | 0xB4
            | 0xB6
            | 0xB7
            | 0xBB
            | 0xBF
    )
}

/// VEX, XOP and EVEX may not follow `66`, `F2`, `F3`, `F0` or REX.
fn vex_prefixes_ok(p: Prefixes) -> bool {
    p.rex == 0 && !p.lock && p.rep == 0 && !p.opsize
}

/// Table entry for VEX maps 1-3: every opcode takes ModRM except
/// `vzeroupper`/`vzeroall` (`0F 77`); map 3 always has an 8-bit immediate,
/// map 1 only for the shuffle/shift/compare/insert/extract opcodes.
fn vex_entry(map: u8, op: u8, evex: bool) -> u8 {
    if map == 3 {
        return 3;
    }
    if map == 1 {
        if op == 0x77 && !evex {
            return 0;
        }
        if (op >= 0x70 && op <= 0x73) || op == 0xC2 || op == 0xC4 || op == 0xC5 || op == 0xC6 {
            return 3;
        }
    }
    1
}

/// `C4` (three-byte) and `C5` (two-byte) VEX. Always VEX in 64-bit mode
/// (`LES`/`LDS` do not exist there).
fn vex(code: &[u8], p: Prefixes, b: u8) -> Result<Insn, Error> {
    // The caller has read the byte at `p.len`; checked again so that this
    // function is total on its own (`p.len + k` cannot overflow).
    if p.len >= MAX_LEN {
        return Err(Error::TooLong);
    }
    if !vex_prefixes_ok(p) {
        return Err(Error::Invalid);
    }
    let pos = p.len;
    let b1 = byte_at(code, pos + 1)?;
    if b == 0xC5 {
        let op = byte_at(code, pos + 2)?;
        let mut x = start(p, Encoding::Vex2, 1, op, pos + 2);
        x.ext_r = if b1 & 0x80 == 0 { 8 } else { 0 };
        x.vvvv = ((b1 >> 3) & 15) ^ 15;
        x.vex_l = (b1 >> 2) & 1;
        x.pp = b1 & 3;
        return finish(code, x, vex_entry(1, op, false));
    }
    let b2 = byte_at(code, pos + 2)?;
    let op = byte_at(code, pos + 3)?;
    let map = b1 & 0x1F;
    let mut x = start(p, Encoding::Vex3, map, op, pos + 3);
    x.ext_r = if b1 & 0x80 == 0 { 8 } else { 0 };
    x.ext_x = if b1 & 0x40 == 0 { 8 } else { 0 };
    x.ext_b = if b1 & 0x20 == 0 { 8 } else { 0 };
    x.w = b2 & 0x80 != 0;
    x.vvvv = ((b2 >> 3) & 15) ^ 15;
    x.vex_l = (b2 >> 2) & 1;
    x.pp = b2 & 3;
    if map >= 1 && map <= 3 {
        return finish(code, x, vex_entry(map, op, false));
    }
    if map == 7 {
        // USER_MSR: urdmsr/uwrmsr r64, imm32 (VEX.LZ.F2/F3.M7.W0 F8 /0 id).
        if op == 0xF8 {
            return finish(code, x, 15);
        }
        return Err(Error::Invalid);
    }
    if map >= 4 && map <= 6 {
        return Err(Error::Unsupported);
    }
    Err(Error::Invalid)
}

/// XOP (`8F` with `mmmmm` >= 8; AMD): map 8 has ModRM and an 8-bit
/// immediate, map 9 ModRM only, map 10 ModRM and a 32-bit immediate.
fn xop(code: &[u8], p: Prefixes) -> Result<Insn, Error> {
    // The caller has read the byte at `p.len`; checked again so that this
    // function is total on its own (`p.len + k` cannot overflow).
    if p.len >= MAX_LEN {
        return Err(Error::TooLong);
    }
    if !vex_prefixes_ok(p) {
        return Err(Error::Invalid);
    }
    let pos = p.len;
    let b1 = byte_at(code, pos + 1)?;
    let b2 = byte_at(code, pos + 2)?;
    let op = byte_at(code, pos + 3)?;
    let map = b1 & 0x1F;
    let mut x = start(p, Encoding::Xop, map, op, pos + 3);
    x.ext_r = if b1 & 0x80 == 0 { 8 } else { 0 };
    x.ext_x = if b1 & 0x40 == 0 { 8 } else { 0 };
    x.ext_b = if b1 & 0x20 == 0 { 8 } else { 0 };
    x.w = b2 & 0x80 != 0;
    x.vvvv = ((b2 >> 3) & 15) ^ 15;
    x.vex_l = (b2 >> 2) & 1;
    x.pp = b2 & 3;
    if map == 8 {
        return finish(code, x, 3);
    }
    if map == 9 {
        return finish(code, x, 1);
    }
    if map == 10 {
        return finish(code, x, 15);
    }
    Err(Error::Invalid)
}

/// Table entry for EVEX map 4 (APX promoted legacy instructions): ModRM
/// always; immediates as in the one-byte map for the opcodes that keep one
/// (`F6`/`F7` are adjusted by ModRM.reg in `adjust_imm`).
fn apx_entry(op: u8) -> u8 {
    if op == 0x69 || op == 0x81 {
        return 7;
    }
    if op == 0x6B || op == 0x80 || op == 0x83 || op == 0xC0 || op == 0xC1 || op == 0x24 || op == 0x2C {
        return 3;
    }
    1
}

/// EVEX (`62`; `BOUND` does not exist in 64-bit mode). Maps 1-3 as VEX,
/// maps 5 and 6 (AVX512-FP16) ModRM only, map 4 (APX) per `apx_entry`, map
/// 7 only `F8` (USER_MSR, imm32).
fn evex(code: &[u8], p: Prefixes) -> Result<Insn, Error> {
    // The caller has read the byte at `p.len`; checked again so that this
    // function is total on its own (`p.len + k` cannot overflow).
    if p.len >= MAX_LEN {
        return Err(Error::TooLong);
    }
    if !vex_prefixes_ok(p) {
        return Err(Error::Invalid);
    }
    let pos = p.len;
    let p0 = byte_at(code, pos + 1)?;
    let p1 = byte_at(code, pos + 2)?;
    let p2 = byte_at(code, pos + 3)?;
    let op = byte_at(code, pos + 4)?;
    let map = p0 & 7;
    let mut x = start(p, Encoding::Evex, map, op, pos + 4);
    let r3: u8 = if p0 & 0x80 == 0 { 8 } else { 0 };
    let r4: u8 = if p0 & 0x10 == 0 { 16 } else { 0 };
    let x3: u8 = if p0 & 0x40 == 0 { 8 } else { 0 };
    let x4: u8 = if p1 & 0x04 == 0 { 16 } else { 0 };
    let b3: u8 = if p0 & 0x20 == 0 { 8 } else { 0 };
    let b4: u8 = if p0 & 0x08 != 0 { 16 } else { 0 };
    let v4: u8 = if p2 & 0x08 == 0 { 16 } else { 0 };
    x.ext_r = r3 | r4;
    x.ext_x = x3 | x4;
    x.ext_b = b3 | b4;
    x.w = p1 & 0x80 != 0;
    x.vvvv = (((p1 >> 3) & 15) ^ 15) | v4;
    x.pp = p1 & 3;
    x.vex_l = (p2 >> 5) & 3;
    if map >= 1 && map <= 3 {
        return finish(code, x, vex_entry(map, op, true));
    }
    if map == 5 || map == 6 {
        return finish(code, x, 1);
    }
    if map == 4 {
        x.opsize = x.pp == 1;
        return finish(code, x, apx_entry(op));
    }
    if map == 7 {
        if op == 0xF8 {
            return finish(code, x, 15);
        }
        return Err(Error::Invalid);
    }
    Err(Error::Invalid)
}

/// REX2 (`D5`, APX; `AAD` does not exist in 64-bit mode). The payload
/// selects map 0 or map 1 directly, without escape bytes. Rows 4, 7, A, E
/// of map 0 and rows 3, 8 of map 1 are not allowed, except `A1` with W = 0,
/// which is `jmpabs imm64`.
fn rex2(code: &[u8], p: Prefixes) -> Result<Insn, Error> {
    // The caller has read the byte at `p.len`; checked again so that this
    // function is total on its own (`p.len + k` cannot overflow).
    if p.len >= MAX_LEN {
        return Err(Error::TooLong);
    }
    if p.rex != 0 {
        return Err(Error::Invalid);
    }
    let pos = p.len;
    let r = byte_at(code, pos + 1)?;
    let op = byte_at(code, pos + 2)?;
    let m0 = r & 0x80 != 0;
    let map: u8 = if m0 { 1 } else { 0 };
    let mut x = start(p, Encoding::Rex2, map, op, pos + 2);
    x.rex = 0;
    x.w = r & 0x08 != 0;
    x.ext_r = ((r & 0x04) << 1) | ((r & 0x40) >> 2);
    x.ext_x = ((r & 0x02) << 2) | ((r & 0x20) >> 1);
    x.ext_b = ((r & 0x01) << 3) | (r & 0x10);
    let row = op >> 4;
    if !m0 {
        if op == 0xA1 {
            if x.w || p.opsize || p.addrsize || p.rep != 0 || p.lock {
                return Err(Error::Invalid);
            }
            // Eight bytes, as `IMM_MOFFS` without `67`.
            return finish(code, x, 12);
        }
        if row == 4 || row == 7 || row == 0xA || row == 0xE {
            return Err(Error::Invalid);
        }
        return finish(code, x, ONE_BYTE[op as usize]);
    }
    if row == 3 || row == 8 {
        return Err(Error::Invalid);
    }
    finish(code, x, MAP_0F[op as usize])
}

/// Legacy-encoded (plain or REX2) instruction in the given map.
fn is_legacy(x: Insn, map: u8) -> bool {
    (x.encoding == Encoding::Legacy || x.encoding == Encoding::Rex2) && x.map == map
}

/// `mov` to and from control and debug registers (`0F 20`-`0F 23`) treat
/// ModRM as a register form whatever `mod` says: no SIB, no displacement.
pub fn mod_ignored(x: Insn) -> bool {
    is_legacy(x, 1) && x.opcode >= 0x20 && x.opcode <= 0x23
}

/// Checks the members of opcode groups (selected by ModRM.reg, sometimes
/// by `mod`) and other ModRM- and prefix-dependent validity in the legacy
/// maps. Only what is listed here is checked.
fn modrm_ok(x: Insn) -> bool {
    let reg = (x.modrm >> 3) & 7;
    let md = x.modrm >> 6;
    if is_legacy(x, 0) {
        return match x.opcode {
            // There are six segment registers.
            0x8C | 0x8E => reg < 6,
            0x8D => md != 3,
            0x8F => reg == 0,
            0xC6 | 0xC7 => reg == 0 || x.modrm == 0xF8,
            0xFE => reg < 2,
            0xFF => reg != 7 && !(md == 3 && (reg == 3 || reg == 5)),
            _ => true,
        };
    }
    if is_legacy(x, 1) {
        return match x.opcode {
            // lkgs (FRED) is F2 0F 00 /6.
            0x00 => reg < 6 || (reg == 6 && x.rep == 0xF2),
            0x71 | 0x72 => md == 3 && (reg == 2 || reg == 4 || reg == 6),
            0x73 => md == 3 && (reg == 2 || reg == 3 || reg == 6 || reg == 7),
            0x78 | 0x79 => x.rep != 0xF3,
            0xA6 | 0xA7 => md == 3,
            0xB2 | 0xB4 | 0xB5 => md != 3,
            0xB8 => x.rep == 0xF3,
            0xBA => reg >= 4,
            0xC7 => {
                if md == 3 {
                    reg >= 6
                } else {
                    reg != 0 && reg != 2
                }
            }
            _ => true,
        };
    }
    true
}

/// Immediate kinds that depend on ModRM.reg or on a mandatory prefix.
fn adjust_imm(x: Insn, kind: u8) -> u8 {
    let reg = (x.modrm >> 3) & 7;
    let promoted = is_legacy(x, 0) || (x.encoding == Encoding::Evex && x.map == 4);
    if promoted && x.opcode == 0xF6 {
        return if reg < 2 { IMM_B } else { IMM_NONE };
    }
    if promoted && x.opcode == 0xF7 {
        return if reg < 2 { IMM_Z } else { IMM_NONE };
    }
    // extrq/insertq (SSE4a): `66 0F 78 /0 ib ib`, `F2 0F 78 /r ib ib`,
    // register forms only; with a memory operand the disassemblers read the
    // bytes as `vmread` without immediate, and so does this decoder.
    if is_legacy(x, 1)
        && x.opcode == 0x78
        && x.modrm >> 6 == 3
        && (x.rep == 0xF2 || (x.rep == 0 && x.opsize))
    {
        return IMM_W;
    }
    kind
}

/// Size in bytes of an immediate of the given kind.
fn imm_bytes(x: Insn, kind: u8) -> usize {
    match kind {
        IMM_B => 1,
        IMM_W => 2,
        IMM_Z => {
            if x.w || !x.opsize {
                4
            } else {
                2
            }
        }
        IMM_V => {
            if x.w {
                8
            } else if x.opsize {
                2
            } else {
                4
            }
        }
        IMM_ENTER => 3,
        IMM_MOFFS => {
            if x.addrsize {
                4
            } else {
                8
            }
        }
        IMM_D => 4,
        _ => 0,
    }
}

/// The SIB byte (if any) and the displacement size implied by ModRM, which
/// is at position `pos - 1`. Returns the position after the SIB byte.
fn addressing(code: &[u8], x: Insn, pos: usize) -> Result<Insn, Error> {
    let mut y = x;
    let md = x.modrm >> 6;
    let rm = x.modrm & 7;
    if md == 3 || mod_ignored(x) {
        y.disp_pos = pos;
        return Ok(y);
    }
    let mut next = pos;
    if rm == 4 {
        let s = byte_at(code, pos)?;
        y.has_sib = true;
        y.sib = s;
        next = pos + 1;
        if md == 0 && s & 7 == 5 {
            y.disp_size = 4;
        }
    }
    if md == 0 && rm == 5 {
        y.disp_size = 4;
    }
    if md == 1 {
        y.disp_size = 1;
    }
    if md == 2 {
        y.disp_size = 4;
    }
    y.disp_pos = next;
    Ok(y)
}

/// Reads `n` (0, 1, 2, 3, 4 or 8) bytes little-endian at `pos`.
fn le(code: &[u8], pos: usize, n: usize) -> Result<u64, Error> {
    // Never reads past the first `MAX_LEN` bytes, whatever the arguments
    // (`finish` only asks for bytes inside the instruction).
    if pos > MAX_LEN || n > MAX_LEN - pos {
        return Err(Error::TooLong);
    }
    match n {
        1 => Ok(read::u8_at(code, pos)? as u64),
        2 => Ok(read::u16_le(code, pos)? as u64),
        3 => Ok(read::u24_le(code, pos)? as u64),
        4 => Ok(read::u32_le(code, pos)? as u64),
        8 => Ok(read::u64_le(code, pos)?),
        _ => Ok(0),
    }
}

/// Reads ModRM, SIB, displacement and immediate after the opcode of `insn`
/// as described by the table entry, and sets the length.
fn finish(code: &[u8], insn: Insn, entry: u8) -> Result<Insn, Error> {
    if entry & (E_INVALID | E_SPECIAL) != 0 {
        return Err(Error::Invalid);
    }
    // Callers pass an `insn` from `start` (opcode inside the first 15 bytes,
    // no displacement yet); checked and reset so that this function is total
    // on its own.
    if insn.opcode_pos >= MAX_LEN {
        return Err(Error::TooLong);
    }
    let mut kind = (entry >> 1) & 7;
    let mut x = insn;
    x.disp_size = 0;
    let mut pos = x.opcode_pos + 1;
    if entry & E_MODRM != 0 {
        let m = byte_at(code, pos)?;
        x.has_modrm = true;
        x.modrm = m;
        x.modrm_pos = pos;
        pos += 1;
        x = addressing(code, x, pos)?;
        if !modrm_ok(x) {
            return Err(Error::Invalid);
        }
        kind = adjust_imm(x, kind);
    } else {
        x.disp_pos = pos;
    }
    x.imm_pos = x.disp_pos + x.disp_size;
    x.imm_size = imm_bytes(x, kind);
    x.len = x.imm_pos + x.imm_size;
    if x.len > MAX_LEN {
        return Err(Error::TooLong);
    }
    if x.len > code.len() {
        return Err(Error::Truncated);
    }
    let d = le(code, x.disp_pos, x.disp_size)?;
    x.disp = if x.disp_size == 1 {
        (d as u8 as i8) as i64
    } else {
        (d as u32 as i32) as i64
    };
    x.imm = le(code, x.imm_pos, x.imm_size)?;
    Ok(x)
}
