//! `.eh_frame_hdr` (Linux Standard Base, "The .eh_frame_hdr section"):
//! a pointer to `.eh_frame` and a table of (initial location, FDE address)
//! pairs sorted by location, for binary search.
//!
//! `datarel` values in the header are relative to the start of the header,
//! `pcrel` ones to the field itself. The table is searchable only when its
//! entries have a fixed size: a value format of 2, 4 or 8 bytes (or the
//! address size), applied `absptr`, `pcrel` or `datarel`, not indirect.

use crate::consts::*;
use crate::pointer::{format_size, read_encoded, read_encoded_value, Pointer, PointerContext};
use crate::{Error, FrameSection};
use ldb_bytes::read;

/// The fields of an `.eh_frame_hdr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HdrHeader {
    pub version: u8,
    pub eh_frame_ptr_enc: u8,
    pub fde_count_enc: u8,
    pub table_enc: u8,
    /// The address of `.eh_frame`, as encoded.
    pub eh_frame_ptr: Pointer,
    /// Number of table entries; 0 if the count is omitted.
    pub fde_count: u64,
    /// Offset of the table in the header section.
    pub table: usize,
    /// Size of one value of the table (an entry holds two).
    pub value_size: usize,
    /// The table is present, fits in the section and has fixed-size entries.
    pub searchable: bool,
}

/// A parsed `.eh_frame_hdr`.
#[derive(Debug, Clone, Copy)]
pub struct EhFrameHdr<'a> {
    data: &'a [u8],
    ctx: PointerContext,
    header: HdrHeader,
}

/// True if a table encoding gives entries of a fixed size that need no
/// memory read and no base the header does not have.
fn table_encoding_fixed(enc: u8) -> bool {
    if enc == DW_EH_PE_OMIT || enc & DW_EH_PE_INDIRECT != 0 {
        return false;
    }
    let app = enc & DW_EH_PE_APPLICATION_MASK;
    app == DW_EH_PE_ABSPTR || app == DW_EH_PE_PCREL || app == DW_EH_PE_DATAREL
}

/// The FDE count at `p` (0 if omitted) and the offset past it.
fn read_count(data: &[u8], p: usize, enc: u8, ctx: PointerContext) -> Result<(u64, usize), Error> {
    if enc == DW_EH_PE_OMIT {
        Ok((0, p))
    } else {
        read_encoded_value(data, p, enc, ctx)
    }
}

/// The size of one table value and whether the table is searchable.
/// A searchable table must lie inside the section.
fn table_layout(
    data: &[u8],
    table: usize,
    count: u64,
    count_enc: u8,
    table_enc: u8,
    address_size: u8,
) -> Result<(usize, bool), Error> {
    if count_enc == DW_EH_PE_OMIT || !table_encoding_fixed(table_enc) {
        return Ok((0, false));
    }
    let s = match format_size(table_enc & DW_EH_PE_FORMAT_MASK, address_size) {
        Some(s) => s,
        None => return Ok((0, false)),
    };
    if table > data.len() {
        return Err(Error::Truncated);
    }
    let room = (data.len() - table) as u64;
    let need = match count.checked_mul(2 * s as u64) {
        Some(n) => n,
        None => return Err(Error::Truncated),
    };
    if need > room {
        return Err(Error::Truncated);
    }
    Ok((s, true))
}

impl<'a> EhFrameHdr<'a> {
    /// Parses the header. `address` is the load address of the section;
    /// `address_size` the target's (8 for ELF64).
    pub fn parse(data: &'a [u8], address: u64, address_size: u8) -> Result<EhFrameHdr<'a>, Error> {
        let version = read::u8_at(data, 0)?;
        if version != 1 {
            return Err(Error::BadHdrVersion);
        }
        let eh_frame_ptr_enc = read::u8_at(data, 1)?;
        let fde_count_enc = read::u8_at(data, 2)?;
        let table_enc = read::u8_at(data, 3)?;
        let ctx = PointerContext {
            buffer_address: address,
            text: None,
            data: Some(address),
            func: None,
            address_size,
        };
        let (eh_frame_ptr, p) = read_encoded(data, 4, eh_frame_ptr_enc, ctx)?;
        let (fde_count, table) = read_count(data, p, fde_count_enc, ctx)?;
        let (value_size, searchable) = table_layout(
            data,
            table,
            fde_count,
            fde_count_enc,
            table_enc,
            address_size,
        )?;
        Ok(EhFrameHdr {
            data,
            ctx,
            header: HdrHeader {
                version,
                eh_frame_ptr_enc,
                fde_count_enc,
                table_enc,
                eh_frame_ptr,
                fde_count,
                table,
                value_size,
                searchable,
            },
        })
    }

    pub fn header(self) -> HdrHeader {
        self.header
    }

    /// Entry `i` of the table: (initial location, FDE address).
    pub fn entry(self, i: u64) -> Result<(u64, u64), Error> {
        let h = self.header;
        if !h.searchable {
            return Err(Error::NotSearchable);
        }
        if i >= h.fde_count {
            return Err(Error::IndexOutOfRange);
        }
        // i < fde_count and the whole table was checked to fit, so neither
        // the products nor the sum can overflow; checked anyway (the size of
        // an entry too: `entry` must not rely on `parse` for its totality).
        let entry_size = match (h.value_size as u64).checked_mul(2) {
            Some(s) => s,
            None => return Err(Error::Truncated),
        };
        let off = match i.checked_mul(entry_size) {
            Some(o) => o,
            None => return Err(Error::Truncated),
        };
        let off = crate::add(h.table, crate::to_usize(off)?)?;
        let (loc, q) = read_encoded_value(self.data, off, h.table_enc, self.ctx)?;
        let (fde, _q) = read_encoded_value(self.data, q, h.table_enc, self.ctx)?;
        Ok((loc, fde))
    }

    /// The number of table entries whose location is at most `pc`, assuming
    /// the table is sorted. A binary search: `hi - lo` shrinks every turn.
    fn count_at_most(self, pc: u64) -> Result<u64, Error> {
        let mut lo: u64 = 0;
        let mut hi: u64 = self.header.fde_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let (loc, _fde) = self.entry(mid)?;
            if loc <= pc {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }

    /// The table entry with the greatest location at most `pc`: the only
    /// FDE that can cover `pc`, if the table is sorted. The FDE itself is
    /// not read, so it may not cover `pc` (see `find_fde`).
    pub fn lookup(self, pc: u64) -> Result<Option<(u64, u64)>, Error> {
        if !self.header.searchable {
            return Err(Error::NotSearchable);
        }
        let n = self.count_at_most(pc)?;
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(self.entry(n - 1)?))
    }
}

/// The section offset in `eh_frame` of the FDE covering `pc`: through the
/// header's table when it is searchable, by a linear scan of `eh_frame`
/// otherwise. `Ok(None)` if no FDE covers `pc`.
pub fn find_fde(hdr: EhFrameHdr, eh_frame: FrameSection, pc: u64) -> Result<Option<usize>, Error> {
    if !hdr.header.searchable {
        return eh_frame.find_fde_linear(pc);
    }
    match hdr.lookup(pc)? {
        None => Ok(None),
        Some((_loc, addr)) => {
            let off = eh_frame.offset_of(addr)?;
            let (f, _c) = eh_frame.fde_at(off)?;
            if f.contains(pc) {
                Ok(Some(off))
            } else {
                Ok(None)
            }
        }
    }
}
