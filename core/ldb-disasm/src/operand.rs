//! Operand decoding: from an operand code of a table entry (location and
//! size, see `tables::LOC_*` and `tables::SZ_*`) and the decoded
//! instruction to a structured `Operand`.
//!
//! Each decoder also reports which prefixes and REX bits the operand
//! consumed (`U_*`), which decides the prefix words printed in front of
//! the mnemonic (a prefix nothing consumed is printed, as the GNU
//! disassembler does).

use ldb_x86::{Encoding, Insn};

use crate::regs::*;
use crate::tables::*;

/// Operand kinds.
pub const OK_NONE: u8 = 0;
/// A register: `cls`, `num`.
pub const OK_REG: u8 = 1;
/// A memory operand.
pub const OK_MEM: u8 = 2;
/// An immediate: `value`, already sign-extended and cut to the operand
/// width as printed.
pub const OK_IMM: u8 = 3;
/// A branch target (absolute address in `value`).
pub const OK_TARGET: u8 = 4;
/// The constant 1 of the shift-by-one forms.
pub const OK_ONE: u8 = 5;
/// The encoding does not fit the operand (for example a register form
/// where only memory is allowed): the instruction prints as `(bad)`.
pub const OK_BAD: u8 = 6;

/// Memory size keywords.
pub const MS_NONE: u8 = 0;
pub const MS_BYTE: u8 = 1;
pub const MS_WORD: u8 = 2;
pub const MS_DWORD: u8 = 3;
pub const MS_FWORD: u8 = 4;
pub const MS_QWORD: u8 = 5;
pub const MS_TBYTE: u8 = 6;
pub const MS_OWORD: u8 = 7;
pub const MS_XMM: u8 = 8;
pub const MS_YMM: u8 = 9;
pub const MS_ZMM: u8 = 10;

/// What an operand consumed.
pub const U_OSZ: u8 = 1;
pub const U_W: u8 = 2;
pub const U_R: u8 = 4;
pub const U_X: u8 = 8;
pub const U_B: u8 = 16;
/// A REX prefix was needed to name the register (spl, bpl, sil, dil).
pub const U_REX: u8 = 32;
pub const U_ADDR: u8 = 64;
pub const U_SEG: u8 = 128;

/// One operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operand {
    pub kind: u8,
    /// Register class and number (`OK_REG`).
    pub cls: u8,
    pub num: u8,
    /// Memory: size keyword (`MS_*`).
    pub msize: u8,
    /// Memory: segment register number + 1 written before the address
    /// (`fs:`, `gs:`), or 0.
    pub seg: u8,
    /// Memory: base register (class `RC_NONE` if none; `RC_RIP` for
    /// RIP-relative operands).
    pub base_cls: u8,
    pub base: u8,
    /// Memory: index register (class `RC_NONE` if none) and scale.
    pub index_cls: u8,
    pub index: u8,
    pub scale: u8,
    /// Memory: the displacement as the processor uses it (EVEX disp8*N
    /// applied).
    pub disp: i64,
    /// Memory: the displacement is printed (also when 0).
    pub show_disp: bool,
    /// Immediate value, branch target, or the absolute address of a
    /// RIP-relative or absolute memory operand.
    pub value: u64,
    /// Memory: broadcast of `bcst` elements of size `msize` (EVEX), or 0.
    pub bcst: u8,
}

/// Everything operand decoding needs besides the operand code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ctx {
    pub x: Insn,
    /// The instruction's address.
    pub addr: u64,
    /// Effective operand size: 1 (16), 2 (32), 3 (64).
    pub osz: u8,
    /// Operand size of default-64 operands: 1 (16) or 3 (64).
    pub osz64: u8,
    /// Vector length: 0 (128), 1 (256), 2 (512).
    pub vl: u8,
    pub evex: bool,
    /// EVEX.b with a memory operand: broadcast of elements of `bsize`
    /// bytes.
    pub bcst: bool,
    pub bsize: u8,
    /// A REX or REX2 prefix is present (byte registers 4-7 are spl..dil).
    pub has_rex: bool,
    /// EVEX compressed-displacement factor by element (Tuple1 Scalar), 0
    /// if the operand size is the factor.
    pub t1s: u8,
}

pub fn empty() -> Operand {
    Operand {
        kind: OK_NONE,
        cls: RC_NONE,
        num: 0,
        msize: MS_NONE,
        seg: 0,
        base_cls: RC_NONE,
        base: 0,
        index_cls: RC_NONE,
        index: 0,
        scale: 1,
        disp: 0,
        show_disp: false,
        value: 0,
        bcst: 0,
    }
}

fn bad() -> Operand {
    let mut o = empty();
    o.kind = OK_BAD;
    o
}

fn reg(cls: u8, num: u8) -> Operand {
    let mut o = empty();
    o.kind = OK_REG;
    o.cls = cls;
    o.num = num;
    o
}

fn imm(v: u64) -> Operand {
    let mut o = empty();
    o.kind = OK_IMM;
    o.value = v;
    o
}

/// Operand size in bytes of a general-register size code, and what it
/// consumed.
fn gpr_bytes(c: Ctx, size: u16) -> (u8, u8) {
    match size {
        SZ_B => (1, 0),
        SZ_W => (2, 0),
        SZ_D | SZ_DW | SZ_DB => (4, 0),
        SZ_Q | SZ_DQ64 => (8, 0),
        SZ_V | SZ_VW | SZ_BS => osz_bytes(c.osz),
        SZ_Z => {
            if c.osz == 1 {
                (2, U_OSZ)
            } else {
                (4, 0)
            }
        }
        SZ_V64 | SZ_BS64 | SZ_Z64 => {
            // REX.W does not make these 64 bits wide (they already are).
            if c.osz64 == 1 {
                (2, U_OSZ)
            } else {
                (8, 0)
            }
        }
        SZ_ASZ => {
            if c.x.addrsize {
                (4, U_ADDR)
            } else {
                (8, 0)
            }
        }
        SZ_Y => {
            if c.x.w {
                (8, U_W)
            } else {
                (4, 0)
            }
        }
        SZ_GD => (4, 0),
        _ => (4, 0),
    }
}

fn osz_bytes(osz: u8) -> (u8, u8) {
    match osz {
        1 => (2, U_OSZ),
        3 => (8, U_W),
        _ => (4, 0),
    }
}

fn ms_of_bytes(n: u8) -> u8 {
    match n {
        1 => MS_BYTE,
        2 => MS_WORD,
        4 => MS_DWORD,
        8 => MS_QWORD,
        16 => MS_XMM,
        32 => MS_YMM,
        64 => MS_ZMM,
        _ => MS_NONE,
    }
}

/// Bytes of a memory size keyword (the EVEX disp8 scale).
pub fn bytes_of_ms(ms: u8) -> u8 {
    match ms {
        MS_BYTE => 1,
        MS_WORD => 2,
        MS_DWORD => 4,
        MS_QWORD => 8,
        MS_XMM => 16,
        MS_YMM => 32,
        MS_ZMM => 64,
        _ => 1,
    }
}

/// The size keyword of a half (`k` = 3), quarter (2) or eighth (1) of a
/// vector of length `vl`.
fn fraction_ms(vl: u8, k: u8) -> u8 {
    let v = if vl > 2 { 2 } else { vl };
    match v + k {
        1 => MS_WORD,
        2 => MS_DWORD,
        3 => MS_QWORD,
        4 => MS_XMM,
        _ => MS_YMM,
    }
}

fn vec_ms(vl: u8) -> u8 {
    match vl {
        0 => MS_XMM,
        1 => MS_YMM,
        _ => MS_ZMM,
    }
}

/// Memory size keyword of an operand size code, and what it consumed.
fn mem_size(c: Ctx, size: u16) -> (u8, u8) {
    match size {
        SZ_NONE | SZ_BND => (MS_NONE, 0),
        SZ_B | SZ_DB | SZ_SB | SZ_KB => (MS_BYTE, 0),
        SZ_W | SZ_VW | SZ_DW | SZ_SH | SZ_KW => (MS_WORD, 0),
        SZ_D | SZ_SS | SZ_MMD | SZ_GD | SZ_KD => (MS_DWORD, 0),
        SZ_Q | SZ_SD | SZ_MM | SZ_MMQ | SZ_KQ => (MS_QWORD, 0),
        SZ_T => (MS_TBYTE, 0),
        SZ_O => (MS_OWORD, 0),
        SZ_F => (MS_FWORD, 0),
        SZ_FP => {
            if c.x.opsize {
                (MS_DWORD, U_OSZ)
            } else {
                (MS_FWORD, 0)
            }
        }
        SZ_X | SZ_XS => (vec_ms(c.vl), 0),
        SZ_XD => {
            if c.vl == 0 {
                (MS_QWORD, 0)
            } else {
                (vec_ms(c.vl), 0)
            }
        }
        SZ_DQ | SZ_DQ64 => (MS_XMM, 0),
        SZ_QQ | SZ_YY => (MS_YMM, 0),
        SZ_XZ => (MS_ZMM, 0),
        SZ_XH => (fraction_ms(c.vl, 3), 0),
        SZ_XQ => (fraction_ms(c.vl, 2), 0),
        SZ_XO => (fraction_ms(c.vl, 1), 0),
        _ => {
            let (n, u) = gpr_bytes(c, size);
            (ms_of_bytes(n), u)
        }
    }
}

/// A general register operand of `bytes` bytes, number `n`.
fn gpr(c: Ctx, bytes: u8, n: u8) -> (Operand, u8) {
    if bytes == 1 {
        if !c.has_rex && n >= 4 && n < 8 {
            return (reg(RC_GPR8H, n - 4), 0);
        }
        if n >= 4 && n < 8 {
            return (reg(RC_GPR8, n), U_REX);
        }
        return (reg(RC_GPR8, n), 0);
    }
    (reg(gpr_class(bytes), n), 0)
}

/// The register class of a non-general register size code (`RC_NONE` for
/// general-register sizes).
fn special_class(c: Ctx, size: u16) -> u8 {
    match size {
        SZ_SREG => RC_SEG,
        SZ_CR => RC_CR,
        SZ_DR => RC_DR,
        SZ_ST => RC_ST,
        SZ_MM | SZ_MMD | SZ_MMQ => RC_MM,
        SZ_X | SZ_XD => vec_class(c.vl),
        SZ_DQ | SZ_SS | SZ_SD | SZ_SH | SZ_SB | SZ_XQ | SZ_XO => RC_XMM,
        SZ_QQ | SZ_YY => RC_YMM,
        SZ_XZ => RC_ZMM,
        SZ_XH | SZ_YX => {
            if c.vl == 2 {
                RC_YMM
            } else {
                RC_XMM
            }
        }
        SZ_XS => {
            if c.vl == 2 {
                RC_ZMM
            } else {
                RC_YMM
            }
        }
        SZ_K | SZ_KB | SZ_KW | SZ_KD | SZ_KQ => RC_K,
        SZ_BND => RC_BND,
        _ => RC_NONE,
    }
}

/// True for register classes numbered without REX/VEX extensions.
fn narrow_class(cls: u8) -> bool {
    cls == RC_SEG || cls == RC_ST || cls == RC_MM || cls == RC_K
}

fn is_vector(cls: u8) -> bool {
    cls == RC_XMM || cls == RC_YMM || cls == RC_ZMM
}

/// A register operand of size code `size` with number `n` (extensions
/// included; narrow classes use the low 3 bits only).
fn register(c: Ctx, size: u16, n: u8) -> (Operand, u8) {
    let cls = special_class(c, size);
    if cls == RC_NONE {
        let (bytes, u) = gpr_bytes(c, size);
        let (o, u2) = gpr(c, bytes, n);
        return (o, u | u2);
    }
    if cls == RC_K {
        // k0-k7 only: a mask register number with an extension bit set
        // does not exist.
        if n > 7 {
            return (bad(), 0);
        }
        return (reg(cls, n), 0);
    }
    if cls == RC_BND && n > 3 {
        return (bad(), 0);
    }
    if narrow_class(cls) {
        return (reg(cls, n & 7), 0);
    }
    (reg(cls, n), 0)
}

/// ModRM.reg with its extensions, for a register of class `cls`.
fn reg_field(c: Ctx, cls: u8) -> u8 {
    let r = (c.x.modrm >> 3) & 7;
    if is_vector(cls) && !c.evex {
        // REX2's R4 does not reach xmm16-31.
        return r | (c.x.ext_r & 15);
    }
    if is_vector(cls)
        || cls == RC_NONE
        || cls == RC_CR
        || cls == RC_DR
        || cls == RC_K
        || cls == RC_BND
    {
        r | c.x.ext_r
    } else {
        r
    }
}

/// ModRM.rm with its extensions, for a register of class `cls`. Vector
/// registers take bit 4 from EVEX.X.
fn rm_field(c: Ctx, cls: u8) -> u8 {
    let r = c.x.modrm & 7;
    if is_vector(cls) {
        if c.evex {
            return r | (c.x.ext_b & 8) | ((c.x.ext_x & 8) << 1);
        }
        return r | (c.x.ext_b & 8);
    }
    if cls == RC_NONE {
        r | c.x.ext_b
    } else if cls == RC_K || cls == RC_BND {
        r | (c.x.ext_b & 8)
    } else {
        r
    }
}

fn op_g(c: Ctx, size: u16) -> (Operand, u8) {
    let cls = special_class(c, size);
    let n = reg_field(c, cls);
    let (o, u) = register(c, size, n);
    if narrow_class(cls) {
        (o, u)
    } else {
        (o, u | U_R)
    }
}

fn op_rm_reg(c: Ctx, size: u16) -> (Operand, u8) {
    let cls = special_class(c, size);
    let n = rm_field(c, cls);
    let (o, u) = register(c, size, n);
    if narrow_class(cls) {
        (o, u)
    } else {
        (o, u | U_B)
    }
}

fn op_vvvv(c: Ctx, size: u16) -> (Operand, u8) {
    let cls = special_class(c, size);
    if cls == RC_NONE {
        return register(c, size, c.x.vvvv & 15);
    }
    register(c, size, c.x.vvvv)
}

/// Memory operand forms (`mod` != 3).
fn is_mem(x: Insn) -> bool {
    x.has_modrm && (x.modrm >> 6) != 3 && !ldb_x86::decode::mod_ignored(x)
}

fn scale_of(ss: u8) -> u8 {
    match ss {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => 8,
    }
}

fn seg_of(x: Insn) -> u8 {
    if x.seg == 0x64 {
        5
    } else if x.seg == 0x65 {
        6
    } else {
        0
    }
}

/// The displacement as the processor uses it: an EVEX 8-bit displacement
/// is scaled by the operand's size, or by the element size when
/// broadcasting (compressed displacement, disp8*N).
fn effective_disp(c: Ctx, ms: u8) -> i64 {
    if !c.evex || c.x.disp_size != 1 {
        return c.x.disp;
    }
    let d8 = (c.x.disp as i8) as i64;
    if c.t1s != 0 {
        return d8 * ((c.t1s & 15) as i64);
    }
    if c.bcst {
        return d8 * ((c.bsize & 15) as i64);
    }
    d8 * (bytes_of_ms(ms) as i64)
}

/// The SIB part of a memory operand: base, index, scale.
fn sib_parts(c: Ctx, o: Operand, vsib: u8) -> Operand {
    let x = c.x;
    let mut m = o;
    let ss = x.sib >> 6;
    let idx = (x.sib >> 3) & 7;
    let b = x.sib & 7;
    let md = x.modrm >> 6;
    let addr_cls = if x.addrsize { RC_GPR32 } else { RC_GPR64 };
    m.scale = scale_of(ss);
    let no_base = b == 5 && md == 0;
    if !no_base {
        m.base_cls = addr_cls;
        m.base = b | x.ext_b;
    }
    if vsib != 0 {
        m.index_cls = vsib;
        m.index = idx | (x.ext_x & 8) | (x.vvvv & 16);
        return m;
    }
    if idx != 4 || x.ext_x != 0 {
        m.index_cls = addr_cls;
        m.index = idx | x.ext_x;
        return m;
    }
    // No index. The GNU disassembler names the empty index riz/eiz when
    // the SIB byte was not needed to encode the base alone.
    if ss != 0 || (!no_base && b != 4) {
        m.index_cls = if x.addrsize { RC_EIZ } else { RC_RIZ };
    }
    m
}

/// The ModRM memory operand with size keyword `ms` (`vsib`: the class of
/// a vector index register, or `RC_NONE`).
fn memory(c: Ctx, ms: u8, vsib: u8) -> (Operand, u8) {
    let x = c.x;
    let mut m = empty();
    m.kind = OK_MEM;
    m.msize = ms;
    if c.bcst && vsib == RC_NONE {
        let e = c.bsize & 15;
        m.msize = ms_of_bytes(e);
        m.bcst = if e == 0 { 0 } else { bytes_of_ms(ms) / e };
    }
    m.seg = seg_of(x);
    m.disp = effective_disp(c, ms);
    let md = x.modrm >> 6;
    let rm = x.modrm & 7;
    let mut used = U_B;
    if x.addrsize {
        used |= U_ADDR;
    }
    if m.seg != 0 {
        used |= U_SEG;
    }
    if md == 1 || md == 2 {
        m.show_disp = true;
    }
    if x.has_sib {
        m = sib_parts(c, m, vsib);
        used |= U_X;
        if m.base_cls == RC_NONE {
            m.show_disp = true;
        }
        if m.base_cls == RC_NONE && m.index_cls == RC_NONE && x.addrsize {
            m.index_cls = RC_EIZ;
            m.disp = x.disp & 0xFFFF_FFFF;
        }
    } else if md == 0 && rm == 5 {
        m.base_cls = if x.addrsize { RC_EIP } else { RC_RIP };
        m.show_disp = true;
        let next = c.addr.wrapping_add(x.len as u64);
        let t = next.wrapping_add(m.disp as u64);
        m.value = if x.addrsize { t & 0xFFFF_FFFF } else { t };
    } else {
        m.base_cls = if x.addrsize { RC_GPR32 } else { RC_GPR64 };
        m.base = rm | x.ext_b;
    }
    if m.base_cls == RC_NONE && m.index_cls == RC_NONE {
        m.value = m.disp as u64;
    }
    (m, used)
}

/// ModRM.rm as register or memory.
fn op_e(c: Ctx, size: u16) -> (Operand, u8) {
    if is_mem(c.x) {
        let (ms, u) = mem_size(c, size);
        let (m, u2) = memory(c, ms, RC_NONE);
        return (m, u | u2);
    }
    op_rm_reg(c, size)
}

fn op_m(c: Ctx, size: u16) -> (Operand, u8) {
    if !is_mem(c.x) {
        return (bad(), 0);
    }
    op_e(c, size)
}

fn op_r(c: Ctx, size: u16) -> (Operand, u8) {
    if is_mem(c.x) {
        return (bad(), 0);
    }
    op_rm_reg(c, size)
}

/// Vector-SIB memory; `half`: the index register is half as wide as the
/// vector length.
fn op_vsib(c: Ctx, size: u16, half: bool) -> (Operand, u8) {
    if !is_mem(c.x) || !c.x.has_sib {
        return (bad(), 0);
    }
    let vl = if half && c.vl > 0 { c.vl - 1 } else { c.vl };
    let (ms, u) = mem_size(c, size);
    let (m, u2) = memory(c, ms, vec_class(vl));
    (m, u | u2)
}

/// Sign-extends the low `bytes` bytes of `v` to 64 bits.
pub fn sign_extend(v: u64, bytes: u8) -> u64 {
    match bytes {
        1 => (v as u8 as i8) as i64 as u64,
        2 => (v as u16 as i16) as i64 as u64,
        4 => (v as u32 as i32) as i64 as u64,
        _ => v,
    }
}

/// Cuts `v` to `bytes` bytes.
pub fn truncate(v: u64, bytes: u8) -> u64 {
    match bytes {
        1 => v & 0xFF,
        2 => v & 0xFFFF,
        4 => v & 0xFFFF_FFFF,
        _ => v,
    }
}

fn op_imm(c: Ctx, size: u16) -> (Operand, u8) {
    let x = c.x;
    match size {
        SZ_B => (imm(x.imm & 0xFF), 0),
        SZ_W => (imm(x.imm & 0xFFFF), 0),
        SZ_D => (imm(x.imm & 0xFFFF_FFFF), 0),
        SZ_BS | SZ_BS64 => {
            let (n, u) = gpr_bytes(c, size);
            (imm(truncate(sign_extend(x.imm, 1), n)), u)
        }
        SZ_Z | SZ_V => {
            let (n, u) = osz_bytes(c.osz);
            (imm(truncate(sign_extend(x.imm, x.imm_size as u8), n)), u)
        }
        SZ_Z64 => {
            let (n, u) = gpr_bytes(c, SZ_Z64);
            (imm(truncate(sign_extend(x.imm, x.imm_size as u8), n)), u)
        }
        _ => (imm(x.imm), 0),
    }
}

/// The second immediate byte: `enter`'s nesting level (bits 16-23 of the
/// immediate), the second byte of `extrq`/`insertq`.
fn op_imm2(c: Ctx) -> Operand {
    if c.x.imm_size == 3 {
        imm((c.x.imm >> 16) & 0xFF)
    } else {
        imm((c.x.imm >> 8) & 0xFF)
    }
}

fn op_target(c: Ctx) -> (Operand, u8) {
    let mut o = empty();
    o.kind = OK_TARGET;
    o.value = ldb_x86::flow::relative_target(c.x, c.addr);
    let u = if c.x.opsize && !c.x.w { U_OSZ } else { 0 };
    (o, u)
}

/// `mov` with an absolute offset (A0-A3): no size keyword.
fn op_moffs(c: Ctx) -> (Operand, u8) {
    let mut m = empty();
    m.kind = OK_MEM;
    m.seg = seg_of(c.x);
    m.value = c.x.imm;
    m.disp = c.x.imm as i64;
    // The GNU disassembler prints a 67 prefix here although it shortens
    // the offset: it is not consumed.
    let u = if m.seg != 0 { U_SEG } else { 0 };
    (m, u)
}

fn op_acc(c: Ctx, size: u16) -> (Operand, u8) {
    let (n, u) = gpr_bytes(c, size);
    (reg(gpr_class(n), 0), u)
}

/// `[rsi]` (`src`) or `[rdi]` of a string instruction; `xlat`'s `[rbx]`.
fn op_string(c: Ctx, size: u16, base: u8, seg_ok: bool) -> (Operand, u8) {
    let (ms, u) = mem_size(c, size);
    let mut m = empty();
    m.kind = OK_MEM;
    m.msize = ms;
    m.base_cls = if c.x.addrsize { RC_GPR32 } else { RC_GPR64 };
    m.base = base;
    let mut used = u;
    if c.x.addrsize {
        used |= U_ADDR;
    }
    if seg_ok {
        m.seg = seg_of(c.x);
        if m.seg != 0 {
            used |= U_SEG;
        }
    }
    (m, used)
}

fn op_fixed(c: Ctx, which: u16) -> (Operand, u8) {
    match which {
        FIX_CL => (reg(RC_GPR8, 1), 0),
        FIX_DX => (reg(RC_GPR16, 2), 0),
        FIX_ST => (reg(RC_ST0, 0), 0),
        FIX_ONE => {
            let mut o = empty();
            o.kind = OK_ONE;
            o.value = 1;
            (o, 0)
        }
        FIX_FS => (reg(RC_SEG, 4), 0),
        FIX_GS => (reg(RC_SEG, 5), 0),
        FIX_XMM0 => (reg(RC_XMM, 0), 0),
        FIX_AX => (reg(RC_GPR16, 0), 0),
        FIX_XLAT => op_string(c, SZ_B, 3, true),
        _ => (bad(), 0),
    }
}

/// The register in bits 7-4 of the immediate (VEX is4 operand).
fn op_is4(c: Ctx, size: u16) -> (Operand, u8) {
    let n = ((c.x.imm >> 4) & 15) as u8;
    register(c, size, n)
}

/// Decodes the operand with code `code` (location in bits 0-4, size in
/// bits 5-10). Returns the operand and what it consumed.
pub fn operand(c: Ctx, code: u16) -> (Operand, u8) {
    let loc = code & 31;
    let size = (code >> 5) & 63;
    match loc {
        LOC_NONE => (empty(), 0),
        LOC_E => op_e(c, size),
        LOC_M => op_m(c, size),
        LOC_R => op_r(c, size),
        LOC_G => op_g(c, size),
        LOC_H => op_vvvv(c, size),
        LOC_Z => {
            let n = (c.x.opcode & 7) | c.x.ext_b;
            let (o, u) = register(c, size, n);
            (o, u | U_B)
        }
        LOC_L => op_is4(c, size),
        LOC_I => op_imm(c, size),
        LOC_I2 => (op_imm2(c), 0),
        LOC_J => op_target(c),
        LOC_O => op_moffs(c),
        LOC_A => op_acc(c, size),
        LOC_FIX => op_fixed(c, size),
        LOC_X => op_string(c, size, 6, true),
        LOC_Y => op_string(c, size, 7, false),
        LOC_VS => op_vsib(c, size, false),
        LOC_VSH => op_vsib(c, size, true),
        _ => (bad(), 0),
    }
}

/// True if `x` is encoded with REX2 or a REX prefix (byte registers 4-7
/// are then spl, bpl, sil, dil).
pub fn has_rex(x: Insn) -> bool {
    x.rex != 0 || x.encoding == Encoding::Rex2 || x.encoding == Encoding::Evex
}
