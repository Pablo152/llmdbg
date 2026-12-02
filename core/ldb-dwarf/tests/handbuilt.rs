//! Hand-built sections: every form, every list entry kind, the header
//! variants, and malformed inputs with the error each must give.

// DWARF constants keep the standard spelling, also in patterns.
#![allow(non_upper_case_globals)]

mod common;

use common::Asm;
use ldb_dwarf::abbrev::{decl_at, find_linear, index_table, scan_table, spec_at, specs_end};
use ldb_dwarf::consts::*;
use ldb_dwarf::form::{skip_value, value_at};
use ldb_dwarf::lists::*;
use ldb_dwarf::tables::*;
use ldb_dwarf::unit::{initial_length_at, next_unit_offset, type_unit_header_at, unit_header_at};
use ldb_dwarf::{Abbrevs, AttrValue, Encoding, Error, Unit, UnitBases};

const ENC5: Encoding = Encoding {
    version: 5,
    offset_size: 4,
    address_size: 8,
};

/// A unit: initial length (32- or 64-bit), then `header_rest` and `body`.
fn unit(offset64: bool, header_rest: &[u8], body: &[u8]) -> Vec<u8> {
    let mut a = Asm::new();
    let n = (header_rest.len() + body.len()) as u64;
    if offset64 {
        a.u32(0xffff_ffff).u64(n);
    } else {
        a.u32(n as u32);
    }
    a.bytes(header_rest).bytes(body);
    a.0
}

fn v5_header(unit_type: u8, addr_size: u8, abbrev_off: u64, offset64: bool, extra: &[u8]) -> Vec<u8> {
    let mut a = Asm::new();
    a.u16(5).u8(unit_type).u8(addr_size);
    if offset64 {
        a.u64(abbrev_off);
    } else {
        a.u32(abbrev_off as u32);
    }
    a.bytes(extra);
    a.0
}

#[test]
fn unit_headers() {
    // v5 compile, 32-bit.
    let u = unit(false, &v5_header(DW_UT_compile, 8, 0x10, false, &[]), &[1, 0]);
    let h = unit_header_at(&u, 0).unwrap();
    assert_eq!((h.version, h.unit_type, h.address_size, h.offset_size), (5, DW_UT_compile, 8, 4));
    assert_eq!((h.abbrev_offset, h.entries_off, h.end), (0x10, 12, u.len()));
    assert!(!h.has_dwo_id && !h.is_type_unit() && !h.is_skeleton() && !h.is_split());

    // v5 skeleton, 64-bit.
    let mut extra = Asm::new();
    extra.u64(0x1122_3344_5566_7788);
    let u = unit(true, &v5_header(DW_UT_skeleton, 8, 0, true, &extra.0), &[0]);
    let h = unit_header_at(&u, 0).unwrap();
    assert_eq!(h.offset_size, 8);
    assert!(h.has_dwo_id && h.is_skeleton());
    assert_eq!(h.dwo_id, 0x1122_3344_5566_7788);
    assert_eq!(h.entries_off, 12 + 2 + 1 + 1 + 8 + 8);

    // v5 split type unit.
    let mut extra = Asm::new();
    extra.u64(0xabcd).u32(0x1e);
    let u = unit(false, &v5_header(DW_UT_split_type, 8, 0, false, &extra.0), &[0]);
    let h = unit_header_at(&u, 0).unwrap();
    assert!(h.is_type_unit() && h.is_split());
    assert_eq!((h.type_signature, h.type_offset), (0xabcd, 0x1e));
    let b = UnitBases::for_unit(h);
    assert_eq!((b.str_offsets_base, b.rnglists_base, b.loclists_base), (8, 12, 12));

    // v4 compile and v4 .debug_types.
    let mut hd = Asm::new();
    hd.u16(4).u32(0x20).u8(8);
    let u = unit(false, &hd.0, &[0]);
    let h = unit_header_at(&u, 0).unwrap();
    assert_eq!((h.version, h.unit_type, h.abbrev_offset, h.entries_off), (4, DW_UT_compile, 0x20, 11));
    let mut hd = Asm::new();
    hd.u16(4).u32(0).u8(8).u64(0x99).u32(0x17);
    let u = unit(false, &hd.0, &[0]);
    let h = type_unit_header_at(&u, 0).unwrap();
    assert_eq!((h.unit_type, h.type_signature, h.type_offset, h.entries_off), (DW_UT_type, 0x99, 0x17, 23));

    // Two units back to back.
    let mut two = unit(false, &v5_header(DW_UT_compile, 8, 0, false, &[]), &[0]);
    let second = two.len();
    two.extend(unit(false, &v5_header(DW_UT_partial, 4, 0, false, &[]), &[0]));
    assert_eq!(next_unit_offset(&two, 0), Ok(second));
    assert_eq!(unit_header_at(&two, second).unwrap().address_size, 4);
    assert_eq!(next_unit_offset(&two, second), Ok(two.len()));
}

#[test]
fn unit_header_errors() {
    // Reserved initial length.
    let mut a = Asm::new();
    a.u32(0xffff_fff0).bytes(&[0; 16]);
    assert_eq!(initial_length_at(&a.0, 0), Err(Error::BadInitialLength));
    // Length past the section.
    let mut a = Asm::new();
    a.u32(100).bytes(&[5, 0, 1, 8]);
    assert_eq!(unit_header_at(&a.0, 0), Err(Error::Truncated));
    // 64-bit length that does not fit.
    let mut a = Asm::new();
    a.u32(0xffff_ffff).u64(u64::MAX);
    assert!(unit_header_at(&a.0, 0).is_err());
    // Bad version, unit type, address size.
    let mut u = unit(false, &v5_header(DW_UT_compile, 8, 0, false, &[]), &[0]);
    u[4] = 6;
    assert_eq!(unit_header_at(&u, 0), Err(Error::UnsupportedVersion));
    let u = unit(false, &v5_header(0x80, 8, 0, false, &[]), &[0]);
    assert_eq!(unit_header_at(&u, 0), Err(Error::UnsupportedUnitType));
    // ... but the unit can still be skipped.
    assert_eq!(next_unit_offset(&u, 0), Ok(u.len()));
    let u = unit(false, &v5_header(DW_UT_compile, 3, 0, false, &[]), &[0]);
    assert_eq!(unit_header_at(&u, 0), Err(Error::UnsupportedAddressSize));
    // A skeleton header cut short by its own length.
    let u = unit(false, &v5_header(DW_UT_skeleton, 8, 0, false, &[1, 2, 3]), &[]);
    assert_eq!(unit_header_at(&u, 0), Err(Error::Truncated));
    // Offsets past the end, including usize::MAX.
    assert_eq!(unit_header_at(&u, u.len()), Err(Error::Truncated));
    assert!(unit_header_at(&u, usize::MAX).is_err());
    assert!(unit_header_at(&[], 0).is_err());
    // v5 in .debug_types is not allowed.
    let u = unit(false, &v5_header(DW_UT_type, 8, 0, false, &[0; 12]), &[0]);
    assert_eq!(type_unit_header_at(&u, 0), Err(Error::UnsupportedVersion));
    // A zero-length unit still advances.
    let z = [0u8, 0, 0, 0];
    assert_eq!(next_unit_offset(&z, 0), Ok(4));
}

/// Abbreviation table: code 1 (compile_unit, children: name/strp,
/// low_pc/addr), code 2 (base_type, no children: name/string,
/// byte_size/implicit_const 4), code 5 (variable: sibling ref4).
fn abbrev_table() -> Vec<u8> {
    let mut a = Asm::new();
    a.uleb(1).uleb(DW_TAG_compile_unit).u8(1);
    a.uleb(DW_AT_name).uleb(DW_FORM_strp).uleb(DW_AT_low_pc).uleb(DW_FORM_addr).uleb(0).uleb(0);
    a.uleb(2).uleb(DW_TAG_base_type).u8(0);
    a.uleb(DW_AT_name)
        .uleb(DW_FORM_string)
        .uleb(DW_AT_byte_size)
        .uleb(DW_FORM_implicit_const)
        .sleb(4)
        .uleb(0)
        .uleb(0);
    a.uleb(5).uleb(DW_TAG_variable).u8(1);
    a.uleb(DW_AT_sibling).uleb(DW_FORM_ref4).uleb(0).uleb(0);
    a.uleb(0);
    a.0
}

#[test]
fn abbreviations() {
    let t = abbrev_table();
    let info = scan_table(&t, 0).unwrap();
    assert_eq!((info.count, info.max_code, info.sequential, info.end), (3, 5, false, t.len()));
    let d1 = decl_at(&t, 0).unwrap().unwrap();
    assert_eq!((d1.code, d1.tag, d1.has_children), (1, DW_TAG_compile_unit, true));
    let s = spec_at(&t, d1.specs_off).unwrap().unwrap();
    assert_eq!((s.name, s.form), (DW_AT_name, DW_FORM_strp));
    let d2_off = specs_end(&t, d1.specs_off).unwrap();
    let d2 = decl_at(&t, d2_off).unwrap().unwrap();
    assert_eq!(d2.code, 2);
    let s = spec_at(&t, spec_at(&t, d2.specs_off).unwrap().unwrap().next).unwrap().unwrap();
    assert_eq!((s.form, s.implicit_const), (DW_FORM_implicit_const, 4));
    assert_eq!(find_linear(&t, 0, 5).unwrap().tag, DW_TAG_variable);
    assert_eq!(find_linear(&t, 0, 3), Err(Error::UnknownAbbrev));

    // Indexed lookup: complete index.
    let mut slots = vec![123usize; 6];
    assert_eq!(index_table(&t, 0, &mut slots), Ok(true));
    assert_eq!(slots[0], 0);
    assert_eq!(slots[3], 0);
    let ab = Abbrevs::indexed(&t, 0, &slots, true);
    assert_eq!(ab.lookup(2).unwrap(), d2);
    assert_eq!(ab.lookup(3), Err(Error::UnknownAbbrev));
    assert_eq!(ab.lookup(5).unwrap().tag, DW_TAG_variable);
    assert_eq!(ab.lookup(1 << 40), Err(Error::UnknownAbbrev));
    // Incomplete index (codes beyond it): falls back to the scan.
    let mut small = vec![0usize; 3];
    assert_eq!(index_table(&t, 0, &mut small), Ok(false));
    let ab = Abbrevs::indexed(&t, 0, &small, false);
    assert_eq!(ab.lookup(5).unwrap().tag, DW_TAG_variable);
    assert_eq!(ab.lookup(2).unwrap(), d2);
    // No index at all.
    let ab = Abbrevs::unindexed(&t, 0);
    assert_eq!(ab.lookup(5).unwrap().tag, DW_TAG_variable);
    // A corrupt slot is caught.
    let bad = vec![0usize, 2, 0, 0, 0, 0];
    let ab = Abbrevs::indexed(&t, 0, &bad, true);
    assert!(ab.lookup(1).is_err());
    // A sequential table.
    let mut s = Asm::new();
    s.uleb(1).uleb(DW_TAG_member).u8(0).uleb(0).uleb(0);
    s.uleb(2).uleb(DW_TAG_member).u8(0).uleb(0).uleb(0).uleb(0);
    assert!(scan_table(&s.0, 0).unwrap().sequential);
}

#[test]
fn abbreviation_errors() {
    // Children byte other than 0 or 1.
    let mut a = Asm::new();
    a.uleb(1).uleb(DW_TAG_member).u8(2).uleb(0).uleb(0).uleb(0);
    assert_eq!(decl_at(&a.0, 0), Err(Error::BadAbbrev));
    assert_eq!(scan_table(&a.0, 0), Err(Error::BadAbbrev));
    // Missing table terminator and missing spec terminator.
    let mut a = Asm::new();
    a.uleb(1).uleb(DW_TAG_member).u8(0).uleb(0).uleb(0);
    assert_eq!(scan_table(&a.0, 0), Err(Error::Truncated));
    let mut a = Asm::new();
    a.uleb(1).uleb(DW_TAG_member).u8(0).uleb(DW_AT_name).uleb(DW_FORM_string);
    assert_eq!(scan_table(&a.0, 0), Err(Error::Truncated));
    let mut slots = vec![0usize; 4];
    assert_eq!(index_table(&a.0, 0, &mut slots), Err(Error::Truncated));
    // Overlong LEB128.
    let a = [0xffu8; 12];
    assert_eq!(decl_at(&a, 0), Err(Error::LebOverflow));
    // Offsets out of range.
    assert!(decl_at(&a, 12).is_err());
    assert!(decl_at(&a, usize::MAX).is_err());
    assert!(scan_table(&[], 0).is_err());
    // Duplicate codes: the first wins, in both lookups.
    let mut a = Asm::new();
    a.uleb(1).uleb(DW_TAG_member).u8(0).uleb(0).uleb(0);
    a.uleb(1).uleb(DW_TAG_variable).u8(0).uleb(0).uleb(0).uleb(0);
    let mut slots = vec![0usize; 2];
    assert_eq!(index_table(&a.0, 0, &mut slots), Ok(true));
    assert_eq!(Abbrevs::indexed(&a.0, 0, &slots, true).lookup(1).unwrap().tag, DW_TAG_member);
    assert_eq!(find_linear(&a.0, 0, 1).unwrap().tag, DW_TAG_member);
}

/// Every form, with its encoding and the value it must decode to.
fn all_forms(enc: Encoding) -> Vec<(u64, Vec<u8>, AttrValue)> {
    let os = enc.offset_size;
    let off = |v: u64| -> Vec<u8> {
        if os == 8 {
            v.to_le_bytes().to_vec()
        } else {
            (v as u32).to_le_bytes().to_vec()
        }
    };
    let uleb = |v: u64| {
        let mut a = Asm::new();
        a.uleb(v);
        a.0
    };
    // Each block value's offset is filled in by the caller.
    let mut v: Vec<(u64, Vec<u8>, AttrValue)> = vec![
        (DW_FORM_addr, 0x401000u64.to_le_bytes().to_vec(), AttrValue::Addr(0x401000)),
        (DW_FORM_block2, vec![2, 0, 0xaa, 0xbb], AttrValue::Block(2, 2)),
        (DW_FORM_block4, vec![1, 0, 0, 0, 0xcc], AttrValue::Block(4, 1)),
        (DW_FORM_data2, vec![0x34, 0x12], AttrValue::Udata(0x1234)),
        (DW_FORM_data4, vec![0x78, 0x56, 0x34, 0x12], AttrValue::Udata(0x1234_5678)),
        (DW_FORM_data8, u64::MAX.to_le_bytes().to_vec(), AttrValue::Udata(u64::MAX)),
        (DW_FORM_string, b"hi\0".to_vec(), AttrValue::InlineString(0, 2)),
        (DW_FORM_block, vec![3, 1, 2, 3], AttrValue::Block(1, 3)),
        (DW_FORM_block1, vec![0], AttrValue::Block(1, 0)),
        (DW_FORM_data1, vec![0xfe], AttrValue::Udata(0xfe)),
        (DW_FORM_flag, vec![1], AttrValue::Flag(true)),
        (DW_FORM_sdata, vec![0x7f], AttrValue::Sdata(-1)),
        (DW_FORM_strp, off(0x10), AttrValue::Strp(0x10)),
        (DW_FORM_udata, vec![0xe5, 0x8e, 0x26], AttrValue::Udata(624485)),
        (DW_FORM_ref_addr, off(0x44), AttrValue::InfoRef(0x44)),
        (DW_FORM_ref1, vec![0x11], AttrValue::UnitRef(0x11)),
        (DW_FORM_ref2, vec![0x22, 0], AttrValue::UnitRef(0x22)),
        (DW_FORM_ref4, vec![0x33, 0, 0, 0], AttrValue::UnitRef(0x33)),
        (DW_FORM_ref8, 0x44u64.to_le_bytes().to_vec(), AttrValue::UnitRef(0x44)),
        (DW_FORM_ref_udata, vec![0x55], AttrValue::UnitRef(0x55)),
        (DW_FORM_sec_offset, off(0x66), AttrValue::SecOffset(0x66)),
        (DW_FORM_exprloc, vec![2, 0x91, 0x7c], AttrValue::Exprloc(1, 2)),
        (DW_FORM_flag_present, vec![], AttrValue::Flag(true)),
        (DW_FORM_strx, uleb(300), AttrValue::StrIndex(300)),
        (DW_FORM_addrx, uleb(7), AttrValue::AddrIndex(7)),
        (DW_FORM_ref_sup4, vec![1, 0, 0, 0], AttrValue::SupRef(1)),
        (DW_FORM_strp_sup, off(9), AttrValue::StrpSup(9)),
        (DW_FORM_data16, (1..=16).collect(), AttrValue::Data16(0x0807_0605_0403_0201, 0x100f_0e0d_0c0b_0a09)),
        (DW_FORM_line_strp, off(0x20), AttrValue::LineStrp(0x20)),
        (DW_FORM_ref_sig8, 0xfeedu64.to_le_bytes().to_vec(), AttrValue::Sig8(0xfeed)),
        (DW_FORM_implicit_const, vec![], AttrValue::Sdata(-42)),
        (DW_FORM_loclistx, uleb(3), AttrValue::LoclistIndex(3)),
        (DW_FORM_rnglistx, uleb(4), AttrValue::RnglistIndex(4)),
        (DW_FORM_ref_sup8, 2u64.to_le_bytes().to_vec(), AttrValue::SupRef(2)),
        (DW_FORM_strx1, vec![1], AttrValue::StrIndex(1)),
        (DW_FORM_strx2, vec![2, 1], AttrValue::StrIndex(0x102)),
        (DW_FORM_strx3, vec![3, 2, 1], AttrValue::StrIndex(0x10203)),
        (DW_FORM_strx4, vec![4, 3, 2, 1], AttrValue::StrIndex(0x1020304)),
        (DW_FORM_addrx1, vec![1], AttrValue::AddrIndex(1)),
        (DW_FORM_addrx2, vec![2, 1], AttrValue::AddrIndex(0x102)),
        (DW_FORM_addrx3, vec![3, 2, 1], AttrValue::AddrIndex(0x10203)),
        (DW_FORM_addrx4, vec![4, 3, 2, 1], AttrValue::AddrIndex(0x1020304)),
        (DW_FORM_GNU_addr_index, uleb(8), AttrValue::AddrIndex(8)),
        (DW_FORM_GNU_str_index, uleb(9), AttrValue::StrIndex(9)),
        (DW_FORM_GNU_ref_alt, off(0x77), AttrValue::SupRef(0x77)),
        (DW_FORM_GNU_strp_alt, off(0x88), AttrValue::StrpSup(0x88)),
        (DW_FORM_LLVM_addrx_offset, vec![5, 0x10, 0, 0, 0], AttrValue::AddrIndexOffset(5, 0x10)),
    ];
    // An indirect form: udata given in the entry.
    let mut ind = uleb(DW_FORM_udata);
    ind.extend(uleb(1000));
    v.push((DW_FORM_indirect, ind, AttrValue::Udata(1000)));
    v
}

/// Shifts block, exprloc and string offsets in `v` by `base`.
fn at(v: AttrValue, base: usize) -> AttrValue {
    match v {
        AttrValue::Block(o, n) => AttrValue::Block(o + base, n),
        AttrValue::Exprloc(o, n) => AttrValue::Exprloc(o + base, n),
        AttrValue::InlineString(o, n) => AttrValue::InlineString(o + base, n),
        x => x,
    }
}

#[test]
fn every_form_decodes_and_skips() {
    for enc in [
        ENC5,
        Encoding {
            version: 5,
            offset_size: 8,
            address_size: 8,
        },
    ] {
        for (form, bytes, want) in all_forms(enc) {
            // At offset 3 after some junk, followed by junk.
            let mut buf = vec![0xee; 3];
            buf.extend(&bytes);
            buf.extend([0xee; 4]);
            let (v, next) = value_at(&buf, 3, form, -42, enc).unwrap();
            assert_eq!(v, at(want, 3), "form {form:#x}");
            assert_eq!(next, 3 + bytes.len(), "length of form {form:#x}");
            assert_eq!(skip_value(&buf, 3, form, enc), Ok(3 + bytes.len()));
            // Every truncation fails cleanly.
            for cut in 0..bytes.len() {
                let short = &buf[..3 + cut];
                let r = value_at(short, 3, form, 0, enc);
                assert!(r.is_err(), "form {form:#x} truncated to {cut} bytes decoded {r:?}");
            }
        }
    }
    // DWARF 2 ref_addr is address-sized.
    let enc2 = Encoding {
        version: 2,
        offset_size: 4,
        address_size: 8,
    };
    assert_eq!(skip_value(&[0; 8], 0, DW_FORM_ref_addr, enc2), Ok(8));
    // Errors.
    assert_eq!(value_at(&[0; 8], 0, 0x7777, 0, ENC5), Err(Error::UnknownForm));
    assert_eq!(value_at(&[0; 8], 0, 0, 0, ENC5), Err(Error::UnknownForm));
    assert_eq!(value_at(&[DW_FORM_indirect as u8, 0], 0, DW_FORM_indirect, 0, ENC5), Err(Error::BadIndirectForm));
    assert_eq!(value_at(&[DW_FORM_implicit_const as u8], 0, DW_FORM_indirect, 0, ENC5), Err(Error::BadIndirectForm));
    // A block whose length runs past the end, with a huge LEB128 length.
    let mut a = Asm::new();
    a.uleb(u64::MAX).u8(0);
    assert!(value_at(&a.0, 0, DW_FORM_block, 0, ENC5).is_err());
    assert!(value_at(&a.0, 0, DW_FORM_exprloc, 0, ENC5).is_err());
    assert_eq!(value_at(b"abc", 0, DW_FORM_string, 0, ENC5), Err(Error::Truncated));
    assert!(value_at(&[0; 4], usize::MAX, DW_FORM_data1, 0, ENC5).is_err());
    let bad_addr = Encoding {
        version: 5,
        offset_size: 4,
        address_size: 5,
    };
    assert!(value_at(&[0; 8], 0, DW_FORM_addr, 0, bad_addr).is_err());
}

/// A .debug_info with one v5 unit: compile_unit (strp name, low_pc) with
/// children: base_type "int", variable with a sibling reference, its child
/// base_type, null, then base_type, null.
struct Built {
    info: Vec<u8>,
    abbrev: Vec<u8>,
    offs: Vec<usize>,
}

fn build_unit(sibling_target: Option<u32>) -> Built {
    let abbrev = abbrev_table();
    let hdr = v5_header(DW_UT_compile, 8, 0, false, &[]);
    // Entries start at 12.
    let mut b = Asm::new();
    let base = 12;
    let mut offs = Vec::new();
    offs.push(base + b.len()); // 0: cu
    b.uleb(1).u32(0x10).u64(0x40_0000);
    offs.push(base + b.len()); // 1: int
    b.uleb(2).cstr("int");
    offs.push(base + b.len()); // 2: variable
    let sib_pos = b.len() + 1;
    b.uleb(5).u32(0);
    offs.push(base + b.len()); // 3: child
    b.uleb(2).cstr("c");
    offs.push(base + b.len()); // 4: null
    b.u8(0);
    offs.push(base + b.len()); // 5: sibling of variable
    b.uleb(2).cstr("long");
    offs.push(base + b.len()); // 6: null ending cu children
    b.u8(0);
    let target = sibling_target.unwrap_or(offs[5] as u32);
    b.patch32(sib_pos, target);
    let info = unit(false, &hdr, &b.0);
    offs.push(info.len());
    Built { info, abbrev, offs }
}

#[test]
fn entries_attributes_and_siblings() {
    let bu = build_unit(None);
    let h = unit_header_at(&bu.info, 0).unwrap();
    let mut slots = vec![0usize; 8];
    let complete = index_table(&bu.abbrev, 0, &mut slots).unwrap();
    let u = Unit::new(&bu.info, h, Abbrevs::indexed(&bu.abbrev, 0, &slots, complete)).unwrap();
    let root = u.root().unwrap();
    assert_eq!((root.offset, root.tag, root.has_children), (bu.offs[0], DW_TAG_compile_unit, true));
    let c = u.attrs(root);
    let (a, c) = u.next_attr(c).unwrap().unwrap();
    assert_eq!((a.name, a.form, a.value), (DW_AT_name, DW_FORM_strp, AttrValue::Strp(0x10)));
    let (a, c) = u.next_attr(c).unwrap().unwrap();
    assert_eq!(a.value, AttrValue::Addr(0x40_0000));
    assert_eq!(u.next_attr(c).unwrap(), None);
    assert_eq!(u.attrs_end(root), Ok(bu.offs[1]));
    assert_eq!(u.first_child(root), Ok(Some(bu.offs[1])));
    // Linear walk.
    let mut off = h.entries_off;
    let mut tags = Vec::new();
    while off < h.end {
        let d = u.die_at(off).unwrap();
        tags.push(d.tag);
        off = u.attrs_end(d).unwrap();
    }
    assert_eq!(tags, [DW_TAG_compile_unit, DW_TAG_base_type, DW_TAG_variable, DW_TAG_base_type, 0, DW_TAG_base_type, 0]);
    // Siblings: int -> variable -> (via DW_AT_sibling) long -> null.
    let int = u.die_at(bu.offs[1]).unwrap();
    assert_eq!(u.sibling(int), Ok(bu.offs[2]));
    let var = u.die_at(bu.offs[2]).unwrap();
    assert_eq!(u.sibling(var), Ok(bu.offs[5]));
    assert_eq!(u.attr(var, DW_AT_sibling).unwrap().unwrap().value, AttrValue::UnitRef(bu.offs[5] as u64));
    assert_eq!(u.attr(var, DW_AT_name), Ok(None));
    let long = u.die_at(bu.offs[5]).unwrap();
    assert_eq!(u.sibling(long), Ok(bu.offs[6]));
    let null = u.die_at(bu.offs[6]).unwrap();
    assert!(null.is_null());
    assert_eq!(u.next_attr(u.attrs(null)), Ok(None));
    assert_eq!(u.attrs_end(null), Ok(bu.offs[6] + 1));
    assert_eq!(u.sibling(null), Ok(bu.offs[6] + 1));
    assert_eq!(u.first_child(null), Ok(None));
    assert_eq!(u.attr(null, DW_AT_name), Ok(None));
    assert_eq!(u.sibling(root), Ok(h.end));
    // Implicit const.
    let (a, _) = u.next_attr(u.next_attr(u.attrs(int)).unwrap().unwrap().1).unwrap().unwrap();
    assert_eq!((a.name, a.value), (DW_AT_byte_size, AttrValue::Sdata(4)));
    // Offsets outside the unit's entries.
    assert_eq!(u.die_at(0), Err(Error::BadOffset));
    assert_eq!(u.die_at(h.end), Err(Error::BadOffset));
    assert_eq!(u.die_at(usize::MAX), Err(Error::BadOffset));
}

#[test]
fn bad_sibling_falls_back_to_skipping() {
    // A sibling pointing backwards, to itself, or outside the unit is
    // ignored and the subtree is skipped instead.
    for target in [0u32, 12, 0x7fff_ffff] {
        let mut bu = build_unit(Some(target));
        if target == 12 {
            // Point at the variable itself.
            let t = bu.offs[2] as u32;
            bu = build_unit(Some(t));
        }
        let h = unit_header_at(&bu.info, 0).unwrap();
        let u = Unit::new(&bu.info, h, Abbrevs::unindexed(&bu.abbrev, 0)).unwrap();
        let var = u.die_at(bu.offs[2]).unwrap();
        assert_eq!(u.sibling(var), Ok(bu.offs[5]), "target {target:#x}");
    }
}

#[test]
fn unterminated_children_end_at_unit_end() {
    // Drop the two null entries: the subtree runs to the end of the unit.
    let abbrev = abbrev_table();
    let mut b = Asm::new();
    b.uleb(1).u32(0).u64(0);
    b.uleb(5).u32(0);
    b.uleb(2).cstr("x");
    let info = unit(false, &v5_header(DW_UT_compile, 8, 0, false, &[]), &b.0);
    let h = unit_header_at(&info, 0).unwrap();
    let u = Unit::new(&info, h, Abbrevs::unindexed(&abbrev, 0)).unwrap();
    let root = u.root().unwrap();
    assert_eq!(u.sibling(root), Ok(info.len()));
    // A truncated attribute value inside the subtree is an error, not a hang.
    let mut cut = info.clone();
    cut.truncate(info.len() - 1);
    cut[0] -= 1;
    let h = unit_header_at(&cut, 0).unwrap();
    let u = Unit::new(&cut, h, Abbrevs::unindexed(&abbrev, 0)).unwrap();
    let root = u.root().unwrap();
    assert!(u.sibling(root).is_err());
    // An unknown abbreviation code.
    let mut b = Asm::new();
    b.uleb(9);
    let info = unit(false, &v5_header(DW_UT_compile, 8, 0, false, &[]), &b.0);
    let h = unit_header_at(&info, 0).unwrap();
    let u = Unit::new(&info, h, Abbrevs::unindexed(&abbrev, 0)).unwrap();
    assert_eq!(u.root(), Err(Error::UnknownAbbrev));
}

#[test]
fn strings_and_indexed_values() {
    let mut str_sec = Asm::new();
    str_sec.cstr("zero").cstr("one").cstr("");
    let s = &str_sec.0;
    assert_eq!(string_at(s, 0), Ok(&b"zero"[..]));
    assert_eq!(string_at(s, 5), Ok(&b"one"[..]));
    assert_eq!(string_at(s, 9), Ok(&b""[..]));
    assert_eq!(string_at(s, 10), Err(Error::BadString));
    assert_eq!(string_at(s, u64::MAX), Err(Error::BadString));
    assert_eq!(string_at(b"abc", 0), Err(Error::BadString));

    // .debug_str_offsets v5 contribution: header (8 bytes), entries 0, 5.
    let mut so = Asm::new();
    so.u32(12).u16(5).u16(0).u32(0).u32(5);
    let hd = str_offsets_header_at(&so.0, 0).unwrap();
    assert_eq!((hd.base, hd.end, hd.offset_size), (8, 16, 4));
    assert_eq!(str_offset(&so.0, 4, 8, 1), Ok(5));
    assert_eq!(str_offset(&so.0, 4, 8, 2), Err(Error::BadOffset));
    assert_eq!(str_offset(&so.0, 4, 8, u64::MAX), Err(Error::BadOffset));
    assert_eq!(str_offset(&so.0, 4, u64::MAX, 0), Err(Error::BadOffset));

    // .debug_addr v5: header (8 bytes), two addresses.
    let mut ad = Asm::new();
    ad.u32(20).u16(5).u8(8).u8(0).u64(0x1000).u64(0x2000);
    let hd = addr_header_at(&ad.0, 0).unwrap();
    assert_eq!((hd.base, hd.address_size), (8, 8));
    assert_eq!(address(&ad.0, 8, 8, 1), Ok(0x2000));
    assert_eq!(address(&ad.0, 8, 8, 2), Err(Error::BadOffset));
    assert_eq!(address(&ad.0, 7, 8, 0), Err(Error::UnsupportedAddressSize));
    let mut bad = ad.clone();
    bad.0[7] = 1;
    assert_eq!(addr_header_at(&bad.0, 0), Err(Error::UnsupportedSegmentSelector));

    let secs = Sections {
        info: b"\0inline\0",
        abbrev: &[],
        str: s,
        line_str: b"line\0",
        str_offsets: &so.0,
        addr: &ad.0,
        rnglists: &[],
        ranges: &[],
        loclists: &[],
        loc: &[],
        sup_str: b"\0sup\0",
    };
    let r = |v| attr_string(secs, ENC5, 8, v);
    assert_eq!(r(AttrValue::InlineString(1, 6)), Ok(Some(&b"inline"[..])));
    assert_eq!(r(AttrValue::Strp(5)), Ok(Some(&b"one"[..])));
    assert_eq!(r(AttrValue::LineStrp(0)), Ok(Some(&b"line"[..])));
    assert_eq!(r(AttrValue::StrpSup(1)), Ok(Some(&b"sup"[..])));
    assert_eq!(r(AttrValue::StrIndex(1)), Ok(Some(&b"one"[..])));
    assert_eq!(r(AttrValue::StrIndex(9)), Err(Error::BadOffset));
    assert_eq!(r(AttrValue::Udata(1)), Ok(None));
    assert!(r(AttrValue::InlineString(5, 100)).is_err());
    let a = |v| attr_address(&ad.0, ENC5, 8, v);
    assert_eq!(a(AttrValue::Addr(5)), Ok(Some(5)));
    assert_eq!(a(AttrValue::AddrIndex(0)), Ok(Some(0x1000)));
    assert_eq!(a(AttrValue::AddrIndexOffset(1, 0x10)), Ok(Some(0x2010)));
    assert_eq!(a(AttrValue::Strp(0)), Ok(None));
}

#[test]
fn bases_and_skeletons() {
    // Skeleton: v5 skeleton unit with addr_base 8, low_pc addrx 1,
    // rnglists_base 12.
    let mut ab = Asm::new();
    ab.uleb(1).uleb(DW_TAG_skeleton_unit).u8(0);
    ab.uleb(DW_AT_low_pc).uleb(DW_FORM_addrx).uleb(DW_AT_addr_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_rnglists_base).uleb(DW_FORM_sec_offset).uleb(DW_AT_str_offsets_base).uleb(DW_FORM_sec_offset);
    ab.uleb(0).uleb(0).uleb(0);
    let mut body = Asm::new();
    body.uleb(1).uleb(1).u32(8).u32(12).u32(8);
    let mut extra = Asm::new();
    extra.u64(0xd00d);
    let info = unit(false, &v5_header(DW_UT_skeleton, 8, 0, false, &extra.0), &body.0);
    let mut ad = Asm::new();
    ad.u32(20).u16(5).u8(8).u8(0).u64(0x1000).u64(0x2000);
    let h = unit_header_at(&info, 0).unwrap();
    let u = Unit::new(&info, h, Abbrevs::unindexed(&ab.0, 0)).unwrap();
    let sk = u.bases(&ad.0).unwrap();
    assert!(sk.has_dwo_id && sk.has_addr_base && !sk.base_address_pending);
    assert_eq!((sk.dwo_id, sk.addr_base, sk.base_address, sk.rnglists_base), (0xd00d, 8, 0x2000, 12));
    // Without .debug_addr the base address stays pending.
    let pend = u.bases(&[]).unwrap();
    assert!(pend.base_address_pending);

    // Split unit: low_pc addrx 0, no addr_base of its own.
    let mut ab = Asm::new();
    ab.uleb(1).uleb(DW_TAG_compile_unit).u8(0);
    ab.uleb(DW_AT_low_pc).uleb(DW_FORM_addrx).uleb(0).uleb(0).uleb(0);
    let mut body = Asm::new();
    body.uleb(1).uleb(0);
    let info = unit(false, &v5_header(DW_UT_split_compile, 8, 0, false, &extra.0), &body.0);
    let h = unit_header_at(&info, 0).unwrap();
    let u = Unit::new(&info, h, Abbrevs::unindexed(&ab.0, 0)).unwrap();
    let sp = u.bases(&ad.0).unwrap();
    assert!(sp.base_address_pending && !sp.has_addr_base);
    assert_eq!((sp.str_offsets_base, sp.rnglists_base, sp.dwo_id), (8, 12, 0xd00d));
    let full = sp.with_skeleton(sk, &ad.0, 8).unwrap();
    assert!(!full.base_address_pending);
    assert_eq!((full.addr_base, full.base_address), (8, 0x1000));
    assert_eq!(sp.with_skeleton(sk, &[], 8), Err(Error::BadOffset));

    // GNU v4 skeleton: DW_AT_GNU_dwo_id, GNU_addr_base, GNU_ranges_base.
    let mut ab = Asm::new();
    ab.uleb(1).uleb(DW_TAG_compile_unit).u8(0);
    ab.uleb(DW_AT_GNU_dwo_id).uleb(DW_FORM_data8).uleb(DW_AT_GNU_addr_base).uleb(DW_FORM_sec_offset);
    ab.uleb(DW_AT_GNU_ranges_base).uleb(DW_FORM_sec_offset).uleb(DW_AT_low_pc).uleb(DW_FORM_addr);
    ab.uleb(0).uleb(0).uleb(0);
    let mut hd = Asm::new();
    hd.u16(4).u32(0).u8(8);
    let mut body = Asm::new();
    body.uleb(1).u64(0xbeef).u32(0x10).u32(0x20).u64(0x5000);
    let info = unit(false, &hd.0, &body.0);
    let h = unit_header_at(&info, 0).unwrap();
    let u = Unit::new(&info, h, Abbrevs::unindexed(&ab.0, 0)).unwrap();
    let g = u.bases(&[]).unwrap();
    assert!(g.has_dwo_id);
    assert_eq!((g.dwo_id, g.addr_base, g.gnu_ranges_base, g.base_address), (0xbeef, 0x10, 0x20, 0x5000));
}

fn ctx(format: ListFormat, addr: &[u8]) -> ListContext<'_> {
    ListContext {
        format,
        address_size: 8,
        addr,
        addr_base: 8,
    }
}

fn ranges(sec: &[u8], c: ListContext, off: usize, base: u64) -> Result<Vec<(u64, u64)>, Error> {
    let mut cur = ListCursor { off, base };
    let mut v = Vec::new();
    while let Some((r, next)) = next_range(sec, c, cur)? {
        assert!(next.off > cur.off);
        v.push((r.begin, r.end));
        cur = next;
    }
    Ok(v)
}

fn locations(sec: &[u8], c: ListContext, off: usize, base: u64) -> Result<Vec<(u64, u64, usize, bool)>, Error> {
    let mut cur = ListCursor { off, base };
    let mut v = Vec::new();
    while let Some((l, next)) = next_location(sec, c, cur)? {
        assert!(next.off > cur.off);
        v.push((l.begin, l.end, l.expr_len, l.is_default));
        cur = next;
    }
    Ok(v)
}

#[test]
fn range_lists() {
    let mut ad = Asm::new();
    ad.u32(36).u16(5).u8(8).u8(0).u64(0x1000).u64(0x2000).u64(0x3000);
    // .debug_rnglists table with 1 offset; the list uses every entry kind.
    let mut r = Asm::new();
    r.u32(0).u16(5).u8(8).u8(0).u32(1).u32(4);
    r.u8(DW_RLE_base_addressx).uleb(0);
    r.u8(DW_RLE_offset_pair).uleb(0x10).uleb(0x20);
    r.u8(DW_RLE_startx_endx).uleb(1).uleb(2);
    r.u8(DW_RLE_startx_length).uleb(1).uleb(5);
    r.u8(DW_RLE_base_address).u64(0x9000);
    r.u8(DW_RLE_offset_pair).uleb(1).uleb(2);
    r.u8(DW_RLE_start_end).u64(0x50).u64(0x60);
    r.u8(DW_RLE_start_length).u64(0x70).uleb(0);
    r.u8(DW_RLE_end_of_list);
    let len = r.len() as u32 - 4;
    r.patch32(0, len);
    let h = list_table_header_at(&r.0, 0).unwrap();
    assert_eq!((h.base, h.lists_off, h.offset_entry_count, h.end), (12, 16, 1, r.len()));
    let off = list_offset(&r.0, 4, h.base as u64, 0).unwrap();
    assert_eq!(off, 16);
    let got = ranges(&r.0, ctx(ListFormat::V5, &ad.0), off as usize, 0).unwrap();
    assert_eq!(
        got,
        [(0x1010, 0x1020), (0x2000, 0x3000), (0x2000, 0x2005), (0x9001, 0x9002), (0x50, 0x60), (0x70, 0x70)]
    );
    // Missing .debug_addr: the index entry fails.
    assert_eq!(ranges(&r.0, ctx(ListFormat::V5, &[]), 16, 0), Err(Error::BadOffset));
    // Raw decoding agrees.
    let (e, n) = rnglist_entry_at(&r.0, 16, 8).unwrap();
    assert_eq!((e, n), (RangeListEntry::BaseAddressx(0), 18));
    // Unterminated list, unknown kind, offset past the end.
    let cut = &r.0[..r.len() - 1];
    assert_eq!(ranges(cut, ctx(ListFormat::V5, &ad.0), 16, 0), Err(Error::Truncated));
    assert_eq!(ranges(&[0x08], ctx(ListFormat::V5, &ad.0), 0, 0), Err(Error::UnknownListEntry));
    assert_eq!(ranges(&r.0, ctx(ListFormat::V5, &ad.0), r.len() + 5, 0), Err(Error::Truncated));
    // Overflowing offset pair.
    let mut o = Asm::new();
    o.u8(DW_RLE_offset_pair).uleb(u64::MAX).uleb(1).u8(0);
    assert_eq!(ranges(&o.0, ctx(ListFormat::V5, &ad.0), 0, 5), Err(Error::ValueTooLarge));
    // Endless base address entries still end with the section.
    let mut b = Asm::new();
    for _ in 0..100 {
        b.u8(DW_RLE_base_address).u64(1);
    }
    assert_eq!(ranges(&b.0, ctx(ListFormat::V5, &ad.0), 0, 0), Err(Error::Truncated));

    // v4 .debug_ranges: base selection, pairs, end.
    let mut v4 = Asm::new();
    v4.u64(0x10).u64(0x20).u64(u64::MAX).u64(0x8000).u64(1).u64(2).u64(0).u64(0);
    let got = ranges(&v4.0, ctx(ListFormat::V4, &[]), 0, 0x100).unwrap();
    assert_eq!(got, [(0x110, 0x120), (0x8001, 0x8002)]);
    assert_eq!(range_v4_entry_at(&v4.0, 48, 8), Ok((RangeListEntry::EndOfList, 64)));
    // 4-byte addresses: the base selection marker is 0xffffffff.
    let mut v4s = Asm::new();
    v4s.u32(u32::MAX).u32(0x100).u32(1).u32(3).u32(0).u32(0);
    let c4 = ListContext {
        format: ListFormat::V4,
        address_size: 4,
        addr: &[],
        addr_base: 0,
    };
    assert_eq!(ranges(&v4s.0, c4, 0, 0).unwrap(), [(0x101, 0x103)]);
    assert_eq!(ranges(&v4.0[..60], ctx(ListFormat::V4, &[]), 0, 0x100), Err(Error::Truncated));

    // List table header errors.
    let mut bad = r.clone();
    bad.0[4] = 4;
    assert_eq!(list_table_header_at(&bad.0, 0), Err(Error::UnsupportedVersion));
    let mut bad = r.clone();
    bad.patch32(8, u32::MAX);
    assert_eq!(list_table_header_at(&bad.0, 0), Err(Error::Truncated));
    // Index 1 reads the list's first bytes as an offset: in bounds, so Ok.
    assert!(list_offset(&r.0, 4, 12, 1).is_ok());
    assert_eq!(list_offset(&r.0, 4, 12, 1 << 40), Err(Error::BadOffset));
}

#[test]
fn location_lists() {
    let mut ad = Asm::new();
    ad.u32(28).u16(5).u8(8).u8(0).u64(0x1000).u64(0x2000);
    let mut l = Asm::new();
    l.u8(DW_LLE_base_addressx).uleb(0);
    l.u8(DW_LLE_offset_pair).uleb(0).uleb(4).uleb(1).u8(0x50);
    l.u8(DW_LLE_startx_endx).uleb(0).uleb(1).uleb(2).bytes(&[0x91, 0x00]);
    l.u8(DW_LLE_startx_length).uleb(1).uleb(8).uleb(0);
    l.u8(DW_LLE_GNU_view_pair).uleb(1).uleb(2);
    l.u8(DW_LLE_default_location).uleb(1).u8(0x30);
    l.u8(DW_LLE_base_address).u64(0x7000);
    l.u8(DW_LLE_offset_pair).uleb(1).uleb(2).uleb(0);
    l.u8(DW_LLE_start_end).u64(5).u64(6).uleb(0);
    l.u8(DW_LLE_start_length).u64(9).uleb(1).uleb(0);
    l.u8(DW_LLE_end_of_list);
    let got = locations(&l.0, ctx(ListFormat::V5, &ad.0), 0, 0).unwrap();
    assert_eq!(
        got,
        [
            (0x1000, 0x1004, 1, false),
            (0x1000, 0x2000, 2, false),
            (0x2000, 0x2008, 0, false),
            (0, u64::MAX, 1, true),
            (0x7001, 0x7002, 0, false),
            (5, 6, 0, false),
            (9, 10, 0, false),
        ]
    );
    let (e, _) = loclist_entry_at(&l.0, 2, 8, false).unwrap();
    assert_eq!(e, LocListEntry::OffsetPair(0, 4, 6, 1));
    assert_eq!(locations(&l.0[..l.len() - 1], ctx(ListFormat::V5, &ad.0), 0, 0), Err(Error::Truncated));
    assert_eq!(locations(&[0x0a], ctx(ListFormat::V5, &ad.0), 0, 0), Err(Error::UnknownListEntry));
    // An expression longer than the section.
    let mut x = Asm::new();
    x.u8(DW_LLE_default_location).uleb(1000).u8(0);
    assert_eq!(locations(&x.0, ctx(ListFormat::V5, &ad.0), 0, 0), Err(Error::Truncated));

    // v4 .debug_loc.
    let mut v4 = Asm::new();
    v4.u64(0x10).u64(0x20).u16(1).u8(0x50);
    v4.u64(u64::MAX).u64(0x9000);
    v4.u64(0).u64(4).u16(0);
    v4.u64(0).u64(0);
    let got = locations(&v4.0, ctx(ListFormat::V4, &[]), 0, 0x100).unwrap();
    assert_eq!(got, [(0x110, 0x120, 1, false), (0x9000, 0x9004, 0, false)]);
    let (e, n) = loc_v4_entry_at(&v4.0, 0, 8).unwrap();
    assert_eq!((e, n), (LocListEntry::OffsetPair(0x10, 0x20, 18, 1), 19));

    // GCC's split DWARF 4 .debug_loc.dwo: 4-byte length, 2-byte expression
    // length.
    let mut g = Asm::new();
    g.u8(DW_LLE_startx_length).uleb(1).u32(0x30).u16(1).u8(0x55);
    g.u8(DW_LLE_end_of_list);
    let got = locations(&g.0, ctx(ListFormat::GnuDwo, &ad.0), 0, 0).unwrap();
    assert_eq!(got, [(0x2000, 0x2030, 1, false)]);
}

#[test]
fn list_and_table_helpers() {
    assert_eq!(small_header_size(4), 8);
    assert_eq!(small_header_size(8), 16);
    assert_eq!(list_header_size(4), 12);
    assert_eq!(list_header_size(8), 20);
    assert_eq!(entries_between(8, 24, 8), 2);
    assert_eq!(entries_between(24, 8, 8), 0);
    assert_eq!(entries_between(0, 8, 0), 0);
    assert_eq!(section_offset(&[0; 4], 4), Ok(4));
    assert_eq!(section_offset(&[0; 4], 5), Err(Error::BadOffset));
    assert!(section_offset(&[0; 4], u64::MAX).is_err());
    assert_eq!(ldb_dwarf::read_uint(&[1, 2, 3], 0, 3), Ok(0x030201));
    assert_eq!(ldb_dwarf::read_uint(&[1, 2, 3], 0, 5), Err(Error::UnsupportedAddressSize));
    assert_eq!(ldb_dwarf::max_address(4), 0xffff_ffff);
    assert_eq!(ldb_dwarf::max_address(2), 0xffff);
    assert_eq!(ldb_dwarf::max_address(1), 0xff);
}
