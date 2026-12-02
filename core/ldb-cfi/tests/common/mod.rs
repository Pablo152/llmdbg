//! Shared test helpers: an assembler for CIEs and FDEs, a driver that runs
//! an FDE's instructions and records every row, a slow reference FDE search,
//! and a walker that calls every accessor of a frame section.

#![allow(dead_code)]

use ldb_bytes::leb128::{write_signed, write_unsigned};
use ldb_cfi::consts::*;
use ldb_cfi::{
    Bases, CfaRule, Cie, EhFrameHdr, EntryKind, Error, Fde, FrameSection, RegRule, SectionKind,
    Step, UnwindContext, MAX_REGS,
};

// ------------------------------------------------------------- assembling

pub fn uleb(v: &mut Vec<u8>, x: u64) {
    write_unsigned(x, v);
}
pub fn sleb(v: &mut Vec<u8>, x: i64) {
    write_signed(x, v);
}

/// A CIE as the tests describe it.
#[derive(Clone, Debug)]
pub struct CieSpec {
    pub dwarf64: bool,
    pub version: u8,
    pub augmentation: String,
    pub address_size: u8,
    pub segment_size: u8,
    pub caf: u64,
    pub daf: i64,
    pub ra: u64,
    /// Augmentation data bytes (written after its ULEB length if the string
    /// starts with `z`).
    pub aug_data: Vec<u8>,
    pub instructions: Vec<u8>,
}

impl CieSpec {
    pub fn new() -> CieSpec {
        CieSpec {
            dwarf64: false,
            version: 1,
            augmentation: "zR".into(),
            address_size: 8,
            segment_size: 0,
            caf: 1,
            daf: -8,
            ra: 16,
            aug_data: vec![DW_EH_PE_PCREL | DW_EH_PE_SDATA4],
            // def_cfa rsp+8; offset rip at cfa-8
            instructions: vec![DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET | 16, 1],
        }
    }
}

/// Wraps `body` (everything after the length field) into an entry.
pub fn entry(dwarf64: bool, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    if dwarf64 {
        v.extend_from_slice(&[0xff; 4]);
        v.extend_from_slice(&(body.len() as u64).to_le_bytes());
    } else {
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    v.extend_from_slice(body);
    v
}

/// Encodes a CIE for section `kind`.
pub fn cie(kind: SectionKind, c: &CieSpec) -> Vec<u8> {
    let mut b = Vec::new();
    match kind {
        SectionKind::EhFrame => b.extend_from_slice(&0u32.to_le_bytes()),
        SectionKind::DebugFrame => {
            if c.dwarf64 {
                b.extend_from_slice(&u64::MAX.to_le_bytes())
            } else {
                b.extend_from_slice(&u32::MAX.to_le_bytes())
            }
        }
    }
    b.push(c.version);
    b.extend_from_slice(c.augmentation.as_bytes());
    b.push(0);
    if c.version >= 4 {
        b.push(c.address_size);
        b.push(c.segment_size);
    }
    uleb(&mut b, c.caf);
    sleb(&mut b, c.daf);
    if c.version == 1 {
        b.push(c.ra as u8);
    } else {
        uleb(&mut b, c.ra);
    }
    if c.augmentation.starts_with('z') {
        uleb(&mut b, c.aug_data.len() as u64);
        b.extend_from_slice(&c.aug_data);
    }
    b.extend_from_slice(&c.instructions);
    entry(c.dwarf64, &b)
}

/// Encodes an FDE at section offset `at` whose CIE is at `cie_off`.
/// `addresses` holds the already-encoded initial location and range (and
/// segment selector, if any); `aug` is the augmentation data, written with
/// its length when `z` is true.
#[allow(clippy::too_many_arguments)]
pub fn fde(
    kind: SectionKind,
    dwarf64: bool,
    at: usize,
    cie_off: usize,
    addresses: &[u8],
    z: bool,
    aug: &[u8],
    instructions: &[u8],
) -> Vec<u8> {
    let mut b = Vec::new();
    let len_size = if dwarf64 { 12 } else { 4 };
    match kind {
        SectionKind::EhFrame => {
            let id_off = at + len_size;
            b.extend_from_slice(&((id_off - cie_off) as u32).to_le_bytes());
        }
        SectionKind::DebugFrame => {
            if dwarf64 {
                b.extend_from_slice(&(cie_off as u64).to_le_bytes())
            } else {
                b.extend_from_slice(&(cie_off as u32).to_le_bytes())
            }
        }
    }
    b.extend_from_slice(addresses);
    if z {
        uleb(&mut b, aug.len() as u64);
        b.extend_from_slice(aug);
    }
    b.extend_from_slice(instructions);
    entry(dwarf64, &b)
}

/// The usual bases for a hand-built section loaded at `section`.
pub fn bases(section: u64) -> Bases {
    Bases {
        section,
        text: Some(0x1000),
        data: Some(0x8000),
        address_size: 8,
    }
}

// ---------------------------------------------------------------- running

/// One row: its address range and rules, registers that are specified.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub start: u64,
    pub end: u64,
    pub cfa: CfaRule,
    pub regs: Vec<(u64, RegRule)>,
    pub args_size: u64,
}

pub fn snapshot(ctx: &UnwindContext, start: u64, end: u64) -> Row {
    let mut regs = Vec::new();
    for r in 0..MAX_REGS as u64 {
        let rule = ctx.rule(r);
        if rule != RegRule::Unspecified {
            regs.push((r, rule));
        }
    }
    Row {
        start,
        end,
        cfa: ctx.cfa(),
        regs,
        args_size: ctx.args_size(),
    }
}

/// Runs an FDE's instructions, at most `cap` of them, and returns every
/// row (including empty ones, whose start equals their end, and rows past
/// the FDE's range), or the error that stopped it. Panics if a step does not
/// advance.
pub fn rows(sec: FrameSection, cie: Cie, fde: Fde, cap: usize) -> Result<Vec<Row>, Error> {
    let mut ctx = UnwindContext::new();
    sec.start_fde(cie, fde, &mut ctx)?;
    let prog = sec.fde_program(cie, fde);
    let mut off = prog.start();
    let mut out = Vec::new();
    let mut n = 0;
    while off < prog.end() {
        assert!(n < cap, "program did not finish within {cap} instructions");
        n += 1;
        match prog.step(&mut ctx, off)? {
            Step::Next(q) => {
                assert!(q > off);
                off = q;
            }
            Step::Advance(q, loc) => {
                assert!(q > off);
                assert!(loc >= ctx.location());
                out.push(snapshot(&ctx, ctx.location(), loc));
                ctx.set_location(loc);
                off = q;
            }
        }
    }
    let end = fde.end_address().max(ctx.location());
    out.push(snapshot(&ctx, ctx.location(), end));
    Ok(out)
}

/// The FDE covering `pc` by a direct walk over all entries (no early stop
/// other than the `.eh_frame` terminator).
pub fn find_slow(sec: FrameSection, pc: u64) -> Option<usize> {
    let mut off = 0;
    while off < sec.data().len() {
        let h = sec.entry_header(off).ok()?;
        match h.kind {
            EntryKind::Terminator if sec.kind() == SectionKind::EhFrame => return None,
            EntryKind::Fde(_) => {
                let (f, _) = sec.fde_at(off).ok()?;
                if pc >= f.initial_location && pc < f.end_address() {
                    return Some(off);
                }
            }
            _ => {}
        }
        off = h.end;
    }
    None
}

/// Counts of what `walk` saw.
#[derive(Debug, Default, Clone, Copy)]
pub struct Seen {
    pub cies: usize,
    pub fdes: usize,
    pub rows: usize,
}

/// Parses every entry of a frame section and calls every accessor; panics
/// only if the library does (or a program exceeds `cap` instructions).
pub fn walk(sec: FrameSection, cap: usize) -> Seen {
    let mut seen = Seen::default();
    let mut ctx = UnwindContext::new();
    let mut off = 0;
    let mut n = 0;
    while off < sec.data().len() && n < 100_000 {
        n += 1;
        let h = match sec.entry_header(off) {
            Ok(h) => h,
            Err(_) => break,
        };
        assert!(h.end > off);
        assert_eq!(sec.next_entry_offset(off), Ok(h.end));
        if let Ok(c) = sec.cie_at(off) {
            seen.cies += 1;
            let _ = sec.augmentation_string(c);
            let _ = sec.run_cie(c, &mut ctx);
            for r in 0..MAX_REGS as u64 + 2 {
                let _ = ctx.initial_rule(r);
            }
        }
        if let Ok((f, c)) = sec.fde_at(off) {
            seen.fdes += 1;
            if let Ok(rs) = rows(sec, c, f, cap) {
                seen.rows += rs.len();
            }
            let pcs = [
                f.initial_location,
                f.initial_location.wrapping_add(1),
                f.end_address().wrapping_sub(1),
                f.end_address(),
                f.initial_location.wrapping_add(f.address_range / 2),
            ];
            for pc in pcs {
                if sec.unwind_row(c, f, pc, &mut ctx).is_ok() {
                    assert!(
                        ctx.location() <= pc && pc < ctx.end(),
                        "row does not cover pc"
                    );
                    let _ = ctx.rules();
                    let _ = ctx.stack_depth();
                }
                let _ = sec.find_fde_linear(pc);
            }
        }
        let _ = sec.cie_at(off);
        let _ = sec.fde_at(off);
        off = h.end;
    }
    let _ = sec.find_fde_linear(0);
    let _ = sec.find_fde_linear(u64::MAX);
    let _ = sec.offset_of(sec.bases().section);
    seen
}

/// Calls every accessor of an `.eh_frame_hdr` against `eh`.
pub fn walk_hdr(hdr_bytes: &[u8], address: u64, eh: FrameSection) -> usize {
    let Ok(h) = EhFrameHdr::parse(hdr_bytes, address, 8) else {
        return 0;
    };
    let hd = h.header();
    let mut n = 0;
    for i in 0..hd.fde_count.min(64) + 1 {
        if let Ok((loc, _addr)) = h.entry(i) {
            n += 1;
            for pc in [loc, loc.wrapping_sub(1), loc.wrapping_add(1)] {
                let _ = h.lookup(pc);
                let _ = ldb_cfi::find_fde(h, eh, pc);
            }
        }
    }
    let _ = h.lookup(0);
    let _ = h.lookup(u64::MAX);
    let _ = ldb_cfi::find_fde(h, eh, u64::MAX);
    n
}
