//! Hand-built cases: every register rule kind, the CFA rules, signal
//! frames, `.eh_frame_hdr` and `.debug_frame`, every fallback, every
//! termination condition and every reply-protocol error.

mod common;

use common::*;
use ldb_cfi::consts::*;
use ldb_cfi::UnwindContext;
use ldb_unwind::x86_64::*;
use ldb_unwind::{
    run, step, Error, Frame, Outcome, Reply, Request, Sections, State, Stop, Strategy,
};

const TEXT_LO: u64 = 0x40_0000;
const TEXT_HI: u64 = 0x50_0000;
const FUNC: u64 = 0x40_1000;
const PC0: u64 = 0x40_1010;
const SP0: u64 = 0x7f_f000;
const CFA0: u64 = SP0 + 16;
const RA0: u64 = 0x40_2020;

/// def_cfa rsp+8; rip at cfa-8.
fn std_cie() -> Vec<u8> {
    vec![DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET | 16, 1]
}

/// A world with one module whose `.eh_frame` has the standard CIE and one
/// FDE for `FUNC` with `ins`; the stack holds the return address.
fn world_with(aug: &str, cie_ins: &[u8], ins: Vec<u8>) -> World {
    let eh = section(true, aug, 16, cie_ins, &[(FUNC, 0x100, ins)]);
    let mut i = info();
    i.eh_frame_addr = 0x60_0000;
    let mut w = World::default();
    w.modules.push(Module {
        lo: TEXT_LO,
        hi: TEXT_HI,
        info: Some(i),
        eh,
        ..Default::default()
    });
    w.put(CFA0 - 8, RA0);
    w
}

fn world(ins: Vec<u8>) -> World {
    world_with("zR", &std_cie(), ins)
}

fn frame0() -> Frame {
    Frame::innermost(regs(&[
        (RIP, PC0),
        (RSP, SP0),
        (RBP, 0x1111),
        (RBX, 0x2222),
        (R12, 0x3333),
        (RAX, 0x44),
    ]))
}

// cfa = rsp + 16 for the FDE
fn cfa16() -> Vec<u8> {
    vec![DW_CFA_DEF_CFA_OFFSET, 16]
}

fn with(mut a: Vec<u8>, b: &[u8]) -> Vec<u8> {
    a.extend_from_slice(b);
    a
}

#[test]
fn offset_rule_and_defaults() {
    // rbx saved at cfa-16
    let mut w = world(with(cfa16(), &[DW_CFA_OFFSET | 3, 2]));
    w.put(CFA0 - 16, 0x9999);
    let t = unwind(&w, frame0());
    let f = t.frame();
    assert_eq!(f.strategy, Strategy::CfiEhFrame);
    assert_eq!(f.regs.pc(), Some(RA0));
    assert_eq!(f.regs.sp(), Some(CFA0));
    assert_eq!(f.regs.get(RBX), Some(0x9999));
    // unspecified callee-saved: same value; caller-saved: unknown
    assert_eq!(f.regs.get(RBP), Some(0x1111));
    assert_eq!(f.regs.get(R12), Some(0x3333));
    assert_eq!(f.regs.get(R13), None, "unknown in frame 0 stays unknown");
    assert_eq!(f.regs.get(RAX), None);
    assert!(f.has_callee_cfa);
    assert_eq!(f.callee_cfa, CFA0);
    assert!(!f.pc_exact);
    // frame 0 looks up the pc itself
    assert_eq!(t.requests[0], Request::Sections { pc: PC0 });
}

#[test]
fn caller_frame_looks_up_pc_minus_one() {
    // A FDE ends exactly at RA0: the caller's lookup must use RA0 - 1.
    let mut w = world(cfa16());
    let eh = section(
        true,
        "zR",
        16,
        &std_cie(),
        &[(FUNC, 0x100, cfa16()), (RA0 - 0x20, 0x20, vec![])],
    );
    w.modules[0].eh = eh;
    let f1 = unwind(&w, frame0()).frame();
    // the second FDE uses the CIE's rules: cfa = sp + 8, RA at [sp]
    w.put(CFA0, 0x40_3000);
    let t = unwind(&w, f1);
    assert_eq!(t.requests[0], Request::Sections { pc: RA0 - 1 });
    let f2 = t.frame();
    assert_eq!(f2.regs.pc(), Some(0x40_3000));
    assert_eq!(f2.regs.sp(), Some(CFA0 + 8));
}

#[test]
fn val_offset_register_same_value_undefined_architectural() {
    let ins = with(
        cfa16(),
        &[
            DW_CFA_VAL_OFFSET,
            3,
            1, // rbx = cfa - 8
            DW_CFA_REGISTER,
            12,
            0, // r12 in rax
            DW_CFA_SAME_VALUE,
            6, // rbp same
            DW_CFA_UNDEFINED,
            14, // r14 undefined
            DW_CFA_REGISTER,
            13,
            9, // r13 in r9, unknown
        ],
    );
    let w = world(ins);
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.regs.get(RBX), Some(CFA0 - 8));
    assert_eq!(f.regs.get(R12), Some(0x44));
    assert_eq!(f.regs.get(RBP), Some(0x1111));
    assert_eq!(f.regs.get(R14), None);
    assert_eq!(f.regs.get(R13), None);
}

#[test]
fn register_rule_from_unknown_register_and_rsp_rule() {
    // rsp explicitly: val_offset 0 is the CFA anyway; give it cfa+8 instead
    let ins = with(cfa16(), &[DW_CFA_VAL_OFFSET, 7, 0x7f /* -1*-8 = +8 */]);
    let w = world(ins);
    let f = unwind(&w, frame0()).frame();
    // factor: uleb 0x7f * -8 = -1016
    assert_eq!(f.regs.sp(), Some(CFA0.wrapping_sub(1016)));
}

#[test]
fn expression_and_val_expression_rules() {
    // rbx: expression [cfa - 16] (cfa pushed; lit16; minus)
    // r12: val_expression rbx + 5 (breg3 5)
    // r13: expression using the CFA op? (DW_OP_call_frame_cfa; deref is the rule)
    let ins = with(
        cfa16(),
        &[
            DW_CFA_EXPRESSION,
            3,
            2,
            0x40,
            0x1c, // lit16 minus
            DW_CFA_VAL_EXPRESSION,
            12,
            2,
            0x73,
            5, // breg3 5
            DW_CFA_VAL_EXPRESSION,
            13,
            1,
            0x9c, // call_frame_cfa
        ],
    );
    let mut w = world(ins);
    w.put(CFA0 - 16, 0xabcd);
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.regs.get(RBX), Some(0xabcd));
    assert_eq!(f.regs.get(R12), Some(0x2222 + 5));
    assert_eq!(f.regs.get(R13), Some(CFA0));
}

#[test]
fn cfa_expression_with_memory() {
    // cfa = [rsp + 8] + 16 (like a signal frame's sigcontext pointer)
    let ins = vec![
        DW_CFA_DEF_CFA_EXPRESSION,
        4,
        0x77,
        8,
        0x06,
        0x23, /* plus_uconst */
    ]
    .into_iter()
    .chain([16u8])
    .collect::<Vec<u8>>();
    // fix length: breg7 8, deref, plus_uconst 16 = 5 bytes
    let ins = {
        let mut v = vec![DW_CFA_DEF_CFA_EXPRESSION, 5];
        v.extend_from_slice(&ins[2..]);
        v
    };
    let mut w = world(ins);
    let base = 0x7f_e000;
    w.put(SP0 + 8, base);
    w.put(base + 16 - 8, 0x40_4444);
    let t = unwind(&w, frame0());
    let f = t.frame();
    assert_eq!(f.callee_cfa, base + 16);
    assert_eq!(f.regs.pc(), Some(0x40_4444));
    assert!(t.requests.contains(&Request::Memory {
        addr: SP0 + 8,
        size: 8
    }));
}

#[test]
fn cfa_expression_unreadable_and_bad() {
    let ins = vec![DW_CFA_DEF_CFA_EXPRESSION, 3, 0x77, 8, 0x06];
    let mut w = world(ins);
    w.mem.clear();
    assert_eq!(unwind(&w, frame0()).stop(), Stop::MemoryUnreadable(SP0 + 8));
    // unknown opcode
    let w = world(vec![DW_CFA_DEF_CFA_EXPRESSION, 1, 0xff]);
    assert!(matches!(
        unwind(&w, frame0()).stop(),
        Stop::BadExpression(_)
    ));
    // a location operation in a value expression
    let w = world(vec![DW_CFA_DEF_CFA_EXPRESSION, 1, 0x50]);
    assert!(matches!(
        unwind(&w, frame0()).stop(),
        Stop::BadExpression(_)
    ));
    // register unknown in the expression
    let w = world(vec![DW_CFA_DEF_CFA_EXPRESSION, 2, 0x7d, 0]);
    assert_eq!(unwind(&w, frame0()).stop(), Stop::RegisterUnknown(13));
    // DW_OP_call_frame_cfa in the CFA expression itself
    let w = world(vec![DW_CFA_DEF_CFA_EXPRESSION, 1, 0x9c]);
    assert!(matches!(
        unwind(&w, frame0()).stop(),
        Stop::BadExpression(_)
    ));
}

#[test]
fn register_expressions_that_fail_are_unknown() {
    let ins = with(
        cfa16(),
        &[
            DW_CFA_EXPRESSION,
            3,
            1,
            0xff, // unknown op
            DW_CFA_EXPRESSION,
            12,
            2,
            0x7d,
            0, // reads r13 (unknown)
            DW_CFA_EXPRESSION,
            13,
            3,
            0x98,
            0,
            0, // call2: no unit
            DW_CFA_EXPRESSION,
            14,
            2,
            0x40,
            0x22, // cfa + 16: unreadable
        ],
    );
    let w = world(ins);
    let f = unwind(&w, frame0()).frame();
    for r in [RBX, R12, R13, R14] {
        assert_eq!(f.regs.get(r), None, "reg {r}");
    }
    assert_eq!(f.regs.pc(), Some(RA0));
}

#[test]
fn looping_expression_needs_fuel() {
    let ins = with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 15, 3, 0x2f, 0xfd, 0xff]);
    let w = world(ins);
    let mut ctx = UnwindContext::new();
    let m = &w.modules[0];
    let secs = Sections {
        eh_frame_hdr: &m.hdr,
        eh_frame: &m.eh,
        debug_frame: &m.dbg,
    };
    let st = State::new(frame0());
    let (st, _) = match step(Sections::none(), st, Reply::None, &mut ctx).unwrap() {
        Outcome::Need(s, r) => (s, r),
        o => panic!("{o:?}"),
    };
    let mut st = st;
    let mut reply = Reply::Sections(m.info.unwrap());
    // RA, then rbp..r14 rules, then r15 spins.
    let r = loop {
        match run(secs, st, reply, &mut ctx, 10_000) {
            Ok(Outcome::Need(s, Request::Memory { addr, .. })) => {
                st = s;
                reply = match w.read(addr, 8) {
                    Some(b) => Reply::Memory(u64::from_le_bytes(b.try_into().unwrap())),
                    None => Reply::Unreadable,
                };
            }
            other => break other,
        }
    };
    assert_eq!(r.unwrap_err(), Error::OutOfFuel);
}

#[test]
fn forwarded_expression_requests() {
    // r12 = val_expression: const1u 7, form_tls_address
    let ins = with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 12, 3, 0x08, 7, 0x9b]);
    let mut w = world(ins);
    let key = format!("{:?}", ldb_expr::Request::Tls { offset: 7 });
    w.forward
        .insert(key.clone(), Reply::Expr(ldb_expr::Reply::Value(0x7777)));
    let t = unwind(&w, frame0());
    assert!(t
        .requests
        .contains(&Request::Expr(ldb_expr::Request::Tls { offset: 7 })));
    assert_eq!(t.frame().regs.get(R12), Some(0x7777));
    // unanswered: unknown
    w.forward.insert(key.clone(), Reply::Unreadable);
    assert_eq!(unwind(&w, frame0()).frame().regs.get(R12), None);
    // wrong kind inside Reply::Expr: protocol error
    w.forward
        .insert(key.clone(), Reply::Expr(ldb_expr::Reply::CallBody));
    assert_eq!(
        unwind(&w, frame0()).result.unwrap_err(),
        Error::UnexpectedReply
    );
    w.forward
        .insert(key.clone(), Reply::Expr(ldb_expr::Reply::None));
    assert_eq!(
        unwind(&w, frame0()).result.unwrap_err(),
        Error::UnexpectedReply
    );
    // wrong outer kind
    w.forward.insert(key, Reply::Memory(1));
    assert_eq!(
        unwind(&w, frame0()).result.unwrap_err(),
        Error::UnexpectedReply
    );
}

#[test]
fn small_memory_reads_from_expressions() {
    // rbx = val_expression: breg7 0, deref_size 1
    let ins = with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 3, 4, 0x77, 0, 0x94, 1]);
    let mut w = world(ins);
    w.put(SP0, 0x1234_56ab);
    let t = unwind(&w, frame0());
    assert!(t.requests.contains(&Request::Memory { addr: SP0, size: 1 }));
    assert_eq!(t.frame().regs.get(RBX), Some(0xab));
}

#[test]
fn return_address_rules() {
    // undefined RA: outermost, and no memory read
    let w = world(with(cfa16(), &[DW_CFA_UNDEFINED, 16]));
    let t = unwind(&w, frame0());
    assert_eq!(t.stop(), Stop::Outermost);
    assert_eq!(t.requests.len(), 1);
    // no rule at all for the RA
    let w = world_with("zR", &[DW_CFA_DEF_CFA, 7, 8], vec![]);
    assert_eq!(unwind(&w, frame0()).stop(), Stop::Outermost);
    // RA unreadable
    let mut w = world(cfa16());
    w.mem.clear();
    assert_eq!(
        unwind(&w, frame0()).stop(),
        Stop::MemoryUnreadable(CFA0 - 8)
    );
    // RA zero
    let mut w = world(cfa16());
    w.put(CFA0 - 8, 0);
    assert_eq!(unwind(&w, frame0()).stop(), Stop::PcZero);
    // RA in a register (leaf with RA in rax, made up) and RA expression
    let w = world(with(cfa16(), &[DW_CFA_REGISTER, 16, 0]));
    assert_eq!(unwind(&w, frame0()).frame().regs.pc(), Some(0x44));
    let w = world(with(cfa16(), &[DW_CFA_REGISTER, 16, 9]));
    assert_eq!(unwind(&w, frame0()).stop(), Stop::RegisterUnknown(9));
    let w = world(with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 16, 1, 0xff]));
    assert!(matches!(
        unwind(&w, frame0()).stop(),
        Stop::BadExpression(_)
    ));
    // RA from another column (the CIE's return address register is 5 here)
    let eh = section(
        true,
        "zR",
        5,
        &[DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET | 5, 1],
        &[(FUNC, 0x100, cfa16())],
    );
    let mut w = world(cfa16());
    w.modules[0].eh = eh;
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.regs.pc(), Some(RA0));
}

#[test]
fn unreadable_saved_register_is_unknown() {
    let w = world(with(cfa16(), &[DW_CFA_OFFSET | 3, 3])); // rbx at cfa-24: not in memory
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.regs.get(RBX), None);
    assert_eq!(f.regs.pc(), Some(RA0));
}

#[test]
fn cfa_conditions() {
    // CFA register unknown
    let w = world(vec![DW_CFA_DEF_CFA, 13, 8]);
    assert_eq!(unwind(&w, frame0()).stop(), Stop::RegisterUnknown(13));
    // CFA register outside the register set
    let w = world(vec![DW_CFA_DEF_CFA, 40, 8]);
    assert_eq!(unwind(&w, frame0()).stop(), Stop::RegisterUnknown(40));
    // no CFA rule at all
    let w = world_with("zR", &[DW_CFA_OFFSET | 16, 1], vec![]);
    assert_eq!(
        unwind(&w, frame0()).stop(),
        Stop::BadCfi(ldb_cfi::Error::BadCfaRule)
    );
    // not increasing: a caller frame whose CFA is not above its callee's
    let w = world(cfa16());
    let mut f = frame0();
    f.pc_exact = false;
    f.regs = f.regs.with(RIP, PC0 + 1);
    f.has_callee_cfa = true;
    f.callee_cfa = CFA0;
    assert_eq!(unwind(&w, f).stop(), Stop::CfaNotIncreasing);
    f.callee_cfa = CFA0 - 1;
    assert_eq!(unwind(&w, f).frame().regs.pc(), Some(RA0));
    // ... but across a signal frame (pc_exact) the check is skipped
    f.callee_cfa = CFA0 + 0x1000;
    f.pc_exact = true;
    f.regs = f.regs.with(RIP, PC0);
    assert_eq!(unwind(&w, f).frame().regs.pc(), Some(RA0));
}

#[test]
fn malformed_cfi_stops() {
    let mut w = world(cfa16());
    // corrupt the FDE's instructions: an unknown opcode
    let n = w.modules[0].eh.len();
    let fde_ins = n - 4 - 2; // last two instruction bytes before the terminator
    w.modules[0].eh[fde_ins] = 0x3f;
    assert!(matches!(unwind(&w, frame0()).stop(), Stop::BadCfi(_)));
    // a bad CIE version
    let mut w = world(cfa16());
    w.modules[0].eh[8] = 9;
    assert!(matches!(unwind(&w, frame0()).stop(), Stop::BadCfi(_)));
}

#[test]
fn signal_frames() {
    // The trampoline's CIE has `S`: its caller's pc is exact.
    let w = world_with("zRS", &std_cie(), cfa16());
    let f1 = unwind(&w, frame0()).frame();
    assert!(f1.pc_exact);
    let t = unwind(&w, f1);
    assert_eq!(t.requests[0], Request::Sections { pc: RA0 });
    // a normal CIE: not exact
    let w = world(cfa16());
    assert!(!unwind(&w, frame0()).frame().pc_exact);
}

#[test]
fn eh_frame_hdr_lookup() {
    let eh = section(
        true,
        "zR",
        16,
        &std_cie(),
        &[
            (FUNC - 0x100, 0x100, vec![]),
            (FUNC, 0x100, cfa16()),
            (FUNC + 0x100, 0x100, vec![]),
        ],
    );
    let eh_addr = 0x60_0000u64;
    let offs = fde_offsets(&eh);
    let table: Vec<(u64, u64)> = [FUNC - 0x100, FUNC, FUNC + 0x100]
        .iter()
        .zip(&offs)
        .map(|(l, o)| (*l, eh_addr + *o as u64))
        .collect();
    let mut w = world(cfa16());
    w.modules[0].eh = eh.clone();
    w.modules[0].hdr = eh_frame_hdr(eh_addr, &table);
    w.modules[0].info.as_mut().unwrap().eh_frame_hdr_addr = 0x5f_0000;
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.callee_cfa, CFA0);
    // a corrupt header: falls back to the linear scan
    w.modules[0].hdr[0] = 7;
    assert_eq!(unwind(&w, frame0()).frame().callee_cfa, CFA0);
    // a header whose table points outside .eh_frame: BadCfi
    w.modules[0].hdr = eh_frame_hdr(eh_addr, &[(FUNC, eh_addr + 0x10_0000)]);
    assert!(matches!(unwind(&w, frame0()).stop(), Stop::BadCfi(_)));
}

#[test]
fn debug_frame_with_load_bias() {
    let bias = 0x40_0000u64;
    let dbg = section(false, "", 16, &std_cie(), &[(FUNC - bias, 0x100, cfa16())]);
    let mut i = info();
    i.load_bias = bias;
    let mut w = World::default();
    w.modules.push(Module {
        lo: TEXT_LO,
        hi: TEXT_HI,
        info: Some(i),
        dbg,
        ..Default::default()
    });
    w.put(CFA0 - 8, RA0);
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.strategy, Strategy::CfiDebugFrame);
    assert_eq!(f.callee_cfa, CFA0);
    assert_eq!(f.regs.pc(), Some(RA0));
    // eh_frame wins when both cover the pc
    let mut w2 = world(vec![DW_CFA_DEF_CFA_OFFSET, 24]);
    w2.modules[0].dbg = w.modules[0].dbg.clone();
    w2.modules[0].info.as_mut().unwrap().load_bias = bias;
    w2.put(SP0 + 16, RA0 + 1);
    let f = unwind(&w2, frame0()).frame();
    assert_eq!(f.strategy, Strategy::CfiEhFrame);
    assert_eq!(f.callee_cfa, SP0 + 24);
}

// --------------------------------------------------------------- fallbacks

/// No module: only the fallbacks.
fn bare() -> World {
    World::default()
}

#[test]
fn entry_point_fallback() {
    let mut w = bare();
    let mut i = info();
    i.has_function_start = true;
    i.function_start = PC0;
    w.modules.push(Module {
        lo: TEXT_LO,
        hi: TEXT_HI,
        info: Some(i),
        ..Default::default()
    });
    w.put(SP0, RA0);
    let f = unwind(&w, frame0()).frame();
    assert_eq!(f.strategy, Strategy::EntryPoint);
    assert_eq!(f.regs.pc(), Some(RA0));
    assert_eq!(f.regs.sp(), Some(SP0 + 8));
    assert_eq!(f.regs.get(RBX), Some(0x2222));
    assert_eq!(f.regs.get(RAX), None);
    // unreadable [sp]
    w.mem.clear();
    assert_eq!(unwind(&w, frame0()).stop(), Stop::MemoryUnreadable(SP0));
}

#[test]
fn return_address_at_sp_fallback() {
    let mut w = bare();
    w.put(SP0, RA0);
    // code before RA0: ... e8 rel32 (call)
    let mut code = [0x90u8; 16];
    code[11] = 0xe8;
    w.put_bytes(RA0 - 16, &code);
    let t = unwind(&w, frame0());
    let f = t.frame();
    assert_eq!(f.strategy, Strategy::ReturnAddressAtSp);
    assert!(f.strategy.is_heuristic());
    assert_eq!(f.regs.pc(), Some(RA0));
    assert_eq!(f.regs.sp(), Some(SP0 + 8));
    assert!(t.requests.contains(&Request::Code { addr: RA0 - 16 }));
    // call *%rax (ff d0)
    let mut code = [0x90u8; 16];
    code[14] = 0xff;
    code[15] = 0xd0;
    w.put_bytes(RA0 - 16, &code);
    assert_eq!(
        unwind(&w, frame0()).frame().strategy,
        Strategy::ReturnAddressAtSp
    );
}

#[test]
fn frame_pointer_fallback() {
    let mut w = bare();
    let fp = SP0 + 0x40;
    w.put(fp, fp + 0x100);
    w.put(fp + 8, RA0);
    // [sp] is no return address (no call before it)
    w.put(SP0, 0x1234_5678);
    w.put_bytes(0x1234_5678 - 16, &[0x90; 16]);
    let mut f0 = frame0();
    f0.regs = f0.regs.with(RBP, fp);
    let f = unwind(&w, f0).frame();
    assert_eq!(f.strategy, Strategy::FramePointer);
    assert_eq!(f.regs.pc(), Some(RA0));
    assert_eq!(f.regs.sp(), Some(fp + 16));
    assert_eq!(f.regs.get(RBP), Some(fp + 0x100));
    assert_eq!(f.regs.get(RBX), None);
    assert_eq!(f.callee_cfa, fp + 16);
    // the next frame continues the chain (a caller frame: fp directly)
    w.put(fp + 0x100, 0);
    w.put(fp + 0x108, RA0 + 0x10);
    let t = unwind(&w, f);
    assert_eq!(
        t.requests[1],
        Request::Memory {
            addr: fp + 0x100,
            size: 8
        }
    );
    let g = t.frame();
    assert_eq!(g.regs.get(RBP), Some(0));
    // then fp = 0: no strategy
    assert_eq!(unwind(&w, g).stop(), Stop::NoStrategy);
}

#[test]
fn frame_pointer_sanity_checks() {
    let mut w = bare();
    let mut f = frame0();
    f.pc_exact = false;
    // unaligned
    f.regs = f.regs.with(RBP, SP0 + 4);
    assert_eq!(unwind(&w, f).stop(), Stop::NoStrategy);
    // below sp
    f.regs = f.regs.with(RBP, SP0 - 8);
    assert_eq!(unwind(&w, f).stop(), Stop::NoStrategy);
    // unknown
    f.regs = f.regs.without(RBP);
    assert_eq!(unwind(&w, f).stop(), Stop::NoStrategy);
    // near the top of the address space
    f.regs = frame0().regs.without(RSP).with(RBP, u64::MAX - 7);
    assert_eq!(unwind(&w, f).stop(), Stop::NoStrategy);
    // not above the callee's CFA
    f.regs = frame0().regs.with(RBP, SP0 + 0x40);
    f.has_callee_cfa = true;
    f.callee_cfa = SP0 + 0x50;
    assert_eq!(unwind(&w, f).stop(), Stop::CfaNotIncreasing);
    // unreadable saved fp, unreadable RA, RA zero
    f.callee_cfa = SP0;
    assert_eq!(unwind(&w, f).stop(), Stop::MemoryUnreadable(SP0 + 0x40));
    w.put(SP0 + 0x40, SP0 + 0x80);
    assert_eq!(unwind(&w, f).stop(), Stop::MemoryUnreadable(SP0 + 0x48));
    w.put(SP0 + 0x48, 0);
    assert_eq!(unwind(&w, f).stop(), Stop::PcZero);
}

#[test]
fn frame_0_heuristics_in_order() {
    // [sp] unreadable: straight to the frame pointer
    let mut w = bare();
    let fp = SP0 + 0x40;
    w.put(fp, fp + 0x100);
    w.put(fp + 8, RA0);
    let mut f0 = frame0();
    f0.regs = f0.regs.with(RBP, fp);
    assert_eq!(unwind(&w, f0).frame().strategy, Strategy::FramePointer);
    // [sp] tiny: no code request
    w.put(SP0, 3);
    let t = unwind(&w, f0);
    assert!(!t.requests.iter().any(|r| matches!(r, Request::Code { .. })));
    // code unreadable
    w.put(SP0, RA0);
    assert_eq!(unwind(&w, f0).frame().strategy, Strategy::FramePointer);
    // sp unknown or unaligned: frame pointer (whose sp check passes)
    f0.regs = f0.regs.with(RSP, SP0 + 1);
    assert_eq!(unwind(&w, f0).frame().strategy, Strategy::FramePointer);
    f0.regs = f0.regs.without(RSP);
    assert_eq!(unwind(&w, f0).frame().strategy, Strategy::FramePointer);
    // the entry point heuristic with an unusable sp falls through too
    let mut i = info();
    i.has_function_start = true;
    i.function_start = PC0;
    w.modules.push(Module {
        lo: TEXT_LO,
        hi: TEXT_HI,
        info: Some(i),
        ..Default::default()
    });
    assert_eq!(unwind(&w, f0).frame().strategy, Strategy::FramePointer);
}

#[test]
fn pc_unknown() {
    let f = Frame::innermost(regs(&[(RSP, SP0)]));
    let t = unwind(&bare(), f);
    assert_eq!(t.stop(), Stop::RegisterUnknown(RIP));
    assert!(t.requests.is_empty());
}

#[test]
fn heuristic_frame_zero_ra() {
    // [sp] = 0 is below CODE_WINDOW, so the frame pointer is tried, and it
    // is missing.
    let mut w = bare();
    w.put(SP0, 0);
    let f0 = Frame::innermost(regs(&[(RIP, PC0), (RSP, SP0)]));
    assert_eq!(unwind(&w, f0).stop(), Stop::NoStrategy);
}

// ---------------------------------------------------------------- protocol

fn first_need(st: State) -> State {
    let mut ctx = UnwindContext::new();
    match step(Sections::none(), st, Reply::None, &mut ctx).unwrap() {
        Outcome::Need(s, Request::Sections { .. }) => s,
        o => panic!("{o:?}"),
    }
}

#[test]
fn protocol_errors() {
    let mut ctx = UnwindContext::new();
    let none = Sections::none();
    let st = State::new(frame0());
    assert!(!st.waiting());
    // a reply when nothing was asked
    for r in [
        Reply::Memory(1),
        Reply::NoSections,
        Reply::Unreadable,
        Reply::Code([0; 16]),
        Reply::Expr(ldb_expr::Reply::Value(1)),
        Reply::Sections(info()),
    ] {
        assert_eq!(
            step(none, st, r, &mut ctx).unwrap_err(),
            Error::UnexpectedReply
        );
    }
    let w = first_need(st);
    assert!(w.waiting());
    // no reply, or the wrong kind, for the sections request
    for r in [
        Reply::None,
        Reply::Memory(1),
        Reply::Unreadable,
        Reply::Code([0; 16]),
        Reply::Expr(ldb_expr::Reply::Value(1)),
    ] {
        assert_eq!(
            step(none, w, r, &mut ctx).unwrap_err(),
            Error::UnexpectedReply
        );
    }
    // a memory request answered wrongly
    let wd = world(cfa16());
    let m = &wd.modules[0];
    let secs = Sections {
        eh_frame_hdr: &m.hdr,
        eh_frame: &m.eh,
        debug_frame: &m.dbg,
    };
    let st = match run(secs, w, Reply::Sections(m.info.unwrap()), &mut ctx, 100).unwrap() {
        Outcome::Need(s, Request::Memory { addr, size: 8 }) => {
            assert_eq!(addr, CFA0 - 8);
            s
        }
        o => panic!("{o:?}"),
    };
    for r in [
        Reply::None,
        Reply::NoSections,
        Reply::Sections(info()),
        Reply::Code([0; 16]),
        Reply::Expr(ldb_expr::Reply::Value(1)),
    ] {
        assert_eq!(
            step(secs, st, r, &mut ctx).unwrap_err(),
            Error::UnexpectedReply
        );
    }
    // fuel
    assert_eq!(
        run(secs, st, Reply::Memory(RA0), &mut ctx, 0).unwrap_err(),
        Error::OutOfFuel
    );
    assert!(matches!(
        run(secs, st, Reply::Memory(RA0), &mut ctx, 1000).unwrap(),
        Outcome::Done(_)
    ));
}

#[test]
fn memory_wider_than_requested_is_bad_reply() {
    let ins = with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 3, 4, 0x77, 0, 0x94, 1]);
    let w = world(ins);
    let m = &w.modules[0];
    let secs = Sections {
        eh_frame_hdr: &m.hdr,
        eh_frame: &m.eh,
        debug_frame: &m.dbg,
    };
    let mut ctx = UnwindContext::new();
    let st = first_need(State::new(frame0()));
    let mut o = run(secs, st, Reply::Sections(m.info.unwrap()), &mut ctx, 100).unwrap();
    loop {
        match o {
            Outcome::Need(s, Request::Memory { addr, size: 1 }) => {
                assert_eq!(addr, SP0);
                assert_eq!(
                    step(secs, s, Reply::Memory(0x100), &mut ctx).unwrap_err(),
                    Error::BadReply
                );
                assert_eq!(
                    step(secs, s, Reply::Code([0; 16]), &mut ctx).unwrap_err(),
                    Error::UnexpectedReply
                );
                assert!(step(secs, s, Reply::Memory(0xff), &mut ctx).is_ok());
                break;
            }
            Outcome::Need(s, Request::Memory { .. }) => {
                o = run(secs, s, Reply::Memory(RA0), &mut ctx, 100).unwrap();
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn sections_changed_mid_expression() {
    let ins = with(cfa16(), &[DW_CFA_VAL_EXPRESSION, 3, 2, 0x73, 5]);
    let w = world(ins);
    let m = &w.modules[0];
    let secs = Sections {
        eh_frame_hdr: &m.hdr,
        eh_frame: &m.eh,
        debug_frame: &m.dbg,
    };
    let mut ctx = UnwindContext::new();
    let st = first_need(State::new(frame0()));
    // run until the RA read, answer it, then pass no sections
    let st = match run(secs, st, Reply::Sections(m.info.unwrap()), &mut ctx, 100).unwrap() {
        Outcome::Need(s, Request::Memory { .. }) => s,
        o => panic!("{o:?}"),
    };
    assert_eq!(
        run(Sections::none(), st, Reply::Memory(RA0), &mut ctx, 100).unwrap_err(),
        Error::SectionsChanged
    );
}

#[test]
fn code_reply_protocol() {
    let mut ctx = UnwindContext::new();
    let st = first_need(State::new(frame0()));
    let none = Sections::none();
    let st = match run(none, st, Reply::NoSections, &mut ctx, 10).unwrap() {
        Outcome::Need(s, Request::Memory { addr: SP0, size: 8 }) => s,
        o => panic!("{o:?}"),
    };
    let st = match step(none, st, Reply::Memory(RA0), &mut ctx).unwrap() {
        Outcome::Need(s, Request::Code { addr }) => {
            assert_eq!(addr, RA0 - 16);
            s
        }
        o => panic!("{o:?}"),
    };
    for r in [
        Reply::None,
        Reply::Memory(1),
        Reply::NoSections,
        Reply::Expr(ldb_expr::Reply::None),
    ] {
        assert_eq!(
            step(none, st, r, &mut ctx).unwrap_err(),
            Error::UnexpectedReply
        );
    }
}

#[test]
fn context_contents_do_not_matter() {
    // A context left over from another unwind gives the same result.
    let mut w = world(with(
        cfa16(),
        &[DW_CFA_OFFSET | 3, 2, DW_CFA_REMEMBER_STATE],
    ));
    w.put(CFA0 - 16, 0x9999);
    let a = unwind(&w, frame0()).frame();
    let mut ctx = UnwindContext::new();
    // dirty the context
    let m = &w.modules[0];
    let sec = ldb_unwind::lookup::eh_section(
        Sections {
            eh_frame_hdr: &m.hdr,
            eh_frame: &m.eh,
            debug_frame: &m.dbg,
        },
        m.info.unwrap(),
    );
    let off = fde_offsets(&m.eh)[0];
    let (fde, cie) = sec.fde_at(off).unwrap();
    sec.unwind_row(cie, fde, PC0, &mut ctx).unwrap();
    let secs = Sections {
        eh_frame_hdr: &m.hdr,
        eh_frame: &m.eh,
        debug_frame: &m.dbg,
    };
    let mut st = first_need(State::new(frame0()));
    let mut reply = Reply::Sections(m.info.unwrap());
    let b = loop {
        match run(secs, st, reply, &mut ctx, 100).unwrap() {
            Outcome::Need(s, Request::Memory { addr, .. }) => {
                st = s;
                reply = Reply::Memory(u64::from_le_bytes(
                    w.read(addr, 8).unwrap().try_into().unwrap(),
                ));
            }
            Outcome::Done(f) => break f,
            o => panic!("{o:?}"),
        }
    };
    assert_eq!(a.regs.known_mask(), b.regs.known_mask());
    for r in 0..NREGS as u64 {
        assert_eq!(a.regs.get(r), b.regs.get(r));
    }
}

#[test]
fn regs_basics() {
    let r = ldb_unwind::Regs::empty();
    assert_eq!(r.known_mask(), 0);
    let r = r.with(3, 7).with(99, 1);
    assert_eq!(r.get(3), Some(7));
    assert_eq!(r.get(99), None);
    assert!(!r.is_known(99));
    assert_eq!(r.without(3).get(3), None);
    assert_eq!(r.without(99).known_mask(), r.known_mask());
    assert_eq!(r.known_mask(), 1 << 3);
}

#[test]
fn frame_0_heuristics_apply_to_interrupted_frames() {
    // A frame below a signal frame (pc exact, not innermost) in code without
    // CFI: the return address at [sp] is tried before the frame pointer.
    let mut w = bare();
    w.put(SP0, RA0);
    let mut code = [0x90u8; 16];
    code[11] = 0xe8;
    w.put_bytes(RA0 - 16, &code);
    let mut f = frame0();
    f.has_callee_cfa = true;
    f.callee_cfa = SP0 + 0x10_0000; // the handler ran on another stack
    let g = unwind(&w, f).frame();
    assert_eq!(g.strategy, Strategy::ReturnAddressAtSp);
    assert_eq!(g.regs.pc(), Some(RA0));
    // A caller frame (pc a return address) goes to the frame pointer.
    f.pc_exact = false;
    f.callee_cfa = SP0 - 0x100;
    // (rbp = 0x1111 is not slot-aligned: rejected)
    assert_eq!(unwind(&w, f).stop(), Stop::NoStrategy);
}
