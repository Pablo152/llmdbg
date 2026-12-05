//! Hand-built units (well-formed and malformed), the batch interface,
//! serialisation round trips, corrupted-record decoding and the lookup
//! helpers on small tables.

#![allow(non_upper_case_globals)]

mod common;

use common::{encode_table, Asm, Rng};
use ldb_dwarf::abbrev::index_table;
use ldb_dwarf::consts::*;
use ldb_dwarf::unit::unit_header_at;
use ldb_dwarf::{Abbrevs, Sections, Unit};
use ldb_symbols::attrs::Resolver;
use ldb_symbols::codec::*;
use ldb_symbols::hash::{component_hash, entity_hashes, qualified_hash};
use ldb_symbols::lookup::*;
use ldb_symbols::scan::{self, Frame, ROOT_FRAME};
use ldb_symbols::*;

const FLAG_PRESENT: u64 = DW_FORM_flag_present;

/// Abbreviation table used by the hand-built units.
fn abbrevs() -> Vec<u8> {
    let mut a = Asm::new();
    let decl = |a: &mut Asm, code: u64, tag: u64, ch: bool, specs: &[(u64, u64)]| {
        a.uleb(code).uleb(tag).u8(ch as u8);
        for &(n, f) in specs {
            a.uleb(n).uleb(f);
        }
        a.u8(0).u8(0);
    };
    decl(&mut a, 1, DW_TAG_compile_unit, true, &[(DW_AT_name, DW_FORM_string), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    decl(&mut a, 2, DW_TAG_subprogram, true, &[(DW_AT_name, DW_FORM_string), (DW_AT_external, FLAG_PRESENT), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    decl(&mut a, 3, DW_TAG_inlined_subroutine, false, &[(DW_AT_abstract_origin, DW_FORM_ref4), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4), (DW_AT_call_line, DW_FORM_data1)]);
    decl(&mut a, 4, DW_TAG_variable, false, &[(DW_AT_name, DW_FORM_string), (DW_AT_external, FLAG_PRESENT), (DW_AT_location, DW_FORM_exprloc)]);
    decl(&mut a, 5, DW_TAG_namespace, true, &[(DW_AT_name, DW_FORM_string)]);
    decl(&mut a, 6, DW_TAG_structure_type, true, &[(DW_AT_name, DW_FORM_string), (DW_AT_byte_size, DW_FORM_data1)]);
    decl(&mut a, 7, DW_TAG_subprogram, false, &[(DW_AT_name, DW_FORM_string), (DW_AT_declaration, FLAG_PRESENT), (DW_AT_inline, DW_FORM_data1)]);
    decl(&mut a, 8, DW_TAG_member, false, &[(DW_AT_name, DW_FORM_string)]);
    decl(&mut a, 9, DW_TAG_base_type, false, &[(DW_AT_name, DW_FORM_string), (DW_AT_byte_size, DW_FORM_data1)]);
    decl(&mut a, 10, DW_TAG_subprogram, false, &[(DW_AT_specification, DW_FORM_ref4), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    decl(&mut a, 11, DW_TAG_lexical_block, true, &[(DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    decl(&mut a, 12, DW_TAG_variable, false, &[(DW_AT_name, DW_FORM_string), (DW_AT_location, DW_FORM_exprloc)]);
    decl(&mut a, 13, DW_TAG_enumeration_type, true, &[(DW_AT_name, DW_FORM_string)]);
    decl(&mut a, 14, DW_TAG_enumerator, false, &[(DW_AT_name, DW_FORM_string)]);
    a.u8(0);
    a.0
}

/// DIE offsets of the main hand-built unit.
#[derive(Default, Debug)]
struct Offs {
    ns: usize,
    s: usize,
    meth: usize,
    inl: usize,
    g: usize,
    f: usize,
    i1: usize,
    st: usize,
    i2: usize,
    def: usize,
}

/// Appends the main unit (DWARF 4, address size 8) to `a`.
fn main_unit(a: &mut Asm) -> Offs {
    let start = a.len();
    let mut o = Offs::default();
    a.u32(0).u16(4).u32(0).u8(8);
    // CU
    a.uleb(1).cstr("hand.c").u64(0x1000).u32(0x100);
    o.ns = a.len() - start;
    a.uleb(5).cstr("ns");
    o.s = a.len() - start;
    a.uleb(6).cstr("S").u8(8);
    a.uleb(8).cstr("m");
    o.meth = a.len() - start;
    a.uleb(7).cstr("meth").u8(0);
    a.u8(0); // end of S
    o.inl = a.len() - start;
    a.uleb(7).cstr("inl").u8(3);
    a.u8(0); // end of ns
    a.uleb(9).cstr("int").u8(4);
    a.uleb(13).cstr("E");
    a.uleb(14).cstr("E1");
    a.u8(0); // end of E
    o.g = a.len() - start;
    a.uleb(4).cstr("g").uleb(9).u8(0x03).u64(0x2000);
    o.f = a.len() - start;
    a.uleb(2).cstr("f").u64(0x1000).u32(0x40);
    o.i1 = a.len() - start;
    a.uleb(3).u32(o.inl as u32).u64(0x1010).u32(0x10).u8(7);
    a.uleb(11).u64(0x1020).u32(0x10);
    o.st = a.len() - start;
    a.uleb(12).cstr("st").uleb(9).u8(0x03).u64(0x3000);
    a.uleb(12).cstr("loc").uleb(2).u8(0x91).u8(0x7c);
    o.i2 = a.len() - start;
    a.uleb(3).u32(o.inl as u32).u64(0x1024).u32(0x4).u8(9);
    a.u8(0); // end of block
    a.u8(0); // end of f
    o.def = a.len() - start;
    a.uleb(10).u32(o.meth as u32).u64(0x1080).u32(0x20);
    a.u8(0); // end of CU
    let len = (a.len() - start - 4) as u32;
    a.patch32(start, len);
    for f in [&mut o.ns, &mut o.s, &mut o.meth, &mut o.inl, &mut o.g, &mut o.f, &mut o.i1, &mut o.st, &mut o.i2, &mut o.def] {
        *f += start;
    }
    o
}

fn secs<'a>(info: &'a [u8], abbrev: &'a [u8]) -> Sections<'a> {
    Sections {
        info,
        abbrev,
        str: &[],
        line_str: &[],
        str_offsets: &[],
        addr: &[],
        rnglists: &[],
        ranges: &[],
        loclists: &[],
        loc: &[],
        sup_str: &[],
    }
}

/// Scans the unit at `off` with a stack of `depth` frames and a batch of
/// `batch` records.
fn scan_with(info: &[u8], abbrev: &[u8], off: usize, depth: usize, batch: usize) -> Result<Vec<Record>, Error> {
    let h = unit_header_at(info, off)?;
    let mut slots = vec![0usize; 32];
    let complete = index_table(abbrev, 0, &mut slots)?;
    let unit = Unit::new(info, h, Abbrevs::indexed(abbrev, 0, &slots, complete))?;
    let bases = unit.bases(&[])?;
    let r = Resolver {
        unit,
        secs: secs(info, abbrev),
        bases,
        src: SRC_INFO,
    };
    let mut stack = vec![ROOT_FRAME; depth];
    let mut buf = vec![EMPTY_RECORD; batch];
    let mut out = Vec::new();
    let mut st = scan::start();
    for _ in 0..10_000 {
        let f = scan::fill(r, st, &mut stack, &mut buf)?;
        out.extend_from_slice(&buf[..f.count]);
        st = f.state;
        if f.finished {
            return Ok(out);
        }
    }
    panic!("scan did not finish");
}

fn ent(rs: &[Record], die: usize) -> Entity {
    for r in rs {
        if let Record::Entity(e) = r {
            if e.die == die as u64 {
                return *e;
            }
        }
    }
    panic!("no entity at {die:#x}");
}

#[test]
fn main_unit_records() {
    let ab = abbrevs();
    let mut a = Asm::new();
    let o = main_unit(&mut a);
    let rs = scan_with(&a.0, &ab, 0, 64, 4096).unwrap();
    let kinds: Vec<u8> = rs.iter().map(|r| record_kind(*r)).collect();
    use ldb_symbols::{KIND_CODE_RANGE as C, KIND_ENTITY as E, KIND_INLINE as I, KIND_UNIT as U, KIND_UNIT_RANGE as R};
    // unit, its range, ns, S, meth, inl, int, E, g, f, f's range, i1, its
    // range, st, i2, its range, def, its range. Not: m (member), E1
    // (enumerator), loc (local without address), the lexical block.
    assert_eq!(kinds, vec![U, R, E, E, E, E, E, E, E, E, C, I, C, E, I, C, E, C], "{rs:#?}");
    match rs[0] {
        Record::Unit(u) => {
            assert_eq!((u.version, u.low_pc, u.offset), (4, 0x1000, 0));
            assert_eq!(u.name, NameRef { section: SEC_INFO, offset: 12, len: 6 });
        }
        _ => unreachable!(),
    }
    assert_eq!(rs[1], Record::UnitRange(UnitRange { source: URS_UNIT, src: SRC_INFO, low: 0x1000, high: 0x1100, unit: 0 }));
    let s = ent(&rs, o.s);
    assert_eq!((s.class, s.scope, s.byte_size, s.flags), (CLASS_TYPE, o.ns as u64, 8, EF_HAS_BYTE_SIZE));
    let meth = ent(&rs, o.meth);
    assert_eq!((meth.scope, meth.flags), (o.s as u64, EF_DECLARATION));
    let inl = ent(&rs, o.inl);
    assert_eq!((inl.scope, inl.flags), (o.ns as u64, EF_DECLARATION | EF_INLINE));
    let g = ent(&rs, o.g);
    assert_eq!((g.address, g.flags), (0x2000, EF_EXTERNAL | EF_HAS_ADDRESS));
    let f = ent(&rs, o.f);
    assert_eq!((f.low, f.high, f.flags), (0x1000, 0x1040, EF_EXTERNAL | EF_HAS_PC));
    let st = ent(&rs, o.st);
    assert_eq!((st.address, st.scope, st.flags), (0x3000, o.f as u64, EF_HAS_ADDRESS | EF_IN_FUNCTION));
    let def = ent(&rs, o.def);
    assert_eq!((def.spec, def.spec_kind, def.scope, def.name), (o.meth as u64, REF_UNIT, 0, NO_NAME));
    let inlines: Vec<Inline> = rs.iter().filter_map(|r| if let Record::Inline(x) = r { Some(*x) } else { None }).collect();
    assert_eq!(inlines.len(), 2);
    assert_eq!((inlines[0].die, inlines[0].depth, inlines[0].func, inlines[0].origin, inlines[0].call_line), (o.i1 as u64, 1, o.f as u64, o.inl as u64, 7));
    assert_eq!((inlines[1].die, inlines[1].depth, inlines[1].low, inlines[1].high), (o.i2 as u64, 1, 0x1024, 0x1028));

    // Every batch size gives the same records.
    for b in [1, 2, 3, 7] {
        assert_eq!(scan_with(&a.0, &ab, 0, 64, b).unwrap(), rs);
    }
    // A stack too small for the nesting (CU > f > block) is an error.
    assert_eq!(scan_with(&a.0, &ab, 0, 2, 16), Err(Error::TooDeep));
    assert!(scan_with(&a.0, &ab, 0, 3, 16).is_ok());

    // Lookups over the encoded, sorted tables.
    let mut ents: Vec<Entity> = rs.iter().filter_map(|r| if let Record::Entity(x) = r { Some(*x) } else { None }).collect();
    ents.sort_by(|x, y| cmp_entity(*x, *y).cmp(&0));
    let te = encode_table(&ents, ENTITY_SIZE, encode_entity);
    assert_eq!(is_sorted(&te, ORDER_ENTITY), Ok(true));
    let ns = NameSections { info: &a.0, types: &[], str: &[], line_str: &[], sup_str: &[], strtab: &[], dynstr: &[] };
    let mut names = Vec::new();
    for (i, e) in ents.iter().enumerate() {
        let h = entity_hashes(ldb_symbols::hash::Tables { entities: &te, sigs: &[] }, ns, *e).unwrap();
        assert!(h.has_name && h.complete, "{e:?}");
        names.push(NameEntry { flags: NF_FULL, target_kind: TARGET_ENTITY, hash: h.full, target: i as u64 });
        names.push(NameEntry { flags: NF_LAST, target_kind: TARGET_ENTITY, hash: h.last, target: i as u64 });
    }
    names.sort_by(|x, y| cmp_name(*x, *y).cmp(&0));
    let tn = encode_table(&names, NAME_SIZE, encode_name);
    assert_eq!(is_sorted(&tn, ORDER_NAME), Ok(true));
    let find = |q: &str| -> Vec<(u64, u8)> {
        let (lo, hi) = lookup_name(&tn, q.as_bytes()).unwrap();
        let mut v: Vec<(u64, u8)> = (lo..hi).map(|i| { let n = name_at(&tn, i).unwrap(); (ents[n.target as usize].die, n.flags) }).collect();
        v.sort();
        v
    };
    assert_eq!(find("ns::S::meth"), vec![(o.meth as u64, NF_FULL), (o.def as u64, NF_FULL)]);
    assert_eq!(find("meth"), vec![(o.meth as u64, NF_LAST), (o.def as u64, NF_LAST)]);
    assert_eq!(find("ns::inl"), vec![(o.inl as u64, NF_FULL)]);
    assert_eq!(find("f"), vec![(o.f as u64, NF_FULL), (o.f as u64, NF_LAST)]);
    assert_eq!(find("f::st"), vec![(o.st as u64, NF_FULL)]);
    assert_eq!(find("S::meth"), vec![]);
    assert_eq!(qualified_hash(b"vector<std::string>"), component_hash(b"vector<std::string>"));

    // Address lookups.
    let mut code: Vec<CodeRange> = rs.iter().filter_map(|r| if let Record::CodeRange(x) = r { Some(*x) } else { None }).collect();
    code.sort_by(|x, y| cmp_code_by_address(*x, *y).cmp(&0));
    let tc = encode_table(&code, CODE_RANGE_SIZE, encode_code_range);
    assert_eq!(is_sorted(&tc, ORDER_CODE_BY_ADDRESS), Ok(true));
    let chain = |addr: u64| -> Vec<(u64, u32)> {
        let mut out = [code[0]; 8];
        let n = inline_chain(&tc, addr, 1000, &mut out).unwrap();
        out[..n].iter().map(|c| (c.die, c.depth)).collect()
    };
    assert_eq!(chain(0x1012), vec![(o.i1 as u64, 1), (o.f as u64, 0)]);
    assert_eq!(chain(0x1025), vec![(o.i2 as u64, 1), (o.f as u64, 0)]);
    assert_eq!(chain(0x1030), vec![(o.f as u64, 0)]);
    assert_eq!(chain(0x1090), vec![(o.def as u64, 0)]);
    assert_eq!(chain(0x1040), vec![]);
    assert_eq!(chain(0xfff), vec![]);
    assert_eq!(function_at(&tc, 0x1027, 100).unwrap().map(|c| c.die), Some(o.f as u64));
    // A tiny scan budget finds less, never something wrong.
    let mut out = [code[0]; 8];
    assert_eq!(inline_chain(&tc, 0x1025, 1, &mut out), Ok(1));
    assert_eq!(out[0].die, o.i2 as u64);
}

#[test]
fn malformed_unit_does_not_stop_the_next() {
    let ab = abbrevs();
    let mut a = Asm::new();
    main_unit(&mut a);
    let second = a.len();
    // A unit whose first child uses an undefined abbreviation code.
    a.u32(0).u16(4).u32(0).u8(8);
    a.uleb(1).cstr("bad.c").u64(0x5000).u32(0x10);
    a.uleb(99).u8(0).u8(0);
    let len = (a.len() - second - 4) as u32;
    a.patch32(second, len);
    let third = a.len();
    main_unit(&mut a);
    let first = scan_with(&a.0, &ab, 0, 64, 64).unwrap();
    let e = scan_with(&a.0, &ab, second, 64, 64);
    assert_eq!(e, Err(Error::Dwarf(ldb_dwarf::Error::UnknownAbbrev)));
    let next = ldb_dwarf::unit::next_unit_offset(&a.0, second).unwrap();
    assert_eq!(next, third);
    let again = scan_with(&a.0, &ab, third, 64, 64).unwrap();
    assert_eq!(again.len(), first.len());

    // Every truncation of the section and every corrupted byte: no panic,
    // and the scan ends.
    let mut rng = Rng(0x1234_5678);
    for cut in 0..a.len() {
        let _ = scan_with(&a.0[..cut], &ab, 0, 64, 64);
    }
    for _ in 0..20_000 {
        let mut b = a.0.clone();
        let mut c = ab.clone();
        for _ in 0..1 + rng.below(4) {
            if rng.below(4) == 0 {
                let i = rng.below(c.len() as u64) as usize;
                c[i] = rng.next() as u8;
            } else {
                let i = rng.below(b.len() as u64) as usize;
                b[i] = rng.next() as u8;
            }
        }
        let _ = scan_with(&b, &c, 0, 16, 5);
    }
}

#[test]
fn unterminated_and_empty_units() {
    let ab = abbrevs();
    // A unit whose children list never ends: the scan stops at the unit end.
    let mut a = Asm::new();
    a.u32(0).u16(4).u32(0).u8(8);
    a.uleb(1).cstr("u.c").u64(0x1000).u32(0x10);
    a.uleb(2).cstr("f").u64(0x1000).u32(0x8);
    let len = (a.len() - 4) as u32;
    a.patch32(0, len);
    let rs = scan_with(&a.0, &ab, 0, 8, 8).unwrap();
    assert_eq!(rs.len(), 4);
    // A unit whose root is a null entry.
    let mut b = Asm::new();
    b.u32(0).u16(4).u32(0).u8(8).u8(0);
    let len = (b.len() - 4) as u32;
    b.patch32(0, len);
    let rs = scan_with(&b.0, &ab, 0, 8, 8).unwrap();
    assert_eq!(rs.len(), 1);
    match rs[0] {
        Record::Unit(u) => assert_eq!(u.flags, UF_EMPTY),
        _ => panic!(),
    }
}

/// A GNU DWARF 4 skeleton (`DW_AT_GNU_dwo_name`, no children) is a skeleton; the split
/// unit of its `.dwo` file carries the same attribute but has children: it is walked.
#[test]
fn gnu_split_unit_is_not_a_skeleton() {
    let mut a = Asm::new();
    let decl = |a: &mut Asm, code: u64, tag: u64, ch: bool, specs: &[(u64, u64)]| {
        a.uleb(code).uleb(tag).u8(ch as u8);
        for &(n, f) in specs {
            a.uleb(n).uleb(f);
        }
        a.u8(0).u8(0);
    };
    decl(&mut a, 1, DW_TAG_compile_unit, true, &[(DW_AT_GNU_dwo_name, DW_FORM_string), (DW_AT_GNU_dwo_id, DW_FORM_data8)]);
    decl(&mut a, 2, DW_TAG_subprogram, false, &[(DW_AT_name, DW_FORM_string), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    decl(&mut a, 3, DW_TAG_compile_unit, false, &[(DW_AT_GNU_dwo_name, DW_FORM_string), (DW_AT_GNU_dwo_id, DW_FORM_data8), (DW_AT_low_pc, DW_FORM_addr), (DW_AT_high_pc, DW_FORM_data4)]);
    a.u8(0);
    let ab = a.0;
    // The skeleton.
    let mut k = Asm::new();
    k.u32(0).u16(4).u32(0).u8(8);
    k.uleb(3).cstr("x.dwo").u64(0x1234).u64(0x1000).u32(0x40);
    let len = (k.len() - 4) as u32;
    k.patch32(0, len);
    let rs = scan_with(&k.0, &ab, 0, 8, 8).unwrap();
    match rs[0] {
        Record::Unit(u) => assert_eq!(u.flags & (UF_NEEDS_DWO | UF_HAS_DWO_ID), UF_NEEDS_DWO | UF_HAS_DWO_ID, "{u:?}"),
        _ => panic!("{rs:?}"),
    }
    assert!(!rs.iter().any(|r| matches!(r, Record::Entity(_))), "{rs:?}");
    // The split unit.
    let mut d = Asm::new();
    d.u32(0).u16(4).u32(0).u8(8);
    d.uleb(1).cstr("x.dwo").u64(0x1234);
    let f = d.len();
    d.uleb(2).cstr("f").u64(0x1000).u32(0x20);
    d.u8(0);
    let len = (d.len() - 4) as u32;
    d.patch32(0, len);
    let rs = scan_with(&d.0, &ab, 0, 8, 8).unwrap();
    match rs[0] {
        Record::Unit(u) => {
            assert_eq!(u.flags & UF_NEEDS_DWO, 0, "{u:?}");
            assert!(u.flags & UF_HAS_DWO_ID != 0 && u.dwo_id == 0x1234, "{u:?}");
        }
        _ => panic!("{rs:?}"),
    }
    let e = ent(&rs, f);
    assert!(e.class == CLASS_FUNCTION && e.low == 0x1000 && e.high == 0x1020, "{e:?}");
}

fn random_name(r: &mut Rng) -> NameRef {
    if r.below(3) == 0 {
        return NO_NAME;
    }
    NameRef { section: 1 + r.below(7) as u8, offset: r.next(), len: r.next() as u32 }
}

fn random_record(r: &mut Rng) -> Record {
    let lowhigh = |r: &mut Rng| {
        let a = r.next() >> 1;
        (a, a + 1 + r.below(1000))
    };
    match r.below(9) {
        0 => Record::Unit(UnitInfo {
            src: r.below(2) as u8,
            unit_type: r.next() as u8,
            version: 2 + r.below(4) as u16,
            address_size: [1, 2, 4, 8][r.below(4) as usize],
            offset: r.next() >> 2,
            end: (r.next() >> 2) + (1 << 62),
            stmt_list: r.next(),
            dwo_id: r.next(),
            language: r.next(),
            low_pc: r.next(),
            name: random_name(r),
            comp_dir: random_name(r),
            dwo_name: random_name(r),
            flags: r.below(UF_ALL as u64 + 1) as u32,
        }),
        1 => {
            let (low, high) = lowhigh(r);
            Record::UnitRange(UnitRange { source: 1 + r.below(2) as u8, src: r.below(2) as u8, low, high, unit: r.next() })
        }
        2 => {
            let (low, high) = lowhigh(r);
            Record::Entity(Entity {
                class: 1 + r.below(4) as u8,
                src: r.below(2) as u8,
                tag: r.next() as u16,
                flags: r.below(EF_ALL as u64 + 1) as u32,
                die: r.next(),
                unit: r.next(),
                scope: r.next(),
                spec: r.next(),
                spec_kind: r.below(6) as u8,
                origin: r.next(),
                origin_kind: r.below(6) as u8,
                decl_file: r.next(),
                decl_line: r.next(),
                low,
                high,
                address: r.next(),
                byte_size: r.next(),
                name: random_name(r),
                linkage: random_name(r),
            })
        }
        3 => {
            let (low, high) = lowhigh(r);
            Record::Inline(Inline {
                src: r.below(2) as u8,
                origin_kind: r.below(6) as u8,
                depth: 1 + r.below(100) as u32,
                flags: r.below(IF_ALL as u64 + 1) as u32,
                die: r.next(),
                unit: r.next(),
                func: r.next(),
                origin: r.next(),
                call_file: r.next(),
                call_line: r.next(),
                call_column: r.next(),
                low,
                high,
            })
        }
        4 => {
            let (low, high) = lowhigh(r);
            let die = r.next();
            if r.below(2) == 0 {
                Record::CodeRange(CodeRange { owner: OWNER_FUNCTION, src: r.below(2) as u8, depth: 0, low, high, die, func: die, unit: r.next() })
            } else {
                Record::CodeRange(CodeRange { owner: OWNER_INLINE, src: r.below(2) as u8, depth: 1 + r.below(50) as u32, low, high, die, func: r.next(), unit: r.next() })
            }
        }
        5 => Record::TypeSig(TypeSig { src: r.below(2) as u8, signature: r.next(), unit: r.next(), type_die: r.next() }),
        6 => Record::ElfSymbol(ElfSymbol {
            sym_type: r.below(16) as u8,
            bind: r.below(16) as u8,
            other: r.next() as u8,
            flags: r.below(2) as u8,
            shndx: r.next() as u16,
            address: r.next(),
            size: r.next(),
            name: if r.below(2) == 0 { NO_NAME } else { NameRef { section: SEC_STRTAB + r.below(2) as u8, offset: r.next(), len: r.next() as u32 } },
            index: r.next(),
        }),
        7 => {
            let (low, high) = lowhigh(r);
            Record::LineSeq(LineSeq { low, high, program: r.next(), start: r.next() })
        }
        _ => Record::Name(NameEntry { flags: 1 + r.below(7) as u8, target_kind: 1 + r.below(2) as u8, hash: r.next(), target: r.next() }),
    }
}

#[test]
fn serialisation_round_trips() {
    let mut r = Rng(0xdead_beef_1234);
    let mut buf = [0u8; 200];
    let mut decoded_ok = 0u64;
    for _ in 0..200_000 {
        let rec = random_record(&mut r);
        let kind = record_kind(rec);
        let n = encode(rec, &mut buf).unwrap();
        assert_eq!(n, record_size(kind));
        assert_eq!(buf[0], kind);
        assert_eq!(buf[1], FORMAT_VERSION);
        assert_eq!(decode(&buf[..n]), Ok(rec));
        // Too small a buffer is an error, not a partial write.
        assert_eq!(encode(rec, &mut buf[..n - 1]), Err(Error::BufferTooSmall));
        // Truncated input is an error.
        assert_eq!(decode(&buf[..n - 1 - r.below(n as u64 - 1) as usize]), Err(Error::BadRecord));
        // A corrupted byte decodes to an error or to some valid record, which
        // then re-encodes to exactly those bytes (nothing is silently
        // normalised).
        let mut c = buf;
        let i = r.below(n as u64) as usize;
        c[i] ^= 1 << r.below(8);
        if let Ok(d) = decode(&c[..n]) {
            decoded_ok += 1;
            let mut again = [0u8; 200];
            let m = encode(d, &mut again).unwrap();
            assert_eq!(&again[..m], &c[..n]);
        }
    }
    assert!(decoded_ok > 0);
    // Specific invalid encodings.
    let e = Record::CodeRange(CodeRange { owner: OWNER_FUNCTION, src: 0, depth: 0, low: 5, high: 9, die: 1, func: 1, unit: 0 });
    let n = encode(e, &mut buf).unwrap();
    let mut bad = buf;
    bad[1] = 2; // version
    assert_eq!(decode(&bad[..n]), Err(Error::BadRecord));
    let mut bad = buf;
    bad[8] = 9; // low == high
    assert_eq!(decode(&bad[..n]), Err(Error::BadRecord));
    let mut bad = buf;
    bad[32] = 2; // function range whose func is not itself
    assert_eq!(decode(&bad[..n]), Err(Error::BadRecord));
    assert_eq!(decode(&[]), Err(Error::BadRecord));
    assert_eq!(decode(&[0x77; 200]), Err(Error::BadRecord));
}

#[test]
fn lookups_on_corrupt_and_unsorted_tables() {
    let mut r = Rng(42);
    let mut code = Vec::new();
    for i in 0..500u64 {
        code.push(CodeRange { owner: OWNER_FUNCTION, src: 0, depth: 0, low: i * 100, high: i * 100 + 50, die: 1000 + i, func: 1000 + i, unit: 0 });
    }
    code.sort_by(|x, y| cmp_code_by_address(*x, *y).cmp(&0));
    let t = encode_table(&code, CODE_RANGE_SIZE, encode_code_range);
    for a in [0u64, 49, 50, 99, 100, 49_949, 49_950, 1 << 40] {
        let f = function_at(&t, a, 10).unwrap();
        let expect = if a % 100 < 50 && a < 50_000 { Some(1000 + a / 100) } else { None };
        assert_eq!(f.map(|c| c.die), expect, "{a}");
    }
    assert_eq!(table_count(&t[..t.len() - 1], CODE_RANGE_SIZE), Err(Error::BadTable));
    assert_eq!(function_at(&t[..t.len() - 1], 5, 10), Err(Error::BadTable));
    // Random corruption: never a panic; sortedness check either fails or the
    // bytes still decode.
    for _ in 0..5000 {
        let mut c = t.clone();
        for _ in 0..1 + r.below(8) {
            let i = r.below(c.len() as u64) as usize;
            c[i] = r.next() as u8;
        }
        let _ = is_sorted(&c, ORDER_CODE_BY_ADDRESS);
        let mut out = [code[0]; 4];
        let _ = inline_chain(&c, r.below(60_000), 50, &mut out);
        let _ = function_at(&c, r.below(60_000), 50);
        let _ = ranges_of(&c, 1000 + r.below(600));
    }
    // An unsorted table is reported.
    let mut c = code.clone();
    c.swap(3, 4);
    let tu = encode_table(&c, CODE_RANGE_SIZE, encode_code_range);
    assert_eq!(is_sorted(&tu, ORDER_CODE_BY_ADDRESS), Ok(false));
    // A table of the wrong kind is an error.
    assert_eq!(is_sorted(&t, ORDER_LINE_SEQ), Err(Error::BadTable).or(Err(Error::BadRecord)));
}

#[test]
fn aranges_walk() {
    // Two sets: 32-bit DWARF, address size 8 (header 12 bytes, padded to 16).
    let mut a = Asm::new();
    for (unit, ranges) in [(0x10u32, vec![(0x1000u64, 0x10u64), (0x2000, 0), (0x3000, 0x20)]), (0x80, vec![(0x4000, 8)])] {
        let start = a.len();
        a.u32(0).u16(2).u32(unit).u8(8).u8(0).u32(0);
        for (x, l) in ranges {
            a.u64(x).u64(l);
        }
        a.u64(0).u64(0);
        let len = (a.len() - start - 4) as u32;
        a.patch32(start, len);
    }
    let mut c = ldb_symbols::aranges::arange_start();
    let mut got = Vec::new();
    while let Some((r, n)) = ldb_symbols::aranges::next_arange(&a.0, c).unwrap() {
        got.push((r.low, r.high, r.unit));
        c = n;
    }
    assert_eq!(got, vec![(0x1000, 0x1010, 0x10), (0x3000, 0x3020, 0x10), (0x4000, 0x4008, 0x80)]);
    let mut rng = Rng(7);
    for _ in 0..20_000 {
        let mut b = a.0.clone();
        let i = rng.below(b.len() as u64) as usize;
        b[i] = rng.next() as u8;
        let mut c = ldb_symbols::aranges::arange_start();
        for _ in 0..1000 {
            match ldb_symbols::aranges::next_arange(&b, c) {
                Ok(Some((_, n))) => c = n,
                _ => break,
            }
        }
    }
}

#[test]
fn stack_frame_default() {
    let f: Frame = ROOT_FRAME;
    assert_eq!(f.scope, 0);
}
