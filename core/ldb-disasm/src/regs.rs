//! Register classes and their names as the disassemblers print them.

use crate::out::{put, put_byte, put_dec2};

/// No register.
pub const RC_NONE: u8 = 0;
/// 8-bit: al, cl, dl, bl, spl, bpl, sil, dil, r8b ... r31b.
pub const RC_GPR8: u8 = 1;
/// The legacy high bytes ah, ch, dh, bh (numbers 4-7, without REX).
pub const RC_GPR8H: u8 = 2;
pub const RC_GPR16: u8 = 3;
pub const RC_GPR32: u8 = 4;
pub const RC_GPR64: u8 = 5;
/// es, cs, ss, ds, fs, gs.
pub const RC_SEG: u8 = 6;
pub const RC_CR: u8 = 7;
pub const RC_DR: u8 = 8;
/// x87 st(0) ... st(7).
pub const RC_ST: u8 = 9;
pub const RC_MM: u8 = 10;
pub const RC_XMM: u8 = 11;
pub const RC_YMM: u8 = 12;
pub const RC_ZMM: u8 = 13;
/// AVX-512 mask registers k0 ... k7.
pub const RC_K: u8 = 14;
/// MPX bound registers.
pub const RC_BND: u8 = 15;
/// rip / eip as a base register.
pub const RC_RIP: u8 = 16;
pub const RC_EIP: u8 = 17;
/// The pseudo index registers riz / eiz (a SIB byte with no index).
pub const RC_RIZ: u8 = 18;
pub const RC_EIZ: u8 = 19;
/// x87 st(0) printed as `st`.
pub const RC_ST0: u8 = 20;

/// The class of an `n`-byte general register (1, 2, 4 or 8).
pub fn gpr_class(bytes: u8) -> u8 {
    match bytes {
        1 => RC_GPR8,
        2 => RC_GPR16,
        4 => RC_GPR32,
        _ => RC_GPR64,
    }
}

/// The vector register class for a vector length (0 xmm, 1 ymm, 2 zmm).
pub fn vec_class(vl: u8) -> u8 {
    match vl {
        0 => RC_XMM,
        1 => RC_YMM,
        _ => RC_ZMM,
    }
}

fn put_low64(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n {
        0 => put(out, pos, b"rax"),
        1 => put(out, pos, b"rcx"),
        2 => put(out, pos, b"rdx"),
        3 => put(out, pos, b"rbx"),
        4 => put(out, pos, b"rsp"),
        5 => put(out, pos, b"rbp"),
        6 => put(out, pos, b"rsi"),
        _ => put(out, pos, b"rdi"),
    }
}

fn put_low32(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n {
        0 => put(out, pos, b"eax"),
        1 => put(out, pos, b"ecx"),
        2 => put(out, pos, b"edx"),
        3 => put(out, pos, b"ebx"),
        4 => put(out, pos, b"esp"),
        5 => put(out, pos, b"ebp"),
        6 => put(out, pos, b"esi"),
        _ => put(out, pos, b"edi"),
    }
}

fn put_low16(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n {
        0 => put(out, pos, b"ax"),
        1 => put(out, pos, b"cx"),
        2 => put(out, pos, b"dx"),
        3 => put(out, pos, b"bx"),
        4 => put(out, pos, b"sp"),
        5 => put(out, pos, b"bp"),
        6 => put(out, pos, b"si"),
        _ => put(out, pos, b"di"),
    }
}

fn put_low8(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n {
        0 => put(out, pos, b"al"),
        1 => put(out, pos, b"cl"),
        2 => put(out, pos, b"dl"),
        3 => put(out, pos, b"bl"),
        4 => put(out, pos, b"spl"),
        5 => put(out, pos, b"bpl"),
        6 => put(out, pos, b"sil"),
        _ => put(out, pos, b"dil"),
    }
}

fn put_high8(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n & 3 {
        0 => put(out, pos, b"ah"),
        1 => put(out, pos, b"ch"),
        2 => put(out, pos, b"dh"),
        _ => put(out, pos, b"bh"),
    }
}

fn put_seg(out: &mut [u8], pos: usize, n: u8) -> usize {
    match n {
        0 => put(out, pos, b"es"),
        1 => put(out, pos, b"cs"),
        2 => {
            let p = put_byte(out, pos, b's');
            put_byte(out, p, b's')
        }
        3 => put(out, pos, b"ds"),
        4 => put(out, pos, b"fs"),
        5 => put(out, pos, b"gs"),
        6 => put(out, pos, b"?6"),
        _ => put(out, pos, b"?7"),
    }
}

/// `r8` ... `r31` with the width suffix (`b`, `w`, `d`, or none).
fn put_rn(out: &mut [u8], pos: usize, n: u8, suffix: u8) -> usize {
    let p = put_byte(out, pos, b'r');
    let p = put_dec2(out, p, n);
    if suffix == 0 {
        p
    } else {
        put_byte(out, p, suffix)
    }
}

/// `<prefix><n>` (`xmm12`, `cr8`, `k1`, ...).
fn put_numbered(out: &mut [u8], pos: usize, prefix: &[u8], n: u8) -> usize {
    let p = put(out, pos, prefix);
    put_dec2(out, p, n)
}

fn put_gpr(out: &mut [u8], pos: usize, cls: u8, n: u8) -> usize {
    if n >= 8 {
        return match cls {
            RC_GPR8 => put_rn(out, pos, n, b'b'),
            RC_GPR16 => put_rn(out, pos, n, b'w'),
            RC_GPR32 => put_rn(out, pos, n, b'd'),
            _ => put_rn(out, pos, n, 0),
        };
    }
    match cls {
        RC_GPR8 => put_low8(out, pos, n),
        RC_GPR16 => put_low16(out, pos, n),
        RC_GPR32 => put_low32(out, pos, n),
        _ => put_low64(out, pos, n),
    }
}

/// Writes the name of register `n` of class `cls`.
pub fn put_reg(out: &mut [u8], pos: usize, cls: u8, n: u8) -> usize {
    match cls {
        RC_GPR8 | RC_GPR16 | RC_GPR32 | RC_GPR64 => put_gpr(out, pos, cls, n),
        RC_GPR8H => put_high8(out, pos, n),
        RC_SEG => put_seg(out, pos, n),
        RC_CR => put_numbered(out, pos, b"cr", n),
        RC_DR => put_numbered(out, pos, b"dr", n),
        RC_ST => {
            let p = put(out, pos, b"st(");
            let p = put_dec2(out, p, n);
            put_byte(out, p, b')')
        }
        RC_ST0 => put(out, pos, b"st"),
        RC_MM => {
            let p = put_byte(out, pos, b'm');
            let p = put_byte(out, p, b'm');
            put_dec2(out, p, n)
        }
        RC_XMM => put_numbered(out, pos, b"xmm", n),
        RC_YMM => put_numbered(out, pos, b"ymm", n),
        RC_ZMM => put_numbered(out, pos, b"zmm", n),
        RC_K => put_numbered(out, pos, b"k", n),
        RC_BND => put_numbered(out, pos, b"bnd", n),
        RC_RIP => put(out, pos, b"rip"),
        RC_EIP => put(out, pos, b"eip"),
        RC_RIZ => put(out, pos, b"riz"),
        RC_EIZ => put(out, pos, b"eiz"),
        _ => put(out, pos, b"?"),
    }
}
