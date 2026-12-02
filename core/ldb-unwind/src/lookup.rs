//! Finding the call-frame row for a PC in the sections the caller passed,
//! and copying the rules the unwinder needs out of the (large, caller-owned)
//! `UnwindContext`.

use crate::x86_64::{ADDRESS_SIZE, NREGS, PC};
use crate::{SectionInfo, Sections};
use ldb_cfi::{find_fde, Bases, CfaRule, EhFrameHdr, Error, FrameSection, RegRule, UnwindContext};

/// Which section the row came from (expression offsets refer to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    EhFrame,
    DebugFrame,
}

/// The rules of one row, for the registers of a frame.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub source: Source,
    pub cfa: CfaRule,
    /// Slot 0: the rule of the CIE's return address column. Slot `k >= 1`:
    /// the rule of register `k - 1` (see `slot_reg`).
    pub rules: [RegRule; NREGS],
    /// The CIE has the `S` augmentation: a signal trampoline.
    pub signal: bool,
    /// The CIE's offset size (for the expression evaluator).
    pub offset_size: u8,
}

/// The register a rule slot stands for: slot 0 is the return address
/// (stored as the caller's program counter), slot `k >= 1` register `k - 1`.
/// The return address goes first so that an outermost frame stops before
/// any memory is read.
pub fn slot_reg(slot: usize) -> u64 {
    if slot == 0 {
        PC
    } else {
        (slot - 1) as u64
    }
}

fn some_if(has: bool, v: u64) -> Option<u64> {
    if has {
        Some(v)
    } else {
        None
    }
}

/// `.eh_frame` as described by `info`.
pub fn eh_section(secs: Sections, info: SectionInfo) -> FrameSection {
    let b = Bases {
        section: info.eh_frame_addr,
        text: some_if(info.has_text_base, info.text_base),
        data: some_if(info.has_data_base, info.data_base),
        address_size: ADDRESS_SIZE,
    };
    FrameSection::eh_frame(secs.eh_frame, b)
}

/// `.debug_frame` (not loaded; its addresses are link-time addresses).
pub fn debug_section(secs: Sections) -> FrameSection {
    let b = Bases {
        section: 0,
        text: None,
        data: None,
        address_size: ADDRESS_SIZE,
    };
    FrameSection::debug_frame(secs.debug_frame, b)
}

/// The `.eh_frame` offset of the FDE covering `pc`: through
/// `.eh_frame_hdr` if there is one that parses, by a linear scan otherwise.
fn eh_fde(secs: Sections, info: SectionInfo, pc: u64) -> Result<Option<usize>, Error> {
    if secs.eh_frame.len() == 0 {
        return Ok(None);
    }
    let sec = eh_section(secs, info);
    if secs.eh_frame_hdr.len() == 0 {
        return sec.find_fde_linear(pc);
    }
    match EhFrameHdr::parse(secs.eh_frame_hdr, info.eh_frame_hdr_addr, ADDRESS_SIZE) {
        Ok(h) => find_fde(h, sec, pc),
        Err(_) => sec.find_fde_linear(pc),
    }
}

/// The rules for the frame's registers, slot by slot.
fn extract(ctx: &UnwindContext, ra: u64) -> [RegRule; NREGS] {
    let mut rules = [RegRule::Unspecified; NREGS];
    rules[0] = ctx.rule(ra);
    let mut k: usize = 1;
    while k < NREGS {
        rules[k] = ctx.rule((k - 1) as u64);
        k += 1;
    }
    rules
}

/// Computes the row of the FDE at `off` for `pc` into `ctx` and copies it
/// out.
fn row_at(
    sec: FrameSection,
    source: Source,
    off: usize,
    pc: u64,
    ctx: &mut UnwindContext,
) -> Result<Row, Error> {
    let (fde, cie) = sec.fde_at(off)?;
    sec.unwind_row(cie, fde, pc, ctx)?;
    let rules = extract(ctx, cie.return_address_register);
    Ok(Row {
        source,
        cfa: ctx.cfa(),
        rules,
        signal: cie.signal_frame,
        offset_size: cie.offset_size,
    })
}

/// The row from `.debug_frame`, whose addresses are link-time: `pc` minus
/// the load bias is looked up.
fn debug_row(
    secs: Sections,
    info: SectionInfo,
    pc: u64,
    ctx: &mut UnwindContext,
) -> Result<Option<Row>, Error> {
    if secs.debug_frame.len() == 0 {
        return Ok(None);
    }
    let sec = debug_section(secs);
    let lpc = pc.wrapping_sub(info.load_bias);
    match sec.find_fde_linear(lpc)? {
        None => Ok(None),
        Some(off) => Ok(Some(row_at(sec, Source::DebugFrame, off, lpc, ctx)?)),
    }
}

/// The row covering `pc` (a lookup PC: already decremented for a caller
/// frame): `.eh_frame` first, then `.debug_frame`. `ctx` is scratch; its
/// previous contents do not matter.
pub fn find_row(
    secs: Sections,
    info: SectionInfo,
    pc: u64,
    ctx: &mut UnwindContext,
) -> Result<Option<Row>, Error> {
    match eh_fde(secs, info, pc)? {
        Some(off) => Ok(Some(row_at(
            eh_section(secs, info),
            Source::EhFrame,
            off,
            pc,
            ctx,
        )?)),
        None => debug_row(secs, info, pc, ctx),
    }
}
