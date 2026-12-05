//! Hand-written vectors: the text of specific encodings, worked out from
//! the Intel SDM (operand order, register numbering, memory forms,
//! immediate widths, EVEX compressed displacement) and written in the GNU
//! disassembler's Intel style; and the structured operand view.

use ldb_disasm::operand::*;
use ldb_disasm::regs::*;

const A: u64 = 0x40_1000;

fn t(bytes: &[u8]) -> String {
    t_at(bytes, A)
}

fn t_at(bytes: &[u8], addr: u64) -> String {
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let r = ldb_disasm::disasm(bytes, 0, addr, &mut buf);
    assert!(!r.truncated);
    String::from_utf8(buf[..r.written].to_vec()).unwrap()
}

#[test]
fn general_registers() {
    assert_eq!(t(&[0x48, 0x89, 0xe5]), "mov    rbp,rsp");
    assert_eq!(t(&[0x89, 0xe5]), "mov    ebp,esp");
    assert_eq!(t(&[0x66, 0x89, 0xe5]), "mov    bp,sp");
    // Without REX, byte registers 4-7 are ah, ch, dh, bh; with any REX
    // they are spl, bpl, sil, dil.
    assert_eq!(t(&[0x88, 0xe0]), "mov    al,ah");
    assert_eq!(t(&[0x40, 0x88, 0xe0]), "mov    al,spl");
    assert_eq!(t(&[0x45, 0x88, 0xc8]), "mov    r8b,r9b");
    assert_eq!(t(&[0x4d, 0x89, 0xc8]), "mov    r8,r9");
    assert_eq!(t(&[0x45, 0x89, 0xc8]), "mov    r8d,r9d");
    assert_eq!(t(&[0x66, 0x45, 0x89, 0xc8]), "mov    r8w,r9w");
    // A REX prefix that changes nothing is printed.
    assert_eq!(t(&[0x40, 0xc3]), "rex ret");
    assert_eq!(t(&[0x48, 0x90]), "rex.W nop");
    assert_eq!(t(&[0x41, 0x90]), "xchg   r8d,eax");
}

#[test]
fn memory_operands() {
    assert_eq!(
        t(&[0x48, 0x8b, 0x45, 0xf8]),
        "mov    rax,QWORD PTR [rbp-0x8]"
    );
    assert_eq!(t(&[0x8b, 0x04, 0x24]), "mov    eax,DWORD PTR [rsp]");
    assert_eq!(
        t(&[0x8b, 0x44, 0x88, 0x10]),
        "mov    eax,DWORD PTR [rax+rcx*4+0x10]"
    );
    assert_eq!(
        t(&[0x8b, 0x04, 0xc5, 0x10, 0, 0, 0]),
        "mov    eax,DWORD PTR [rax*8+0x10]"
    );
    assert_eq!(
        t(&[0x8b, 0x04, 0x25, 0x10, 0, 0, 0]),
        "mov    eax,DWORD PTR ds:0x10"
    );
    assert_eq!(
        t(&[0x64, 0x48, 0x8b, 0x04, 0x25, 0x28, 0, 0, 0]),
        "mov    rax,QWORD PTR fs:0x28"
    );
    // A SIB byte whose index field says "none" while the base did not need
    // it: riz.
    assert_eq!(t(&[0x8b, 0x04, 0x20]), "mov    eax,DWORD PTR [rax+riz*1]");
    assert_eq!(
        t(&[0x42, 0x8b, 0x04, 0x20]),
        "mov    eax,DWORD PTR [rax+r12*1]"
    );
    // 8-bit displacement 0 is printed.
    assert_eq!(t(&[0x8b, 0x40, 0x00]), "mov    eax,DWORD PTR [rax+0x0]");
    // 67: 32-bit address registers.
    assert_eq!(
        t(&[0x67, 0x8b, 0x04, 0x88]),
        "mov    eax,DWORD PTR [eax+ecx*4]"
    );
    // RIP-relative: displacement as printed, absolute target in the
    // comment (next instruction 0x401007 + 0x10).
    assert_eq!(
        t(&[0x48, 0x8b, 0x05, 0x10, 0, 0, 0]),
        "mov    rax,QWORD PTR [rip+0x10]        # 0x401017"
    );
    assert_eq!(
        t(&[0x48, 0x8d, 0x05, 0xf0, 0xff, 0xff, 0xff]),
        "lea    rax,[rip+0xfffffffffffffff0]        # 0x400ff7"
    );
    assert_eq!(t(&[0x0f, 0xb6, 0x07]), "movzx  eax,BYTE PTR [rdi]");
    assert_eq!(t(&[0x48, 0x63, 0x07]), "movsxd rax,DWORD PTR [rdi]");
}

#[test]
fn immediates() {
    // imm8 sign-extended to the operand size, printed unsigned at that
    // width.
    assert_eq!(
        t(&[0x48, 0x83, 0xe4, 0xf0]),
        "and    rsp,0xfffffffffffffff0"
    );
    assert_eq!(t(&[0x83, 0xe4, 0xf0]), "and    esp,0xfffffff0");
    assert_eq!(t(&[0x66, 0x83, 0xe4, 0xf0]), "and    sp,0xfff0");
    assert_eq!(t(&[0x3c, 0xff]), "cmp    al,0xff");
    // imm32 sign-extended to 64 bits.
    assert_eq!(
        t(&[0x48, 0xc7, 0xc0, 0xff, 0xff, 0xff, 0xff]),
        "mov    rax,0xffffffffffffffff"
    );
    assert_eq!(
        t(&[0x48, 0xb8, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]),
        "movabs rax,0x1122334455667788"
    );
    assert_eq!(t(&[0x6a, 0xff]), "push   0xffffffffffffffff");
    assert_eq!(t(&[0xc8, 0x10, 0x00, 0x01]), "enter  0x10,0x1");
    assert_eq!(t(&[0xc2, 0x08, 0x00]), "ret    0x8");
    assert_eq!(t(&[0xd1, 0xe0]), "shl    eax,1");
    assert_eq!(t(&[0xd3, 0xf8]), "sar    eax,cl");
    assert_eq!(t(&[0x6b, 0xc1, 0x64]), "imul   eax,ecx,0x64");
}

#[test]
fn branches() {
    assert_eq!(t(&[0xe8, 0x00, 0x00, 0x00, 0x00]), "call   0x401005");
    assert_eq!(t(&[0xeb, 0xfe]), "jmp    0x401000");
    assert_eq!(t(&[0x0f, 0x84, 0x10, 0, 0, 0]), "je     0x401016");
    assert_eq!(t(&[0xff, 0xe0]), "jmp    rax");
    assert_eq!(t(&[0xff, 0x50, 0x08]), "call   QWORD PTR [rax+0x8]");
    assert_eq!(t(&[0x3e, 0xff, 0xe0]), "notrack jmp rax");
    assert_eq!(t(&[0xf2, 0xc3]), "bnd ret");
    assert_eq!(t(&[0xf3, 0xc3]), "repz ret");
    assert_eq!(t(&[0xe3, 0x00]), "jrcxz  0x401002");
    // The target wraps at 2^64.
    assert_eq!(t_at(&[0xeb, 0x10], u64::MAX - 1), "jmp    0x10");
}

#[test]
fn prefixes() {
    assert_eq!(
        t(&[0xf0, 0x0f, 0xb1, 0x0f]),
        "lock cmpxchg DWORD PTR [rdi],ecx"
    );
    assert_eq!(t(&[0xf3, 0x48, 0xab]), "rep stos QWORD PTR [rdi],rax");
    assert_eq!(t(&[0xf2, 0xae]), "repnz scas al,BYTE PTR [rdi]");
    assert_eq!(
        t(&[0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0]),
        "cs nop WORD PTR [rax+rax*1+0x0]"
    );
    assert_eq!(
        t(&[0x66, 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0]),
        "data16 cs nop WORD PTR [rax+rax*1+0x0]"
    );
    assert_eq!(t(&[0xf3, 0x0f, 0x1e, 0xfa]), "endbr64");
    assert_eq!(t(&[0xf2, 0x87, 0x00]), "xacquire xchg DWORD PTR [rax],eax");
    assert_eq!(
        t(&[0xf3, 0xf0, 0x01, 0x00]),
        "xrelease lock add DWORD PTR [rax],eax"
    );
}

#[test]
fn x87() {
    assert_eq!(t(&[0xdb, 0x2c, 0x24]), "fld    TBYTE PTR [rsp]");
    assert_eq!(t(&[0xdd, 0xd9]), "fstp   st(1)");
    assert_eq!(t(&[0xd8, 0xc1]), "fadd   st,st(1)");
    assert_eq!(t(&[0xde, 0xc1]), "faddp  st(1),st");
    // DC E0+i is fsubr st(i),st (Intel); DE E8+i fsubp.
    assert_eq!(t(&[0xdc, 0xe1]), "fsubr  st(1),st");
    assert_eq!(t(&[0xde, 0xe9]), "fsubp  st(1),st");
    assert_eq!(t(&[0xdf, 0xe0]), "fnstsw ax");
    assert_eq!(t(&[0xd9, 0xee]), "fldz");
}

#[test]
fn sse_and_avx() {
    assert_eq!(t(&[0x0f, 0x28, 0xc1]), "movaps xmm0,xmm1");
    assert_eq!(t(&[0xf2, 0x48, 0x0f, 0x2a, 0xc0]), "cvtsi2sd xmm0,rax");
    assert_eq!(t(&[0xf3, 0x0f, 0x7e, 0x00]), "movq   xmm0,QWORD PTR [rax]");
    assert_eq!(t(&[0x66, 0x48, 0x0f, 0x6e, 0xc0]), "movq   xmm0,rax");
    // Compare predicates become part of the mnemonic.
    assert_eq!(t(&[0x0f, 0xc2, 0xc1, 0x01]), "cmpltps xmm0,xmm1");
    assert_eq!(t(&[0x0f, 0xc2, 0xc1, 0x09]), "cmpps  xmm0,xmm1,0x9");
    assert_eq!(
        t(&[0xc5, 0xf4, 0xc2, 0xc2, 0x1e]),
        "vcmpgt_oqps ymm0,ymm1,ymm2"
    );
    assert_eq!(
        t(&[0x66, 0x0f, 0x3a, 0x44, 0xc1, 0x10]),
        "pclmullqhqdq xmm0,xmm1"
    );
    assert_eq!(
        t(&[0xc5, 0xfe, 0x6f, 0x07]),
        "vmovdqu ymm0,YMMWORD PTR [rdi]"
    );
    assert_eq!(t(&[0xc5, 0xf9, 0xef, 0xc0]), "vpxor  xmm0,xmm0,xmm0");
    assert_eq!(
        t(&[0xc4, 0xe2, 0x6d, 0x92, 0x04, 0x88]),
        "vgatherdps ymm0,DWORD PTR [rax+ymm1*4],ymm2"
    );
    // FMA4: W selects which source is the is4 register.
    assert_eq!(
        t(&[0xc4, 0xe3, 0xf1, 0x68, 0xc3, 0x20]),
        "vfmaddps xmm0,xmm1,xmm2,xmm3"
    );
    assert_eq!(t(&[0xc4, 0xe2, 0xf8, 0xf2, 0xc1]), "andn   rax,rax,rcx");
    assert_eq!(t(&[0xc5, 0xf8, 0x77]), "vzeroupper");
}

#[test]
fn avx512() {
    assert_eq!(
        t(&[0x62, 0xf1, 0xfe, 0xc9, 0x6f, 0x47, 0x01]),
        "vmovdqu64 zmm0{k1}{z},ZMMWORD PTR [rdi+0x40]"
    );
    // Broadcast: the 8-bit displacement is scaled by the element size.
    assert_eq!(
        t(&[0x62, 0xf1, 0x7c, 0x58, 0x58, 0x40, 0x01]),
        "vaddps zmm0,zmm0,DWORD BCST [rax+0x4]"
    );
    assert_eq!(
        t(&[0x62, 0xf1, 0xfd, 0x38, 0x5a, 0x40, 0x01]),
        "vcvtpd2ps xmm0,QWORD BCST [rax+0x8]{1to4}"
    );
    // Rounding control on the register form.
    assert_eq!(
        t(&[0x62, 0xf1, 0x74, 0x18, 0x58, 0xc2]),
        "vaddps zmm0,zmm1,zmm2{rn-sae}"
    );
    assert_eq!(
        t(&[0x62, 0xf1, 0x74, 0x38, 0x58, 0xc2]),
        "vaddps zmm0,zmm1,zmm2{rd-sae}"
    );
    assert_eq!(
        t(&[0x62, 0xf1, 0x74, 0x18, 0x5f, 0xc2]),
        "vmaxps zmm0,zmm1,zmm2{sae}"
    );
    // EVEX.X extends the register in ModRM.rm to zmm16-31.
    assert_eq!(
        t(&[0x62, 0xb1, 0x74, 0x48, 0x58, 0xc2]),
        "vaddps zmm0,zmm1,zmm18"
    );
    assert_eq!(
        t(&[0x62, 0xf3, 0x7d, 0x48, 0x3e, 0xc9, 0x01]),
        "vpcmpltub k1,zmm0,zmm1"
    );
    assert_eq!(
        t(&[0x62, 0xf1, 0x7c, 0x08, 0x58, 0xc2]),
        "{evex} vaddps xmm0,xmm0,xmm2"
    );
    // Masking is invalid on a gather without a mask register.
    assert_eq!(t(&[0x62, 0xf2, 0x7d, 0x48, 0x90, 0x04, 0x88]), "(bad)");
}

#[test]
fn undefined() {
    // Decodes (ldb-x86 gives a length) but nothing defines it here.
    assert_eq!(t(&[0x0f, 0x38, 0x50, 0xc0]), "(bad)");
    // Does not decode at all.
    assert_eq!(t(&[0x06]), "(bad)");
    assert_eq!(t(&[]), "(bad)");
    let mut buf = [0u8; 16];
    let r = ldb_disasm::disasm(&[0x06], 0, A, &mut buf);
    assert_eq!((r.len, r.known), (1, false));
}

#[test]
fn structured_fault_operand() {
    // mov rax, [rbx+rcx*8-0x8]: the crash report's view.
    let d = ldb_disasm::decode(&[0x48, 0x8b, 0x44, 0xcb, 0xf8], 0, A).unwrap();
    assert_eq!(d.nops, 2);
    let m = d.ops[1];
    assert_eq!(m.kind, OK_MEM);
    assert_eq!((m.base_cls, m.base), (RC_GPR64, 3));
    assert_eq!((m.index_cls, m.index, m.scale), (RC_GPR64, 1, 8));
    assert_eq!(m.disp, -8);
    assert_eq!(m.msize, MS_QWORD);
    let mut b = [0u8; 64];
    let (n, _) = ldb_disasm::put_operand_text(m, &mut b);
    assert_eq!(&b[..n], b"QWORD PTR [rbx+rcx*8-0x8]");
    let r = d.ops[0];
    assert_eq!((r.kind, r.cls, r.num), (OK_REG, RC_GPR64, 0));
    // EVEX compressed displacement: the operand carries the real offset.
    let d = ldb_disasm::decode(&[0x62, 0xf1, 0x7d, 0x48, 0xef, 0x40, 0x40], 0, A).unwrap();
    assert_eq!(d.ops[2].disp, 0x1000);
    // RIP-relative: the absolute address.
    let d = ldb_disasm::decode(&[0x48, 0x8b, 0x05, 0x10, 0, 0, 0], 0, A).unwrap();
    assert_eq!((d.ops[1].base_cls, d.ops[1].value), (RC_RIP, A + 7 + 0x10));
}

/// `src/tables.rs` is what `gen/gen.py` makes of the `.tab` files.
#[test]
fn tables_up_to_date() {
    let gen = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("gen/gen.py");
    match std::process::Command::new("python3")
        .arg(&gen)
        .arg("--check")
        .output()
    {
        Ok(o) => assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)),
        Err(_) => eprintln!("python3 missing; skipping"),
    }
}
