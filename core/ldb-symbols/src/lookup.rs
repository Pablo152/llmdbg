//! Searches over sorted tables of encoded records.
//!
//! A table is a `&[u8]` of records of one kind back to back (see `codec`),
//! for example a slice of a memory-mapped cache file. Sorting is the
//! caller's job; each table kind has one required order, given below with
//! the comparison function that defines it (`cmp_*`, returning -1, 0 or 1)
//! and the checker (`is_sorted_*`) that decodes and validates every record
//! and checks the order, so a corrupt cache is detected instead of trusted.
//!
//! | Table | Order (all ascending unless noted) | Search key (bytes 8..16) |
//! | --- | --- | --- |
//! | `CodeRange` by address | `low`, `high` descending, `depth`, `die` descending | `low` |
//! | `CodeRange` by DIE | `die`, `low` | `die` (bytes 24..32) |
//! | `Entity` | `die`, `src` | `die` |
//! | `Inline` | `die`, `src` | `die` |
//! | `UnitRange` | `low`, `high` descending, `unit` descending | `low` |
//! | `LineSeq` | `low`, `high` descending, `program`, `start` | `low` |
//! | `ElfSymbol` | `address`, `size` descending, `index` | `address` |
//! | `TypeSig` | `signature`, `src`, `unit` | `signature` |
//! | `NameEntry` | `hash`, `target_kind`, `target`, `flags` | `hash` |
//!
//! The binary searches read only the kind, version and key of the records
//! they probe; every record a function returns is fully decoded (and so
//! validated). A table whose length is not a whole number of records is
//! `Error::BadTable`. The searches are correct on a table in the stated
//! order; on an unsorted table they return some result or an error, never
//! panic, and stop.

use crate::codec::*;
use crate::*;
use ldb_bytes::read;

/// Number of records of `size` bytes in `t`.
pub fn table_count(t: &[u8], size: usize) -> Result<usize, Error> {
    if size == 0 || t.len() % size > 0 {
        return Err(Error::BadTable);
    }
    Ok(t.len() / size)
}

/// The bytes of record `i`.
pub fn record_bytes(t: &[u8], size: usize, i: usize) -> Result<&[u8], Error> {
    let off = match i.checked_mul(size) {
        Some(o) => o,
        None => return Err(Error::BadTable),
    };
    match read::sub(t, off, size) {
        Ok(b) => Ok(b),
        Err(_) => Err(Error::BadTable),
    }
}

/// The u64 at `key_off` of record `i`, after checking its kind and version.
pub fn key_at(t: &[u8], size: usize, kind: u8, i: usize, key_off: usize) -> Result<u64, Error> {
    let b = record_bytes(t, size, i)?;
    check_header(b, kind, size)?;
    match read::u64_le(b, key_off) {
        Ok(k) => Ok(k),
        Err(_) => Err(Error::BadRecord),
    }
}

/// The first index whose key is `>= key` (`count` if none).
pub fn lower_bound(t: &[u8], size: usize, kind: u8, key_off: usize, key: u64) -> Result<usize, Error> {
    let n = table_count(t, size)?;
    bound_loop(t, size, kind, key_off, key, n, false)
}

/// The first index whose key is `> key` (`count` if none).
pub fn upper_bound(t: &[u8], size: usize, kind: u8, key_off: usize, key: u64) -> Result<usize, Error> {
    let n = table_count(t, size)?;
    bound_loop(t, size, kind, key_off, key, n, true)
}

fn bound_loop(t: &[u8], size: usize, kind: u8, key_off: usize, key: u64, n: usize, upper: bool) -> Result<usize, Error> {
    let mut lo: usize = 0;
    let mut hi: usize = n;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let k = key_at(t, size, kind, mid, key_off)?;
        if k < key || (upper && k == key) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Ok(lo)
}

pub fn unit_at(t: &[u8], i: usize) -> Result<UnitInfo, Error> {
    decode_unit(record_bytes(t, UNIT_SIZE, i)?)
}

pub fn unit_range_at(t: &[u8], i: usize) -> Result<UnitRange, Error> {
    decode_unit_range(record_bytes(t, UNIT_RANGE_SIZE, i)?)
}

pub fn entity_at(t: &[u8], i: usize) -> Result<Entity, Error> {
    decode_entity(record_bytes(t, ENTITY_SIZE, i)?)
}

pub fn inline_at(t: &[u8], i: usize) -> Result<Inline, Error> {
    decode_inline(record_bytes(t, INLINE_SIZE, i)?)
}

pub fn code_range_at(t: &[u8], i: usize) -> Result<CodeRange, Error> {
    decode_code_range(record_bytes(t, CODE_RANGE_SIZE, i)?)
}

pub fn type_sig_at(t: &[u8], i: usize) -> Result<TypeSig, Error> {
    decode_type_sig(record_bytes(t, TYPE_SIG_SIZE, i)?)
}

pub fn elf_symbol_at(t: &[u8], i: usize) -> Result<ElfSymbol, Error> {
    decode_elf_symbol(record_bytes(t, ELF_SYMBOL_SIZE, i)?)
}

pub fn line_seq_at(t: &[u8], i: usize) -> Result<LineSeq, Error> {
    decode_line_seq(record_bytes(t, LINE_SEQ_SIZE, i)?)
}

pub fn name_at(t: &[u8], i: usize) -> Result<NameEntry, Error> {
    decode_name(record_bytes(t, NAME_SIZE, i)?)
}

// ---------------------------------------------------------------------------
// Address -> function and inlined calls

/// The inlined-call chain at `addr` in a `CodeRange` table sorted by
/// address: writes into `out` the ranges containing `addr`, innermost
/// first, with strictly decreasing depth, all of the same function, ending
/// with the function's own range (depth 0) when it is found. Returns how
/// many were written. Scans back from the last range starting at or before
/// `addr`, over at most `max_scan` records (ranges of one function that
/// start before `addr` but do not contain it are passed over), and stops
/// at the function's range or when `out` is full.
///
/// Assumes functions do not overlap; with overlapping functions the first
/// range found decides the function.
pub fn inline_chain(t: &[u8], addr: u64, max_scan: usize, out: &mut [CodeRange]) -> Result<usize, Error> {
    let i = upper_bound(t, CODE_RANGE_SIZE, KIND_CODE_RANGE, 8, addr)?;
    chain_loop(t, addr, i, max_scan, out)
}

fn chain_loop(t: &[u8], addr: u64, from: usize, max_scan: usize, out: &mut [CodeRange]) -> Result<usize, Error> {
    let mut j = from;
    let mut n: usize = 0;
    let mut scanned: usize = 0;
    let mut last_depth: u32 = 0;
    let mut func: u64 = 0;
    while j > 0 && scanned < max_scan && n < out.len() {
        let c = code_range_at(t, j - 1)?;
        if c.low <= addr && addr < c.high && (n == 0 || (c.depth < last_depth && c.func == func)) {
            out[n] = c;
            n += 1;
            last_depth = c.depth;
            func = c.func;
            if c.depth == 0 {
                return Ok(n);
            }
        }
        j -= 1;
        scanned += 1;
    }
    Ok(n)
}

/// The function range containing `addr` (depth 0 only), from a `CodeRange`
/// table sorted by address, scanning back at most `max_scan` records.
pub fn function_at(t: &[u8], addr: u64, max_scan: usize) -> Result<Option<CodeRange>, Error> {
    let i = upper_bound(t, CODE_RANGE_SIZE, KIND_CODE_RANGE, 8, addr)?;
    function_loop(t, addr, i, max_scan)
}

fn function_loop(t: &[u8], addr: u64, from: usize, max_scan: usize) -> Result<Option<CodeRange>, Error> {
    let mut j = from;
    let mut scanned: usize = 0;
    while j > 0 && scanned < max_scan {
        let c = code_range_at(t, j - 1)?;
        if c.depth == 0 && c.low <= addr && addr < c.high {
            return Ok(Some(c));
        }
        j -= 1;
        scanned += 1;
    }
    Ok(None)
}

/// The records `[first, end)` of a `CodeRange` table sorted by DIE that
/// belong to the function or inlined call `die`: its address ranges.
pub fn ranges_of(t: &[u8], die: u64) -> Result<(usize, usize), Error> {
    let lo = lower_bound(t, CODE_RANGE_SIZE, KIND_CODE_RANGE, 24, die)?;
    let hi = upper_bound(t, CODE_RANGE_SIZE, KIND_CODE_RANGE, 24, die)?;
    Ok((lo, hi))
}

// ---------------------------------------------------------------------------
// Address -> unit, line sequence, ELF symbol

/// The index of the last record (scanning back from the last whose `low` is
/// at most `addr`, over at most `max_scan` records) with `low <= addr <
/// high`, for tables whose bytes 8..16 and 16..24 are `low` and `high`
/// (`UnitRange`, `LineSeq`).
pub fn containing(t: &[u8], size: usize, kind: u8, addr: u64, max_scan: usize) -> Result<Option<usize>, Error> {
    let i = upper_bound(t, size, kind, 8, addr)?;
    containing_loop(t, size, kind, addr, i, max_scan)
}

fn containing_loop(
    t: &[u8],
    size: usize,
    kind: u8,
    addr: u64,
    from: usize,
    max_scan: usize,
) -> Result<Option<usize>, Error> {
    let mut j = from;
    let mut scanned: usize = 0;
    while j > 0 && scanned < max_scan {
        let high = key_at(t, size, kind, j - 1, 16)?;
        if addr < high {
            return Ok(Some(j - 1));
        }
        j -= 1;
        scanned += 1;
    }
    Ok(None)
}

/// The unit range containing `addr`, from a sorted `UnitRange` table.
pub fn unit_for_address(t: &[u8], addr: u64, max_scan: usize) -> Result<Option<UnitRange>, Error> {
    match containing(t, UNIT_RANGE_SIZE, KIND_UNIT_RANGE, addr, max_scan)? {
        None => Ok(None),
        Some(i) => Ok(Some(unit_range_at(t, i)?)),
    }
}

/// The line sequence containing `addr`, from a sorted `LineSeq` table.
pub fn line_seq_for_address(t: &[u8], addr: u64, max_scan: usize) -> Result<Option<LineSeq>, Error> {
    match containing(t, LINE_SEQ_SIZE, KIND_LINE_SEQ, addr, max_scan)? {
        None => Ok(None),
        Some(i) => Ok(Some(line_seq_at(t, i)?)),
    }
}

/// The line sequence of line program `program` (a unit's `stmt_list`)
/// containing `addr`. Several units can describe the same code (a COMDAT
/// function kept once but described by every unit that instantiated it),
/// so the line table should be the one of the unit the function was found
/// in.
pub fn line_seq_in_program(t: &[u8], addr: u64, program: u64, max_scan: usize) -> Result<Option<LineSeq>, Error> {
    let i = upper_bound(t, LINE_SEQ_SIZE, KIND_LINE_SEQ, 8, addr)?;
    seq_loop(t, addr, program, i, max_scan)
}

fn seq_loop(t: &[u8], addr: u64, program: u64, from: usize, max_scan: usize) -> Result<Option<LineSeq>, Error> {
    let mut j = from;
    let mut scanned: usize = 0;
    while j > 0 && scanned < max_scan {
        let s = line_seq_at(t, j - 1)?;
        if s.low <= addr && addr < s.high && s.program == program {
            return Ok(Some(s));
        }
        j -= 1;
        scanned += 1;
    }
    Ok(None)
}

/// The ELF symbol containing `addr` (`address <= addr < address + size`, or
/// `addr == address` for a symbol of size 0), from a sorted `ElfSymbol`
/// table; the one starting nearest below `addr` wins.
pub fn symbol_for_address(t: &[u8], addr: u64, max_scan: usize) -> Result<Option<ElfSymbol>, Error> {
    let i = upper_bound(t, ELF_SYMBOL_SIZE, KIND_ELF_SYMBOL, 8, addr)?;
    symbol_loop(t, addr, i, max_scan)
}

fn symbol_loop(t: &[u8], addr: u64, from: usize, max_scan: usize) -> Result<Option<ElfSymbol>, Error> {
    let mut j = from;
    let mut scanned: usize = 0;
    while j > 0 && scanned < max_scan {
        let s = elf_symbol_at(t, j - 1)?;
        if s.address <= addr && (addr - s.address < s.size || (s.size == 0 && addr == s.address)) {
            return Ok(Some(s));
        }
        j -= 1;
        scanned += 1;
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// DIE -> record, name -> records

/// The index of the entity with DIE offset `die` in section `src`, from a
/// sorted `Entity` table.
pub fn entity_by_die(t: &[u8], die: u64, src: u8) -> Result<Option<usize>, Error> {
    let i = lower_bound(t, ENTITY_SIZE, KIND_ENTITY, 8, die)?;
    let n = table_count(t, ENTITY_SIZE)?;
    entity_match(t, die, src, i, n)
}

fn entity_match(t: &[u8], die: u64, src: u8, from: usize, n: usize) -> Result<Option<usize>, Error> {
    let mut j = from;
    while j < n {
        let e = entity_at(t, j)?;
        if e.die != die {
            return Ok(None);
        }
        if e.src == src {
            return Ok(Some(j));
        }
        j += 1;
    }
    Ok(None)
}

/// The type unit with `signature`, from a sorted `TypeSig` table (the
/// first if several units carry it).
pub fn type_sig_for(t: &[u8], signature: u64) -> Result<Option<TypeSig>, Error> {
    let i = lower_bound(t, TYPE_SIG_SIZE, KIND_TYPE_SIG, 8, signature)?;
    let n = table_count(t, TYPE_SIG_SIZE)?;
    if i >= n {
        return Ok(None);
    }
    let s = type_sig_at(t, i)?;
    if s.signature == signature {
        return Ok(Some(s));
    }
    Ok(None)
}

/// The records `[first, end)` of a sorted name table with hash `hash`.
pub fn names_with_hash(t: &[u8], hash: u64) -> Result<(usize, usize), Error> {
    let lo = lower_bound(t, NAME_SIZE, KIND_NAME, 8, hash)?;
    let hi = upper_bound(t, NAME_SIZE, KIND_NAME, 8, hash)?;
    Ok((lo, hi))
}

/// The records of a sorted name table matching the query `q`: entries whose
/// hash is `hash::qualified_hash(q)`. That is every entity whose full
/// qualified name is `q`, and, when `q` has one component, every entity
/// whose last component is `q` and every linkage or ELF symbol name equal
/// to `q`. Hashes can collide: compare the names if that matters.
pub fn lookup_name(t: &[u8], q: &[u8]) -> Result<(usize, usize), Error> {
    names_with_hash(t, crate::hash::qualified_hash(q))
}

// ---------------------------------------------------------------------------
// Orders and sortedness checks

fn cmp_u64(a: u64, b: u64) -> i8 {
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        0
    }
}

/// `CodeRange` by address: `low`, `high` descending, `depth`, `die`
/// descending. Searches scan backwards from the last range starting at or
/// before an address, so they meet deeper inlined calls before their
/// callers and, among identical ranges (a COMDAT function described by
/// several units), the lowest DIE (the first unit) first, which is also
/// what llvm-symbolizer picks.
pub fn cmp_code_by_address(a: CodeRange, b: CodeRange) -> i8 {
    let c = cmp_u64(a.low, b.low);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(b.high, a.high);
    if d != 0 {
        return d;
    }
    let e = cmp_u64(a.depth as u64, b.depth as u64);
    if e != 0 {
        return e;
    }
    cmp_u64(b.die, a.die)
}

/// `CodeRange` by DIE: `die`, `low`.
pub fn cmp_code_by_die(a: CodeRange, b: CodeRange) -> i8 {
    let c = cmp_u64(a.die, b.die);
    if c != 0 {
        return c;
    }
    cmp_u64(a.low, b.low)
}

/// `Entity`: `die`, `src`.
pub fn cmp_entity(a: Entity, b: Entity) -> i8 {
    let c = cmp_u64(a.die, b.die);
    if c != 0 {
        return c;
    }
    cmp_u64(a.src as u64, b.src as u64)
}

/// `Inline`: `die`, `src`.
pub fn cmp_inline(a: Inline, b: Inline) -> i8 {
    let c = cmp_u64(a.die, b.die);
    if c != 0 {
        return c;
    }
    cmp_u64(a.src as u64, b.src as u64)
}

/// `UnitRange`: `low`, `high` descending, `unit` descending (so the
/// backward scan of `unit_for_address` meets the first unit first among
/// identical ranges).
pub fn cmp_unit_range(a: UnitRange, b: UnitRange) -> i8 {
    let c = cmp_u64(a.low, b.low);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(b.high, a.high);
    if d != 0 {
        return d;
    }
    cmp_u64(b.unit, a.unit)
}

/// `LineSeq`: `low`, `high` descending, `program`, `start`.
pub fn cmp_line_seq(a: LineSeq, b: LineSeq) -> i8 {
    let c = cmp_u64(a.low, b.low);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(b.high, a.high);
    if d != 0 {
        return d;
    }
    let e = cmp_u64(a.program, b.program);
    if e != 0 {
        return e;
    }
    cmp_u64(a.start, b.start)
}

/// `ElfSymbol`: `address`, `size` descending, `index`.
pub fn cmp_elf_symbol(a: ElfSymbol, b: ElfSymbol) -> i8 {
    let c = cmp_u64(a.address, b.address);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(b.size, a.size);
    if d != 0 {
        return d;
    }
    cmp_u64(a.index, b.index)
}

/// `TypeSig`: `signature`, `src`, `unit`.
pub fn cmp_type_sig(a: TypeSig, b: TypeSig) -> i8 {
    let c = cmp_u64(a.signature, b.signature);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(a.src as u64, b.src as u64);
    if d != 0 {
        return d;
    }
    cmp_u64(a.unit, b.unit)
}

/// `NameEntry`: `hash`, `target_kind`, `target`, `flags`.
pub fn cmp_name(a: NameEntry, b: NameEntry) -> i8 {
    let c = cmp_u64(a.hash, b.hash);
    if c != 0 {
        return c;
    }
    let d = cmp_u64(a.target_kind as u64, b.target_kind as u64);
    if d != 0 {
        return d;
    }
    let e = cmp_u64(a.target, b.target);
    if e != 0 {
        return e;
    }
    cmp_u64(a.flags as u64, b.flags as u64)
}

/// Orders the sortedness checkers know.
pub const ORDER_CODE_BY_ADDRESS: u8 = 1;
pub const ORDER_CODE_BY_DIE: u8 = 2;
pub const ORDER_ENTITY: u8 = 3;
pub const ORDER_INLINE: u8 = 4;
pub const ORDER_UNIT_RANGE: u8 = 5;
pub const ORDER_LINE_SEQ: u8 = 6;
pub const ORDER_ELF_SYMBOL: u8 = 7;
pub const ORDER_NAME: u8 = 8;
pub const ORDER_TYPE_SIG: u8 = 9;

/// The record kind of tables in `order`, 0 if unknown.
pub fn order_kind(order: u8) -> u8 {
    match order {
        ORDER_CODE_BY_ADDRESS | ORDER_CODE_BY_DIE => KIND_CODE_RANGE,
        ORDER_ENTITY => KIND_ENTITY,
        ORDER_INLINE => KIND_INLINE,
        ORDER_UNIT_RANGE => KIND_UNIT_RANGE,
        ORDER_LINE_SEQ => KIND_LINE_SEQ,
        ORDER_ELF_SYMBOL => KIND_ELF_SYMBOL,
        ORDER_NAME => KIND_NAME,
        ORDER_TYPE_SIG => KIND_TYPE_SIG,
        _ => 0,
    }
}

/// Compares two records under `order` (records of another kind compare
/// as unordered: 2).
pub fn cmp_records(order: u8, a: Record, b: Record) -> i8 {
    match (a, b) {
        (Record::CodeRange(x), Record::CodeRange(y)) => {
            if order == ORDER_CODE_BY_DIE {
                cmp_code_by_die(x, y)
            } else {
                cmp_code_by_address(x, y)
            }
        }
        (Record::Entity(x), Record::Entity(y)) => cmp_entity(x, y),
        (Record::Inline(x), Record::Inline(y)) => cmp_inline(x, y),
        (Record::UnitRange(x), Record::UnitRange(y)) => cmp_unit_range(x, y),
        (Record::LineSeq(x), Record::LineSeq(y)) => cmp_line_seq(x, y),
        (Record::ElfSymbol(x), Record::ElfSymbol(y)) => cmp_elf_symbol(x, y),
        (Record::Name(x), Record::Name(y)) => cmp_name(x, y),
        (Record::TypeSig(x), Record::TypeSig(y)) => cmp_type_sig(x, y),
        _ => 2,
    }
}

/// Checks a table for `order`: its length is a whole number of records,
/// every record decodes and is of the order's kind, and each record is
/// `<=` the next. `Ok(false)` if out of order; `Err` if a record is bad.
pub fn is_sorted(t: &[u8], order: u8) -> Result<bool, Error> {
    let kind = order_kind(order);
    let size = record_size(kind);
    let n = table_count(t, size)?;
    if n == 0 {
        return Ok(true);
    }
    let first = decode_kind(record_bytes(t, size, 0)?, kind)?;
    sorted_loop(t, order, kind, size, n, first)
}

fn decode_kind(b: &[u8], kind: u8) -> Result<Record, Error> {
    let r = decode(b)?;
    if record_kind(r) == kind {
        return Ok(r);
    }
    Err(Error::BadRecord)
}

fn sorted_loop(t: &[u8], order: u8, kind: u8, size: usize, n: usize, first: Record) -> Result<bool, Error> {
    let mut prev = first;
    let mut i: usize = 1;
    while i < n {
        let cur = decode_kind(record_bytes(t, size, i)?, kind)?;
        let c = cmp_records(order, prev, cur);
        if c > 0 {
            return Ok(false);
        }
        prev = cur;
        i += 1;
    }
    Ok(true)
}
