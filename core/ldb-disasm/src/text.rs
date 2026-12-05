//! Intel-syntax text, as `objdump -d -M intel --no-show-raw-insn` prints
//! an instruction when the file has no symbols (branch targets and
//! RIP-relative addresses as `0x...`).
//!
//! Layout: prefix words, the mnemonic, padding to column 6 and a space
//! (only when there are operands), the operands separated by `,`, and for
//! a RIP-relative memory operand eight spaces, `# ` and the address.

use crate::analyze::*;
use crate::operand::*;
use crate::out::*;
use crate::prefix::*;
use crate::regs::*;
use crate::tables::{name_a, name_b};

/// The character of a 6-bit mnemonic code.
fn name_char(c: u8) -> u8 {
    if c >= 1 && c <= 26 {
        b'a' + (c - 1)
    } else if c >= 27 && c <= 36 {
        b'0' + (c - 27)
    } else if c == 37 {
        b'_'
    } else {
        b'?'
    }
}

/// Character `i` (0-19) of mnemonic `id` as a 6-bit code (0 past the end).
fn code_at(id: u16, i: usize) -> u8 {
    let w = if i < 10 {
        name_a(id as usize)
    } else {
        name_b(id as usize)
    };
    let k = (i % 10) as u32;
    ((w >> (6 * k)) & 63) as u8
}

/// The length of mnemonic `id`.
pub fn name_len(id: u16) -> usize {
    let mut i: usize = 0;
    while i < 20 {
        if code_at(id, i) == 0 {
            return i;
        }
        i += 1;
    }
    20
}

/// Writes characters `from..to` of mnemonic `id`.
fn put_name_part(out: &mut [u8], pos: usize, id: u16, from: usize, to: usize) -> usize {
    let mut p = pos;
    let mut i = from;
    while i < to && i < 20 {
        let c = code_at(id, i);
        if c == 0 {
            return p;
        }
        p = put_byte(out, p, name_char(c));
        i += 1;
    }
    p
}

fn put_cmp_pred(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n & 31 {
        0 => put(out, pos, b"eq"),
        1 => put(out, pos, b"lt"),
        2 => put(out, pos, b"le"),
        3 => put(out, pos, b"unord"),
        4 => put(out, pos, b"neq"),
        5 => put(out, pos, b"nlt"),
        6 => put(out, pos, b"nle"),
        7 => put(out, pos, b"ord"),
        8 => put(out, pos, b"eq_uq"),
        9 => put(out, pos, b"nge"),
        10 => put(out, pos, b"ngt"),
        11 => put(out, pos, b"false"),
        12 => put(out, pos, b"neq_oq"),
        13 => put(out, pos, b"ge"),
        14 => put(out, pos, b"gt"),
        15 => put(out, pos, b"true"),
        16 => put(out, pos, b"eq_os"),
        17 => put(out, pos, b"lt_oq"),
        18 => put(out, pos, b"le_oq"),
        19 => put(out, pos, b"unord_s"),
        20 => put(out, pos, b"neq_us"),
        21 => put(out, pos, b"nlt_uq"),
        22 => put(out, pos, b"nle_uq"),
        23 => put(out, pos, b"ord_s"),
        24 => put(out, pos, b"eq_us"),
        25 => put(out, pos, b"nge_uq"),
        26 => put(out, pos, b"ngt_uq"),
        27 => put(out, pos, b"false_os"),
        28 => put(out, pos, b"neq_os"),
        29 => put(out, pos, b"ge_oq"),
        30 => put(out, pos, b"gt_oq"),
        _ => put(out, pos, b"true_us"),
    }
}

fn put_vpcmp_pred(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n & 7 {
        0 => put(out, pos, b"eq"),
        1 => put(out, pos, b"lt"),
        2 => put(out, pos, b"le"),
        3 => put(out, pos, b"false"),
        4 => put(out, pos, b"neq"),
        5 => put(out, pos, b"nlt"),
        6 => put(out, pos, b"nle"),
        _ => put(out, pos, b"true"),
    }
}

fn put_vpcom_pred(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n & 7 {
        0 => put(out, pos, b"lt"),
        1 => put(out, pos, b"le"),
        2 => put(out, pos, b"gt"),
        3 => put(out, pos, b"ge"),
        4 => put(out, pos, b"eq"),
        5 => put(out, pos, b"neq"),
        6 => put(out, pos, b"false"),
        _ => put(out, pos, b"true"),
    }
}

fn put_pclmul_pred(out: &mut [u8], pos: usize, n: u8) -> usize {
    let p = if n & 1 != 0 {
        put(out, pos, b"hq")
    } else {
        put(out, pos, b"lq")
    };
    if n & 0x10 != 0 {
        put(out, p, b"hq")
    } else {
        put(out, p, b"lq")
    }
}

/// Writes the mnemonic, with the predicate of an alias spliced in
/// (`cmp` + `lt` + `ps`, `pclmul` + `lqhq` + `dq`).
fn put_mnemonic(out: &mut [u8], pos: usize, d: Decoded) -> usize {
    let id = d.name;
    if d.alias == ALIAS_NONE {
        return put_name_part(out, pos, id, 0, 20);
    }
    let v: usize = if code_at(id, 0) == 22 { 1 } else { 0 };
    match d.alias {
        ALIAS_CMP => {
            let p = put_name_part(out, pos, id, 0, 3 + v);
            let p = put_cmp_pred(out, p, d.pred);
            put_name_part(out, p, id, 3 + v, 20)
        }
        ALIAS_VPCMP => {
            let p = put_name_part(out, pos, id, 0, 5);
            let p = put_vpcmp_pred(out, p, d.pred);
            put_name_part(out, p, id, 5, 20)
        }
        ALIAS_VPCOM => {
            let p = put_name_part(out, pos, id, 0, 5);
            let p = put_vpcom_pred(out, p, d.pred);
            put_name_part(out, p, id, 5, 20)
        }
        _ => {
            let p = put_name_part(out, pos, id, 0, 6 + v);
            let p = put_pclmul_pred(out, p, d.pred);
            put_name_part(out, p, id, 7 + v, 20)
        }
    }
}

fn put_word(out: &mut [u8], pos: usize, w: u8, rex2: u8) -> usize {
    match w {
        PW_REX2 => {
            let p = put(out, pos, b"{rex2 ");
            let p = put_hex(out, p, rex2 as u64);
            put_byte(out, p, b'}')
        }
        PW_LOCK => put(out, pos, b"lock"),
        PW_REP => put(out, pos, b"rep"),
        PW_REPZ => put(out, pos, b"repz"),
        PW_REPNZ => put(out, pos, b"repnz"),
        PW_BND => put(out, pos, b"bnd"),
        PW_NOTRACK => put(out, pos, b"notrack"),
        PW_DATA16 => put(out, pos, b"data16"),
        PW_ADDR32 => put(out, pos, b"addr32"),
        PW_ES => put(out, pos, b"es"),
        PW_CS => put(out, pos, b"cs"),
        PW_SS => {
            let p = put_byte(out, pos, b's');
            put_byte(out, p, b's')
        }
        PW_DS => put(out, pos, b"ds"),
        PW_FS => put(out, pos, b"fs"),
        PW_GS => put(out, pos, b"gs"),
        PW_EVEX => put(out, pos, b"{evex}"),
        PW_VEX => put(out, pos, b"{vex}"),
        PW_XACQUIRE => put(out, pos, b"xacquire"),
        PW_XRELEASE => put(out, pos, b"xrelease"),
        _ => put_rex_word(out, pos, w),
    }
}

/// `rex`, `rex.W`, `rex.WRXB`, ... for REX byte `b`.
fn put_rex_word(out: &mut [u8], pos: usize, b: u8) -> usize {
    let mut p = put(out, pos, b"rex");
    if b & 15 != 0 {
        p = put_byte(out, p, b'.');
    }
    if b & 8 != 0 {
        p = put_byte(out, p, b'W');
    }
    if b & 4 != 0 {
        p = put_byte(out, p, b'R');
    }
    if b & 2 != 0 {
        p = put_byte(out, p, b'X');
    }
    if b & 1 != 0 {
        p = put_byte(out, p, b'B');
    }
    p
}

/// Writes the prefix words, each followed by a space.
fn put_words(out: &mut [u8], pos: usize, w: Words) -> usize {
    let mut p = pos;
    let mut i: usize = 0;
    while i < (w.n as usize) && i < 16 {
        p = put_word(out, p, w.w[i], w.rex2);
        p = put_byte(out, p, b' ');
        i += 1;
    }
    p
}

fn put_msize(out: &mut [u8], pos: usize, ms: u8) -> usize {
    match ms {
        MS_BYTE => put(out, pos, b"BYTE"),
        MS_WORD => put(out, pos, b"WORD"),
        MS_DWORD => put(out, pos, b"DWORD"),
        MS_FWORD => put(out, pos, b"FWORD"),
        MS_QWORD => put(out, pos, b"QWORD"),
        MS_TBYTE => put(out, pos, b"TBYTE"),
        MS_OWORD => put(out, pos, b"OWORD"),
        MS_XMM => put(out, pos, b"XMMWORD"),
        MS_YMM => put(out, pos, b"YMMWORD"),
        MS_ZMM => put(out, pos, b"ZMMWORD"),
        _ => pos,
    }
}

/// `+0x10`, `-0x8` (or `+0xffff...` unsigned for RIP-relative operands).
fn put_disp(out: &mut [u8], pos: usize, m: Operand) -> usize {
    if m.base_cls == RC_RIP || m.base_cls == RC_EIP || m.disp >= 0 {
        let p = put_byte(out, pos, b'+');
        return put_hex(out, p, m.disp as u64);
    }
    let p = put_byte(out, pos, b'-');
    put_hex(out, p, (0u64).wrapping_sub(m.disp as u64))
}

/// `[base+index*scale+disp]`.
fn put_brackets(out: &mut [u8], pos: usize, m: Operand) -> usize {
    let mut p = put_byte(out, pos, b'[');
    let has_base = m.base_cls != RC_NONE;
    if has_base {
        p = put_reg(out, p, m.base_cls, m.base);
    }
    if m.index_cls != RC_NONE {
        if has_base {
            p = put_byte(out, p, b'+');
        }
        p = put_reg(out, p, m.index_cls, m.index);
        p = put_byte(out, p, b'*');
        p = put_dec2(out, p, m.scale);
    }
    if m.show_disp {
        p = put_disp(out, p, m);
    }
    put_byte(out, p, b']')
}

fn put_mem(out: &mut [u8], pos: usize, m: Operand) -> usize {
    let mut p = pos;
    if m.msize != MS_NONE {
        p = put_msize(out, p, m.msize);
        if m.bcst != 0 {
            p = put(out, p, b" BCST ");
        } else {
            p = put(out, p, b" PTR ");
        }
    }
    if m.seg != 0 {
        p = put_reg(out, p, RC_SEG, m.seg - 1);
        p = put_byte(out, p, b':');
    }
    if m.base_cls == RC_NONE && m.index_cls == RC_NONE {
        if m.seg == 0 {
            p = put(out, p, b"ds:");
        }
        return put_hex(out, p, m.value);
    }
    put_brackets(out, p, m)
}

pub fn put_operand(out: &mut [u8], pos: usize, o: Operand) -> usize {
    match o.kind {
        OK_REG => put_reg(out, pos, o.cls, o.num),
        OK_MEM => put_mem(out, pos, o),
        OK_IMM | OK_TARGET => put_hex(out, pos, o.value),
        OK_ONE => put_byte(out, pos, b'1'),
        _ => pos,
    }
}

fn put_rounding(out: &mut [u8], pos: usize, r: u8) -> usize {
    match r {
        RC_SAE => put(out, pos, b"{sae}"),
        2 => put(out, pos, b"{rn-sae}"),
        3 => put(out, pos, b"{rd-sae}"),
        4 => put(out, pos, b"{ru-sae}"),
        5 => put(out, pos, b"{rz-sae}"),
        _ => pos,
    }
}

/// `{1toN}` for a broadcast operand.
fn put_bcst_count(out: &mut [u8], pos: usize, n: u8) -> usize {
    let p = put(out, pos, b"{1to");
    let p = put_dec2(out, p, n);
    put_byte(out, p, b'}')
}

/// Bytes covered by a broadcast operand.
fn bcst_width(o: Operand) -> u16 {
    (bytes_of_ms(o.msize) as u16) * (o.bcst as u16)
}

/// The index of the operand the rounding decoration follows: the last
/// register operand.
fn rounding_index(d: Decoded) -> usize {
    let mut k: usize = 0;
    if d.nops > 1 && d.ops[1].kind == OK_REG {
        k = 1;
    }
    if d.nops > 2 && d.ops[2].kind == OK_REG {
        k = 2;
    }
    if d.nops > 3 && d.ops[3].kind == OK_REG {
        k = 3;
    }
    k
}

/// Operand `i` with its decorations.
fn put_decorated(out: &mut [u8], pos: usize, d: Decoded, i: usize) -> usize {
    let o = d.ops[i & 3];
    let mut p = put_operand(out, pos, o);
    if i == 0 && d.mask != 0 {
        p = put(out, p, b"{k");
        p = put_dec2(out, p, d.mask);
        p = put_byte(out, p, b'}');
    }
    if i == 0 && d.zeroing {
        p = put(out, p, b"{z}");
    }
    if o.kind == OK_MEM && o.bcst != 0 && (d.bcst_always || (d.bcst_count && bcst_width(o) < 64)) {
        p = put_bcst_count(out, p, o.bcst);
    }
    if d.rounding != 0 && i == rounding_index(d) {
        p = put_rounding(out, p, d.rounding);
    }
    p
}

fn put_operands(out: &mut [u8], pos: usize, d: Decoded) -> usize {
    let mut p = pos;
    let mut i: usize = 0;
    while i < (d.nops as usize) && i < 4 {
        if i > 0 {
            p = put_byte(out, p, b',');
        }
        p = put_decorated(out, p, d, i);
        i += 1;
    }
    p
}

/// The address of the first RIP-relative memory operand, if any.
fn rip_target(d: Decoded) -> (bool, u64) {
    let mut i: usize = 0;
    while i < (d.nops as usize) && i < 4 {
        let o = d.ops[i];
        if o.kind == OK_MEM && (o.base_cls == RC_RIP || o.base_cls == RC_EIP) {
            return (true, o.value);
        }
        i += 1;
    }
    (false, 0)
}

/// Writes the Intel-syntax text of `d` into `out` from position `pos`.
/// Returns the position after the text (which may be past the end of
/// `out` if the text was cut).
pub fn put_insn(out: &mut [u8], pos: usize, d: Decoded) -> usize {
    if !d.known {
        return put(out, pos, b"(bad)");
    }
    let p = put_words(out, pos, d.words);
    let p = put_mnemonic(out, p, d);
    if d.nops == 0 {
        return p;
    }
    let width = p.wrapping_sub(pos);
    let p = if width < 6 {
        put_spaces(out, p, 6 - width)
    } else {
        p
    };
    let p = put_byte(out, p, b' ');
    let p = put_operands(out, p, d);
    let (rip, t) = rip_target(d);
    if rip {
        let p = put(out, p, b"        # ");
        return put_hex(out, p, t);
    }
    p
}
