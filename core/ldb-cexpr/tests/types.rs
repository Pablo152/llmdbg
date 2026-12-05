//! Type rules and evaluation over hand-built DWARF: members (anonymous,
//! base classes, bit fields of both DWARF styles), pointer arithmetic,
//! arrays, conversions, floats, enumerations, references, `this`,
//! incomplete and cross-unit types, registers, and every semantic error.

mod common;
use common::*;
use ldb_cexpr::consts::*;
use ldb_cexpr::Kind;
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;

fn u32le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn c_world() -> World {
    let b = build(&[
        cu(vec![
            base("int", "int", 4, DW_ATE_signed),
            base("char", "char", 1, DW_ATE_signed_char),
            base("uchar", "unsigned char", 1, DW_ATE_unsigned_char),
            base("short", "short int", 2, DW_ATE_signed),
            base("ushort", "short unsigned int", 2, DW_ATE_unsigned),
            base("uint", "unsigned int", 4, DW_ATE_unsigned),
            base("long", "long int", 8, DW_ATE_signed),
            base("ulong", "long unsigned int", 8, DW_ATE_unsigned),
            base("double", "double", 8, DW_ATE_float),
            base("float", "float", 4, DW_ATE_float),
            base("ldouble", "long double", 16, DW_ATE_float),
            base("bool", "_Bool", 1, DW_ATE_boolean),
            base("i128", "__int128", 16, DW_ATE_signed),
            d(DW_TAG_typedef).l("item_t").name("item_t").ty("item"),
            d(DW_TAG_typedef).l("myint").name("myint").ty("int"),
            d(DW_TAG_const_type).l("cint").ty("int"),
            d(DW_TAG_typedef).l("cmyint").name("cmyint").ty("cint"),
            d(DW_TAG_structure_type)
                .l("item")
                .name("item")
                .size(24)
                .k(member("key", "int", 0))
                .k(member("next", "pitem", 8))
                .k(member("name", "char8", 16)),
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
                    .a(DW_AT_bit_size, V::U(20))
                    .a(DW_AT_data_bit_offset, V::U(8))),
            d(DW_TAG_structure_type)
                .l("oldbits")
                .name("oldbits")
                .size(4)
                .k(d(DW_TAG_member)
                    .name("a")
                    .ty("uint")
                    .a(DW_AT_byte_size, V::U(4))
                    .a(DW_AT_bit_size, V::U(3))
                    .a(DW_AT_bit_offset, V::U(29))
                    .a(DW_AT_data_member_location, V::U(0)))
                .k(d(DW_TAG_member)
                    .name("b")
                    .ty("int")
                    .a(DW_AT_byte_size, V::U(4))
                    .a(DW_AT_bit_size, V::U(5))
                    .a(DW_AT_bit_offset, V::U(24))
                    .a(DW_AT_data_member_location, V::U(0))),
            d(DW_TAG_union_type)
                .l("anonu")
                .size(4)
                .k(member("u1", "int", 0))
                .k(member("u2", "float", 0)),
            d(DW_TAG_structure_type)
                .l("anons")
                .size(8)
                .k(member("s1", "int", 0))
                .k(member("s2", "int", 4)),
            d(DW_TAG_structure_type)
                .l("anon")
                .name("anon")
                .size(16)
                .k(member("x", "int", 0))
                .k(d(DW_TAG_member)
                    .ty("anonu")
                    .a(DW_AT_data_member_location, V::U(4)))
                .k(d(DW_TAG_member)
                    .ty("anons")
                    .a(DW_AT_data_member_location, V::U(8))),
            d(DW_TAG_enumeration_type)
                .l("color")
                .name("color")
                .size(4)
                .k(enumr("RED", 0))
                .k(enumr("GREEN", 1))
                .k(enumr("BLUE", 2)),
            d(DW_TAG_enumeration_type)
                .l("sgn")
                .name("sgn")
                .size(4)
                .k(enumr("MINUS", -1))
                .k(enumr("ZERO", 0)),
            d(DW_TAG_structure_type)
                .l("opaque_decl")
                .name("opaque")
                .a(DW_AT_declaration, V::Flag),
            ptr("pint", Some("int")),
            ptr("pchar", Some("char")),
            ptr("pvoid", None),
            ptr("pitem", Some("item")),
            ptr("ppitem", Some("pitem")),
            ptr("pdouble", Some("double")),
            ptr("popaque", Some("opaque_decl")),
            ptr("pfunc", Some("func")),
            d(DW_TAG_subroutine_type).l("func").ty("int"),
            array("int4", "int", &[4]),
            array("int23", "int", &[2, 3]),
            array("char8", "char", &[8]),
            array("item2", "item", &[2]),
            d(DW_TAG_array_type)
                .l("intn")
                .ty("int")
                .k(d(DW_TAG_subrange_type)),
        ]),
        cu(vec![
            base("int1", "int", 4, DW_ATE_signed),
            d(DW_TAG_structure_type)
                .l("opaque_def")
                .name("opaque")
                .size(8)
                .k(member("x", "int1", 0))
                .k(member("y", "int1", 4)),
            d(DW_TAG_structure_type)
                .l("far")
                .name("far")
                .size(4)
                .k(member("v", "int1", 0)),
        ]),
    ]);
    let mut w = World::new(b);
    // A list at 0x1000 -> 0x2000.
    let mut it1 = Vec::new();
    it1.extend(7i32.to_le_bytes());
    it1.extend([0; 4]);
    it1.extend(0x1018u64.to_le_bytes());
    it1.extend(b"first\0\0\0");
    let mut it2 = Vec::new();
    it2.extend((-9i32).to_le_bytes());
    it2.extend([0; 4]);
    it2.extend(0u64.to_le_bytes());
    it2.extend(b"second\0\0");
    let mut both = it1.clone();
    both.extend(&it2);
    w.mem.add(0x1000, &both);
    w.mem.add(0x3000, &le(&[1, 2, 3, 4], 4));
    w.mem.add(0x3100, &le(&[10, 11, 12, 20, 21, 22], 4));
    w.mem.add(0x4000, &le(&[0x1000], 8));
    w.mem.add(0x4008, &le(&[0x4000], 8));
    // bits: a=5, b=-3 (0b11101), c=0x12345
    let bitsv: u32 = 5 | (0b11101 << 3) | (0x12345 << 8);
    w.mem.add(0x5000, &u32le(bitsv));
    let old: u32 = 6 | (0b10011 << 3);
    w.mem.add(0x5010, &u32le(old));
    // anon: x=1, u1=0x3f800000 (1.0f), s1=3, s2=4
    let mut an = Vec::new();
    an.extend(1i32.to_le_bytes());
    an.extend(1.0f32.to_le_bytes());
    an.extend(3i32.to_le_bytes());
    an.extend(4i32.to_le_bytes());
    w.mem.add(0x5100, &an);
    w.mem.add(0x6000, &2.5f64.to_le_bytes());
    w.mem.add(0x6008, &0.1f64.to_le_bytes());
    w.mem.add(0x6010, &1.5f32.to_le_bytes());
    w.mem.add(
        0x6020,
        &[0, 0, 0, 0, 0, 0, 0, 0xc0, 0x00, 0x40, 0, 0, 0, 0, 0, 0],
    ); // 3.0L
    w.mem.add(0x6100, &u32le(2)); // color BLUE
    w.mem.add(0x6104, &u32le(0xffff_ffff)); // sgn MINUS
    w.mem.add(0x7000, &le(&[0x7100], 8)); // opaque pointer
    w.mem.add(0x7100, &le(&[11, 12], 4));
    w.mem.add(0x7200, &u32le(99)); // struct far
    w.mem.add(0x8000, b"hello\0");
    w.mem.add(0x9000, &le(&[5, 0], 8)); // i128 = 5
    w.var("it", "pitem", At::Mem(0x4000))
        .var("pp", "ppitem", At::Mem(0x4008))
        .var("a", "int4", At::Mem(0x3000))
        .var("m", "int23", At::Mem(0x3100))
        .var(
            "x",
            "int",
            At::Bytes(vec![5, 0, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd]),
        )
        .var("neg", "int", At::Bytes(u32le(-7i32 as u32)))
        .var("u", "uint", At::Bytes(u32le(3_000_000_000)))
        .var("c", "char", At::Bytes(vec![200]))
        .var("uc", "uchar", At::Bytes(vec![200]))
        .var("s", "short", At::Bytes(vec![0xff, 0xff]))
        .var("us", "ushort", At::Bytes(vec![0xff, 0xff]))
        .var("l", "long", At::Bytes((-2i64).to_le_bytes().to_vec()))
        .var("ul", "ulong", At::Bytes(u64::MAX.to_le_bytes().to_vec()))
        .var("flag", "bool", At::Bytes(vec![1]))
        .var("bf", "bits", At::Mem(0x5000))
        .var("ob", "oldbits", At::Mem(0x5010))
        .var("an", "anon", At::Mem(0x5100))
        .var("d", "double", At::Mem(0x6000))
        .var("tenth", "double", At::Mem(0x6008))
        .var("f", "float", At::Mem(0x6010))
        .var("ld", "ldouble", At::Mem(0x6020))
        .var("col", "color", At::Mem(0x6100))
        .var("sg", "sgn", At::Mem(0x6104))
        .var("op", "popaque", At::Mem(0x7000))
        .var("str", "pchar", At::Bytes(le(&[0x8000], 8)))
        .var("vp", "pvoid", At::Bytes(le(&[0x3000], 8)))
        .var("ti", "item_t", At::Mem(0x1000))
        .var("mi", "myint", At::Bytes(u32le(42)))
        .var("ci", "cmyint", At::Bytes(u32le(43)))
        .var("big", "i128", At::Mem(0x9000))
        .var("gone", "int", At::Gone(UA_OPTIMIZED_OUT))
        .var("lost", "int", At::Gone(UA_REGISTER))
        .var("bad", "pitem", At::Bytes(le(&[0x18], 8)))
        .var("main", "int", At::Func(0x401136))
        .var("fp", "pfunc", At::Bytes(le(&[0x401136], 8)))
        .var("arr2", "item2", At::Mem(0x1000))
        .var("reg_s", "item", At::Bytes(it1.clone()));
    w.global("g", "far", At::Mem(0x7200));
    w.ty("struct item", "item")
        .ty("item_t", "item_t")
        .ty("myint", "myint")
        .ty("struct opaque", "opaque_decl")
        .ty("enum color", "color")
        .ty("struct far", "far");
    w.complete.insert(w.b.off("opaque_decl"), "opaque_def");
    w.regs.insert(REG_RAX, 0xffff_ffff_ffff_fffe);
    w.regs.insert(REG_RSP, 0x7ffe_0000);
    w.regs.insert(REG_RIP, 0x401136);
    w.regs.insert(REG_EFLAGS, 0x246);
    w
}

fn check(w: &World, cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (e, want) in cases {
        let got = w.p(e);
        if got != *want {
            bad.push(format!("{e:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn integers() {
    let w = c_world();
    check(
        &w,
        &[
            ("x", "5"),
            ("x + 1", "6"),
            ("neg", "-7"),
            ("neg / 2", "-3"),
            ("neg % 2", "-1"),
            ("neg / -2", "3"),
            ("7 % -3", "1"),
            ("-7 % 3", "-1"),
            ("u", "3000000000"),
            ("u + u", "1705032704"),
            ("u / 7", "428571428"),
            ("neg < u", "0"),
            ("neg < 0", "1"),
            ("neg < 0u", "0"),
            ("neg < 0L", "1"),
            ("neg < 0UL", "0"),
            ("c", "-56 '\\310'"),
            ("uc", "200 '\\310'"),
            ("c + 0", "-56"),
            ("uc + 0", "200"),
            ("uc + uc", "400"),
            ("s", "-1"),
            ("us", "65535"),
            ("us + 1", "65536"),
            ("s == -1", "1"),
            ("us == -1", "0"),
            ("l", "-2"),
            ("ul", "18446744073709551615"),
            ("ul + 1", "0"),
            ("ul > l", "1"),
            ("2147483647 + 1", "-2147483648"),
            ("4294967295u + 1", "0"),
            ("-2147483647 - 1", "-2147483648"),
            ("1 << 31", "-2147483648"),
            ("1 << 32", "0"),
            ("1L << 32", "4294967296"),
            ("1 << -1", "0"),
            ("-8 >> 1", "-4"),
            ("0x80000000 >> 31", "1"),
            ("(int)0x80000000 >> 31", "-1"),
            ("~0", "-1"),
            ("~0u", "4294967295"),
            ("~uc", "-201"),
            ("-uc", "-200"),
            ("!x", "0"),
            ("!0", "1"),
            ("x & 6 | 8 ^ 1", "13"),
            ("x * 3 - 2", "13"),
            ("flag", "true"),
            ("flag + 1", "2"),
            ("mi", "42"),
            ("ci", "43"),
            ("mi + ci", "85"),
            ("sizeof(int)", "4"),
            ("sizeof x", "4"),
            ("sizeof(long double)", "16"),
            ("sizeof(struct item)", "24"),
            ("sizeof(item_t)", "24"),
            ("sizeof(item_t *)", "8"),
            ("sizeof a", "16"),
            ("sizeof m", "24"),
            ("sizeof m[1]", "12"),
            ("sizeof(char)", "1"),
            ("sizeof 1 + 1", "5"),
            ("(unsigned char)300", "44 ','"),
            ("(signed char)200", "-56 '\\310'"),
            ("(short)70000", "4464"),
            ("(unsigned)-1", "4294967295"),
            ("(long)-1", "-1"),
            ("(unsigned long)neg", "18446744073709551609"),
            ("(_Bool)5", "true"),
            ("(bool)0", "false"),
            ("(int)'a' + 1", "98"),
            ("'a' + 1", "98"),
            ("x > 3 ? 100 : 200", "100"),
            ("x > 9 ? 100 : 200", "200"),
            ("x ? u : neg", "3000000000"),
            ("0 ? u : neg", "4294967289"),
            ("1 ? 2 : 1/0", "2"),
            ("0 && 1/0", "0"),
            ("1 || 1/0", "1"),
            ("x && neg", "1"),
            ("x && 0", "0"),
            ("0 || 0", "0"),
            ("sizeof(1/0)", "4"),
            ("sizeof(*it)", "24"),
            ("sizeof *bad", "24"),
            ("true", "1"),
            ("false + 2", "2"),
        ],
    );
}

#[test]
fn members_pointers_arrays() {
    let w = c_world();
    check(
        &w,
        &[
            ("it->key", "7"),
            ("it->next->key", "-9"),
            ("(*it).key", "7"),
            ("(*(*pp)).next->key", "-9"),
            ("(**pp).key", "7"),
            ("(*pp)->next->name", "\"second\""),
            ("it->name", "\"first\""),
            ("it->name[0]", "102 'f'"),
            ("*it->name", "102 'f'"),
            ("it->next->next", "(struct item *) 0x0"),
            ("it->next->next == 0", "1"),
            ("!it->next->next", "1"),
            ("it", "(struct item *) 0x1000"),
            ("it + 1", "(struct item *) 0x1018"),
            ("1 + it", "(struct item *) 0x1018"),
            ("it - 1", "(struct item *) 0xfe8"),
            ("it->next - it", "1"),
            ("&it->next", "(struct item **) 0x1008"),
            ("&it->name[2]", "(char *) 0x1012 \"rst\""),
            ("&*it", "(struct item *) 0x1000"),
            ("*&it->key", "7"),
            ("&it->key", "(int *) 0x1000"),
            ("&a", "(int (*)[4]) 0x3000"),
            ("a", "{1, 2, 3, 4}"),
            ("a[3]", "4"),
            ("3[a]", "4"),
            ("*a", "1"),
            ("*(a + 2)", "3"),
            ("a + 1", "(int *) 0x3004"),
            ("&a[3] - &a[0]", "3"),
            ("&a[3] - a", "3"),
            ("&a[1] > &a[0]", "1"),
            ("a == &a[0]", "1"),
            ("m[1][2]", "22"),
            ("m[0]", "{10, 11, 12}"),
            ("*m[1]", "20"),
            ("m[1] - m[0]", "3"),
            ("a[1]@2", "{2, 3}"),
            ("*a@3", "{1, 2, 3}"),
            ("it->key@2", "{7, 0}"),
            ("*it@2", "{{key = 7, next = 0x1018, name = \"first\"}, {key = -9, next = 0x0, name = \"second\"}}"),
            ("arr2[1].key", "-9"),
            ("arr2[1].name", "\"second\""),
            ("ti.key", "7"),
            ("ti.next->key", "-9"),
            ("str", "(char *) 0x8000 \"hello\""),
            ("str[1]", "101 'e'"),
            ("*str", "104 'h'"),
            ("(char *)vp", "(char *) 0x3000 \"\\001\""),
            ("*(int *)vp", "1"),
            ("*0x3000", "1"),
            ("*(0x3000 + 4)", "2"),
            ("((int *)vp)[3]", "4"),
            ("*(int *)vp@4", "{1, 2, 3, 4}"),
            ("(long)vp", "12288"),
            ("vp + 1", "(void *) 0x3001"),
            ("(struct item *)0x1018", "(struct item *) 0x1018"),
            ("((struct item *)0x1018)->key", "-9"),
            ("((item_t *)0x1018)->key", "-9"),
            ("(struct item *)vp == 0", "0"),
            ("reg_s.key", "7"),
            ("reg_s.name", "\"first\""),
            ("reg_s.name[4]", "116 't'"),
            ("reg_s.next->key", "-9"),
            ("main", "{function} 0x401136"),
            ("&main", "(void (*)()) 0x401136"),
            ("main == $pc", "1"),
            ("fp", "(int (*)()) 0x401136"),
        ],
    );
}

#[test]
fn bitfields_anonymous_enums() {
    let w = c_world();
    check(
        &w,
        &[
            ("bf.a", "5"),
            ("bf.b", "-3"),
            ("bf.c", "74565"),
            ("bf.a + bf.b", "2"),
            ("bf.c == 0x12345", "1"),
            ("ob.a", "6"),
            ("ob.b", "-13"),
            ("an.x", "1"),
            ("an.u1", "1065353216"),
            ("an.u2", "1"),
            ("an.s1 + an.s2", "7"),
            ("col", "BLUE"),
            ("col == BLUE", "1"),
            ("col == GREEN", "0"),
            ("BLUE == col", "1"),
            ("col + 1", "3"),
            ("col > 1", "1"),
            ("sg", "MINUS"),
            ("sg < 0", "1"),
            ("sg == MINUS", "1"),
            ("(enum color)1", "GREEN"),
            ("NULL", "(void *) 0x0"),
            ("it->next->next == NULL", "1"),
            ("op->x", "11"),
            ("op->y", "12"),
            ("sizeof(*op)", "8"),
            ("sizeof(struct opaque)", "8"),
            ("g.v", "99"),
            ("g", "{v = 99}"),
            ("sizeof(struct far)", "4"),
        ],
    );
}

#[test]
fn floats() {
    let w = c_world();
    check(
        &w,
        &[
            ("d", "2.5"),
            ("d > 2", "1"),
            ("d < 2.5", "0"),
            ("d <= 2.5", "1"),
            ("d == 2.5", "1"),
            ("d != 2.5", "0"),
            ("d >= 2.50000001", "0"),
            ("tenth == 0.1", "1"),
            ("tenth == 0.1f", "0"),
            ("tenth > 0.1f", "0"),
            ("tenth < 0.1f", "1"),
            ("f == 1.5", "1"),
            ("f == 1.5f", "1"),
            ("f < d", "1"),
            ("ld == 3", "1"),
            ("ld > d", "1"),
            ("ld == 3.0L", "1"),
            ("-d", "-2.5"),
            ("-d < 0", "1"),
            ("!d", "0"),
            ("d && 1", "1"),
            ("(int)d", "2"),
            ("(int)-d", "-2"),
            ("(long)1e18", "1000000000000000000"),
            ("(unsigned char)d", "2 '\\002'"),
            ("(double)x", "5"),
            ("(float)tenth", "0.1"),
            ("(double)(float)tenth == tenth", "0"),
            ("(float)16777217", "16777216"),
            ("(float)16777217 == 16777216", "1"),
            ("16777217 == (float)16777217", "1"),
            ("(double)ul", "1.8446744073709552e+19"),
            ("1.5", "1.5"),
            ("0.1", "0.1"),
            ("1e300", "1e+300"),
            ("1e400", "inf"),
            ("1e-400", "0"),
            ("4.9406564584124654e-324", "5e-324"),
            ("2.4703282292062328e-324", "5e-324"),
            ("2.4703282292062327e-324", "0"),
            ("1.5f", "1.5"),
            ("3.4028235e38f", "3.4028235e+38"),
            ("3.4028236e38f", "inf"),
            ("0.1L", "0.1"),
            ("0.1L == 0.1", "0"),
            ("0.1L > 0.1", "0"),
            ("0.1f > 0.1", "1"),
            ("1e10 > 9999999999", "1"),
            ("x < 5.000001", "1"),
            ("x > 4.9999999999999999999", "0"),
            ("sizeof(1.5f)", "4"),
            ("sizeof(1.5)", "8"),
            ("x ? 1.5 : 2", "1.5"),
        ],
    );
}

#[test]
fn registers() {
    let w = c_world();
    check(
        &w,
        &[
            ("$rax", "-2"),
            ("$eax", "-2"),
            ("$rax + 3", "1"),
            ("$sp", "(void *) 0x7ffe0000"),
            ("$rsp + 8", "(void *) 0x7ffe0008"),
            ("$pc", "(void (*)()) 0x401136"),
            ("$eflags", "582"),
            ("$eflags & 0x40", "64"),
        ],
    );
    assert_eq!(w.kind("$rbx"), Some(Kind::Register));
}

#[test]
fn semantic_errors() {
    let w = c_world();
    for (e, k) in [
        ("nosuch", Kind::NoSymbol),
        ("it->nosuch", Kind::NoMember),
        ("x.y", Kind::NotStruct),
        ("it.key", Kind::NotStruct),
        ("x->y", Kind::NotPointer),
        ("*x", Kind::Memory),
        ("*d", Kind::NotPointer),
        ("x[1]", Kind::NotPointer),
        ("&1", Kind::NotLvalue),
        ("&(x + 1)", Kind::NotLvalue),
        ("&x", Kind::NotInMemory),
        ("x@2", Kind::NotInMemory),
        ("*vp", Kind::VoidValue),
        ("vp[1]", Kind::VoidValue),
        ("d + 1", Kind::FloatArith),
        ("d * d", Kind::FloatArith),
        ("d % 2", Kind::FloatArith),
        ("big + 1", Kind::Wide),
        ("&bf.a", Kind::BitfieldAddr),
        ("sizeof bf.a", Kind::BadOperands),
        ("(a@2) + 1", Kind::AtNotLast),
        ("-a@2", Kind::NotScalar),
        ("a[0]@0", Kind::AtCount),
        ("a[0]@-1", Kind::AtCount),
        ("1 / 0", Kind::DivZero),
        ("x % (x - 5)", Kind::DivZero),
        ("bad->key", Kind::Memory),
        ("*(int *)0", Kind::Memory),
        ("gone", Kind::OptimizedOut),
        ("lost + 1", Kind::OptimizedOut),
        ("(struct item)x", Kind::BadCast),
        ("(double *)d", Kind::BadCast),
        ("(int)*it", Kind::BadCast),
        ("\"abc\"", Kind::StringLiteral),
        ("(struct nosuch *)0", Kind::NoType),
        ("-it", Kind::NotScalar),
        ("!*it", Kind::NotScalar),
        ("*it && 1", Kind::NotScalar),
        ("it * 2", Kind::BadOperands),
        ("it + it", Kind::BadOperands),
        ("it - a", Kind::BadOperands),
        ("*it == *it", Kind::BadOperands),
        ("x ? *it : 1", Kind::BadOperands),
        ("1 << d", Kind::FloatArith),
        ("~d", Kind::NotScalar),
        ("m[0]@2", Kind::SubArray),
        ("(Foo &)x", Kind::Unsupported),
    ] {
        assert_eq!(w.kind(e), Some(k), "{e}");
    }
    // Messages point at the offending part.
    assert_eq!(
        w.p("1 + nosuch"),
        "error: No symbol \"nosuch\" in current context."
    );
    assert_eq!(
        w.p("it->next->nosuch"),
        "error: There is no member named nosuch."
    );
    assert_eq!(
        w.p("bad->key"),
        "error: Cannot access memory at address 0x18"
    );
    assert_eq!(w.p("gone"), "error: \"gone\" is optimized out here");
}

#[test]
fn compile_once_evaluate_many() {
    let mut w = c_world();
    let (e, reqs) = w.compile("it->key + x").unwrap();
    // Compiling asks for both identifiers' types; nothing else.
    assert_eq!(reqs.len(), 2);
    let v = w.eval(&e).unwrap();
    assert_eq!(v.as_u64(), 12);
    // New target state, same compiled expression.
    w.mem.regions.retain(|(a, _)| *a != 0x1000);
    let mut it1 = 100i32.to_le_bytes().to_vec();
    it1.extend([0; 20]);
    w.mem.add(0x1000, &it1);
    w.vars
        .insert("x".into(), ("int", At::Bytes(u32le(1)), false));
    assert_eq!(w.eval(&e).unwrap().as_u64(), 101);
    // The type changed: stale.
    w.vars
        .insert("x".into(), ("long", At::Bytes(le(&[1], 8)), false));
    assert_eq!(w.eval(&e).unwrap_err().kind, Kind::Stale);
    // A condition.
    w.vars
        .insert("x".into(), ("int", At::Bytes(u32le(1)), false));
    let (c, _) = w.compile("it->key > 50 && x").unwrap();
    assert!(w.eval(&c).unwrap().is_true());
    w.vars
        .insert("x".into(), ("int", At::Bytes(u32le(0)), false));
    assert!(!w.eval(&c).unwrap().is_true());
}

#[test]
fn ambiguous_casts() {
    let w = c_world();
    check(
        &w,
        &[
            ("(myint)-1", "-1"),
            ("(myint)-1 < 0", "1"),
            ("(item_t *)0x1000 == it", "1"),
            ("(x)-1", "4"),
            ("(x) * 2", "10"),
            ("(x)&1", "1"),
            ("sizeof(x)", "4"),
            ("sizeof(myint)", "4"),
            ("sizeof(item_t)", "24"),
            ("(myint)*it->name", "102"),
            ("(uint8_t)300", "44 ','"),
            ("(size_t)-1", "18446744073709551615"),
            ("(int64_t)u", "3000000000"),
        ],
    );
}

// ---------------------------------------------------------------------------
// C++

fn cxx_world() -> World {
    let b = build(&[cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        base("bool", "bool", 1, DW_ATE_boolean),
        d(DW_TAG_class_type)
            .l("Base")
            .name("Base")
            .size(8)
            .k(member("b", "int", 0))
            .k(member("shared", "int", 4)),
        d(DW_TAG_class_type)
            .l("Other")
            .name("Other")
            .size(4)
            .k(member("o", "int", 0)),
        d(DW_TAG_class_type)
            .l("VBase")
            .name("VBase")
            .size(4)
            .k(member("vb", "int", 0)),
        d(DW_TAG_class_type)
            .l("Derived")
            .name("Derived")
            .size(32)
            .k(d(DW_TAG_inheritance)
                .ty("Base")
                .a(DW_AT_data_member_location, V::U(0)))
            .k(d(DW_TAG_inheritance)
                .ty("Other")
                .a(DW_AT_data_member_location, V::U(8)))
            .k(d(DW_TAG_inheritance).ty("VBase").a(
                DW_AT_data_member_location,
                V::Expr(vec![0x12, 0x06, 0x08, 0x18, 0x1c, 0x06, 0x22]),
            ))
            .k(member("d", "int", 12))
            .k(member("shared", "int", 16))
            .k(d(DW_TAG_member)
                .name("r")
                .ty("intref")
                .a(DW_AT_data_member_location, V::U(24)))
            .k(d(DW_TAG_variable)
                .name("count")
                .ty("int")
                .a(DW_AT_external, V::Flag)
                .a(DW_AT_declaration, V::Flag)),
        ptr("pDerived", Some("Derived")),
        d(DW_TAG_const_type).l("cpDerived").ty("pDerived"),
        d(DW_TAG_reference_type).l("intref").size(8).ty("int"),
        d(DW_TAG_reference_type).l("dref").size(8).ty("Derived"),
    ])]);
    let mut w = World::new(b);
    w.lang = LANG_CXX;
    // Derived at 0x1000: b=1, shared(base)=2, o=3, d=4, shared=5, r -> 0x2000
    let mut dv = Vec::new();
    for v in [1i32, 2, 3, 4, 5, 0] {
        dv.extend(v.to_le_bytes());
    }
    dv.extend(0x2000u64.to_le_bytes());
    w.mem.add(0x1000, &dv);
    w.mem.add(0x2000, &77i32.to_le_bytes());
    w.mem.add(0x3000, &le(&[0x1000], 8));
    w.var("this", "cpDerived", At::Bytes(le(&[0x1000], 8)))
        .var("obj", "Derived", At::Mem(0x1000))
        .var("ri", "intref", At::Mem(0x1018))
        .var("dr", "dref", At::Mem(0x3000))
        .var("ival", "int", At::Bytes(vec![9, 0, 0, 0]));
    w.global("shared", "int", At::Bytes(vec![100, 0, 0, 0]));
    w.ty("Derived", "Derived");
    w.global("gonly", "int", At::Bytes(vec![50, 0, 0, 0]));
    w
}

#[test]
fn cxx() {
    let w = cxx_world();
    check(
        &w,
        &[
            ("this->d", "4"),
            ("this->b", "1"),
            ("this->o", "3"),
            ("this->shared", "5"),
            ("d", "4"),
            ("b + o", "4"),
            ("shared", "5"),
            ("gonly", "50"),
            ("obj.b", "1"),
            ("obj.o", "3"),
            ("(*this).d", "4"),
            ("this->r", "(int &) @0x2000: 77"),
            ("this->r + 1", "78"),
            ("r * 2", "154"),
            ("ri", "(int &) @0x2000: 77"),
            ("ri + 1", "78"),
            ("dr.d", "4"),
            ("dr.r", "(int &) @0x2000: 77"),
            ("&dr.d", "(int *) 0x100c"),
            ("ival > 3", "true"),
            ("ival == 3", "false"),
            ("!ival", "false"),
            ("true", "true"),
            ("ival && true", "true"),
            ("nullptr", "(void *) 0x0"),
            ("static_cast<long>(ival) * 2", "18"),
            ("reinterpret_cast<Derived *>(0x1000)->d", "4"),
            ("sizeof(Derived)", "32"),
        ],
    );
    for (e, k) in [
        ("this->vb", Kind::VirtualBase),
        ("this->count", Kind::StaticMember),
        ("obj.nosuch", Kind::NoMember),
        ("nosuch", Kind::NoSymbol),
    ] {
        assert_eq!(w.kind(e), Some(k), "{e}");
    }
}

#[test]
fn scoped_enumerators() {
    let b = build(&[cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        d(DW_TAG_namespace).name("geo").k(d(DW_TAG_enumeration_type)
            .l("Color")
            .name("Color")
            .size(4)
            .ty("int")
            .a(DW_AT_enum_class, V::Flag)
            .k(enumr("Red", 0))
            .k(enumr("Blue", 5))),
    ])]);
    let mut w = World::new(b);
    w.lang = LANG_CXX;
    w.mem.add(0x100, &5u32.to_le_bytes());
    w.global("geo::g_color", "Color", At::Mem(0x100));
    w.ty("geo::Color", "Color");
    check(
        &w,
        &[
            ("geo::g_color == geo::Color::Blue", "true"),
            ("geo::g_color == geo::Color::Red", "false"),
            ("geo::Color::Blue + 1", "6"),
            ("(int)geo::Color::Blue", "5"),
        ],
    );
    assert_eq!(w.kind("geo::Color::Green"), Some(Kind::NoSymbol));
    assert_eq!(w.kind("nons::X"), Some(Kind::NoSymbol));
}
