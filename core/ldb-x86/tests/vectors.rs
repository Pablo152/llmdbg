//! Hand-written vectors: lengths and fields of specific encodings, the
//! control-flow classification with targets, memory operands, flags, and
//! the error kinds. Expected values are worked out from the Intel SDM and
//! AMD APM, independently of the oracles.

use ldb_x86::*;

fn d(b: &[u8]) -> Insn {
    match decode(b, 0) {
        Ok(x) => x,
        Err(e) => panic!("{b:02x?}: {e:?}"),
    }
}

fn len(b: &[u8]) -> usize {
    d(b).len
}

fn err(b: &[u8]) -> Error {
    match decode(b, 0) {
        Ok(x) => panic!("{b:02x?}: decoded as {x:?}"),
        Err(e) => e,
    }
}

const A: u64 = 0x40_1000;

#[test]
fn immediates() {
    assert_eq!(len(&[0x05, 1, 2, 3, 4]), 5); // add eax, imm32
    assert_eq!(len(&[0x66, 0x05, 1, 2]), 4); // add ax, imm16
    assert_eq!(len(&[0x66, 0x48, 0x05, 1, 2, 3, 4]), 7); // REX.W wins over 66
    assert_eq!(len(&[0xb8, 1, 2, 3, 4]), 5); // mov eax, imm32
    assert_eq!(len(&[0x48, 0xb8, 1, 2, 3, 4, 5, 6, 7, 8]), 10); // mov rax, imm64
    assert_eq!(len(&[0x66, 0xb8, 1, 2]), 4);
    assert_eq!(len(&[0x49, 0xbb, 1, 2, 3, 4, 5, 6, 7, 8]), 10); // movabs r11
    assert_eq!(len(&[0x48, 0xc7, 0xc0, 1, 2, 3, 4]), 7); // mov rax, simm32
    assert_eq!(len(&[0xa0, 1, 2, 3, 4, 5, 6, 7, 8]), 9); // mov al, moffs64
    assert_eq!(len(&[0x67, 0xa1, 1, 2, 3, 4]), 6); // mov eax, moffs32
    assert_eq!(len(&[0x66, 0xa3, 1, 2, 3, 4, 5, 6, 7, 8]), 10); // 66 does not shrink moffs
    assert_eq!(d(&[0xa0, 1, 2, 3, 4, 5, 6, 7, 8]).imm, 0x0807_0605_0403_0201);
    assert_eq!(len(&[0xc8, 0x34, 0x12, 5]), 4); // enter
    assert_eq!(d(&[0xc8, 0x34, 0x12, 5]).imm, 0x05_1234);
    assert_eq!(len(&[0xc2, 0x10, 0]), 3); // ret imm16
    assert_eq!(len(&[0x66, 0xc2, 0x10, 0]), 4);
    assert_eq!(len(&[0x68, 1, 2, 3, 4]), 5);
    assert_eq!(len(&[0x66, 0x68, 1, 2]), 4);
    assert_eq!(len(&[0x6a, 1]), 2);
    assert_eq!(len(&[0x69, 0xc0, 1, 2, 3, 4]), 6);
    assert_eq!(len(&[0x6b, 0xc0, 1]), 3);
    // Group 3: only test (/0, /1) has an immediate.
    assert_eq!(len(&[0xf6, 0xc0, 1]), 3);
    assert_eq!(len(&[0xf6, 0xc8, 1]), 3);
    assert_eq!(len(&[0xf6, 0xd0]), 2); // not
    assert_eq!(len(&[0xf7, 0x00, 1, 2, 3, 4]), 6);
    assert_eq!(len(&[0x66, 0xf7, 0x00, 1, 2]), 5);
    assert_eq!(len(&[0xf7, 0x38]), 2); // idiv [rax]
    assert_eq!(len(&[0x0f, 0xba, 0xe0, 5]), 4); // bt eax, 5
    assert_eq!(len(&[0x0f, 0xa4, 0xc0, 5]), 4); // shld
    assert_eq!(len(&[0x0f, 0x3a, 0x0f, 0xc1, 3]), 5); // palignr
    assert_eq!(len(&[0x66, 0x0f, 0x78, 0xc1, 4, 8]), 6); // extrq ib ib
    assert_eq!(len(&[0xf2, 0x0f, 0x78, 0xca, 4, 8]), 6); // insertq ib ib
    assert_eq!(len(&[0x0f, 0x78, 0xc1]), 3); // vmread
    assert_eq!(len(&[0x0f, 0x0f, 0xc1, 0x9e]), 4); // pfadd
    assert_eq!(err(&[0x0f, 0x0f, 0xc1, 0x00]), Error::Invalid); // no such 3DNow! op
}

#[test]
fn modrm_sib_disp() {
    assert_eq!(len(&[0x8b, 0x00]), 2);
    assert_eq!(len(&[0x8b, 0x04, 0x24]), 3); // [rsp]
    assert_eq!(len(&[0x8b, 0x04, 0x25, 1, 2, 3, 4]), 7); // [disp32] via SIB
    assert_eq!(len(&[0x8b, 0x05, 1, 2, 3, 4]), 6); // [rip + disp32]
    assert_eq!(len(&[0x8b, 0x45, 0x08]), 3); // [rbp + disp8]
    assert_eq!(len(&[0x8b, 0x84, 0x24, 1, 2, 3, 4]), 7);
    assert_eq!(len(&[0x8b, 0x85, 1, 2, 3, 4]), 6);
    assert_eq!(len(&[0x41, 0x8b, 0x45, 0x00]), 4); // [r13 + 0]
    assert_eq!(len(&[0x67, 0x8b, 0x04, 0x25, 1, 2, 3, 4]), 8); // 67 keeps the 32-bit layout
    // mov cr/dr ignore mod: no displacement.
    assert_eq!(len(&[0x0f, 0x20, 0x05]), 3);
    assert_eq!(len(&[0x0f, 0x22, 0x44]), 3);
    let x = d(&[0x8b, 0x44, 0x8d, 0xf8]);
    assert!(x.has_sib);
    assert_eq!(x.disp, -8);
    assert_eq!(x.disp_size, 1);
}

#[test]
fn prefixes() {
    // Fourteen prefixes plus a one-byte opcode: 15 bytes, the maximum.
    let mut v = vec![0x66; 14];
    v.push(0x90);
    assert_eq!(len(&v), 15);
    let mut v = vec![0x66; 14];
    v.extend_from_slice(&[0x05, 1, 2]);
    assert_eq!(err(&v), Error::TooLong);
    let v = vec![0x2e; 15];
    assert_eq!(err(&v), Error::TooLong);
    // ...also when the input is shorter than the instruction would be.
    let v = vec![0x2e; 15];
    assert_eq!(err(&v[..14]), Error::Truncated);
    let mut v = vec![0x66; 12];
    v.extend_from_slice(&[0x48, 0xb8, 1]);
    assert_eq!(err(&v), Error::TooLong);
    // A REX byte followed by a legacy prefix is ignored.
    let x = d(&[0x48, 0x66, 0x05, 1, 2]);
    assert_eq!(x.len, 5);
    assert_eq!(x.rex, 0);
    assert!(!x.w);
    let x = d(&[0xf0, 0x48, 0x0f, 0xb1, 0x0f]);
    assert!(x.lock);
    assert_eq!(x.rex, 0x48);
    assert!(x.w);
    assert_eq!(d(&[0xf3, 0x0f, 0x10, 0xc1]).pp, 2);
    assert_eq!(d(&[0x66, 0xf2, 0x0f, 0x10, 0xc1]).pp, 3);
    assert_eq!(d(&[0x66, 0x0f, 0x10, 0xc1]).pp, 1);
    assert_eq!(d(&[0x64, 0x48, 0x8b, 0x04, 0x25, 0x28, 0, 0, 0]).seg, 0x64);
}

#[test]
fn invalid_and_truncated() {
    for op in [0x06u8, 0x07, 0x0e, 0x16, 0x17, 0x1e, 0x1f, 0x27, 0x2f, 0x37, 0x3f, 0x60, 0x61, 0x82, 0x9a, 0xce, 0xd4, 0xea] {
        assert_eq!(err(&[op, 0, 0, 0, 0, 0, 0, 0]), Error::Invalid, "{op:02x}");
    }
    assert_eq!(err(&[0x8f, 0x20]), Error::Invalid); // pop /4 (/1-/3, /5-/7 are XOP)
    assert_eq!(err(&[0xfe, 0x10]), Error::Invalid); // inc/dec group /2
    assert_eq!(err(&[0xff, 0x38]), Error::Invalid); // group 5 /7
    assert_eq!(err(&[0xff, 0xd8]), Error::Invalid); // far call, register
    assert_eq!(err(&[0xc6, 0xc8, 0]), Error::Invalid); // group 11 /1
    assert_eq!(err(&[0x8d, 0xc0]), Error::Invalid); // lea, register
    assert_eq!(err(&[0x0f, 0x0a]), Error::Invalid);
    assert_eq!(err(&[0x0f, 0x38, 0x50, 0xc0]), Error::Invalid);
    assert_eq!(err(&[0x0f, 0x3a, 0x00, 0xc0, 0]), Error::Invalid);
    assert_eq!(err(&[0x0f, 0xba, 0xc0, 0]), Error::Invalid); // group 8 /0
    // VEX/EVEX after 66/F2/F3/F0/REX.
    assert_eq!(err(&[0x66, 0xc5, 0xf8, 0x58, 0xc1]), Error::Invalid);
    assert_eq!(err(&[0x48, 0x62, 0xf1, 0x7c, 0x48, 0x58, 0xc1]), Error::Invalid);
    assert_eq!(err(&[0xc4, 0xe0, 0x78, 0x58, 0xc1]), Error::Invalid); // VEX map 0
    assert_eq!(err(&[0xc4, 0xe5, 0x78, 0x58, 0xc1]), Error::Unsupported); // VEX map 5
    // REX2 on reserved rows, and REX before REX2.
    assert_eq!(err(&[0xd5, 0x00, 0x74, 0x00]), Error::Invalid);
    assert_eq!(err(&[0xd5, 0x80, 0x84, 0, 0, 0, 0]), Error::Invalid);
    assert_eq!(err(&[0x48, 0xd5, 0x00, 0x01, 0xc0]), Error::Invalid);
    // Truncated at every point of a long instruction.
    let full = [0x67, 0x48, 0xc7, 0x84, 0x24, 1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(len(&full), 13);
    for n in 0..full.len() {
        assert_eq!(err(&full[..n]), Error::Truncated, "{n}");
    }
    assert_eq!(decode(&full, 14), Err(Error::Truncated));
    assert_eq!(decode(&full, 13), Err(Error::Truncated));
    assert_eq!(decode(&[0x90, 0x90, 0xc3], 2).map(|x| x.len), Ok(1));
}

#[test]
fn vex_evex_xop_rex2() {
    let x = d(&[0xc5, 0xfc, 0x58, 0xc1]); // vaddps ymm0, ymm0, ymm1
    assert_eq!((x.encoding, x.map, x.opcode, x.vex_l, x.len), (Encoding::Vex2, 1, 0x58, 1, 4));
    assert_eq!(len(&[0xc5, 0xf8, 0x77]), 3); // vzeroupper
    assert_eq!(len(&[0xc5, 0xf9, 0x70, 0xc1, 0x1b]), 5); // vpshufd
    let x = d(&[0xc4, 0x43, 0x7d, 0x38, 0xc1, 1]); // vinserti128 with VEX.R/B
    assert_eq!((x.map, x.ext_r, x.ext_b, x.len), (3, 8, 8, 6));
    assert_eq!(len(&[0xc4, 0xe2, 0x7d, 0x90, 0x04, 0x90]), 6); // vpgatherdd
    // EVEX: vaddps zmm3, zmm2, [rax + 0x40] with disp8*64.
    let x = d(&[0x62, 0xf1, 0x6c, 0x48, 0x58, 0x58, 0x01]);
    assert_eq!((x.encoding, x.map, x.vex_l, x.len, x.disp), (Encoding::Evex, 1, 2, 7, 1));
    let m = memory_operand(x, A).unwrap();
    assert!(m.disp8_scaled);
    assert_eq!(len(&[0x62, 0xf3, 0x7d, 0x48, 0x25, 0xc1, 0x96]), 7); // vpternlogd
    assert_eq!(len(&[0x62, 0xf5, 0x6c, 0x48, 0x58, 0xd9]), 6); // vaddph (map 5)
    // EVEX map 4 (APX): add rbx, rax, rcx... and imul with iz.
    assert_eq!(len(&[0x62, 0xf4, 0xf4, 0x18, 0x01, 0xc3]), 6);
    assert_eq!(len(&[0x62, 0xf4, 0xfc, 0x08, 0x69, 0xd8, 1, 2, 3, 4]), 10);
    assert_eq!(len(&[0x62, 0xf4, 0x7d, 0x08, 0x81, 0xc0, 1, 2]), 8); // pp=66: imm16
    // XOP: vpcmov (map 8, imm8 = register), bextr imm32 (map 10).
    assert_eq!(len(&[0x8f, 0xe8, 0x78, 0xa2, 0xc1, 0x30]), 6);
    assert_eq!(len(&[0x8f, 0xea, 0x78, 0x10, 0xc0, 1, 2, 3, 4]), 9);
    assert_eq!(len(&[0x8f, 0xc0]), 2); // pop rax
    // REX2: mov r17, r16; jmpabs.
    let x = d(&[0xd5, 0x11, 0x89, 0xc1]); // mov %r16, %r25 (B3+B4)
    assert_eq!((x.encoding, x.ext_b, x.ext_r, x.len), (Encoding::Rex2, 24, 0, 4));
    let x = d(&[0xd5, 0x00, 0xa1, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(x.len, 11);
    assert_eq!(flow(x, A), Flow::JumpAbs(0x0807_0605_0403_0201));
    let x = d(&[0xd5, 0x11, 0xff, 0xd0]); // call *%r16... with B4|B3: r24
    assert_eq!(flow(x, A), Flow::CallIndirect(Operand::Reg(24)));
}

#[test]
fn direct_branches() {
    assert_eq!(flow(d(&[0xe8, 0xfb, 0xff, 0xff, 0xff]), A), Flow::Call(A));
    assert_eq!(flow(d(&[0xe9, 0x10, 0, 0, 0]), A), Flow::Jump(A + 5 + 0x10));
    assert_eq!(flow(d(&[0xeb, 0xfe]), A), Flow::Jump(A));
    assert_eq!(flow(d(&[0x74, 0x80]), A), Flow::CondJump(A + 2 - 128));
    assert_eq!(flow(d(&[0x0f, 0x85, 0, 0, 0, 0x80]), A), Flow::CondJump((A + 6).wrapping_sub(0x8000_0000)));
    assert_eq!(flow(d(&[0xe2, 0xfe]), A), Flow::Loop(A));
    assert_eq!(flow(d(&[0xe3, 0x05]), A), Flow::Loop(A + 7));
    assert_eq!(flow(d(&[0xc7, 0xf8, 0x10, 0, 0, 0]), A), Flow::XBegin(A + 6 + 0x10));
    assert_eq!(flow(d(&[0xc6, 0xf8, 0x55]), A), Flow::XAbort(0x55));
    // Wrapping at both ends of the address space.
    assert_eq!(flow(d(&[0xeb, 0x10]), u64::MAX - 1), Flow::Jump(0x10));
    assert_eq!(flow(d(&[0xeb, 0xf0]), 0), Flow::Jump(0u64.wrapping_sub(14)));
    // 66 makes the operand size 16: AMD truncates the target to 16 bits
    // (and reads rel16); REX.W cancels it.
    let x = d(&[0x66, 0xe9, 0x10, 0x00]);
    assert_eq!(x.len, 4);
    assert_eq!(flow(x, 0x40_fff0), Flow::Jump((0x40_fff0 + 4 + 0x10) & 0xffff));
    assert_eq!(len(&[0x66, 0x48, 0xe8, 0, 0, 0, 0]), 7);
}

#[test]
fn other_flow() {
    assert_eq!(flow(d(&[0xc3]), A), Flow::Ret(0));
    assert_eq!(flow(d(&[0xc2, 0x10, 0x00]), A), Flow::Ret(16));
    assert_eq!(flow(d(&[0xf3, 0xc3]), A), Flow::Ret(0));
    assert_eq!(flow(d(&[0xcb]), A), Flow::RetFar(0));
    assert_eq!(flow(d(&[0xca, 8, 0]), A), Flow::RetFar(8));
    assert_eq!(flow(d(&[0x48, 0xcf]), A), Flow::Iret);
    assert_eq!(flow(d(&[0x0f, 0x05]), A), Flow::Syscall);
    assert_eq!(flow(d(&[0x48, 0x0f, 0x07]), A), Flow::Sysret);
    assert_eq!(flow(d(&[0x0f, 0x34]), A), Flow::Sysenter);
    assert_eq!(flow(d(&[0x0f, 0x35]), A), Flow::Sysexit);
    assert_eq!(flow(d(&[0xcc]), A), Flow::Int3);
    assert_eq!(flow(d(&[0xcd, 0x03]), A), Flow::Int(3));
    assert_eq!(flow(d(&[0xcd, 0x80]), A), Flow::Int(0x80));
    assert_eq!(flow(d(&[0xf1]), A), Flow::Int1);
    assert_eq!(flow(d(&[0x0f, 0x0b]), A), Flow::Ud);
    assert_eq!(flow(d(&[0x0f, 0xb9, 0xc0]), A), Flow::Ud);
    assert_eq!(flow(d(&[0x0f, 0xff, 0x00]), A), Flow::Ud);
    assert_eq!(flow(d(&[0xd6]), A), Flow::Ud);
    assert_eq!(flow(d(&[0xf4]), A), Flow::Hlt);
    assert_eq!(flow(d(&[0x90]), A), Flow::Sequential);
    assert_eq!(flow(d(&[0xc5, 0xfc, 0x58, 0xc1]), A), Flow::Sequential);
}

#[test]
fn indirect_branches() {
    assert_eq!(flow(d(&[0xff, 0xd0]), A), Flow::CallIndirect(Operand::Reg(0)));
    assert_eq!(flow(d(&[0x41, 0xff, 0xd3]), A), Flow::CallIndirect(Operand::Reg(11)));
    assert_eq!(flow(d(&[0x3e, 0xff, 0xe0]), A), Flow::JumpIndirect(Operand::Reg(0)));
    assert!(d(&[0x3e, 0xff, 0xe0]).ds); // notrack
    // jmp *0x10(%rip): target read from A + 6 + 0x10.
    match flow(d(&[0xff, 0x25, 0x10, 0, 0, 0]), A) {
        Flow::JumpIndirect(Operand::Mem(m)) => {
            assert!(m.rip_relative);
            assert_eq!(m.rip_target, A + 6 + 0x10);
            assert_eq!((m.base, m.index), (NO_REG, NO_REG));
        }
        f => panic!("{f:?}"),
    }
    // call *0x10(%rax,%rbx,8)
    match flow(d(&[0xff, 0x54, 0xd8, 0x10]), A) {
        Flow::CallIndirect(Operand::Mem(m)) => {
            assert_eq!((m.base, m.index, m.scale, m.disp), (0, 3, 8, 0x10));
            assert!(!m.rip_relative);
        }
        f => panic!("{f:?}"),
    }
    // jmp *0x8(,%r14,8): no base, REX.X index.
    match flow(d(&[0x42, 0xff, 0x24, 0xf5, 8, 0, 0, 0]), A) {
        Flow::JumpIndirect(Operand::Mem(m)) => assert_eq!((m.base, m.index, m.scale, m.disp), (NO_REG, 14, 8, 8)),
        f => panic!("{f:?}"),
    }
    // jmp *(%r12): SIB with index 4 = none; base r12.
    match flow(d(&[0x41, 0xff, 0x24, 0x24]), A) {
        Flow::JumpIndirect(Operand::Mem(m)) => assert_eq!((m.base, m.index), (12, NO_REG)),
        f => panic!("{f:?}"),
    }
    // REX.X with index field 4 is r12, a real index.
    match flow(d(&[0x42, 0xff, 0x24, 0x20]), A) {
        Flow::JumpIndirect(Operand::Mem(m)) => assert_eq!((m.base, m.index, m.scale), (0, 12, 1)),
        f => panic!("{f:?}"),
    }
    // call *%fs:0x10 (absolute via SIB, FS segment)
    match flow(d(&[0x64, 0xff, 0x14, 0x25, 0x10, 0, 0, 0]), A) {
        Flow::CallIndirect(Operand::Mem(m)) => assert_eq!((m.base, m.index, m.disp, m.seg), (NO_REG, NO_REG, 0x10, 0x64)),
        f => panic!("{f:?}"),
    }
    // addr32 RIP-relative: EIP-relative, truncated to 32 bits.
    match flow(d(&[0x67, 0xff, 0x25, 0x10, 0, 0, 0]), 0x1_0000_0000) {
        Flow::JumpIndirect(Operand::Mem(m)) => assert_eq!((m.addr32, m.rip_target), (true, 0x17)),
        f => panic!("{f:?}"),
    }
    match flow(d(&[0xff, 0x18]), A) {
        Flow::CallFar(m) => assert_eq!(m.base, 0),
        f => panic!("{f:?}"),
    }
    match flow(d(&[0x48, 0xff, 0x28]), A) {
        Flow::JumpFar(m) => assert_eq!(m.base, 0),
        f => panic!("{f:?}"),
    }
}

#[test]
fn flags() {
    for b in [&[0x50u8][..], &[0x41, 0x5f], &[0x6a, 1], &[0x68, 1, 2, 3, 4], &[0x9c], &[0x9d], &[0xc3], &[0xc9], &[0xc8, 0, 0, 0], &[0xe8, 0, 0, 0, 0], &[0xff, 0xd0], &[0xff, 0x30], &[0x8f, 0x00], &[0x0f, 0xa0], &[0x0f, 0xa9], &[0x48, 0xcf], &[0xcb]] {
        assert!(writes_rsp(d(b)), "{b:02x?}");
    }
    for b in [&[0x90u8][..], &[0xe9, 0, 0, 0, 0], &[0xff, 0xe0], &[0x0f, 0x05], &[0xcd, 0x80], &[0x89, 0xe5]] {
        assert!(!writes_rsp(d(b)), "{b:02x?}");
    }
    assert!(is_rep_string(d(&[0xf3, 0xa4])));
    assert!(is_rep_string(d(&[0xf3, 0x48, 0xab])));
    assert!(is_rep_string(d(&[0xf2, 0xae])));
    assert!(!is_rep_string(d(&[0xa4])));
    assert!(!is_rep_string(d(&[0xf3, 0xc3])));
    assert!(is_endbr64(d(&[0xf3, 0x0f, 0x1e, 0xfa])));
    assert!(!is_endbr64(d(&[0xf3, 0x0f, 0x1e, 0xfb])));
    assert!(is_endbr32(d(&[0xf3, 0x0f, 0x1e, 0xfb])));
    assert!(!is_endbr64(d(&[0x0f, 0x1e, 0xfa])));
    assert!(is_nop(d(&[0x90])));
    assert!(is_nop(d(&[0x66, 0x90])));
    assert!(!is_nop(d(&[0xf3, 0x90]))); // pause
    assert!(!is_nop(d(&[0x41, 0x90]))); // xchg r8d, eax
    assert!(is_nop(d(&[0x0f, 0x1f, 0x44, 0x00, 0x00])));
    assert!(is_nop(d(&[0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0])));
    assert!(d(&[0xf0, 0x0f, 0xc1, 0x02]).lock);
}

#[test]
fn memory_access() {
    let m = |b: &[u8]| mem_access(d(b));
    assert_eq!(m(&[0x01, 0x00]), MemAccess::ReadWrite); // add [rax], eax
    assert_eq!(m(&[0x03, 0x00]), MemAccess::Read); // add eax, [rax]
    assert_eq!(m(&[0x01, 0xc0]), MemAccess::None);
    assert_eq!(m(&[0x89, 0x45, 0xf8]), MemAccess::Write);
    assert_eq!(m(&[0x8b, 0x45, 0xf8]), MemAccess::Read);
    assert_eq!(m(&[0x8d, 0x45, 0xf8]), MemAccess::AddressOnly);
    assert_eq!(m(&[0x39, 0x00]), MemAccess::Read); // cmp
    assert_eq!(m(&[0x83, 0x38, 0x01]), MemAccess::Read); // cmp [rax], 1
    assert_eq!(m(&[0x83, 0x00, 0x01]), MemAccess::ReadWrite);
    assert_eq!(m(&[0xc7, 0x00, 1, 2, 3, 4]), MemAccess::Write);
    assert_eq!(m(&[0xf6, 0x00, 1]), MemAccess::Read); // test
    assert_eq!(m(&[0xf7, 0x18]), MemAccess::ReadWrite); // neg
    assert_eq!(m(&[0xff, 0x10]), MemAccess::Read); // call [rax]
    assert_eq!(m(&[0xff, 0x00]), MemAccess::ReadWrite); // inc [rax]
    assert_eq!(m(&[0x8f, 0x00]), MemAccess::Write); // pop [rax]
    assert_eq!(m(&[0x0f, 0x1f, 0x44, 0, 0]), MemAccess::AddressOnly);
    assert_eq!(m(&[0x0f, 0x18, 0x08]), MemAccess::AddressOnly); // prefetcht0
    assert_eq!(m(&[0x0f, 0x94, 0x00]), MemAccess::Write); // sete
    assert_eq!(m(&[0x0f, 0xb1, 0x0f]), MemAccess::ReadWrite); // cmpxchg
    assert_eq!(m(&[0x0f, 0xb6, 0x00]), MemAccess::Read); // movzx
    assert_eq!(m(&[0x0f, 0x10, 0x00]), MemAccess::Unknown); // movups
    assert_eq!(m(&[0xd9, 0x00]), MemAccess::Unknown); // fld
    assert_eq!(m(&[0x0f, 0x20, 0x00]), MemAccess::None); // mov rax, cr0 (mod ignored)
    assert_eq!(memory_operand(d(&[0x0f, 0x20, 0x00]), A), None);
}
