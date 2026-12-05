//! From a decoded instruction (`ldb_x86::Insn`) to its mnemonic, operands,
//! prefix words and AVX-512 decorations (`Decoded`), the structured view
//! that `text` prints.

use ldb_x86::{Encoding, Insn};

use crate::lookup::*;
use crate::operand::*;
use crate::prefix::{prefix_words, Words, PW_EVEX, PW_REX2, PW_VEX};
use crate::regs::{RC_EIP, RC_GPR64, RC_GPR8, RC_K, RC_RIP, RC_XMM, RC_YMM, RC_ZMM};
use crate::tables::{form_at, LOC_H, LOC_VS, LOC_VSH};

/// Predicate aliases (the immediate becomes part of the mnemonic).
pub const ALIAS_NONE: u8 = 0;
/// `cmpps` and friends: `cmpltps`, `vcmpneq_oqps`.
pub const ALIAS_CMP: u8 = 1;
/// AVX-512 integer compares: `vpcmpltub`.
pub const ALIAS_VPCMP: u8 = 2;
/// `pclmulqdq`: `pclmullqhqdq`.
pub const ALIAS_PCLMUL: u8 = 3;
/// XOP integer compares: `vpcomltb`.
pub const ALIAS_VPCOM: u8 = 4;

/// Rounding decorations.
pub const RC_SAE: u8 = 1;
/// `{rn-sae}`; `{rd-sae}`, `{ru-sae}`, `{rz-sae}` follow.
pub const RC_RN: u8 = 2;

/// An instruction ready to print.
#[derive(Debug, Clone, Copy)]
pub struct Decoded {
    pub insn: Insn,
    /// The instruction's address (branch targets and RIP-relative
    /// addresses are computed from it).
    pub addr: u64,
    /// False if no table entry describes this encoding; it prints as
    /// `(bad)` and nothing below is meaningful.
    pub known: bool,
    /// Mnemonic id (`text::put_mnemonic` writes it).
    pub name: u16,
    /// Predicate alias (`ALIAS_*`) and its value (the immediate).
    pub alias: u8,
    pub pred: u8,
    /// Number of operands printed (0 to 4).
    pub nops: u8,
    pub ops: [Operand; 4],
    /// Prefix words printed before the mnemonic.
    pub words: Words,
    /// AVX-512 opmask register (0: no masking), zeroing-masking.
    pub mask: u8,
    pub zeroing: bool,
    /// Rounding control or `{sae}` (`RC_*`, 0 none), printed after the
    /// last register operand.
    pub rounding: u8,
    /// Print `{1toN}` after a broadcast memory operand narrower than 512
    /// bits (`bcst_count`), or after any broadcast operand
    /// (`bcst_always`).
    pub bcst_count: bool,
    pub bcst_always: bool,
}

fn space_of(x: Insn) -> u8 {
    match x.encoding {
        Encoding::Legacy | Encoding::Rex2 => {
            if x.map == 1 && x.opcode == 0x0F {
                SPACE_3DNOW
            } else {
                SPACE_LEGACY
            }
        }
        Encoding::Vex2 | Encoding::Vex3 => SPACE_VEX,
        Encoding::Evex => SPACE_EVEX,
        Encoding::Xop => SPACE_XOP,
    }
}

/// Effective operand size (1: 16, 2: 32, 3: 64 bits) when the mandatory
/// prefix `mand` was taken from the prefixes (66 then no longer sets the
/// operand size).
fn osz_of(x: Insn, mand: u8) -> u8 {
    if x.w {
        3
    } else if x.opsize && mand != 1 {
        1
    } else {
        2
    }
}

/// Operand size of operands that default to 64 bits.
fn osz64_of(x: Insn, mand: u8) -> u8 {
    if x.opsize && !x.w && mand != 1 {
        1
    } else {
        3
    }
}

fn is_evex(x: Insn) -> bool {
    x.encoding == Encoding::Evex
}

fn is_mem(x: Insn) -> bool {
    x.has_modrm && (x.modrm >> 6) != 3 && !ldb_x86::decode::mod_ignored(x)
}

fn sel_of(x: Insn, osz: u8, l: u8) -> Sel {
    Sel {
        w: x.w,
        l,
        mem: is_mem(x),
        reg: (x.modrm >> 3) & 7,
        rm: x.modrm & 7,
        osz,
        rexb: x.ext_b & 8 != 0,
        a32: x.addrsize,
    }
}

/// Legacy maps: the entry for the mandatory prefix in effect if there is
/// one, else the prefix-insensitive entry. Returns the entry and the
/// mandatory prefix it consumed.
fn lookup_legacy(x: Insn) -> (u64, u8) {
    if x.encoding == Encoding::Rex2 {
        let v = find(
            key(SPACE_REX2, x.map, PP_ANY, x.opcode),
            sel_of(x, osz_of(x, 0), 0),
        );
        if v != 0 {
            return (v, 0);
        }
    }
    if x.pp != 0 {
        let v = find(
            key(SPACE_LEGACY, x.map, x.pp, x.opcode),
            sel_of(x, osz_of(x, x.pp), 0),
        );
        if v != 0 {
            return (v, x.pp);
        }
    } else {
        let v = find(
            key(SPACE_LEGACY, x.map, 0, x.opcode),
            sel_of(x, osz_of(x, 0), 0),
        );
        if v != 0 {
            return (v, 0);
        }
    }
    if x.pp <= 1 {
        let v = find(
            key(SPACE_LEGACY, x.map, PP_NOREP, x.opcode),
            sel_of(x, osz_of(x, 0), 0),
        );
        if v != 0 {
            return (v, 0);
        }
    }
    let v = find(
        key(SPACE_LEGACY, x.map, PP_ANY, x.opcode),
        sel_of(x, osz_of(x, 0), 0),
    );
    (v, 0)
}

/// The EVEX P2 byte (z, L'L, b, V', aaa), just before the opcode.
fn evex_p2(code: &[u8], x: Insn) -> u8 {
    if x.encoding == Encoding::Evex && x.opcode_pos >= 1 && x.opcode_pos - 1 < code.len() {
        code[x.opcode_pos - 1]
    } else {
        0
    }
}

/// The vector length the entry is selected with: EVEX register forms with
/// `b` set use L'L as the rounding mode and are 512 bits wide.
fn sel_length(x: Insn, p2: u8) -> u8 {
    if x.encoding == Encoding::Evex && p2 & 0x10 != 0 && !is_mem(x) {
        2
    } else {
        x.vex_l
    }
}

/// The table entry for `x` and the mandatory prefix it consumed (legacy
/// maps only).
fn lookup(x: Insn, space: u8, p2: u8) -> (u64, u8) {
    let l = sel_length(x, p2);
    match space {
        SPACE_LEGACY => lookup_legacy(x),
        SPACE_3DNOW => (
            find(key(SPACE_3DNOW, 0, 0, x.imm as u8), sel_of(x, 2, 0)),
            0,
        ),
        SPACE_XOP => {
            let map = if x.map >= 8 { x.map - 8 } else { 7 };
            (
                find(
                    key(SPACE_XOP, map, x.pp, x.opcode),
                    sel_of(x, osz_of(x, 0), l),
                ),
                0,
            )
        }
        _ => (
            find(
                key(space, x.map, x.pp, x.opcode),
                sel_of(x, osz_of(x, 0), l),
            ),
            0,
        ),
    }
}

/// Bytes of a broadcast element (entry broadcast code 1, 2, 3).
fn bcst_bytes(code: u8) -> u8 {
    match code {
        1 => 4,
        2 => 8,
        3 => 2,
        _ => 0,
    }
}

fn ctx_of(x: Insn, addr: u64, v: u64, mand: u8, p2: u8) -> Ctx {
    let evex = x.encoding == Encoding::Evex;
    let b = evex && p2 & 0x10 != 0;
    let mem = is_mem(x);
    let vl = if b && !mem && rnd_of(v) != 0 {
        2
    } else {
        x.vex_l
    };
    Ctx {
        x,
        addr,
        osz: osz_of(x, mand),
        osz64: osz64_of(x, mand),
        vl,
        evex,
        bcst: b && mem && bcst_of(v) != 0,
        bsize: bcst_bytes(bcst_of(v)),
        has_rex: has_rex(x),
        t1s: t1s_bytes(t1s_of(v), x.w),
    }
}

/// The disp8 factor of a Tuple1 Scalar entry (expand, compress).
fn t1s_bytes(code: u8, w: bool) -> u8 {
    match code {
        1 => 1,
        2 => 2,
        3 => {
            if w {
                8
            } else {
                4
            }
        }
        _ => 0,
    }
}

/// What the entry's own conditions consumed (operand size, REX.W,
/// address size).
fn entry_used(v: u64, space: u8) -> u8 {
    let mut u: u8 = 0;
    if space == SPACE_LEGACY && wcond_of(v) != 0 {
        u |= U_W;
    }
    let o = osz_cond_of(v);
    if o == 1 {
        u |= U_OSZ;
    }
    if o == 3 {
        u |= U_W;
    }
    if addr_cond_of(v) != 0 {
        u |= U_ADDR;
    }
    u
}

fn count_ops(f: u64) -> u8 {
    let mut n: u8 = 0;
    if f & 0xFFFF != 0 {
        n = 1;
    }
    if (f >> 16) & 0xFFFF != 0 {
        n = 2;
    }
    if (f >> 32) & 0xFFFF != 0 {
        n = 3;
    }
    if (f >> 48) & 0xFFFF != 0 {
        n = 4;
    }
    n
}

/// True if the predicate alias applies to immediate `imm` in space
/// `space`.
fn alias_applies(alias: u8, imm: u8, space: u8) -> bool {
    match alias {
        ALIAS_CMP => {
            if space == SPACE_LEGACY {
                imm < 8
            } else {
                imm < 32
            }
        }
        // The GNU disassembler has no alias for vpcmp's predicates 3 and
        // 7 (always false/true).
        ALIAS_VPCMP => imm < 8 && imm != 3 && imm != 7,
        ALIAS_VPCOM => imm < 8,
        ALIAS_PCLMUL => imm & 0xEE == 0,
        _ => false,
    }
}

/// The rounding decoration for EVEX register forms with `b` set.
fn rounding_of(x: Insn, v: u64, p2: u8) -> u8 {
    if !is_evex(x) || p2 & 0x10 == 0 || is_mem(x) {
        return 0;
    }
    match rnd_of(v) {
        1 => RC_SAE,
        2 => RC_RN + ((p2 >> 5) & 3),
        _ => 0,
    }
}

fn bad_decoded(x: Insn, addr: u64) -> Decoded {
    Decoded {
        insn: x,
        addr,
        known: false,
        name: 0,
        alias: 0,
        pred: 0,
        nops: 0,
        ops: [empty(), empty(), empty(), empty()],
        words: crate::prefix::no_words(),
        mask: 0,
        zeroing: false,
        rounding: 0,
        bcst_count: false,
        bcst_always: false,
    }
}

/// The location of operand `i` (0-3) of form `f`.
fn loc_at(f: u64, i: u32) -> u16 {
    ((f >> (16 * (i & 3))) & 31) as u16
}

fn form_has(f: u64, loc: u16) -> bool {
    loc_at(f, 0) == loc || loc_at(f, 1) == loc || loc_at(f, 2) == loc || loc_at(f, 3) == loc
}

/// VEX, EVEX and XOP encode an unused vvvv (and EVEX.V') as all ones
/// (0 here, after inversion); anything else is #UD. A vector-SIB index
/// takes bit 4 from EVEX.V'.
fn vvvv_ok(x: Insn, f: u64) -> bool {
    if x.encoding == Encoding::Legacy || x.encoding == Encoding::Rex2 {
        return true;
    }
    if form_has(f, LOC_H) {
        return true;
    }
    if form_has(f, LOC_VS) || form_has(f, LOC_VSH) {
        return x.vvvv & 15 == 0;
    }
    x.vvvv == 0
}

/// EVEX masking rules: gathers and scatters need a mask register other
/// than k0; zeroing-masking needs a register destination that is not a
/// mask register.
fn evex_masking_ok(x: Insn, v: u64, p2: u8, f: u64, first: Operand) -> bool {
    if !is_evex(x) {
        return true;
    }
    // No masking into EFLAGS (alias field 6) or into a general register.
    if p2 & 0x87 != 0
        && (alias_of(v) == 6
            || (first.kind == OK_REG && first.cls >= RC_GPR8 && first.cls <= RC_GPR64))
    {
        return false;
    }
    if (form_has(f, LOC_VS) || form_has(f, LOC_VSH)) && p2 & 7 == 0 {
        return false;
    }
    if p2 & 0x80 != 0 && (first.kind == OK_MEM || first.cls == RC_K || p2 & 7 == 0) {
        return false;
    }
    true
}

/// A gather's destination, index and (VEX) mask registers must differ.
fn gather_regs_ok(x: Insn, f: u64, first: Operand, vsib: Operand) -> bool {
    if !(form_has(f, LOC_VS) || form_has(f, LOC_VSH)) || first.kind != OK_REG {
        return true;
    }
    if first.num == vsib.index {
        return false;
    }
    if x.encoding == Encoding::Evex {
        return true;
    }
    x.vvvv != first.num && x.vvvv != vsib.index
}

fn any_bad(a: Operand, b: Operand, c: Operand, d: Operand) -> bool {
    a.kind == OK_BAD || b.kind == OK_BAD || c.kind == OK_BAD || d.kind == OK_BAD
}

fn rip_relative(o: Operand) -> bool {
    o.kind == OK_MEM && (o.base_cls == RC_RIP || o.base_cls == RC_EIP)
}

/// The complex FP16 multiplies (alias field 5) need a destination that
/// differs from both sources.
fn distinct_ok(v: u64, d: Operand, a: Operand, b: Operand) -> bool {
    if alias_of(v) != 5 {
        return true;
    }
    let same_a = a.kind == OK_REG && a.num == d.num;
    let same_b = b.kind == OK_REG && b.num == d.num;
    !(same_a || same_b)
}

/// MPX's bndldx, bndstx and bndmk take no RIP-relative address.
fn rip_ok(v: u64, a: Operand, b: Operand) -> bool {
    !has_flag(v, F_NO_RIP) || !(rip_relative(a) || rip_relative(b))
}

/// EVEX encodings the table does not allow: `b` with a memory operand of
/// an instruction without broadcast, or with a register operand of an
/// instruction without rounding control; vector length 3.
fn evex_invalid(x: Insn, v: u64, p2: u8) -> bool {
    if !is_evex(x) {
        return false;
    }
    // The APX bits (B4 in P0 bit 3, X4 as P1 bit 2 clear) are reserved
    // in the vector maps.
    if x.map != 4 && (x.ext_b & 16 != 0 || x.ext_x & 16 != 0) {
        return true;
    }
    if p2 & 0x10 != 0 && !is_mem(x) {
        return rnd_of(v) == 0;
    }
    if p2 & 0x10 != 0 && bcst_of(v) == 0 {
        return true;
    }
    x.vex_l == 3
}

/// Analyses instruction `x`, decoded by `ldb_x86::decode` from `code`
/// (the bytes starting at the instruction), at address `addr`.
pub fn analyze(code: &[u8], x: Insn, addr: u64) -> Decoded {
    let space = space_of(x);
    let p2 = evex_p2(code, x);
    let (v, mand) = lookup(x, space, p2);
    if v == 0 || evex_invalid(x, v, p2) {
        return bad_decoded(x, addr);
    }
    let c = ctx_of(x, addr, v, mand, p2);
    let f = form_at(form_of(v) as usize);
    if !vvvv_ok(x, f) {
        return bad_decoded(x, addr);
    }
    let (o0, u0) = operand(c, (f & 0xFFFF) as u16);
    let (o1, u1) = operand(c, ((f >> 16) & 0xFFFF) as u16);
    let (o2, u2) = operand(c, ((f >> 32) & 0xFFFF) as u16);
    let (o3, u3) = operand(c, ((f >> 48) & 0xFFFF) as u16);
    if any_bad(o0, o1, o2, o3)
        || !evex_masking_ok(x, v, p2, f, o0)
        || !gather_regs_ok(x, f, o0, o1)
        || !rip_ok(v, o0, o1)
        || !distinct_ok(v, o0, o1, o2)
    {
        return bad_decoded(x, addr);
    }
    let used = u0 | u1 | u2 | u3 | entry_used(v, space);
    let d = finish(code, x, addr, v, mand, p2, [o0, o1, o2, o3], used, space);
    if evex_pseudo(d, v, p2) {
        return with_word(d, PW_EVEX);
    }
    if has_flag(v, F_VEX) {
        return with_word(d, PW_VEX);
    }
    if x.encoding == Encoding::Rex2 && !any_high_gpr(d) && !rex2_only(x) {
        let mut e = with_word(d, PW_REX2);
        e.words.rex2 = rex2_payload(code, x);
        return e;
    }
    d
}

/// True if `x` matched a REX2-only entry (pushp, popp, jmpabs): REX2 is
/// then needed whatever the registers.
fn rex2_only(x: Insn) -> bool {
    find(
        key(SPACE_REX2, x.map, PP_ANY, x.opcode),
        sel_of(x, osz_of(x, 0), 0),
    ) != 0
}

/// The REX2 payload byte (after `D5`).
fn rex2_payload(code: &[u8], x: Insn) -> u8 {
    if x.opcode_pos >= 1 && x.opcode_pos - 1 < code.len() {
        code[x.opcode_pos - 1]
    } else {
        0
    }
}

/// A general register r16-r31 as an operand, base or index.
fn high_gpr(o: Operand) -> bool {
    if o.kind == OK_REG {
        return o.num >= 16 && o.cls >= RC_GPR8 && o.cls <= RC_GPR64;
    }
    o.kind == OK_MEM && (o.base >= 16 || o.index >= 16)
}

fn any_high_gpr(d: Decoded) -> bool {
    high_gpr(d.ops[0]) || high_gpr(d.ops[1]) || high_gpr(d.ops[2]) || high_gpr(d.ops[3])
}

/// A vector register or index above 15 (needs EVEX).
fn high_reg(o: Operand) -> bool {
    if o.kind == OK_REG {
        return o.num >= 16 && (o.cls == RC_XMM || o.cls == RC_YMM || o.cls == RC_ZMM);
    }
    o.kind == OK_MEM && o.index >= 16 && (o.index_cls == RC_XMM || o.index_cls == RC_YMM)
}

/// True if `d` is an EVEX encoding of an instruction that VEX encodes the
/// same way (no masking, broadcast, rounding, 512-bit length or registers
/// above 15, and a VEX entry with the same mnemonic): the GNU
/// disassembler marks it `{evex}`.
fn evex_pseudo(d: Decoded, v: u64, p2: u8) -> bool {
    let x = d.insn;
    if !is_evex(x) || p2 & 0x97 != 0 || x.vex_l > 1 || x.map > 3 {
        return false;
    }
    if high_reg(d.ops[0]) || high_reg(d.ops[1]) || high_reg(d.ops[2]) || high_reg(d.ops[3]) {
        return false;
    }
    let vv = find(
        key(SPACE_VEX, x.map, x.pp, x.opcode),
        sel_of(x, osz_of(x, 0), x.vex_l),
    );
    vv != 0
        && name_of(vv) == name_of(v)
        && form_of(vv) == form_of(v)
        && !has_flag(vv, F_VEX)
        && !has_flag(v, F_NO_EVEX)
}

fn with_word(d: Decoded, w: u8) -> Decoded {
    let mut e = d;
    if (e.words.n as usize) < 16 {
        e.words.w[e.words.n as usize] = w;
        e.words.n += 1;
    }
    e
}

#[allow(clippy::too_many_arguments)]
fn finish(
    code: &[u8],
    x: Insn,
    addr: u64,
    v: u64,
    mand: u8,
    p2: u8,
    ops: [Operand; 4],
    used: u8,
    space: u8,
) -> Decoded {
    let f = form_at(form_of(v) as usize);
    let n = count_ops(f);
    let alias = alias_of(v);
    let imm = x.imm as u8;
    let aliased = alias != ALIAS_NONE && alias_applies(alias, imm, space);
    let evex = x.encoding == Encoding::Evex;
    Decoded {
        insn: x,
        addr,
        known: true,
        name: name_of(v),
        alias: if aliased { alias } else { ALIAS_NONE },
        pred: imm,
        nops: if aliased && n > 0 { n - 1 } else { n },
        ops,
        words: prefix_words(code, x, v, mand, used),
        mask: if evex { p2 & 7 } else { 0 },
        zeroing: evex && p2 & 0x80 != 0,
        rounding: rounding_of(x, v, p2),
        bcst_count: has_flag(v, F_BCST_COUNT),
        bcst_always: has_flag(v, F_BCST_ALWAYS),
    }
}
