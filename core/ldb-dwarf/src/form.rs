//! Attribute values: decoding (and so skipping) a value of any form.

use crate::consts::*;
use crate::{read_uint, sleb, to_usize, uleb, Error};
use ldb_bytes::read;

/// The parameters of a unit that decide the size of attribute values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    pub version: u16,
    /// 4 for 32-bit DWARF, 8 for 64-bit DWARF.
    pub offset_size: u8,
    pub address_size: u8,
}

/// A decoded attribute value. Plain data: blocks and inline strings are
/// offset and length in the section the entry was read from (`.debug_info`
/// or `.debug_types`), and indirect values (string offsets, indices,
/// references) are returned raw, to be resolved with the functions in
/// `tables` and `die`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrValue {
    /// `DW_FORM_addr`.
    Addr(u64),
    /// `DW_FORM_addrx`, `addrx1`-`addrx4`, `GNU_addr_index`: an index into
    /// `.debug_addr` from the unit's address base.
    AddrIndex(u64),
    /// `DW_FORM_LLVM_addrx_offset`: an address index and an offset to add.
    AddrIndexOffset(u64, u64),
    /// `DW_FORM_data1`, `data2`, `data4`, `data8`, `udata`, zero-extended.
    /// Whether a constant is signed depends on the attribute.
    Udata(u64),
    /// `DW_FORM_sdata`, `DW_FORM_implicit_const`.
    Sdata(i64),
    /// `DW_FORM_data16`: low and high 64 bits.
    Data16(u64, u64),
    /// `DW_FORM_flag`, `DW_FORM_flag_present`.
    Flag(bool),
    /// `DW_FORM_block`, `block1`, `block2`, `block4`: offset and length of
    /// the bytes.
    Block(usize, usize),
    /// `DW_FORM_exprloc`: offset and length of a DWARF expression.
    Exprloc(usize, usize),
    /// `DW_FORM_string`: offset and length of the string, without its zero
    /// byte.
    InlineString(usize, usize),
    /// `DW_FORM_strp`: offset into `.debug_str`.
    Strp(u64),
    /// `DW_FORM_line_strp`: offset into `.debug_line_str`.
    LineStrp(u64),
    /// `DW_FORM_strx`, `strx1`-`strx4`, `GNU_str_index`: index into the
    /// unit's `.debug_str_offsets` contribution.
    StrIndex(u64),
    /// `DW_FORM_strp_sup`, `GNU_strp_alt`: offset into the supplementary
    /// (or alternate, dwz) file's `.debug_str`.
    StrpSup(u64),
    /// `DW_FORM_ref1`, `ref2`, `ref4`, `ref8`, `ref_udata`: offset from the
    /// start of the unit.
    UnitRef(u64),
    /// `DW_FORM_ref_addr`: offset into `.debug_info`.
    InfoRef(u64),
    /// `DW_FORM_ref_sup4`, `ref_sup8`, `GNU_ref_alt`: offset into the
    /// supplementary file's `.debug_info`.
    SupRef(u64),
    /// `DW_FORM_ref_sig8`: a type signature.
    Sig8(u64),
    /// `DW_FORM_sec_offset`: offset into another section, chosen by the
    /// attribute.
    SecOffset(u64),
    /// `DW_FORM_loclistx`: index into the unit's location list offsets.
    LoclistIndex(u64),
    /// `DW_FORM_rnglistx`: index into the unit's range list offsets.
    RnglistIndex(u64),
}

/// Reads a ULEB128 length followed by that many bytes; returns the offset of
/// the bytes, their length and the offset after them.
fn counted_uleb(sec: &[u8], off: usize) -> Result<(usize, usize, usize), Error> {
    let (n, p) = uleb(sec, off)?;
    let len = to_usize(n)?;
    let end = read::range_end(sec, p, len)?;
    Ok((p, len, end))
}

/// Reads a length of `size` bytes followed by that many bytes.
fn counted_fixed(sec: &[u8], off: usize, size: u8) -> Result<(usize, usize, usize), Error> {
    let n = read_uint(sec, off, size)?;
    let p = off + size as usize;
    let len = to_usize(n)?;
    let end = read::range_end(sec, p, len)?;
    Ok((p, len, end))
}

/// Reads a fixed-size unsigned value; returns it and the offset after it.
fn fixed(sec: &[u8], off: usize, size: u8) -> Result<(u64, usize), Error> {
    let v = read_uint(sec, off, size)?;
    Ok((v, off + size as usize))
}

/// Size of `DW_FORM_ref_addr`: the address size in DWARF 2, the offset size
/// later.
fn ref_addr_size(enc: Encoding) -> u8 {
    if enc.version <= 2 {
        enc.address_size
    } else {
        enc.offset_size
    }
}

/// Decodes the value of form `form` at `off` in `sec`. `implicit_const` is
/// the value from the abbreviation, used by `DW_FORM_implicit_const`.
/// Returns the value and the offset just after it. `DW_FORM_indirect` reads
/// the actual form from the entry first.
pub fn value_at(
    sec: &[u8],
    off: usize,
    form: u64,
    implicit_const: i64,
    enc: Encoding,
) -> Result<(AttrValue, usize), Error> {
    if form == DW_FORM_indirect {
        let (actual, p) = uleb(sec, off)?;
        if actual == DW_FORM_indirect || actual == DW_FORM_implicit_const {
            return Err(Error::BadIndirectForm);
        }
        return direct_value_at(sec, p, actual, 0, enc);
    }
    direct_value_at(sec, off, form, implicit_const, enc)
}

/// Offset just after the value of form `form` at `off`.
pub fn skip_value(sec: &[u8], off: usize, form: u64, enc: Encoding) -> Result<usize, Error> {
    let (_v, next) = value_at(sec, off, form, 0, enc)?;
    Ok(next)
}

/// `value_at` without `DW_FORM_indirect`.
fn direct_value_at(
    sec: &[u8],
    off: usize,
    form: u64,
    implicit_const: i64,
    enc: Encoding,
) -> Result<(AttrValue, usize), Error> {
    match form {
        DW_FORM_addr => {
            let (v, p) = fixed(sec, off, enc.address_size)?;
            Ok((AttrValue::Addr(v), p))
        }
        DW_FORM_block2 => {
            let (p, len, end) = counted_fixed(sec, off, 2)?;
            Ok((AttrValue::Block(p, len), end))
        }
        DW_FORM_block4 => {
            let (p, len, end) = counted_fixed(sec, off, 4)?;
            Ok((AttrValue::Block(p, len), end))
        }
        DW_FORM_data2 => {
            let (v, p) = fixed(sec, off, 2)?;
            Ok((AttrValue::Udata(v), p))
        }
        DW_FORM_data4 => {
            let (v, p) = fixed(sec, off, 4)?;
            Ok((AttrValue::Udata(v), p))
        }
        DW_FORM_data8 => {
            let (v, p) = fixed(sec, off, 8)?;
            Ok((AttrValue::Udata(v), p))
        }
        DW_FORM_string => {
            let s = read::cstr_at(sec, off)?;
            let len = s.len();
            // The zero byte is at `off + len`, inside `sec`.
            Ok((AttrValue::InlineString(off, len), off + len + 1))
        }
        DW_FORM_block | DW_FORM_exprloc => {
            let (p, len, end) = counted_uleb(sec, off)?;
            if form == DW_FORM_exprloc {
                Ok((AttrValue::Exprloc(p, len), end))
            } else {
                Ok((AttrValue::Block(p, len), end))
            }
        }
        DW_FORM_block1 => {
            let (p, len, end) = counted_fixed(sec, off, 1)?;
            Ok((AttrValue::Block(p, len), end))
        }
        DW_FORM_data1 => {
            let (v, p) = fixed(sec, off, 1)?;
            Ok((AttrValue::Udata(v), p))
        }
        DW_FORM_flag => {
            let (v, p) = fixed(sec, off, 1)?;
            Ok((AttrValue::Flag(v != 0), p))
        }
        DW_FORM_sdata => {
            let (v, p) = sleb(sec, off)?;
            Ok((AttrValue::Sdata(v), p))
        }
        DW_FORM_strp => {
            let (v, p) = fixed(sec, off, enc.offset_size)?;
            Ok((AttrValue::Strp(v), p))
        }
        DW_FORM_udata => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::Udata(v), p))
        }
        DW_FORM_ref_addr => {
            let (v, p) = fixed(sec, off, ref_addr_size(enc))?;
            Ok((AttrValue::InfoRef(v), p))
        }
        DW_FORM_ref1 => {
            let (v, p) = fixed(sec, off, 1)?;
            Ok((AttrValue::UnitRef(v), p))
        }
        DW_FORM_ref2 => {
            let (v, p) = fixed(sec, off, 2)?;
            Ok((AttrValue::UnitRef(v), p))
        }
        DW_FORM_ref4 => {
            let (v, p) = fixed(sec, off, 4)?;
            Ok((AttrValue::UnitRef(v), p))
        }
        DW_FORM_ref8 => {
            let (v, p) = fixed(sec, off, 8)?;
            Ok((AttrValue::UnitRef(v), p))
        }
        DW_FORM_ref_udata => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::UnitRef(v), p))
        }
        DW_FORM_sec_offset => {
            let (v, p) = fixed(sec, off, enc.offset_size)?;
            Ok((AttrValue::SecOffset(v), p))
        }
        DW_FORM_flag_present => Ok((AttrValue::Flag(true), off)),
        DW_FORM_strx | DW_FORM_GNU_str_index => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::StrIndex(v), p))
        }
        DW_FORM_addrx | DW_FORM_GNU_addr_index => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::AddrIndex(v), p))
        }
        DW_FORM_ref_sup4 => {
            let (v, p) = fixed(sec, off, 4)?;
            Ok((AttrValue::SupRef(v), p))
        }
        DW_FORM_strp_sup | DW_FORM_GNU_strp_alt => {
            let (v, p) = fixed(sec, off, enc.offset_size)?;
            Ok((AttrValue::StrpSup(v), p))
        }
        DW_FORM_data16 => {
            let lo = read::u64_le(sec, off)?;
            let hi = read::u64_le(sec, off + 8)?;
            Ok((AttrValue::Data16(lo, hi), off + 16))
        }
        DW_FORM_line_strp => {
            let (v, p) = fixed(sec, off, enc.offset_size)?;
            Ok((AttrValue::LineStrp(v), p))
        }
        DW_FORM_ref_sig8 => {
            let (v, p) = fixed(sec, off, 8)?;
            Ok((AttrValue::Sig8(v), p))
        }
        DW_FORM_implicit_const => Ok((AttrValue::Sdata(implicit_const), off)),
        DW_FORM_loclistx => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::LoclistIndex(v), p))
        }
        DW_FORM_rnglistx => {
            let (v, p) = uleb(sec, off)?;
            Ok((AttrValue::RnglistIndex(v), p))
        }
        DW_FORM_ref_sup8 => {
            let (v, p) = fixed(sec, off, 8)?;
            Ok((AttrValue::SupRef(v), p))
        }
        DW_FORM_strx1 => {
            let (v, p) = fixed(sec, off, 1)?;
            Ok((AttrValue::StrIndex(v), p))
        }
        DW_FORM_strx2 => {
            let (v, p) = fixed(sec, off, 2)?;
            Ok((AttrValue::StrIndex(v), p))
        }
        DW_FORM_strx3 => {
            let v = read::u24_le(sec, off)?;
            Ok((AttrValue::StrIndex(v as u64), off + 3))
        }
        DW_FORM_strx4 => {
            let (v, p) = fixed(sec, off, 4)?;
            Ok((AttrValue::StrIndex(v), p))
        }
        DW_FORM_addrx1 => {
            let (v, p) = fixed(sec, off, 1)?;
            Ok((AttrValue::AddrIndex(v), p))
        }
        DW_FORM_addrx2 => {
            let (v, p) = fixed(sec, off, 2)?;
            Ok((AttrValue::AddrIndex(v), p))
        }
        DW_FORM_addrx3 => {
            let v = read::u24_le(sec, off)?;
            Ok((AttrValue::AddrIndex(v as u64), off + 3))
        }
        DW_FORM_addrx4 => {
            let (v, p) = fixed(sec, off, 4)?;
            Ok((AttrValue::AddrIndex(v), p))
        }
        DW_FORM_GNU_ref_alt => {
            let (v, p) = fixed(sec, off, enc.offset_size)?;
            Ok((AttrValue::SupRef(v), p))
        }
        DW_FORM_LLVM_addrx_offset => {
            let (index, p) = uleb(sec, off)?;
            let (o, q) = fixed(sec, p, 4)?;
            Ok((AttrValue::AddrIndexOffset(index, o), q))
        }
        _ => Err(Error::UnknownForm),
    }
}
