//! Opcode tables for the legacy maps, written by hand from the Intel SDM
//! (volume 2, appendix A) and the AMD APM (volume 3, appendix A), 64-bit
//! mode only.
//!
//! One byte per opcode. The values are written as plain literals (Aeneas
//! turns a `const` built with arithmetic into a fallible computation):
//!
//! | bit | meaning |
//! | --- | --- |
//! | 0 (`1`) | a ModRM byte follows the opcode |
//! | 1-3 (`2`..`14`) | immediate kind `k`, stored as `2 * k` (see `IMM_*`) |
//! | 4 (`16`) | undefined, or invalid in 64-bit mode |
//! | 5 (`32`) | escape or prefix-like byte handled by the decoder itself |
//!
//! So `0` is "no ModRM, no immediate", `1` "ModRM", `2` "ib", `3` "ModRM +
//! ib", `6` "iz", `7` "ModRM + iz", `4` "iw", `8` "iv" (`mov r, imm64`),
//! `10` "iw + ib" (`enter`), `12` "moffs", `16` invalid, `32` special.
//! Rows are written sixteen entries to a line, low nibble left to right.
//!
//! What the tables do not say (group members selected by ModRM.reg, the
//! `F6`/`F7` test-only immediates, `0F 78` with a mandatory prefix, `0F 20`
//! to `0F 23` ignoring ModRM.mod, `0F B8` without `F3`) is in `decode`.

/// Immediate kinds (the value of bits 1-3 of a table entry).
pub const IMM_NONE: u8 = 0;
/// One byte (also `rel8`).
pub const IMM_B: u8 = 1;
/// Two bytes (`ret iw`).
pub const IMM_W: u8 = 2;
/// Four bytes, or two with operand size 16 (`66` and no `REX.W`). Also
/// `rel32` (`call`, `jmp`, `jcc`, `xbegin`).
pub const IMM_Z: u8 = 3;
/// `mov r, imm`: eight bytes with `REX.W`, else as `IMM_Z`.
pub const IMM_V: u8 = 4;
/// `enter iw, ib`: three bytes.
pub const IMM_ENTER: u8 = 5;
/// `mov` to or from a memory offset (`A0`-`A3`): eight bytes, or four with
/// address size 32 (`67`).
pub const IMM_MOFFS: u8 = 6;
/// Four bytes regardless of prefixes.
pub const IMM_D: u8 = 7;

/// Entry bits.
pub const E_MODRM: u8 = 1;
pub const E_INVALID: u8 = 16;
pub const E_SPECIAL: u8 = 32;

/// The one-byte map. Prefix bytes (`26 2E 36 3E 40-4F 64-67 F0 F2 F3`) are
/// consumed before the table is consulted; they reach it only as the opcode
/// after a `REX2` prefix, where they are invalid, so they are marked so.
pub const ONE_BYTE: [u8; 256] = [
    // 0x00
    1, 1, 1, 1, 2, 6, 16, 16, 1, 1, 1, 1, 2, 6, 16, 32,
    // 0x10
    1, 1, 1, 1, 2, 6, 16, 16, 1, 1, 1, 1, 2, 6, 16, 16,
    // 0x20
    1, 1, 1, 1, 2, 6, 16, 16, 1, 1, 1, 1, 2, 6, 16, 16,
    // 0x30
    1, 1, 1, 1, 2, 6, 16, 16, 1, 1, 1, 1, 2, 6, 16, 16,
    // 0x40: REX
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x50: push, pop
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0x60: pusha popa (invalid), EVEX, movsxd, prefixes, push iz, imul,
    // push ib, imul ib, ins/outs
    16, 16, 32, 1, 16, 16, 16, 16, 6, 7, 2, 3, 0, 0, 0, 0,
    // 0x70: jcc rel8
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    // 0x80: group 1 (82 invalid), test, xchg, mov, lea, pop r/m (or XOP)
    3, 7, 16, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x90: xchg/nop, cbw, cwd, callf (invalid), fwait, pushf..lahf
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0, 0,
    // 0xA0: mov moffs, movs, cmps, test, stos, lods, scas
    12, 12, 12, 12, 0, 0, 0, 0, 2, 6, 0, 0, 0, 0, 0, 0,
    // 0xB0: mov r8, ib; mov r, iv
    2, 2, 2, 2, 2, 2, 2, 2, 8, 8, 8, 8, 8, 8, 8, 8,
    // 0xC0: shifts ib, ret iw, ret, VEX3, VEX2, group 11, enter, leave,
    // retf iw, retf, int3, int ib, into (invalid), iret
    3, 3, 4, 0, 32, 32, 3, 7, 10, 0, 4, 0, 0, 2, 16, 0,
    // 0xD0: shifts, aam (invalid), REX2 (aad is invalid), udb (#UD by
    // definition; was salc), xlat, x87
    1, 1, 1, 1, 16, 32, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0xE0: loop, jrcxz, in, out, call, jmp, jmpf (invalid), jmp rel8, in, out
    2, 2, 2, 2, 2, 2, 2, 2, 6, 6, 16, 2, 0, 0, 0, 0,
    // 0xF0: lock, int1, rep prefixes, hlt, cmc, group 3, flags, groups 4/5
    16, 0, 16, 16, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1,
];

/// The two-byte map (`0F xx`).
pub const MAP_0F: [u8; 256] = [
    // 0x00: grp6, grp7, lar, lsl, -, syscall, clts, sysret, invd, wbinvd, -,
    // ud2, -, prefetch, femms, 3DNow!
    1, 1, 1, 1, 16, 0, 0, 0, 0, 0, 16, 0, 16, 1, 0, 32,
    // 0x10: SSE moves; 18-1F hint nops, prefetch, MPX, endbr
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x20: mov cr/dr (24-27 mov tr, invalid), SSE
    1, 1, 1, 1, 16, 16, 16, 16, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x30: wrmsr rdtsc rdmsr rdpmc sysenter sysexit - getsec 0F38 - 0F3A -
    0, 0, 0, 0, 0, 0, 16, 0, 32, 16, 32, 16, 16, 16, 16, 16,
    // 0x40: cmovcc
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x50: SSE
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x60: MMX/SSE
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x70: pshuf ib, groups 12-14 ib, pcmpeq, emms, vmread, vmwrite, -, -,
    // hadd, hsub, movd, movq
    3, 3, 3, 3, 1, 1, 1, 0, 1, 1, 16, 16, 1, 1, 1, 1,
    // 0x80: jcc rel32
    6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6,
    // 0x90: setcc
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0xA0: push fs, pop fs, cpuid, bt, shld ib, shld cl, VIA PadLock
    // (A6 montmul/xsha*, A7 xstore/xcrypt*; register forms only), push gs,
    // pop gs, rsm, bts, shrd ib, shrd cl, group 15, imul
    0, 0, 0, 1, 3, 1, 1, 1, 0, 0, 0, 1, 3, 1, 1, 1,
    // 0xB0: cmpxchg, lss, btr, lfs, lgs, movzx, popcnt, ud1, group 8 ib,
    // btc, bsf, bsr, movsx
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 3, 1, 1, 1, 1, 1,
    // 0xC0: xadd, cmpps ib, movnti, pinsrw ib, pextrw ib, shufps ib,
    // group 9, bswap
    1, 1, 3, 1, 3, 3, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xD0
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0xE0
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0xF0: ... FF ud0
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
];

/// The three-byte map `0F 38 xx` (legacy encoding). Every defined opcode
/// takes ModRM and no immediate.
pub const MAP_0F38: [u8; 256] = [
    // 0x00: pshufb .. pmulhrsw
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 16, 16, 16, 16,
    // 0x10: pblendvb, blendvps/pd, ptest, pabs*
    1, 16, 16, 16, 1, 1, 16, 1, 16, 16, 16, 16, 1, 1, 1, 16,
    // 0x20: pmovsx*, pmuldq, pcmpeqq, movntdqa, packusdw
    1, 1, 1, 1, 1, 1, 16, 16, 1, 1, 1, 1, 16, 16, 16, 16,
    // 0x30: pmovzx*, pcmpgtq, pmin*/pmax*, pmulld
    1, 1, 1, 1, 1, 1, 16, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    // 0x40: pmulld, phminposuw
    1, 1, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x50
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x60
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x70
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x80: invept, invvpid, invpcid, movrs
    1, 1, 1, 16, 16, 16, 16, 16, 16, 16, 1, 1, 16, 16, 16, 16,
    // 0x90
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xA0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xB0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xC0: SHA, gf2p8mulb
    16, 16, 16, 16, 16, 16, 16, 16, 1, 1, 1, 1, 1, 1, 16, 1,
    // 0xD0: Key Locker (D8, DC-DF with F3), aesimc, aes*
    16, 16, 16, 16, 16, 16, 16, 16, 1, 16, 16, 1, 1, 1, 1, 1,
    // 0xE0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xF0: movbe/crc32, wrss/wruss, adcx/adox, movdir64b/enqcmd(s),
    // movdiri, encodekey, aadd/aand/aor/axor
    1, 1, 16, 16, 16, 1, 1, 16, 1, 1, 1, 1, 1, 16, 16, 16,
];

/// The three-byte map `0F 3A xx` (legacy encoding). Every defined opcode
/// takes ModRM and an 8-bit immediate.
pub const MAP_0F3A: [u8; 256] = [
    // 0x00: round*, blend*, pblendw, palignr
    16, 16, 16, 16, 16, 16, 16, 16, 3, 3, 3, 3, 3, 3, 3, 3,
    // 0x10: pextrb/w/d, extractps
    16, 16, 16, 16, 3, 3, 3, 3, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x20: pinsrb, insertps, pinsrd
    3, 3, 3, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x30
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x40: dpps, dppd, mpsadbw, pclmulqdq
    3, 3, 3, 16, 3, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x50
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x60: pcmpestrm/i, pcmpistrm/i
    3, 3, 3, 3, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x70
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x80
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0x90
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xA0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xB0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xC0: sha1rnds4, gf2p8affineinvqb, gf2p8affineqb
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 3, 16, 3, 3,
    // 0xD0: aeskeygenassist
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 3,
    // 0xE0
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
    // 0xF0: hreset (F3)
    3, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
];

/// How the ModRM memory operand of a one-byte opcode is used: `0` no
/// memory operand through ModRM, `1` address only (`lea`), `2` read, `3`
/// written, `4` read and written, `5` unknown, `6` depends on ModRM.reg
/// (groups; see `flow::mem_access`).
pub const ONE_BYTE_ACCESS: [u8; 256] = [
    // 0x00: add/or (r/m dest: rw; reg dest: read)
    4, 4, 2, 2, 0, 0, 0, 0, 4, 4, 2, 2, 0, 0, 0, 0,
    // 0x10: adc/sbb
    4, 4, 2, 2, 0, 0, 0, 0, 4, 4, 2, 2, 0, 0, 0, 0,
    // 0x20: and/sub
    4, 4, 2, 2, 0, 0, 0, 0, 4, 4, 2, 2, 0, 0, 0, 0,
    // 0x30: xor/cmp
    4, 4, 2, 2, 0, 0, 0, 0, 2, 2, 2, 2, 0, 0, 0, 0,
    // 0x40
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0x50
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0x60: movsxd, imul
    0, 0, 0, 2, 0, 0, 0, 0, 0, 2, 0, 2, 0, 0, 0, 0,
    // 0x70
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0x80: group 1, test, xchg, mov, mov sreg, lea, mov sreg, pop
    6, 6, 0, 6, 2, 2, 4, 4, 3, 3, 2, 2, 3, 1, 2, 3,
    // 0x90
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xA0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xB0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xC0: group 2, group 11 (mov)
    4, 4, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xD0: group 2, x87
    4, 4, 4, 4, 0, 0, 0, 0, 5, 5, 5, 5, 5, 5, 5, 5,
    // 0xE0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xF0: group 3, group 4, group 5
    0, 0, 0, 0, 0, 0, 6, 6, 0, 0, 0, 0, 0, 0, 6, 6,
];
