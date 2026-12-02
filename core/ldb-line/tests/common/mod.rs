//! Shared test helpers: an assembler for hand-made line programs, a driver
//! that runs programs to completion, and a walker that calls every accessor.

#![allow(dead_code)]

use ldb_bytes::leb128::{write_signed, write_unsigned};
use ldb_line::consts::*;
use ldb_line::{next_unit_offset, Entry, Error, LineProgram, Registers};

// ------------------------------------------------------------- assembling

pub fn uleb(v: &mut Vec<u8>, x: u64) {
    write_unsigned(x, v);
}
pub fn sleb(v: &mut Vec<u8>, x: i64) {
    write_signed(x, v);
}
pub fn cstr(v: &mut Vec<u8>, s: &str) {
    v.extend_from_slice(s.as_bytes());
    v.push(0);
}

/// Appends an extended opcode with sub-opcode `sub` and operand bytes `ops`.
pub fn ext(v: &mut Vec<u8>, sub: u8, ops: &[u8]) {
    v.push(0);
    uleb(v, ops.len() as u64 + 1);
    v.push(sub);
    v.extend_from_slice(ops);
}
pub fn set_address(v: &mut Vec<u8>, a: u64) {
    ext(v, DW_LNE_SET_ADDRESS, &a.to_le_bytes());
}
pub fn end_sequence(v: &mut Vec<u8>) {
    ext(v, DW_LNE_END_SEQUENCE, &[]);
}
pub fn std_op(v: &mut Vec<u8>, op: u8, ulebs: &[u64]) {
    v.push(op);
    for &x in ulebs {
        uleb(v, x);
    }
}
pub fn advance_line(v: &mut Vec<u8>, d: i64) {
    v.push(DW_LNS_ADVANCE_LINE);
    sleb(v, d);
}
/// The special opcode for (address advance, line advance) under the usual
/// header (line_base -5, line_range 14, opcode_base 13).
pub fn special(v: &mut Vec<u8>, addr_adv: u8, line_adv: i8) {
    let op = (line_adv as i32 + 5) + 14 * addr_adv as i32 + 13;
    assert!((13..=255).contains(&op) && (-5..9).contains(&line_adv));
    v.push(op as u8);
}

/// The fields of a header that tests vary.
#[derive(Clone, Debug)]
pub struct Hdr {
    pub version: u16,
    pub dwarf64: bool,
    pub address_size: u8,
    pub min_inst: u8,
    pub max_ops: u8,
    pub default_is_stmt: bool,
    pub line_base: i8,
    pub line_range: u8,
    pub opcode_base: u8,
    /// `opcode_base - 1` entries; filled with the standard values if empty.
    pub std_lengths: Vec<u8>,
}

pub const STD_LENGTHS: [u8; 12] = [0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];

impl Hdr {
    pub fn new(version: u16) -> Hdr {
        Hdr {
            version,
            dwarf64: false,
            address_size: 8,
            min_inst: 1,
            max_ops: 1,
            default_is_stmt: true,
            line_base: -5,
            line_range: 14,
            opcode_base: 13,
            std_lengths: Vec::new(),
        }
    }
}

/// DWARF 2-4 directory and file lists.
pub fn v4_tables(dirs: &[&str], files: &[(&str, u64, u64, u64)]) -> Vec<u8> {
    let mut v = Vec::new();
    for d in dirs {
        cstr(&mut v, d);
    }
    v.push(0);
    for (name, dir, time, len) in files {
        cstr(&mut v, name);
        uleb(&mut v, *dir);
        uleb(&mut v, *time);
        uleb(&mut v, *len);
    }
    v.push(0);
    v
}

/// One DWARF 5 entry list: format pairs, then `count` and pre-encoded
/// entries.
pub fn v5_list(format: &[(u64, u64)], count: u64, entries: &[u8]) -> Vec<u8> {
    let mut v = vec![format.len() as u8];
    for &(ct, form) in format {
        uleb(&mut v, ct);
        uleb(&mut v, form);
    }
    uleb(&mut v, count);
    v.extend_from_slice(entries);
    v
}

/// Assembles a unit: header fields, `tables` (the directory and file lists
/// as encoded by `v4_tables` or two `v5_list`s), then `program`.
pub fn unit(h: &Hdr, tables: &[u8], program: &[u8]) -> Vec<u8> {
    let osz = if h.dwarf64 { 8 } else { 4 };
    let mut rest = Vec::new(); // from just after header_length
    rest.push(h.min_inst);
    if h.version >= 4 {
        rest.push(h.max_ops);
    }
    rest.push(h.default_is_stmt as u8);
    rest.push(h.line_base as u8);
    rest.push(h.line_range);
    rest.push(h.opcode_base);
    if h.std_lengths.is_empty() {
        for i in 1..h.opcode_base as usize {
            rest.push(*STD_LENGTHS.get(i - 1).unwrap_or(&0));
        }
    } else {
        rest.extend_from_slice(&h.std_lengths);
    }
    rest.extend_from_slice(tables);
    let header_length = rest.len() as u64;
    rest.extend_from_slice(program);

    let mut body = Vec::new(); // from just after unit_length
    body.extend_from_slice(&h.version.to_le_bytes());
    if h.version >= 5 {
        body.push(h.address_size);
        body.push(0);
    }
    if h.dwarf64 {
        body.extend_from_slice(&header_length.to_le_bytes());
    } else {
        body.extend_from_slice(&(header_length as u32).to_le_bytes());
    }
    body.extend_from_slice(&rest);

    let mut u = Vec::new();
    if h.dwarf64 {
        u.extend_from_slice(&[0xff; 4]);
        u.extend_from_slice(&(body.len() as u64).to_le_bytes());
    } else {
        let _ = osz;
        u.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    u.extend_from_slice(&body);
    u
}

// ---------------------------------------------------------------- running

/// Runs a whole program, at most `cap` opcodes. Returns the rows and the
/// error that stopped it, if any. Panics if `step` does not advance.
pub fn run(p: LineProgram, cap: usize) -> (Vec<Registers>, Option<Error>) {
    let mut rows = Vec::new();
    let mut regs = p.initial_registers();
    let mut off = p.program_offset();
    let end = p.program_end();
    let mut n = 0;
    while off < end {
        assert!(n < cap, "program did not finish within {cap} opcodes");
        n += 1;
        match p.step(regs, off) {
            Ok(s) => {
                assert!(s.next > off, "step did not advance at {off}");
                if let Some(r) = s.row {
                    rows.push(r);
                }
                regs = s.regs;
                off = s.next;
            }
            Err(e) => return (rows, Some(e)),
        }
    }
    (rows, None)
}

/// The row covering `addr`, computed from a row list the slow way, with the
/// semantics documented on `LineProgram::find_row`.
pub fn find_row_slow(rows: &[Registers], addr: u64) -> Option<Registers> {
    let mut prev: Option<Registers> = None;
    for r in rows {
        if let Some(p) = prev {
            if p.address <= addr && addr < r.address {
                return Some(p);
            }
        }
        prev = if r.end_sequence { None } else { Some(*r) };
    }
    None
}

/// Counts of what `walk` saw.
#[derive(Debug, Default, Clone, Copy)]
pub struct Seen {
    pub units: usize,
    pub rows: usize,
    pub entries: usize,
}

fn touch_entry(p: LineProgram, e: Entry) {
    let _ = p.string(e.path);
    let _ = p.md5(e);
    let _ = p.directory(e.directory_index);
}

/// Parses every unit of a `.debug_line` section and calls every accessor;
/// panics only if the library does (or a program exceeds `cap` opcodes).
pub fn walk(line: &[u8], line_str: &[u8], strs: &[u8], cap: usize) -> Seen {
    let mut seen = Seen::default();
    let mut off = 0;
    let mut units = 0;
    while off < line.len() && units < 10_000 {
        units += 1;
        let next = match next_unit_offset(line, off) {
            Ok(n) => n,
            Err(_) => break,
        };
        assert!(next > off);
        if let Ok(p) = LineProgram::parse(line, off, line_str, strs) {
            seen.units += 1;
            assert_eq!(p.next_unit_offset(), next);
            let h = p.header();
            for op in 0..=255u8 {
                let _ = p.standard_opcode_length(op);
            }
            for i in 0..h.directory_count.min(64) + 1 {
                if let Ok(e) = p.directory_at(i) {
                    seen.entries += 1;
                    touch_entry(p, e);
                }
                let _ = p.directory(i);
            }
            for i in 0..h.file_count.min(64) + 2 {
                if let Ok(e) = p.file_at(i) {
                    seen.entries += 1;
                    touch_entry(p, e);
                }
                if let Ok(e) = p.file(i) {
                    touch_entry(p, e);
                }
            }
            let mut o = h.directories;
            for _ in 0..h.directory_count.min(64) {
                match p.directory_entry(o) {
                    Ok((e, n)) => {
                        touch_entry(p, e);
                        o = n;
                    }
                    Err(_) => break,
                }
            }
            let mut o = h.files;
            for _ in 0..h.file_count.min(64) {
                match p.file_entry(o) {
                    Ok((e, n)) => {
                        touch_entry(p, e);
                        o = n;
                    }
                    Err(_) => break,
                }
            }
            let _ = p.directory(u64::MAX);
            let _ = p.file(u64::MAX);
            let (rows, _err) = run(p, cap);
            seen.rows += rows.len();
            for r in rows.iter().take(8) {
                let _ = p.file(r.file);
                let _ = p.find_row(r.address);
            }
            let _ = p.find_row(0);
            let _ = p.find_row(u64::MAX);
        }
        off = next;
    }
    seen
}
