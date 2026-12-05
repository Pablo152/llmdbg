//! Parser tests: postfix shape, literal types, type names, candidates and
//! every syntax error with its column.

use ldb_cexpr::compile::Compiler;
use ldb_cexpr::consts::*;
use ldb_cexpr::{Expr, Kind};

fn parse(s: &str) -> Expr {
    match Compiler::new(s.as_bytes(), LANG_CXX) {
        Ok(c) => c.expr,
        Err(e) => panic!("{s:?}: {e:?}"),
    }
}

/// The node ops of `s`, as short names.
fn shape(s: &str) -> String {
    let e = parse(s);
    let mut v = Vec::new();
    for nd in &e.nodes[..e.n] {
        let t = match nd.op {
            N_NUM => format!("{}", nd.a),
            N_FLOAT => "F".into(),
            N_STR => "S".into(),
            N_IDENT => String::from_utf8_lossy(e.ident(nd.a as usize)).into_owned(),
            N_REG => format!("$r{}", nd.a),
            N_NULL => "null".into(),
            N_SIZEOF_T => "sizeof(T)".into(),
            N_NEG => "neg".into(),
            N_POS => "pos".into(),
            N_NOT => "!".into(),
            N_BITNOT => "~".into(),
            N_DEREF => "*".into(),
            N_ADDR => "&".into(),
            N_CAST => "cast".into(),
            N_SIZEOF_B => format!("sizeof>{}", nd.a),
            N_SIZEOF_E => "/sizeof".into(),
            N_MEMBER => format!(
                ".{}",
                String::from_utf8_lossy(&e.src[nd.a as usize..nd.b as usize])
            ),
            N_ARROW => format!(
                "->{}",
                String::from_utf8_lossy(&e.src[nd.a as usize..nd.b as usize])
            ),
            N_MUL => "*2".into(),
            N_DIV => "/".into(),
            N_MOD => "%".into(),
            N_ADD => "+".into(),
            N_SUB => "-".into(),
            N_SHL => "<<".into(),
            N_SHR => ">>".into(),
            N_LT => "<".into(),
            N_GT => ">".into(),
            N_LE => "<=".into(),
            N_GE => ">=".into(),
            N_EQ => "==".into(),
            N_NE => "!=".into(),
            N_BAND => "&2".into(),
            N_BXOR => "^".into(),
            N_BOR => "|".into(),
            N_AT => "@".into(),
            N_INDEX => "[]".into(),
            N_LAND_B => format!("&&>{}", nd.a),
            N_LAND_E => "/&&".into(),
            N_LOR_B => format!("||>{}", nd.a),
            N_LOR_E => "/||".into(),
            N_COND => format!("?>{}", nd.a),
            N_ELSE => format!(":>{}", nd.a),
            N_ENDIF => format!("/?{}", nd.b),
            _ => format!("op{}", nd.op),
        };
        v.push(t);
    }
    v.join(" ")
}

#[test]
fn precedence_and_shape() {
    for (s, want) in [
        ("a + b * c", "a b c *2 +"),
        ("(a + b) * c", "a b + c *2"),
        ("a - b - c", "a b - c -"),
        ("a << 1 + 2", "a 1 2 + <<"),
        ("a < b == c < d", "a b < c d < =="),
        ("a & b ^ c | d", "a b &2 c ^ d |"),
        ("*p.x", "p .x *"),
        ("-a[1]", "a 1 [] neg"),
        ("&a[1]->b", "a 1 [] ->b &"),
        ("!~-+x", "x pos neg ~ !"),
        ("p->q->r.s[2][3]", "p ->q ->r .s 2 [] 3 []"),
        ("a[b[c]]", "a b c [] []"),
        ("a && b", "a &&>4 b /&&"),
        ("a || b && c", "a ||>7 b &&>6 c /&& /||"),
        ("a && b || c", "a &&>4 b /&& ||>7 c /||"),
        ("a ? b : c", "a ?>4 b :>6 c /?3"),
        ("a ? b : c ? d : e", "a ?>4 b :>11 c ?>8 d :>10 e /?7 /?3"),
        ("a ? b ? c : d : e", "a ?>9 b ?>6 c :>8 d /?5 :>11 e /?8"),
        ("a || b ? c : d", "a ||>4 b /|| ?>7 c :>9 d /?6"),
        ("a ? b : c || d", "a ?>4 b :>9 c ||>8 d /|| /?3"),
    ] {
        assert_eq!(shape(s), want, "{s}");
    }
    for (s, want) in [
        ("sizeof x + 1", "sizeof>2 x /sizeof 1 +"),
        ("sizeof (x) + 1", "sizeof>2 x /sizeof 1 +"),
        ("sizeof(int) * 2", "sizeof(T) 2 *2"),
        ("sizeof *p->q", "sizeof>4 p ->q * /sizeof"),
        ("(int)x + 1", "x cast 1 +"),
        ("(char *)p + 1", "p cast 1 +"),
        ("(struct item *)p->next", "p ->next cast"),
        ("static_cast<int>(x).y", "x cast .y"),
        ("reinterpret_cast<T *>(p)->f", "p cast ->f"),
        ("-static_cast<long>(x)", "x cast neg"),
        ("a@2", "a 2 @"),
        ("*a@n+1", "a * n 1 + @"),
        ("a << b@c", "a b c @ <<"),
        ("ns::a::b + ::g", "ns::a::b ::g +"),
        ("this->x", "this ->x"),
        ("$rax + $pc", "$r0 $r16 +"),
        ("true || nullptr", "1 ||>4 null /||"),
        ("x.y.z", "x .y .z"),
        ("((x))", "x"),
    ] {
        assert_eq!(shape(s), want, "{s}");
    }
}

#[test]
fn identifiers_are_shared() {
    let e = parse("p->a + p->b + q");
    assert_eq!(e.nidents, 2);
    assert_eq!(e.ident(0), b"p");
    assert_eq!(e.ident(1), b"q");
}

#[test]
fn literal_types() {
    for (s, v, p) in [
        ("0", 0, P_INT),
        ("2147483647", 2147483647, P_INT),
        ("2147483648", 2147483648, P_LONG),
        ("0x7fffffff", 0x7fffffff, P_INT),
        ("0xffffffff", 0xffffffff, P_UINT),
        ("0x100000000", 0x100000000, P_LONG),
        ("4294967296", 4294967296, P_LONG),
        ("9223372036854775807", 9223372036854775807, P_LONG),
        ("9223372036854775808", 9223372036854775808, P_ULONG),
        ("0xffffffffffffffff", u64::MAX, P_ULONG),
        ("18446744073709551615", u64::MAX, P_ULONG),
        ("1u", 1, P_UINT),
        ("1U", 1, P_UINT),
        ("4294967296u", 4294967296, P_ULONG),
        ("1l", 1, P_LONG),
        ("1ul", 1, P_ULONG),
        ("1LU", 1, P_ULONG),
        ("1ll", 1, P_LONG),
        ("1ull", 1, P_ULONG),
        ("0b101", 5, P_INT),
        ("017", 15, P_INT),
        ("'a'", 97, P_CHAR),
        ("'\\n'", 10, P_CHAR),
        ("'\\0'", 0, P_CHAR),
        ("'\\x41'", 65, P_CHAR),
        ("'\\101'", 65, P_CHAR),
        ("'\\377'", 255, P_CHAR),
        ("'\\''", 39, P_CHAR),
        ("'\\\\'", 92, P_CHAR),
        ("true", 1, P_BOOL),
        ("false", 0, P_BOOL),
    ] {
        let e = parse(s);
        assert_eq!(e.n, 1, "{s}");
        assert_eq!(e.nodes[0].op, N_NUM, "{s}");
        assert_eq!(e.nodes[0].a, v, "{s}");
        assert_eq!(e.nodes[0].b, p as u64, "{s}");
    }
    for (s, suf) in [
        ("1.5", FS_DOUBLE),
        ("1e3", FS_DOUBLE),
        ("1.", FS_DOUBLE),
        (".5", FS_DOUBLE),
        ("2.5f", FS_FLOAT),
        ("1e-3F", FS_FLOAT),
        ("1.5L", FS_LONG),
        ("0.1l", FS_LONG),
    ] {
        let e = parse(s);
        assert_eq!(e.nodes[0].op, N_FLOAT, "{s}");
        assert_eq!(e.nodes[0].a, suf, "{s}");
    }
}

#[test]
fn registers() {
    for (s, r, k) in [
        ("$rax", REG_RAX, RG_LONG),
        ("$rdx", REG_RDX, RG_LONG),
        ("$r8", 8, RG_LONG),
        ("$r15", 15, RG_LONG),
        ("$rip", REG_RIP, RG_CODE),
        ("$pc", REG_RIP, RG_CODE),
        ("$sp", REG_RSP, RG_DATA),
        ("$rsp", REG_RSP, RG_DATA),
        ("$fp", REG_RBP, RG_DATA),
        ("$rbp", REG_RBP, RG_DATA),
        ("$eax", REG_RAX, RG_INT),
        ("$edi", REG_RDI, RG_INT),
        ("$r9d", 9, RG_INT),
        ("$r12d", 12, RG_INT),
        ("$eflags", REG_EFLAGS, RG_FLAGS),
        ("$fs_base", REG_FS_BASE, RG_LONG),
        ("$gs_base", REG_GS_BASE, RG_LONG),
        ("$orig_rax", REG_ORIG_RAX, RG_LONG),
    ] {
        let e = parse(s);
        assert_eq!(
            (e.nodes[0].op, e.nodes[0].a, e.nodes[0].b),
            (N_REG, r, k as u64),
            "{s}"
        );
    }
}

#[test]
fn type_names() {
    for (s, prim, tag, name, ptr) in [
        ("(int)x", P_INT, TG_NONE, "", 0),
        ("(unsigned)x", P_UINT, TG_NONE, "", 0),
        ("(unsigned int)x", P_UINT, TG_NONE, "", 0),
        ("(long unsigned int)x", P_ULONG, TG_NONE, "", 0),
        ("(unsigned long long)x", P_ULLONG, TG_NONE, "", 0),
        ("(long long int)x", P_LLONG, TG_NONE, "", 0),
        ("(short)x", P_SHORT, TG_NONE, "", 0),
        ("(unsigned short int)x", P_USHORT, TG_NONE, "", 0),
        ("(signed char)x", P_SCHAR, TG_NONE, "", 0),
        ("(unsigned char)x", P_UCHAR, TG_NONE, "", 0),
        ("(char)x", P_CHAR, TG_NONE, "", 0),
        ("(signed)x", P_INT, TG_NONE, "", 0),
        ("(float)x", P_FLOAT, TG_NONE, "", 0),
        ("(double)x", P_DOUBLE, TG_NONE, "", 0),
        ("(long double)x", P_LDOUBLE, TG_NONE, "", 0),
        ("(bool)x", P_BOOL, TG_NONE, "", 0),
        ("(_Bool)x", P_BOOL, TG_NONE, "", 0),
        ("(wchar_t)x", P_WCHAR, TG_NONE, "", 0),
        ("(const char *)x", P_CHAR, TG_NONE, "", 1),
        ("(char * const *)x", P_CHAR, TG_NONE, "", 2),
        ("(void **)x", P_VOID, TG_NONE, "", 2),
        ("(volatile unsigned long *)x", P_ULONG, TG_NONE, "", 1),
        ("(struct item *)x", P_DIE, TG_STRUCT, "item", 1),
        ("(union u)x", P_DIE, TG_UNION, "u", 0),
        ("(enum color)x", P_DIE, TG_ENUM, "color", 0),
        ("(class C *)x", P_DIE, TG_CLASS, "C", 1),
        ("(item_t *)x", P_DIE, TG_NONE, "item_t", 1),
        ("(ns::Rect *)x", P_DIE, TG_NONE, "ns::Rect", 1),
        ("(const Foo * const)x", P_DIE, TG_NONE, "Foo", 1),
        ("sizeof(struct item)", P_DIE, TG_STRUCT, "item", 0),
        ("sizeof(unsigned long)", P_ULONG, TG_NONE, "", 0),
        ("static_cast<int *>(x)", P_INT, TG_NONE, "", 1),
    ] {
        let e = parse(s);
        assert_eq!(e.ntnames, 1, "{s}");
        let t = e.tnames[0];
        assert_eq!((t.prim, t.tag, t.ptr), (prim, tag, ptr), "{s}");
        assert_eq!(e.type_name(0).1, name.as_bytes(), "{s}");
    }
    let e = parse("(Foo &)x");
    assert!(e.tnames[0].is_ref);
}

#[test]
fn candidates() {
    // (name) before * & + - is ambiguous: parsed as a value until the
    // compiler learns the name is a type.
    for (s, n, shape_if_value) in [
        ("(T)*p", 1, "T p *2"),
        ("(T)&x", 1, "T x &2"),
        ("(T)-1", 1, "T 1 -"),
        ("(T)+1", 1, "T 1 +"),
        ("sizeof(x)", 1, "sizeof>2 x /sizeof"),
        ("(a)-(b)-c", 2, "a b - c -"),
        ("(T)(x)", 0, "x cast"),
        ("(T)x", 0, "x cast"),
        ("(x)", 0, "x"),
        ("(x)[1]", 0, "x 1 []"),
        ("(T *)p", 0, "p cast"),
    ] {
        let e = parse(s);
        assert_eq!(e.ncands, n, "{s}");
        assert_eq!(shape(s), shape_if_value, "{s}");
    }
    let e = parse("(a)-(b)-c");
    assert_eq!(e.type_name(0x80).1, b"a");
    assert_eq!(e.type_name(0x81).1, b"b");
    // With the hint that `a` is a type.
    let mut e = parse("(a)-(b)-c");
    e.hints = 1;
    ldb_cexpr::parse::parse(&mut e).unwrap();
    // The cast binds tighter than binary minus: `((a)(-(b))) - c`.
    let ops: Vec<u8> = e.nodes[..e.n].iter().map(|n| n.op).collect();
    assert_eq!(ops, vec![N_IDENT, N_NEG, N_CAST, N_IDENT, N_SUB]);
}

/// The kind and column range of the syntax error of `s`.
fn error(s: &str) -> (Kind, u16, u16) {
    match Compiler::new(s.as_bytes(), LANG_C) {
        Ok(_) => panic!("{s:?} parsed"),
        Err(e) => (e.kind, e.start, e.end),
    }
}

#[test]
fn syntax_errors() {
    for (s, k, a, b) in [
        ("", Kind::Empty, 0, 0),
        ("   ", Kind::Empty, 3, 3),
        ("a = 1", Kind::Assignment, 2, 3),
        ("a += 1", Kind::Assignment, 2, 4),
        ("a <<= 1", Kind::Assignment, 2, 5),
        ("a++", Kind::IncDec, 1, 3),
        ("--a", Kind::IncDec, 0, 2),
        ("f(x)", Kind::Call, 1, 2),
        ("p->f(1)", Kind::MethodCall, 0, 5),
        ("v.size()", Kind::MethodCall, 0, 7),
        ("a[0].m (1)", Kind::MethodCall, 0, 8),
        ("(v.size)()", Kind::Call, 8, 9),
        ("a, b", Kind::Comma, 1, 2),
        ("a +", Kind::ExpectedOperand, 3, 3),
        ("a + * ", Kind::ExpectedOperand, 6, 6),
        ("(a + b", Kind::Unbalanced, 0, 0),
        ("a + b)", Kind::Unbalanced, 5, 6),
        ("a[1", Kind::Unbalanced, 1, 1),
        ("a]", Kind::Unbalanced, 1, 2),
        ("(a]", Kind::Unbalanced, 0, 0),
        ("a ? b", Kind::MissingColon, 0, 0),
        ("a : b", Kind::ExpectedOperator, 2, 3),
        ("(a ? b) : c", Kind::MissingColon, 1, 1),
        ("1x", Kind::BadNumber, 0, 2),
        ("0x", Kind::BadNumber, 0, 2),
        ("0xg", Kind::BadNumber, 0, 3),
        ("09", Kind::BadNumber, 0, 2),
        ("1lll", Kind::BadNumber, 0, 4),
        ("1uu", Kind::BadNumber, 0, 3),
        ("1.5.2", Kind::BadNumber, 0, 5),
        ("1e", Kind::BadNumber, 0, 2),
        ("1e+", Kind::BadNumber, 0, 2),
        ("99999999999999999999", Kind::NumberTooLarge, 0, 20),
        ("0x10000000000000000", Kind::NumberTooLarge, 0, 19),
        ("''", Kind::BadChar, 0, 2),
        ("'ab'", Kind::Unterminated, 0, 2),
        ("'a", Kind::Unterminated, 0, 2),
        ("'\\q'", Kind::BadEscape, 1, 3),
        ("'\\x'", Kind::BadEscape, 1, 3),
        ("'\\x123'", Kind::BadEscape, 1, 6),
        ("\"abc", Kind::Unterminated, 1, 4),
        ("$foo", Kind::UnknownRegister, 0, 4),
        ("$r16", Kind::UnknownRegister, 0, 4),
        ("$", Kind::UnknownRegister, 0, 1),
        ("a.", Kind::ExpectedMember, 1, 2),
        ("a->1", Kind::ExpectedMember, 1, 4),
        ("a .* b", Kind::MemberPointer, 2, 4),
        ("a ->* b", Kind::MemberPointer, 2, 5),
        ("int", Kind::TypeAsValue, 0, 3),
        ("x + struct", Kind::TypeAsValue, 4, 10),
        ("dynamic_cast<T *>(p)", Kind::DynamicCast, 0, 12),
        ("static_cast(x)", Kind::BadTypeName, 0, 12),
        ("static_cast<int>x", Kind::ExpectedOperand, 16, 17),
        ("(int float)x", Kind::BadTypeName, 1, 10),
        ("(struct)x", Kind::BadTypeName, 7, 8),
        ("(int (*)(void))x", Kind::BadTypeName, 5, 6),
        ("(int[3])x", Kind::BadTypeName, 4, 5),
        ("(long long long)x", Kind::BadTypeName, 1, 15),
        ("(short long)x", Kind::BadTypeName, 1, 11),
        ("(unsigned signed)x", Kind::BadTypeName, 1, 16),
        ("(unsigned float)x", Kind::BadTypeName, 1, 15),
        ("(T * x)y", Kind::ExpectedOperator, 7, 8),
        ("a b", Kind::ExpectedOperator, 2, 3),
        ("1 2", Kind::ExpectedOperator, 2, 3),
        ("a #", Kind::BadChar, 2, 3),
        ("a {", Kind::BadChar, 2, 3),
        ("a;", Kind::BadChar, 1, 2),
        ("::", Kind::BadChar, 0, 2),
        ("()", Kind::ExpectedOperand, 1, 2),
        ("sizeof", Kind::ExpectedOperand, 6, 6),
        ("x ~ y", Kind::ExpectedOperator, 2, 3),
        ("x ! y", Kind::ExpectedOperator, 2, 3),
    ] {
        assert_eq!(error(s), (k, a, b), "{s:?}");
    }
}

#[test]
fn limits() {
    // The text.
    let long = "x+".repeat(248) + "x";
    assert_eq!(error(&long).0, Kind::TooLong);
    // Nodes.
    let many = (0..170).map(|_| "1").collect::<Vec<_>>().join("+");
    assert_eq!(error(&many).0, Kind::TooComplex);
    // Identifiers.
    let ids = (0..17)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join("+");
    assert_eq!(error(&ids).0, Kind::TooComplex);
    // Value stack (right-nested) and operator stack.
    let right = (0..20).map(|_| "1+(").collect::<String>() + "1" + &")".repeat(20);
    assert_eq!(error(&right).0, Kind::TooDeep);
    let parens = "(".repeat(40) + "1" + &")".repeat(40);
    assert_eq!(error(&parens).0, Kind::TooDeep);
    // Type names.
    let casts = (0..9).map(|_| "(int)").collect::<String>() + "x";
    assert_eq!(error(&casts).0, Kind::TooComplex);
    // Exactly at the limits is fine.
    let ok = (0..16)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join("+");
    assert!(Compiler::new(ok.as_bytes(), LANG_C).is_ok());
    let ok = "(".repeat(30) + "1" + &")".repeat(30);
    assert!(Compiler::new(ok.as_bytes(), LANG_C).is_ok());
}
