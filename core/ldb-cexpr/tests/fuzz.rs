//! Fixed-seed fuzzing: random texts through the parser; random expressions
//! compiled and evaluated over random DWARF (type graphs with cycles, bad
//! references), over mutated DWARF, and against hostile replies to every
//! request. Nothing may panic (overflow checks are on in tests), every run
//! must finish within its step bounds.

mod common;
use common::*;
use ldb_cexpr::compile::{self, Compiler};
use ldb_cexpr::consts::*;
use ldb_cexpr::eval;
use ldb_cexpr::{show, Reply, Request, TypeRef, VarLoc};
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
}

const PIECES: &[&str] = &[
    "x",
    "y",
    "p",
    "q",
    "a",
    "s",
    "v0",
    "v1",
    "v2",
    "m0",
    "m1",
    "this",
    "NULL",
    "RED",
    "0",
    "1",
    "-1",
    "42",
    "0x7fffffff",
    "0xffffffffffffffff",
    "'a'",
    "'\\0'",
    "1.5",
    "1e308",
    "2.5f",
    "1.5L",
    "\"s\"",
    "$rax",
    "$sp",
    "$pc",
    "$eflags",
    "true",
    "nullptr",
    "sizeof",
    "(",
    ")",
    "[",
    "]",
    "->",
    ".",
    "*",
    "&",
    "-",
    "+",
    "!",
    "~",
    "/",
    "%",
    "<<",
    ">>",
    "<",
    ">",
    "<=",
    "==",
    "!=",
    "&&",
    "||",
    "?",
    ":",
    "@",
    "(int)",
    "(char *)",
    "(struct T *)",
    "(T)",
    "(unsigned long)",
    "static_cast<int>",
    "sizeof(int)",
    "sizeof(T)",
    " ",
    "::",
    "ns::x",
    "=",
    "++",
    ",",
    "#",
    "\\",
    "'",
    "\"",
];

fn random_text(r: &mut Rng) -> String {
    let n = r.below(12) + 1;
    let mut s = String::new();
    for _ in 0..n {
        s.push_str(r.pick(PIECES));
        if r.below(3) == 0 {
            s.push(' ');
        }
    }
    s
}

/// A mostly well-formed expression over the names of `names`.
fn random_expr(r: &mut Rng, names: &[&str], members: &[&str], depth: u32) -> String {
    if depth == 0 || r.below(4) == 0 {
        return match r.below(5) {
            0 => r.below(300).to_string(),
            1 => format!("{}.{}", r.below(10), r.below(10)),
            2 => format!("${}", r.pick(&["rax", "rsp", "pc", "eflags", "r12"])),
            _ => r.pick(names).to_string(),
        };
    }
    let a = random_expr(r, names, members, depth - 1);
    match r.below(16) {
        0 => format!("{a}->{}", r.pick(members)),
        1 => format!("{a}.{}", r.pick(members)),
        2 => format!("{a}[{}]", random_expr(r, names, members, depth - 1)),
        3 => format!("*{a}"),
        4 => format!("&{a}"),
        5 => format!("-{a}"),
        6 => format!("!{a}"),
        7 => format!(
            "({} *){a}",
            r.pick(&["int", "char", "struct S", "T", "void", "long"])
        ),
        8 => format!("sizeof({a})"),
        9 => format!(
            "{a} ? {} : {}",
            random_expr(r, names, members, depth - 1),
            random_expr(r, names, members, depth - 1)
        ),
        10 => format!("{a}@{}", r.below(4)),
        _ => format!(
            "{a} {} {}",
            r.pick(&[
                "+", "-", "*", "/", "%", "<<", ">>", "<", "==", "!=", "&", "|", "^", "&&", "||"
            ]),
            random_expr(r, names, members, depth - 1)
        ),
    }
}

#[test]
fn random_texts_parse_without_panic() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..200_000 {
        let s = random_text(&mut r);
        let _ = Compiler::new(s.as_bytes(), (r.below(2)) as u8);
    }
    // Raw bytes too, including non-ASCII.
    for _ in 0..50_000 {
        let n = r.below(40) as usize;
        let b: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        let _ = Compiler::new(&b, LANG_C);
    }
}

// ---------------------------------------------------------------------------
// Random DWARF

const LABELS: &[&str] = &[
    "L0", "L1", "L2", "L3", "L4", "L5", "L6", "L7", "L8", "L9", "L10", "L11",
];
const MEMBERS: &[&str] = &["m0", "m1", "m2", "m3"];

fn random_die(r: &mut Rng, label: &'static str) -> D {
    let t = |r: &mut Rng| *r.pick(LABELS);
    match r.below(12) {
        0 => base(label, "int", 4, DW_ATE_signed),
        1 => base(label, "unsigned char", 1, DW_ATE_unsigned_char),
        2 => base(label, "double", 8, DW_ATE_float),
        3 => base(label, "weird", r.below(40), r.below(20) as u8),
        4 => ptr(label, if r.below(4) == 0 { None } else { Some(t(r)) }),
        5 => d(DW_TAG_typedef).l(label).name("T").ty(t(r)),
        6 => d(DW_TAG_const_type).l(label).ty(t(r)),
        7 => {
            let mut a = d(DW_TAG_array_type).l(label).ty(t(r));
            for _ in 0..r.below(3) {
                a = a.k(if r.below(5) == 0 {
                    d(DW_TAG_subrange_type)
                } else {
                    subrange(r.below(6))
                });
            }
            a
        }
        8 | 9 => {
            let mut s = d(if r.below(2) == 0 {
                DW_TAG_structure_type
            } else {
                DW_TAG_union_type
            })
            .l(label)
            .name("S");
            if r.below(5) != 0 {
                s = s.size(r.below(64));
            } else {
                s = s.a(DW_AT_declaration, V::Flag);
            }
            for _ in 0..r.below(5) {
                let m = match r.below(6) {
                    0 => d(DW_TAG_member)
                        .ty(t(r))
                        .a(DW_AT_data_member_location, V::U(r.below(64))),
                    1 => d(DW_TAG_inheritance)
                        .ty(t(r))
                        .a(DW_AT_data_member_location, V::U(r.below(16))),
                    2 => d(DW_TAG_member)
                        .name(r.pick(MEMBERS))
                        .ty(t(r))
                        .a(DW_AT_bit_size, V::U(r.below(70)))
                        .a(DW_AT_data_bit_offset, V::U(r.below(512))),
                    3 => d(DW_TAG_member).name(r.pick(MEMBERS)).ty(t(r)).a(
                        DW_AT_data_member_location,
                        V::Expr(vec![0x23, r.below(200) as u8]),
                    ),
                    _ => member(r.pick(MEMBERS), t(r), r.below(64)),
                };
                s = s.k(m);
            }
            s
        }
        10 => {
            let mut e = d(DW_TAG_enumeration_type)
                .l(label)
                .name("E")
                .size(r.below(9));
            if r.below(2) == 0 {
                e = e.ty(t(r));
            }
            e.k(enumr("RED", r.below(5) as i64 - 2)).k(enumr("BLUE", 7))
        }
        _ => d(DW_TAG_reference_type).l(label).size(8).ty(t(r)),
    }
}

fn random_world(r: &mut Rng) -> World {
    let dies: Vec<D> = LABELS.iter().map(|l| random_die(r, l)).collect();
    let b = build(&[cu(dies)]);
    let mut w = World::new(b);
    w.lang = (r.below(2)) as u8;
    // Memory: a few random pages.
    for base in [0x1000u64, 0x2000, 0x3000] {
        let bytes: Vec<u8> = (0..256).map(|_| (r.next() % 8) as u8 * 0x10).collect();
        w.mem.add(base, &bytes);
    }
    for (i, n) in ["v0", "v1", "v2", "x", "p", "this"].iter().enumerate() {
        let at = match r.below(4) {
            0 => At::Bytes((0..r.below(17)).map(|_| r.next() as u8).collect()),
            1 => At::Gone(r.below(4) as u8),
            _ => At::Mem(0x1000 + 0x100 * (i as u64 % 3) + r.below(64)),
        };
        w.var(n, LABELS[r.below(LABELS.len() as u64) as usize], at);
    }
    w.ty("T", LABELS[0]);
    w.ty("struct S", LABELS[1]);
    w.regs.insert(REG_RAX, r.next());
    w
}

#[test]
fn random_dwarf_compiles_and_evaluates_without_panic() {
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    let names = ["v0", "v1", "v2", "x", "p", "this", "RED", "nosuch"];
    let mut done = 0;
    let mut values = 0;
    for _ in 0..2000 {
        let w = random_world(&mut r);
        for _ in 0..60 {
            let e = random_expr(&mut r, &names, MEMBERS, 4);
            if !w.p(&e).starts_with("error:") {
                values += 1;
            }
            done += 1;
        }
    }
    eprintln!("random DWARF: {done} expressions, {values} with a value");
    assert!(values > done / 20);
}

#[test]
fn mutated_dwarf_compiles_without_panic() {
    let mut r = Rng(0xdead_beef_cafe_f00d);
    let names = ["v0", "v1", "v2", "x", "p", "this"];
    for _ in 0..1500 {
        let mut w = random_world(&mut r);
        let start = w.b.headers[0].entries_off;
        let end = w.b.info.len();
        for _ in 0..r.below(8) + 1 {
            let i = start + r.below((end - start) as u64) as usize;
            w.b.info[i] = r.next() as u8;
        }
        for _ in 0..r.below(3) {
            if !w.b.abbrev.is_empty() {
                let i = r.below(w.b.abbrev.len() as u64) as usize;
                w.b.abbrev[i] = r.next() as u8;
            }
        }
        for _ in 0..30 {
            let e = random_expr(&mut r, &names, MEMBERS, 3);
            let _ = w.p(&e);
        }
    }
}

// ---------------------------------------------------------------------------
// Hostile replies

fn hostile_reply(r: &mut Rng, b: &Built) -> Reply {
    let ty = match r.below(6) {
        0 => TypeRef::Unit(r.below(200)),
        1 => TypeRef::Info(r.next()),
        2 => TypeRef::Types(r.below(100)),
        3 => TypeRef::Sig(r.next()),
        4 => TypeRef::Sup(r.below(50)),
        _ => TypeRef::Info(b.off(LABELS[r.below(LABELS.len() as u64) as usize])),
    };
    let mut data = [0u8; MAX_IMM];
    for x in data.iter_mut() {
        *x = r.next() as u8;
    }
    let mut mdata = [0u8; MAX_READ];
    for x in mdata.iter_mut() {
        *x = r.next() as u8;
    }
    match r.below(12) {
        0 => Reply::None,
        1 => Reply::Var {
            ty,
            global: r.below(2) == 0,
            loc: VarLoc::Memory(r.next()),
        },
        2 => Reply::Var {
            ty,
            global: false,
            loc: VarLoc::Bytes {
                data,
                len: r.next() as u8,
            },
        },
        3 => Reply::Var {
            ty,
            global: true,
            loc: VarLoc::Unavailable(r.next() as u8),
        },
        4 => Reply::Function { addr: r.next() },
        5 => Reply::Type(ty),
        6 => Reply::Unit,
        7 => Reply::Memory {
            data: mdata,
            len: r.next() as u8,
        },
        8 => Reply::Register(r.next()),
        9 => Reply::NotFound,
        _ => Reply::Unavailable,
    }
}

#[test]
fn hostile_replies_do_not_panic() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    let names = ["v0", "v1", "x", "p", "this", "RED"];
    for _ in 0..1000 {
        let w = random_world(&mut r);
        for _ in 0..40 {
            let text = random_expr(&mut r, &names, MEMBERS, 3);
            let Ok(mut c) = Compiler::new(text.as_bytes(), w.lang) else {
                continue;
            };
            let mut reply = Reply::None;
            let mut ok = false;
            for _ in 0..10_000 {
                let ctx = w.b.ctx(0, &[]);
                match compile::step(ctx, &mut c, reply) {
                    Ok(compile::Outcome::Done) => {
                        ok = true;
                        break;
                    }
                    Ok(compile::Outcome::Continue) => reply = Reply::None,
                    Ok(compile::Outcome::Need(_)) => reply = hostile_reply(&mut r, &w.b),
                    Err(_) => break,
                }
                // Sometimes a hostile reply where none was asked.
                if r.below(20) == 0 {
                    reply = hostile_reply(&mut r, &w.b);
                }
            }
            if !ok {
                continue;
            }
            let e = c.expr;
            for _ in 0..3 {
                let mut st = eval::start(&e);
                let mut reply = Reply::None;
                for _ in 0..10_000 {
                    match eval::step(&e, &mut st, reply) {
                        Ok(eval::Outcome::Done(v)) => {
                            let _ = show::plan(&e, &v);
                            let mut buf = [0u8; 300];
                            let _ = show::text(&e, &v, &mut buf);
                            let _ = v.is_true();
                            let _ = v.as_u64();
                            break;
                        }
                        Ok(eval::Outcome::Continue) => reply = Reply::None,
                        Ok(eval::Outcome::Need(Request::Memory { .. })) if r.below(3) > 0 => {
                            reply = w.mem.cexpr_reply(r.below(0x4000), r.below(17) as u8)
                        }
                        Ok(eval::Outcome::Need(_)) => reply = hostile_reply(&mut r, &w.b),
                        Err(err) => {
                            let mut buf = [0u8; 300];
                            let _ = show::message(text.as_bytes(), err, &mut buf);
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn runs_are_bounded() {
    // A compiled expression of the largest size evaluates in a bounded
    // number of steps; `run` with little fuel returns Continue.
    let w = random_world(&mut Rng(7));
    let text = (0..32)
        .map(|i| format!("{}", i % 9))
        .collect::<Vec<_>>()
        .join("+");
    let (e, _) = w.compile(&text).unwrap();
    let mut st = eval::start(&e);
    let mut steps = 0;
    loop {
        match eval::step(&e, &mut st, Reply::None).unwrap() {
            eval::Outcome::Done(v) => {
                assert_eq!(v.as_u64(), (0..32).map(|i| i % 9).sum::<u64>());
                break;
            }
            eval::Outcome::Continue => steps += 1,
            eval::Outcome::Need(r) => panic!("{r:?}"),
        }
        assert!(steps < 1000);
    }
    let mut st = eval::start(&e);
    assert!(matches!(
        eval::run(&e, &mut st, Reply::None, 3),
        Ok(eval::Outcome::Continue)
    ));
}
