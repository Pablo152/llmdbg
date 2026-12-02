//! Hand-computed evaluation cases: every opcode, every error, the
//! request/reply protocol, pieces, calls and the typed stack.

#![allow(non_upper_case_globals)]

mod common;

use common::*;
use ldb_expr::consts::*;
use ldb_expr::eval::{mask, sext};
use ldb_expr::{
    op_at, run, step, Encoding, Error, Location, Op, Outcome, Piece, Reply, Request, State, Type,
    Value, STACK_SIZE,
};

fn a() -> Asm {
    Asm::new()
}

fn generic() -> Type {
    Type {
        die: 0,
        size: 8,
        encoding: 0,
    }
}

fn gval(bits: u64) -> Location {
    Location::Value(Value {
        bits,
        ty: generic(),
    })
}

/// A target with a few registers, memory, and every table filled.
fn env() -> Env {
    let mut e = Env::default();
    e.regs.insert(0, 0x1_0000_0005); // rax
    e.regs.insert(5, 0x5555); // rdi
    e.regs.insert(6, 0x7000); // rbp
    e.regs.insert(7, 0x8000); // rsp
    e.regs.insert(17, 0x4045_0000_0000_0000); // xmm0 = 42.0
    e.write(0x8000, &0x1122_3344_5566_7788u64.to_le_bytes());
    e.write(0x9000, &0x8000u64.to_le_bytes());
    e.xmem.insert((3, 0x10), 0xab);
    e.xmem.insert((3, 0x11), 0xcd);
    e.frame_base = Some(0x2000);
    e.cfa = Some(0x8010);
    e.tls_base = Some(0x7f00_0000);
    e.debug_addr = vec![0x400000, 0x401000, 0x10];
    e.object = Some(0xa000);
    e.entry_regs.insert(5, 0x77);
    e.entry_value = Some(0x99);
    e.params.insert(0x40, 3);
    e.vars.insert(0x50, 4);
    e.types.insert(0x30, (4, DW_ATE_signed));
    e.types.insert(0x31, (4, DW_ATE_unsigned));
    e.types.insert(0x32, (8, DW_ATE_signed));
    e.types.insert(0x33, (8, DW_ATE_float));
    e.types.insert(0x34, (2, DW_ATE_unsigned));
    e.types.insert(0x35, (16, DW_ATE_float));
    e.types.insert(0x36, (0, DW_ATE_signed));
    e.calls.insert(0x60, a().op(DW_OP_lit7).v());
    e.calls.insert(0x61, a().op(DW_OP_call2).u16(0x61).v()); // calls itself
    e.calls.insert(0x62, a().op(DW_OP_reg0).v()); // leaves a register location
    e.calls.insert(
        0x63,
        a().op(DW_OP_plus_uconst)
            .uleb(1)
            .op(DW_OP_call2)
            .u16(0x60)
            .op(DW_OP_plus)
            .v(),
    );
    e
}

fn v(expr: Asm) -> Result<u64, Error> {
    val(&env(), &expr.v())
}

fn l(expr: Asm) -> Result<Location, Error> {
    loc(&env(), &expr.v())
}

fn neg(x: i64) -> u64 {
    x as u64
}

#[test]
fn literals_and_constants() {
    for i in 0..32u8 {
        assert_eq!(v(a().op(DW_OP_lit0 + i)), Ok(i as u64));
    }
    assert_eq!(v(a().op(DW_OP_const1u).u8(0xff)), Ok(255));
    assert_eq!(v(a().op(DW_OP_const1s).u8(0xff)), Ok(u64::MAX));
    assert_eq!(v(a().op(DW_OP_const2u).u16(0xfffe)), Ok(0xfffe));
    assert_eq!(v(a().op(DW_OP_const2s).u16(0xfffe)), Ok(neg(-2)));
    assert_eq!(v(a().op(DW_OP_const4u).u32(0xffff_fffd)), Ok(0xffff_fffd));
    assert_eq!(v(a().op(DW_OP_const4s).u32(0xffff_fffd)), Ok(neg(-3)));
    assert_eq!(v(a().op(DW_OP_const8u).u64(u64::MAX - 3)), Ok(u64::MAX - 3));
    assert_eq!(v(a().op(DW_OP_const8s).u64(neg(-4))), Ok(neg(-4)));
    assert_eq!(
        v(a().op(DW_OP_constu).bytes(&[0xe5, 0x8e, 0x26])),
        Ok(624485)
    );
    assert_eq!(
        v(a().op(DW_OP_consts).bytes(&[0xc0, 0xbb, 0x78])),
        Ok(neg(-123456))
    );
    // DW_OP_addr, relocated by the load bias.
    let e = a().op(DW_OP_addr).u64(0x1000).v();
    assert_eq!(loc(&env(), &e), Ok(Location::Memory(0x1000)));
    assert_eq!(
        eval_loc(&env(), ENC64, 0x10, &e).unwrap().finished.location,
        Location::Memory(0x1010)
    );
    // 4-byte addresses.
    let e = a().op(DW_OP_addr).u32(0x8000_0000).v();
    assert_eq!(
        eval_loc(&env(), ENC32, 0, &e).unwrap().finished.location,
        Location::Memory(0x8000_0000)
    );
    // The bias wraps at the address size.
    assert_eq!(
        eval_loc(&env(), ENC32, 0x8000_0000, &e)
            .unwrap()
            .finished
            .location,
        Location::Memory(0)
    );
}

#[test]
fn stack_operations() {
    assert_eq!(v(a().op(DW_OP_lit5).op(DW_OP_dup).op(DW_OP_plus)), Ok(10));
    assert_eq!(v(a().op(DW_OP_lit1).op(DW_OP_lit2).op(DW_OP_drop)), Ok(1));
    assert_eq!(v(a().op(DW_OP_lit7).op(DW_OP_lit2).op(DW_OP_over)), Ok(7));
    let three = || a().op(DW_OP_lit1).op(DW_OP_lit2).op(DW_OP_lit3);
    assert_eq!(v(three().op(DW_OP_pick).u8(0)), Ok(3));
    assert_eq!(v(three().op(DW_OP_pick).u8(2)), Ok(1));
    assert_eq!(v(three().op(DW_OP_pick).u8(3)), Err(Error::StackUnderflow));
    assert_eq!(
        v(three().op(DW_OP_pick).u8(255)),
        Err(Error::StackUnderflow)
    );
    // swap: 2 - 7.
    assert_eq!(
        v(a()
            .op(DW_OP_lit7)
            .op(DW_OP_lit2)
            .op(DW_OP_swap)
            .op(DW_OP_minus)),
        Ok(neg(-5))
    );
    // rot: [1, 2, 3] -> [3, 1, 2].
    assert_eq!(v(three().op(DW_OP_rot)), Ok(2));
    assert_eq!(v(three().op(DW_OP_rot).op(DW_OP_drop)), Ok(1));
    assert_eq!(
        v(three().op(DW_OP_rot).op(DW_OP_drop).op(DW_OP_drop)),
        Ok(3)
    );
    // Underflow of every stack operation.
    for op in [DW_OP_dup, DW_OP_drop, DW_OP_swap, DW_OP_over, DW_OP_rot] {
        assert_eq!(v(a().op(op)), Err(Error::StackUnderflow), "{op:#x}");
    }
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_swap)),
        Err(Error::StackUnderflow)
    );
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_lit1).op(DW_OP_rot)),
        Err(Error::StackUnderflow)
    );
    // A value expression must leave a value.
    assert_eq!(v(a()), Err(Error::StackUnderflow));
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_drop)),
        Err(Error::StackUnderflow)
    );
    assert_eq!(v(a().op(DW_OP_nop).op(DW_OP_lit3).op(DW_OP_nop)), Ok(3));
}

#[test]
fn stack_capacity() {
    let full = Asm(vec![DW_OP_lit1; STACK_SIZE]);
    assert_eq!(v(full.clone()), Ok(1));
    assert_eq!(v(full.clone().op(DW_OP_lit2)), Err(Error::StackOverflow));
    assert_eq!(v(full.clone().op(DW_OP_dup)), Err(Error::StackOverflow));
    assert_eq!(v(full.op(DW_OP_plus).op(DW_OP_lit2)), Ok(2));
}

#[test]
fn arithmetic() {
    let bin = |x: Asm, y: Asm, op: u8| v(Asm([x.v(), y.v(), vec![op]].concat()));
    let c = |x: i64| a().op(DW_OP_consts).sleb(x);
    let u = |x: u64| a().op(DW_OP_const8u).u64(x);
    assert_eq!(bin(c(12), c(10), DW_OP_and), Ok(8));
    assert_eq!(bin(c(12), c(10), DW_OP_or), Ok(14));
    assert_eq!(bin(c(12), c(10), DW_OP_xor), Ok(6));
    assert_eq!(bin(c(3), c(5), DW_OP_minus), Ok(neg(-2)));
    assert_eq!(bin(c(6), c(7), DW_OP_mul), Ok(42));
    assert_eq!(bin(u(1 << 63), c(2), DW_OP_mul), Ok(0));
    assert_eq!(bin(u(u64::MAX), c(1), DW_OP_plus), Ok(0));
    // div is signed on the generic type.
    assert_eq!(bin(c(-7), c(2), DW_OP_div), Ok(neg(-3)));
    assert_eq!(bin(c(7), c(-2), DW_OP_div), Ok(neg(-3)));
    assert_eq!(bin(c(-7), c(-2), DW_OP_div), Ok(3));
    assert_eq!(bin(c(7), c(2), DW_OP_div), Ok(3));
    assert_eq!(bin(c(i64::MIN), c(-1), DW_OP_div), Ok(i64::MIN as u64));
    assert_eq!(bin(c(1), c(0), DW_OP_div), Err(Error::DivisionByZero));
    // mod is unsigned on the generic type: (2^64 - 8) mod 3 = 2.
    assert_eq!(bin(c(7), c(3), DW_OP_mod), Ok(1));
    assert_eq!(bin(c(-8), c(3), DW_OP_mod), Ok(2));
    assert_eq!(bin(c(1), c(0), DW_OP_mod), Err(Error::DivisionByZero));
    // Shifts, including by the width or more.
    assert_eq!(bin(c(1), c(3), DW_OP_shl), Ok(8));
    assert_eq!(bin(c(1), c(63), DW_OP_shl), Ok(1 << 63));
    assert_eq!(bin(c(1), c(64), DW_OP_shl), Ok(0));
    assert_eq!(bin(c(1), c(-1), DW_OP_shl), Ok(0));
    assert_eq!(bin(c(-1), c(60), DW_OP_shr), Ok(15));
    assert_eq!(bin(c(-1), c(64), DW_OP_shr), Ok(0));
    assert_eq!(bin(c(-16), c(2), DW_OP_shra), Ok(neg(-4)));
    assert_eq!(bin(u(1 << 63), c(4), DW_OP_shra), Ok(0xf800_0000_0000_0000));
    assert_eq!(bin(c(-1), c(64), DW_OP_shra), Ok(u64::MAX));
    assert_eq!(bin(c(16), c(70), DW_OP_shra), Ok(0));
    assert_eq!(bin(c(16), c(2), DW_OP_shra), Ok(4));
    // Unary.
    assert_eq!(v(c(-5).op(DW_OP_abs)), Ok(5));
    assert_eq!(v(c(5).op(DW_OP_abs)), Ok(5));
    assert_eq!(v(c(i64::MIN).op(DW_OP_abs)), Ok(i64::MIN as u64));
    assert_eq!(v(c(5).op(DW_OP_neg)), Ok(neg(-5)));
    assert_eq!(v(c(0).op(DW_OP_not)), Ok(u64::MAX));
    assert_eq!(v(c(1).op(DW_OP_plus_uconst).uleb(300)), Ok(301));
    assert_eq!(v(u(u64::MAX).op(DW_OP_plus_uconst).uleb(2)), Ok(1));
    for op in [DW_OP_abs, DW_OP_neg, DW_OP_not] {
        assert_eq!(v(a().op(op)), Err(Error::StackUnderflow));
    }
    assert_eq!(
        v(a().op(DW_OP_plus_uconst).uleb(1)),
        Err(Error::StackUnderflow)
    );
    for op in [
        DW_OP_and,
        DW_OP_or,
        DW_OP_xor,
        DW_OP_plus,
        DW_OP_minus,
        DW_OP_mul,
        DW_OP_div,
        DW_OP_mod,
        DW_OP_shl,
        DW_OP_shr,
        DW_OP_shra,
        DW_OP_eq,
        DW_OP_ne,
        DW_OP_lt,
        DW_OP_gt,
        DW_OP_le,
        DW_OP_ge,
    ] {
        assert_eq!(
            v(a().op(DW_OP_lit1).op(op)),
            Err(Error::StackUnderflow),
            "{op:#x}"
        );
    }
}

#[test]
fn comparisons_are_signed() {
    let cmp =
        |x: i64, y: i64, op: u8| v(a().op(DW_OP_consts).sleb(x).op(DW_OP_consts).sleb(y).op(op));
    let table = [
        (DW_OP_eq, [0, 1, 0]),
        (DW_OP_ne, [1, 0, 1]),
        (DW_OP_lt, [1, 0, 0]),
        (DW_OP_gt, [0, 0, 1]),
        (DW_OP_le, [1, 1, 0]),
        (DW_OP_ge, [0, 1, 1]),
    ];
    for (op, want) in table {
        assert_eq!(cmp(-1, 1, op), Ok(want[0]), "{op:#x} -1 1");
        assert_eq!(cmp(2, 2, op), Ok(want[1]), "{op:#x} 2 2");
        assert_eq!(cmp(1, -1, op), Ok(want[2]), "{op:#x} 1 -1");
    }
}

#[test]
fn address_size_four() {
    let v32 = |e: Asm| val_enc(&env(), ENC32, &e.v());
    assert_eq!(
        v32(a()
            .op(DW_OP_const4u)
            .u32(0xffff_ffff)
            .op(DW_OP_lit1)
            .op(DW_OP_plus)),
        Ok(0)
    );
    assert_eq!(
        v32(a()
            .op(DW_OP_const4u)
            .u32(0xffff_fff9)
            .op(DW_OP_lit2)
            .op(DW_OP_div)),
        Ok(0xffff_fffd)
    );
    assert_eq!(
        v32(a().op(DW_OP_lit1).op(DW_OP_const1u).u8(32).op(DW_OP_shl)),
        Ok(0)
    );
    assert_eq!(v32(a().op(DW_OP_consts).sleb(-1)), Ok(0xffff_ffff));
    assert_eq!(
        v32(a()
            .op(DW_OP_const4u)
            .u32(0x8000_0000)
            .op(DW_OP_lit4)
            .op(DW_OP_shra)),
        Ok(0xf800_0000)
    );
    assert_eq!(
        v32(a()
            .op(DW_OP_const4u)
            .u32(0xffff_ffff)
            .op(DW_OP_lit0)
            .op(DW_OP_lt)),
        Ok(1)
    );
    // deref reads 4 bytes.
    let r = drive(
        &env(),
        &a().op(DW_OP_breg7).sleb(0).op(DW_OP_deref).v(),
        State::value(ENC32, 0).unwrap(),
    )
    .unwrap();
    assert_eq!(
        r.requests[1],
        Request::Memory {
            addr: 0x8000,
            size: 4
        }
    );
    assert_eq!(
        r.finished.location,
        Location::Value(Value {
            bits: 0x5566_7788,
            ty: Type {
                die: 0,
                size: 4,
                encoding: 0
            }
        })
    );
}

#[test]
fn branches() {
    // litC; bra +4; lit5; skip +1; lit6
    let prog = |c: u8| {
        a().op(DW_OP_lit0 + c)
            .op(DW_OP_bra)
            .i16(4)
            .op(DW_OP_lit5)
            .op(DW_OP_skip)
            .i16(1)
            .op(DW_OP_lit6)
    };
    assert_eq!(v(prog(1)), Ok(6));
    assert_eq!(v(prog(0)), Ok(5));
    // A counting loop: 3 -> 0 through a backward branch.
    let e = a()
        .op(DW_OP_lit3)
        .op(DW_OP_lit1)
        .op(DW_OP_minus)
        .op(DW_OP_dup)
        .op(DW_OP_bra)
        .i16(-6);
    let r = drive(&env(), &e.v(), State::value(ENC64, 0).unwrap()).unwrap();
    assert_eq!(r.finished.location, gval(0));
    assert_eq!(r.steps, 1 + 3 * 4 + 1);
    // Branch to exactly the end is allowed; one past is not.
    assert_eq!(v(a().op(DW_OP_lit1).op(DW_OP_skip).i16(0)), Ok(1));
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_skip).i16(1)),
        Err(Error::BadBranch)
    );
    assert_eq!(v(a().op(DW_OP_skip).i16(-4)), Err(Error::BadBranch));
    assert_eq!(v(a().op(DW_OP_skip).i16(i16::MIN)), Err(Error::BadBranch));
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_skip).i16(i16::MAX)),
        Err(Error::BadBranch)
    );
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_bra).i16(9)),
        Err(Error::BadBranch)
    );
    // Not taken: the bad target is never checked.
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_lit0).op(DW_OP_bra).i16(9)),
        Ok(1)
    );
    assert_eq!(v(a().op(DW_OP_bra).i16(0)), Err(Error::StackUnderflow));
    // skip -3 loops forever: run stops on fuel.
    let e = a().op(DW_OP_skip).i16(-3).v();
    let st = State::value(ENC64, 0).unwrap();
    assert!(matches!(
        run(&e, st, Reply::None, 1000),
        Err(Error::OutOfFuel)
    ));
    assert!(matches!(run(&e, st, Reply::None, 0), Err(Error::OutOfFuel)));
}

#[test]
fn registers_and_bases() {
    let e = env();
    assert_eq!(l(a().op(DW_OP_reg5)), Ok(Location::Register(5)));
    assert_eq!(l(a().op(DW_OP_reg31)), Ok(Location::Register(31)));
    assert_eq!(l(a().op(DW_OP_regx).uleb(17)), Ok(Location::Register(17)));
    assert_eq!(
        l(a().op(DW_OP_breg7).sleb(-8)),
        Ok(Location::Memory(0x7ff8))
    );
    assert_eq!(
        l(a().op(DW_OP_bregx).uleb(6).sleb(16)),
        Ok(Location::Memory(0x7010))
    );
    assert_eq!(
        l(a().op(DW_OP_fbreg).sleb(-20)),
        Ok(Location::Memory(0x2000 - 20))
    );
    assert_eq!(
        l(a().op(DW_OP_call_frame_cfa)),
        Ok(Location::Memory(0x8010))
    );
    assert_eq!(
        l(a()
            .op(DW_OP_push_object_address)
            .op(DW_OP_lit8)
            .op(DW_OP_plus)),
        Ok(Location::Memory(0xa008))
    );
    // The value of a register used as an address, wrapping.
    assert_eq!(v(a().op(DW_OP_breg0).sleb(-6)), Ok(0xffff_ffff));
    // Requests are what they should be.
    let r = eval_loc(&e, ENC64, 0, &a().op(DW_OP_breg31).sleb(0).v());
    assert_eq!(r.unwrap_err(), Error::Unavailable);
    let r = eval_loc(
        &e,
        ENC64,
        0,
        &a().op(DW_OP_bregx)
            .uleb(6)
            .sleb(0)
            .op(DW_OP_fbreg)
            .sleb(0)
            .op(DW_OP_plus)
            .v(),
    )
    .unwrap();
    assert_eq!(
        r.requests,
        vec![Request::Register { reg: 6 }, Request::FrameBase]
    );
    // Empty expression: optimised out.
    assert_eq!(l(a()), Ok(Location::Empty));
}

#[test]
fn memory() {
    assert_eq!(
        v(a().op(DW_OP_breg7).sleb(0).op(DW_OP_deref)),
        Ok(0x1122_3344_5566_7788)
    );
    assert_eq!(
        v(a().op(DW_OP_breg7).sleb(0).op(DW_OP_deref_size).u8(2)),
        Ok(0x7788)
    );
    assert_eq!(
        v(a().op(DW_OP_breg7).sleb(1).op(DW_OP_deref_size).u8(1)),
        Ok(0x77)
    );
    // Double indirection.
    assert_eq!(
        l(a().op(DW_OP_const2u).u16(0x9000).op(DW_OP_deref)),
        Ok(Location::Memory(0x8000))
    );
    assert_eq!(
        v(a().op(DW_OP_lit0).op(DW_OP_deref_size).u8(0)),
        Err(Error::BadSize)
    );
    assert_eq!(
        v(a().op(DW_OP_lit0).op(DW_OP_deref_size).u8(9)),
        Err(Error::BadSize)
    );
    assert_eq!(
        v(a().op(DW_OP_lit0).op(DW_OP_deref)),
        Err(Error::Unavailable)
    );
    assert_eq!(v(a().op(DW_OP_deref)), Err(Error::StackUnderflow));
    // xderef: address on top, space below.
    let x = || a().op(DW_OP_lit3).op(DW_OP_lit16);
    assert_eq!(v(x().op(DW_OP_xderef_size).u8(2)), Ok(0xcdab));
    assert_eq!(v(x().op(DW_OP_xderef_size).u8(0)), Err(Error::BadSize));
    assert_eq!(v(x().op(DW_OP_xderef)), Err(Error::Unavailable));
    let r = drive(
        &env(),
        &x().op(DW_OP_xderef).v(),
        State::value(ENC64, 0).unwrap(),
    );
    assert_eq!(r.unwrap_err(), Error::Unavailable);
    let st = State::value(ENC64, 0).unwrap();
    let e = x().op(DW_OP_xderef).v();
    let mut s = st;
    for _ in 0..2 {
        s = match step(&e, s, Reply::None).unwrap() {
            Outcome::Continue(s) => s,
            o => panic!("{o:?}"),
        };
    }
    match step(&e, s, Reply::None).unwrap() {
        Outcome::Need(_, r) => assert_eq!(
            r,
            Request::XMemory {
                space: 3,
                addr: 16,
                size: 8
            }
        ),
        o => panic!("{o:?}"),
    }
    assert_eq!(
        v(a().op(DW_OP_lit3).op(DW_OP_xderef)),
        Err(Error::StackUnderflow)
    );
}

#[test]
fn tls_addr_index_and_refs() {
    let tls = 0x7f00_0000u64;
    assert_eq!(
        l(a().op(DW_OP_lit16).op(DW_OP_form_tls_address)),
        Ok(Location::Memory(tls + 16))
    );
    assert_eq!(
        l(a().op(DW_OP_lit16).op(DW_OP_GNU_push_tls_address)),
        Ok(Location::Memory(tls + 16))
    );
    assert_eq!(
        l(a().op(DW_OP_form_tls_address)),
        Err(Error::StackUnderflow)
    );
    // addrx gets the load bias, constx does not.
    let run_b = |e: Asm| eval_loc(&env(), ENC64, 0x1000, &e.v()).map(|r| r.finished.location);
    assert_eq!(
        run_b(a().op(DW_OP_addrx).uleb(1)),
        Ok(Location::Memory(0x402000))
    );
    assert_eq!(
        run_b(a().op(DW_OP_GNU_addr_index).uleb(0)),
        Ok(Location::Memory(0x401000))
    );
    assert_eq!(
        run_b(a().op(DW_OP_constx).uleb(2).op(DW_OP_form_tls_address)),
        Ok(Location::Memory(tls + 0x10))
    );
    assert_eq!(
        run_b(a().op(DW_OP_GNU_const_index).uleb(2)),
        Ok(Location::Memory(0x10))
    );
    assert_eq!(run_b(a().op(DW_OP_addrx).uleb(9)), Err(Error::Unavailable));
    assert_eq!(v(a().op(DW_OP_GNU_parameter_ref).u32(0x40)), Ok(3));
    assert_eq!(v(a().op(DW_OP_GNU_variable_value).u32(0x50)), Ok(4));
    assert_eq!(
        v(a().op(DW_OP_GNU_variable_value).u32(0x51)),
        Err(Error::Unavailable)
    );
    // GNU_encoded_addr with an absolute pointer acts as DW_OP_addr.
    assert_eq!(
        l(a()
            .op(DW_OP_GNU_encoded_addr)
            .u8(DW_EH_PE_absptr)
            .u64(0x1234)),
        Ok(Location::Memory(0x1234))
    );
    assert_eq!(
        l(a()
            .op(DW_OP_GNU_encoded_addr)
            .u8(DW_EH_PE_udata4)
            .u32(0x1234)),
        Err(Error::Unsupported(DW_OP_GNU_encoded_addr))
    );
}

#[test]
fn entry_values() {
    let r = eval_loc(
        &env(),
        ENC64,
        0,
        &a().op(DW_OP_entry_value)
            .uleb(1)
            .op(DW_OP_reg5)
            .op(DW_OP_stack_value)
            .v(),
    )
    .unwrap();
    assert_eq!(r.requests, vec![Request::EntryRegister { reg: 5 }]);
    assert_eq!(r.finished.location, gval(0x77));
    let r = eval_loc(
        &env(),
        ENC64,
        0,
        &a().op(DW_OP_GNU_entry_value)
            .uleb(2)
            .op(DW_OP_regx)
            .uleb(5)
            .op(DW_OP_stack_value)
            .v(),
    )
    .unwrap();
    assert_eq!(r.requests, vec![Request::EntryRegister { reg: 5 }]);
    // Anything else is a general request with the block's position.
    let e = a()
        .op(DW_OP_entry_value)
        .uleb(2)
        .op(DW_OP_breg5)
        .sleb(0)
        .op(DW_OP_stack_value)
        .v();
    let r = eval_loc(&env(), ENC64, 0, &e).unwrap();
    assert_eq!(r.requests, vec![Request::EntryValue { off: 2, len: 2 }]);
    assert_eq!(r.finished.location, gval(0x99));
    let e = a()
        .op(DW_OP_entry_value)
        .uleb(2)
        .op(DW_OP_reg5)
        .op(DW_OP_nop)
        .v();
    assert_eq!(
        eval_loc(&env(), ENC64, 0, &e).unwrap().requests,
        vec![Request::EntryValue { off: 2, len: 2 }]
    );
    assert_eq!(l(a().op(DW_OP_entry_value).uleb(0)), Err(Error::BadSize));
    assert_eq!(
        l(a().op(DW_OP_entry_value).uleb(3).op(DW_OP_reg5)),
        Err(Error::Truncated)
    );
    let mut e2 = env();
    e2.entry_regs.clear();
    assert_eq!(
        loc(&e2, &a().op(DW_OP_entry_value).uleb(1).op(DW_OP_reg5).v()),
        Err(Error::Unavailable)
    );
}

#[test]
fn implicit_locations() {
    assert_eq!(l(a().op(DW_OP_lit5).op(DW_OP_stack_value)), Ok(gval(5)));
    assert_eq!(l(a().op(DW_OP_stack_value)), Err(Error::StackUnderflow));
    assert_eq!(
        l(a().op(DW_OP_implicit_value).uleb(3).bytes(&[1, 2, 3])),
        Ok(Location::Bytes(2, 3))
    );
    assert_eq!(
        l(a().op(DW_OP_implicit_value).uleb(4).bytes(&[1, 2, 3])),
        Err(Error::Truncated)
    );
    assert_eq!(
        l(a().op(DW_OP_implicit_value).uleb(0)),
        Ok(Location::Bytes(2, 0))
    );
    assert_eq!(
        l(a().op(DW_OP_implicit_pointer).u32(0x1234).sleb(8)),
        Ok(Location::ImplicitPointer(0x1234, 8))
    );
    assert_eq!(
        l(a().op(DW_OP_GNU_implicit_pointer).u32(0x1234).sleb(-1)),
        Ok(Location::ImplicitPointer(0x1234, -1))
    );
    // DWARF 2: references are address-sized.
    let enc2 = Encoding {
        version: 2,
        ..ENC64
    };
    let e = a().op(DW_OP_GNU_implicit_pointer).u64(0x1234).sleb(0).v();
    assert_eq!(
        eval_loc(&env(), enc2, 0, &e).unwrap().finished.location,
        Location::ImplicitPointer(0x1234, 0)
    );
    // DWARF 64.
    let enc8 = Encoding {
        offset_size: 8,
        ..ENC64
    };
    assert_eq!(
        eval_loc(&env(), enc8, 0, &e).unwrap().finished.location,
        Location::ImplicitPointer(0x1234, 0)
    );
    // GNU_uninit marks the result.
    let r = eval_loc(
        &env(),
        ENC64,
        0,
        &a().op(DW_OP_reg0).op(DW_OP_GNU_uninit).v(),
    )
    .unwrap();
    assert_eq!(r.finished.location, Location::Register(0));
    assert!(r.finished.uninit);
    let r = eval_loc(&env(), ENC64, 0, &a().op(DW_OP_reg0).v()).unwrap();
    assert!(!r.finished.uninit);
}

#[test]
fn location_ops_must_end_or_be_followed_by_a_piece() {
    for first in [
        a().op(DW_OP_reg0),
        a().op(DW_OP_regx).uleb(1),
        a().op(DW_OP_lit1).op(DW_OP_stack_value),
        a().op(DW_OP_implicit_value).uleb(1).u8(0),
        a().op(DW_OP_implicit_pointer).u32(1).sleb(0),
    ] {
        assert_eq!(l(first.clone().op(DW_OP_lit1)), Err(Error::BadLocation));
        assert_eq!(l(first.clone().op(DW_OP_nop)), Err(Error::BadLocation));
        assert!(l(first.clone().op(DW_OP_piece).uleb(1)).is_ok());
        // In a value expression they are errors outright.
        assert_eq!(v(first), Err(Error::BadLocation));
    }
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_piece).uleb(1)),
        Err(Error::BadLocation)
    );
    assert_eq!(
        v(a().op(DW_OP_lit1).op(DW_OP_bit_piece).uleb(1).uleb(0)),
        Err(Error::BadLocation)
    );
}

fn pieces(e: Asm) -> Result<(Location, Vec<Piece>), Error> {
    let r = eval_loc(&env(), ENC64, 0, &e.v())?;
    Ok((r.finished.location, r.pieces))
}

fn pc(location: Location, bytes: u64) -> Piece {
    Piece {
        location,
        size_bits: bytes * 8,
        offset_bits: 0,
    }
}

#[test]
fn composite_locations() {
    let (fin, ps) = pieces(
        a().op(DW_OP_reg0)
            .op(DW_OP_piece)
            .uleb(4)
            .op(DW_OP_reg1)
            .op(DW_OP_piece)
            .uleb(4),
    )
    .unwrap();
    assert_eq!(fin, Location::Pieces(2));
    assert_eq!(
        ps,
        vec![pc(Location::Register(0), 4), pc(Location::Register(1), 4)]
    );
    // Memory, empty, stack value, implicit value and implicit pointer pieces.
    let e = a()
        .op(DW_OP_breg7)
        .sleb(8)
        .op(DW_OP_piece)
        .uleb(8)
        .op(DW_OP_piece)
        .uleb(2)
        .op(DW_OP_lit5)
        .op(DW_OP_stack_value)
        .op(DW_OP_piece)
        .uleb(1)
        .op(DW_OP_implicit_value)
        .uleb(1)
        .u8(9)
        .op(DW_OP_piece)
        .uleb(1)
        .op(DW_OP_implicit_pointer)
        .u32(0x44)
        .sleb(0)
        .op(DW_OP_piece)
        .uleb(8);
    let (fin, ps) = pieces(e).unwrap();
    assert_eq!(fin, Location::Pieces(5));
    assert_eq!(
        ps,
        vec![
            pc(Location::Memory(0x8008), 8),
            pc(Location::Empty, 2),
            pc(gval(5), 1),
            pc(Location::Bytes(12, 1), 1),
            pc(Location::ImplicitPointer(0x44, 0), 8),
        ]
    );
    // bit_piece.
    let (fin, ps) = pieces(
        a().op(DW_OP_reg3)
            .op(DW_OP_bit_piece)
            .uleb(3)
            .uleb(5)
            .op(DW_OP_bit_piece)
            .uleb(5)
            .uleb(0),
    )
    .unwrap();
    assert_eq!(fin, Location::Pieces(2));
    assert_eq!(
        ps,
        vec![
            Piece {
                location: Location::Register(3),
                size_bits: 3,
                offset_bits: 5
            },
            Piece {
                location: Location::Empty,
                size_bits: 5,
                offset_bits: 0
            },
        ]
    );
    // Missing final piece, or leftovers after the last piece.
    assert_eq!(
        pieces(a().op(DW_OP_reg0).op(DW_OP_piece).uleb(4).op(DW_OP_reg1)),
        Err(Error::BadLocation)
    );
    assert_eq!(
        pieces(a().op(DW_OP_reg0).op(DW_OP_piece).uleb(4).op(DW_OP_lit1)),
        Err(Error::BadLocation)
    );
    assert_eq!(
        pieces(a().op(DW_OP_piece).uleb(u64::MAX)),
        Err(Error::BadSize)
    );
    assert_eq!(
        pieces(a().op(DW_OP_stack_value).op(DW_OP_piece).uleb(1)),
        Err(Error::StackUnderflow)
    );
}

#[test]
fn calls() {
    // The callee pushes 7; the caller adds 1.
    assert_eq!(
        v(a().op(DW_OP_call2).u16(0x60).op(DW_OP_lit1).op(DW_OP_plus)),
        Ok(8)
    );
    assert_eq!(v(a().op(DW_OP_call4).u32(0x60)), Ok(7));
    assert_eq!(v(a().op(DW_OP_call_ref).u32(0x60)), Ok(7));
    // Nested: 0x63 = plus_uconst 1, call 0x60, plus.
    assert_eq!(
        v(a()
            .op(DW_OP_lit2)
            .op(DW_OP_call2)
            .u16(0x63)
            .op(DW_OP_lit1)
            .op(DW_OP_plus)),
        Ok(2 + 1 + 7 + 1)
    );
    // No location: no-op.
    assert_eq!(v(a().op(DW_OP_lit1).op(DW_OP_call2).u16(0x99)), Ok(1));
    // Unbounded recursion.
    assert_eq!(v(a().op(DW_OP_call2).u16(0x61)), Err(Error::CallDepth));
    // A callee may not leave a register location.
    assert_eq!(l(a().op(DW_OP_call2).u16(0x62)), Err(Error::BadLocation));
    let r = eval_loc(&env(), ENC64, 0, &a().op(DW_OP_call2).u16(0x60).v()).unwrap();
    assert_eq!(r.requests, vec![Request::CallUnit { die: 0x60 }]);
    let r = eval_loc(&env(), ENC64, 0, &a().op(DW_OP_call_ref).u32(0x60).v()).unwrap();
    assert_eq!(r.requests, vec![Request::CallRef { die: 0x60 }]);
    assert_eq!(r.finished.location, Location::Memory(7));
}

fn typed(e: Asm) -> Result<Value, Error> {
    let r = drive(&env(), &e.v(), State::value(ENC64, 0)?)?;
    match r.finished.location {
        Location::Value(v) => Ok(v),
        o => panic!("{o:?}"),
    }
}

fn ty(die: u64, size: u8, encoding: u8) -> Type {
    Type {
        die,
        size,
        encoding,
    }
}

#[test]
fn typed_stack() {
    let s4 = ty(0x30, 4, DW_ATE_signed);
    let u4 = ty(0x31, 4, DW_ATE_unsigned);
    let s8 = ty(0x32, 8, DW_ATE_signed);
    let f8 = ty(0x33, 8, DW_ATE_float);
    let c4 = |die: u64, x: u32| a().op(DW_OP_const_type).uleb(die).u8(4).u32(x);
    assert_eq!(
        typed(c4(0x30, 0xffff_fff9)),
        Ok(Value {
            bits: 0xffff_fff9,
            ty: s4
        })
    );
    assert_eq!(
        typed(a().op(DW_OP_GNU_const_type).uleb(0x31).u8(4).u32(7)),
        Ok(Value { bits: 7, ty: u4 })
    );
    // Signed and unsigned division on 32 bits.
    assert_eq!(
        typed(c4(0x30, 0xffff_fff9).bytes(&c4(0x30, 2).v()).op(DW_OP_div)),
        Ok(Value {
            bits: 0xffff_fffd,
            ty: s4
        })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_fff9).bytes(&c4(0x31, 2).v()).op(DW_OP_div)),
        Ok(Value {
            bits: 0x7fff_fffc,
            ty: u4
        })
    );
    assert_eq!(
        typed(c4(0x30, 0xffff_fff9).bytes(&c4(0x30, 2).v()).op(DW_OP_mod)),
        Ok(Value {
            bits: 0xffff_ffff,
            ty: s4
        })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_ffff).bytes(&c4(0x31, 1).v()).op(DW_OP_plus)),
        Ok(Value { bits: 0, ty: u4 })
    );
    // shr is logical within the type, shra arithmetic.
    assert_eq!(
        typed(c4(0x30, 0xffff_fff0).bytes(&c4(0x30, 2).v()).op(DW_OP_shr)),
        Ok(Value {
            bits: 0x3fff_fffc,
            ty: s4
        })
    );
    assert_eq!(
        typed(c4(0x30, 0xffff_fff0).bytes(&c4(0x30, 2).v()).op(DW_OP_shra)),
        Ok(Value {
            bits: 0xffff_fffc,
            ty: s4
        })
    );
    assert_eq!(
        typed(c4(0x31, 1).bytes(&c4(0x31, 32).v()).op(DW_OP_shl)),
        Ok(Value { bits: 0, ty: u4 })
    );
    assert_eq!(
        typed(c4(0x31, 0x8000_0000).bytes(&c4(0x31, 1).v()).op(DW_OP_shra)),
        Ok(Value {
            bits: 0xc000_0000,
            ty: u4
        })
    );
    // Comparisons by the type's signedness, result generic.
    assert_eq!(
        typed(c4(0x30, 0xffff_ffff).bytes(&c4(0x30, 1).v()).op(DW_OP_lt)),
        Ok(Value {
            bits: 1,
            ty: generic()
        })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_ffff).bytes(&c4(0x31, 1).v()).op(DW_OP_lt)),
        Ok(Value {
            bits: 0,
            ty: generic()
        })
    );
    // abs/neg/not stay in the type.
    assert_eq!(
        typed(c4(0x30, 0xffff_fffb).op(DW_OP_abs)),
        Ok(Value { bits: 5, ty: s4 })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_fffb).op(DW_OP_abs)),
        Ok(Value {
            bits: 0xffff_fffb,
            ty: u4
        })
    );
    assert_eq!(
        typed(c4(0x31, 5).op(DW_OP_neg)),
        Ok(Value {
            bits: 0xffff_fffb,
            ty: u4
        })
    );
    assert_eq!(
        typed(c4(0x31, 0).op(DW_OP_not)),
        Ok(Value {
            bits: 0xffff_ffff,
            ty: u4
        })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_ffff).op(DW_OP_plus_uconst).uleb(2)),
        Ok(Value { bits: 1, ty: u4 })
    );
    // Mixed types.
    assert_eq!(
        typed(c4(0x30, 1).op(DW_OP_lit1).op(DW_OP_plus)),
        Err(Error::TypeMismatch)
    );
    assert_eq!(
        typed(c4(0x30, 1).bytes(&c4(0x31, 1).v()).op(DW_OP_eq)),
        Err(Error::TypeMismatch)
    );
    // convert: sign- or zero-extend from the source, truncate to the target.
    assert_eq!(
        typed(c4(0x30, 0xffff_ffff).op(DW_OP_convert).uleb(0x32)),
        Ok(Value {
            bits: u64::MAX,
            ty: s8
        })
    );
    assert_eq!(
        typed(c4(0x31, 0xffff_ffff).op(DW_OP_convert).uleb(0x32)),
        Ok(Value {
            bits: 0xffff_ffff,
            ty: s8
        })
    );
    assert_eq!(
        typed(c4(0x30, 0xffff_ffff).op(DW_OP_GNU_convert).uleb(0)),
        Ok(Value {
            bits: u64::MAX,
            ty: generic()
        })
    );
    assert_eq!(
        typed(a().op(DW_OP_consts).sleb(-1).op(DW_OP_convert).uleb(0x34)),
        Ok(Value {
            bits: 0xffff,
            ty: ty(0x34, 2, DW_ATE_unsigned)
        })
    );
    assert_eq!(
        typed(a().op(DW_OP_consts).sleb(-1).op(DW_OP_convert).uleb(0x33)),
        Err(Error::Unsupported(DW_OP_convert))
    );
    assert_eq!(
        typed(a().op(DW_OP_convert).uleb(0x32)),
        Err(Error::StackUnderflow)
    );
    assert_eq!(
        typed(a().op(DW_OP_convert).uleb(0)),
        Err(Error::StackUnderflow)
    );
    // reinterpret: same bits, same size.
    assert_eq!(
        typed(c4(0x30, 0xffff_fff0).op(DW_OP_reinterpret).uleb(0x31)),
        Ok(Value {
            bits: 0xffff_fff0,
            ty: u4
        })
    );
    assert_eq!(
        typed(c4(0x30, 1).op(DW_OP_GNU_reinterpret).uleb(0x32)),
        Err(Error::BadSize)
    );
    assert_eq!(
        typed(a().op(DW_OP_lit1).op(DW_OP_reinterpret).uleb(0x33)),
        Ok(Value { bits: 1, ty: f8 })
    );
    assert_eq!(
        typed(a().op(DW_OP_lit1).op(DW_OP_reinterpret).uleb(0)),
        Ok(Value {
            bits: 1,
            ty: generic()
        })
    );
    assert_eq!(
        typed(c4(0x30, 1).op(DW_OP_reinterpret).uleb(0)),
        Err(Error::BadSize)
    );
    // regval_type masks the register to the type.
    assert_eq!(
        typed(a().op(DW_OP_regval_type).uleb(0).uleb(0x31)),
        Ok(Value { bits: 5, ty: u4 })
    );
    assert_eq!(
        typed(a().op(DW_OP_GNU_regval_type).uleb(17).uleb(0x33)),
        Ok(Value {
            bits: 0x4045_0000_0000_0000,
            ty: f8
        })
    );
    assert_eq!(
        typed(a().op(DW_OP_regval_type).uleb(0).uleb(0)),
        Ok(Value {
            bits: 0x1_0000_0005,
            ty: generic()
        })
    );
    // Floating point can be held but not computed with.
    let f = || a().op(DW_OP_regval_type).uleb(17).uleb(0x33);
    assert_eq!(
        typed(f().bytes(&f().v()).op(DW_OP_plus)),
        Err(Error::Unsupported(DW_OP_plus))
    );
    assert_eq!(typed(f().op(DW_OP_neg)), Err(Error::Unsupported(DW_OP_neg)));
    assert_eq!(
        typed(f().bytes(&f().v()).op(DW_OP_lt)),
        Err(Error::Unsupported(DW_OP_lt))
    );
    assert_eq!(
        typed(f().op(DW_OP_convert).uleb(0x32)),
        Err(Error::Unsupported(DW_OP_convert))
    );
    assert_eq!(typed(f().op(DW_OP_deref)), Err(Error::BadType));
    // deref_type.
    let d = |n: u8, die: u64| {
        a().op(DW_OP_breg7)
            .sleb(0)
            .op(DW_OP_deref_type)
            .u8(n)
            .uleb(die)
    };
    assert_eq!(
        typed(d(4, 0x30)),
        Ok(Value {
            bits: 0x5566_7788,
            ty: s4
        })
    );
    assert_eq!(
        typed(
            a().op(DW_OP_breg7)
                .sleb(0)
                .op(DW_OP_GNU_deref_type)
                .u8(2)
                .uleb(0x30)
        ),
        Ok(Value {
            bits: 0x7788,
            ty: s4
        })
    );
    assert_eq!(
        typed(d(8, 0)),
        Ok(Value {
            bits: 0x1122_3344_5566_7788,
            ty: generic()
        })
    );
    assert_eq!(typed(d(8, 0x30)), Err(Error::BadSize));
    assert_eq!(typed(d(0, 0x30)), Err(Error::BadSize));
    assert_eq!(
        typed(d(16, 0x35)),
        Err(Error::Unsupported(DW_OP_deref_type))
    );
    assert_eq!(
        typed(
            a().op(DW_OP_lit3)
                .op(DW_OP_lit16)
                .op(DW_OP_xderef_type)
                .u8(2)
                .uleb(0x34)
        ),
        Ok(Value {
            bits: 0xcdab,
            ty: ty(0x34, 2, DW_ATE_unsigned)
        })
    );
    assert_eq!(
        typed(
            a().op(DW_OP_lit3)
                .op(DW_OP_lit16)
                .op(DW_OP_xderef_type)
                .u8(1)
                .uleb(0)
        ),
        Ok(Value {
            bits: 0xab,
            ty: generic()
        })
    );
    // Base types the evaluator cannot use.
    assert_eq!(
        typed(a().op(DW_OP_regval_type).uleb(0).uleb(0x35)),
        Err(Error::Unsupported(DW_OP_regval_type))
    );
    assert_eq!(
        typed(a().op(DW_OP_regval_type).uleb(0).uleb(0x36)),
        Err(Error::BadReply)
    );
    assert_eq!(
        typed(a().op(DW_OP_regval_type).uleb(0).uleb(0x37)),
        Err(Error::Unavailable)
    );
    assert_eq!(
        typed(a().op(DW_OP_const_type).uleb(0x30).u8(2).u16(1)),
        Err(Error::BadSize)
    );
    assert_eq!(
        typed(a().op(DW_OP_const_type).uleb(0x35).u8(16).u64(0).u64(0)),
        Err(Error::Unsupported(DW_OP_const_type))
    );
    assert_eq!(
        typed(a().op(DW_OP_const_type).uleb(0).u8(8).u64(9)),
        Ok(Value {
            bits: 9,
            ty: generic()
        })
    );
    assert_eq!(
        typed(a().op(DW_OP_const_type).uleb(0).u8(4).u32(9)),
        Err(Error::BadSize)
    );
    // A typed value as a memory location and a stack value.
    let r = eval_loc(&env(), ENC64, 0, &c4(0x31, 0x1000).v()).unwrap();
    assert_eq!(r.finished.location, Location::Memory(0x1000));
    let r = eval_loc(&env(), ENC64, 0, &f().op(DW_OP_stack_value).v()).unwrap();
    assert_eq!(
        r.finished.location,
        Location::Value(Value {
            bits: 0x4045_0000_0000_0000,
            ty: f8
        })
    );
    let r = eval_loc(&env(), ENC64, 0, &f().v());
    assert_eq!(r.unwrap_err(), Error::BadType);
}

#[test]
fn value_expressions_with_an_initial_value() {
    // A CFA register rule: the register is saved at CFA - 16.
    let st = State::value(ENC64, 0).unwrap().with_value(0x8010).unwrap();
    let r = drive(&env(), &a().op(DW_OP_lit16).op(DW_OP_minus).v(), st).unwrap();
    assert_eq!(r.finished.location, gval(0x8000));
    // Virtual base offset: dup, deref, constu 24, minus, deref, plus.
    let mut e = env();
    e.write(0xb000, &0xc000u64.to_le_bytes()); // vptr
    e.write(0xc000 - 24, &0x20u64.to_le_bytes()); // offset to the base
    let st = State::value(ENC64, 0).unwrap().with_value(0xb000).unwrap();
    let ex = a()
        .op(DW_OP_dup)
        .op(DW_OP_deref)
        .op(DW_OP_constu)
        .uleb(24)
        .op(DW_OP_minus)
        .op(DW_OP_deref)
        .op(DW_OP_plus)
        .v();
    assert_eq!(drive(&e, &ex, st).unwrap().finished.location, gval(0xb020));
    // The initial value counts against the stack bound.
    let mut st = State::value(ENC64, 0).unwrap();
    for i in 0..STACK_SIZE {
        st = st.with_value(i as u64).unwrap();
    }
    assert!(matches!(st.with_value(0), Err(Error::StackOverflow)));
    assert_eq!(st.stack_len(), STACK_SIZE);
    assert_eq!(st.stack_value(0).unwrap().bits, STACK_SIZE as u64 - 1);
    assert_eq!(st.stack_value(STACK_SIZE - 1).unwrap().bits, 0);
    assert!(st.stack_value(STACK_SIZE).is_none());
}

#[test]
fn decode_errors() {
    assert_eq!(l(a().op(DW_OP_addr).u32(1)), Err(Error::Truncated));
    assert_eq!(l(a().op(DW_OP_constu).u8(0x80)), Err(Error::Truncated));
    assert_eq!(
        l(a().op(DW_OP_constu).bytes(&[0x80; 11])),
        Err(Error::LebOverflow)
    );
    assert_eq!(
        l(a().op(DW_OP_consts).bytes(&[0x80; 11])),
        Err(Error::LebOverflow)
    );
    assert_eq!(l(a().op(DW_OP_bra).u8(0)), Err(Error::Truncated));
    assert_eq!(l(a().op(DW_OP_const8u).u32(0)), Err(Error::Truncated));
    for code in [
        0x00u8, 0x01, 0x02, 0x04, 0x05, 0x07, 0xaa, 0xc0, 0xdf, 0xe1, 0xe8, 0xee, 0xfe, 0xff,
    ] {
        assert_eq!(
            l(a().op(code)),
            Err(Error::UnknownOpcode(code)),
            "{code:#x}"
        );
    }
    // Ops before the bad one ran; the error stops evaluation there.
    assert_eq!(
        l(a().op(DW_OP_lit1).op(0x01)),
        Err(Error::UnknownOpcode(0x01))
    );
    // LLVM_user: only the nop sub-opcode is known.
    assert_eq!(v(a().op(DW_OP_lit1).op(DW_OP_LLVM_user).uleb(1)), Ok(1));
    assert_eq!(
        l(a().op(DW_OP_LLVM_user).uleb(2)),
        Err(Error::UnknownOpcode(DW_OP_LLVM_user))
    );
    // Decoded but not evaluated.
    assert_eq!(
        l(a().op(DW_OP_WASM_location).u8(0).uleb(1)),
        Err(Error::Unsupported(DW_OP_WASM_location))
    );
    assert_eq!(
        l(a().op(DW_OP_PGI_omp_thread_num)),
        Err(Error::Unsupported(DW_OP_PGI_omp_thread_num))
    );
    // Bad encodings.
    let bad = Encoding {
        address_size: 3,
        ..ENC64
    };
    assert!(matches!(State::location(bad, 0), Err(Error::BadEncoding)));
    assert_eq!(op_at(&[DW_OP_lit0], 0, bad), Err(Error::BadEncoding));
    let bad = Encoding {
        offset_size: 2,
        ..ENC64
    };
    assert!(matches!(State::value(bad, 0), Err(Error::BadEncoding)));
}

#[test]
fn decoder_operands() {
    let d = |e: Asm| op_at(&e.v(), 0, ENC64);
    assert_eq!(d(a().op(DW_OP_breg3).sleb(-1)), Ok((Op::Breg(3, -1), 2)));
    assert_eq!(
        d(a().op(DW_OP_bregx).uleb(300).sleb(64)),
        Ok((Op::Breg(300, 64), 5))
    );
    assert_eq!(
        d(a().op(DW_OP_bit_piece).uleb(3).uleb(200)),
        Ok((Op::BitPiece(3, 200), 4))
    );
    assert_eq!(
        d(a().op(DW_OP_call2).u16(0xbeef)),
        Ok((Op::CallUnit(0xbeef), 3))
    );
    assert_eq!(
        d(a().op(DW_OP_call4).u32(0xdeadbeef)),
        Ok((Op::CallUnit(0xdeadbeef), 5))
    );
    assert_eq!(
        d(a().op(DW_OP_const_type).uleb(0x30).u8(2).u16(7)),
        Ok((Op::ConstType(0x30, 3, 2), 5))
    );
    assert_eq!(
        d(a().op(DW_OP_regval_type).uleb(17).uleb(0x30)),
        Ok((Op::RegvalType(17, 0x30), 3))
    );
    assert_eq!(
        d(a().op(DW_OP_deref_type).u8(4).uleb(0x30)),
        Ok((Op::DerefType(4, 0x30), 3))
    );
    assert_eq!(
        d(a().op(DW_OP_xderef_type).u8(4).uleb(0x30)),
        Ok((Op::XDerefType(4, 0x30), 3))
    );
    assert_eq!(
        d(a().op(DW_OP_WASM_location).u8(3).u32(9)),
        Ok((Op::WasmLocation(3, 9), 6))
    );
    assert_eq!(
        d(a().op(DW_OP_WASM_location).u8(0).uleb(300)),
        Ok((Op::WasmLocation(0, 300), 4))
    );
    assert_eq!(
        d(a().op(DW_OP_GNU_encoded_addr).u8(DW_EH_PE_sdata2).u16(5)),
        Ok((Op::EncodedAddr(DW_EH_PE_sdata2, 5), 4))
    );
    assert_eq!(
        d(a().op(DW_OP_GNU_encoded_addr).u8(0x10)),
        Err(Error::UnknownOpcode(DW_OP_GNU_encoded_addr))
    );
    assert_eq!(d(a().op(DW_OP_GNU_uninit)), Ok((Op::Uninit, 1)));
    // Offsets past the end.
    assert_eq!(op_at(&[DW_OP_lit0], 1, ENC64), Err(Error::Truncated));
    assert_eq!(
        op_at(&[DW_OP_lit0], usize::MAX, ENC64),
        Err(Error::Truncated)
    );
    assert_eq!(
        op_at(
            &[
                DW_OP_implicit_value,
                0xff,
                0xff,
                0xff,
                0xff,
                0xff,
                0xff,
                0xff,
                0xff,
                0x7f
            ],
            0,
            ENC64
        ),
        Err(Error::Truncated)
    );
}

#[test]
fn reply_protocol() {
    let st = State::location(ENC64, 0).unwrap();
    let e = a().op(DW_OP_breg7).sleb(0).op(DW_OP_deref_size).u8(4).v();
    // A reply when nothing was asked.
    assert!(matches!(
        step(&e, st, Reply::Value(1)),
        Err(Error::UnexpectedReply)
    ));
    let s = match step(&e, st, Reply::None).unwrap() {
        Outcome::Need(s, Request::Register { reg: 7 }) => s,
        o => panic!("{o:?}"),
    };
    assert!(s.waiting());
    assert_eq!(s.pc(), 2);
    // No reply, the wrong kind of reply, unavailable.
    assert!(matches!(
        step(&e, s, Reply::None),
        Err(Error::UnexpectedReply)
    ));
    assert!(matches!(
        step(
            &e,
            s,
            Reply::BaseType {
                size: 4,
                encoding: 5
            }
        ),
        Err(Error::UnexpectedReply)
    ));
    assert!(matches!(
        step(&e, s, Reply::CallBody),
        Err(Error::UnexpectedReply)
    ));
    assert!(matches!(
        step(&e, s, Reply::Unavailable),
        Err(Error::Unavailable)
    ));
    let s = match step(&e, s, Reply::Value(0x100)).unwrap() {
        Outcome::Continue(s) => s,
        o => panic!("{o:?}"),
    };
    assert!(!s.waiting());
    assert_eq!(s.stack_len(), 1);
    let s = match step(&e, s, Reply::None).unwrap() {
        Outcome::Need(
            s,
            Request::Memory {
                addr: 0x100,
                size: 4,
            },
        ) => s,
        o => panic!("{o:?}"),
    };
    // Memory contents wider than asked.
    assert!(matches!(
        step(&e, s, Reply::Value(0x1_0000_0000)),
        Err(Error::BadReply)
    ));
    let s = match step(&e, s, Reply::Value(0xffff_ffff)).unwrap() {
        Outcome::Continue(s) => s,
        o => panic!("{o:?}"),
    };
    match step(&e, s, Reply::None).unwrap() {
        Outcome::Done(f) => assert_eq!(f.location, Location::Memory(0xffff_ffff)),
        o => panic!("{o:?}"),
    }
    assert_eq!(s.steps(), 4);
    // A call answered with something else.
    let e = a().op(DW_OP_call2).u16(1).v();
    let s = match step(&e, st, Reply::None).unwrap() {
        Outcome::Need(s, Request::CallUnit { die: 1 }) => s,
        o => panic!("{o:?}"),
    };
    assert!(matches!(
        step(&e, s, Reply::Value(1)),
        Err(Error::UnexpectedReply)
    ));
    assert!(matches!(
        step(&e, s, Reply::Unavailable),
        Err(Error::Unavailable)
    ));
    // A base type request answered with a number.
    let e = a().op(DW_OP_convert).uleb(0x30).v();
    let s = State::value(ENC64, 0).unwrap().with_value(1).unwrap();
    let s = match step(&e, s, Reply::None).unwrap() {
        Outcome::Need(s, Request::BaseType { die: 0x30 }) => s,
        o => panic!("{o:?}"),
    };
    assert!(matches!(
        step(&e, s, Reply::Value(4)),
        Err(Error::UnexpectedReply)
    ));
    assert!(matches!(
        step(&e, s, Reply::Unavailable),
        Err(Error::Unavailable)
    ));
    // run passes the first reply on.
    match run(
        &e,
        s,
        Reply::BaseType {
            size: 4,
            encoding: DW_ATE_signed,
        },
        10,
    )
    .unwrap()
    {
        Outcome::Done(f) => assert_eq!(
            f.location,
            Location::Value(Value {
                bits: 1,
                ty: ty(0x30, 4, DW_ATE_signed)
            })
        ),
        o => panic!("{o:?}"),
    }
    // A state that has finished stays finished: stepping past the end of a
    // value expression again gives the same result.
    let e = [DW_OP_lit1];
    let s = match step(&e, State::value(ENC64, 0).unwrap(), Reply::None).unwrap() {
        Outcome::Continue(s) => s,
        o => panic!("{o:?}"),
    };
    assert!(matches!(step(&e, s, Reply::None), Ok(Outcome::Done(_))));
    assert!(matches!(step(&e, s, Reply::None), Ok(Outcome::Done(_))));
    // Expression bytes swapped for shorter ones: an error, not a panic.
    assert!(matches!(step(&[], s, Reply::None), Err(Error::Truncated)));
}

#[test]
fn run_helper() {
    let e = a()
        .op(DW_OP_lit1)
        .op(DW_OP_lit2)
        .op(DW_OP_plus)
        .op(DW_OP_breg0)
        .sleb(0)
        .v();
    let st = State::location(ENC64, 0).unwrap();
    // Exactly enough fuel to reach the request: three Continues.
    assert!(matches!(run(&e, st, Reply::None, 3), Err(Error::OutOfFuel)));
    match run(&e, st, Reply::None, 4).unwrap() {
        Outcome::Need(s, Request::Register { reg: 0 }) => {
            assert_eq!(s.stack_len(), 1);
            match run(&e, s, Reply::Value(10), 100).unwrap() {
                Outcome::Done(f) => assert_eq!(f.location, Location::Memory(10)),
                o => panic!("{o:?}"),
            }
        }
        o => panic!("{o:?}"),
    }
    // run returns pieces one at a time.
    let e = a().op(DW_OP_reg0).op(DW_OP_piece).uleb(1).v();
    match run(&e, st, Reply::None, 10).unwrap() {
        Outcome::Piece(s, p) => {
            assert_eq!(
                p,
                Piece {
                    location: Location::Register(0),
                    size_bits: 8,
                    offset_bits: 0
                }
            );
            assert!(matches!(run(&e, s, Reply::None, 10), Ok(Outcome::Done(_))));
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn helpers() {
    assert_eq!(mask(u64::MAX, 1), 0xff);
    assert_eq!(mask(u64::MAX, 7), 0x00ff_ffff_ffff_ffff);
    assert_eq!(mask(u64::MAX, 8), u64::MAX);
    assert_eq!(mask(u64::MAX, 0), 0);
    assert_eq!(sext(0x80, 1), 0xffff_ffff_ffff_ff80);
    assert_eq!(sext(0x7f, 1), 0x7f);
    assert_eq!(sext(0x1_8000_0000, 4), 0xffff_ffff_8000_0000);
    assert_eq!(sext(5, 0), 5);
}
