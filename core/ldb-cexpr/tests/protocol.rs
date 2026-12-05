//! The request/reply protocol: every wrong reply is an error of its own
//! kind, never a panic, and the remaining error kinds.

mod common;
use common::*;
use ldb_cexpr::compile::{self, Compiler};
use ldb_cexpr::consts::*;
use ldb_cexpr::eval;
use ldb_cexpr::expr::EMPTY_EXPR;
use ldb_cexpr::{Kind, Reply, Request, TypeRef, VarLoc};
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;

fn world() -> World {
    let b = build(&[
        cu(vec![
            base("int", "int", 4, DW_ATE_signed),
            d(DW_TAG_structure_type)
                .l("decl")
                .name("hidden")
                .a(DW_AT_declaration, V::Flag),
            ptr("pdecl", Some("decl")),
            array("int4", "int", &[4]),
        ]),
        cu(vec![
            base("int1", "int", 4, DW_ATE_signed),
            d(DW_TAG_structure_type)
                .l("far")
                .name("far")
                .size(4)
                .k(member("v", "int1", 0)),
        ]),
    ]);
    let mut w = World::new(b);
    w.mem.add(0x1000, &[1, 0, 0, 0, 2, 0, 0, 0]);
    w.var("x", "int", At::Mem(0x1000))
        .var("h", "pdecl", At::Bytes(le(&[0x1000], 8)))
        .var("a", "int4", At::Mem(0x1000))
        .global("g", "far", At::Mem(0x1000));
    w
}

fn kind_of<T>(r: Result<T, ldb_cexpr::Error>) -> Kind {
    match r {
        Ok(_) => panic!("no error"),
        Err(e) => e.kind,
    }
}

#[test]
fn compile_protocol() {
    let w = world();
    // A reply with nothing asked.
    let mut c = Compiler::new(b"x + 1", LANG_C).unwrap();
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, Reply::NotFound)),
        Kind::UnexpectedReply
    );
    // The wrong kind of reply.
    let mut c = Compiler::new(b"x + 1", LANG_C).unwrap();
    assert!(matches!(
        compile::step(w.b.ctx(0, &[]), &mut c, Reply::None),
        Ok(compile::Outcome::Need(Request::Ident { id: 0 }))
    ));
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, Reply::Register(1))),
        Kind::UnexpectedReply
    );
    // A type reference outside the unit.
    let mut c = Compiler::new(b"x", LANG_C).unwrap();
    let _ = compile::step(w.b.ctx(0, &[]), &mut c, Reply::None).unwrap();
    let bad = Reply::Var {
        ty: TypeRef::Unit(1 << 40),
        global: false,
        loc: VarLoc::Unavailable(0),
    };
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, bad)),
        Kind::BadReply
    );
    // A reference into the middle of a DIE.
    let mut c = Compiler::new(b"x + 1", LANG_C).unwrap();
    let _ = compile::step(w.b.ctx(0, &[]), &mut c, Reply::None).unwrap();
    let mid = Reply::Var {
        ty: TypeRef::Info(w.b.off("int") + 1),
        global: false,
        loc: VarLoc::Unavailable(0),
    };
    let k = kind_of(compile::run(w.b.ctx(0, &[]), &mut c, mid, 100));
    assert!(k == Kind::BadDwarf || k == Kind::TypeUnavailable, "{k:?}");
    // A unit asked for and not passed.
    let mut c = Compiler::new(b"g.v", LANG_C).unwrap();
    let _ = compile::step(w.b.ctx(0, &[]), &mut c, Reply::None).unwrap();
    let r = Reply::Var {
        ty: w.tref("far"),
        global: true,
        loc: VarLoc::Unavailable(0),
    };
    let need = compile::run(w.b.ctx(0, &[]), &mut c, r, 100).unwrap();
    assert!(
        matches!(need, compile::Outcome::Need(Request::UnitOf { .. })),
        "{need:?}"
    );
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, Reply::Unit)),
        Kind::WrongUnit
    );
    // ... or refused.
    let mut c = Compiler::new(b"g.v", LANG_C).unwrap();
    let _ = compile::step(w.b.ctx(0, &[]), &mut c, Reply::None).unwrap();
    let r = Reply::Var {
        ty: w.tref("far"),
        global: true,
        loc: VarLoc::Unavailable(0),
    };
    let _ = compile::run(w.b.ctx(0, &[]), &mut c, r, 100).unwrap();
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, Reply::Unavailable)),
        Kind::TypeUnavailable
    );
    // ... and passed: done.
    assert_eq!(w.p("g.v"), "1");
    // A bad context.
    let mut c = Compiler::new(b"1", LANG_C).unwrap();
    let mut ctx = w.b.ctx(0, &[]);
    ctx.src = 9;
    assert_eq!(
        kind_of(compile::step(ctx, &mut c, Reply::None)),
        Kind::BadContext
    );
    // After the end.
    let mut c = Compiler::new(b"1", LANG_C).unwrap();
    assert_eq!(
        compile::run(w.b.ctx(0, &[]), &mut c, Reply::None, 100).unwrap(),
        compile::Outcome::Done
    );
    assert_eq!(
        kind_of(compile::step(w.b.ctx(0, &[]), &mut c, Reply::None)),
        Kind::Finished
    );
    // Fuel.
    let mut c = Compiler::new(b"1 + 2 + 3", LANG_C).unwrap();
    assert_eq!(
        compile::run(w.b.ctx(0, &[]), &mut c, Reply::None, 2).unwrap(),
        compile::Outcome::Continue
    );
}

#[test]
fn eval_protocol() {
    let w = world();
    let e = EMPTY_EXPR;
    let mut st = eval::start(&e);
    assert_eq!(
        kind_of(eval::step(&e, &mut st, Reply::None)),
        Kind::NotCompiled
    );
    let (e, _) = w.compile("x + 1").unwrap();
    let ident = |st: &mut eval::State| {
        assert!(matches!(
            eval::step(&e, st, Reply::None),
            Ok(eval::Outcome::Need(Request::Ident { id: 0 }))
        ));
    };
    let var = |loc: VarLoc| Reply::Var {
        ty: w.tref("int"),
        global: false,
        loc,
    };
    // A reply with nothing asked.
    let mut st = eval::start(&e);
    assert_eq!(
        kind_of(eval::step(&e, &mut st, Reply::Unit)),
        Kind::UnexpectedReply
    );
    // Too many bytes.
    let mut st = eval::start(&e);
    ident(&mut st);
    let r = var(VarLoc::Bytes {
        data: [0; MAX_IMM],
        len: 65,
    });
    assert_eq!(kind_of(eval::step(&e, &mut st, r)), Kind::BadReply);
    // Another type than when compiling.
    let mut st = eval::start(&e);
    ident(&mut st);
    let r = Reply::Var {
        ty: w.tref("int4"),
        global: false,
        loc: VarLoc::Memory(0x1000),
    };
    assert_eq!(kind_of(eval::step(&e, &mut st, r)), Kind::Stale);
    // Memory: more than asked, less than asked, none.
    for (len, k) in [(9u8, Kind::BadReply), (2, Kind::Memory), (0, Kind::Memory)] {
        let mut st = eval::start(&e);
        ident(&mut st);
        let mut need = eval::step(&e, &mut st, var(VarLoc::Memory(0x1000))).unwrap();
        while let eval::Outcome::Continue = need {
            need = eval::step(&e, &mut st, Reply::None).unwrap();
        }
        assert!(
            matches!(
                need,
                eval::Outcome::Need(Request::Memory {
                    addr: 0x1000,
                    size: 4
                })
            ),
            "{need:?}"
        );
        let r = Reply::Memory {
            data: [0; MAX_READ],
            len,
        };
        let err = eval::step(&e, &mut st, r).unwrap_err();
        assert_eq!(err.kind, k);
        if k == Kind::Memory {
            assert_eq!(err.aux, 0x1000 + len as u64);
        }
    }
    // A function where a variable was compiled.
    let mut st = eval::start(&e);
    ident(&mut st);
    assert_eq!(
        kind_of(eval::step(&e, &mut st, Reply::Function { addr: 1 })),
        Kind::Stale
    );
    // Done, then nothing more.
    let mut st = eval::start(&e);
    ident(&mut st);
    let _ = eval::step(
        &e,
        &mut st,
        var(VarLoc::Bytes {
            data: [7; MAX_IMM],
            len: 4,
        }),
    )
    .unwrap();
    let v = loop {
        match eval::step(&e, &mut st, Reply::None).unwrap() {
            eval::Outcome::Done(v) => break v,
            eval::Outcome::Continue => {}
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(v.as_u64(), 0x07070708);
    assert_eq!(
        kind_of(eval::step(&e, &mut st, Reply::None)),
        Kind::Finished
    );
}

#[test]
fn remaining_kinds() {
    let w = world();
    assert_eq!(w.kind("h->v"), Some(Kind::Incomplete));
    assert_eq!(w.p("*h"), "<incomplete-type>");
    assert_eq!(w.kind("h + 1"), Some(Kind::Incomplete));
    assert_eq!(w.kind("sizeof *h"), Some(Kind::Incomplete));
    assert_eq!(w.kind("a[0]@1.5"), Some(Kind::NotInteger));
    assert_eq!(w.p("a[0]@2"), "{1, 2}");
}
