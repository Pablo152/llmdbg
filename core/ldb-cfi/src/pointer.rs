//! Encoded pointers (`DW_EH_PE_*`), as used by `.eh_frame` augmentations,
//! `DW_CFA_set_loc` in `.eh_frame`, and `.eh_frame_hdr`.
//!
//! An encoding byte has a value format (low four bits), an application
//! (bits 4 to 6) and the `indirect` flag (bit 7); `0xff` means the value is
//! omitted. Arithmetic on the result is modulo 2^64, and modulo 2^32 when the
//! address size is 4: these are target addresses, and `pcrel` values are
//! negative offsets by design, so wrapping is the meaning, not an accident.

use crate::consts::*;
use crate::{add, sleb, uleb, Error};
use ldb_bytes::read;

/// A decoded pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// The encoding was `DW_EH_PE_omit`; nothing was read.
    Omitted,
    /// The pointer value.
    Value(u64),
    /// `DW_EH_PE_indirect`: the pointer is stored in target memory at this
    /// address. Reading it is the caller's job (the core reads no memory).
    Indirect(u64),
}

/// The base addresses an encoding's application may refer to.
#[derive(Debug, Clone, Copy)]
pub struct PointerContext {
    /// The target address of byte 0 of the buffer being decoded; `pcrel`
    /// values are relative to the address of the value itself.
    pub buffer_address: u64,
    /// `DW_EH_PE_textrel` base, if known.
    pub text: Option<u64>,
    /// `DW_EH_PE_datarel` base, if known. For `.eh_frame_hdr` this is the
    /// address of the header itself.
    pub data: Option<u64>,
    /// `DW_EH_PE_funcrel` base: the start of the current function, if any.
    pub func: Option<u64>,
    /// Size in bytes of `DW_EH_PE_absptr` and `DW_EH_PE_signed`: 4 or 8.
    pub address_size: u8,
}

/// The size of a fixed-size value format, or `None` for LEB128 and unknown
/// formats.
pub fn format_size(format: u8, address_size: u8) -> Option<usize> {
    if format == DW_EH_PE_ABSPTR || format == DW_EH_PE_SIGNED {
        Some(address_size as usize)
    } else if format == DW_EH_PE_UDATA2 || format == DW_EH_PE_SDATA2 {
        Some(2)
    } else if format == DW_EH_PE_UDATA4 || format == DW_EH_PE_SDATA4 {
        Some(4)
    } else if format == DW_EH_PE_UDATA8 || format == DW_EH_PE_SDATA8 {
        Some(8)
    } else {
        None
    }
}

/// True if `enc` is `DW_EH_PE_omit` or a known combination of value format
/// and application (any indirect flag).
#[allow(clippy::manual_range_contains)]
pub fn encoding_valid(enc: u8) -> bool {
    if enc == DW_EH_PE_OMIT {
        return true;
    }
    let fmt = enc & DW_EH_PE_FORMAT_MASK;
    let app = enc & DW_EH_PE_APPLICATION_MASK;
    // Not `let ok = a || b`: a boolean bound to a variable translates to
    // Lean that does not typecheck (docs/aeneas-notes.md, ldb-line).
    if app > DW_EH_PE_ALIGNED {
        return false;
    }
    if fmt <= DW_EH_PE_UDATA8 {
        return true;
    }
    fmt >= DW_EH_PE_SIGNED && fmt <= DW_EH_PE_SDATA8
}

/// Reads an address-sized unsigned value.
pub(crate) fn read_address(
    buf: &[u8],
    off: usize,
    address_size: u8,
) -> Result<(u64, usize), Error> {
    if address_size == 8 {
        Ok((read::u64_le(buf, off)?, add(off, 8)?))
    } else if address_size == 4 {
        Ok((read::u32_le(buf, off)? as u64, add(off, 4)?))
    } else {
        Err(Error::BadAddressSize)
    }
}

/// Reads a value in format `format` (the low four bits of an encoding).
/// Signed formats are sign-extended to 64 bits.
pub fn read_value(
    buf: &[u8],
    off: usize,
    format: u8,
    address_size: u8,
) -> Result<(u64, usize), Error> {
    if format == DW_EH_PE_ABSPTR {
        read_address(buf, off, address_size)
    } else if format == DW_EH_PE_SIGNED {
        let (v, q) = read_address(buf, off, address_size)?;
        if address_size == 4 {
            Ok(((v as u32) as i32 as i64 as u64, q))
        } else {
            Ok((v, q))
        }
    } else if format == DW_EH_PE_ULEB128 {
        uleb(buf, off)
    } else if format == DW_EH_PE_SLEB128 {
        let (v, q) = sleb(buf, off)?;
        Ok((v as u64, q))
    } else if format == DW_EH_PE_UDATA2 {
        Ok((read::u16_le(buf, off)? as u64, add(off, 2)?))
    } else if format == DW_EH_PE_SDATA2 {
        Ok((read::u16_le(buf, off)? as i16 as i64 as u64, add(off, 2)?))
    } else if format == DW_EH_PE_UDATA4 {
        Ok((read::u32_le(buf, off)? as u64, add(off, 4)?))
    } else if format == DW_EH_PE_SDATA4 {
        Ok((read::u32_le(buf, off)? as i32 as i64 as u64, add(off, 4)?))
    } else if format == DW_EH_PE_UDATA8 || format == DW_EH_PE_SDATA8 {
        Ok((read::u64_le(buf, off)?, add(off, 8)?))
    } else {
        Err(Error::BadPointerEncoding)
    }
}

/// Number of padding bytes that bring `addr` to a multiple of `size`
/// (`size` is 4 or 8).
fn align_padding(addr: u64, size: u8) -> usize {
    if size == 0 {
        return 0;
    }
    let s = size as u64;
    let r = addr % s;
    if r == 0 {
        0
    } else {
        (s - r) as usize
    }
}

/// Where the value starts: `off`, or for `aligned` the next multiple of the
/// address size (as a target address).
fn value_start(off: usize, app: u8, ctx: PointerContext) -> Result<usize, Error> {
    if app == DW_EH_PE_ALIGNED {
        let here = ctx.buffer_address.wrapping_add(off as u64);
        add(off, align_padding(here, ctx.address_size))
    } else {
        Ok(off)
    }
}

/// The base address of application `app` for a value at offset `p`.
fn application_base(app: u8, p: usize, ctx: PointerContext) -> Result<u64, Error> {
    if app == DW_EH_PE_ABSPTR || app == DW_EH_PE_ALIGNED {
        Ok(0)
    } else if app == DW_EH_PE_PCREL {
        Ok(ctx.buffer_address.wrapping_add(p as u64))
    } else if app == DW_EH_PE_TEXTREL {
        match ctx.text {
            Some(b) => Ok(b),
            None => Err(Error::MissingBase),
        }
    } else if app == DW_EH_PE_DATAREL {
        match ctx.data {
            Some(b) => Ok(b),
            None => Err(Error::MissingBase),
        }
    } else if app == DW_EH_PE_FUNCREL {
        match ctx.func {
            Some(b) => Ok(b),
            None => Err(Error::MissingBase),
        }
    } else {
        Err(Error::BadPointerEncoding)
    }
}

/// Reads a pointer with encoding `enc` at `off` in `buf`. Returns the
/// pointer and the offset just past it. `DW_EH_PE_omit` reads nothing.
pub fn read_encoded(
    buf: &[u8],
    off: usize,
    enc: u8,
    ctx: PointerContext,
) -> Result<(Pointer, usize), Error> {
    if enc == DW_EH_PE_OMIT {
        return Ok((Pointer::Omitted, off));
    }
    if ctx.address_size != 4 && ctx.address_size != 8 {
        return Err(Error::BadAddressSize);
    }
    let fmt = enc & DW_EH_PE_FORMAT_MASK;
    let app = enc & DW_EH_PE_APPLICATION_MASK;
    let p = value_start(off, app, ctx)?;
    let (raw, q) = read_value(buf, p, fmt, ctx.address_size)?;
    let base = application_base(app, p, ctx)?;
    let v = base.wrapping_add(raw);
    let v = if ctx.address_size == 4 {
        v & 0xffff_ffff
    } else {
        v
    };
    if enc & DW_EH_PE_INDIRECT != 0 {
        Ok((Pointer::Indirect(v), q))
    } else {
        Ok((Pointer::Value(v), q))
    }
}

/// Like `read_encoded`, but the pointer must be a direct value: `omit` and
/// `indirect` are errors. For fields that must hold an address the core can
/// use without reading target memory (FDE start, `DW_CFA_set_loc`,
/// `.eh_frame_hdr` fields).
pub fn read_encoded_value(
    buf: &[u8],
    off: usize,
    enc: u8,
    ctx: PointerContext,
) -> Result<(u64, usize), Error> {
    let (p, q) = read_encoded(buf, off, enc, ctx)?;
    match p {
        Pointer::Value(v) => Ok((v, q)),
        Pointer::Omitted => Err(Error::BadPointerEncoding),
        Pointer::Indirect(_) => Err(Error::IndirectPointer),
    }
}
