//! Hand-built DWARF for libstdc++'s types, laid out as GCC 16's headers lay
//! them out on x86-64 (checked against llvm-dwarfdump of compiled
//! programs), for the hand-built tests: each builder returns the DIEs of
//! one type (and the helper types it needs, with labels prefixed by `p`).

#![allow(dead_code)]

use super::*;

/// A `&'static str` made from a `String` (labels must be static; tests
/// only).
pub fn s(x: String) -> &'static str {
    Box::leak(x.into_boxed_str())
}

pub fn class(label: &'static str, name: &'static str, size: u64) -> D {
    d(DW_TAG_class_type).l(label).name(name).size(size)
}

pub fn strukt(label: &'static str, name: &'static str, size: u64) -> D {
    d(DW_TAG_structure_type).l(label).name(name).size(size)
}

pub fn inherit(ty: &'static str, off: u64) -> D {
    d(DW_TAG_inheritance)
        .ty(ty)
        .a(DW_AT_data_member_location, V::U(off))
}

pub fn tparam(name: &'static str, ty: &'static str) -> D {
    d(DW_TAG_template_type_parameter).name(name).ty(ty)
}

pub fn vparam(name: &'static str, ty: &'static str, v: u64) -> D {
    d(DW_TAG_template_value_parameter)
        .name(name)
        .ty(ty)
        .a(DW_AT_const_value, V::U(v))
}

pub fn typedef(label: &'static str, name: &'static str, ty: &'static str) -> D {
    d(DW_TAG_typedef).l(label).name(name).ty(ty)
}

/// A member function declaration (noise the searches must skip).
pub fn method(name: &'static str) -> D {
    d(DW_TAG_subprogram)
        .name(name)
        .a(DW_AT_declaration, V::Flag)
        .k(d(DW_TAG_formal_parameter).ty("ulong").a(DW_AT_artificial, V::Flag))
}

/// The base types and pointers every fixture uses: `int`, `char`, `bool`,
/// `ulong` (size_t), `uint`, `uchar`, `double`, `ldouble` (16 bytes),
/// `int*` as `pint`, `char*` as `pchar`, `ulong*` as `pulong`, `int**` as
/// `ppint`, `void*` as `pvoid`.
pub fn basics() -> Vec<D> {
    vec![
        base("int", "int", 4, DW_ATE_signed),
        base("char", "char", 1, DW_ATE_signed_char),
        base("bool", "bool", 1, DW_ATE_boolean),
        base("ulong", "long unsigned int", 8, DW_ATE_unsigned),
        base("uint", "unsigned int", 4, DW_ATE_unsigned),
        base("uchar", "unsigned char", 1, DW_ATE_unsigned_char),
        base("double", "double", 8, DW_ATE_float),
        base("ldouble", "long double", 16, DW_ATE_float),
        base("wchar", "wchar_t", 4, DW_ATE_signed),
        ptr("pint", Some("int")),
        ptr("pchar", Some("char")),
        ptr("pulong", Some("ulong")),
        ptr("ppint", Some("pint")),
        ptr("pvoid", None),
    ]
}

/// An empty allocator of node type `node` (`std::allocator<N>`, with the
/// node type as an argument of its `__new_allocator<N>` base, as GCC has it).
pub fn node_alloc(p: &str, node: &'static str) -> Vec<D> {
    let a = s(format!("{p}_alloc"));
    let na = s(format!("{p}_newalloc"));
    vec![
        class(a, "allocator<node>", 1).k(inherit(na, 0)),
        class(na, "__new_allocator<node>", 1).k(tparam("_Tp", node)),
    ]
}

/// `std::vector<T>` labelled `p`, of element type `elem` with pointer
/// type `pelem`.
pub fn vector(p: &str, elem: &'static str, pelem: &'static str) -> Vec<D> {
    let base = s(format!("{p}_base"));
    let imp = s(format!("{p}_impl"));
    let data = s(format!("{p}_data"));
    vec![
        class(s(p.to_string()), "vector<T, std::allocator<T> >", 24)
            .k(inherit(base, 0))
            .k(method("push_back"))
            .k(typedef(s(format!("{p}_vt")), "value_type", elem))
            .k(tparam("_Tp", elem)),
        strukt(base, "_Vector_base<T, std::allocator<T> >", 24).k(member("_M_impl", imp, 0)),
        strukt(imp, "_Vector_impl", 24).k(inherit(data, 0)),
        strukt(data, "_Vector_impl_data", 24)
            .k(member("_M_start", pelem, 0))
            .k(member("_M_finish", pelem, 8))
            .k(member("_M_end_of_storage", pelem, 16)),
    ]
}

pub fn vecbool(p: &str) -> Vec<D> {
    let imp = s(format!("{p}_impl"));
    let it = s(format!("{p}_it"));
    vec![
        class(s(p.to_string()), "vector<bool, std::allocator<bool> >", 40)
            .k(member("_M_impl", imp, 0))
            .k(tparam("_Tp", "bool")),
        strukt(imp, "_Bvector_impl", 40)
            .k(member("_M_start", it, 0))
            .k(member("_M_finish", it, 16))
            .k(member("_M_end_of_storage", "pulong", 32)),
        strukt(it, "_Bit_iterator", 16)
            .k(member("_M_p", "pulong", 0))
            .k(member("_M_offset", "uint", 8)),
    ]
}

/// `std::basic_string<C>` of character type `ch` (pointer `pch`, local
/// buffer `16 / size` characters).
pub fn string(p: &str, ch: &'static str, pch: &'static str, chsize: u64) -> Vec<D> {
    let hider = s(format!("{p}_hider"));
    let un = s(format!("{p}_union"));
    let buf = s(format!("{p}_buf"));
    vec![
        class(s(p.to_string()), "basic_string<C, std::char_traits<C>, std::allocator<C> >", 32)
            .k(member("_M_dataplus", hider, 0))
            .k(member("_M_string_length", "ulong", 8))
            .k(d(DW_TAG_member).ty(un).a(DW_AT_data_member_location, V::U(16)))
            .k(method("size"))
            .k(tparam("_CharT", ch)),
        strukt(hider, "_Alloc_hider", 8).k(member("_M_p", pch, 0)),
        d(DW_TAG_union_type)
            .l(un)
            .size(16)
            .k(member("_M_local_buf", buf, 0))
            .k(member("_M_allocated_capacity", "ulong", 0)),
        array(buf, ch, &[16 / chsize]),
    ]
}

pub fn strview(p: &str, ch: &'static str, pch: &'static str) -> Vec<D> {
    vec![class(s(p.to_string()), "basic_string_view<C, std::char_traits<C> >", 16)
        .k(member("_M_len", "ulong", 0))
        .k(member("_M_str", pch, 8))
        .k(tparam("_CharT", ch))]
}

/// `std::array<T, n>` (an empty `_M_elems` structure for n = 0).
pub fn stdarray(p: &str, elem: &'static str, esize: u64, n: u64) -> Vec<D> {
    let e = s(format!("{p}_elems"));
    let arr = if n == 0 {
        strukt(e, "_Type", 1)
    } else {
        array(e, elem, &[n])
    };
    vec![
        strukt(s(p.to_string()), "array<T, N>", (esize * n).max(1))
            .k(member("_M_elems", e, 0))
            .k(tparam("_Tp", elem))
            .k(vparam("_Nm", "ulong", n)),
        arr,
    ]
}

/// `std::span<T, extent>` (a dynamic one for `u64::MAX`).
pub fn span(p: &str, elem: &'static str, pelem: &'static str, extent: u64) -> Vec<D> {
    let st = s(format!("{p}_ext"));
    let dynamic = extent == u64::MAX;
    let mut ext = strukt(st, "__extent_storage<E>", if dynamic { 8 } else { 1 });
    if dynamic {
        ext = ext.k(member("_M_extent_value", "ulong", 0));
    }
    vec![
        class(s(p.to_string()), "span<T, E>", if dynamic { 16 } else { 8 })
            .k(member("_M_ptr", pelem, 0))
            .k(member("_M_extent", st, if dynamic { 8 } else { 0 }))
            .k(tparam("_Type", elem))
            .k(d(DW_TAG_template_value_parameter)
                .name("_Extent")
                .ty("ulong")
                .a(DW_AT_const_value, V::D(extent, 8))),
        ext,
    ]
}

/// `std::list<T>` with nodes `_List_node<T>` (value at `storage`).
pub fn list(p: &str, elem: &'static str, storage: u64) -> Vec<D> {
    let lb = s(format!("{p}_lbase"));
    let imp = s(format!("{p}_impl"));
    let hdr = s(format!("{p}_hdr"));
    let nb = s(format!("{p}_nbase"));
    let pnb = s(format!("{p}_pnbase"));
    let node = s(format!("{p}_node"));
    let mut v = vec![
        class(s(p.to_string()), "list<T, std::allocator<T> >", 24)
            .k(inherit(lb, 0))
            .k(tparam("_Tp", elem)),
        class(lb, "_List_base<T, std::allocator<T> >", 24).k(member("_M_impl", imp, 0)),
        strukt(imp, "_List_impl", 24)
            .k(inherit(s(format!("{p}_n_alloc")), 0))
            .k(member("_M_node", hdr, 0)),
        strukt(hdr, "_List_node_header", 24)
            .k(inherit(nb, 0))
            .k(member("_M_size", "ulong", 16)),
        strukt(nb, "_List_node_base", 16)
            .k(member("_M_next", pnb, 0))
            .k(member("_M_prev", pnb, 8)),
        ptr(pnb, Some(nb)),
        strukt(node, "_List_node<T>", storage + 8)
            .k(inherit(nb, 0))
            .k(member("_M_storage", elem, storage))
            .k(tparam("_Tp", elem)),
    ];
    v.extend(node_alloc(&format!("{p}_n"), node));
    v
}

pub fn flist(p: &str, elem: &'static str) -> Vec<D> {
    let fb = s(format!("{p}_fbase"));
    let imp = s(format!("{p}_impl"));
    let nb = s(format!("{p}_nbase"));
    let pnb = s(format!("{p}_pnbase"));
    let node = s(format!("{p}_node"));
    let mut v = vec![
        class(s(p.to_string()), "forward_list<T, std::allocator<T> >", 8)
            .k(inherit(fb, 0))
            .k(tparam("_Tp", elem)),
        strukt(fb, "_Fwd_list_base<T>", 8).k(member("_M_impl", imp, 0)),
        strukt(imp, "_Fwd_list_impl", 8)
            .k(inherit(s(format!("{p}_n_alloc")), 0))
            .k(member("_M_head", nb, 0)),
        strukt(nb, "_Fwd_list_node_base", 8).k(member("_M_next", pnb, 0)),
        ptr(pnb, Some(nb)),
        strukt(node, "_Fwd_list_node<T>", 16)
            .k(inherit(nb, 0))
            .k(member("_M_storage", elem, 8)),
    ];
    v.extend(node_alloc(&format!("{p}_n"), node));
    v
}

/// `std::deque<int>` (elements of `elem`, pointer `pelem`, pointer to
/// pointer `ppelem`).
pub fn deque(p: &str, elem: &'static str, pelem: &'static str, ppelem: &'static str) -> Vec<D> {
    let db = s(format!("{p}_dbase"));
    let imp = s(format!("{p}_impl"));
    let it = s(format!("{p}_it"));
    vec![
        class(s(p.to_string()), "deque<T, std::allocator<T> >", 80)
            .k(inherit(db, 0))
            .k(tparam("_Tp", elem)),
        class(db, "_Deque_base<T>", 80).k(member("_M_impl", imp, 0)),
        strukt(imp, "_Deque_impl", 80)
            .k(member("_M_map", ppelem, 0))
            .k(member("_M_map_size", "ulong", 8))
            .k(member("_M_start", it, 16))
            .k(member("_M_finish", it, 48)),
        strukt(it, "_Deque_iterator<T, T&, T*>", 32)
            .k(member("_M_cur", pelem, 0))
            .k(member("_M_first", pelem, 8))
            .k(member("_M_last", pelem, 16))
            .k(member("_M_node", ppelem, 24)),
    ]
}

/// `std::pair<K, V>` (with libstdc++'s empty `__pair_base`).
pub fn pair(p: &str, k: &'static str, v: &'static str, second_off: u64, size: u64) -> Vec<D> {
    let pb = s(format!("{p}_pbase"));
    vec![
        strukt(s(p.to_string()), "pair<K, V>", size)
            .k(inherit(pb, 0))
            .k(member("first", k, 0))
            .k(member("second", v, second_off))
            .k(tparam("_T1", k))
            .k(tparam("_T2", v)),
        class(pb, "__pair_base<K, V>", 1),
    ]
}

/// A red-black tree container (`map<..>`, `set<..>`, ...) named `name`
/// whose value type is `val`.
pub fn tree(p: &str, name: &'static str, key: &'static str, val: &'static str) -> Vec<D> {
    let t = s(format!("{p}_tree"));
    let rep = s(format!("{p}_rep"));
    let imp = s(format!("{p}_impl"));
    let hdr = s(format!("{p}_hdr"));
    let nb = s(format!("{p}_nbase"));
    let pnb = s(format!("{p}_pnbase"));
    let node = s(format!("{p}_node"));
    let color = s(format!("{p}_color"));
    let mut v = vec![
        class(s(p.to_string()), name, 48)
            .k(typedef(rep, "_Rep_type", t))
            .k(member("_M_t", rep, 0))
            .k(method("insert"))
            .k(tparam("_Key", key)),
        class(t, "_Rb_tree<..>", 48)
            .k(member("_M_impl", imp, 0))
            .k(tparam("_Key", key))
            .k(tparam("_Val", val)),
        strukt(imp, "_Rb_tree_impl<..>", 48)
            .k(inherit(s(format!("{p}_n_alloc")), 0))
            .k(inherit(hdr, 8)),
        strukt(hdr, "_Rb_tree_header", 40)
            .k(member("_M_header", nb, 0))
            .k(member("_M_node_count", "ulong", 32)),
        strukt(nb, "_Rb_tree_node_base", 32)
            .k(member("_M_color", color, 0))
            .k(member("_M_parent", pnb, 8))
            .k(member("_M_left", pnb, 16))
            .k(member("_M_right", pnb, 24)),
        d(DW_TAG_enumeration_type)
            .l(color)
            .name("_Rb_tree_color")
            .size(4)
            .ty("uint")
            .k(enumr("_S_red", 0))
            .k(enumr("_S_black", 1)),
        ptr(pnb, Some(nb)),
        strukt(node, "_Rb_tree_node<V>", 64)
            .k(inherit(nb, 0))
            .k(member("_M_storage", val, 32)),
    ];
    v.extend(node_alloc(&format!("{p}_n"), node));
    v
}

/// A hash table container (`unordered_map<..>`, ...) named `name` whose
/// value type is `val`.
pub fn hash(p: &str, name: &'static str, key: &'static str, val: &'static str) -> Vec<D> {
    let h = s(format!("{p}_ht"));
    let ha = s(format!("{p}_halloc"));
    let na = s(format!("{p}_nalloc"));
    let nb = s(format!("{p}_nbase"));
    let pnb = s(format!("{p}_pnbase"));
    let node = s(format!("{p}_node"));
    vec![
        class(s(p.to_string()), name, 56)
            .k(member("_M_h", h, 0))
            .k(tparam("_Key", key)),
        class(h, "_Hashtable<..>", 56)
            .k(inherit(ha, 0))
            .k(member("_M_buckets", "pvoid", 0))
            .k(member("_M_bucket_count", "ulong", 8))
            .k(member("_M_before_begin", nb, 16))
            .k(member("_M_element_count", "ulong", 24))
            .k(tparam("_Key", key))
            .k(tparam("_Value", val)),
        strukt(ha, "_Hashtable_alloc<std::allocator<node> >", 1).k(tparam("_NodeAlloc", na)),
        class(na, "allocator<node>", 1).k(tparam("_Tp", node)),
        strukt(nb, "_Hash_node_base", 8).k(member("_M_nxt", pnb, 0)),
        ptr(pnb, Some(nb)),
        strukt(node, "_Hash_node<V, false>", 24)
            .k(inherit(nb, 0))
            .k(member("_M_storage", val, 8)),
    ]
}

pub fn unique(p: &str, elem: &'static str, pelem: &'static str) -> Vec<D> {
    let data = s(format!("{p}_data"));
    let imp = s(format!("{p}_impl"));
    let tup = s(format!("{p}_tuple"));
    let t0 = s(format!("{p}_t0"));
    let t1 = s(format!("{p}_t1"));
    let h0 = s(format!("{p}_h0"));
    let h1 = s(format!("{p}_h1"));
    let del = s(format!("{p}_del"));
    vec![
        class(s(p.to_string()), "unique_ptr<T, std::default_delete<T> >", 8)
            .k(member("_M_t", data, 0))
            .k(tparam("_Tp", elem)),
        class(data, "__uniq_ptr_data<T, D>", 8).k(inherit(imp, 0)),
        class(imp, "__uniq_ptr_impl<T, D>", 8).k(member("_M_t", tup, 0)),
        class(tup, "tuple<T*, D>", 8).k(inherit(t0, 0)),
        strukt(t0, "_Tuple_impl<0, T*, D>", 8)
            .k(inherit(t1, 0))
            .k(inherit(h0, 0)),
        strukt(t1, "_Tuple_impl<1, D>", 1).k(inherit(h1, 0)),
        strukt(h0, "_Head_base<0, T*, false>", 8).k(member("_M_head_impl", pelem, 0)),
        strukt(h1, "_Head_base<1, D, true>", 1).k(member("_M_head_impl", del, 0)),
        strukt(del, "default_delete<T>", 1),
    ]
}

/// `std::shared_ptr<T>` or `std::weak_ptr<T>` (`name`).
pub fn shared(p: &str, name: &'static str, elem: &'static str, pelem: &'static str) -> Vec<D> {
    let sp = s(format!("{p}_sp"));
    let cnt = s(format!("{p}_count"));
    let cb = s(format!("{p}_cb"));
    let pcb = s(format!("{p}_pcb"));
    vec![
        class(s(p.to_string()), name, 16).k(inherit(sp, 0)).k(tparam("_Tp", elem)),
        class(sp, "__shared_ptr<T>", 16)
            .k(member("_M_ptr", pelem, 0))
            .k(member("_M_refcount", cnt, 8)),
        class(cnt, "__shared_count<>", 8).k(member("_M_pi", pcb, 0)),
        ptr(pcb, Some(cb)),
        class(cb, "_Sp_counted_base<>", 16)
            .k(member("_vptr._Sp_counted_base", "pvoid", 0))
            .k(member("_M_use_count", "int", 8))
            .k(member("_M_weak_count", "int", 12)),
    ]
}

pub fn optional(p: &str, elem: &'static str, size: u64, engaged_off: u64) -> Vec<D> {
    let ob = s(format!("{p}_obase"));
    let pl = s(format!("{p}_payload"));
    let plb = s(format!("{p}_plbase"));
    let stor = s(format!("{p}_storage"));
    vec![
        class(s(p.to_string()), "optional<T>", size).k(inherit(ob, 0)).k(tparam("_Tp", elem)),
        strukt(ob, "_Optional_base<T>", size).k(member("_M_payload", pl, 0)),
        strukt(pl, "_Optional_payload<T>", size).k(inherit(plb, 0)),
        strukt(plb, "_Optional_payload_base<T>", size)
            .k(member("_M_payload", stor, 0))
            .k(member("_M_engaged", "bool", engaged_off)),
        d(DW_TAG_union_type)
            .l(stor)
            .name("_Storage<T>")
            .size(engaged_off)
            .k(member("_M_value", elem, 0)),
    ]
}

/// `std::tuple<int, char, double>`.
pub fn tuple3(p: &str) -> Vec<D> {
    let i0 = s(format!("{p}_i0"));
    let i1 = s(format!("{p}_i1"));
    let i2 = s(format!("{p}_i2"));
    let h0 = s(format!("{p}_h0"));
    let h1 = s(format!("{p}_h1"));
    let h2 = s(format!("{p}_h2"));
    vec![
        class(s(p.to_string()), "tuple<int, char, double>", 16)
            .k(inherit(i0, 0))
            .k(d(DW_TAG_GNU_template_parameter_pack)
                .name("_Elements")
                .k(tparam("", "int"))
                .k(tparam("", "char"))
                .k(tparam("", "double"))),
        strukt(i0, "_Tuple_impl<0, int, char, double>", 16)
            .k(inherit(i1, 0))
            .k(inherit(h0, 12)),
        strukt(i1, "_Tuple_impl<1, char, double>", 16)
            .k(inherit(i2, 0))
            .k(inherit(h1, 8)),
        strukt(i2, "_Tuple_impl<2, double>", 8).k(inherit(h2, 0)),
        strukt(h0, "_Head_base<0, int, false>", 4).k(member("_M_head_impl", "int", 0)),
        strukt(h1, "_Head_base<1, char, false>", 1).k(member("_M_head_impl", "char", 0)),
        strukt(h2, "_Head_base<2, double, false>", 8).k(member("_M_head_impl", "double", 0)),
    ]
}

/// `std::variant<int, char>` (index after the union, one byte).
pub fn variant2(p: &str) -> Vec<D> {
    let vb = s(format!("{p}_vbase"));
    let u0 = s(format!("{p}_u0"));
    let u1 = s(format!("{p}_u1"));
    let u2 = s(format!("{p}_u2"));
    let a0 = s(format!("{p}_a0"));
    let a1 = s(format!("{p}_a1"));
    vec![
        class(s(p.to_string()), "variant<int, char>", 8)
            .k(inherit(vb, 0))
            .k(d(DW_TAG_GNU_template_parameter_pack)
                .name("_Types")
                .k(tparam("", "int"))
                .k(tparam("", "char"))),
        strukt(vb, "_Variant_storage<int, char>", 8)
            .k(member("_M_u", u0, 0))
            .k(member("_M_index", "uchar", 4)),
        d(DW_TAG_union_type)
            .l(u0)
            .name("_Variadic_union<int, char>")
            .size(4)
            .k(member("_M_first", a0, 0))
            .k(member("_M_rest", u1, 0)),
        d(DW_TAG_union_type)
            .l(u1)
            .name("_Variadic_union<char>")
            .size(1)
            .k(member("_M_first", a1, 0))
            .k(member("_M_rest", u2, 0)),
        d(DW_TAG_union_type).l(u2).name("_Variadic_union<>").size(1),
        strukt(a0, "_Uninitialized<int, true>", 4)
            .k(member("_M_storage", "int", 0))
            .k(tparam("_Type", "int")),
        strukt(a1, "_Uninitialized<char, true>", 1)
            .k(member("_M_storage", "char", 0))
            .k(tparam("_Type", "char")),
    ]
}

pub fn function(p: &str) -> Vec<D> {
    let fb = s(format!("{p}_fbase"));
    let any = s(format!("{p}_any"));
    vec![
        class(s(p.to_string()), "function<int(int)>", 32)
            .k(inherit(fb, 0))
            .k(member("_M_invoker", "pvoid", 24)),
        class(fb, "_Function_base", 24)
            .k(member("_M_functor", any, 0))
            .k(member("_M_manager", "pvoid", 16)),
        d(DW_TAG_union_type).l(any).name("_Any_data").size(16),
    ]
}

pub fn atomic(p: &str, elem: &'static str, size: u64) -> Vec<D> {
    let ab = s(format!("{p}_abase"));
    vec![
        strukt(s(p.to_string()), "atomic<int>", size).k(inherit(ab, 0)).k(tparam("_Tp", elem)),
        strukt(ab, "__atomic_base<int>", size).k(member("_M_i", elem, 0)),
    ]
}

// ---------------------------------------------------------------------------
// The fixture set

/// The labels of the fixture types, one per recognised kind and the
/// look-alikes.
pub const TYPES: [&str; 32] = [
    "vi", "vb", "str", "wstr", "sv", "ar3", "ar0", "spd", "sp2", "li", "fl", "dq", "pii", "map",
    "set", "mmap", "mset", "um", "us", "up", "shp", "wp", "opt", "tup", "var", "fn", "at", "vli",
    "piv", "miv", "fakevec", "badvec",
];

/// One unit holding every fixture type.
pub fn fixtures() -> Built {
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
    dies.extend(flist("fl", "int"));
    dies.extend(deque("dq", "int", "pint", "ppint"));
    dies.extend(pair("pii", "int", "int", 4, 8));
    dies.extend(tree("map", "map<int, int, std::less<int>, std::allocator<std::pair<int const, int> > >", "int", "pii"));
    dies.extend(tree("set", "set<int, std::less<int>, std::allocator<int> >", "int", "int"));
    dies.extend(tree("mmap", "multimap<int, int>", "int", "pii"));
    dies.extend(tree("mset", "multiset<int>", "int", "int"));
    dies.extend(hash("um", "unordered_map<int, int>", "int", "pii"));
    dies.extend(hash("us", "unordered_set<int>", "int", "int"));
    dies.extend(unique("up", "int", "pint"));
    dies.extend(shared("shp", "shared_ptr<int>", "int", "pint"));
    dies.extend(shared("wp", "weak_ptr<int>", "int", "pint"));
    dies.extend(optional("opt", "int", 8, 4));
    dies.extend(tuple3("tup"));
    dies.extend(variant2("var"));
    dies.extend(function("fn"));
    dies.extend(atomic("at", "int", 4));
    // vector<std::list<int>> and map<int, vector<int>> for nesting.
    dies.extend(vec![ptr("pli", Some("li"))]);
    dies.extend(vector("vli", "li", "pli"));
    dies.extend(pair("piv", "int", "vi", 8, 32));
    dies.extend(tree("miv", "map<int, std::vector<int> >", "int", "piv"));
    // Look-alikes that must not be recognised.
    dies.push(
        strukt("fakevec", "vector<int>", 24)
            .k(member("_M_begin", "pint", 0))
            .k(member("_M_end", "pint", 8)),
    );
    dies.extend(vector("badvec", "int", "int"));
    build(&[cu(dies)])
}

// ---------------------------------------------------------------------------
// Memory images

/// Little-endian words.
pub fn words(v: &[u64]) -> Vec<u8> {
    le(v, 8)
}

/// Writes `b` at `addr` into a growing image based at `base`.
pub fn put(img: &mut Vec<u8>, base: u64, addr: u64, b: &[u8]) {
    let off = (addr - base) as usize;
    if img.len() < off + b.len() {
        img.resize(off + b.len(), 0);
    }
    img[off..off + b.len()].copy_from_slice(b);
}

// ---------------------------------------------------------------------------
// Container images (for the fixture types; objects at `OBJ`)

pub const OBJ: u64 = 0x10000;
pub const HEAP: u64 = 0x20000;

/// A heap image: allocations from `HEAP` upwards.
pub struct Heap {
    pub img: Vec<u8>,
    pub next: u64,
}

impl Heap {
    pub fn new() -> Heap {
        Heap {
            img: Vec::new(),
            next: HEAP,
        }
    }
    pub fn alloc(&mut self, size: u64) -> u64 {
        let a = (self.next + 15) & !15;
        self.next = a + size;
        put(&mut self.img, HEAP, a, &vec![0u8; size as usize]);
        a
    }
    pub fn w64(&mut self, a: u64, v: u64) {
        put(&mut self.img, HEAP, a, &v.to_le_bytes());
    }
    pub fn w32(&mut self, a: u64, v: u32) {
        put(&mut self.img, HEAP, a, &v.to_le_bytes());
    }
    pub fn bytes(&mut self, a: u64, b: &[u8]) {
        put(&mut self.img, HEAP, a, b);
    }
}

/// The object at `OBJ` and the heap.
pub fn mem(obj: &[u8], heap: &Heap) -> Mem {
    let mut m = Mem::with(OBJ, obj);
    if !heap.img.is_empty() {
        m.add(HEAP, &heap.img);
    }
    m
}


/// A vector of the ints `v` with capacity `cap`.
pub fn vec_of(heap: &mut Heap, v: &[u32], cap: u64) -> Vec<u8> {
    if cap == 0 {
        return words(&[0, 0, 0]);
    }
    let a = heap.alloc(cap * 4);
    for (i, x) in v.iter().enumerate() {
        heap.w32(a + 4 * i as u64, *x);
    }
    words(&[a, a + 4 * v.len() as u64, a + 4 * cap])
}


/// A string object at `OBJ` holding `s` (in the object if it fits).
pub fn str_obj(heap: &mut Heap, s: &[u8]) -> Vec<u8> {
    let mut o = vec![0u8; 32];
    if s.len() <= 15 {
        o[0..8].copy_from_slice(&(OBJ + 16).to_le_bytes());
        o[16..16 + s.len()].copy_from_slice(s);
        o[8..16].copy_from_slice(&(s.len() as u64).to_le_bytes());
        return o;
    }
    let a = heap.alloc(s.len() as u64 + 1);
    heap.bytes(a, s);
    o[0..8].copy_from_slice(&a.to_le_bytes());
    o[8..16].copy_from_slice(&(s.len() as u64).to_le_bytes());
    o[16..24].copy_from_slice(&(s.len() as u64).to_le_bytes());
    o
}


/// A list object (for address `OBJ`) of `v`, nodes on the heap.
pub fn list_obj(h: &mut Heap, v: &[u32]) -> Vec<u8> {
    list_at(h, v, OBJ)
}

/// A list object for address `at`.
pub fn list_at(h: &mut Heap, v: &[u32], at: u64) -> Vec<u8> {
    let nodes: Vec<u64> = v.iter().map(|_| h.alloc(24)).collect();
    for (i, n) in nodes.iter().enumerate() {
        let next = if i + 1 < nodes.len() { nodes[i + 1] } else { at };
        let prev = if i > 0 { nodes[i - 1] } else { at };
        h.w64(*n, next);
        h.w64(n + 8, prev);
        h.w32(n + 16, v[i]);
    }
    match (nodes.first(), nodes.last()) {
        (Some(f), Some(l)) => words(&[*f, *l, v.len() as u64]),
        _ => words(&[at, at, 0]),
    }
}

/// Points the last node of the list object `o` (copied to `at`) back at
/// `at`.
pub fn relink(h: &mut Heap, at: u64, o: &[u8]) {
    let last = u64::from_le_bytes(o[8..16].try_into().unwrap());
    let first = u64::from_le_bytes(o[0..8].try_into().unwrap());
    if first == OBJ {
        h.w64(at, at);
        h.w64(at + 8, at);
    } else {
        h.w64(last, at);
        h.w64(first + 8, at);
    }
}


/// A deque of `n` ints `0..n` starting at offset `first` of its first
/// buffer (128 ints per buffer).
pub fn deque_obj(h: &mut Heap, n: u64, first: u64) -> Vec<u8> {
    let per = 128u64;
    let nbuf = (first + n) / per + 1;
    let map = h.alloc(8 * (nbuf + 2));
    let mut bufs = Vec::new();
    for k in 0..nbuf {
        let bf = h.alloc(512);
        h.w64(map + 8 * (k + 1), bf);
        bufs.push(bf);
    }
    for i in 0..n {
        let k = first + i;
        h.w32(bufs[(k / per) as usize] + 4 * (k % per), i as u32);
    }
    let s_node = map + 8;
    let s_first = bufs[0];
    let s_cur = s_first + 4 * first;
    let e = first + n;
    let f_node = map + 8 * (e / per + 1);
    let f_first = bufs[(e / per) as usize];
    let f_cur = f_first + 4 * (e % per);
    words(&[
        map,
        nbuf + 2,
        s_cur,
        s_first,
        s_first + 512,
        s_node,
        f_cur,
        f_first,
        f_first + 512,
        f_node,
    ])
}


/// A red-black tree (shape only, colours ignored) of `keys` (sorted), each
/// node holding `key` and `10 * key` (a pair of ints, or the int alone).
/// Returns the object (the header at `OBJ + 8`).
pub fn tree_obj(h: &mut Heap, keys: &[u32], pairs: bool) -> Vec<u8> {
    let hdr = OBJ + 8;
    let nodes: Vec<u64> = keys.iter().map(|_| h.alloc(48)).collect();
    for (i, n) in nodes.iter().enumerate() {
        h.w32(n + 32, keys[i]);
        if pairs {
            h.w32(n + 36, keys[i] * 10);
        }
    }
    pub fn link(h: &mut Heap, nodes: &[u64], lo: usize, hi: usize, parent: u64) -> u64 {
        if lo >= hi {
            return 0;
        }
        let mid = (lo + hi) / 2;
        let n = nodes[mid];
        h.w64(n + 8, parent);
        let l = link(h, nodes, lo, mid, n);
        let r = link(h, nodes, mid + 1, hi, n);
        h.w64(n + 16, l);
        h.w64(n + 24, r);
        n
    }
    let root = link(h, &nodes, 0, nodes.len(), hdr);
    let (left, right) = match (nodes.first(), nodes.last()) {
        (Some(f), Some(l)) => (*f, *l),
        _ => (hdr, hdr),
    };
    let mut o = vec![0u8; 48];
    o[8..40].copy_from_slice(&words(&[0, root, left, right]));
    o[40..48].copy_from_slice(&(keys.len() as u64).to_le_bytes());
    o
}

