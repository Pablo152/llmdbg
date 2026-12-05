//! Hand-built type DIEs and byte buffers for every type kind, elision path
//! and error.

#![allow(
    clippy::too_many_arguments,
    clippy::byte_char_slices,
    clippy::type_complexity
)]
#![allow(non_upper_case_globals)]

mod common;

use common::*;
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;
use ldb_fmt::{Config, Loc, Root, TypeRef};

const C: Config = Config::DEFAULT;

fn types() -> Vec<D> {
    vec![
        base("int", "int", 4, DW_ATE_signed),
        base("uint", "unsigned int", 4, DW_ATE_unsigned),
        base("char", "char", 1, DW_ATE_signed_char),
        base("uchar", "unsigned char", 1, DW_ATE_unsigned_char),
        base("bool", "_Bool", 1, DW_ATE_boolean),
        base("float", "float", 4, DW_ATE_float),
        base("double", "double", 8, DW_ATE_float),
        base("ldouble", "long double", 16, DW_ATE_float),
        base("f128", "_Float128", 16, DW_ATE_float),
        base("i128", "__int128", 16, DW_ATE_signed),
        base("u64", "long unsigned int", 8, DW_ATE_unsigned),
        base("c16", "char16_t", 2, DW_ATE_UTF),
        base("c32", "char32_t", 4, DW_ATE_UTF),
        base("wchar", "wchar_t", 4, DW_ATE_signed),
        base("cdouble", "complex double", 16, DW_ATE_complex_float),
        base("dec", "_Decimal32", 4, DW_ATE_decimal_float),
    ]
}

fn one(dies: Vec<D>) -> common::Built {
    let mut all = types();
    all.extend(dies);
    build(&[cu(all)])
}

#[test]
fn base_types() {
    let b = one(vec![]);
    let r = |ty: &str, bytes: &[u8]| render_direct(&b, ty, bytes, C);
    assert_eq!(r("int", &(-42i32).to_le_bytes()), "-42");
    assert_eq!(r("uint", &u32::MAX.to_le_bytes()), "4294967295");
    assert_eq!(r("char", &[b'a']), "97 'a'");
    assert_eq!(r("char", &[0xff]), "-1 '\\377'");
    assert_eq!(r("uchar", &[0xff]), "255 '\\377'");
    assert_eq!(r("bool", &[1]), "true");
    assert_eq!(r("bool", &[0]), "false");
    assert_eq!(r("bool", &[7]), "7");
    assert_eq!(r("float", &1.5f32.to_le_bytes()), "1.5");
    assert_eq!(r("double", &0.1f64.to_le_bytes()), "0.1");
    assert_eq!(r("double", &f64::NAN.to_le_bytes()), "nan(0x8000000000000)");
    assert_eq!(
        r("double", &(-f64::NAN).to_le_bytes()),
        "-nan(0x8000000000000)"
    );
    assert_eq!(r("double", &(-0.0f64).to_le_bytes()), "-0");
    assert_eq!(r("double", &(4.9e-324f64).to_le_bytes()), "5e-324");
    // x87 1.0: mantissa 0x8000000000000000, exponent 0x3fff.
    let mut x = [0u8; 16];
    x[7] = 0x80;
    x[8] = 0xff;
    x[9] = 0x3f;
    assert_eq!(r("ldouble", &x), "1");
    // binary128 1.0: exponent 0x3fff in bits 112..126.
    let mut q = [0u8; 16];
    q[14] = 0xff;
    q[15] = 0x3f;
    assert_eq!(r("f128", &q), "1");
    assert_eq!(r("i128", &(-5i128).to_le_bytes()), "-5");
    assert_eq!(
        r("i128", &(1i128 << 100).to_le_bytes()),
        (1i128 << 100).to_string()
    );
    assert_eq!(r("c16", &0x41u16.to_le_bytes()), "65 u'A'");
    assert_eq!(r("c32", &0x1f600u32.to_le_bytes()), "128512 U'\\U0001f600'");
    assert_eq!(r("wchar", &0x42u32.to_le_bytes()), "66 L'B'");
    let mut cd = 1.0f64.to_le_bytes().to_vec();
    cd.extend((-2.5f64).to_le_bytes());
    assert_eq!(r("cdouble", &cd), "1 + -2.5i");
    assert_eq!(r("dec", &[1, 2, 3, 4]), "0x04030201");
    // Too few direct bytes.
    assert_eq!(r("int", &[1, 2]), "<unreadable>");
}

#[test]
fn structs_unions_bitfields() {
    let b = one(vec![
        d(DW_TAG_structure_type)
            .l("point")
            .name("point")
            .size(8)
            .k(member("x", "int", 0))
            .k(member("y", "int", 4)),
        d(DW_TAG_structure_type)
            .l("outer")
            .name("outer")
            .size(24)
            .k(member("p", "point", 0))
            .k(member("c", "char", 8))
            .k(d(DW_TAG_member)
                .name("s")
                .ty("int")
                .a(DW_AT_external, V::Flag)
                .a(DW_AT_declaration, V::Flag))
            .k(member("u", "un", 12))
            .k(d(DW_TAG_member)
                .ty("anon")
                .a(DW_AT_data_member_location, V::U(16))),
        d(DW_TAG_union_type)
            .l("un")
            .name("un")
            .size(4)
            .k(d(DW_TAG_member).name("i").ty("int"))
            .k(d(DW_TAG_member).name("f").ty("float")),
        d(DW_TAG_structure_type)
            .l("anon")
            .size(8)
            .k(member("a", "int", 0))
            .k(member("b", "int", 4)),
        // Bit fields: DWARF 4 (data_bit_offset) and DWARF 2 (bit_offset).
        d(DW_TAG_structure_type)
            .l("bits")
            .name("bits")
            .size(4)
            .k(d(DW_TAG_member)
                .name("a")
                .ty("uint")
                .a(DW_AT_bit_size, V::U(3))
                .a(DW_AT_data_bit_offset, V::U(0)))
            .k(d(DW_TAG_member)
                .name("b")
                .ty("int")
                .a(DW_AT_bit_size, V::U(5))
                .a(DW_AT_data_bit_offset, V::U(3)))
            .k(d(DW_TAG_member)
                .name("c")
                .ty("uint")
                .size(4)
                .a(DW_AT_bit_size, V::U(10))
                .a(DW_AT_bit_offset, V::U(14))
                .a(DW_AT_data_member_location, V::U(0)))
            .k(d(DW_TAG_member)
                .name("d")
                .ty("bool")
                .a(DW_AT_bit_size, V::U(1))
                .a(DW_AT_data_bit_offset, V::U(18))),
        d(DW_TAG_structure_type).l("empty").name("empty").size(0),
        d(DW_TAG_structure_type)
            .l("fwd")
            .name("fwd")
            .a(DW_AT_declaration, V::Flag),
    ]);
    let mut o = Vec::new();
    o.extend(le(&[1, 2], 4));
    o.extend([b'z', 0, 0, 0]);
    o.extend(1.0f32.to_le_bytes());
    o.extend(le(&[5, 6], 4));
    assert_eq!(
        render_direct(&b, "outer", &o, C),
        "{p = {x = 1, y = 2}, c = 122 'z', u = {i = 1065353216, f = 1}, {a = 5, b = 6}}"
    );
    // a = 5 (3 bits), b = -3 (5 bits: 11101), c = 0x2aa (10 bits at bit 8: 32 - 14 - 10), d = 1
    let v: u32 = 5 | (0b11101 << 3) | (0x2aa << 8) | (1 << 18);
    assert_eq!(
        render_direct(&b, "bits", &v.to_le_bytes(), C),
        "{a = 5, b = -3, c = 682, d = true}"
    );
    assert_eq!(render_direct(&b, "empty", &[], C), "{}");
    assert_eq!(render_direct(&b, "fwd", &[], C), "<incomplete-type>");
    // Structured.
    let mut cs = C;
    cs.structured = true;
    assert_eq!(
        render_direct(&b, "outer", &o, cs),
        "{\n  p = {\n    x = 1,\n    y = 2\n  },\n  c = 122 'z',\n  u = {\n    i = 1065353216,\n    f = 1\n  },\n  {\n    a = 5,\n    b = 6\n  }\n}"
    );
}

#[test]
fn arrays_and_strings() {
    let b = one(vec![
        array("a3", "int", &[3]),
        array("m23", "int", &[2, 3]),
        array("s8", "char", &[8]),
        array("names", "char", &[3, 4]),
        array("z100", "int", &[100]),
        array("open", "int", &[]),
        d(DW_TAG_array_type)
            .l("open2")
            .ty("int")
            .k(d(DW_TAG_subrange_type)),
        d(DW_TAG_array_type)
            .l("vla")
            .ty("int")
            .k(d(DW_TAG_subrange_type).a(DW_AT_upper_bound, V::Expr(vec![0x91, 0x70]))),
        d(DW_TAG_array_type)
            .l("zero")
            .ty("int")
            .k(d(DW_TAG_subrange_type).a(DW_AT_upper_bound, V::D(0xffff_ffff, 4))),
        d(DW_TAG_array_type)
            .l("ub")
            .ty("int")
            .k(d(DW_TAG_subrange_type).a(DW_AT_upper_bound, V::U(2))),
        d(DW_TAG_typedef).l("row").name("row").ty("a3"),
        array("rows", "row", &[2]),
        array("w4", "c16", &[4]),
    ]);
    let ints = le(&[1, 2, 3, 4, 5, 6], 4);
    let mem = Mem::with(0x1000, &ints);
    assert_eq!(render(&b, "a3", 0x1000, &mem, C), "{1, 2, 3}");
    assert_eq!(render(&b, "ub", 0x1000, &mem, C), "{1, 2, 3}");
    assert_eq!(render(&b, "m23", 0x1000, &mem, C), "{{1, 2, 3}, {4, 5, 6}}");
    assert_eq!(
        render(&b, "rows", 0x1000, &mem, C),
        "{{1, 2, 3}, {4, 5, 6}}"
    );
    let s = Mem::with(0x2000, b"hi\0\0x\0\0\0abcdefghijk\0");
    assert_eq!(render(&b, "s8", 0x2000, &s, C), "\"hi\\000\\000x\"");
    assert_eq!(
        render(&b, "names", 0x2000, &s, C),
        "{\"hi\", \"x\", \"abcd\"}"
    );
    // Zeros: one run.
    let zeros = Mem::with(0x3000, &[0u8; 400]);
    assert_eq!(
        render(&b, "z100", 0x3000, &zeros, C),
        "{0 <repeats 100 times>}"
    );
    let mut ramp = le(&(0..100).collect::<Vec<u64>>(), 4);
    ramp[4 * 50..4 * 60].fill(0);
    let rm = Mem::with(0x3000, &ramp);
    let mut c5 = C;
    c5.max_elements = 5;
    assert_eq!(
        render(&b, "z100", 0x3000, &rm, c5),
        "{0, 1, 2, 3, 4, ...+95#i".to_string() + &hex(b.off("z100")) + "@0x3000/5}"
    );
    let full = render(&b, "z100", 0x3000, &rm, C);
    assert!(full.contains("49, 0 <repeats 10 times>, 60, 61"), "{full}");
    // Unknown bounds, VLA, empty.
    assert_eq!(
        render(&b, "open", 0x1000, &mem, C),
        format!("{{...?#i{}@0x1000}}", hex(b.off("int")))
    );
    assert_eq!(
        render(&b, "open2", 0x1000, &mem, C),
        format!("{{...?#i{}@0x1000}}", hex(b.off("int")))
    );
    assert_eq!(render(&b, "vla", 0x1000, &mem, C), "<unsupported:vla>");
    assert_eq!(render(&b, "zero", 0x1000, &mem, C), "{}");
    let w = Mem::with(0x4000, &le(&[0x68, 0x263a, 0, 0], 2));
    assert_eq!(render(&b, "w4", 0x4000, &w, C), "u\"h\\u263a\"");
    // String limit.
    let mut c3 = C;
    c3.max_string = 3;
    assert_eq!(
        render(&b, "s8", 0x2008, &s, c3),
        format!("\"abc\"...+5#i{}@0x2008/3", hex(b.off("s8")))
    );
}

fn hex(v: u64) -> String {
    format!("{v:x}")
}

#[test]
fn enums() {
    let b = one(vec![
        d(DW_TAG_enumeration_type)
            .l("color")
            .name("color")
            .size(4)
            .ty("uint")
            .k(enumr("RED", 0))
            .k(enumr("GREEN", 1))
            .k(enumr("BLUE", 2))
            .k(enumr("ALSO", 3)),
        d(DW_TAG_enumeration_type)
            .l("bits")
            .name("bits")
            .size(4)
            .k(enumr("B0", 0))
            .k(enumr("B1", 1))
            .k(enumr("B2", 2)),
        d(DW_TAG_enumeration_type)
            .l("flags")
            .name("flags")
            .size(4)
            .k(enumr("FA", 1))
            .k(enumr("FB", 2))
            .k(enumr("FC", 4)),
        d(DW_TAG_enumeration_type)
            .l("multi")
            .name("multi")
            .size(4)
            .k(enumr("MA", 1))
            .k(enumr("MAB", 0x30)),
        d(DW_TAG_enumeration_type)
            .l("neg")
            .name("neg")
            .size(4)
            .ty("int")
            .k(enumr("MINUS", -1))
            .k(enumr("ZERO", 0)),
        d(DW_TAG_enumeration_type)
            .l("small")
            .name("small")
            .size(1)
            .k(enumr("S1", 1))
            .k(enumr("S2", 3)),
    ]);
    let r = |ty: &str, v: u32| render_direct(&b, ty, &v.to_le_bytes(), C);
    assert_eq!(r("color", 1), "GREEN");
    assert_eq!(r("color", 7), "0x7");
    // 0, 1, 2 share no bit: a flag enumeration, as gdb decides.
    assert_eq!(r("bits", 7), "B1|B2|0x4");
    assert_eq!(r("bits", 0), "B0");
    assert_eq!(r("flags", 5), "FA|FC");
    assert_eq!(r("flags", 0x109), "FA|0x108");
    assert_eq!(r("flags", 0x100), "0x100");
    assert_eq!(r("flags", 0), "0");
    // A multi-bit enumerator: not a flag enumeration (as gdb decides).
    assert_eq!(r("multi", 0x31), "0x31");
    assert_eq!(r("neg", 0xffff_ffff), "MINUS");
    assert_eq!(r("neg", 0xffff_fffe), "-0x2");
    assert_eq!(render_direct(&b, "small", &[3], C), "S2");
    assert_eq!(render_direct(&b, "small", &[2], C), "0x2");
}

#[test]
fn pointers_and_names() {
    let b = one(vec![
        ptr("pint", Some("int")),
        ptr("pvoid", None),
        d(DW_TAG_const_type).l("cchar").ty("char"),
        ptr("pcchar", Some("cchar")),
        d(DW_TAG_const_type).l("cpchar").ty("pchar"),
        ptr("pchar", Some("char")),
        ptr("ppcpchar", Some("cpchar")),
        d(DW_TAG_structure_type)
            .l("node")
            .name("node")
            .size(16)
            .k(member("v", "int", 0))
            .k(member("next", "pnode", 8)),
        ptr("pnode", Some("node")),
        d(DW_TAG_subroutine_type)
            .l("fn")
            .ty("int")
            .a(DW_AT_prototyped, V::Flag)
            .k(d(DW_TAG_formal_parameter).ty("int"))
            .k(d(DW_TAG_formal_parameter).ty("pchar")),
        ptr("pfn", Some("fn")),
        d(DW_TAG_subroutine_type)
            .l("fnv")
            .a(DW_AT_prototyped, V::Flag),
        ptr("pfnv", Some("fnv")),
        d(DW_TAG_subroutine_type)
            .l("fnva")
            .ty("int")
            .a(DW_AT_prototyped, V::Flag)
            .k(d(DW_TAG_formal_parameter).ty("pcchar"))
            .k(d(DW_TAG_unspecified_parameters)),
        ptr("pfnva", Some("fnva")),
        d(DW_TAG_subroutine_type)
            .l("fncb")
            .a(DW_AT_prototyped, V::Flag)
            .k(d(DW_TAG_formal_parameter).ty("pfn")),
        ptr("pfncb", Some("fncb")),
        array("a3", "int", &[3]),
        ptr("pa3", Some("a3")),
        array("ap3", "pint", &[3]),
        ptr("pap3", Some("ap3")),
        d(DW_TAG_reference_type).l("rint").size(8).ty("int"),
        d(DW_TAG_volatile_type).l("vint").ty("int"),
        d(DW_TAG_restrict_type).l("rpint").ty("pint"),
        ptr("prpint", Some("rpint")),
        d(DW_TAG_typedef).l("myint").name("myint").ty("int"),
        ptr("pmyint", Some("myint")),
        d(DW_TAG_ptr_to_member_type)
            .l("pm")
            .size(8)
            .ty("int")
            .a(DW_AT_containing_type, V::Ref("node")),
        ptr("ppm", Some("pm")),
        ptr("pvint", Some("vint")),
    ]);
    let r = |ty: &str, v: u64| render_direct(&b, ty, &v.to_le_bytes(), C);
    assert_eq!(r("pint", 0x1234), "(int *) 0x1234");
    assert_eq!(r("pvoid", 0), "(void *) 0x0");
    assert_eq!(r("pcchar", 0x10), "(const char *) 0x10");
    assert_eq!(r("ppcpchar", 0x10), "(char * const*) 0x10");
    assert_eq!(r("pnode", 0x10), "(struct node *) 0x10");
    assert_eq!(r("pfn", 0x401000), "(int (*)(int, char *)) 0x401000");
    assert_eq!(r("pfnv", 0x401000), "(void (*)(void)) 0x401000");
    assert_eq!(
        r("pfnva", 0x401000),
        "(int (*)(const char *, ...)) 0x401000"
    );
    assert_eq!(r("pfncb", 0x401000), "(void (*)(int (*)(...))) 0x401000");
    assert_eq!(r("pa3", 0x8), "(int (*)[3]) 0x8");
    assert_eq!(r("pap3", 0x8), "(int *(*)[3]) 0x8");
    assert_eq!(r("prpint", 0x8), "(int * restrict*) 0x8");
    assert_eq!(r("pmyint", 0x8), "(myint *) 0x8");
    assert_eq!(r("ppm", 0x8), "(int node::**) 0x8");
    assert_eq!(r("pvint", 0x8), "(volatile int *) 0x8");
    // Pointer types only at the top.
    let mut top = C;
    top.pointer_types = PT_TOP;
    let mut n = 7u32.to_le_bytes().to_vec();
    n.extend([0; 4]);
    n.extend(0x5000u64.to_le_bytes());
    assert_eq!(render_direct(&b, "node", &n, top), "{v = 7, next = 0x5000}");
    assert_eq!(
        render_direct(&b, "node", &n, C),
        "{v = 7, next = (struct node *) 0x5000}"
    );
    let mut cpp = C;
    cpp.c_tags = false;
    assert_eq!(
        render_direct(&b, "pnode", &0x10u64.to_le_bytes(), cpp),
        "(node *) 0x10"
    );
    // References are followed.
    let mem = Mem::with(0x6000, &99i32.to_le_bytes());
    assert_eq!(
        render_direct(&b, "rint", &0x6000u64.to_le_bytes(), C),
        "(int &) @0x6000: <unreadable@0x6000>"
    );
    let _ = mem;
    let root = Root::new(TypeRef::Unit(b.rel(0, "rint")), Loc::direct());
    let out = render_with(
        &b,
        0,
        root,
        C,
        1000,
        &0x6000u64.to_le_bytes(),
        &Mem::with(0x6000, &99i32.to_le_bytes()),
    )
    .unwrap();
    assert_eq!(out.text, "(int &) @0x6000: 99");
    // Pointer to data member: an offset.
    assert_eq!(r("pm", 8), "8");
}

#[test]
fn char_pointers() {
    let b = one(vec![
        ptr("pchar", Some("char")),
        d(DW_TAG_const_type).l("cchar").ty("char"),
        ptr("pcchar", Some("cchar")),
        ptr("pc16", Some("c16")),
    ]);
    let mut f = C;
    f.follow_char_ptr = true;
    let mut mem = Mem::with(0x7000, b"hello\0world");
    mem.add(0x8000, &le(&[0x61, 0x62, 0], 2));
    let r = |ty: &str, p: u64, c: ldb_fmt::Config| {
        let root = Root::new(TypeRef::Unit(b.rel(0, ty)), Loc::direct());
        render_with(&b, 0, root, c, 1000, &p.to_le_bytes(), &mem)
            .unwrap()
            .text
    };
    assert_eq!(r("pchar", 0x7000, C), "(char *) 0x7000");
    assert_eq!(r("pchar", 0x7000, f), "(char *) 0x7000 \"hello\"");
    assert_eq!(
        r("pcchar", 0x7006, f),
        "(const char *) 0x7006 \"world\"<unreadable@0x700b>"
    );
    assert_eq!(r("pchar", 0x9000, f), "(char *) 0x9000 <unreadable@0x9000>");
    assert_eq!(r("pchar", 0, f), "(char *) 0x0");
    assert_eq!(r("pc16", 0x8000, f), "(char16_t *) 0x8000 u\"ab\"");
    let mut f3 = f;
    f3.max_string = 3;
    assert_eq!(
        r("pchar", 0x7000, f3),
        "(char *) 0x7000 \"hel\"...#str@0x7003"
    );
}

#[test]
fn typedefs_qualifiers_loops() {
    let b = one(vec![
        d(DW_TAG_typedef).l("t1").name("t1").ty("t2"),
        d(DW_TAG_typedef).l("t2").name("t2").ty("cint"),
        d(DW_TAG_const_type).l("cint").ty("int"),
        d(DW_TAG_typedef).l("loop").name("loop").ty("loop2"),
        d(DW_TAG_typedef).l("loop2").name("loop2").ty("loop"),
        d(DW_TAG_typedef).l("tvoid").name("tvoid"),
        d(DW_TAG_typedef)
            .l("bad")
            .name("bad")
            .a(DW_AT_type, V::D(0xfff0, 4)),
    ]);
    assert_eq!(render_direct(&b, "t1", &5i32.to_le_bytes(), C), "5");
    assert_eq!(
        render_direct(&b, "loop", &5i32.to_le_bytes(), C),
        "<type-loop>"
    );
    assert_eq!(render_direct(&b, "tvoid", &[], C), "<void>");
    assert_eq!(render_direct(&b, "bad", &[], C), "<bad-dwarf>");
}

#[test]
fn inheritance_and_classes() {
    let b = one(vec![
        d(DW_TAG_class_type)
            .l("base")
            .name("Base")
            .size(4)
            .k(member("b", "int", 0)),
        d(DW_TAG_class_type)
            .l("derived")
            .name("Derived")
            .size(8)
            .k(d(DW_TAG_inheritance)
                .ty("base")
                .a(DW_AT_data_member_location, V::U(0)))
            .k(member("d", "int", 4))
            .k(d(DW_TAG_subprogram).name("method"))
            .k(d(DW_TAG_variable)
                .name("statik")
                .ty("int")
                .a(DW_AT_declaration, V::Flag)),
        d(DW_TAG_class_type)
            .l("vb")
            .name("VB")
            .size(16)
            .k(d(DW_TAG_inheritance).ty("base").a(
                DW_AT_data_member_location,
                V::Expr(vec![0x12, 0x06, 0x48, 0x1c, 0x06, 0x22]),
            ))
            .k(member("x", "int", 8)),
        d(DW_TAG_structure_type)
            .l("old")
            .name("old")
            .size(8)
            .k(d(DW_TAG_member)
                .name("a")
                .ty("int")
                .a(DW_AT_data_member_location, V::Block(vec![0x23, 4]))),
    ]);
    assert_eq!(
        render_direct(&b, "derived", &le(&[1, 2], 4), C),
        "{<Base> = {b = 1}, d = 2}"
    );
    assert_eq!(
        render_direct(&b, "vb", &le(&[1, 2, 3, 4], 4), C),
        "{<Base> = <unsupported:location>, x = 3}"
    );
    assert_eq!(render_direct(&b, "old", &le(&[1, 2], 4), C), "{a = 2}");
}

#[test]
fn depth_and_member_limits() {
    let b = one(vec![
        d(DW_TAG_structure_type)
            .l("l2")
            .name("l2")
            .size(4)
            .k(member("v", "int", 0)),
        d(DW_TAG_structure_type)
            .l("l1")
            .name("l1")
            .size(8)
            .k(member("a", "l2", 0))
            .k(member("b", "int", 4)),
        d(DW_TAG_structure_type)
            .l("l0")
            .name("l0")
            .size(12)
            .k(member("x", "l1", 0))
            .k(member("y", "int", 8))
            .k(member("z", "int", 8)),
    ]);
    let mem = Mem::with(0x100, &le(&[1, 2, 3], 4));
    let mut c1 = C;
    c1.max_depth = 2;
    assert_eq!(
        render(&b, "l0", 0x100, &mem, c1),
        format!(
            "{{x = {{a = {{...#i{}@0x100}}, b = 2}}, y = 3, z = 3}}",
            hex(b.off("l2"))
        )
    );
    let mut c0 = C;
    c0.max_depth = 0;
    assert_eq!(
        render(&b, "l0", 0x100, &mem, c0),
        format!("{{...#i{}@0x100}}", hex(b.off("l0")))
    );
    // Direct values: the handle is a path from the root.
    assert_eq!(
        render_direct(&b, "l0", &le(&[1, 2, 3], 4), c1),
        format!(
            "{{x = {{a = {{...#i{}@r/0.0}}, b = 2}}, y = 3, z = 3}}",
            hex(b.off("l0"))
        )
    );
    let mut m1 = C;
    m1.max_elements = 1;
    assert_eq!(
        render(&b, "l0", 0x100, &mem, m1),
        format!(
            "{{x = {{a = {{v = 1}}, ...+1#i{}@0x100/1}}, ...+2#i{}@0x100/1}}",
            hex(b.off("l1")),
            hex(b.off("l0"))
        )
    );
}

#[test]
fn units_and_signatures() {
    // Unit 0 refers to a struct in unit 1 by DW_FORM_ref_addr, and to a type
    // unit by signature through a declaration.
    let u0 = cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        d(DW_TAG_structure_type)
            .l("s0")
            .name("s0")
            .size(12)
            .k(d(DW_TAG_member)
                .name("far")
                .a(DW_AT_type, V::RefAddr("s1"))
                .a(DW_AT_data_member_location, V::U(0)))
            .k(member("sig", "decl", 4))
            .k(member("gone", "decl2", 8)),
        d(DW_TAG_structure_type)
            .l("decl")
            .name("T")
            .a(DW_AT_declaration, V::Flag)
            .a(DW_AT_signature, V::Sig(0x1122334455667788)),
        d(DW_TAG_structure_type)
            .l("decl2")
            .name("U")
            .a(DW_AT_declaration, V::Flag)
            .a(DW_AT_signature, V::Sig(0xdead)),
        ptr("ps1", None).a(DW_AT_type, V::RefAddr("s1")),
    ]);
    let u1 = cu(vec![
        base("int1", "int", 4, DW_ATE_signed),
        d(DW_TAG_structure_type)
            .l("s1")
            .name("s1")
            .size(4)
            .k(member("v", "int1", 0)),
    ]);
    let tu = UnitSpec {
        version: 5,
        type_unit: Some((0x1122334455667788, "t")),
        dies: vec![
            base("int2", "int", 4, DW_ATE_signed),
            d(DW_TAG_structure_type)
                .l("t")
                .name("T")
                .size(4)
                .k(member("w", "int2", 0)),
        ],
    };
    let b = build(&[u0, u1, tu]);
    let out = render_with(
        &b,
        0,
        Root::new(TypeRef::Unit(b.rel(0, "s0")), Loc::direct()),
        C,
        1000,
        &le(&[1, 2, 3], 4),
        &Mem::default(),
    )
    .unwrap();
    assert_eq!(
        out.text,
        "{far = {v = 1}, sig = {w = 2}, gone = <type-unavailable>}"
    );
    assert!(out
        .requests
        .iter()
        .any(|r| matches!(r, ldb_fmt::Request::UnitOf { .. })));
    assert!(out.requests.iter().any(|r| matches!(
        r,
        ldb_fmt::Request::Signature {
            sig: 0x1122334455667788
        }
    )));
    assert_eq!(out.summary.problems, 1);
    let p = render_with(
        &b,
        0,
        Root::new(TypeRef::Unit(b.rel(0, "ps1")), Loc::direct()),
        C,
        1000,
        &0x10u64.to_le_bytes(),
        &Mem::default(),
    )
    .unwrap();
    assert_eq!(p.text, "(struct s1 *) 0x10");
    // A root given by signature or by section offset.
    let s = render_with(
        &b,
        1,
        Root::new(TypeRef::Sig(0x1122334455667788), Loc::direct()),
        C,
        1000,
        &le(&[9], 4),
        &Mem::default(),
    )
    .unwrap();
    assert_eq!(s.text, "{w = 9}");
    let i = render_with(
        &b,
        0,
        Root::new(TypeRef::Info(b.off("s1")), Loc::direct()),
        C,
        1000,
        &le(&[9], 4),
        &Mem::default(),
    )
    .unwrap();
    assert_eq!(i.text, "{v = 9}");
}

#[test]
fn memory_replies() {
    let b = one(vec![d(DW_TAG_structure_type)
        .l("s")
        .name("s")
        .size(8)
        .k(member("a", "int", 0))
        .k(member("b", "int", 4))]);
    // Partial: only the first 6 bytes are readable.
    let mem = Mem::with(0x100, &[1, 0, 0, 0, 2, 0]);
    assert_eq!(
        render(&b, "s", 0x100, &mem, C),
        "{a = 1, b = <unreadable@0x104>}"
    );
    assert_eq!(render(&b, "s", 0x900, &mem, C), "<unreadable@0x900>");
    // Near the top of the address space.
    let top = Mem::with(u64::MAX - 3, &[1, 0, 0, 0]);
    assert_eq!(
        render(&b, "s", u64::MAX - 3, &top, C),
        "{a = 1, b = <unsupported:location>}"
    );
}

#[test]
fn more_kinds() {
    let b = one(vec![
        d(DW_TAG_atomic_type).l("aint").ty("int"),
        ptr("paint", Some("aint")),
        d(DW_TAG_rvalue_reference_type).l("rr").size(8).ty("int"),
        d(DW_TAG_ptr_to_member_type)
            .l("pmf")
            .size(16)
            .ty("fnty")
            .a(DW_AT_containing_type, V::Ref("cls")),
        d(DW_TAG_subroutine_type)
            .l("fnty")
            .ty("int")
            .a(DW_AT_prototyped, V::Flag)
            .k(d(DW_TAG_formal_parameter).ty("int")),
        d(DW_TAG_structure_type)
            .l("cls")
            .name("cls")
            .size(4)
            .k(member("m", "int", 0)),
        d(DW_TAG_unspecified_type)
            .l("nullptr_t")
            .name("decltype(nullptr)"),
        d(DW_TAG_string_type).l("fstr").size(4),
        d(DW_TAG_base_type)
            .l("nosize")
            .name("weird")
            .a(DW_AT_encoding, V::U(DW_ATE_signed as u64)),
        d(DW_TAG_structure_type)
            .l("bf")
            .name("bf")
            .size(16)
            .k(d(DW_TAG_member)
                .name("wide")
                .ty("i128")
                .a(DW_AT_bit_size, V::U(80))
                .a(DW_AT_data_bit_offset, V::U(0))),
        array("noel", "nosize", &[2]),
    ]);
    let r = |ty: &str, bytes: &[u8]| render_direct(&b, ty, bytes, C);
    assert_eq!(r("paint", &8u64.to_le_bytes()), "(_Atomic int *) 0x8");
    let mut pmf = 0x401000u64.to_le_bytes().to_vec();
    pmf.extend(16u64.to_le_bytes());
    assert_eq!(r("pmf", &pmf), "{ptr = 0x401000, adj = 16}");
    assert_eq!(r("nullptr_t", &0u64.to_le_bytes()), "0x0");
    assert_eq!(r("fstr", &[0; 4]), "<unsupported:type>");
    assert_eq!(r("nosize", &[0; 4]), "<unsupported:size>");
    assert_eq!(r("bf", &[0; 16]), "{wide = <unsupported:bit-field>}");
    assert_eq!(r("noel", &[0; 8]), "<unsupported:element>");
    let root = Root::new(TypeRef::Unit(b.rel(0, "rr")), Loc::direct());
    let out = render_with(
        &b,
        0,
        root,
        C,
        100,
        &0x50u64.to_le_bytes(),
        &Mem::with(0x50, &3i32.to_le_bytes()),
    )
    .unwrap();
    assert_eq!(out.text, "(int &&) @0x50: 3");
    // A function value: its type and address.
    let mem = Mem::with(0x401000, &[0xc3]);
    assert_eq!(
        render(&b, "fnty", 0x401000, &mem, C),
        "{int (int)} 0x401000"
    );
    // An array of N objects (gdb's `p@N`) and a C string, as roots.
    let ints = Mem::with(0x10, &le(&[4, 5, 6], 4));
    let mut root = Root::new(TypeRef::Unit(b.rel(0, "int")), Loc::memory(0x10));
    root.count = 3;
    let o = render_with(&b, 0, root, C, 1000, &[], &ints).unwrap();
    assert_eq!(o.text, "{4, 5, 6}");
    let mut c2 = C;
    c2.max_elements = 2;
    let o2 = render_with(&b, 0, root, c2, 1000, &[], &ints).unwrap();
    assert_eq!(
        o2.text,
        format!("{{4, 5, ...+1#i{:x}@0x10*3/2}}", b.off("int"))
    );
    let h = o2
        .text
        .split("...+1#")
        .nth(1)
        .unwrap()
        .trim_end_matches('}');
    let o3 = render_with(
        &b,
        0,
        ldb_fmt::handle::parse(h.as_bytes()).unwrap(),
        C,
        1000,
        &[],
        &ints,
    )
    .unwrap();
    assert_eq!(o3.text, "{..., 6}");
    let s = ldb_fmt::handle::parse(b"str@0x20").unwrap();
    let o4 = render_with(&b, 0, s, C, 1000, &[], &Mem::with(0x20, b"abc\0")).unwrap();
    assert_eq!(o4.text, "\"abc\"");
}

#[test]
fn structured_arrays_and_inner_depth() {
    let b = one(vec![
        d(DW_TAG_structure_type)
            .l("p")
            .name("p")
            .size(8)
            .k(member("x", "int", 0))
            .k(member("y", "int", 4)),
        array("ps", "p", &[2]),
        array("m", "int", &[2, 2]),
        array("cs", "char", &[2, 3]),
    ]);
    let mut c = C;
    c.structured = true;
    let mem = Mem::with(0x100, &le(&[1, 2, 3, 4], 4));
    assert_eq!(
        render(&b, "ps", 0x100, &mem, c),
        "{\n  {\n    x = 1,\n    y = 2\n  },\n  {\n    x = 3,\n    y = 4\n  }\n}"
    );
    assert_eq!(render(&b, "m", 0x100, &mem, c), "{\n  {1, 2},\n  {3, 4}\n}");
    let chars = Mem::with(0x200, b"ab\0cd\0");
    assert_eq!(render(&b, "cs", 0x200, &chars, c), "{\"ab\", \"cd\"}");
    // The inner dimension of a matrix at the depth limit.
    let mut d1 = C;
    d1.max_depth = 1;
    assert_eq!(
        render(&b, "m", 0x100, &mem, d1),
        format!(
            "{{{{...#i{0:x}@0x100/0}}, {{...#i{0:x}@0x100/1}}}}",
            b.off("m")
        )
    );
}

#[test]
fn protocol_errors() {
    use ldb_fmt::{start, step, Error, Outcome, Reply, Request};
    let b = one(vec![]);
    let ctx = b.ctx(0, &[]);
    let root = Root::new(TypeRef::Unit(b.rel(0, "int")), Loc::memory(0x10));
    let mut out = [0u8; 100];
    let st = start(ctx, root, C, 100, 100).unwrap();
    // A reply nobody asked for.
    assert_eq!(
        step(ctx, st, Reply::Unit, &mut out).err(),
        Some(Error::UnexpectedReply)
    );
    let need = match step(ctx, st, Reply::None, &mut out).unwrap() {
        Outcome::Need(s, Request::Memory { addr: 0x10, size }) => {
            assert_eq!(size as usize, WINDOW);
            s
        }
        o => panic!("{o:?}"),
    };
    // No reply, the wrong reply, too much memory.
    assert_eq!(
        step(ctx, need, Reply::None, &mut out).err(),
        Some(Error::UnexpectedReply)
    );
    assert_eq!(
        step(ctx, need, Reply::Unit, &mut out).err(),
        Some(Error::UnexpectedReply)
    );
    assert_eq!(
        step(
            ctx,
            need,
            Reply::Memory {
                data: [0; WINDOW],
                len: WINDOW as u32 + 1
            },
            &mut out
        )
        .err(),
        Some(Error::BadReply)
    );
    // Unavailable memory is rendered.
    match step(ctx, need, Reply::Unavailable, &mut out).unwrap() {
        Outcome::Continue(s) => match step(ctx, s, Reply::None, &mut out).unwrap() {
            Outcome::Done(sum) => assert_eq!(&out[..sum.len], b"<unreadable@0x10>"),
            o => panic!("{o:?}"),
        },
        Outcome::Done(sum) => assert_eq!(&out[..sum.len], b"<unreadable@0x10>"),
        o => panic!("{o:?}"),
    }
    // A bad root and a bad context.
    assert_eq!(
        start(
            ctx,
            Root::new(TypeRef::Unit(1 << 40), Loc::direct()),
            C,
            10,
            10
        )
        .err(),
        Some(Error::BadRoot)
    );
    let mut bad = ctx;
    bad.src = 9;
    assert_eq!(start(bad, root, C, 10, 10).err(), Some(Error::BadContext));
    // A unit reply with the wrong unit.
    let two = build(&[
        cu(vec![base("i0", "int", 4, DW_ATE_signed)]),
        cu(vec![base("i1", "int", 4, DW_ATE_signed)]),
    ]);
    let c0 = two.ctx(0, &[1, 0, 0, 0]);
    let st2 = start(
        c0,
        Root::new(TypeRef::Info(two.off("i1")), Loc::direct()),
        C,
        100,
        100,
    )
    .unwrap();
    let st3 = match step(c0, st2, Reply::None, &mut out).unwrap() {
        Outcome::Need(s, Request::UnitOf { .. }) => s,
        o => panic!("{o:?}"),
    };
    assert_eq!(
        step(c0, st3, Reply::Unit, &mut out).err(),
        Some(Error::WrongUnit)
    );
    let c1 = two.ctx(1, &[1, 0, 0, 0]);
    match step(c1, st3, Reply::Unit, &mut out).unwrap() {
        Outcome::Continue(_) | Outcome::Done(_) => {}
        o => panic!("{o:?}"),
    }
    // `run` stops at requests and when the fuel is out.
    let st4 = start(ctx, root, C, 100, 100).unwrap();
    match ldb_fmt::run(ctx, st4, Reply::None, &mut out, 1000).unwrap() {
        Outcome::Need(_, Request::Memory { .. }) => {}
        o => panic!("{o:?}"),
    }
    let st5 = start(
        c1,
        Root::new(TypeRef::Info(two.off("i1")), Loc::direct()),
        C,
        100,
        100,
    )
    .unwrap();
    match ldb_fmt::run(c1, st5, Reply::None, &mut out, 0).unwrap() {
        Outcome::Continue(_) => {}
        o => panic!("{o:?}"),
    }
}
