//! Fixed-seed mutation and fuzz test: random, generated and corrupted
//! expressions (seeded with every expression of a compiled test program
//! when gcc is available), random encodings, and a hostile replier that
//! answers requests with random reply kinds and values. Every run is
//! capped by fuel; a panic anywhere fails the test, and invariants of the
//! state are checked after every step.

#![allow(non_upper_case_globals)]

mod common;

use std::path::PathBuf;
use std::process::Command;

use ldb_expr::consts::*;
use ldb_expr::{
    op_at, step, Encoding, Error, Location, Outcome, Reply, Request, State, CALL_DEPTH, STACK_SIZE,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
    /// A number biased towards small and boundary values.
    fn num(&mut self) -> u64 {
        match self.below(6) {
            0 => self.below(4),
            1 => self.below(64),
            2 => u64::MAX - self.below(4),
            3 => 1u64 << self.below(64),
            4 => self.below(0x1_0000),
            _ => self.next(),
        }
    }
}

/// Every opcode the decoder knows.
const KNOWN: &[u8] = &[
    DW_OP_addr,
    DW_OP_deref,
    DW_OP_const1u,
    DW_OP_const1s,
    DW_OP_const2u,
    DW_OP_const2s,
    DW_OP_const4u,
    DW_OP_const4s,
    DW_OP_const8u,
    DW_OP_const8s,
    DW_OP_constu,
    DW_OP_consts,
    DW_OP_dup,
    DW_OP_drop,
    DW_OP_over,
    DW_OP_pick,
    DW_OP_swap,
    DW_OP_rot,
    DW_OP_xderef,
    DW_OP_abs,
    DW_OP_and,
    DW_OP_div,
    DW_OP_minus,
    DW_OP_mod,
    DW_OP_mul,
    DW_OP_neg,
    DW_OP_not,
    DW_OP_or,
    DW_OP_plus,
    DW_OP_plus_uconst,
    DW_OP_shl,
    DW_OP_shr,
    DW_OP_shra,
    DW_OP_xor,
    DW_OP_bra,
    DW_OP_eq,
    DW_OP_ge,
    DW_OP_gt,
    DW_OP_le,
    DW_OP_lt,
    DW_OP_ne,
    DW_OP_skip,
    DW_OP_lit0,
    DW_OP_lit1,
    DW_OP_lit31,
    DW_OP_reg0,
    DW_OP_reg7,
    DW_OP_reg31,
    DW_OP_breg0,
    DW_OP_breg7,
    DW_OP_breg31,
    DW_OP_regx,
    DW_OP_fbreg,
    DW_OP_bregx,
    DW_OP_piece,
    DW_OP_deref_size,
    DW_OP_xderef_size,
    DW_OP_nop,
    DW_OP_push_object_address,
    DW_OP_call2,
    DW_OP_call4,
    DW_OP_call_ref,
    DW_OP_form_tls_address,
    DW_OP_call_frame_cfa,
    DW_OP_bit_piece,
    DW_OP_implicit_value,
    DW_OP_stack_value,
    DW_OP_implicit_pointer,
    DW_OP_addrx,
    DW_OP_constx,
    DW_OP_entry_value,
    DW_OP_const_type,
    DW_OP_regval_type,
    DW_OP_deref_type,
    DW_OP_xderef_type,
    DW_OP_convert,
    DW_OP_reinterpret,
    DW_OP_GNU_push_tls_address,
    DW_OP_LLVM_user,
    DW_OP_WASM_location,
    DW_OP_GNU_uninit,
    DW_OP_GNU_encoded_addr,
    DW_OP_GNU_implicit_pointer,
    DW_OP_GNU_entry_value,
    DW_OP_GNU_const_type,
    DW_OP_GNU_regval_type,
    DW_OP_GNU_deref_type,
    DW_OP_GNU_convert,
    DW_OP_PGI_omp_thread_num,
    DW_OP_GNU_reinterpret,
    DW_OP_GNU_parameter_ref,
    DW_OP_GNU_addr_index,
    DW_OP_GNU_const_index,
    DW_OP_GNU_variable_value,
];

/// A random, mostly well-formed expression of up to `n` operations.
fn generate(r: &mut Rng, n: usize, depth: u32) -> Vec<u8> {
    let mut a = common::Asm::new();
    let count = r.below(n as u64 + 1);
    for _ in 0..count {
        let code = KNOWN[r.below(KNOWN.len() as u64) as usize];
        a = a.op(code);
        a = match code {
            DW_OP_addr | DW_OP_const8u | DW_OP_const8s => a.u64(r.num()),
            DW_OP_const1u | DW_OP_const1s | DW_OP_pick | DW_OP_deref_size | DW_OP_xderef_size => {
                a.u8(r.below(12) as u8)
            }
            DW_OP_const2u | DW_OP_const2s | DW_OP_call2 => a.u16(r.num() as u16),
            DW_OP_bra | DW_OP_skip => a.i16(r.below(16) as i16 - 8),
            DW_OP_const4u
            | DW_OP_const4s
            | DW_OP_call4
            | DW_OP_call_ref
            | DW_OP_GNU_parameter_ref
            | DW_OP_GNU_variable_value => a.u32(r.num() as u32),
            DW_OP_constu
            | DW_OP_plus_uconst
            | DW_OP_regx
            | DW_OP_piece
            | DW_OP_addrx
            | DW_OP_constx
            | DW_OP_GNU_addr_index
            | DW_OP_GNU_const_index
            | DW_OP_convert
            | DW_OP_reinterpret
            | DW_OP_GNU_convert
            | DW_OP_GNU_reinterpret => a.uleb(r.num() % 0x100),
            DW_OP_consts | DW_OP_fbreg => a.sleb(r.num() as i64),
            DW_OP_bregx => a.uleb(r.below(40)).sleb(r.num() as i64),
            DW_OP_bit_piece => a.uleb(r.below(70)).uleb(r.below(70)),
            DW_OP_implicit_value => {
                let len = r.below(9);
                let mut b = a.uleb(len);
                for _ in 0..len {
                    b = b.u8(r.byte());
                }
                b
            }
            DW_OP_implicit_pointer | DW_OP_GNU_implicit_pointer => {
                a.u32(r.num() as u32).sleb(r.num() as i64)
            }
            DW_OP_entry_value | DW_OP_GNU_entry_value => {
                let inner = if depth < 2 {
                    generate(r, 2, depth + 1)
                } else {
                    vec![DW_OP_reg5]
                };
                a.uleb(inner.len() as u64).bytes(&inner)
            }
            DW_OP_const_type | DW_OP_GNU_const_type => {
                let size = [1u8, 2, 4, 8, 16, 3][r.below(6) as usize];
                let mut b = a.uleb(r.below(8)).u8(size);
                for _ in 0..size {
                    b = b.u8(r.byte());
                }
                b
            }
            DW_OP_regval_type | DW_OP_GNU_regval_type => a.uleb(r.below(40)).uleb(r.below(8)),
            DW_OP_deref_type | DW_OP_GNU_deref_type | DW_OP_xderef_type => {
                a.u8(r.below(18) as u8).uleb(r.below(8))
            }
            DW_OP_LLVM_user => a.uleb(r.below(3)),
            DW_OP_WASM_location => {
                let k = r.below(5) as u8;
                if k == 3 {
                    a.u8(k).u32(r.num() as u32)
                } else {
                    a.u8(k).uleb(r.num())
                }
            }
            DW_OP_GNU_encoded_addr => {
                let e = [0u8, 2, 3, 4, 0x0a, 0x0b, 0x0c, 0x10][r.below(8) as usize];
                a.u8(e).u64(r.num())
            }
            c if (DW_OP_breg0..=DW_OP_breg31).contains(&c) => a.sleb(r.num() as i64),
            _ => a,
        };
    }
    a.v()
}

/// Corrupts an expression: byte flips, truncation, insertion, splicing.
fn mutate(r: &mut Rng, e: &mut Vec<u8>) {
    let k = 1 + r.below(4);
    for _ in 0..k {
        match r.below(5) {
            0 if !e.is_empty() => {
                let i = r.below(e.len() as u64) as usize;
                e[i] ^= 1 << r.below(8);
            }
            1 if !e.is_empty() => {
                let i = r.below(e.len() as u64) as usize;
                e[i] = r.byte();
            }
            2 => {
                let n = r.below(e.len() as u64 + 1) as usize;
                e.truncate(n);
            }
            3 => {
                let i = r.below(e.len() as u64 + 1) as usize;
                e.insert(i, r.byte());
            }
            _ => {
                let extra = generate(r, 3, 0);
                let i = r.below(e.len() as u64 + 1) as usize;
                e.splice(i..i, extra);
            }
        }
    }
}

/// Mostly valid encodings; one in ten has a size the decoder rejects.
fn random_encoding(r: &mut Rng) -> Encoding {
    let (address_size, offset_size) = if r.chance(10) {
        (
            [3u8, 0, 16, 8][r.below(4) as usize],
            [4u8, 2, 0][r.below(3) as usize],
        )
    } else {
        (
            [8u8, 8, 4, 2, 1][r.below(5) as usize],
            [4u8, 4, 8][r.below(3) as usize],
        )
    };
    Encoding {
        version: [2u16, 3, 4, 5, 5][r.below(5) as usize],
        address_size,
        offset_size,
    }
}

/// A few pushes, so that the generated operations have operands.
fn prefix(r: &mut Rng) -> Vec<u8> {
    let mut v = Vec::new();
    for _ in 0..r.below(5) {
        match r.below(4) {
            0 => v.push(DW_OP_lit0 + r.below(32) as u8),
            1 => {
                v.push(DW_OP_const1s);
                v.push(r.byte());
            }
            2 => {
                v.push(DW_OP_breg0 + r.below(16) as u8);
                v.push(r.below(64) as u8);
            }
            _ => {
                v.push(DW_OP_const8u);
                v.extend_from_slice(&r.num().to_le_bytes());
            }
        }
    }
    v
}

/// A counting loop of up to 300 turns, then more operations: exercises
/// backward branches and the fuel bound.
fn looping(r: &mut Rng) -> Vec<u8> {
    if r.chance(25) {
        // skip -3: loops forever, stopped only by the fuel.
        return vec![DW_OP_skip, 0xfd, 0xff];
    }
    let n = r.below(300) as u16;
    let mut v = vec![DW_OP_const2u];
    v.extend_from_slice(&n.to_le_bytes());
    // L: lit1 minus dup bra L  (bra at offset 6, after it pc = 9; L = 3)
    v.extend_from_slice(&[DW_OP_lit1, DW_OP_minus, DW_OP_dup, DW_OP_bra]);
    v.extend_from_slice(&(-6i16).to_le_bytes());
    v
}

/// A reply: usually the right kind with a random value, sometimes anything.
fn hostile_reply(r: &mut Rng, req: Request, callee: &mut Option<Vec<u8>>) -> Reply {
    if r.chance(15) {
        return match r.below(6) {
            0 => Reply::None,
            1 => Reply::Value(r.num()),
            2 => Reply::BaseType {
                size: r.byte(),
                encoding: r.byte(),
            },
            3 => Reply::CallBody,
            4 => Reply::CallEmpty,
            _ => Reply::Unavailable,
        };
    }
    if r.chance(3) {
        return Reply::Unavailable;
    }
    match req {
        Request::BaseType { .. } => Reply::BaseType {
            size: [1u8, 2, 4, 8, 16, 0, 3][r.below(7) as usize],
            encoding: [
                DW_ATE_signed,
                DW_ATE_unsigned,
                DW_ATE_float,
                DW_ATE_boolean,
                0,
                0x99,
            ][r.below(6) as usize],
        },
        Request::CallUnit { .. } | Request::CallRef { .. } => {
            if r.chance(70) {
                let mut body = generate(r, 4, 1);
                if r.chance(30) {
                    mutate(r, &mut body);
                }
                *callee = Some(body);
                Reply::CallBody
            } else {
                Reply::CallEmpty
            }
        }
        Request::Memory { size, .. } | Request::XMemory { size, .. } => {
            let v = r.num();
            // Mostly fitting in `size` bytes, sometimes not.
            if r.chance(90) && size < 8 {
                Reply::Value(v & ((1u64 << (8 * size as u32)) - 1))
            } else {
                Reply::Value(v)
            }
        }
        _ => Reply::Value(r.num()),
    }
}

#[derive(Default, Debug)]
struct Tally {
    runs: u64,
    steps: u64,
    done: u64,
    pieces: u64,
    out_of_fuel: u64,
    errors: std::collections::BTreeMap<String, u64>,
    locations: std::collections::BTreeMap<&'static str, u64>,
}

const FUEL: u64 = 2_000;

/// One evaluation under the hostile replier, checking invariants.
fn one(r: &mut Rng, expr: Vec<u8>, enc: Encoding, t: &mut Tally) {
    t.runs += 1;
    let mut st = match if r.chance(50) {
        State::location(enc, r.num())
    } else {
        State::value(enc, r.num())
    } {
        Ok(s) => s,
        Err(e) => {
            assert_eq!(e, Error::BadEncoding);
            *t.errors.entry(format!("{e:?}")).or_default() += 1;
            return;
        }
    };
    if r.chance(30) {
        st = st.with_value(r.num()).unwrap();
    }
    let mut exprs = vec![expr];
    let mut reply = Reply::None;
    // One run in twenty passes the wrong bytes at one step.
    let liar_at = if r.chance(5) { r.below(50) } else { u64::MAX };
    for i in 0..FUEL {
        let depth = st.depth();
        assert!(depth <= CALL_DEPTH);
        // A reply of CallBody from the random branch comes without callee
        // bytes: the caller then passes whatever it likes.
        while exprs.len() <= depth {
            exprs.push(generate(r, 2, 1));
        }
        let cur = exprs[depth].clone();
        let before = st.steps();
        // Sometimes a hostile caller passes the wrong bytes.
        let bytes: &[u8] = if i == liar_at { &[] } else { &cur };
        match step(bytes, st, reply) {
            Ok(Outcome::Continue(s)) => {
                check(s, before);
                if s.depth() < depth {
                    exprs.truncate(s.depth() + 1);
                }
                st = s;
                reply = Reply::None;
            }
            Ok(Outcome::Need(s, req)) => {
                check(s, before);
                assert!(s.waiting());
                let mut callee = None;
                reply = hostile_reply(r, req, &mut callee);
                if let Some(b) = callee {
                    exprs.truncate(s.depth() + 1);
                    exprs.push(b);
                }
                st = s;
            }
            Ok(Outcome::Piece(s, p)) => {
                check(s, before);
                assert!(!matches!(p.location, Location::Pieces(_)));
                t.pieces += 1;
                st = s;
                reply = Reply::None;
            }
            Ok(Outcome::Done(f)) => {
                t.done += 1;
                let k = match f.location {
                    Location::Empty => "empty",
                    Location::Memory(_) => "memory",
                    Location::Register(_) => "register",
                    Location::Value(_) => "value",
                    Location::Bytes(_, _) => "bytes",
                    Location::ImplicitPointer(_, _) => "implicit pointer",
                    Location::Pieces(_) => "pieces",
                };
                *t.locations.entry(k).or_default() += 1;
                t.steps += i + 1;
                return;
            }
            Err(e) => {
                let key = match e {
                    Error::UnknownOpcode(_) => "UnknownOpcode".to_string(),
                    Error::Unsupported(_) => "Unsupported".to_string(),
                    e => format!("{e:?}"),
                };
                *t.errors.entry(key).or_default() += 1;
                t.steps += i + 1;
                return;
            }
        }
    }
    t.out_of_fuel += 1;
    t.steps += FUEL;
}

fn check(s: State, before: u64) {
    assert_eq!(s.steps(), before + 1);
    assert!(s.stack_len() <= STACK_SIZE);
    assert!(s.depth() <= CALL_DEPTH);
    if s.stack_len() > 0 {
        assert!(s.stack_value(0).is_some());
        assert!(s.stack_value(s.stack_len() - 1).is_some());
    }
    assert!(s.stack_value(s.stack_len()).is_none());
}

/// Every expression of `exprs.c` compiled with gcc -O2 and clang -O2, if
/// available.
fn real_seeds() -> Vec<(Vec<u8>, Encoding)> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/exprs.c");
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-expr-fuzz");
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = Vec::new();
    for (cc, dw) in [("gcc", "-gdwarf-4"), ("clang", "-gdwarf-5")] {
        let exe = dir.join(format!("seed-{cc}"));
        let ok = Command::new(cc)
            .args(["-O2", "-g", dw, "-gz=none", "-w"])
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            continue;
        }
        let s = common::dwarf::Sects::load(&exe);
        let dw = common::dwarf::load(&s);
        for d in &dw.dies {
            let enc = dw.units[d.unit].enc;
            for a in &d.attrs {
                if let Some(e) = &a.expr {
                    out.push((e.clone(), enc));
                }
                if let Some(l) = &a.list {
                    for e in l {
                        out.push((e.expr.clone(), enc));
                    }
                }
            }
        }
    }
    out
}

#[test]
fn hostile_inputs_and_replies() {
    let mut r = Rng(0x5eed_1234_abcd_0001);
    let mut t = Tally::default();
    let seeds = real_seeds();
    eprintln!("fuzz: {} real seed expressions", seeds.len());
    // Real expressions, as compiled, under hostile replies.
    for (e, enc) in &seeds {
        one(&mut r, e.clone(), *enc, &mut t);
    }
    // Real expressions, corrupted.
    for i in 0..40_000 {
        if seeds.is_empty() {
            break;
        }
        let (e, enc) = &seeds[i % seeds.len()];
        let mut e = e.clone();
        mutate(&mut r, &mut e);
        let enc = if r.chance(10) {
            random_encoding(&mut r)
        } else {
            *enc
        };
        one(&mut r, e, enc, &mut t);
    }
    // Generated expressions, some corrupted, random encodings.
    for i in 0..60_000 {
        let mut e = prefix(&mut r);
        if i % 20 == 0 {
            e.extend(looping(&mut r));
        }
        e.extend(generate(&mut r, 12, 0));
        if r.chance(40) {
            mutate(&mut r, &mut e);
        }
        let enc = random_encoding(&mut r);
        one(&mut r, e, enc, &mut t);
    }
    // Pure random bytes.
    for _ in 0..20_000 {
        let n = r.below(24) as usize;
        let e: Vec<u8> = (0..n).map(|_| r.byte()).collect();
        let enc = random_encoding(&mut r);
        one(&mut r, e, enc, &mut t);
    }
    // The decoder alone at every offset of random bytes.
    let mut decoded = 0u64;
    for _ in 0..20_000 {
        let n = r.below(32) as usize;
        let e: Vec<u8> = (0..n).map(|_| r.byte()).collect();
        let enc = random_encoding(&mut r);
        for off in 0..=n + 1 {
            if let Ok((_, next)) = op_at(&e, off, enc) {
                assert!(next > off && next <= e.len());
                decoded += 1;
            }
        }
    }
    eprintln!(
        "fuzz: {} runs, {} steps, {} finished ({:?}), {} pieces, {} out of fuel, errors {:?}; {} standalone decodes",
        t.runs, t.steps, t.done, t.locations, t.pieces, t.out_of_fuel, t.errors, decoded
    );
    assert!(t.runs >= 100_000);
    assert!(t.out_of_fuel > 0);
    assert!(t.done > 0);
}
