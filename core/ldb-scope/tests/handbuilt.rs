//! Hand-built DWARF: every record kind, every location form, abstract
//! origin and specification chains, nested inlining, lexical blocks,
//! cross-unit references, and malformed input; hand-built line programs
//! for the line queries.

#![allow(non_upper_case_globals)]

mod common;

use common::*;
use ldb_dwarf::consts::*;
use ldb_line::LineProgram;
use ldb_scope::lines::*;
use ldb_scope::scope::{self, EMPTY_ENTRY};
use ldb_scope::*;
use ldb_symbols::{REF_INFO, REF_NONE, REF_SIG8, REF_UNIT};

const DW_OP_addr: u8 = 0x03;
const DW_OP_fbreg: u8 = 0x91;
const DW_OP_reg5: u8 = 0x55;
const DW_OP_reg0: u8 = 0x50;
const DW_OP_call_frame_cfa: u8 = 0x9c;
const DW_OP_GNU_push_tls_address: u8 = 0xe0;

fn int_type() -> D {
    ldie(
        "int",
        DW_TAG_base_type,
        vec![
            (DW_AT_name, V::Str("int")),
            (DW_AT_byte_size, V::Data1(4)),
            (DW_AT_encoding, V::Data1(5)),
        ],
        vec![],
    )
}

fn names(secs: ldb_dwarf::Sections<'_>, items: &[Item]) -> Vec<String> {
    items
        .iter()
        .map(|it| match it {
            Item::Scope(s) => format!("S{}:{}:{}", s.kind, s.depth, text(secs, s.name)),
            Item::Var(v) => format!("V{}:{}:{}", v.kind, v.depth, text(secs, v.name)),
        })
        .collect()
}

fn var<'a>(items: &'a [Item], secs: ldb_dwarf::Sections<'_>, name: &str) -> &'a Var {
    for it in items {
        if let Item::Var(v) = it {
            if text(secs, v.name) == name {
                return v;
            }
        }
    }
    panic!("no variable {name}");
}

fn scope_at(items: &[Item], depth: u32) -> Scope {
    for it in items {
        if let Item::Scope(s) = it {
            if s.depth == depth {
                return *s;
            }
        }
    }
    panic!("no scope at depth {depth}");
}

/// A v4 unit with one function and most variable kinds.
fn basic(version: u16) -> Built {
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Strp("f")),
            (DW_AT_decl_line, V::Data1(10)),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Data4(0x100)),
            (DW_AT_frame_base, V::Exprloc(vec![DW_OP_call_frame_cfa])),
        ],
        vec![
            ldie(
                "a",
                DW_TAG_formal_parameter,
                vec![
                    (DW_AT_name, V::Str("a")),
                    (DW_AT_decl_line, V::Data1(10)),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_location, V::Exprloc(vec![DW_OP_fbreg, 0x6c])),
                ],
                vec![],
            ),
            die(DW_TAG_unspecified_parameters, vec![], vec![]),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("b")),
                    (DW_AT_decl_line, V::Data1(11)),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_location, V::Exprloc(vec![DW_OP_reg0])),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("s")),
                    (DW_AT_type, V::Ref("int")),
                    (
                        DW_AT_location,
                        V::Exprloc(vec![DW_OP_addr, 0x10, 0x40, 0, 0, 0, 0, 0, 0]),
                    ),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("tls")),
                    (DW_AT_type, V::Ref("int")),
                    (
                        DW_AT_location,
                        V::Exprloc(vec![
                            DW_OP_addr,
                            8,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            DW_OP_GNU_push_tls_address,
                        ]),
                    ),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![(DW_AT_name, V::Str("c")), (DW_AT_const_value, V::Data1(7))],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![(DW_AT_name, V::Str("o")), (DW_AT_type, V::Ref("int"))],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("e")),
                    (DW_AT_location, V::Exprloc(vec![])),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("ext")),
                    (DW_AT_external, V::Present),
                    (DW_AT_declaration, V::Present),
                ],
                vec![],
            ),
            ldie(
                "b1",
                DW_TAG_lexical_block,
                vec![
                    (DW_AT_low_pc, V::Addr(0x1010)),
                    (DW_AT_high_pc, V::Data4(0x10)),
                ],
                vec![
                    die(DW_TAG_variable, vec![(DW_AT_name, V::Str("x"))], vec![]),
                    ldie(
                        "b11",
                        DW_TAG_lexical_block,
                        vec![
                            (DW_AT_low_pc, V::Addr(0x1014)),
                            (DW_AT_high_pc, V::Data4(4)),
                        ],
                        vec![die(
                            DW_TAG_variable,
                            vec![(DW_AT_name, V::Str("xx"))],
                            vec![],
                        )],
                    ),
                ],
            ),
            die(
                DW_TAG_lexical_block,
                vec![
                    (DW_AT_low_pc, V::Addr(0x1050)),
                    (DW_AT_high_pc, V::Data4(0x10)),
                ],
                vec![die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("y"))],
                    vec![],
                )],
            ),
            die(
                DW_TAG_lexical_block,
                vec![],
                vec![die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("t"))],
                    vec![],
                )],
            ),
            // A label and a nested type: skipped.
            die(DW_TAG_label, vec![(DW_AT_name, V::Str("lbl"))], vec![]),
            die(
                DW_TAG_structure_type,
                vec![(DW_AT_name, V::Str("S"))],
                vec![die(DW_TAG_member, vec![(DW_AT_name, V::Str("m"))], vec![])],
            ),
        ],
    );
    let other = die(
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("g")),
            (DW_AT_low_pc, V::Addr(0x1100)),
            (DW_AT_high_pc, V::Data4(0x10)),
        ],
        vec![die(
            DW_TAG_variable,
            vec![(DW_AT_name, V::Str("gv"))],
            vec![],
        )],
    );
    let cu = die(
        DW_TAG_compile_unit,
        vec![
            (DW_AT_name, V::Str("t.c")),
            (DW_AT_low_pc, V::Addr(0)),
            (DW_AT_high_pc, V::Data4(0x2000)),
        ],
        vec![int_type(), f, other],
    );
    build(version, &[cu])
}

#[test]
fn basic_scopes_and_kinds() {
    for version in [4u16, 5] {
        let b = basic(version);
        let r = built_resolver(&b, 0);
        let secs = b.sections();
        let items = scope_items(r, 0x1015, b.at("f"), 0).unwrap();
        assert_eq!(
            names(secs, &items),
            vec![
                "S3:2:", "V2:2:xx", "S3:1:", "V2:1:x", "S1:0:f", "V1:0:a", "V4:0:", "V2:0:b",
                "V3:0:s", "V3:0:tls", "V2:0:c", "V2:0:o", "V2:0:e", "V2:0:ext", "V2:0:t",
            ],
            "{:#?}",
            render(secs, &items)
        );
        // From the unit root: the same records.
        let from_root = scope_items(r, 0x1015, 0, 0).unwrap();
        assert_eq!(items, from_root);
        // Batches of every size give the same records.
        for n in 1..5 {
            assert_eq!(items, scope_items(r, 0x1015, b.at("f"), n).unwrap());
        }
        let f = scope_at(&items, 0);
        assert_eq!(f.kind, SCOPE_FUNCTION);
        assert_eq!(
            (f.low, f.high, f.entry, f.decl_line),
            (0x1000, 0x1100, 0x1000, 10)
        );
        assert_eq!(f.frame, b.at("f") as u64);
        assert_eq!(f.die, b.at("f") as u64);
        match f.frame_base {
            Loc::Expr(e) => {
                assert_eq!(e.sec, EXPR_INFO);
                assert_eq!(expr_bytes(secs, e).unwrap(), &[DW_OP_call_frame_cfa]);
            }
            other => panic!("frame base {other:?}"),
        }
        let inner = scope_at(&items, 2);
        assert_eq!(
            (inner.kind, inner.low, inner.high, inner.frame),
            (SCOPE_BLOCK, 0x1014, 0x1018, b.at("f") as u64)
        );
        assert_eq!(inner.die, b.at("b11") as u64);
        assert_eq!(inner.frame_base, Loc::OptimizedOut);
        let a = var(&items, secs, "a");
        assert_eq!(
            a.ty,
            DieRef {
                kind: REF_UNIT,
                offset: b.at("int") as u64
            }
        );
        assert_eq!(a.decl_line, 10);
        assert_eq!(a.flags & VF_HAS_DECL, VF_HAS_DECL);
        assert_eq!(a.scope, b.at("f") as u64);
        match a.loc {
            Loc::Expr(e) => assert_eq!(expr_bytes(secs, e).unwrap(), &[DW_OP_fbreg, 0x6c]),
            other => panic!("{other:?}"),
        }
        assert_eq!(var(&items, secs, "s").loc, Loc::Address(0x4010));
        let tls = var(&items, secs, "tls");
        assert_eq!(tls.flags & VF_TLS, VF_TLS);
        assert!(matches!(tls.loc, Loc::Expr(_)));
        assert_eq!(var(&items, secs, "c").loc, Loc::Const(7));
        assert_eq!(var(&items, secs, "o").loc, Loc::OptimizedOut);
        assert_eq!(var(&items, secs, "e").loc, Loc::OptimizedOut);
        let ext = var(&items, secs, "ext");
        assert_eq!(
            ext.flags & (VF_EXTERNAL | VF_DECLARATION),
            VF_EXTERNAL | VF_DECLARATION
        );
        assert_eq!(var(&items, secs, "b").ty.kind, REF_UNIT);
        assert_eq!(var(&items, secs, "c").ty, NO_REF);
        // The other block and the function's start.
        let items = scope_items(r, 0x1055, 0, 0).unwrap();
        assert_eq!(
            names(secs, &items)[..2],
            ["S3:1:".to_string(), "V2:1:y".to_string()]
        );
        let items = scope_items(r, 0x1000, 0, 0).unwrap();
        assert_eq!(names(secs, &items)[0], "S1:0:f");
        // Another function, and a pc in no function.
        let items = scope_items(r, 0x1105, 0, 0).unwrap();
        assert_eq!(names(secs, &items), vec!["S1:0:g", "V2:0:gv"]);
        assert_eq!(scope_items(r, 0x1500, 0, 0).unwrap(), vec![]);
        assert_eq!(scope_items(r, 0x1500, b.at("f"), 0), Err(Error::NotInScope));
        assert_eq!(scope_items(r, 0x1015, b.at("b1"), 0), Err(Error::BadStart));
        // The path stack must hold the nesting.
        let mut small = [EMPTY_ENTRY; 2];
        assert_eq!(
            scope_items_with(r, 0x1015, b.at("f"), 0, &mut small),
            Err(Error::TooDeep)
        );
        let mut three = [EMPTY_ENTRY; 3];
        assert_eq!(
            scope_items_with(r, 0x1015, b.at("f"), 0, &mut three).unwrap(),
            items_at(&b, 0x1015)
        );
    }
}

fn items_at(b: &Built, pc: u64) -> Vec<Item> {
    scope_items(built_resolver(b, 0), pc, b.at("f"), 0).unwrap()
}

#[test]
fn const_value_forms() {
    let consts = vec![
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("d1")),
                (DW_AT_const_value, V::Data1(0xff)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("d2")),
                (DW_AT_const_value, V::Data2(0xfffe)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![(DW_AT_name, V::Str("d4")), (DW_AT_const_value, V::Data4(5))],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("d8")),
                (DW_AT_const_value, V::Data8(1 << 40)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("sd")),
                (DW_AT_const_value, V::Sdata(-3)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("ud")),
                (DW_AT_const_value, V::Udata(300)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("d16")),
                (DW_AT_const_value, V::Data16(1, 2)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("blk")),
                (DW_AT_const_value, V::Block1(vec![1, 2, 3])),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("str")),
                (DW_AT_const_value, V::Str("hello")),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("bad")),
                (DW_AT_const_value, V::Flag(true)),
            ],
            vec![],
        ),
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("badloc")),
                (DW_AT_location, V::Flag(true)),
            ],
            vec![],
        ),
        // A location wins over a constant.
        die(
            DW_TAG_variable,
            vec![
                (DW_AT_name, V::Str("both")),
                (DW_AT_const_value, V::Data1(1)),
                (DW_AT_location, V::Exprloc(vec![DW_OP_reg0])),
            ],
            vec![],
        ),
    ];
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("f")),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Addr(0x1010)),
        ],
        consts,
    );
    let b = build(5, &[die(DW_TAG_compile_unit, vec![], vec![f])]);
    let secs = b.sections();
    let items = items_at(&b, 0x1000);
    assert_eq!(var(&items, secs, "d1").loc, Loc::Const(0xff));
    assert_eq!(var(&items, secs, "d2").loc, Loc::Const(0xfffe));
    assert_eq!(var(&items, secs, "d4").loc, Loc::Const(5));
    assert_eq!(var(&items, secs, "d8").loc, Loc::Const(1 << 40));
    assert_eq!(var(&items, secs, "sd").loc, Loc::ConstSigned(-3));
    assert_eq!(var(&items, secs, "ud").loc, Loc::Const(300));
    assert_eq!(var(&items, secs, "d16").loc, Loc::Const16(1, 2));
    match var(&items, secs, "blk").loc {
        Loc::ConstBlock(off, len) => assert_eq!(&b.info[off..off + len], &[1, 2, 3]),
        other => panic!("{other:?}"),
    }
    match var(&items, secs, "str").loc {
        Loc::ConstString(n) => assert_eq!(text(secs, n), "hello"),
        other => panic!("{other:?}"),
    }
    assert_eq!(var(&items, secs, "bad").loc, Loc::Invalid);
    assert_eq!(var(&items, secs, "badloc").loc, Loc::Invalid);
    assert!(matches!(var(&items, secs, "both").loc, Loc::Expr(_)));
    // high_pc as an address works too.
    assert_eq!(scope_at(&items, 0).high, 0x1010);
}

/// `.debug_loc` (DWARF 4): base address selection, pairs, an empty
/// expression, the end.
#[test]
fn location_lists_v4() {
    let mut loc = Asm::new();
    // List 0: relative to the unit base (0x1000).
    loc.u64(0x0).u64(0x10).u16(1).u8(DW_OP_reg0);
    loc.u64(0x10).u64(0x20).u16(0);
    loc.u64(!0).u64(0x5000); // base address selection
    loc.u64(0x0).u64(0x8).u16(2).u8(DW_OP_fbreg).u8(0x70);
    loc.u64(0).u64(0);
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("f")),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Data4(0x5000)),
        ],
        vec![
            die(
                DW_TAG_variable,
                vec![(DW_AT_name, V::Str("v")), (DW_AT_location, V::SecOffset(0))],
                vec![],
            ),
            // DWARF 3 style: a data4 location list pointer.
            die(
                DW_TAG_variable,
                vec![(DW_AT_name, V::Str("w")), (DW_AT_location, V::Data4(0))],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("bad")),
                    (DW_AT_location, V::SecOffset(9999)),
                ],
                vec![],
            ),
        ],
    );
    let cu = die(
        DW_TAG_compile_unit,
        vec![(DW_AT_low_pc, V::Addr(0x1000))],
        vec![f],
    );
    let mut b = build(4, &[cu]);
    b.loc = loc.0;
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let at = |pc: u64| scope_items(r, pc, b.at("f"), 0);
    let items = at(0x1004).unwrap();
    match var(&items, secs, "v").loc {
        Loc::Expr(e) => {
            assert_eq!((e.sec, e.begin, e.end), (EXPR_LOC, 0x1000, 0x1010));
            assert_eq!(expr_bytes(secs, e).unwrap(), &[DW_OP_reg0]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(var(&items, secs, "w").loc, var(&items, secs, "v").loc);
    // An empty expression, and no entry: optimized out.
    assert_eq!(var(&at(0x1014).unwrap(), secs, "v").loc, Loc::OptimizedOut);
    assert_eq!(var(&at(0x1030).unwrap(), secs, "v").loc, Loc::OptimizedOut);
    match var(&at(0x5004).unwrap(), secs, "v").loc {
        Loc::Expr(e) => assert_eq!(
            (e.begin, e.end, expr_bytes(secs, e).unwrap()),
            (0x5000, 0x5008, &[DW_OP_fbreg, 0x70][..])
        ),
        other => panic!("{other:?}"),
    }
    // A list offset outside the section: that variable's location is invalid.
    assert_eq!(var(&at(0x5009).unwrap(), secs, "bad").loc, Loc::Invalid);
}

/// `.debug_loclists` (DWARF 5) with `DW_FORM_loclistx`, `.debug_addr`, and
/// every entry kind; `.debug_rnglists` with `DW_FORM_rnglistx`.
#[test]
fn location_lists_v5() {
    // .debug_addr: header (8 bytes), then addresses.
    let mut addr = Asm::new();
    addr.u32(4 + 8 * 4).u16(5).u8(8).u8(0);
    addr.u64(0x3000).u64(0x3100).u64(0x4000).u64(0xc100);
    // .debug_loclists: header (12 bytes), 2 offsets, lists.
    let mut ll = Asm::new();
    ll.u32(0).u16(5).u8(8).u8(0).u32(2);
    let offs = ll.len();
    ll.u32(0).u32(0);
    let l0 = ll.len();
    ll.u8(DW_LLE_offset_pair)
        .uleb(0)
        .uleb(0x10)
        .uleb(1)
        .u8(DW_OP_reg0); // unit base 0x1000
    ll.u8(DW_LLE_base_addressx).uleb(0); // base 0x3000
    ll.u8(DW_LLE_offset_pair)
        .uleb(0)
        .uleb(0x10)
        .uleb(1)
        .u8(DW_OP_reg5);
    ll.u8(DW_LLE_startx_endx).uleb(1).uleb(2).uleb(1).u8(0x51);
    ll.u8(DW_LLE_startx_length)
        .uleb(2)
        .uleb(0x10)
        .uleb(1)
        .u8(0x52);
    ll.u8(DW_LLE_start_end)
        .u64(0x6000)
        .u64(0x6010)
        .uleb(1)
        .u8(0x53);
    ll.u8(DW_LLE_start_length)
        .u64(0x7000)
        .uleb(0x10)
        .uleb(1)
        .u8(0x54);
    ll.u8(DW_LLE_base_address).u64(0x8000);
    ll.u8(DW_LLE_GNU_view_pair).uleb(1).uleb(2);
    ll.u8(DW_LLE_offset_pair).uleb(0).uleb(4).uleb(1).u8(0x56);
    ll.u8(DW_LLE_default_location).uleb(1).u8(0x57);
    ll.u8(DW_LLE_end_of_list);
    let l1 = ll.len();
    ll.u8(DW_LLE_start_end)
        .u64(0x1000)
        .u64(0x1004)
        .uleb(1)
        .u8(0x58);
    ll.u8(DW_LLE_end_of_list);
    let total = ll.len() as u32 - 4;
    ll.patch32(0, total);
    ll.patch32(offs, (l0 - 12) as u32);
    ll.patch32(offs + 4, (l1 - 12) as u32);
    // .debug_rnglists: header, 1 offset, a list of two ranges.
    let mut rl = Asm::new();
    rl.u32(0).u16(5).u8(8).u8(0).u32(1).u32(4);
    rl.u8(DW_RLE_start_length).u64(0xb000).uleb(0x10);
    rl.u8(DW_RLE_startx_length).uleb(3).uleb(0x20); // 0xc100..0xc120
    rl.u8(DW_RLE_end_of_list);
    let total = rl.len() as u32 - 4;
    rl.patch32(0, total);
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("f")),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Data4(0x9000)),
        ],
        vec![
            die(
                DW_TAG_variable,
                vec![(DW_AT_name, V::Str("v")), (DW_AT_location, V::Loclistx(0))],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("w")),
                    (DW_AT_location, V::SecOffset(l1 as u32)),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("bad")),
                    (DW_AT_location, V::Loclistx(7)),
                ],
                vec![],
            ),
        ],
    );
    let g = ldie(
        "g",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("g")),
            (DW_AT_ranges, V::Rnglistx(0)),
            (DW_AT_low_pc_dummy(), V::Udata(0)),
        ],
        vec![die(
            DW_TAG_variable,
            vec![(DW_AT_name, V::Str("gv"))],
            vec![],
        )],
    );
    let cu = die(
        DW_TAG_compile_unit,
        vec![
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_addr_base, V::SecOffset(8)),
            (DW_AT_loclists_base, V::SecOffset(12)),
            (DW_AT_rnglists_base, V::SecOffset(12)),
        ],
        vec![f, g],
    );
    let mut b = build(5, &[cu]);
    b.addr = addr.0;
    b.loclists = ll.0;
    b.rnglists = rl.0;
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let loc_at = |pc: u64, name: &str| -> Loc {
        let items = scope_items(r, pc, b.at("f"), 0).unwrap();
        var(&items, secs, name).loc
    };
    let bytes = |l: Loc| -> (u64, u64, Vec<u8>) {
        match l {
            Loc::Expr(e) => {
                assert_eq!(e.sec, EXPR_LOCLISTS);
                (e.begin, e.end, expr_bytes(secs, e).unwrap().to_vec())
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        bytes(loc_at(0x1008, "v")),
        (0x1000, 0x1010, vec![DW_OP_reg0])
    );
    assert_eq!(
        bytes(loc_at(0x3008, "v")),
        (0x3000, 0x3010, vec![DW_OP_reg5])
    );
    assert_eq!(bytes(loc_at(0x3100, "v")), (0x3100, 0x4000, vec![0x51]));
    assert_eq!(bytes(loc_at(0x400f, "v")), (0x4000, 0x4010, vec![0x52]));
    assert_eq!(bytes(loc_at(0x6000, "v")), (0x6000, 0x6010, vec![0x53]));
    assert_eq!(bytes(loc_at(0x7004, "v")), (0x7000, 0x7010, vec![0x54]));
    assert_eq!(bytes(loc_at(0x8002, "v")), (0x8000, 0x8004, vec![0x56]));
    // Elsewhere the default entry applies.
    assert_eq!(bytes(loc_at(0x8800, "v")), (0, u64::MAX, vec![0x57]));
    assert_eq!(bytes(loc_at(0x1002, "w")), (0x1000, 0x1004, vec![0x58]));
    assert_eq!(loc_at(0x1004, "w"), Loc::OptimizedOut);
    // A list index past the offsets array: invalid.
    assert_eq!(loc_at(0x1000, "bad"), Loc::Invalid);
    // Range lists: the second range holds the pc; entry is the first range.
    let items = scope_items(r, 0xc110, 0, 0).unwrap();
    let s = scope_at(&items, 0);
    assert_eq!((s.low, s.high, s.entry), (0xc100, 0xc120, 0xb000));
    assert_eq!(text(secs, s.name), "g");
    assert_eq!(scope_items(r, 0xc110, b.at("g"), 0).unwrap(), items);
}

// An attribute the scanner ignores, to give `g` a second attribute.
#[allow(non_snake_case)]
fn DW_AT_low_pc_dummy() -> u64 {
    DW_AT_decl_column
}

/// Abstract instances: an inlined call with a nested inlined call, concrete
/// parameters naming abstract ones, an abstract variable with no concrete
/// DIE (inherited), an abstract block nobody refers to (its variable
/// inherited), and an out-of-line instance of the inline function.
fn inlining() -> Built {
    let inl2 = ldie(
        "inl2",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("inl2")),
            (DW_AT_inline, V::Data1(3)),
            (DW_AT_decl_line, V::Data1(5)),
        ],
        vec![ldie(
            "k",
            DW_TAG_formal_parameter,
            vec![(DW_AT_name, V::Str("k")), (DW_AT_type, V::Ref("int"))],
            vec![],
        )],
    );
    let inl = ldie(
        "inl",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("inl")),
            (DW_AT_inline, V::Data1(3)),
            (DW_AT_decl_line, V::Data1(20)),
        ],
        vec![
            ldie(
                "p",
                DW_TAG_formal_parameter,
                vec![
                    (DW_AT_name, V::Str("p")),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_decl_line, V::Data1(20)),
                ],
                vec![],
            ),
            ldie(
                "q",
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("q")),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_const_value, V::Data1(9)),
                ],
                vec![],
            ),
            ldie(
                "ab",
                DW_TAG_lexical_block,
                vec![],
                vec![die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("r"))],
                    vec![],
                )],
            ),
            ldie(
                "ab2",
                DW_TAG_lexical_block,
                vec![],
                vec![ldie(
                    "z",
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("z"))],
                    vec![],
                )],
            ),
        ],
    );
    let outer = ldie(
        "outer",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("outer")),
            (DW_AT_low_pc, V::Addr(0x2000)),
            (DW_AT_high_pc, V::Data4(0x100)),
        ],
        vec![
            die(DW_TAG_variable, vec![(DW_AT_name, V::Str("ov"))], vec![]),
            ldie(
                "call",
                DW_TAG_inlined_subroutine,
                vec![
                    (DW_AT_abstract_origin, V::Ref("inl")),
                    (DW_AT_entry_pc, V::Addr(0x2012)),
                    (DW_AT_low_pc, V::Addr(0x2010)),
                    (DW_AT_high_pc, V::Data4(0x20)),
                    (DW_AT_call_file, V::Data1(1)),
                    (DW_AT_call_line, V::Data1(42)),
                    (DW_AT_call_column, V::Data1(7)),
                ],
                vec![
                    die(
                        DW_TAG_formal_parameter,
                        vec![
                            (DW_AT_abstract_origin, V::Ref("p")),
                            (DW_AT_location, V::Exprloc(vec![DW_OP_reg5])),
                        ],
                        vec![],
                    ),
                    // The concrete block for "ab2", not containing the pc.
                    die(
                        DW_TAG_lexical_block,
                        vec![
                            (DW_AT_abstract_origin, V::Ref("ab2")),
                            (DW_AT_low_pc, V::Addr(0x2028)),
                            (DW_AT_high_pc, V::Data4(4)),
                        ],
                        vec![die(
                            DW_TAG_variable,
                            vec![(DW_AT_abstract_origin, V::Ref("z"))],
                            vec![],
                        )],
                    ),
                    ldie(
                        "call2",
                        DW_TAG_inlined_subroutine,
                        vec![
                            (DW_AT_abstract_origin, V::Ref("inl2")),
                            (DW_AT_low_pc, V::Addr(0x2018)),
                            (DW_AT_high_pc, V::Data4(8)),
                            (DW_AT_call_line, V::Data1(22)),
                        ],
                        vec![die(
                            DW_TAG_formal_parameter,
                            vec![
                                (DW_AT_abstract_origin, V::Ref("k")),
                                (DW_AT_const_value, V::Sdata(-1)),
                            ],
                            vec![],
                        )],
                    ),
                ],
            ),
        ],
    );
    let ool = ldie(
        "ool",
        DW_TAG_subprogram,
        vec![
            (DW_AT_abstract_origin, V::Ref("inl")),
            (DW_AT_low_pc, V::Addr(0x3000)),
            (DW_AT_high_pc, V::Data4(0x10)),
            (DW_AT_frame_base, V::Exprloc(vec![DW_OP_call_frame_cfa])),
        ],
        vec![die(
            DW_TAG_formal_parameter,
            vec![
                (DW_AT_abstract_origin, V::Ref("p")),
                (DW_AT_location, V::Exprloc(vec![DW_OP_reg0])),
            ],
            vec![],
        )],
    );
    build(
        4,
        &[die(
            DW_TAG_compile_unit,
            vec![],
            vec![int_type(), inl2, inl, outer, ool],
        )],
    )
}

#[test]
fn inlined_calls_and_abstract_origins() {
    let b = inlining();
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let items = scope_items(r, 0x201a, b.at("outer"), 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec![
            "S2:2:inl2",
            "V1:2:k",
            "S2:1:inl",
            "V1:1:p",
            "V2:1:q",
            "V2:1:r",
            "S1:0:outer",
            "V2:0:ov"
        ],
        "{:#?}",
        render(secs, &items)
    );
    let inner = scope_at(&items, 2);
    assert_eq!(
        (inner.call_line, inner.frame, inner.decl_line),
        (22, b.at("outer") as u64, 5)
    );
    assert_eq!(
        inner.origin,
        DieRef {
            kind: REF_UNIT,
            offset: b.at("inl2") as u64
        }
    );
    let mid = scope_at(&items, 1);
    assert_eq!((mid.call_file, mid.call_line, mid.call_column), (1, 42, 7));
    assert_eq!((mid.low, mid.high, mid.entry), (0x2010, 0x2030, 0x2012));
    assert_eq!(var(&items, secs, "k").loc, Loc::ConstSigned(-1));
    let p = var(&items, secs, "p");
    assert_eq!((p.flags & VF_INHERITED, p.decl_line), (0, 20));
    assert_eq!(
        p.ty,
        DieRef {
            kind: REF_UNIT,
            offset: b.at("int") as u64
        }
    );
    let q = var(&items, secs, "q");
    assert_eq!(q.flags & VF_INHERITED, VF_INHERITED);
    assert_eq!(q.die, b.at("q") as u64);
    assert_eq!(q.loc, Loc::Const(9));
    assert_eq!(var(&items, secs, "r").flags & VF_INHERITED, VF_INHERITED);
    // In the concrete block of "ab2", z is its own (not inherited).
    let items = scope_items(r, 0x2029, 0, 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec![
            "S3:2:",
            "V2:2:z",
            "S2:1:inl",
            "V1:1:p",
            "V2:1:q",
            "V2:1:r",
            "S1:0:outer",
            "V2:0:ov"
        ],
    );
    assert_eq!(var(&items, secs, "z").flags & VF_INHERITED, 0);
    // The out-of-line instance: name from the origin, inherited q and r.
    let items = scope_items(r, 0x3004, 0, 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec!["S1:0:inl", "V1:0:p", "V2:0:q", "V2:0:r", "V2:0:z"]
    );
    let f = scope_at(&items, 0);
    assert_eq!(f.decl_line, 20);
    assert!(matches!(f.frame_base, Loc::Expr(_)));
    // Frames split at inlined calls.
    let fr = frames(&scope_items(r, 0x201a, 0, 0).unwrap());
    assert_eq!(fr.len(), 3);
    assert_eq!(fr[0].vars.len(), 1);
}

/// C++: a member function defined outside its class (specification), an
/// artificial `this`, a static member definition, and a function in a
/// namespace found from the unit root.
#[test]
fn specification_chain_and_namespaces() {
    let class = die(
        DW_TAG_class_type,
        vec![(DW_AT_name, V::Str("C"))],
        vec![
            ldie(
                "decl",
                DW_TAG_subprogram,
                vec![
                    (DW_AT_name, V::Str("m")),
                    (DW_AT_linkage_name, V::Str("_ZN1C1mEv")),
                    (DW_AT_decl_line, V::Data1(3)),
                    (DW_AT_declaration, V::Present),
                ],
                vec![],
            ),
            ldie(
                "smem",
                DW_TAG_member,
                vec![
                    (DW_AT_name, V::Str("count")),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_declaration, V::Present),
                ],
                vec![],
            ),
        ],
    );
    let def = ldie(
        "def",
        DW_TAG_subprogram,
        vec![
            (DW_AT_specification, V::Ref("decl")),
            (DW_AT_low_pc, V::Addr(0x100)),
            (DW_AT_high_pc, V::Data4(0x10)),
        ],
        vec![
            die(
                DW_TAG_formal_parameter,
                vec![
                    (DW_AT_name, V::Str("this")),
                    (DW_AT_artificial, V::Present),
                    (DW_AT_type, V::Sig8(0xabcd)),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_specification, V::Ref("smem")),
                    (
                        DW_AT_location,
                        V::Exprloc(vec![DW_OP_addr, 0, 0x50, 0, 0, 0, 0, 0, 0]),
                    ),
                ],
                vec![],
            ),
        ],
    );
    let ns = die(
        DW_TAG_namespace,
        vec![(DW_AT_name, V::Str("ns"))],
        vec![die(
            DW_TAG_subprogram,
            vec![
                (DW_AT_name, V::Str("nf")),
                (DW_AT_low_pc, V::Addr(0x200)),
                (DW_AT_high_pc, V::Data4(0x10)),
            ],
            vec![],
        )],
    );
    let b = build(
        5,
        &[die(
            DW_TAG_compile_unit,
            vec![],
            vec![int_type(), class, def, ns],
        )],
    );
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let items = scope_items(r, 0x104, 0, 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec!["S1:0:m", "V1:0:this", "V3:0:count"]
    );
    let f = scope_at(&items, 0);
    assert_eq!(
        (text(secs, f.linkage).as_str(), f.decl_line),
        ("_ZN1C1mEv", 3)
    );
    let this = var(&items, secs, "this");
    assert_eq!(this.flags & VF_ARTIFICIAL, VF_ARTIFICIAL);
    assert_eq!(
        this.ty,
        DieRef {
            kind: REF_SIG8,
            offset: 0xabcd
        }
    );
    let count = var(&items, secs, "count");
    assert_eq!(count.loc, Loc::Address(0x5000));
    // The declaration flag is the DIE's own, not the specification's.
    assert_eq!(count.flags & VF_DECLARATION, 0);
    assert_eq!(count.ty.kind, REF_UNIT);
    let items = scope_items(r, 0x204, 0, 0).unwrap();
    assert_eq!(names(secs, &items), vec!["S1:0:nf"]);
}

/// A variable whose abstract origin is in another unit (`DW_FORM_ref_addr`):
/// reported as pending, finished with `attrs::describe` in that unit.
#[test]
fn cross_unit_origin() {
    let u1 = die(
        DW_TAG_compile_unit,
        vec![],
        vec![
            int_type(),
            ldie(
                "abs",
                DW_TAG_variable,
                vec![
                    (DW_AT_name, V::Str("far")),
                    (DW_AT_type, V::Ref("int")),
                    (DW_AT_decl_line, V::Data1(77)),
                ],
                vec![],
            ),
        ],
    );
    let u2 = die(
        DW_TAG_compile_unit,
        vec![],
        vec![ldie(
            "f",
            DW_TAG_subprogram,
            vec![
                (DW_AT_name, V::Str("f")),
                (DW_AT_low_pc, V::Addr(0x100)),
                (DW_AT_high_pc, V::Data4(0x10)),
            ],
            vec![
                die(
                    DW_TAG_variable,
                    vec![
                        (DW_AT_abstract_origin, V::RefAddr("abs")),
                        (DW_AT_location, V::Exprloc(vec![DW_OP_reg0])),
                    ],
                    vec![],
                ),
                die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("t")), (DW_AT_type, V::RefAddr("int"))],
                    vec![],
                ),
            ],
        )],
    );
    let b = build(4, &[u1, u2]);
    let secs = b.sections();
    let r2 = built_resolver(&b, 1);
    let items = scope_items(r2, 0x104, b.at("f"), 0).unwrap();
    let Item::Var(v) = items[1] else { panic!() };
    assert!(v.name.is_none());
    assert_eq!(
        v.pending,
        DieRef {
            kind: REF_INFO,
            offset: b.at("abs") as u64
        }
    );
    assert!(matches!(v.loc, Loc::Expr(_)));
    let r1 = built_resolver(&b, 0);
    let d = attrs::describe(r1, v.pending.offset).unwrap();
    assert_eq!(
        (text(secs, d.name).as_str(), d.decl_line, d.tag),
        ("far", 77, DW_TAG_variable)
    );
    assert_eq!(
        d.ty,
        DieRef {
            kind: REF_UNIT,
            offset: b.at("int") as u64
        }
    );
    assert_eq!(
        var(&items, secs, "t").ty,
        DieRef {
            kind: REF_INFO,
            offset: b.at("int") as u64
        }
    );
    // A ref_addr into the same unit is local.
    let items = scope_items(r2, 0x104, 0, 0).unwrap();
    assert_eq!(items.len(), 3);
}

/// Range lists in DWARF 4 `.debug_ranges` for a block; a nested
/// subprogram containing the pc starts its own frame.
#[test]
fn ranges_v4_and_nested_function() {
    let mut ranges = Asm::new();
    ranges.u64(0x10).u64(0x20);
    ranges.u64(!0).u64(0x9000);
    ranges.u64(0x0).u64(0x10);
    ranges.u64(0).u64(0);
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("f")),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Data4(0x9000)),
        ],
        vec![
            die(DW_TAG_variable, vec![(DW_AT_name, V::Str("fv"))], vec![]),
            die(
                DW_TAG_lexical_block,
                vec![(DW_AT_ranges, V::SecOffset(0))],
                vec![die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("bv"))],
                    vec![],
                )],
            ),
            ldie(
                "nested",
                DW_TAG_subprogram,
                vec![
                    (DW_AT_name, V::Str("nested")),
                    (DW_AT_low_pc, V::Addr(0x2000)),
                    (DW_AT_high_pc, V::Data4(0x10)),
                ],
                vec![die(
                    DW_TAG_variable,
                    vec![(DW_AT_name, V::Str("nv"))],
                    vec![],
                )],
            ),
        ],
    );
    let cu = die(
        DW_TAG_compile_unit,
        vec![(DW_AT_low_pc, V::Addr(0x1000))],
        vec![f],
    );
    let mut b = build(4, &[cu]);
    b.ranges = ranges.0;
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let items = scope_items(r, 0x1015, b.at("f"), 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec!["S3:1:", "V2:1:bv", "S1:0:f", "V2:0:fv"]
    );
    let s = scope_at(&items, 1);
    assert_eq!((s.low, s.high, s.entry), (0x1010, 0x1020, 0x1010));
    let items = scope_items(r, 0x9004, b.at("f"), 0).unwrap();
    assert_eq!(scope_at(&items, 1).low, 0x9000);
    let items = scope_items(r, 0x2004, b.at("f"), 0).unwrap();
    assert_eq!(names(secs, &items), vec!["S1:0:nested", "V2:0:nv"]);
    assert_eq!(scope_at(&items, 0).frame, b.at("nested") as u64);
}

/// Malformed input: bad references, a reference cycle, truncation, wrong
/// start offsets, a corrupt state. Errors, never panics or hangs.
#[test]
fn malformed() {
    let f = ldie(
        "f",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("f")),
            (DW_AT_low_pc, V::Addr(0x100)),
            (DW_AT_high_pc, V::Data4(0x10)),
        ],
        vec![
            ldie(
                "cyc",
                DW_TAG_variable,
                vec![(DW_AT_abstract_origin, V::Ref("cyc"))],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![
                    (DW_AT_abstract_origin, V::RefRaw(0xffff)),
                    (DW_AT_name, V::Str("bad")),
                ],
                vec![],
            ),
            die(
                DW_TAG_variable,
                vec![(DW_AT_type, V::RefRaw(0xffff_ffff))],
                vec![],
            ),
        ],
    );
    let b = build(4, &[die(DW_TAG_compile_unit, vec![], vec![f])]);
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    let items = scope_items(r, 0x104, 0, 0).unwrap();
    assert_eq!(items.len(), 4);
    let Item::Var(bad) = items[2] else { panic!() };
    assert_eq!(text(secs, bad.name), "bad");
    assert_eq!(bad.pending.kind, ldb_symbols::REF_INVALID);
    let Item::Var(t) = items[3] else { panic!() };
    assert_eq!(t.ty.kind, ldb_symbols::REF_INVALID);
    // Start offsets that are not a DIE.
    assert!(scope_items(r, 0x104, 1, 0).is_err());
    assert!(scope_items(r, 0x104, 1 << 30, 0).is_err());
    // A state whose path index is beyond the stack.
    let mut path = [EMPTY_ENTRY; 4];
    let mut st = scope::start(0x104, 0);
    st.phase = scope::PH_SCOPE;
    st.depth = 9;
    st.cur = 8;
    assert_eq!(scope::next_item(r, st, &mut path), Err(Error::BadState));
    st.phase = 200;
    assert_eq!(scope::next_item(r, st, &mut path), Ok(None));
    // Every truncation of the unit.
    let full = b.info.clone();
    for cut in 0..full.len() {
        let mut bb = build(4, &[die(DW_TAG_compile_unit, vec![], vec![])]);
        bb.info = full[..cut].to_vec();
        bb.abbrev = b.abbrev.clone();
        let Ok(h) = ldb_dwarf::unit::unit_header_at(&bb.info, 0) else {
            continue;
        };
        let ab = ldb_dwarf::Abbrevs::unindexed(&bb.abbrev, h.abbrev_offset as usize);
        let Ok(unit) = ldb_dwarf::Unit::new(&bb.info, h, ab) else {
            continue;
        };
        let rr = Resolver {
            unit,
            secs: bb.sections(),
            bases: unit.bases(&[]).unwrap_or(r.bases),
            src: 0,
        };
        let _ = scope_items(rr, 0x104, 0, 0);
    }
}

// ---------------------------------------------------------------------------
// Line programs

/// A DWARF 4 or 5 line program builder.
struct LineAsm {
    ops: Asm,
    line: i64,
}

impl LineAsm {
    fn new() -> LineAsm {
        LineAsm {
            ops: Asm::new(),
            line: 1,
        }
    }
    fn addr(&mut self, a: u64) -> &mut Self {
        self.ops.u8(0).uleb(9).u8(2).u64(a);
        self
    }
    fn line(&mut self, l: i64) -> &mut Self {
        self.ops.u8(3).sleb(l - self.line);
        self.line = l;
        self
    }
    fn file(&mut self, f: u64) -> &mut Self {
        self.ops.u8(4).uleb(f);
        self
    }
    fn stmt(&mut self) -> &mut Self {
        self.ops.u8(6);
        self
    }
    fn pe(&mut self) -> &mut Self {
        self.ops.u8(0x0a);
        self
    }
    fn copy(&mut self) -> &mut Self {
        self.ops.u8(1);
        self
    }
    fn adv(&mut self, n: u64) -> &mut Self {
        self.ops.u8(2).uleb(n);
        self
    }
    /// A row at line `l`, `n` bytes after the previous one.
    fn row(&mut self, n: u64, l: i64) -> &mut Self {
        self.adv(n).line(l).copy()
    }
    fn end(&mut self, n: u64) -> &mut Self {
        self.adv(n);
        self.ops.u8(0).uleb(1).u8(1);
        self.line = 1;
        self
    }
}

const STD_LENGTHS: [u8; 12] = [0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];

/// A v4 program with include directories `dirs` and files (name, dir).
fn program_v4(dirs: &[&str], files: &[(&str, u64)], ops: &[u8]) -> Vec<u8> {
    let mut h = Asm::new();
    h.u8(1)
        .u8(1)
        .u8(1)
        .u8(0xfb)
        .u8(14)
        .u8(13)
        .bytes(&STD_LENGTHS);
    for d in dirs {
        h.cstr(d);
    }
    h.u8(0);
    for (f, d) in files {
        h.cstr(f).uleb(*d).uleb(0).uleb(0);
    }
    h.u8(0);
    let mut a = Asm::new();
    a.u32(0).u16(4).u32(h.len() as u32).bytes(&h.0).bytes(ops);
    let n = a.len() as u32 - 4;
    a.patch32(0, n);
    a.0
}

/// A v5 program: directories and files as inline strings.
fn program_v5(dirs: &[&str], files: &[(&str, u64)], ops: &[u8]) -> Vec<u8> {
    let mut h = Asm::new();
    h.u8(1)
        .u8(1)
        .u8(1)
        .u8(0xfb)
        .u8(14)
        .u8(13)
        .bytes(&STD_LENGTHS);
    h.u8(1).uleb(1).uleb(0x08).uleb(dirs.len() as u64);
    for d in dirs {
        h.cstr(d);
    }
    h.u8(2)
        .uleb(1)
        .uleb(0x08)
        .uleb(2)
        .uleb(0x0f)
        .uleb(files.len() as u64);
    for (f, d) in files {
        h.cstr(f).uleb(*d);
    }
    let mut a = Asm::new();
    a.u32(0)
        .u16(5)
        .u8(8)
        .u8(0)
        .u32(h.len() as u32)
        .bytes(&h.0)
        .bytes(ops);
    let n = a.len() as u32 - 4;
    a.patch32(0, n);
    a.0
}

#[test]
fn path_matching() {
    let m = |u: &str, comp: &str, dir: &str, name: &str| {
        path_matches(
            u.as_bytes(),
            comp.as_bytes(),
            dir.as_bytes(),
            name.as_bytes(),
        )
    };
    assert!(m("foo.c", "/home/x", "src", "foo.c"));
    assert!(m("src/foo.c", "/home/x", "src", "foo.c"));
    assert!(m("x/src/foo.c", "/home/x", "src", "foo.c"));
    assert!(m("/home/x/src/foo.c", "/home/x", "src", "foo.c"));
    assert!(!m("/x/src/foo.c", "/home/x", "src", "foo.c"));
    assert!(!m("oo.c", "/home/x", "src", "foo.c"));
    assert!(!m("rc/foo.c", "/home/x", "src", "foo.c"));
    assert!(!m("ome/x/src/foo.c", "/home/x", "src", "foo.c"));
    assert!(m("home/x/src/foo.c", "/home/x", "src", "foo.c"));
    assert!(!m("/home/x/src/foo.c/", "/home/x", "src", "foo.c"));
    assert!(!m("y/home/x/src/foo.c", "/home/x", "src", "foo.c"));
    // Absolute directory or name override what comes before.
    assert!(m(
        "/usr/include/stdio.h",
        "/home/x",
        "/usr/include",
        "stdio.h"
    ));
    assert!(!m(
        "/home/x/usr/include/stdio.h",
        "/home/x",
        "/usr/include",
        "stdio.h"
    ));
    assert!(m("/abs/a.c", "/home/x", "src", "/abs/a.c"));
    assert!(m("a.c", "", "", "a.c"));
    assert!(m("/home/x/a.c", "/home/x", "", "a.c"));
    assert!(m("x/a.c", "/home/x", "", "a.c"));
    assert!(m("sub/dir/a.c", "", "sub/dir", "a.c"));
    assert!(m("dir/a.c", "", "sub/dir", "a.c"));
    assert!(!m("ir/a.c", "", "sub/dir", "a.c"));
    // Names with directories of their own.
    assert!(m("src/foo.c", "/home/x", "", "../src/foo.c"));
    assert!(m("foo.c", "/c", "d", "sub/foo.c"));
    assert!(m("d/sub/foo.c", "/c", "d", "sub/foo.c"));
    assert!(!m("", "/c", "d", "foo.c"));
    assert!(!m("foo.c", "/c", "d", ""));
    assert!(m("/a", "", "", "/a"));
}

fn sample_ops() -> Vec<u8> {
    let mut l = LineAsm::new();
    // Sequence 1, function at 0x1000: lines 10 { , 11, 13, 11 again (a
    // second run), 14 (non-stmt), 13 (file 2), end.
    l.addr(0x1000).line(10).copy();
    l.row(4, 11).row(4, 13).row(4, 11);
    l.stmt().row(2, 14).stmt();
    l.file(2).row(2, 13).file(1);
    l.row(2, 16).end(4);
    // Sequence 2 at 0x2000: a prologue_end row, a run of 11 split by a
    // non-stmt row on 11.
    l.addr(0x2000).line(20).copy();
    l.adv(1).line(20).copy();
    l.pe().row(3, 21);
    l.stmt().row(2, 11).stmt();
    l.row(2, 11);
    l.row(2, 22).end(2);
    // A discarded function (address 0): line 11 again, ignored.
    l.addr(0).line(11).copy().end(4);
    l.ops.0
}

#[test]
fn line_queries_v4_and_v5() {
    let ops = sample_ops();
    for v5 in [false, true] {
        let data = if v5 {
            program_v5(
                &["/build", "src"],
                &[("a.c", 1), ("a.c", 1), ("b.h", 0)],
                &ops,
            )
        } else {
            program_v4(&["src"], &[("a.c", 1), ("b.h", 0)], &ops)
        };
        // In v5, file 0 is the primary file again; the files used are 1
        // (a.c) and 2 (b.h) in both versions.
        let p = LineProgram::parse(&data, 0, &[], &[]).unwrap();
        let comp: &[u8] = b"/build";
        let mut out = [0u64; 8];
        let got = line_addresses(p, b"a.c", comp, 11, false, &mut out).unwrap();
        assert_eq!(
            (got.count, got.exact, got.line, got.more),
            (3, true, 11, false)
        );
        // The run at 0x2006 starts with a non-statement row: its first
        // statement row is taken.
        assert_eq!(&out[..3], &[0x1004, 0x100c, 0x2008]);
        assert!(got.files >= 1);
        for path in ["src/a.c", "/build/src/a.c", "build/src/a.c"] {
            let g = line_addresses(p, path.as_bytes(), comp, 11, false, &mut out).unwrap();
            assert_eq!(g.count, 3, "{path}");
        }
        for path in ["/src/a.c", "rc/a.c", "a.cc", "b.c"] {
            let g = line_addresses(p, path.as_bytes(), comp, 11, false, &mut out).unwrap();
            assert_eq!((g.count, g.files), (0, 0), "{path}");
        }
        // Line 13 of a.c is one row; of b.h another.
        let g = line_addresses(p, b"a.c", comp, 13, false, &mut out).unwrap();
        assert_eq!((g.count, out[0]), (1, 0x1008));
        let g = line_addresses(p, b"b.h", comp, 13, false, &mut out).unwrap();
        assert_eq!((g.count, out[0]), (1, 0x1010));
        // Line 14 has only a non-stmt row: the next line with code is 16.
        let g = line_addresses(p, b"a.c", comp, 14, false, &mut out).unwrap();
        assert_eq!((g.count, g.exact, g.line, out[0]), (1, false, 16, 0x1012));
        // Line 12: next is 13.
        let g = line_addresses(p, b"a.c", comp, 12, false, &mut out).unwrap();
        assert_eq!((g.exact, g.line, out[0]), (false, 13, 0x1008));
        // Beyond the last line: nothing.
        let g = line_addresses(p, b"a.c", comp, 99, false, &mut out).unwrap();
        assert_eq!((g.count, g.exact, g.line), (0, false, 99));
        // Output too small.
        let mut one = [0u64; 1];
        let g = line_addresses(p, b"a.c", comp, 11, false, &mut one).unwrap();
        assert_eq!((g.count, g.more, one[0]), (1, true, 0x1004));
        // Address -> row.
        let r = row_at(p, 0x1009).unwrap().unwrap();
        assert_eq!((r.regs.address, r.regs.line, r.end), (0x1008, 13, 0x100c));
        let r = row_at(p, 0x2000).unwrap().unwrap();
        assert_eq!((r.regs.address, r.regs.line, r.end), (0x2000, 20, 0x2001));
        assert!(row_at(p, 0x1018).unwrap().is_none());
        assert!(row_at(p, 0x5000).unwrap().is_none());
        // Post-prologue: second line, prologue_end, entry.
        let pe = after_prologue(p, p.program_offset(), 0x1000, 0x1018).unwrap();
        assert_eq!(
            (pe.address, pe.rule, pe.line),
            (0x1004, RULE_SECOND_LINE, 11)
        );
        let pe = after_prologue(p, p.program_offset(), 0x2000, 0x200c).unwrap();
        assert_eq!(
            (pe.address, pe.rule, pe.line),
            (0x2004, RULE_PROLOGUE_END, 21)
        );
        let pe = after_prologue(p, p.program_offset(), 0x1000, 0x1004).unwrap();
        assert_eq!((pe.address, pe.rule, pe.line), (0x1000, RULE_ENTRY, 10));
        let pe = after_prologue(p, 0, 0x7000, 0x7010).unwrap();
        assert_eq!((pe.address, pe.rule), (0x7000, RULE_ENTRY));
    }
}

#[test]
fn line_runs_and_duplicates() {
    let mut l = LineAsm::new();
    // Two sequences at the same addresses (a duplicated function): one
    // address, not two. A run whose first row is not a statement.
    l.addr(0x1000).line(5).copy().row(4, 6).row(4, 7).end(4);
    l.addr(0x1000).line(5).copy().row(4, 6).row(4, 7).end(4);
    l.addr(0x3000)
        .line(6)
        .stmt()
        .copy()
        .stmt()
        .row(2, 6)
        .row(2, 8)
        .end(2);
    let data = program_v4(&[], &[("x.c", 0)], &l.ops.0);
    let p = LineProgram::parse(&data, 0, &[], &[]).unwrap();
    let mut out = [0u64; 8];
    let g = line_addresses(p, b"x.c", b"", 6, false, &mut out).unwrap();
    assert_eq!(&out[..g.count], &[0x1004, 0x3002]);
    // A malformed program: errors, no panic.
    for cut in 0..data.len() {
        let mut d = data.clone();
        d.truncate(cut);
        if let Ok(p) = LineProgram::parse(&d, 0, &[], &[]) {
            let _ = line_addresses(p, b"x.c", b"", 6, false, &mut out);
            let _ = row_at(p, 0x1004);
            let _ = after_prologue(p, 0, 0x1000, 0x2000);
        }
    }
}

#[test]
fn no_ref_constant() {
    assert_eq!(NO_REF.kind, REF_NONE);
}

/// An inlined call with an empty range at its entry pc holds that pc
/// (gdb 16+), unless a sibling's real range does; a lambda's `operator()`
/// inside a closure type inside its parent function is found from the root.
#[test]
fn empty_inlines_and_nested_lambdas() {
    let abs = ldie(
        "abs",
        DW_TAG_subprogram,
        vec![(DW_AT_name, V::Str("ctor")), (DW_AT_inline, V::Data1(3))],
        vec![ldie(
            "cp",
            DW_TAG_formal_parameter,
            vec![(DW_AT_name, V::Str("cp"))],
            vec![],
        )],
    );
    let abs2 = ldie(
        "abs2",
        DW_TAG_subprogram,
        vec![(DW_AT_name, V::Str("dot")), (DW_AT_inline, V::Data1(3))],
        vec![],
    );
    let main = ldie(
        "main",
        DW_TAG_subprogram,
        vec![
            (DW_AT_name, V::Str("main")),
            (DW_AT_low_pc, V::Addr(0x1000)),
            (DW_AT_high_pc, V::Data4(0x100)),
        ],
        vec![
            ldie(
                "e1",
                DW_TAG_inlined_subroutine,
                vec![
                    (DW_AT_abstract_origin, V::Ref("abs")),
                    (DW_AT_entry_pc, V::Addr(0x1010)),
                    (DW_AT_low_pc, V::Addr(0x1010)),
                    (DW_AT_high_pc, V::Addr(0x1010)),
                ],
                vec![die(
                    DW_TAG_formal_parameter,
                    vec![(DW_AT_abstract_origin, V::Ref("cp"))],
                    vec![],
                )],
            ),
            ldie(
                "real",
                DW_TAG_inlined_subroutine,
                vec![
                    (DW_AT_abstract_origin, V::Ref("abs2")),
                    (DW_AT_low_pc, V::Addr(0x1010)),
                    (DW_AT_high_pc, V::Data4(4)),
                ],
                vec![],
            ),
            ldie(
                "e2",
                DW_TAG_inlined_subroutine,
                vec![
                    (DW_AT_abstract_origin, V::Ref("abs")),
                    (DW_AT_entry_pc, V::Addr(0x1020)),
                    (DW_AT_low_pc, V::Addr(0x1020)),
                ],
                vec![],
            ),
            die(
                DW_TAG_structure_type,
                vec![],
                vec![ldie(
                    "lambda",
                    DW_TAG_subprogram,
                    vec![
                        (DW_AT_name, V::Str("operator()")),
                        (DW_AT_low_pc, V::Addr(0x2000)),
                        (DW_AT_high_pc, V::Data4(8)),
                    ],
                    vec![die(
                        DW_TAG_variable,
                        vec![(DW_AT_name, V::Str("w"))],
                        vec![],
                    )],
                )],
            ),
        ],
    );
    let b = build(
        4,
        &[die(DW_TAG_compile_unit, vec![], vec![abs, abs2, main])],
    );
    let secs = b.sections();
    let r = built_resolver(&b, 0);
    // A real range wins over the empty one at the same pc.
    let items = scope_items(r, 0x1010, 0, 0).unwrap();
    assert_eq!(names(secs, &items), vec!["S2:1:dot", "S1:0:main"]);
    assert_eq!(scope_at(&items, 1).die, b.at("real") as u64);
    // Only an empty range (low_pc alone) at its entry: that call.
    let items = scope_items(r, 0x1020, 0, 0).unwrap();
    assert_eq!(
        names(secs, &items),
        vec!["S2:1:ctor", "V1:1:cp", "S1:0:main"]
    );
    let s = scope_at(&items, 1);
    assert_eq!(
        (s.low, s.high, s.entry, s.die),
        (0x1020, 0x1020, 0x1020, b.at("e2") as u64)
    );
    // One byte later: not in the call.
    assert_eq!(
        names(secs, &scope_items(r, 0x1021, 0, 0).unwrap()),
        vec!["S1:0:main"]
    );
    // The lambda: from the root, and from its own DIE.
    let items = scope_items(r, 0x2004, 0, 0).unwrap();
    assert_eq!(names(secs, &items), vec!["S1:0:operator()", "V2:0:w"]);
    assert_eq!(scope_items(r, 0x2004, b.at("lambda"), 0).unwrap(), items);
    // From main's DIE the pc is not in scope.
    assert_eq!(
        scope_items(r, 0x2004, b.at("main"), 0),
        Err(Error::NotInScope)
    );
}

#[test]
fn every_row_and_one_line_functions() {
    let mut l = LineAsm::new();
    // Two one-line functions on line 3 in one sequence (lambdas).
    l.addr(0x1000)
        .line(3)
        .copy()
        .row(4, 3)
        .row(4, 3)
        .row(4, 3)
        .row(4, 3)
        .end(4);
    let data = program_v5(&["/d"], &[("x.c", 0), ("x.c", 0)], &l.ops.0);
    let p = LineProgram::parse(&data, 0, &[], &[]).unwrap();
    let mut out = [0u64; 8];
    let g = line_addresses(p, b"x.c", b"", 3, false, &mut out).unwrap();
    assert_eq!(&out[..g.count], &[0x1000]);
    let g = line_addresses(p, b"x.c", b"", 3, true, &mut out).unwrap();
    assert_eq!(&out[..g.count], &[0x1000, 0x1004, 0x1008, 0x100c, 0x1010]);
    let pe = after_prologue(p, p.program_offset(), 0x1008, 0x1010).unwrap();
    assert_eq!((pe.address, pe.rule, pe.line), (0x100c, RULE_SECOND_ROW, 3));
}
