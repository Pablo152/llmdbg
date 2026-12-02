//! Hand-assembled line programs, well-formed and malformed.

mod common;

use common::*;
use ldb_line::consts::*;
use ldb_line::{next_unit_offset, unit_bounds, Error, LineProgram, Registers, StrRef};

fn parse(u: &[u8]) -> LineProgram<'_> {
    LineProgram::parse(u, 0, &[], &[]).expect("parses")
}

fn row(address: u64, line: u64, column: u64, file: u64) -> Registers {
    Registers {
        address,
        line,
        column,
        file,
        ..Registers::initial(true)
    }
}

fn name<'a>(p: LineProgram<'a>, s: StrRef) -> &'a [u8] {
    p.string(s).unwrap().unwrap()
}

/// A typical DWARF 4 program with two sequences.
fn v4_program() -> Vec<u8> {
    let mut v = Vec::new();
    set_address(&mut v, 0x1000);
    advance_line(&mut v, 9); // line 10
    std_op(&mut v, DW_LNS_SET_COLUMN, &[5]);
    std_op(&mut v, DW_LNS_SET_PROLOGUE_END, &[]);
    std_op(&mut v, DW_LNS_COPY, &[]); // row 0x1000 10:5 prologue_end
    special(&mut v, 4, 1); // row 0x1004 11:5
    std_op(&mut v, DW_LNS_SET_FILE, &[2]);
    ext(&mut v, DW_LNE_SET_DISCRIMINATOR, &[3]);
    std_op(&mut v, DW_LNS_NEGATE_STMT, &[]);
    special(&mut v, 2, -2); // row 0x1006 9:5 file 2 discr 3 !is_stmt
    std_op(&mut v, DW_LNS_ADVANCE_PC, &[10]);
    end_sequence(&mut v); // row 0x1010 end
    set_address(&mut v, 0x2000);
    std_op(&mut v, DW_LNS_CONST_ADD_PC, &[]); // +17
    v.push(DW_LNS_FIXED_ADVANCE_PC);
    v.extend_from_slice(&3u16.to_le_bytes()); // 0x2014
    std_op(&mut v, DW_LNS_SET_BASIC_BLOCK, &[]);
    std_op(&mut v, DW_LNS_SET_EPILOGUE_BEGIN, &[]);
    std_op(&mut v, DW_LNS_SET_ISA, &[7]);
    std_op(&mut v, DW_LNS_COPY, &[]); // row 0x2014 1:0 bb eb isa 7
    std_op(&mut v, DW_LNS_COPY, &[]); // row 0x2014, flags cleared
    std_op(&mut v, DW_LNS_ADVANCE_PC, &[0x0c]);
    end_sequence(&mut v); // 0x2020
    v
}

fn v4_unit(version: u16, dwarf64: bool) -> Vec<u8> {
    let mut h = Hdr::new(version);
    h.dwarf64 = dwarf64;
    let tables = v4_tables(
        &["/usr/include", "src"],
        &[("a.c", 2, 0, 0), ("stdio.h", 1, 0x1234, 999)],
    );
    unit(&h, &tables, &v4_program())
}

fn expected_v4_rows() -> Vec<Registers> {
    let mut r0 = row(0x1000, 10, 5, 1);
    r0.prologue_end = true;
    let r1 = row(0x1004, 11, 5, 1);
    let mut r2 = row(0x1006, 9, 5, 2);
    r2.discriminator = 3;
    r2.is_stmt = false;
    let mut r3 = row(0x1010, 9, 5, 2);
    r3.is_stmt = false;
    r3.end_sequence = true;
    let mut r4 = row(0x2014, 1, 0, 1);
    r4.basic_block = true;
    r4.epilogue_begin = true;
    r4.isa = 7;
    let mut r5 = row(0x2014, 1, 0, 1);
    r5.isa = 7;
    let mut r6 = r5;
    r6.address = 0x2020;
    r6.end_sequence = true;
    vec![r0, r1, r2, r3, r4, r5, r6]
}

#[test]
fn v2_to_v4_rows_and_tables() {
    for version in [2u16, 3, 4] {
        for dwarf64 in [false, true] {
            let u = v4_unit(version, dwarf64);
            let p = parse(&u);
            let h = p.header();
            assert_eq!(h.version, version);
            assert_eq!(h.offset_size, if dwarf64 { 8 } else { 4 });
            assert_eq!(h.directory_count, 2);
            assert_eq!(h.file_count, 2);
            assert_eq!(h.opcode_base, 13);
            assert_eq!(p.next_unit_offset(), u.len());
            let (rows, err) = run(p, 1000);
            assert_eq!(err, None);
            assert_eq!(
                rows,
                expected_v4_rows(),
                "version {version} dwarf64 {dwarf64}"
            );

            assert_eq!(p.directory(0).unwrap(), None);
            let d1 = p.directory(1).unwrap().unwrap();
            assert_eq!(name(p, d1.path), b"/usr/include");
            assert_eq!(name(p, p.directory(2).unwrap().unwrap().path), b"src");
            assert_eq!(p.directory(3), Err(Error::IndexOutOfRange));
            assert_eq!(p.directory_at(2), Err(Error::IndexOutOfRange));
            assert_eq!(p.file(0), Err(Error::IndexOutOfRange));
            let f1 = p.file(1).unwrap();
            assert_eq!(name(p, f1.path), b"a.c");
            assert_eq!(f1.directory_index, 2);
            let f2 = p.file(2).unwrap();
            assert_eq!(name(p, f2.path), b"stdio.h");
            assert_eq!((f2.timestamp, f2.size, f2.md5), (0x1234, 999, None));
            assert_eq!(p.file_at(1).unwrap(), f2);
            assert_eq!(p.file(3), Err(Error::IndexOutOfRange));
            assert_eq!(p.standard_opcode_length(DW_LNS_ADVANCE_PC), Some(1));
            assert_eq!(p.standard_opcode_length(13), None);
            assert_eq!(p.standard_opcode_length(0), None);
        }
    }
}

#[test]
fn find_row_semantics() {
    let u = v4_unit(4, false);
    let p = parse(&u);
    let (rows, _) = run(p, 1000);
    let at = |a| p.find_row(a).unwrap().map(|r| (r.address, r.line));
    assert_eq!(at(0xfff), None);
    assert_eq!(at(0x1000), Some((0x1000, 10)));
    assert_eq!(at(0x1003), Some((0x1000, 10)));
    assert_eq!(at(0x1004), Some((0x1004, 11)));
    assert_eq!(at(0x100f), Some((0x1006, 9)));
    assert_eq!(at(0x1010), None); // end of sequence is exclusive
    assert_eq!(at(0x2013), None);
    // Two rows at 0x2014: the last one wins.
    let r = p.find_row(0x2014).unwrap().unwrap();
    assert!(!r.basic_block);
    assert_eq!(at(0x201f), Some((0x2014, 1)));
    assert_eq!(at(0x2020), None);
    for a in 0xff0..0x2030 {
        assert_eq!(p.find_row(a).unwrap(), find_row_slow(&rows, a), "{a:#x}");
    }
}

#[test]
fn define_file() {
    let mut prog = Vec::new();
    let mut entry = Vec::new();
    cstr(&mut entry, "gen.c");
    uleb(&mut entry, 1);
    uleb(&mut entry, 5);
    uleb(&mut entry, 6);
    ext(&mut prog, DW_LNE_DEFINE_FILE, &entry);
    std_op(&mut prog, DW_LNS_SET_FILE, &[2]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    end_sequence(&mut prog);
    let u = unit(&Hdr::new(3), &v4_tables(&["d"], &[("a.c", 1, 0, 0)]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(err, None);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].file, 2);
    let f = p.file(2).unwrap();
    assert_eq!(name(p, f.path), b"gen.c");
    assert_eq!((f.directory_index, f.timestamp, f.size), (1, 5, 6));
    assert_eq!(p.file(3), Err(Error::IndexOutOfRange));
    // In DWARF 5 opcode 3 is not define_file and is skipped.
    let mut h = Hdr::new(5);
    h.address_size = 8;
    let tables = [
        v5_list(&[(DW_LNCT_PATH, DW_FORM_STRING)], 1, b"d\0"),
        v5_list(&[(DW_LNCT_PATH, DW_FORM_STRING)], 1, b"a.c\0"),
    ]
    .concat();
    let u = unit(&h, &tables, &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!((rows.len(), err), (2, None));
    assert_eq!(p.file(2), Err(Error::IndexOutOfRange));
}

#[test]
fn v5_forms_and_strings() {
    for dwarf64 in [false, true] {
        let line_str = b"\0/work\0main.c\0".to_vec();
        let strs = b"xx\0inc\0hdr.h\0".to_vec();
        let off = |s: u64| -> Vec<u8> {
            if dwarf64 {
                s.to_le_bytes().to_vec()
            } else {
                (s as u32).to_le_bytes().to_vec()
            }
        };
        let dir_fmt = [(DW_LNCT_PATH, DW_FORM_LINE_STRP)];
        let mut dirs = off(1); // "/work"
        dirs.extend(off(3)); // "inc" in .debug_str
        let file_fmt = [
            (DW_LNCT_PATH, DW_FORM_LINE_STRP),
            (DW_LNCT_DIRECTORY_INDEX, DW_FORM_UDATA),
            (DW_LNCT_MD5, DW_FORM_DATA16),
            (DW_LNCT_SIZE, DW_FORM_DATA4),
            (DW_LNCT_TIMESTAMP, DW_FORM_BLOCK),
            (0x2001, DW_FORM_STRING), // LLVM_source: skipped
        ];
        let mut files = Vec::new();
        let md5: Vec<u8> = (0..16).collect();
        // file 0: main.c
        files.extend(off(7));
        uleb(&mut files, 0);
        files.extend(&md5);
        files.extend(1234u32.to_le_bytes());
        files.extend([2, 0xaa, 0xbb]);
        cstr(&mut files, "int main;");
        // file 1: path in .debug_line_str, then the same layout
        files.extend(off(1));
        uleb(&mut files, 1);
        files.extend([0xff; 16]);
        files.extend(7u32.to_le_bytes());
        files.extend([0]);
        cstr(&mut files, "");
        let tables = [v5_list(&dir_fmt, 2, &dirs), v5_list(&file_fmt, 2, &files)].concat();
        let mut prog = Vec::new();
        set_address(&mut prog, 0x40);
        special(&mut prog, 0, 0);
        end_sequence(&mut prog);
        let mut h = Hdr::new(5);
        h.dwarf64 = dwarf64;
        let u = unit(&h, &tables, &prog);
        let p = LineProgram::parse(&u, 0, &line_str, &strs).unwrap();
        let hd = p.header();
        assert_eq!(
            (
                hd.version,
                hd.address_size,
                hd.directory_count,
                hd.file_count
            ),
            (5, 8, 2, 2)
        );
        assert_eq!(name(p, p.directory(0).unwrap().unwrap().path), b"/work");
        // Offset 3 in .debug_line_str is inside "/work".
        assert_eq!(name(p, p.directory(1).unwrap().unwrap().path), b"ork");
        let f0 = p.file(0).unwrap();
        assert_eq!(name(p, f0.path), b"main.c");
        assert_eq!(p.md5(f0).unwrap().unwrap(), &md5[..]);
        assert_eq!((f0.directory_index, f0.size, f0.timestamp), (0, 1234, 0));
        let f1 = p.file(1).unwrap();
        assert_eq!(name(p, f1.path), b"/work");
        assert_eq!(f1.directory_index, 1);
        assert_eq!(p.md5(f1).unwrap().unwrap(), &[0xff; 16][..]);
        assert_eq!(p.file(2), Err(Error::IndexOutOfRange));
        let (rows, err) = run(p, 100);
        assert_eq!(err, None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].file, 1);
        assert_eq!(rows[0].address, 0x40);

        // strp, strx forms and a string with an offset past the section.
        let fmt = [(DW_LNCT_PATH, DW_FORM_STRP)];
        let tables = [
            v5_list(&fmt, 2, &[off(3), off(100)].concat()),
            v5_list(
                &[
                    (DW_LNCT_PATH, DW_FORM_STRX1),
                    (DW_LNCT_DIRECTORY_INDEX, DW_FORM_DATA2),
                ],
                1,
                &[9, 1, 0],
            ),
        ]
        .concat();
        let u = unit(&h, &tables, &prog);
        let p = LineProgram::parse(&u, 0, &line_str, &strs).unwrap();
        assert_eq!(name(p, p.directory(0).unwrap().unwrap().path), b"inc");
        let d1 = p.directory(1).unwrap().unwrap();
        assert_eq!(p.string(d1.path), Err(Error::BadString));
        let f0 = p.file(0).unwrap();
        assert_eq!(f0.path, StrRef::Strx(9));
        assert_eq!(p.string(f0.path), Ok(None));
        assert_eq!(f0.directory_index, 1);
        assert_eq!(p.md5(f0), Ok(None));
    }
}

#[test]
fn v5_strx_forms() {
    let fmt = [
        (DW_LNCT_PATH, DW_FORM_STRX),
        (0x10, DW_FORM_STRX2),
        (0x11, DW_FORM_STRX3),
        (0x12, DW_FORM_STRX4),
        (DW_LNCT_SIZE, DW_FORM_DATA8),
        (DW_LNCT_TIMESTAMP, DW_FORM_SDATA),
        (0x13, DW_FORM_BLOCK1),
        (0x14, DW_FORM_BLOCK2),
        (0x15, DW_FORM_BLOCK4),
        (DW_LNCT_DIRECTORY_INDEX, DW_FORM_DATA1),
    ];
    let mut e = Vec::new();
    uleb(&mut e, 300);
    e.extend([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    e.extend(0x1122334455667788u64.to_le_bytes());
    sleb(&mut e, -2);
    e.extend([1, 0xaa, 1, 0, 0xbb, 1, 0, 0, 0, 0xcc, 4]);
    let tables = [v5_list(&fmt, 1, &e), v5_list(&fmt, 1, &e)].concat();
    let u = unit(&Hdr::new(5), &tables, &[]);
    let p = parse(&u);
    let d = p.directory_at(0).unwrap();
    assert_eq!(d.path, StrRef::Strx(300));
    assert_eq!(
        (d.size, d.timestamp, d.directory_index),
        (0x1122334455667788, (-2i64) as u64, 4)
    );
    assert_eq!(p.file_at(0).unwrap(), d);
    let (rows, err) = run(p, 10);
    assert!(rows.is_empty() && err.is_none());
}

#[test]
fn unknown_standard_opcode_and_small_opcode_base() {
    // opcode_base 15: opcodes 13 (2 operands) and 14 (0 operands) are
    // unknown standard opcodes.
    let mut h = Hdr::new(3);
    h.opcode_base = 15;
    h.std_lengths = [&STD_LENGTHS[..], &[2, 0]].concat();
    let mut prog = Vec::new();
    set_address(&mut prog, 0x10);
    std_op(&mut prog, 13, &[0x12345, 7]);
    std_op(&mut prog, 14, &[]);
    prog.push(15); // smallest special opcode: line -5
    end_sequence(&mut prog);
    let u = unit(&h, &v4_tables(&[], &[("a", 0, 0, 0)]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(err, None);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].address, rows[0].line), (0x10, (1i64 - 5) as u64));

    // opcode_base 10 (DWARF 2): opcodes 10..12 are special.
    let mut h = Hdr::new(2);
    h.opcode_base = 10;
    // Opcode 10 is special: adjusted 0, line += -5; then address += 1, line += 1.
    let prog = vec![10, 10 + 14 + 6];
    let u = unit(&h, &v4_tables(&[], &[]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(err, None);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[1].address, rows[1].line), (1, (1i64 - 4) as u64));

    // opcode_base 1 and 0: no standard opcodes, everything non-zero is special.
    for base in [0u8, 1] {
        let mut h = Hdr::new(4);
        h.opcode_base = base;
        let u = unit(&h, &v4_tables(&[], &[]), &[1, 2, 255]);
        let p = parse(&u);
        let (rows, err) = run(p, 100);
        assert_eq!(err, None, "base {base}");
        assert_eq!(rows.len(), 3);
        assert_eq!(p.standard_opcode_length(1), None);
    }
}

#[test]
fn line_range_zero() {
    let mut h = Hdr::new(4);
    h.line_range = 0;
    let mut prog = Vec::new();
    set_address(&mut prog, 0x10);
    advance_line(&mut prog, 5);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    let ok_len = prog.len();
    std_op(&mut prog, DW_LNS_CONST_ADD_PC, &[]);
    let u = unit(&h, &v4_tables(&[], &[]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(rows.len(), 1);
    assert_eq!(err, Some(Error::BadLineRange));
    let mut prog = prog[..ok_len].to_vec();
    prog.push(20);
    let u = unit(&h, &v4_tables(&[], &[]), &prog);
    let (_, err) = run(parse(&u), 100);
    assert_eq!(err, Some(Error::BadLineRange));
    assert_eq!(parse(&u).find_row(0x10), Err(Error::BadLineRange));
}

#[test]
fn vliw_and_min_inst_length() {
    let mut h = Hdr::new(4);
    h.max_ops = 3;
    h.min_inst = 8;
    let mut prog = Vec::new();
    set_address(&mut prog, 0x100);
    std_op(&mut prog, DW_LNS_ADVANCE_PC, &[2]); // op_index 2
    std_op(&mut prog, DW_LNS_COPY, &[]);
    std_op(&mut prog, DW_LNS_ADVANCE_PC, &[2]); // 4 ops: address +8, op_index 1
    std_op(&mut prog, DW_LNS_COPY, &[]);
    std_op(&mut prog, DW_LNS_ADVANCE_PC, &[u64::MAX]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    special(&mut prog, 5, 0); // 5 ops
    v_fixed(&mut prog, 4);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    let u = unit(&h, &v4_tables(&[], &[]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(err, None);
    let got: Vec<(u64, u64)> = rows.iter().map(|r| (r.address, r.op_index)).collect();
    // u64::MAX = 3 * 6148914691236517205 + 0; 1 + 0 = 1 -> op_index 1.
    let a3 = 0x108u64.wrapping_add(8u64.wrapping_mul(6148914691236517205));
    // 1 + 5 = 6 ops: +2 instructions, op_index 0.
    let a4 = a3.wrapping_add(16);
    assert_eq!(
        got,
        vec![(0x100, 2), (0x108, 1), (a3, 1), (a4, 0), (a4 + 4, 0)]
    );

    // max_ops 0 is treated as 1.
    let mut h = Hdr::new(4);
    h.max_ops = 0;
    h.min_inst = 4;
    let u = unit(
        &h,
        &v4_tables(&[], &[]),
        &[DW_LNS_ADVANCE_PC, 3, DW_LNS_COPY],
    );
    let (rows, _) = run(parse(&u), 10);
    assert_eq!((rows[0].address, rows[0].op_index), (12, 0));
}

fn v_fixed(v: &mut Vec<u8>, x: u16) {
    v.push(DW_LNS_FIXED_ADVANCE_PC);
    v.extend_from_slice(&x.to_le_bytes());
}

#[test]
fn address_and_line_wrap() {
    let mut prog = Vec::new();
    set_address(&mut prog, u64::MAX - 1);
    special(&mut prog, 3, 0);
    advance_line(&mut prog, -3);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    v_fixed(&mut prog, 0xffff);
    advance_line(&mut prog, i64::MIN);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    end_sequence(&mut prog);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &prog);
    let p = parse(&u);
    let (rows, err) = run(p, 100);
    assert_eq!(err, None);
    assert_eq!(rows[0].address, 1);
    assert_eq!(rows[1].line, u64::MAX - 1);
    assert_eq!(rows[2].address, 0x10000);
    assert_eq!(rows[2].line, (u64::MAX - 1).wrapping_add(i64::MIN as u64));
    assert!(p.find_row(5).unwrap().is_some());
}

#[test]
fn extended_opcodes() {
    let mut prog = Vec::new();
    // set_address with 1, 2, 4 and 3 byte operands.
    ext(&mut prog, DW_LNE_SET_ADDRESS, &[0x12]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    ext(&mut prog, DW_LNE_SET_ADDRESS, &[0x34, 0x12]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    ext(&mut prog, DW_LNE_SET_ADDRESS, &[1, 2, 3]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    // Unknown extended opcode, and a zero-length one: skipped.
    ext(&mut prog, 0x80, &[1, 2, 3, 4, 5]);
    prog.extend([0, 0]);
    // set_discriminator with trailing padding inside its length.
    ext(&mut prog, DW_LNE_SET_DISCRIMINATOR, &[5, 0xee, 0xee]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    let good = prog.len();
    // A 9-byte set_address operand.
    ext(&mut prog, DW_LNE_SET_ADDRESS, &[0; 9]);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &prog);
    let (rows, err) = run(parse(&u), 100);
    let a: Vec<u64> = rows.iter().map(|r| r.address).collect();
    assert_eq!(a, vec![0x12, 0x1234, 0x030201, 0x030201, 0x030201]);
    assert_eq!(rows[3].discriminator, 5);
    assert_eq!(rows[4].discriminator, 0);
    assert_eq!(err, Some(Error::BadExtendedOpcode));
    // An empty set_address operand.
    let mut p2 = prog[..good].to_vec();
    ext(&mut p2, DW_LNE_SET_ADDRESS, &[]);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &p2);
    assert_eq!(run(parse(&u), 100).1, Some(Error::BadExtendedOpcode));
    // An extended opcode whose length runs past the unit.
    let mut p3 = prog[..good].to_vec();
    p3.extend([0, 0x7f, DW_LNE_SET_DISCRIMINATOR, 1]);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &p3);
    assert_eq!(run(parse(&u), 100).1, Some(Error::Truncated));
    // A huge length.
    let mut p4 = prog[..good].to_vec();
    p4.push(0);
    uleb(&mut p4, u64::MAX);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &p4);
    assert_eq!(run(parse(&u), 100).1, Some(Error::Truncated));
    // A LEB128 operand that does not fit in 64 bits.
    let mut p5 = prog[..good].to_vec();
    p5.push(DW_LNS_ADVANCE_PC);
    p5.extend([0xff; 10]);
    p5.push(0x01);
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &p5);
    assert_eq!(run(parse(&u), 100).1, Some(Error::Leb128Overflow));
    // Truncated operands at the end of the unit.
    for tail in [
        &[DW_LNS_ADVANCE_PC][..],
        &[DW_LNS_FIXED_ADVANCE_PC, 1],
        &[0],
        &[0, 0x80],
    ] {
        let mut p6 = prog[..good].to_vec();
        p6.extend(tail);
        let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &p6);
        assert_eq!(run(parse(&u), 100).1, Some(Error::Truncated), "{tail:?}");
    }
}

#[test]
fn step_out_of_range() {
    let u = unit(&Hdr::new(4), &v4_tables(&[], &[]), &[1]);
    let p = parse(&u);
    let r = p.initial_registers();
    assert_eq!(p.step(r, u.len()).unwrap_err(), Error::Truncated);
    assert_eq!(p.step(r, usize::MAX).unwrap_err(), Error::Truncated);
    assert_eq!(p.define_file_at(usize::MAX), Err(Error::Truncated));
}

#[test]
fn several_units() {
    let mut sec = v4_unit(4, false);
    let second = sec.len();
    sec.extend(v4_unit(3, true));
    let third = sec.len();
    let mut h = Hdr::new(5);
    h.dwarf64 = true;
    sec.extend(unit(
        &h,
        &[v5_list(&[], 0, &[]), v5_list(&[], 0, &[])].concat(),
        &v4_program(),
    ));
    let end = sec.len();
    sec.extend([0xaa; 3]); // trailing garbage

    let mut offs = vec![];
    let mut off = 0;
    while off < end {
        offs.push(off);
        let p = LineProgram::parse(&sec, off, &[], &[]).unwrap();
        let (rows, err) = run(p, 1000);
        assert_eq!(err, None);
        assert_eq!(rows, expected_v4_rows());
        assert_eq!(p.header().unit_offset, off);
        assert_eq!(next_unit_offset(&sec, off).unwrap(), p.next_unit_offset());
        off = p.next_unit_offset();
    }
    assert_eq!(offs, vec![0, second, third]);
    assert_eq!(next_unit_offset(&sec, end), Err(Error::Truncated));
    let b = unit_bounds(&sec, third).unwrap();
    assert_eq!(
        (b.offset_size, b.length_size, b.total),
        (8, 12, end - third)
    );
}

#[test]
fn malformed_headers() {
    let good = v4_unit(4, false);
    let parse_err = |u: &[u8]| LineProgram::parse(u, 0, &[], &[]).unwrap_err();

    // Reserved unit lengths.
    for len in [0xffff_fff0u32, 0xffff_fffe] {
        let mut u = good.clone();
        put32(&mut u, 0, len);
        assert_eq!(parse_err(&u), Error::BadUnitLength);
    }
    // Unit longer than the section, and an empty section.
    let mut u = good.clone();
    put32(&mut u, 0, good.len() as u32);
    assert_eq!(parse_err(&u), Error::Truncated);
    assert_eq!(parse_err(&[]), Error::Truncated);
    assert_eq!(parse_err(&[0xff, 0xff, 0xff, 0xff, 1]), Error::Truncated);
    let mut u = vec![0xff; 4];
    u.extend(u64::MAX.to_le_bytes());
    assert!(matches!(
        parse_err(&u),
        Error::ValueTooLarge | Error::Truncated
    ));
    // Unit too short for its version field.
    assert_eq!(parse_err(&[1, 0, 0, 0, 4]), Error::Truncated);
    // Versions.
    for v in [0u16, 1, 6, 0xffff] {
        let mut u = good.clone();
        u[4..6].copy_from_slice(&v.to_le_bytes());
        assert_eq!(parse_err(&u), Error::UnsupportedVersion);
    }
    // header_length past the unit, or huge.
    for hl in [good.len() as u32, u32::MAX] {
        let mut u = good.clone();
        put32(&mut u, 6, hl);
        assert_eq!(parse_err(&u), Error::BadHeaderLength);
    }
    // header_length too short for the fixed fields or the tables.
    for hl in [0u32, 3, 20, 25] {
        let mut u = good.clone();
        put32(&mut u, 6, hl);
        assert_eq!(parse_err(&u), Error::Truncated, "hl {hl}");
    }
    // Directory list without its terminator.
    let u = unit(&Hdr::new(4), b"abc\0def", &[]);
    assert_eq!(parse_err(&u), Error::Truncated);
    let u = unit(&Hdr::new(4), b"abc\0\0a.c\0\x01\x00", &[]);
    assert_eq!(parse_err(&u), Error::Truncated);
}

fn p5(t: &[u8]) -> Result<LineProgram<'_>, Error> {
    LineProgram::parse(t, 0, &[], &[])
}

fn put32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn malformed_v5_tables() {
    let path = [(DW_LNCT_PATH, DW_FORM_STRING)];
    let empty = v5_list(&path, 0, &[]);
    // Unsupported forms: implicit_const, flag_present, addr, ref4, bogus.
    for form in [0x21u64, 0x19, 0x01, 0x13, 0xdead] {
        let t = [v5_list(&[(DW_LNCT_PATH, form)], 0, &[]), empty.clone()].concat();
        let u = unit(&Hdr::new(5), &t, &[]);
        assert_eq!(
            p5(&u).unwrap_err(),
            Error::UnsupportedForm,
            "form {form:#x}"
        );
    }
    // Entries but no format.
    let t = [v5_list(&[], 3, &[]), empty.clone()].concat();
    let u = unit(&Hdr::new(5), &t, &[]);
    assert_eq!(p5(&u).unwrap_err(), Error::BadEntryFormat);
    // No entries and no format: fine.
    let t = [v5_list(&[], 0, &[]), v5_list(&[], 0, &[])].concat();
    let u = unit(&Hdr::new(5), &t, &[]);
    let p = p5(&u).unwrap();
    assert_eq!(p.directory_at(0), Err(Error::IndexOutOfRange));
    assert_eq!(p.directory(0), Err(Error::IndexOutOfRange));
    // Huge counts.
    for count in [u64::MAX, 1 << 40, 1000] {
        let t = [v5_list(&path, count, b"a\0b\0"), empty.clone()].concat();
        let u = unit(&Hdr::new(5), &t, &[]);
        assert_eq!(p5(&u).unwrap_err(), Error::Truncated);
    }
    // A block whose length runs past the header.
    let t = [
        empty.clone(),
        v5_list(
            &[(DW_LNCT_PATH, DW_FORM_STRING), (DW_LNCT_MD5, DW_FORM_BLOCK)],
            1,
            b"a\0\x7f",
        ),
    ]
    .concat();
    let u = unit(&Hdr::new(5), &t, &[0; 200]);
    assert_eq!(p5(&u).unwrap_err(), Error::Truncated);
    // A string that runs into the program: the header ends first.
    let t = [empty.clone(), v5_list(&path, 1, b"abc")].concat();
    let u = unit(&Hdr::new(5), &t, b"def\0");
    assert_eq!(p5(&u).unwrap_err(), Error::Truncated);
    // MD5 in the wrong form is ignored, path in a numeric form is absent.
    let t = [
        empty.clone(),
        v5_list(
            &[(DW_LNCT_PATH, DW_FORM_UDATA), (DW_LNCT_MD5, DW_FORM_DATA8)],
            1,
            &[5, 1, 2, 3, 4, 5, 6, 7, 8],
        ),
    ]
    .concat();
    let u = unit(&Hdr::new(5), &t, &[]);
    let p = p5(&u).unwrap();
    let f = p.file(0).unwrap();
    assert_eq!((f.path, f.md5), (StrRef::Absent, None));
    assert_eq!(p.string(f.path), Ok(None));
}

#[test]
fn entry_walk_matches_index_access() {
    let units = [v4_unit(2, false), v4_unit(4, true)];
    for u in &units {
        let p = parse(u);
        let h = p.header();
        let mut off = h.directories;
        for i in 0..h.directory_count {
            let (e, next) = p.directory_entry(off).unwrap();
            assert_eq!(e, p.directory_at(i).unwrap());
            off = next;
        }
        let mut off = h.files;
        for i in 0..h.file_count {
            let (e, next) = p.file_entry(off).unwrap();
            assert_eq!(e, p.file_at(i).unwrap());
            off = next;
        }
        assert_eq!(u[off], 0); // the list terminator
        assert!(p.file_entry(usize::MAX).is_err());
        assert!(p.directory_entry(u.len()).is_err());
    }
}
