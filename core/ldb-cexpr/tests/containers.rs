//! C++ standard-library objects in expressions, over hand-built libstdc++
//! DWARF (ldb-cxx's fixtures, GCC 16's layouts) and memory images: `v[i]`
//! on every indexable kind, the element as an lvalue (`v[i].m`, `&v[i]`,
//! `v[i]->m`, `v[i]@n`), the bounds and corruption errors, smart pointers
//! and optionals, values not in memory, and the operations that stay out
//! (lookup by key, method calls, `*` on a container).

mod common;

use common::stdlib::*;
use common::*;
use ldb_cexpr::consts::*;
use ldb_cexpr::eval;
use ldb_cexpr::{Kind, Reply, Request};
use ldb_dwarf::consts::*;

/// ldb-cxx's fixture types, plus `struct P { int a; char b; }` and
/// containers of it, of pointers to it and of vectors.
fn types() -> Built {
    let mut dies = basics();
    dies.extend(vector("vi", "int", "pint"));
    dies.extend(vecbool("vb"));
    dies.extend(string("str", "char", "pchar", 1));
    dies.extend(vec![ptr("pwchar", Some("wchar"))]);
    dies.extend(string("wstr", "wchar", "pwchar", 4));
    dies.extend(strview("sv", "char", "pchar"));
    dies.extend(stdarray("ar3", "int", 4, 3));
    dies.extend(stdarray("ar0", "int", 4, 0));
    dies.extend(span("spd", "int", "pint", u64::MAX));
    dies.extend(span("sp2", "int", "pint", 2));
    dies.extend(list("li", "int", 16));
    dies.extend(deque("dq", "int", "pint", "ppint"));
    dies.extend(pair("pii", "int", "int", 4, 8));
    dies.extend(tree(
        "map",
        "map<int, int, std::less<int>, std::allocator<std::pair<int const, int> > >",
        "int",
        "pii",
    ));
    dies.extend(tree(
        "set",
        "set<int, std::less<int>, std::allocator<int> >",
        "int",
        "int",
    ));
    dies.extend(unique("up", "pt", "ppt"));
    dies.extend(unique("upi", "int", "pint"));
    dies.extend(shared("shp", "shared_ptr<P>", "pt", "ppt"));
    dies.extend(shared("wp", "weak_ptr<P>", "pt", "ppt"));
    dies.extend(optional("opt", "pt", 12, 8));
    dies.extend(optional("opti", "int", 8, 4));
    dies.extend(atomic("at", "int", 4));
    dies.push(
        strukt("pt", "P", 8)
            .k(member("a", "int", 0))
            .k(member("b", "char", 4)),
    );
    dies.push(ptr("ppt", Some("pt")));
    dies.push(ptr("pppt", Some("ppt")));
    dies.extend(vector("vp", "pt", "ppt"));
    dies.extend(vector("vpp", "ppt", "pppt"));
    dies.push(ptr("pvi", Some("vi")));
    dies.extend(vector("vv", "vi", "pvi"));
    dies.push(d(DW_TAG_reference_type).l("rvi").size(8).ty("vi"));
    // A structure that is no container, with a vector member.
    dies.push(
        strukt("holder", "Holder", 32)
            .k(member("n", "int", 0))
            .k(member("v", "vi", 8)),
    );
    build(&[cu(dies)])
}

// Object addresses (the heap is at `HEAP`).
const V: u64 = 0x10000;
const VP: u64 = 0x10100;
const VPP: u64 = 0x10200;
const VV: u64 = 0x10300;
const VB: u64 = 0x10400;
const S: u64 = 0x10500;
const SS: u64 = 0x10600;
const WS: u64 = 0x10700;
const SV: u64 = 0x10800;
const A: u64 = 0x10900;
const A0: u64 = 0x10a00;
const SD: u64 = 0x10b00;
const S2: u64 = 0x10c00;
const DQ: u64 = 0x10d00;
const UP: u64 = 0x10e00;
const UPN: u64 = 0x10e20;
const UPI: u64 = 0x10e40;
const SP: u64 = 0x10f00;
const SPN: u64 = 0x10f20;
const WK: u64 = 0x10f40;
const O: u64 = 0x11000;
const ON: u64 = 0x11020;
const R: u64 = 0x11100;
const H: u64 = 0x11200;
const CV: u64 = 0x11300;
const CD: u64 = 0x11400;
const UV: u64 = 0x11500;
const CSP: u64 = 0x11600;

fn w64(v: &[u64]) -> Vec<u8> {
    words(v)
}

/// A vector of `P`s on the heap.
fn ps(h: &mut Heap, v: &[(u32, u8)]) -> Vec<u8> {
    let a = h.alloc(8 * v.len() as u64);
    for (i, (x, c)) in v.iter().enumerate() {
        h.w32(a + 8 * i as u64, *x);
        h.bytes(a + 8 * i as u64 + 4, &[*c]);
    }
    let e = a + 8 * v.len() as u64;
    w64(&[a, e, e])
}

/// A string object at `at` holding `s` (in the object if it fits).
fn string_at(h: &mut Heap, at: u64, s: &[u8], csize: u64) -> Vec<u8> {
    let mut o = vec![0u8; 32];
    let n = s.len() as u64 / csize;
    let p = if n < 16 / csize {
        o[16..16 + s.len()].copy_from_slice(s);
        at + 16
    } else {
        let a = h.alloc(s.len() as u64 + csize);
        h.bytes(a, s);
        o[16..24].copy_from_slice(&n.to_le_bytes());
        a
    };
    o[0..8].copy_from_slice(&p.to_le_bytes());
    o[8..16].copy_from_slice(&n.to_le_bytes());
    o
}

fn world() -> World {
    let mut w = World::new(types());
    w.lang = LANG_CXX;
    let mut h = Heap::new();
    let mut m = Mem::default();
    // vector<int> {10, 20, 30, 40, 50}, capacity 8.
    m.add(V, &vec_of(&mut h, &[10, 20, 30, 40, 50], 8));
    w.var("v", "vi", At::Mem(V));
    // vector<P>, vector<P *>, vector<vector<int>>.
    m.add(VP, &ps(&mut h, &[(1, b'x'), (2, b'y'), (3, b'z')]));
    w.var("vp", "vp", At::Mem(VP));
    let pv = h.alloc(16);
    let p0 = u64::from_le_bytes(m.read(VP, 8).try_into().unwrap());
    h.w64(pv, p0 + 8);
    h.w64(pv + 8, 0);
    m.add(VPP, &w64(&[pv, pv + 16, pv + 16]));
    w.var("vpp", "vpp", At::Mem(VPP));
    let inner0 = vec_of(&mut h, &[7], 1);
    let inner2 = vec_of(&mut h, &[8, 9], 2);
    let vva = h.alloc(72);
    h.bytes(vva, &inner0);
    h.bytes(vva + 24, &w64(&[0, 0, 0]));
    h.bytes(vva + 48, &inner2);
    m.add(VV, &w64(&[vva, vva + 72, vva + 72]));
    w.var("vv", "vv", At::Mem(VV));
    // vector<bool> of 10 bits: 1011 0000 11.
    let bits = h.alloc(8);
    h.w64(bits, 0b11_0000_1101);
    m.add(VB, &w64(&[bits, 0, bits, 10, bits + 8]));
    w.var("vb", "vb", At::Mem(VB));
    // Strings.
    let s = string_at(&mut h, S, b"a string longer than fifteen", 1);
    m.add(S, &s);
    w.var("s", "str", At::Mem(S));
    m.add(SS, &string_at(&mut h, SS, b"hi!", 1));
    w.var("ss", "str", At::Mem(SS));
    let wide: Vec<u8> = "wide"
        .chars()
        .flat_map(|c| (c as u32).to_le_bytes())
        .collect();
    m.add(WS, &string_at(&mut h, WS, &wide, 4));
    w.var("ws", "wstr", At::Mem(WS));
    let txt = h.alloc(16);
    h.bytes(txt, b"view text");
    m.add(SV, &w64(&[9, txt]));
    w.var("sv", "sv", At::Mem(SV));
    // std::array<int, 3>, std::array<int, 0>.
    m.add(A, &le(&[5, 6, 7], 4));
    w.var("a", "ar3", At::Mem(A));
    m.add(A0, &[0]);
    w.var("a0", "ar0", At::Mem(A0));
    w.var("ad", "ar3", At::Bytes(le(&[15, 16, 17], 4)));
    // Spans over v's storage: dynamic (length 3) and static (2).
    let vs = u64::from_le_bytes(m.read(V, 8).try_into().unwrap());
    m.add(SD, &w64(&[vs + 4, 3]));
    w.var("sd", "spd", At::Mem(SD));
    m.add(S2, &w64(&[vs + 8]));
    w.var("s2", "sp2", At::Mem(S2));
    // A deque of 300 ints 0..300 from offset 100 of its first buffer.
    m.add(DQ, &deque_obj(&mut h, 300, 100));
    w.var("d", "dq", At::Mem(DQ));
    // Smart pointers to P {8, 'u'}, null ones, unique_ptr<int[]>.
    let obj = h.alloc(8);
    h.w32(obj, 8);
    h.bytes(obj + 4, b"u");
    m.add(UP, &w64(&[obj]));
    w.var("up", "up", At::Mem(UP));
    m.add(UPN, &w64(&[0]));
    w.var("upn", "up", At::Mem(UPN));
    m.add(UPI, &w64(&[vs]));
    w.var("upi", "upi", At::Mem(UPI));
    let cb = h.alloc(16);
    h.w32(cb + 8, 1);
    h.w32(cb + 12, 2);
    m.add(SP, &w64(&[obj, cb]));
    w.var("sp", "shp", At::Mem(SP));
    m.add(SPN, &w64(&[0, 0]));
    w.var("spn", "shp", At::Mem(SPN));
    m.add(WK, &w64(&[obj, cb]));
    w.var("wk", "wp", At::Mem(WK));
    // optional<P> engaged and not; optional<int> held in a register.
    let mut o = vec![0u8; 12];
    o[0..4].copy_from_slice(&11u32.to_le_bytes());
    o[4] = b'o';
    o[8] = 1;
    m.add(O, &o);
    w.var("o", "opt", At::Mem(O));
    m.add(ON, &[0u8; 12]);
    w.var("on", "opt", At::Mem(ON));
    w.var("oi", "opti", At::Bytes(vec![42, 0, 0, 0, 1, 0, 0, 0]));
    w.var("oin", "opti", At::Bytes(vec![42, 0, 0, 0, 0, 0, 0, 0]));
    // A reference to v; a structure holding a vector.
    m.add(R, &w64(&[V]));
    w.var("r", "rvi", At::Mem(R));
    let mut hold = 4u32.to_le_bytes().to_vec();
    hold.extend([0; 4]);
    hold.extend(vec_of(&mut h, &[100, 200], 2));
    m.add(H, &hold);
    w.var("h", "holder", At::Mem(H));
    // A corrupt vector (finish before start), a deque whose buffer
    // pointer is null, an unreadable vector, a shared_ptr whose control
    // block counts are impossible.
    m.add(CV, &w64(&[vs + 8, vs, vs + 16]));
    w.var("cv", "vi", At::Mem(CV));
    let cd = deque_obj(&mut h, 10, 0);
    let map = u64::from_le_bytes(cd[0..8].try_into().unwrap());
    h.w64(map + 8, 0);
    m.add(CD, &cd);
    w.var("cd", "dq", At::Mem(CD));
    m.add(UV, &w64(&[0x7000_0000, 0x7000_0010, 0x7000_0020]));
    w.var("uv", "vi", At::Mem(UV));
    let bad = h.alloc(16);
    h.w32(bad + 8, 0xffff_fff0);
    h.w32(bad + 12, 1);
    m.add(CSP, &w64(&[obj, bad]));
    w.var("csp", "shp", At::Mem(CSP));
    w.var("gone", "vi", At::Mem(0x50000));
    w.var("m", "map", At::Mem(0x30000));
    w.var("st", "set", At::Mem(0x30000));
    w.var("l", "li", At::Mem(0x30000));
    w.var("at", "at", At::Mem(0x30000));
    w.var("i", "int", At::Bytes(vec![2, 0, 0, 0]));
    // v's fields held in registers (pieces): the elements are in memory.
    let vbytes = m.read(V, 24);
    w.var("vr", "vi", At::Bytes(vbytes));
    m.add(HEAP, &h.img);
    w.mem = m;
    w
}

fn check(w: &World, cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (e, want) in cases {
        let got = w.p(e);
        if got != *want {
            bad.push(format!("{e}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn vectors() {
    let w = world();
    check(
        &w,
        &[
            ("v[0]", "10"),
            ("v[4]", "50"),
            ("v[i]", "30"),
            ("v[1] + v[2]", "50"),
            ("v[v[0] / 10]", "20"),
            ("*&v[3]", "40"),
            ("sizeof v[0]", "4"),
            ("v[1]@3", "{20, 30, 40}"),
            ("v[0]@5", "{10, 20, 30, 40, 50}"),
            ("v[4]@1", "{50}"),
            ("r[1]", "20"),
            ("(&v)[0][2]", "30"),
            ("h.v[1]", "200"),
            ("vp[1].a", "2"),
            ("vp[2].b", "122 'z'"),
            ("vp[1]", "{a = 2, b = 121 'y'}"),
            ("(&vp[0])->b", "120 'x'"),
            ("vp[0]@2", "{{a = 1, b = 120 'x'}, {a = 2, b = 121 'y'}}"),
            ("vpp[0]->a", "2"),
            ("*vpp[0]", "{a = 2, b = 121 'y'}"),
            ("vpp[1]", "(P *) 0x0"),
            ("vv[2][1]", "9"),
            ("vv[0][0] + vv[2][0]", "15"),
            ("vv[0]", "std::vector of length 1, capacity 1 = {7}"),
            ("vv[1]", "std::vector of length 0, capacity 0"),
        ],
    );
    assert!(w.p("&v[2]").starts_with("(int *) 0x2"), "{}", w.p("&v[2]"));
    assert!(w.p("&vp[1]").starts_with("(P *) 0x2"), "{}", w.p("&vp[1]"));
    assert_eq!(w.p("&v[1] - &v[0]"), "1");
}

#[test]
fn bounds() {
    let w = world();
    check(
        &w,
        &[
            (
                "v[5]",
                "error: index 5 out of range: std::vector of length 5",
            ),
            (
                "v[-1]",
                "error: index -1 out of range: std::vector of length 5",
            ),
            (
                "v[i + 10]",
                "error: index 12 out of range: std::vector of length 5",
            ),
            (
                "v[2]@4",
                "error: index 5 out of range: std::vector of length 5",
            ),
            (
                "vv[1][0]",
                "error: index 0 out of range: std::vector of length 0",
            ),
            (
                "vb[10]",
                "error: index 10 out of range: std::vector<bool> of length 10",
            ),
            (
                "s[28]",
                "error: index 28 out of range: std::string of length 28",
            ),
            (
                "sv[9]",
                "error: index 9 out of range: std::string_view of length 9",
            ),
            (
                "a[3]",
                "error: index 3 out of range: std::array of length 3",
            ),
            (
                "a0[0]",
                "error: index 0 out of range: std::array of length 0",
            ),
            (
                "sd[3]",
                "error: index 3 out of range: std::span of length 3",
            ),
            (
                "s2[2]",
                "error: index 2 out of range: std::span of length 2",
            ),
            (
                "d[300]",
                "error: index 300 out of range: std::deque of length 300",
            ),
            (
                "d[-2]",
                "error: index -2 out of range: std::deque of length 300",
            ),
        ],
    );
    // An unsigned index is never negative.
    assert_eq!(
        w.p("v[(unsigned long)-1]"),
        "error: index 18446744073709551615 out of range: std::vector of length 5"
    );
    assert_eq!(w.kind("v[1.5]"), Some(Kind::NotInteger));
    assert_eq!(w.kind("v[vp]"), Some(Kind::NotInteger));
}

#[test]
fn other_kinds() {
    let w = world();
    check(
        &w,
        &[
            ("vb[0]", "true"),
            ("vb[1]", "false"),
            ("vb[2]", "true"),
            ("vb[3]", "true"),
            ("vb[4]", "false"),
            ("vb[9]", "true"),
            ("vb[2] == vb[3]", "true"),
            ("vb[0] + vb[2]", "2"),
            ("s[0]", "97 'a'"),
            ("s[2]", "115 's'"),
            ("s[2]@3", "\"str\""),
            ("ss[1]", "105 'i'"),
            ("ws[1]", "105 L'i'"),
            ("sv[5]", "116 't'"),
            ("a[0] + a[2]", "12"),
            ("a[1]@2", "{6, 7}"),
            ("ad[1]", "16"),
            ("vr[3]", "40"),
            ("vr[1]@2", "{20, 30}"),
            ("sd[0]", "20"),
            ("sd[2]", "40"),
            ("sd[0]@3", "{20, 30, 40}"),
            ("s2[1]", "40"),
            ("d[0]", "0"),
            ("d[27]", "27"),
            ("d[28]", "28"),
            ("d[155]", "155"),
            ("d[299]", "299"),
            ("d[d[7]]", "7"),
        ],
    );
    assert!(
        w.p("&s[2]").ends_with(" \"string longer than fifteen\""),
        "{}",
        w.p("&s[2]")
    );
    // An element of a value not in memory has no address.
    assert_eq!(w.kind("&ad[1]"), Some(Kind::NotInMemory));
    // The deque's elements are 4 apart within a buffer.
    assert_eq!(w.p("&d[11] - &d[10]"), "1");
    // Bits have no address; deque elements are not contiguous.
    assert_eq!(w.kind("&vb[1]"), Some(Kind::BitfieldAddr));
    assert_eq!(w.kind("vb[1]@2"), Some(Kind::NotLvalue));
    assert_eq!(
        w.p("d[1]@2"),
        "error: x@n needs contiguous elements, and those of a std::deque are not: print the elements one by one"
    );
    assert_eq!(
        w.p("d[1].x"),
        "error: not a structure or union (for a pointer, use ->)"
    );
}

#[test]
fn pointers_and_optionals() {
    let w = world();
    check(
        &w,
        &[
            ("*up", "{a = 8, b = 117 'u'}"),
            ("up->a", "8"),
            ("up->b", "117 'u'"),
            ("(*up).a + 1", "9"),
            ("up[0].a", "8"),
            ("upi[1]", "20"),
            ("upi[2]@2", "{30, 40}"),
            ("*sp", "{a = 8, b = 117 'u'}"),
            ("sp->b == 'u'", "true"),
            ("*o", "{a = 11, b = 111 'o'}"),
            ("o->a", "11"),
            ("(*o).b", "111 'o'"),
            ("*oi", "42"),
            ("*oi + 1", "43"),
            ("*upn", "error: the std::unique_ptr is null: nothing to dereference"),
            ("upn->a", "error: the std::unique_ptr is null: nothing to dereference"),
            ("*spn", "error: the std::shared_ptr is null: nothing to dereference"),
            ("*on", "error: the std::optional has no value (disengaged)"),
            ("on->a", "error: the std::optional has no value (disengaged)"),
            ("*oin", "error: the std::optional has no value (disengaged)"),
            (
                "*wk",
                "error: a std::weak_ptr cannot be dereferenced (C++ needs lock()): print it to see its pointer and counts",
            ),
        ],
    );
    assert!(w.p("&*up").starts_with("(P *) 0x2"), "{}", w.p("&*up"));
    assert_eq!(w.p("&up->a == &sp->a"), "true");
    assert_eq!(w.kind("&*oi"), Some(Kind::NotInMemory));
    assert_eq!(w.kind("up->nosuch"), Some(Kind::NoMember));
    assert_eq!(w.kind("upi->a"), Some(Kind::NotStruct));
}

#[test]
fn corruption_and_unreadable_fields() {
    let w = world();
    check(
        &w,
        &[
            (
                "cv[0]",
                "error: std::vector <corrupt:order>: its fields are inconsistent, so no element is read",
            ),
            (
                "cd[3]",
                "error: std::deque <corrupt:link@0x0>: its fields are inconsistent, so no element is read",
            ),
            (
                "*csp",
                "error: std::shared_ptr <corrupt:refcount>: its fields are inconsistent, so no element is read",
            ),
            ("uv[0]", "error: Cannot access memory at address 0x70000000"),
            ("gone[0]", "error: Cannot access memory at address 0x50000"),
        ],
    );
    // Corruption is found whatever the index; a valid index is not
    // needed to see it.
    assert_eq!(w.kind("cv[100]"), Some(Kind::Corrupt));
}

#[test]
fn out_of_scope_operations() {
    let w = world();
    check(
        &w,
        &[
            (
                "m[1]",
                "error: std::map: lookup by key is not supported in expressions (print the map to list its entries)",
            ),
            (
                "st[0]",
                "error: std::set cannot be indexed: [] works on std::vector, std::array, std::span, std::deque, strings and smart pointers (print it to list its elements)",
            ),
            (
                "l[0]",
                "error: std::list cannot be indexed: [] works on std::vector, std::array, std::span, std::deque, strings and smart pointers (print it to list its elements)",
            ),
            (
                "*v",
                "error: std::vector cannot be dereferenced: * and -> work on std::unique_ptr, std::shared_ptr and std::optional",
            ),
            (
                "at[0]",
                "error: std::atomic cannot be indexed: [] works on std::vector, std::array, std::span, std::deque, strings and smart pointers (print it to list its elements)",
            ),
            ("h[0]", "error: not a pointer or array"),
            ("*h", "error: not a pointer or array"),
            ("h->n", "error: not a pointer or array"),
        ],
    );
    let e = w.compile("v.size()").unwrap_err();
    assert_eq!(e.kind, Kind::MethodCall);
    assert_eq!((e.start, e.end), (0, 7));
    let e = w.compile("vp[0].a + up->get()").unwrap_err();
    assert_eq!(e.kind, Kind::MethodCall);
    assert_eq!((e.start, e.end), (10, 18));
    assert_eq!(w.kind("f(1)"), Some(Kind::Call));
}

/// The requests of one evaluation: reads of at most 8 bytes for the
/// container's fields, then the element.
#[test]
fn requests() {
    let w = world();
    let (e, _) = w.compile("v[3]").unwrap();
    let mut st = eval::start(&e);
    let mut reply = Reply::None;
    let mut reqs = Vec::new();
    let v = loop {
        match eval::step(&e, &mut st, reply).unwrap() {
            eval::Outcome::Done(v) => break v,
            eval::Outcome::Continue => reply = Reply::None,
            eval::Outcome::Need(r) => {
                reqs.push(r);
                reply = match r {
                    Request::Ident { .. } => w.ident_reply("v"),
                    Request::Memory { addr, size } => w.mem.cexpr_reply(addr, size),
                    _ => panic!("{r:?}"),
                };
            }
        }
        assert!(reqs.len() < 20);
    };
    assert_eq!(v.as_u64(), 40);
    let mem: Vec<(u64, u8)> = reqs
        .iter()
        .filter_map(|r| match r {
            Request::Memory { addr, size } => Some((*addr, *size)),
            _ => None,
        })
        .collect();
    assert_eq!(&mem[..3], &[(V, 8), (V + 8, 8), (V + 16, 8)]);
    assert_eq!(mem.len(), 4, "{mem:?}");
    // Compiled once, evaluated again after the vector changed.
    let mut w2 = world();
    let mut h = Heap::new();
    let nv = vec_of(&mut h, &[1, 2, 3], 3);
    w2.mem.regions.insert(0, (V, nv));
    w2.mem.regions.insert(0, (HEAP, h.img));
    assert_eq!(w2.eval(&e).unwrap_err().kind, Kind::IndexRange);
    let (e1, _) = w.compile("v[1]").unwrap();
    assert_eq!(w2.eval(&e1).unwrap().as_u64(), 2);
}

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
}

const FUZZ_EXPRS: &[&str] = &[
    "v[1]",
    "v[i]",
    "v[1]@3",
    "&v[2]",
    "vp[1].a",
    "vpp[0]->a",
    "vv[2][1]",
    "vb[3]",
    "s[2]",
    "ss[1]",
    "ws[1]",
    "sv[3]",
    "a[1]",
    "ad[2]",
    "a0[0]",
    "sd[1]",
    "s2[1]",
    "d[150]",
    "d[i]",
    "&d[3]",
    "*up",
    "up->a",
    "upi[2]",
    "*sp",
    "sp->b",
    "*o",
    "o->a",
    "*oi",
    "r[2]",
    "h.v[1]",
    "vr[1]",
    "cv[0]",
    "cd[3]",
    "*csp",
    "gone[0]",
];

/// Random memory under the containers (fields overwritten with random
/// words, small numbers and addresses near the objects), and hostile
/// replies to the reads: every evaluation ends, in a value or an error,
/// within a bounded number of steps.
#[test]
fn random_memory_and_hostile_replies() {
    let base = world();
    let compiled: Vec<_> = FUZZ_EXPRS
        .iter()
        .map(|t| base.compile(t).unwrap_or_else(|e| panic!("{t}: {e:?}")).0)
        .collect();
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..400 {
        let mut w = world();
        for (_, bytes) in w.mem.regions.iter_mut() {
            let words = bytes.len() / 8;
            for _ in 0..1 + r.below(4) {
                if words == 0 {
                    break;
                }
                let k = r.below(words as u64) as usize * 8;
                let v = match r.below(4) {
                    0 => r.next(),
                    1 => r.below(64),
                    2 => HEAP + r.below(0x2000),
                    _ => V + r.below(0x1800),
                };
                bytes[k..k + 8].copy_from_slice(&v.to_le_bytes());
            }
        }
        for (t, e) in FUZZ_EXPRS.iter().zip(&compiled) {
            if let Ok(v) = w.eval(e) {
                let _ = w.show(e, &v);
            }
            // The same with hostile replies to memory reads.
            let mut st = eval::start(e);
            let mut reply = Reply::None;
            let mut steps = 0;
            loop {
                steps += 1;
                assert!(steps < 5000, "round {round}: {t} did not end");
                match eval::step(e, &mut st, reply) {
                    Ok(eval::Outcome::Done(_)) | Err(_) => break,
                    Ok(eval::Outcome::Continue) => reply = Reply::None,
                    Ok(eval::Outcome::Need(Request::Ident { id })) => {
                        let n = String::from_utf8_lossy(e.ident(id as usize)).into_owned();
                        reply = w.ident_reply(&n);
                    }
                    Ok(eval::Outcome::Need(Request::Memory { addr, size })) => {
                        reply = match r.below(5) {
                            0 => Reply::Unavailable,
                            1 => Reply::Register(r.next()),
                            2 => {
                                let mut data = [0u8; MAX_READ];
                                for b in data.iter_mut() {
                                    *b = r.next() as u8;
                                }
                                Reply::Memory {
                                    data,
                                    len: r.below(MAX_READ as u64 + 2) as u8,
                                }
                            }
                            _ => w.mem.cexpr_reply(addr, size),
                        }
                    }
                    Ok(eval::Outcome::Need(_)) => reply = Reply::Unavailable,
                }
            }
        }
    }
}
