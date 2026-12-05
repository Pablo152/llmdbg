mod common;
use common::*;
use ldb_dwarf::consts::*;
use ldb_fmt::consts::*;

fn world() -> World {
    let b = build(&[cu(vec![
        base("int", "int", 4, DW_ATE_signed),
        base("char", "char", 1, DW_ATE_signed_char),
        base("long", "long int", 8, DW_ATE_signed),
        base("uint", "unsigned int", 4, DW_ATE_unsigned),
        base("double", "double", 8, DW_ATE_float),
        d(DW_TAG_structure_type)
            .l("item")
            .name("item")
            .size(24)
            .k(member("key", "int", 0))
            .k(member("next", "pitem", 8))
            .k(member("name", "char8", 16)),
        ptr("pitem", Some("item")),
        ptr("pchar", Some("char")),
        array("char8", "char", &[8]),
        array("int4", "int", &[4]),
        array("int23", "int", &[2, 3]),
    ])]);
    let mut w = World::new(b);
    // struct item at 0x1000 -> 0x2000 -> null
    let mut it1 = Vec::new();
    it1.extend(7i32.to_le_bytes());
    it1.extend([0; 4]);
    it1.extend(0x2000u64.to_le_bytes());
    it1.extend(b"first\0\0\0");
    let mut it2 = Vec::new();
    it2.extend(9i32.to_le_bytes());
    it2.extend([0; 4]);
    it2.extend(0u64.to_le_bytes());
    it2.extend(b"second\0\0");
    w.mem.add(0x1000, &it1);
    w.mem.add(0x2000, &it2);
    w.mem.add(0x3000, &le(&[1, 2, 3, 4], 4));
    w.mem.add(0x4000, &le(&[0x1000], 8));
    w.mem.add(0x5000, &le(&[10, 11, 12, 20, 21, 22], 4));
    w.var("it", "pitem", At::Mem(0x4000));
    w.var("a", "int4", At::Mem(0x3000));
    w.var("m", "int23", At::Mem(0x5000));
    w.var("x", "int", At::Bytes(vec![5, 0, 0, 0]));
    w.var("d", "double", At::Bytes(2.5f64.to_le_bytes().to_vec()));
    w.ty("struct item", "item");
    w
}

#[test]
fn smoke() {
    let w = world();
    for (e, want) in [
        ("1 + 2 * 3", "7"),
        ("x", "5"),
        ("x * 2 + 1", "11"),
        ("it->key", "7"),
        ("it->next->key", "9"),
        ("(*it).key", "7"),
        ("it->name", "\"first\""),
        ("it->next->name[1]", "101 'e'"),
        ("a[2]", "3"),
        ("a", "{1, 2, 3, 4}"),
        ("*a", "1"),
        ("*(a + 3)", "4"),
        ("m[1][2]", "22"),
        ("m[1]", "{20, 21, 22}"),
        ("a[1]@2", "{2, 3}"),
        ("it->next->next == 0", "1"),
        ("it->key > 3 && it->next->key == 9", "1"),
        ("x > 3 ? 100 : 200", "100"),
        ("sizeof(struct item)", "24"),
        ("sizeof it->name", "8"),
        ("sizeof a / sizeof a[0]", "4"),
        ("-x", "-5"),
        ("~0u", "4294967295"),
        ("1 << 3", "8"),
        ("-7 / 2", "-3"),
        ("-7 % 2", "-1"),
        ("7u / 2", "3"),
        ("d > 2", "1"),
        ("d == 2.5", "1"),
        ("d < 2.4999", "0"),
        ("(int)d", "2"),
        ("1.5", "1.5"),
        ("(char)65", "65 'A'"),
        ("'a'", "97 'a'"),
        ("it->next - it", "170"),
    ] {
        assert_eq!(w.p(e), want, "{e}");
    }
}
