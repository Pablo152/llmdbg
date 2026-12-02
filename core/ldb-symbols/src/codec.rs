//! Fixed-size, little-endian encoding of every record kind.
//!
//! Every record starts with its kind (byte 0) and `FORMAT_VERSION` (byte
//! 1). Bytes 8..16 hold the record's primary key and 16..24 its second
//! field, so a binary search can read the key of any record of a table
//! without decoding the rest (`lookup`). Padding bytes are zero. A table is
//! records of one kind back to back, so record `i` is at `i * size`.
//!
//! `decode_*` never trusts the bytes: kind, version, padding, every enum
//! byte, the flags and the range invariants (`low < high`) are checked, and
//! anything else is `Error::BadRecord`.
//!
//! Layouts (offset: field; `name` fields are 13 bytes: section u8, offset
//! u64, len u32):
//!
//! - `UnitInfo`, 104 bytes: 2 src, 3 unit_type, 4 version u16, 6
//!   address_size, 8 offset, 16 end, 24 stmt_list, 32 dwo_id, 40 language,
//!   48 low_pc, 56 name, 69 comp_dir, 82 dwo_name, 96 flags u32.
//! - `UnitRange`, 32: 2 source, 3 src, 8 low, 16 high, 24 unit.
//! - `Entity`, 128: 2 class, 3 src, 4 tag u16, 6 spec_kind, 7 origin_kind,
//!   8 die, 16 unit, 24 scope, 32 spec, 40 origin, 48 decl_file, 56
//!   decl_line, 64 low, 72 high, 80 address, 88 byte_size, 96 name, 109
//!   linkage, 122 flags u32.
//! - `Inline`, 88: 2 src, 3 origin_kind, 4 depth u32, 8 die, 16 unit, 24
//!   func, 32 origin, 40 call_file, 48 call_line, 56 call_column, 64 low, 72
//!   high, 80 flags u32.
//! - `CodeRange`, 48: 2 owner, 3 src, 4 depth u32, 8 low, 16 high, 24 die,
//!   32 func, 40 unit.
//! - `TypeSig`, 32: 2 src, 8 signature, 16 unit, 24 type_die.
//! - `ElfSymbol`, 48: 2 sym_type, 3 bind, 4 other, 5 flags, 6 shndx u16, 8
//!   address, 16 size, 24 name, 40 index.
//! - `LineSeq`, 40: 8 low, 16 high, 24 program, 32 start.
//! - `NameEntry`, 24: 2 flags, 3 target_kind, 8 hash, 16 target.

use crate::*;
use ldb_bytes::read;

pub const UNIT_SIZE: usize = 104;
pub const UNIT_RANGE_SIZE: usize = 32;
pub const ENTITY_SIZE: usize = 128;
pub const INLINE_SIZE: usize = 88;
pub const CODE_RANGE_SIZE: usize = 48;
pub const TYPE_SIG_SIZE: usize = 32;
pub const ELF_SYMBOL_SIZE: usize = 48;
pub const LINE_SEQ_SIZE: usize = 40;
pub const NAME_SIZE: usize = 24;

/// The encoded size of records of `kind`, 0 for an unknown kind.
pub fn record_size(kind: u8) -> usize {
    match kind {
        KIND_UNIT => UNIT_SIZE,
        KIND_UNIT_RANGE => UNIT_RANGE_SIZE,
        KIND_ENTITY => ENTITY_SIZE,
        KIND_INLINE => INLINE_SIZE,
        KIND_CODE_RANGE => CODE_RANGE_SIZE,
        KIND_TYPE_SIG => TYPE_SIG_SIZE,
        KIND_ELF_SYMBOL => ELF_SYMBOL_SIZE,
        KIND_LINE_SEQ => LINE_SEQ_SIZE,
        KIND_NAME => NAME_SIZE,
        _ => 0,
    }
}

/// The kind of a record.
pub fn record_kind(r: Record) -> u8 {
    match r {
        Record::Unit(_) => KIND_UNIT,
        Record::UnitRange(_) => KIND_UNIT_RANGE,
        Record::Entity(_) => KIND_ENTITY,
        Record::Inline(_) => KIND_INLINE,
        Record::CodeRange(_) => KIND_CODE_RANGE,
        Record::TypeSig(_) => KIND_TYPE_SIG,
        Record::ElfSymbol(_) => KIND_ELF_SYMBOL,
        Record::LineSeq(_) => KIND_LINE_SEQ,
        Record::Name(_) => KIND_NAME,
    }
}

// ---------------------------------------------------------------------------
// Writing

/// Writes the low `n` bytes of `v` at `off`, little-endian; bytes outside
/// `b` are dropped (callers check the size first).
fn put(b: &mut [u8], off: usize, v: u64, n: usize) {
    let mut i: usize = 0;
    while i < n && i < 8 {
        if let Some(p) = off.checked_add(i) {
            if p < b.len() {
                b[p] = (v >> (8 * i as u32)) as u8;
            }
        }
        i += 1;
    }
}

fn put8(b: &mut [u8], off: usize, v: u8) {
    put(b, off, v as u64, 1)
}

fn put16(b: &mut [u8], off: usize, v: u16) {
    put(b, off, v as u64, 2)
}

fn put32(b: &mut [u8], off: usize, v: u32) {
    put(b, off, v as u64, 4)
}

fn put64(b: &mut [u8], off: usize, v: u64) {
    put(b, off, v, 8)
}

fn put_name(b: &mut [u8], off: usize, n: NameRef) {
    put8(b, off, n.section);
    put64(b, off + 1, n.offset);
    put32(b, off + 9, n.len);
}

/// Zeroes `b[..size]` (at most `b.len()` bytes).
fn zero(b: &mut [u8], size: usize) {
    let mut i: usize = 0;
    while i < size && i < b.len() {
        b[i] = 0;
        i += 1;
    }
}

/// Checks the size, zeroes the record area and writes kind and version.
fn begin(b: &mut [u8], kind: u8, size: usize) -> Result<(), Error> {
    if b.len() < size {
        return Err(Error::BufferTooSmall);
    }
    zero(b, size);
    put8(b, 0, kind);
    put8(b, 1, FORMAT_VERSION);
    Ok(())
}

pub fn encode_unit(u: UnitInfo, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_UNIT, UNIT_SIZE)?;
    put8(b, 2, u.src);
    put8(b, 3, u.unit_type);
    put16(b, 4, u.version);
    put8(b, 6, u.address_size);
    put64(b, 8, u.offset);
    put64(b, 16, u.end);
    put64(b, 24, u.stmt_list);
    put64(b, 32, u.dwo_id);
    put64(b, 40, u.language);
    put64(b, 48, u.low_pc);
    put_name(b, 56, u.name);
    put_name(b, 69, u.comp_dir);
    put_name(b, 82, u.dwo_name);
    put32(b, 96, u.flags);
    Ok(UNIT_SIZE)
}

pub fn encode_unit_range(u: UnitRange, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_UNIT_RANGE, UNIT_RANGE_SIZE)?;
    put8(b, 2, u.source);
    put8(b, 3, u.src);
    put64(b, 8, u.low);
    put64(b, 16, u.high);
    put64(b, 24, u.unit);
    Ok(UNIT_RANGE_SIZE)
}

pub fn encode_entity(e: Entity, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_ENTITY, ENTITY_SIZE)?;
    put8(b, 2, e.class);
    put8(b, 3, e.src);
    put16(b, 4, e.tag);
    put8(b, 6, e.spec_kind);
    put8(b, 7, e.origin_kind);
    put64(b, 8, e.die);
    put64(b, 16, e.unit);
    put64(b, 24, e.scope);
    put64(b, 32, e.spec);
    put64(b, 40, e.origin);
    put64(b, 48, e.decl_file);
    put64(b, 56, e.decl_line);
    put64(b, 64, e.low);
    put64(b, 72, e.high);
    put64(b, 80, e.address);
    put64(b, 88, e.byte_size);
    put_name(b, 96, e.name);
    put_name(b, 109, e.linkage);
    put32(b, 122, e.flags);
    Ok(ENTITY_SIZE)
}

pub fn encode_inline(e: Inline, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_INLINE, INLINE_SIZE)?;
    put8(b, 2, e.src);
    put8(b, 3, e.origin_kind);
    put32(b, 4, e.depth);
    put64(b, 8, e.die);
    put64(b, 16, e.unit);
    put64(b, 24, e.func);
    put64(b, 32, e.origin);
    put64(b, 40, e.call_file);
    put64(b, 48, e.call_line);
    put64(b, 56, e.call_column);
    put64(b, 64, e.low);
    put64(b, 72, e.high);
    put32(b, 80, e.flags);
    Ok(INLINE_SIZE)
}

pub fn encode_code_range(c: CodeRange, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_CODE_RANGE, CODE_RANGE_SIZE)?;
    put8(b, 2, c.owner);
    put8(b, 3, c.src);
    put32(b, 4, c.depth);
    put64(b, 8, c.low);
    put64(b, 16, c.high);
    put64(b, 24, c.die);
    put64(b, 32, c.func);
    put64(b, 40, c.unit);
    Ok(CODE_RANGE_SIZE)
}

pub fn encode_type_sig(t: TypeSig, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_TYPE_SIG, TYPE_SIG_SIZE)?;
    put8(b, 2, t.src);
    put64(b, 8, t.signature);
    put64(b, 16, t.unit);
    put64(b, 24, t.type_die);
    Ok(TYPE_SIG_SIZE)
}

pub fn encode_elf_symbol(s: ElfSymbol, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_ELF_SYMBOL, ELF_SYMBOL_SIZE)?;
    put8(b, 2, s.sym_type);
    put8(b, 3, s.bind);
    put8(b, 4, s.other);
    put8(b, 5, s.flags);
    put16(b, 6, s.shndx);
    put64(b, 8, s.address);
    put64(b, 16, s.size);
    put_name(b, 24, s.name);
    put64(b, 40, s.index);
    Ok(ELF_SYMBOL_SIZE)
}

pub fn encode_line_seq(s: LineSeq, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_LINE_SEQ, LINE_SEQ_SIZE)?;
    put64(b, 8, s.low);
    put64(b, 16, s.high);
    put64(b, 24, s.program);
    put64(b, 32, s.start);
    Ok(LINE_SEQ_SIZE)
}

pub fn encode_name(n: NameEntry, b: &mut [u8]) -> Result<usize, Error> {
    begin(b, KIND_NAME, NAME_SIZE)?;
    put8(b, 2, n.flags);
    put8(b, 3, n.target_kind);
    put64(b, 8, n.hash);
    put64(b, 16, n.target);
    Ok(NAME_SIZE)
}

/// Encodes any record into the start of `b`; returns its size.
pub fn encode(r: Record, b: &mut [u8]) -> Result<usize, Error> {
    match r {
        Record::Unit(x) => encode_unit(x, b),
        Record::UnitRange(x) => encode_unit_range(x, b),
        Record::Entity(x) => encode_entity(x, b),
        Record::Inline(x) => encode_inline(x, b),
        Record::CodeRange(x) => encode_code_range(x, b),
        Record::TypeSig(x) => encode_type_sig(x, b),
        Record::ElfSymbol(x) => encode_elf_symbol(x, b),
        Record::LineSeq(x) => encode_line_seq(x, b),
        Record::Name(x) => encode_name(x, b),
    }
}

// ---------------------------------------------------------------------------
// Reading

fn bad<T>(r: Result<T, read::Error>) -> Result<T, Error> {
    match r {
        Ok(x) => Ok(x),
        Err(_) => Err(Error::BadRecord),
    }
}

fn g8(b: &[u8], off: usize) -> Result<u8, Error> {
    bad(read::u8_at(b, off))
}

fn g16(b: &[u8], off: usize) -> Result<u16, Error> {
    bad(read::u16_le(b, off))
}

fn g32(b: &[u8], off: usize) -> Result<u32, Error> {
    bad(read::u32_le(b, off))
}

fn g64(b: &[u8], off: usize) -> Result<u64, Error> {
    bad(read::u64_le(b, off))
}

fn gname(b: &[u8], off: usize) -> Result<NameRef, Error> {
    let n = NameRef {
        section: g8(b, off)?,
        offset: g64(b, off + 1)?,
        len: g32(b, off + 9)?,
    };
    if n.section > SEC_DYNSTR {
        return Err(Error::BadRecord);
    }
    if n.section == SEC_NONE && (n.offset > 0 || n.len > 0) {
        return Err(Error::BadRecord);
    }
    Ok(n)
}

/// Checks that `b[off..off + n]` are zero.
fn zeros(b: &[u8], off: usize, n: usize) -> Result<(), Error> {
    let mut i: usize = 0;
    while i < n {
        let p = match off.checked_add(i) {
            Some(p) => p,
            None => return Err(Error::BadRecord),
        };
        if g8(b, p)? > 0 {
            return Err(Error::BadRecord);
        }
        i += 1;
    }
    Ok(())
}

/// Checks the length, kind and version of an encoded record.
pub fn check_header(b: &[u8], kind: u8, size: usize) -> Result<(), Error> {
    if b.len() < size {
        return Err(Error::BadRecord);
    }
    if b[0] == kind && b[1] == FORMAT_VERSION {
        return Ok(());
    }
    Err(Error::BadRecord)
}

pub fn decode_unit(b: &[u8]) -> Result<UnitInfo, Error> {
    check_header(b, KIND_UNIT, UNIT_SIZE)?;
    let u = UnitInfo {
        src: g8(b, 2)?,
        unit_type: g8(b, 3)?,
        version: g16(b, 4)?,
        address_size: g8(b, 6)?,
        offset: g64(b, 8)?,
        end: g64(b, 16)?,
        stmt_list: g64(b, 24)?,
        dwo_id: g64(b, 32)?,
        language: g64(b, 40)?,
        low_pc: g64(b, 48)?,
        name: gname(b, 56)?,
        comp_dir: gname(b, 69)?,
        dwo_name: gname(b, 82)?,
        flags: g32(b, 96)?,
    };
    zeros(b, 7, 1)?;
    zeros(b, 95, 1)?;
    zeros(b, 100, 4)?;
    if !(u.src <= SRC_TYPES && u.flags <= UF_ALL && u.offset < u.end && u.version >= 2 && u.version <= 5) {
        return Err(Error::BadRecord);
    }
    if !(ldb_dwarf::address_size_ok(u.address_size)) {
        return Err(Error::BadRecord);
    }
    Ok(u)
}

pub fn decode_unit_range(b: &[u8]) -> Result<UnitRange, Error> {
    check_header(b, KIND_UNIT_RANGE, UNIT_RANGE_SIZE)?;
    let u = UnitRange {
        source: g8(b, 2)?,
        src: g8(b, 3)?,
        low: g64(b, 8)?,
        high: g64(b, 16)?,
        unit: g64(b, 24)?,
    };
    zeros(b, 4, 4)?;
    if !(u.source >= URS_UNIT && u.source <= URS_ARANGES && u.src <= SRC_TYPES && u.low < u.high) {
        return Err(Error::BadRecord);
    }
    Ok(u)
}

pub fn decode_entity(b: &[u8]) -> Result<Entity, Error> {
    check_header(b, KIND_ENTITY, ENTITY_SIZE)?;
    let e = Entity {
        class: g8(b, 2)?,
        src: g8(b, 3)?,
        tag: g16(b, 4)?,
        spec_kind: g8(b, 6)?,
        origin_kind: g8(b, 7)?,
        die: g64(b, 8)?,
        unit: g64(b, 16)?,
        scope: g64(b, 24)?,
        spec: g64(b, 32)?,
        origin: g64(b, 40)?,
        decl_file: g64(b, 48)?,
        decl_line: g64(b, 56)?,
        low: g64(b, 64)?,
        high: g64(b, 72)?,
        address: g64(b, 80)?,
        byte_size: g64(b, 88)?,
        name: gname(b, 96)?,
        linkage: gname(b, 109)?,
        flags: g32(b, 122)?,
    };
    zeros(b, 126, 2)?;
    if !(e.class >= CLASS_FUNCTION && e.class <= CLASS_NAMESPACE && e.src <= SRC_TYPES) {
        return Err(Error::BadRecord);
    }
    if !(e.spec_kind <= REF_INVALID && e.origin_kind <= REF_INVALID && e.flags <= EF_ALL) {
        return Err(Error::BadRecord);
    }
    if !((e.flags & EF_HAS_PC) == 0 || e.low < e.high) {
        return Err(Error::BadRecord);
    }
    Ok(e)
}

pub fn decode_inline(b: &[u8]) -> Result<Inline, Error> {
    check_header(b, KIND_INLINE, INLINE_SIZE)?;
    let e = Inline {
        src: g8(b, 2)?,
        origin_kind: g8(b, 3)?,
        depth: g32(b, 4)?,
        die: g64(b, 8)?,
        unit: g64(b, 16)?,
        func: g64(b, 24)?,
        origin: g64(b, 32)?,
        call_file: g64(b, 40)?,
        call_line: g64(b, 48)?,
        call_column: g64(b, 56)?,
        low: g64(b, 64)?,
        high: g64(b, 72)?,
        flags: g32(b, 80)?,
    };
    zeros(b, 84, 4)?;
    if !(e.src <= SRC_TYPES && e.origin_kind <= REF_INVALID && e.flags <= IF_ALL && e.depth >= 1) {
        return Err(Error::BadRecord);
    }
    if !((e.flags & IF_HAS_PC) == 0 || e.low < e.high) {
        return Err(Error::BadRecord);
    }
    Ok(e)
}

pub fn decode_code_range(b: &[u8]) -> Result<CodeRange, Error> {
    check_header(b, KIND_CODE_RANGE, CODE_RANGE_SIZE)?;
    let c = CodeRange {
        owner: g8(b, 2)?,
        src: g8(b, 3)?,
        depth: g32(b, 4)?,
        low: g64(b, 8)?,
        high: g64(b, 16)?,
        die: g64(b, 24)?,
        func: g64(b, 32)?,
        unit: g64(b, 40)?,
    };
    if !(c.src <= SRC_TYPES && c.low < c.high) {
        return Err(Error::BadRecord);
    }
    if !((c.owner == OWNER_FUNCTION && c.depth == 0 && c.func == c.die) || (c.owner == OWNER_INLINE && c.depth >= 1)) {
        return Err(Error::BadRecord);
    }
    Ok(c)
}

pub fn decode_type_sig(b: &[u8]) -> Result<TypeSig, Error> {
    check_header(b, KIND_TYPE_SIG, TYPE_SIG_SIZE)?;
    let t = TypeSig {
        src: g8(b, 2)?,
        signature: g64(b, 8)?,
        unit: g64(b, 16)?,
        type_die: g64(b, 24)?,
    };
    zeros(b, 3, 5)?;
    if !(t.src <= SRC_TYPES) {
        return Err(Error::BadRecord);
    }
    Ok(t)
}

pub fn decode_elf_symbol(b: &[u8]) -> Result<ElfSymbol, Error> {
    check_header(b, KIND_ELF_SYMBOL, ELF_SYMBOL_SIZE)?;
    let s = ElfSymbol {
        sym_type: g8(b, 2)?,
        bind: g8(b, 3)?,
        other: g8(b, 4)?,
        flags: g8(b, 5)?,
        shndx: g16(b, 6)?,
        address: g64(b, 8)?,
        size: g64(b, 16)?,
        name: gname(b, 24)?,
        index: g64(b, 40)?,
    };
    zeros(b, 37, 3)?;
    if !(s.sym_type <= 15 && s.bind <= 15 && s.flags <= SF_ALL) {
        return Err(Error::BadRecord);
    }
    if !(s.name.section == SEC_NONE || s.name.section == SEC_STRTAB || s.name.section == SEC_DYNSTR) {
        return Err(Error::BadRecord);
    }
    Ok(s)
}

pub fn decode_line_seq(b: &[u8]) -> Result<LineSeq, Error> {
    check_header(b, KIND_LINE_SEQ, LINE_SEQ_SIZE)?;
    let s = LineSeq {
        low: g64(b, 8)?,
        high: g64(b, 16)?,
        program: g64(b, 24)?,
        start: g64(b, 32)?,
    };
    zeros(b, 2, 6)?;
    if !(s.low < s.high) {
        return Err(Error::BadRecord);
    }
    Ok(s)
}

pub fn decode_name(b: &[u8]) -> Result<NameEntry, Error> {
    check_header(b, KIND_NAME, NAME_SIZE)?;
    let n = NameEntry {
        flags: g8(b, 2)?,
        target_kind: g8(b, 3)?,
        hash: g64(b, 8)?,
        target: g64(b, 16)?,
    };
    zeros(b, 4, 4)?;
    if !(n.flags > 0 && n.flags <= NF_ALL) {
        return Err(Error::BadRecord);
    }
    if !(n.target_kind == TARGET_ENTITY || n.target_kind == TARGET_ELF_SYMBOL) {
        return Err(Error::BadRecord);
    }
    Ok(n)
}

/// Decodes the record at the start of `b`, of whatever kind byte 0 names.
pub fn decode(b: &[u8]) -> Result<Record, Error> {
    let kind = g8(b, 0)?;
    match kind {
        KIND_UNIT => Ok(Record::Unit(decode_unit(b)?)),
        KIND_UNIT_RANGE => Ok(Record::UnitRange(decode_unit_range(b)?)),
        KIND_ENTITY => Ok(Record::Entity(decode_entity(b)?)),
        KIND_INLINE => Ok(Record::Inline(decode_inline(b)?)),
        KIND_CODE_RANGE => Ok(Record::CodeRange(decode_code_range(b)?)),
        KIND_TYPE_SIG => Ok(Record::TypeSig(decode_type_sig(b)?)),
        KIND_ELF_SYMBOL => Ok(Record::ElfSymbol(decode_elf_symbol(b)?)),
        KIND_LINE_SEQ => Ok(Record::LineSeq(decode_line_seq(b)?)),
        KIND_NAME => Ok(Record::Name(decode_name(b)?)),
        _ => Err(Error::BadRecord),
    }
}
