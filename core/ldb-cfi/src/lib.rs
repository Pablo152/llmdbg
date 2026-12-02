//! Call-frame information: `.eh_frame`, `.debug_frame` (CIE versions 1, 3
//! and 4, 32- and 64-bit lengths) and `.eh_frame_hdr`, little-endian.
//!
//! - `FrameSection` wraps the bytes of `.eh_frame` or `.debug_frame` and the
//!   addresses encoded pointers need (`Bases`). It parses entries by offset
//!   (`entry_header`, `cie_at`, `fde_at`) and finds the FDE covering a PC by
//!   a linear scan (`find_fde_linear`).
//! - `EhFrameHdr` parses `.eh_frame_hdr` and binary-searches its sorted table
//!   (`lookup`); `find_fde` combines it with an `.eh_frame` section.
//! - `program` holds the call-frame instruction interpreter: it runs a CIE's
//!   initial instructions and an FDE's instructions up to a target PC into an
//!   `UnwindContext`, whose current row gives the CFA rule and one rule per
//!   register. Expressions are returned as (offset, length) in the section,
//!   for the DWARF expression evaluator; nothing here reads target memory.
//!
//! Everything allocates nothing and borrows the section. Every offset,
//! length, encoding and instruction is untrusted: no function here panics,
//! each access is bounds-checked, and failures come back as `Error`.
//! Arithmetic: section offsets and code locations are checked (an overflow
//! is an error); target addresses from encoded pointers and register offsets
//! wrap modulo 2^64, which is their meaning (see `pointer` and `program`).
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`: plain
//! `while` loops, at most one loop per function and at the top of its body,
//! loops that carry only plain values, `Copy` structs passed by value.

pub mod consts;
pub mod hdr;
pub mod pointer;
pub mod program;

use consts::*;
use ldb_bytes::{leb128, read};

pub use hdr::{find_fde, EhFrameHdr, HdrHeader};
pub use pointer::{Pointer, PointerContext};
pub use program::{CfaRule, Program, RegRule, RuleSet, Step, UnwindContext, MAX_REGS, MAX_STACK};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A read went past the end of an entry or the section, or an offset
    /// computation overflowed.
    Truncated,
    /// A length field holds a reserved value (0xfffffff0 to 0xfffffffe), or
    /// is too short for the fields every entry has.
    BadLength,
    /// A CIE version other than 1, 3 or 4.
    BadVersion,
    /// An augmentation string that does not start with `z` (and is not
    /// empty): its data cannot be skipped.
    UnknownAugmentation,
    /// An unknown or unusable `DW_EH_PE_*` encoding.
    BadPointerEncoding,
    /// `DW_EH_PE_indirect` where a direct address is required.
    IndirectPointer,
    /// `textrel`, `datarel` or `funcrel` without that base address.
    MissingBase,
    /// An address size other than 4 or 8.
    BadAddressSize,
    /// A segment selector size other than 0 to 8.
    BadSegmentSize,
    /// An FDE's CIE pointer does not lead to a CIE.
    BadCiePointer,
    /// `cie_at` was given an offset that holds no CIE.
    NotCie,
    /// `fde_at` was given an offset that holds no FDE.
    NotFde,
    /// A LEB128 number does not fit in 64 bits.
    Leb128Overflow,
    /// A file value does not fit in this host's `usize`.
    ValueTooLarge,
    /// A rule for a register number of `MAX_REGS` or more.
    RegisterOutOfRange,
    /// `DW_CFA_remember_state` with `MAX_STACK` states already remembered.
    StackOverflow,
    /// `DW_CFA_restore_state` with no remembered state.
    StackUnderflow,
    /// `DW_CFA_def_cfa_offset*` while the CFA rule is not register+offset.
    BadCfaRule,
    /// Advancing the location overflowed 64 bits.
    AddressOverflow,
    /// `DW_CFA_set_loc` moving the location backwards.
    BadSetLoc,
    /// An instruction that is only meaningful in an FDE (a location change
    /// or `DW_CFA_restore*`) in a CIE's initial instructions.
    InstructionInCie,
    /// The PC is not inside the FDE's range.
    PcOutOfRange,
    /// A recognised instruction this interpreter does not support
    /// (`DW_CFA_GNU_window_save` / `DW_CFA_AARCH64_negate_ra_state`,
    /// `DW_CFA_AARCH64_negate_ra_state_with_pc`, `DW_CFA_MIPS_advance_loc8`).
    Unsupported,
    /// An unknown instruction opcode.
    UnknownInstruction,
    /// A step did not advance. `Program::step` never does this; the checks
    /// in loops make their termination evident.
    NoProgress,
    /// An `.eh_frame_hdr` version other than 1.
    BadHdrVersion,
    /// The `.eh_frame_hdr` has no table that can be binary-searched.
    NotSearchable,
    /// A table index past the end of the `.eh_frame_hdr` table.
    IndexOutOfRange,
    /// An FDE address that is not inside the frame section.
    BadFdePointer,
}

impl From<read::Error> for Error {
    fn from(_e: read::Error) -> Error {
        Error::Truncated
    }
}

/// Maps a LEB128 error. Not a second `From` impl: Aeneas names trait impls
/// after the source type's last path segment, and `read::Error` and
/// `leb128::Error` would clash.
fn leb_error(e: leb128::Error) -> Error {
    match e {
        leb128::Error::Truncated => Error::Truncated,
        leb128::Error::Overflow => Error::Leb128Overflow,
    }
}

// ---------------------------------------------------------------- helpers

pub(crate) fn add(a: usize, b: usize) -> Result<usize, Error> {
    match a.checked_add(b) {
        Some(x) => Ok(x),
        None => Err(Error::Truncated),
    }
}

pub(crate) fn to_usize(v: u64) -> Result<usize, Error> {
    match read::usize_from_u64(v) {
        Ok(x) => Ok(x),
        Err(_) => Err(Error::ValueTooLarge),
    }
}

pub(crate) fn uleb(buf: &[u8], off: usize) -> Result<(u64, usize), Error> {
    match leb128::read_unsigned(buf, off) {
        Ok(x) => Ok(x),
        Err(e) => Err(leb_error(e)),
    }
}

pub(crate) fn sleb(buf: &[u8], off: usize) -> Result<(i64, usize), Error> {
    match leb128::read_signed(buf, off) {
        Ok(x) => Ok(x),
        Err(e) => Err(leb_error(e)),
    }
}

// --------------------------------------------------------------- sections

/// Which section the bytes come from. The two differ in the CIE id, the
/// meaning of an FDE's CIE pointer, and the terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// `.eh_frame`: CIE id 0, CIE pointer relative to itself (always 4
    /// bytes), a zero length ends the section.
    EhFrame,
    /// `.debug_frame`: CIE id all ones, CIE pointer a section offset of the
    /// format's offset size.
    DebugFrame,
}

/// Addresses that encoded pointers are relative to, and the address size.
#[derive(Debug, Clone, Copy)]
pub struct Bases {
    /// Load address of byte 0 of the section (`sh_addr`), for `pcrel`.
    pub section: u64,
    /// Base of `DW_EH_PE_textrel`, if known.
    pub text: Option<u64>,
    /// Base of `DW_EH_PE_datarel`, if known.
    pub data: Option<u64>,
    /// Address size of the target (8 for ELF64), used for `absptr` and for
    /// `.debug_frame` CIEs before version 4, which do not record it.
    pub address_size: u8,
}

/// A `.eh_frame` or `.debug_frame` section.
#[derive(Debug, Clone, Copy)]
pub struct FrameSection<'a> {
    data: &'a [u8],
    kind: SectionKind,
    bases: Bases,
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Cie,
    /// An FDE, with the section offset of its CIE (not yet checked).
    Fde(usize),
    /// A zero length field.
    Terminator,
}

/// The framing of an entry: its length and id fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryHeader {
    /// Section offset of the length field.
    pub offset: usize,
    /// Size of the length field: 4, or 12 for 64-bit DWARF.
    pub length_size: usize,
    /// 4 or 8.
    pub offset_size: u8,
    pub kind: EntryKind,
    /// Section offset just past the CIE id or CIE pointer (for a terminator,
    /// equal to `end`).
    pub content: usize,
    /// Section offset just past the entry: where the next one starts.
    pub end: usize,
}

/// A Common Information Entry. Offsets are section offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cie {
    pub offset: usize,
    pub end: usize,
    pub offset_size: u8,
    pub version: u8,
    /// Offset and length (without the zero byte) of the augmentation string.
    pub augmentation: usize,
    pub augmentation_len: usize,
    /// From the CIE in version 4, else from `Bases::address_size`.
    pub address_size: u8,
    pub segment_selector_size: u8,
    pub code_alignment_factor: u64,
    pub data_alignment_factor: i64,
    pub return_address_register: u64,
    /// The augmentation string starts with `z`: there is augmentation data,
    /// and every FDE of this CIE has augmentation data too.
    pub has_augmentation_data: bool,
    /// Offset and length of the augmentation data (0, 0 without `z`).
    pub augmentation_data: usize,
    pub augmentation_data_len: usize,
    /// `R`: encoding of FDE addresses; `DW_EH_PE_absptr` without it.
    pub fde_encoding: u8,
    /// `L`: encoding of the LSDA pointer in FDEs; `DW_EH_PE_omit` without it.
    pub lsda_encoding: u8,
    /// `P`: encoding and value of the personality routine pointer.
    pub personality_encoding: u8,
    pub personality: Pointer,
    /// `S`: a signal frame (the PC is not a return address).
    pub signal_frame: bool,
    /// `B`: AArch64 branch target identification.
    pub bti: bool,
    /// `G`: AArch64 memory tagging of the stack frame.
    pub mte_tagged: bool,
    /// Offset of the initial instructions; they end at `end`.
    pub instructions: usize,
}

/// A Frame Description Entry. Offsets are section offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fde {
    pub offset: usize,
    pub end: usize,
    pub offset_size: u8,
    pub cie_offset: usize,
    pub initial_location: u64,
    pub address_range: u64,
    /// Offset and length of the augmentation data (0, 0 if the CIE has no
    /// `z`).
    pub augmentation_data: usize,
    pub augmentation_data_len: usize,
    /// The LSDA pointer, `Pointer::Omitted` if there is none.
    pub lsda: Pointer,
    /// Offset of the instructions; they end at `end`.
    pub instructions: usize,
}

impl Fde {
    /// One past the last address covered, saturated at `u64::MAX` (a
    /// tombstone start address plus a range must not fail the whole scan).
    /// (`checked_add` + `unwrap_or`, both modeled by Aeneas; `saturating_add`
    /// is untested there.)
    #[allow(clippy::manual_saturating_arithmetic)]
    pub fn end_address(self) -> u64 {
        self.initial_location
            .checked_add(self.address_range)
            .unwrap_or(u64::MAX)
    }

    /// True if `pc` is in `[initial_location, end_address())`. With a
    /// saturated end, `u64::MAX` itself is not covered, so every row has an
    /// end above the PCs it covers.
    pub fn contains(self, pc: u64) -> bool {
        pc >= self.initial_location && pc < self.end_address()
    }
}

/// What the augmentation data of a CIE says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Augmentation {
    fde_encoding: u8,
    lsda_encoding: u8,
    personality_encoding: u8,
    personality: Pointer,
    signal_frame: bool,
    bti: bool,
    mte_tagged: bool,
}

const NO_AUGMENTATION: Augmentation = Augmentation {
    fde_encoding: DW_EH_PE_ABSPTR,
    lsda_encoding: DW_EH_PE_OMIT,
    personality_encoding: DW_EH_PE_OMIT,
    personality: Pointer::Omitted,
    signal_frame: false,
    bti: false,
    mte_tagged: false,
};

/// Reads one encoding byte and checks it.
fn encoding_at(buf: &[u8], off: usize) -> Result<u8, Error> {
    let e = read::u8_at(buf, off)?;
    if pointer::encoding_valid(e) {
        Ok(e)
    } else {
        Err(Error::BadPointerEncoding)
    }
}

/// Interprets the augmentation string characters at `s..s_end` (just past
/// the `z`) against the augmentation data at `data`. `buf` ends with the
/// augmentation data, so nothing is read past it. An unknown character
/// stops the interpretation: the rest of the data is skipped by its length.
fn augmentation(
    buf: &[u8],
    s: usize,
    s_end: usize,
    data: usize,
    ctx: PointerContext,
) -> Result<Augmentation, Error> {
    let mut a = NO_AUGMENTATION;
    let mut i = s;
    let mut p = data;
    while i < s_end {
        let c = read::u8_at(buf, i)?;
        if c == b'R' {
            a.fde_encoding = encoding_at(buf, p)?;
            p = add(p, 1)?;
        } else if c == b'L' {
            a.lsda_encoding = encoding_at(buf, p)?;
            p = add(p, 1)?;
        } else if c == b'P' {
            let enc = encoding_at(buf, p)?;
            let (ptr, q) = pointer::read_encoded(buf, add(p, 1)?, enc, ctx)?;
            a.personality_encoding = enc;
            a.personality = ptr;
            p = q;
        } else if c == b'S' {
            a.signal_frame = true;
        } else if c == b'B' {
            a.bti = true;
        } else if c == b'G' {
            a.mte_tagged = true;
        } else {
            return Ok(a);
        }
        i += 1;
    }
    Ok(a)
}

/// The address and segment selector sizes of a CIE: read at `p` in version
/// 4, `default` and 0 before. Returns them and the offset past them.
/// (Each branchy read is its own function: a `?` inside a branch that binds
/// variables makes Aeneas copy the rest of the caller into every branch.)
fn cie_address_size(
    buf: &[u8],
    p: usize,
    version: u8,
    default: u8,
) -> Result<(u8, u8, usize), Error> {
    let (asz, seg, q) = if version >= 4 {
        (
            read::u8_at(buf, p)?,
            read::u8_at(buf, add(p, 1)?)?,
            add(p, 2)?,
        )
    } else {
        (default, 0, p)
    };
    if asz != 4 && asz != 8 {
        return Err(Error::BadAddressSize);
    }
    if seg > 8 {
        return Err(Error::BadSegmentSize);
    }
    Ok((asz, seg, q))
}

/// The return address register: a byte in version 1, ULEB128 after.
fn return_address_register(buf: &[u8], p: usize, version: u8) -> Result<(u64, usize), Error> {
    if version == 1 {
        Ok((read::u8_at(buf, p)? as u64, add(p, 1)?))
    } else {
        uleb(buf, p)
    }
}

/// The augmentation data of a CIE at `p`, for the augmentation string at
/// `aug` of length `aug_len`. Returns what it says, the data's offset and
/// length (0, 0 for an empty string), and the offset past it.
fn cie_augmentation(
    buf: &[u8],
    aug: usize,
    aug_len: usize,
    p: usize,
    ctx: PointerContext,
) -> Result<(Augmentation, usize, usize, usize), Error> {
    if aug_len == 0 {
        return Ok((NO_AUGMENTATION, 0, 0, p));
    }
    if read::u8_at(buf, aug)? != b'z' {
        return Err(Error::UnknownAugmentation);
    }
    let (alen, q) = uleb(buf, p)?;
    let alen = to_usize(alen)?;
    let aend = read::range_end(buf, q, alen)?;
    let s = add(aug, 1)?;
    let s_end = add(aug, aug_len)?;
    let a = augmentation(&buf[..aend], s, s_end, q, ctx)?;
    Ok((a, q, alen, aend))
}

/// The augmentation data of an FDE at `p` (only if its CIE has `z`): the
/// LSDA pointer, the data's offset and length, and the offset past it.
fn fde_augmentation(
    buf: &[u8],
    p: usize,
    cie: Cie,
    ctx: PointerContext,
) -> Result<(Pointer, usize, usize, usize), Error> {
    if !cie.has_augmentation_data {
        return Ok((Pointer::Omitted, 0, 0, p));
    }
    let (alen, q) = uleb(buf, p)?;
    let alen = to_usize(alen)?;
    let aend = read::range_end(buf, q, alen)?;
    let (l, _q) = pointer::read_encoded(&buf[..aend], q, cie.lsda_encoding, ctx)?;
    Ok((l, q, alen, aend))
}

/// Reads a length field at `off`: (length field size, offset size,
/// length). The caller has excluded the terminator (0).
fn entry_length(d: &[u8], off: usize, len32: u32) -> Result<(usize, u8, u64), Error> {
    if len32 == 0xffff_ffff {
        Ok((12, 8, read::u64_le(d, add(off, 4)?)?))
    } else if len32 >= 0xffff_fff0 {
        Err(Error::BadLength)
    } else {
        Ok((4, 4, len32 as u64))
    }
}

impl<'a> FrameSection<'a> {
    /// The contents of `.eh_frame`.
    pub fn eh_frame(data: &'a [u8], bases: Bases) -> FrameSection<'a> {
        FrameSection {
            data,
            kind: SectionKind::EhFrame,
            bases,
        }
    }

    /// The contents of `.debug_frame`.
    pub fn debug_frame(data: &'a [u8], bases: Bases) -> FrameSection<'a> {
        FrameSection {
            data,
            kind: SectionKind::DebugFrame,
            bases,
        }
    }

    pub fn data(self) -> &'a [u8] {
        self.data
    }

    pub fn kind(self) -> SectionKind {
        self.kind
    }

    pub fn bases(self) -> Bases {
        self.bases
    }

    /// The pointer context for decoding inside this section.
    pub fn pointer_context(self, address_size: u8, func: Option<u64>) -> PointerContext {
        PointerContext {
            buffer_address: self.bases.section,
            text: self.bases.text,
            data: self.bases.data,
            func,
            address_size,
        }
    }

    /// The section offset of the target address `addr` (as found in
    /// `.eh_frame_hdr`).
    pub fn offset_of(self, addr: u64) -> Result<usize, Error> {
        if addr < self.bases.section {
            return Err(Error::BadFdePointer);
        }
        let off = match read::usize_from_u64(addr - self.bases.section) {
            Ok(o) => o,
            Err(_) => return Err(Error::BadFdePointer),
        };
        if off >= self.data.len() {
            return Err(Error::BadFdePointer);
        }
        Ok(off)
    }

    /// Reads the CIE id or CIE pointer at `id_offset` of an entry that ends
    /// at `entry.len()`: the entry's kind and the offset past the field.
    fn entry_id(
        self,
        entry: &[u8],
        id_offset: usize,
        offset_size: u8,
    ) -> Result<(EntryKind, usize), Error> {
        if self.kind == SectionKind::EhFrame {
            let id = read::u32_le(entry, id_offset)?;
            if id == 0 {
                return Ok((EntryKind::Cie, id_offset + 4));
            }
            match id_offset.checked_sub(id as usize) {
                Some(c) => Ok((EntryKind::Fde(c), id_offset + 4)),
                None => Err(Error::BadCiePointer),
            }
        } else if offset_size == 8 {
            let id = read::u64_le(entry, id_offset)?;
            if id == u64::MAX {
                return Ok((EntryKind::Cie, id_offset + 8));
            }
            match read::usize_from_u64(id) {
                Ok(c) => Ok((EntryKind::Fde(c), id_offset + 8)),
                Err(_) => Err(Error::BadCiePointer),
            }
        } else {
            let id = read::u32_le(entry, id_offset)?;
            if id == 0xffff_ffff {
                Ok((EntryKind::Cie, id_offset + 4))
            } else {
                Ok((EntryKind::Fde(id as usize), id_offset + 4))
            }
        }
    }

    /// Reads the length and id fields of the entry at `off`.
    pub fn entry_header(self, off: usize) -> Result<EntryHeader, Error> {
        let d = self.data;
        let len32 = read::u32_le(d, off)?;
        if len32 == 0 {
            let end = add(off, 4)?;
            return Ok(EntryHeader {
                offset: off,
                length_size: 4,
                offset_size: 4,
                kind: EntryKind::Terminator,
                content: end,
                end,
            });
        }
        let (length_size, offset_size, length) = entry_length(d, off, len32)?;
        let id_offset = add(off, length_size)?;
        let end = read::range_end(d, id_offset, to_usize(length)?)?;
        let (kind, content) = self.entry_id(&d[..end], id_offset, offset_size)?;
        Ok(EntryHeader {
            offset: off,
            length_size,
            offset_size,
            kind,
            content,
            end,
        })
    }

    /// The offset of the entry after the one at `off`. Reads only the length
    /// and id, so it also steps over entries whose body is malformed.
    pub fn next_entry_offset(self, off: usize) -> Result<usize, Error> {
        Ok(self.entry_header(off)?.end)
    }

    /// Parses the CIE at `off`.
    pub fn cie_at(self, off: usize) -> Result<Cie, Error> {
        let h = self.entry_header(off)?;
        match h.kind {
            EntryKind::Cie => {}
            _ => return Err(Error::NotCie),
        }
        let buf = &self.data[..h.end];
        let version = read::u8_at(buf, h.content)?;
        if version != 1 && version != 3 && version != 4 {
            return Err(Error::BadVersion);
        }
        let aug = add(h.content, 1)?;
        let aug_len = read::cstr_at(buf, aug)?.len();
        let p = add(add(aug, aug_len)?, 1)?;
        let (address_size, segment_selector_size, p) =
            cie_address_size(buf, p, version, self.bases.address_size)?;
        let (caf, p) = uleb(buf, p)?;
        let (daf, p) = sleb(buf, p)?;
        let (ra, p) = return_address_register(buf, p, version)?;
        let ctx = self.pointer_context(address_size, None);
        let (a, aug_data, aug_data_len, p) = cie_augmentation(buf, aug, aug_len, p, ctx)?;
        Ok(Cie {
            offset: off,
            end: h.end,
            offset_size: h.offset_size,
            version,
            augmentation: aug,
            augmentation_len: aug_len,
            address_size,
            segment_selector_size,
            code_alignment_factor: caf,
            data_alignment_factor: daf,
            return_address_register: ra,
            has_augmentation_data: aug_len > 0,
            augmentation_data: aug_data,
            augmentation_data_len: aug_data_len,
            fde_encoding: a.fde_encoding,
            lsda_encoding: a.lsda_encoding,
            personality_encoding: a.personality_encoding,
            personality: a.personality,
            signal_frame: a.signal_frame,
            bti: a.bti,
            mte_tagged: a.mte_tagged,
            instructions: p,
        })
    }

    /// The augmentation string of a CIE, without the zero byte.
    pub fn augmentation_string(self, cie: Cie) -> Result<&'a [u8], Error> {
        Ok(read::sub(
            self.data,
            cie.augmentation,
            cie.augmentation_len,
        )?)
    }

    /// Parses the FDE at `off` and the CIE it points to.
    pub fn fde_at(self, off: usize) -> Result<(Fde, Cie), Error> {
        let h = self.entry_header(off)?;
        let cie_offset = match h.kind {
            EntryKind::Fde(c) => c,
            _ => return Err(Error::NotFde),
        };
        // An FDE that points at itself or at another FDE is rejected by
        // `cie_at`, which follows no pointer: no chain, no loop.
        let cie = match self.cie_at(cie_offset) {
            Ok(c) => c,
            Err(Error::NotCie) => return Err(Error::BadCiePointer),
            Err(e) => return Err(e),
        };
        let buf = &self.data[..h.end];
        let p = read::range_end(buf, h.content, cie.segment_selector_size as usize)?;
        let ctx = self.pointer_context(cie.address_size, None);
        let (initial, p) = pointer::read_encoded_value(buf, p, cie.fde_encoding, ctx)?;
        // The range uses only the value format of the encoding.
        let fmt = cie.fde_encoding & DW_EH_PE_FORMAT_MASK;
        let (range, p) = pointer::read_value(buf, p, fmt, cie.address_size)?;
        let range = if cie.address_size == 4 {
            range & 0xffff_ffff
        } else {
            range
        };
        let fctx = self.pointer_context(cie.address_size, Some(initial));
        let (lsda, aug_data, aug_data_len, p) = fde_augmentation(buf, p, cie, fctx)?;
        let fde = Fde {
            offset: off,
            end: h.end,
            offset_size: h.offset_size,
            cie_offset,
            initial_location: initial,
            address_range: range,
            augmentation_data: aug_data,
            augmentation_data_len: aug_data_len,
            lsda,
            instructions: p,
        };
        Ok((fde, cie))
    }

    /// The first FDE, in section order, whose range contains `pc`; its
    /// section offset. In `.eh_frame` a terminator ends the search, as in
    /// the GNU unwinder; in `.debug_frame` it is stepped over. Any malformed
    /// entry before the match is an error.
    pub fn find_fde_linear(self, pc: u64) -> Result<Option<usize>, Error> {
        let mut off: usize = 0;
        while off < self.data.len() {
            let h = self.entry_header(off)?;
            // Every entry is at least 4 bytes long.
            if h.end <= off {
                return Err(Error::NoProgress);
            }
            match h.kind {
                EntryKind::Terminator => {
                    if self.kind == SectionKind::EhFrame {
                        return Ok(None);
                    }
                }
                EntryKind::Cie => {}
                EntryKind::Fde(_) => {
                    let (f, _c) = self.fde_at(off)?;
                    if f.contains(pc) {
                        return Ok(Some(off));
                    }
                }
            }
            off = h.end;
        }
        Ok(None)
    }
}
