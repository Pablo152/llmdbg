//! Hand-built type and memory fixtures: every recognised kind rendered
//! through ldb-fmt (empty, ordinary and large values), the elision handles
//! of containers resuming at the right element, and every corruption guard
//! (each must give a `<corrupt:..>` marker, never a hang or a panic).
//!
//! The types are built by `common::stdlib` with libstdc++'s layout; objects
//! live at `OBJ`, heap data from `HEAP`.

#![allow(non_upper_case_globals, clippy::identity_op)]

mod common;

use common::stdlib::*;
use common::*;
use ldb_fmt::consts::*;
use ldb_fmt::{handle, Config, Loc, Root, TypeRef};

fn cfg() -> Config {
    let mut c = Config::DEFAULT;
    c.c_tags = false;
    c.pointer_types = PT_NEVER;
    c
}


fn show(b: &Built, ty: &str, obj: &[u8], heap: &Heap) -> String {
    render(b, ty, OBJ, &mem(obj, heap), cfg())
}

fn show_cfg(b: &Built, ty: &str, obj: &[u8], heap: &Heap, c: Config) -> String {
    render(b, ty, OBJ, &mem(obj, heap), c)
}

/// The handle after the first `#` of `text` (up to a `}`, `,` or the end).
fn first_handle(text: &str) -> String {
    let i = text.find('#').expect("a handle");
    text[i + 1..]
        .chars()
        .take_while(|c| *c != '}' && *c != ',' && *c != ' ')
        .collect()
}

/// Renders a handle (from unit 0's context).
fn resume(b: &Built, h: &str, obj: &[u8], heap: &Heap, c: Config) -> String {
    let root = handle::parse(h.as_bytes()).expect("handle parses");
    render_with(b, 0, root, c, 100_000, &[], &mem(obj, heap))
        .unwrap()
        .text
}

// ---------------------------------------------------------------------------
// vector

#[test]
fn vectors() {
    let b = fixtures();
    let mut h = Heap::new();
    let o = vec_of(&mut h, &[1, 2, 3], 4);
    assert_eq!(show(&b, "vi", &o, &h), "std::vector of length 3, capacity 4 = {1, 2, 3}");
    assert_eq!(show(&b, "vi", &words(&[0, 0, 0]), &h), "std::vector of length 0, capacity 0");
    // Large: the limit elides with a handle that resumes at element 100.
    let mut h = Heap::new();
    let big: Vec<u32> = (0..1000).collect();
    let o = vec_of(&mut h, &big, 1024);
    let t = show(&b, "vi", &o, &h);
    assert!(t.starts_with("std::vector of length 1000, capacity 1024 = {0, 1, 2,"), "{t}");
    assert!(t.contains(", 99, ...+900#"), "{t}");
    let hd = first_handle(&t);
    assert!(hd.ends_with("@0x10000/100"), "{hd}");
    let r = resume(&b, &hd, &o, &h, cfg());
    assert!(r.starts_with("std::vector of length 1000, capacity 1024 = {..., 100, 101,"), "{r}");
    // Equal elements are shown once, as for arrays.
    let mut h = Heap::new();
    let o = vec_of(&mut h, &[7; 30], 30);
    assert_eq!(
        show(&b, "vi", &o, &h),
        "std::vector of length 30, capacity 30 = {7 <repeats 30 times>}"
    );
    // A vector of lists, the inner list cut: the handle resumes inside it.
    let mut h = Heap::new();
    let l1 = list_obj(&mut h, &[1, 2, 3, 4, 5]);
    let l2 = list_obj(&mut h, &[6]);
    let a = h.alloc(48);
    h.bytes(a, &l1);
    h.bytes(a + 24, &l2);
    let o = words(&[a, a + 48, a + 48]);
    // Lists hold their own address: relink the copies placed at `a`.
    relink(&mut h, a, &l1);
    relink(&mut h, a + 24, &l2);
    let mut c = cfg();
    c.max_elements = 2;
    let t = show_cfg(&b, "vli", &o, &h, c);
    assert!(
        t.starts_with("std::vector of length 2, capacity 2 = {std::list with 5 elements = {1, 2, ...+3#"),
        "{t}"
    );
    let hd = first_handle(&t);
    let r = resume(&b, &hd, &o, &h, cfg());
    assert_eq!(r, "std::list with 5 elements = {..., 3, 4, 5}");
}

#[test]
fn vector_corruption() {
    let b = fixtures();
    let h = Heap::new();
    let a = HEAP;
    let cases: [(&[u64], &str); 5] = [
        (&[a + 16, a, a + 32], "<corrupt:order>"),
        (&[a, a + 32, a + 16], "<corrupt:order>"),
        (&[a, a + 6, a + 16], "<corrupt:align>"),
        (&[0, a, a + 16], "<corrupt:null>"),
        (&[a, a + (1 << 50), a + (1 << 50)], "<corrupt:length>"),
    ];
    for (w, mark) in cases {
        let t = show(&b, "vi", &words(w), &h);
        assert!(t.starts_with(&format!("std::vector {mark} = {{")), "{t}");
        assert!(t.contains("_M_start = 0x"), "the raw members follow: {t}");
    }
    // Unreadable object.
    let t = render(&b, "vi", 0x900000, &Mem::default(), cfg());
    assert_eq!(t, "<unreadable@0x900000>");
}

#[test]
fn vector_bool() {
    let b = fixtures();
    let mut h = Heap::new();
    let w = h.alloc(16);
    h.w64(w, 0b1_0000_1101);
    let o = words(&[w, 0, w, 9, w + 8]);
    assert_eq!(
        show(&b, "vb", &o, &h),
        "std::vector<bool> of length 9, capacity 64 = {true, false, true, true, false, false, false, false, true}"
    );
    assert_eq!(show(&b, "vb", &words(&[0, 0, 0, 0, 0]), &h), "std::vector<bool> of length 0, capacity 0");
    // 200 bits, limit 100, resume at 100.
    let mut h = Heap::new();
    let w = h.alloc(32);
    for k in 0..4 {
        h.w64(w + 8 * k, 0x5555_5555_5555_5555);
    }
    let o = words(&[w, 0, w + 24, 8, w + 32]);
    let t = show(&b, "vb", &o, &h);
    assert!(t.starts_with("std::vector<bool> of length 200, capacity 256 = {true, false, true,"), "{t}");
    assert!(t.contains("...+100#"), "{t}");
    let r = resume(&b, &first_handle(&t), &o, &h, cfg());
    assert!(r.starts_with("std::vector<bool> of length 200, capacity 256 = {..., true, false,"), "{r}");
    // Corrupt: offset past a word, finish before start.
    let t = show(&b, "vb", &words(&[w, 0, w, 70, w + 8]), &h);
    assert!(t.starts_with("std::vector<bool> <corrupt:align> = {"), "{t}");
    let t = show(&b, "vb", &words(&[w + 8, 0, w, 1, w + 8]), &h);
    assert!(t.starts_with("std::vector<bool> <corrupt:order> = {"), "{t}");
}

// ---------------------------------------------------------------------------
// strings

#[test]
fn strings() {
    let b = fixtures();
    let mut h = Heap::new();
    assert_eq!(show(&b, "str", &str_obj(&mut h, b"hi"), &h), "\"hi\"");
    assert_eq!(show(&b, "str", &str_obj(&mut h, b""), &h), "\"\"");
    assert_eq!(show(&b, "str", &str_obj(&mut h, b"a\0b"), &h), "\"a\\000b\"");
    let long = b"a much longer string that goes to the heap";
    assert_eq!(
        show(&b, "str", &str_obj(&mut h, long), &h),
        "\"a much longer string that goes to the heap\""
    );
    // Cut at max_string: the handle resumes at the next character.
    let mut c = cfg();
    c.max_string = 10;
    let o = str_obj(&mut h, long);
    let t = show_cfg(&b, "str", &o, &h, c);
    assert!(t.starts_with("\"a much lon\"...+32#"), "{t}");
    let r = resume(&b, &first_handle(&t), &o, &h, cfg());
    assert_eq!(r, "...\"ger string that goes to the heap\"");
    // Wide.
    let mut o = vec![0u8; 32];
    o[0..8].copy_from_slice(&(OBJ + 16).to_le_bytes());
    o[8..16].copy_from_slice(&2u64.to_le_bytes());
    o[16..24].copy_from_slice(&le(&[b'o' as u64, b'k' as u64], 4));
    assert_eq!(show(&b, "wstr", &o, &h), "L\"ok\"");
    // Corrupt: an in-object string longer than its buffer, a heap string
    // longer than its capacity, a null pointer, an absurd length.
    let mut o = str_obj(&mut h, b"hi");
    o[8..16].copy_from_slice(&20u64.to_le_bytes());
    let t = show(&b, "str", &o, &h);
    assert!(t.starts_with("std::basic_string <corrupt:capacity> = {_M_dataplus = "), "{t}");
    let mut o = str_obj(&mut h, long);
    o[16..24].copy_from_slice(&16u64.to_le_bytes());
    assert!(show(&b, "str", &o, &h).starts_with("std::basic_string <corrupt:capacity> = "));
    let o = words(&[0, 3, 0, 0]);
    assert!(show(&b, "str", &o, &h).starts_with("std::basic_string <corrupt:null> = "));
    let o = words(&[HEAP, 1 << 50, 1 << 50, 0]);
    assert!(show(&b, "str", &o, &h).starts_with("std::basic_string <corrupt:length> = "));
    // Characters in unreadable memory.
    let o = words(&[0x700000, 4, 4, 0]);
    assert_eq!(show(&b, "str", &o, &h), "<unreadable@0x700000>");
}

#[test]
fn string_views() {
    let b = fixtures();
    let mut h = Heap::new();
    let a = h.alloc(8);
    h.bytes(a, b"view");
    assert_eq!(show(&b, "sv", &words(&[4, a]), &h), "\"view\"");
    assert_eq!(show(&b, "sv", &words(&[0, 0]), &h), "\"\"");
    assert!(show(&b, "sv", &words(&[3, 0]), &h).starts_with("std::basic_string_view <corrupt:null> = "));
    // In direct bytes (a register pair): the characters are in memory.
    let root = Root::new(TypeRef::Unit(b.rel(0, "sv")), Loc::direct());
    let t = render_with(&b, 0, root, cfg(), 1000, &words(&[4, a]), &mem(&[], &h))
        .unwrap()
        .text;
    assert_eq!(t, "\"view\"");
}

// ---------------------------------------------------------------------------
// array, span

#[test]
fn arrays_and_spans() {
    let b = fixtures();
    let h = Heap::new();
    assert_eq!(show(&b, "ar3", &le(&[7, 8, 9], 4), &h), "std::array of length 3 = {7, 8, 9}");
    assert_eq!(show(&b, "ar0", &[0], &h), "std::array of length 0");
    let mut h = Heap::new();
    let a = h.alloc(16);
    for i in 0..4 {
        h.w32(a + 4 * i, 1 + i as u32);
    }
    assert_eq!(show(&b, "spd", &words(&[a, 4]), &h), "std::span of length 4 = {1, 2, 3, 4}");
    assert_eq!(show(&b, "sp2", &words(&[a]), &h), "std::span of length 2 = {1, 2}");
    assert_eq!(show(&b, "spd", &words(&[0, 0]), &h), "std::span of length 0");
    assert!(show(&b, "spd", &words(&[0, 5]), &h).starts_with("std::span <corrupt:null> = "));
}

// ---------------------------------------------------------------------------
// list, forward_list

#[test]
fn lists() {
    let b = fixtures();
    let mut h = Heap::new();
    let o = list_obj(&mut h, &[4, 5, 6]);
    assert_eq!(show(&b, "li", &o, &h), "std::list with 3 elements = {4, 5, 6}");
    let o = list_obj(&mut h, &[]);
    assert_eq!(show(&b, "li", &o, &h), "std::list with 0 elements");
    let o = list_obj(&mut h, &[1]);
    assert_eq!(show(&b, "li", &o, &h), "std::list with 1 element = {1}");
    // Large, cut, resumed (the view walks the first 100 nodes again).
    let mut h = Heap::new();
    let v: Vec<u32> = (0..300).collect();
    let o = list_obj(&mut h, &v);
    let t = show(&b, "li", &o, &h);
    assert!(t.contains(", 98, 99, ...+200#"), "{t}");
    let hd = first_handle(&t);
    assert!(hd.ends_with("@0x10000/100"), "{hd}");
    let mut all = cfg();
    all.max_elements = 1000;
    let r = resume(&b, &hd, &o, &h, all);
    assert!(r.starts_with("std::list with 300 elements = {..., 100, 101,"), "{r}");
    assert!(r.ends_with(", 299}"), "{r}");
    // Structured layout: one element per line.
    let mut c = cfg();
    c.structured = true;
    let o = list_obj(&mut h, &[1, 2]);
    assert_eq!(show_cfg(&b, "li", &o, &h, c), "std::list with 2 elements = {\n  1,\n  2\n}");
}

#[test]
fn list_corruption() {
    let b = fixtures();
    // A cycle that does not pass the head: 1 -> 2 -> 3 -> 2 ...
    let mut h = Heap::new();
    let o = list_obj(&mut h, &[1, 2, 3]);
    let n1 = u64::from_le_bytes(o[0..8].try_into().unwrap());
    let n2 = n1 + 32;
    let n3 = n2 + 32;
    h.w64(n3, n2);
    let mut o2 = o.clone();
    o2[16..24].copy_from_slice(&100u64.to_le_bytes());
    let t = show(&b, "li", &o2, &h);
    assert!(t.starts_with("std::list with 100 elements = {1, 2, 3, "), "{t}");
    assert!(t.contains("<corrupt:cycle@0x"), "{t}");
    // The size disagrees: fewer nodes than the size.
    let mut h = Heap::new();
    let mut o = list_obj(&mut h, &[1, 2, 3]);
    o[16..24].copy_from_slice(&5u64.to_le_bytes());
    assert_eq!(show(&b, "li", &o, &h), "std::list with 5 elements = {1, 2, 3, <corrupt:size>}");
    // More nodes than the size.
    o[16..24].copy_from_slice(&2u64.to_le_bytes());
    assert_eq!(show(&b, "li", &o, &h), "std::list with 2 elements = {1, 2, <corrupt:size>}");
    o[16..24].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(show(&b, "li", &o, &h), "std::list with 0 elements = {<corrupt:size>}");
    // A null, a misaligned, an unreadable link.
    o[16..24].copy_from_slice(&3u64.to_le_bytes());
    let n1 = u64::from_le_bytes(o[0..8].try_into().unwrap());
    for (bad, mark) in [
        (0u64, "<corrupt:link@0x0>"),
        (0x20003, "<corrupt:link@0x20003>"),
        (0x800000, "<corrupt:link@0x800000>"),
        (0xdead_0000_0000_0000, "<corrupt:link@0xdead000000000000>"),
    ] {
        let mut h2 = Heap {
            img: h.img.clone(),
            next: h.next,
        };
        h2.w64(n1, bad);
        assert_eq!(show(&b, "li", &o, &h2), format!("std::list with 3 elements = {{1, {mark}}}"));
    }
    // The head's own link is null: the fields are inconsistent.
    let o = words(&[0, OBJ, 2]);
    let t = show(&b, "li", &o, &h);
    assert!(t.starts_with("std::list <corrupt:link@0x0> = {"), "{t}");
}

#[test]
fn forward_lists() {
    let b = fixtures();
    let mut h = Heap::new();
    let n1 = h.alloc(16);
    let n2 = h.alloc(16);
    h.w64(n1, n2);
    h.w32(n1 + 8, 10);
    h.w64(n2, 0);
    h.w32(n2 + 8, 11);
    assert_eq!(show(&b, "fl", &words(&[n1]), &h), "std::forward_list = {10, 11}");
    assert_eq!(show(&b, "fl", &words(&[0]), &h), "empty std::forward_list");
    // With a limit there is no size: `...#H`, resumed at the next one.
    let mut c = cfg();
    c.max_elements = 1;
    let t = show_cfg(&b, "fl", &words(&[n1]), &h, c);
    assert!(t.starts_with("std::forward_list = {10, ...#"), "{t}");
    let r = resume(&b, &first_handle(&t), &words(&[n1]), &h, cfg());
    assert_eq!(r, "std::forward_list = {..., 11}");
    // A cycle back to the first node.
    h.w64(n2, n1);
    let t = show(&b, "fl", &words(&[n1]), &h);
    assert!(t.starts_with("std::forward_list = {10, 11, "), "{t}");
    assert!(t.ends_with(&format!("<corrupt:cycle@{n1:#x}>}}")), "{t}");
    h.w64(n2, 0x1234);
    assert_eq!(show(&b, "fl", &words(&[n1]), &h), "std::forward_list = {10, 11, <corrupt:link@0x1234>}");
}

// ---------------------------------------------------------------------------
// deque

#[test]
fn deques() {
    let b = fixtures();
    let mut h = Heap::new();
    let o = deque_obj(&mut h, 3, 64);
    assert_eq!(show(&b, "dq", &o, &h), "std::deque with 3 elements = {0, 1, 2}");
    let o = deque_obj(&mut h, 0, 64);
    assert_eq!(show(&b, "dq", &o, &h), "std::deque with 0 elements");
    assert_eq!(show(&b, "dq", &words(&[0; 10]), &h), "std::deque with 0 elements");
    // Over five buffers, cut and resumed across a buffer boundary.
    let mut h = Heap::new();
    let o = deque_obj(&mut h, 600, 100);
    let mut c = cfg();
    c.max_elements = 1000;
    let t = show_cfg(&b, "dq", &o, &h, c);
    let want: Vec<String> = (0..600).map(|i| i.to_string()).collect();
    assert_eq!(t, format!("std::deque with 600 elements = {{{}}}", want.join(", ")));
    let t = show(&b, "dq", &o, &h);
    assert!(t.contains(", 99, ...+500#"), "{t}");
    let r = resume(&b, &first_handle(&t), &o, &h, c);
    assert_eq!(
        r,
        format!("std::deque with 600 elements = {{..., {}}}", want[100..].join(", "))
    );
    // Corrupt: a null buffer pointer, the iterators out of order.
    let mut h2 = Heap {
        img: h.img.clone(),
        next: h.next,
    };
    let map = u64::from_le_bytes(o[0..8].try_into().unwrap());
    h2.w64(map + 16, 0);
    let t = show_cfg(&b, "dq", &o, &h2, c);
    assert!(t.contains(", 27, <corrupt:link@0x0>}"), "{t}");
    let mut o2 = o.clone();
    o2[40..48].copy_from_slice(&o[72..80]);
    o2[72..80].copy_from_slice(&o[40..48]);
    assert!(show(&b, "dq", &o2, &h).starts_with("std::deque <corrupt:order> = "));
}

// ---------------------------------------------------------------------------
// trees

#[test]
fn trees() {
    let b = fixtures();
    let mut h = Heap::new();
    let o = tree_obj(&mut h, &[1, 2, 3], true);
    assert_eq!(show(&b, "map", &o, &h), "std::map with 3 elements = {[1] = 10, [2] = 20, [3] = 30}");
    assert_eq!(show(&b, "mmap", &o, &h), "std::multimap with 3 elements = {[1] = 10, [2] = 20, [3] = 30}");
    let o = tree_obj(&mut h, &[5, 6], false);
    assert_eq!(show(&b, "set", &o, &h), "std::set with 2 elements = {5, 6}");
    assert_eq!(show(&b, "mset", &o, &h), "std::multiset with 2 elements = {5, 6}");
    let o = tree_obj(&mut h, &[], true);
    assert_eq!(show(&b, "map", &o, &h), "std::map with 0 elements");
    // Large: 1000 keys, cut at 100 and resumed at key 100.
    let mut h = Heap::new();
    let keys: Vec<u32> = (0..1000).collect();
    let o = tree_obj(&mut h, &keys, true);
    let t = show(&b, "map", &o, &h);
    assert!(t.contains("[99] = 990, ...+900#"), "{t}");
    let hd = first_handle(&t);
    assert!(hd.ends_with("@0x10000/200"), "two path positions per element: {hd}");
    let mut c = cfg();
    c.max_elements = 3;
    let r = resume(&b, &hd, &o, &h, c);
    assert_eq!(r, format!("std::map with 1000 elements = {{..., [100] = 1000, [101] = 1010, [102] = 1020, ...+897#{}}}", hd.replace("/200", "/206")));
}

#[test]
fn map_handles_inside_values() {
    let b = fixtures();
    let mut h = Heap::new();
    let hdr = OBJ + 8;
    // map<int, vector<int>> with one element whose vector has 5 ints.
    let n = h.alloc(64);
    let v = h.alloc(20);
    for i in 0..5 {
        h.w32(v + 4 * i, 100 + i as u32);
    }
    h.w64(n + 8, hdr);
    h.w32(n + 32, 7);
    h.bytes(n + 40, &words(&[v, v + 20, v + 20]));
    let mut o = vec![0u8; 48];
    o[8..40].copy_from_slice(&words(&[0, n, n, n]));
    o[40..48].copy_from_slice(&1u64.to_le_bytes());
    let mut c = cfg();
    c.max_elements = 2;
    let t = show_cfg(&b, "miv", &o, &h, c);
    assert!(
        t.starts_with("std::map with 1 element = {[7] = std::vector of length 5, capacity 5 = {100, 101, ...+3#"),
        "{t}"
    );
    // The handle is at the value (path position 1): the key is shown again
    // and the vector goes on at element 2.
    let hd = first_handle(&t);
    assert!(hd.ends_with("/1.2"), "{hd}");
    let r = resume(&b, &hd, &o, &h, cfg());
    assert_eq!(r, "std::map with 1 element = {[7] = std::vector of length 5, capacity 5 = {..., 102, 103, 104}}");
}

#[test]
fn tree_corruption() {
    let b = fixtures();
    let base = || {
        let mut h = Heap::new();
        let keys: Vec<u32> = (0..7).collect();
        let o = tree_obj(&mut h, &keys, false);
        (h, o)
    };
    let node = |o: &[u8], k: usize| -> u64 {
        // In-order node k of the 7-node tree (allocation order = key order).
        let left = u64::from_le_bytes(o[24..32].try_into().unwrap());
        left + 48 * k as u64
    };
    // The successor walk loops: the rightmost's right points at the root's
    // left subtree.
    let (mut h, o) = base();
    h.w64(node(&o, 6) + 24, node(&o, 4));
    let t = show(&b, "set", &o, &h);
    assert!(t.starts_with("std::set with 7 elements = {0, 1, 2, 3, 4, 5, 6, "), "{t}");
    assert!(t.contains("<corrupt:"), "{t}");
    // A left link to itself: the walk down is deeper than any red-black tree.
    let (mut h, o) = base();
    h.w64(node(&o, 4) + 16, node(&o, 4));
    let t = show(&b, "set", &o, &h);
    assert!(t.ends_with(&format!("<corrupt:depth>}}")) || t.contains("<corrupt:cycle"), "{t}");
    // A null parent on the way up.
    let (mut h, o) = base();
    h.w64(node(&o, 0) + 8, 0);
    assert_eq!(show(&b, "set", &o, &h), "std::set with 7 elements = {0, <corrupt:link@0x0>}");
    // The size disagrees.
    let (h, mut o) = base();
    o[40..48].copy_from_slice(&9u64.to_le_bytes());
    assert_eq!(show(&b, "set", &o, &h), "std::set with 9 elements = {0, 1, 2, 3, 4, 5, 6, <corrupt:size>}");
    o[40..48].copy_from_slice(&3u64.to_le_bytes());
    assert_eq!(show(&b, "set", &o, &h), "std::set with 3 elements = {0, 1, 2, <corrupt:size>}");
    // An unreadable node.
    let (mut h, o) = base();
    h.w64(node(&o, 1) + 24, 0x9000_0000);
    assert_eq!(show(&b, "set", &o, &h), "std::set with 7 elements = {0, 1, <corrupt:link@0x90000000>}");
    // The leftmost link is null: inconsistent fields.
    let (h, mut o) = base();
    o[24..32].copy_from_slice(&0u64.to_le_bytes());
    assert!(show(&b, "set", &o, &h).starts_with("std::set <corrupt:link@0x0> = {"));
}

// ---------------------------------------------------------------------------
// hash tables

#[test]
fn hash_tables() {
    let b = fixtures();
    let mut h = Heap::new();
    let n1 = h.alloc(24);
    let n2 = h.alloc(24);
    h.w64(n1, n2);
    h.bytes(n1 + 8, &le(&[2, 20], 4));
    h.w64(n2, 0);
    h.bytes(n2 + 8, &le(&[1, 10], 4));
    let o = words(&[0, 1, n1, 2, 0, 0, 0]);
    assert_eq!(show(&b, "um", &o, &h), "std::unordered_map with 2 elements = {[2] = 20, [1] = 10}");
    assert_eq!(show(&b, "us", &o, &h), "std::unordered_set with 2 elements = {2, 1}");
    let o = words(&[0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(show(&b, "um", &o, &h), "std::unordered_map with 0 elements");
    // Corrupt: the size, a cycle, a bad link.
    let o = words(&[0, 1, n1, 3, 0, 0, 0]);
    assert_eq!(show(&b, "us", &o, &h), "std::unordered_set with 3 elements = {2, 1, <corrupt:size>}");
    h.w64(n2, n1);
    let o = words(&[0, 1, n1, 2, 0, 0, 0]);
    assert_eq!(show(&b, "us", &o, &h), "std::unordered_set with 2 elements = {2, 1, <corrupt:size>}");
    let o = words(&[0, 1, n1, 50, 0, 0, 0]);
    let t = show(&b, "us", &o, &h);
    assert!(t.ends_with(&format!("{{2, 1, <corrupt:cycle@{n1:#x}>}}")), "{t}");
    h.w64(n2, 0xffff_ffff_ffff_fff8);
    let t = show(&b, "us", &o, &h);
    assert!(t.ends_with("{2, 1, <corrupt:link@0xfffffffffffffff8>}"), "{t}");
}

// ---------------------------------------------------------------------------
// Single values

#[test]
fn smart_pointers() {
    let b = fixtures();
    let mut h = Heap::new();
    let p = h.alloc(4);
    assert_eq!(show(&b, "up", &words(&[p]), &h), format!("std::unique_ptr<int> = {{get() = {p:#x}}}"));
    assert_eq!(show(&b, "up", &words(&[0]), &h), "std::unique_ptr<int> = {get() = 0x0}");
    let cb = h.alloc(16);
    h.w32(cb + 8, 2);
    h.w32(cb + 12, 2);
    assert_eq!(
        show(&b, "shp", &words(&[p, cb]), &h),
        format!("std::shared_ptr<int> (use count 2, weak count 1) = {{get() = {p:#x}}}")
    );
    assert_eq!(
        show(&b, "wp", &words(&[p, cb]), &h),
        format!("std::weak_ptr<int> (use count 2, weak count 1) = {{get() = {p:#x}}}")
    );
    assert_eq!(show(&b, "shp", &words(&[0, 0]), &h), "std::shared_ptr<int> (empty) = {get() = 0x0}");
    h.w32(cb + 8, 0);
    h.w32(cb + 12, 1);
    assert_eq!(
        show(&b, "wp", &words(&[p, cb]), &h),
        format!("std::weak_ptr<int> (expired, weak count 1) = {{get() = {p:#x}}}")
    );
    // Corrupt counts, a bad control block pointer.
    h.w32(cb + 8, 0xffff_fffe);
    assert!(show(&b, "shp", &words(&[p, cb]), &h).starts_with("std::shared_ptr <corrupt:refcount> = {"));
    h.w32(cb + 8, 3);
    h.w32(cb + 12, 0);
    assert!(show(&b, "shp", &words(&[p, cb]), &h).starts_with("std::shared_ptr <corrupt:refcount> = {"));
    assert!(show(&b, "shp", &words(&[p, 0x13]), &h).starts_with("std::shared_ptr <corrupt:link@0x13> = {"));
    assert!(show(&b, "shp", &words(&[p, 0x700000]), &h).starts_with("std::shared_ptr <corrupt:link@0x700000> = {"));
}

#[test]
fn wrappers() {
    let b = fixtures();
    let h = Heap::new();
    assert_eq!(show(&b, "opt", &[5, 0, 0, 0, 1, 0, 0, 0], &h), "std::optional = {[contained value] = 5}");
    assert_eq!(show(&b, "opt", &[5, 0, 0, 0, 0, 0, 0, 0], &h), "std::optional [no contained value]");
    assert!(show(&b, "opt", &[5, 0, 0, 0, 7, 0, 0, 0], &h).starts_with("std::optional <corrupt:flag> = {"));
    let mut tup = vec![0u8; 16];
    tup[0..8].copy_from_slice(&3.5f64.to_le_bytes());
    tup[8] = b'x';
    tup[12..16].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(show(&b, "tup", &tup, &h), "std::tuple containing = {[0] = 1, [1] = 120 'x', [2] = 3.5}");
    // A tuple cut by the element limit resumes at the next element.
    let mut c = cfg();
    c.max_elements = 2;
    let t = show_cfg(&b, "tup", &tup, &h, c);
    assert!(t.starts_with("std::tuple containing = {[0] = 1, [1] = 120 'x', ...#"), "{t}");
    let r = resume(&b, &first_handle(&t), &tup, &h, cfg());
    assert_eq!(r, "std::tuple containing = {..., [2] = 3.5}");
    assert_eq!(show(&b, "var", &[b'q', 0, 0, 0, 1, 0, 0, 0], &h), "std::variant [index 1] = {113 'q'}");
    assert_eq!(show(&b, "var", &[9, 0, 0, 0, 0, 0, 0, 0], &h), "std::variant [index 0] = {9}");
    assert_eq!(show(&b, "var", &[9, 0, 0, 0, 0xff, 0, 0, 0], &h), "std::variant [no contained value]");
    assert!(show(&b, "var", &[9, 0, 0, 0, 5, 0, 0, 0], &h).starts_with("std::variant <corrupt:index 5> = {"));
    assert_eq!(show(&b, "fn", &words(&[0, 0, 0, 0]), &h), "std::function [empty]");
    assert_eq!(show(&b, "fn", &words(&[0x401000, 0, 0x402000, 0x403000]), &h), "std::function = {target = 0x401000}");
    assert_eq!(show(&b, "at", &le(&[9], 4), &h), "std::atomic<int> = { 9 }");
    assert_eq!(show(&b, "pii", &le(&[1, 2], 4), &h), "{first = 1, second = 2}");
}

// ---------------------------------------------------------------------------
// Recognition, configuration, depth, budget

#[test]
fn recognition_needs_the_layout() {
    let b = fixtures();
    let h = Heap::new();
    // A type named like a container without libstdc++'s members.
    assert_eq!(show(&b, "fakevec", &words(&[1, 2, 3]), &h), "{_M_begin = 0x1, _M_end = 0x2}");
    // vector's pointers are not pointers here.
    let t = show(&b, "badvec", &words(&[1, 2, 3]), &h);
    assert!(t.starts_with("{<_Vector_base<T, std::allocator<T> >> = {_M_impl = "), "{t}");
    // `containers` off: the members of a real one.
    let mut h = Heap::new();
    let o = vec_of(&mut h, &[1], 1);
    let mut c = cfg();
    c.containers = false;
    let t = show_cfg(&b, "vi", &o, &h, c);
    assert!(t.starts_with("{<_Vector_base<T, std::allocator<T> >> = {_M_impl = {<_Vector_impl_data> = {_M_start = 0x"), "{t}");
}

#[test]
fn depth_and_budget() {
    let b = fixtures();
    let mut h = Heap::new();
    let o = tree_obj(&mut h, &(0..50).collect::<Vec<u32>>(), true);
    // Below the depth limit a container is elided whole, with its handle.
    let mut c = cfg();
    c.max_depth = 0;
    let t = show_cfg(&b, "map", &o, &h, c);
    assert_eq!(t, format!("{{...#i{:x}@0x10000}}", b.off("map")));
    // Every budget: never over, always valid, the marker at the end.
    let full = show(&b, "map", &o, &h);
    for budget in 0..full.len() + 4 {
        let root = Root::new(TypeRef::Unit(b.rel(0, "map")), Loc::memory(OBJ));
        let r = render_with(&b, 0, root, cfg(), budget, &[], &mem(&o, &h)).unwrap();
        assert!(r.text.len() <= budget);
        if r.summary.truncated {
            assert!(budget < 3 || r.text.ends_with("...") || r.text.contains("...cut"), "{budget}: {}", r.text);
        } else {
            assert_eq!(r.text, full);
        }
    }
}
