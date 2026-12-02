//! Compares the parser and interpreter with `llvm-dwarfdump --eh-frame` /
//! `--debug-frame` (every CIE and FDE, and every unwind row of every FDE)
//! and with `readelf --debug-dump=frames` (the entry list and the
//! `.eh_frame_hdr` table), on system binaries, this test executable, and C
//! and C++ programs compiled here with gcc and clang. Also checks
//! `.eh_frame_hdr` lookups against linear scans at every FDE start, end - 1
//! and the gaps between FDEs. Skips what it cannot run.
//!
//! Extra files can be added with `LDB_CFI_EXTRA=/path/a:/path/b`.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{find_slow, rows, Row};
use ldb_cfi::{
    find_fde, Bases, CfaRule, Cie, EhFrameHdr, EntryKind, FrameSection, Pointer, RegRule,
    UnwindContext,
};
use ldb_elf::Elf;

// --------------------------------------------------------------- sections

struct Sect {
    data: Vec<u8>,
    addr: u64,
}

struct Sections {
    eh_frame: Option<Sect>,
    eh_frame_hdr: Option<Sect>,
    debug_frame: Option<Sect>,
    text: Option<u64>,
    got: Option<u64>,
}

fn sections(path: &Path) -> Option<Sections> {
    let data = std::fs::read(path).ok()?;
    let elf = Elf::parse(&data).ok()?;
    let get = |name: &[u8]| -> Option<Sect> {
        let i = elf.section_index_by_name(name).ok()??;
        let sh = elf.section(i).ok()?;
        if sh.is_compressed() {
            return None;
        }
        Some(Sect {
            data: elf.section_data(&sh).ok()?.to_vec(),
            addr: sh.sh_addr,
        })
    };
    let addr = |name: &[u8]| get(name).map(|s| s.addr);
    Some(Sections {
        eh_frame: get(b".eh_frame"),
        eh_frame_hdr: get(b".eh_frame_hdr"),
        debug_frame: get(b".debug_frame"),
        text: addr(b".text"),
        got: addr(b".got"),
    })
}

fn bases(s: &Sections, sect: &Sect) -> Bases {
    Bases {
        section: sect.addr,
        text: s.text,
        data: s.got,
        address_size: 8,
    }
}

// -------------------------------------------------------- x86-64 printing

fn reg_name(r: u64) -> String {
    const GPR: [&str; 17] = [
        "RAX", "RDX", "RCX", "RBX", "RSI", "RDI", "RBP", "RSP", "R8", "R9", "R10", "R11", "R12",
        "R13", "R14", "R15", "RIP",
    ];
    match r {
        0..=16 => GPR[r as usize].to_string(),
        17..=32 => format!("XMM{}", r - 17),
        33..=40 => format!("ST{}", r - 33),
        41..=48 => format!("MM{}", r - 41),
        _ => format!("reg{r}"),
    }
}

fn signed(o: i64) -> String {
    if o >= 0 {
        format!("+{o}")
    } else {
        format!("{o}")
    }
}

/// Renders a DWARF expression the way llvm-dwarfdump does, for the
/// operations CFI uses; `None` if it holds another one.
fn expr_text(b: &[u8]) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let op = b[i];
        i += 1;
        let simple = match op {
            0x06 => Some("DW_OP_deref"),
            0x1a => Some("DW_OP_and"),
            0x1c => Some("DW_OP_minus"),
            0x1e => Some("DW_OP_mul"),
            0x22 => Some("DW_OP_plus"),
            0x24 => Some("DW_OP_shl"),
            0x29 => Some("DW_OP_eq"),
            0x2a => Some("DW_OP_ge"),
            0x2b => Some("DW_OP_gt"),
            0x2c => Some("DW_OP_le"),
            0x2d => Some("DW_OP_lt"),
            0x2e => Some("DW_OP_ne"),
            _ => None,
        };
        if let Some(s) = simple {
            out.push(s.to_string());
        } else if (0x30..=0x4f).contains(&op) {
            out.push(format!("DW_OP_lit{}", op - 0x30));
        } else if (0x70..=0x8f).contains(&op) {
            let mut v = 0i64;
            let mut shift = 0;
            loop {
                let x = *b.get(i)?;
                i += 1;
                v |= ((x & 0x7f) as i64) << shift;
                shift += 7;
                if x & 0x80 == 0 {
                    if shift < 64 && x & 0x40 != 0 {
                        v |= -1i64 << shift;
                    }
                    break;
                }
            }
            let r = (op - 0x70) as u64;
            out.push(format!("DW_OP_breg{r} {}{}", reg_name(r), signed(v)));
        } else {
            return None;
        }
    }
    Some(out.join(", "))
}

/// Text for an expression at (offset, length) in `data`; "<expr>" if it
/// uses operations `expr_text` does not render.
fn expr_at(data: &[u8], off: usize, len: usize) -> String {
    expr_text(&data[off..off + len]).unwrap_or_else(|| "<expr>".into())
}

fn cfa_text(data: &[u8], c: CfaRule) -> String {
    match c {
        CfaRule::Unspecified => "unspecified".into(),
        CfaRule::RegisterOffset(r, 0) => reg_name(r),
        CfaRule::RegisterOffset(r, o) => format!("{}{}", reg_name(r), signed(o)),
        CfaRule::Expression(o, l) => expr_at(data, o, l),
    }
}

fn rule_text(data: &[u8], r: RegRule) -> String {
    let cfa = |o: i64| {
        if o == 0 {
            "CFA".to_string()
        } else {
            format!("CFA{}", signed(o))
        }
    };
    match r {
        RegRule::Unspecified => "unspecified".into(),
        RegRule::Undefined => "undefined".into(),
        RegRule::SameValue => "same".into(),
        RegRule::Offset(o) => format!("[{}]", cfa(o)),
        RegRule::ValOffset(o) => cfa(o),
        RegRule::Register(n) => reg_name(n),
        RegRule::Expression(o, l) => format!("[{}]", expr_at(data, o, l)),
        RegRule::ValExpression(o, l) => expr_at(data, o, l),
        RegRule::Architectural => "architectural".into(),
    }
}

/// Our row in llvm-dwarfdump's words: "CFA=...: R=..., R=...".
fn row_text(data: &[u8], cfa: CfaRule, regs: &[(u64, RegRule)]) -> String {
    let mut s = format!("CFA={}", cfa_text(data, cfa));
    if !regs.is_empty() {
        let parts: Vec<String> = regs
            .iter()
            .map(|(n, r)| format!("{}={}", reg_name(*n), rule_text(data, *r)))
            .collect();
        s.push_str(": ");
        s.push_str(&parts.join(", "));
    }
    s
}

/// Replaces every expression llvm-dwarfdump printed that `expr_text` does
/// not render with "<expr>", so the two texts compare.
fn normalise(oracle: &str, ours: &str) -> String {
    if !ours.contains("<expr>") {
        return oracle.to_string();
    }
    // Rare (no such expression in the corpus so far); compare up to the
    // first expression only.
    let cut = ours.find("<expr>").unwrap();
    let prefix = &ours[..cut];
    assert!(oracle.starts_with(prefix), "{oracle} vs {ours}");
    ours.to_string()
}

// ----------------------------------------------------------------- oracle

#[derive(Debug, Default)]
struct OEntry {
    offset: usize,
    length: u64,
    id: u64,
    is_cie: bool,
    terminator: bool,
    cie: usize,
    pc: (u64, u64),
    version: u8,
    augmentation: String,
    caf: u64,
    daf: i64,
    ra: u64,
    personality: Option<u64>,
    aug_data: Vec<u8>,
    lsda: Option<u64>,
    /// The CIE's row, or the FDE's rows (address, text).
    cie_row: Option<String>,
    rows: Vec<(u64, String)>,
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).unwrap()
}

fn value<'a>(t: &'a str, key: &str) -> Option<&'a str> {
    t.strip_prefix(key).map(|v| v.trim())
}

fn dwarfdump(path: &Path, section: &str) -> Option<Vec<OEntry>> {
    let out = Command::new("llvm-dwarfdump")
        .arg(section)
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut es: Vec<OEntry> = Vec::new();
    // Both sections are printed whichever is asked for; keep the one asked.
    let want = if section == "--eh-frame" {
        ".eh_frame contents:"
    } else {
        ".debug_frame contents:"
    };
    let mut inside = false;
    for line in text.lines() {
        if line.ends_with(" contents:") {
            inside = line.trim() == want;
            continue;
        }
        if !inside {
            continue;
        }
        let t = line.trim();
        let f: Vec<&str> = t.split_whitespace().collect();
        let header = f.len() >= 2
            && !line.starts_with(' ')
            && f[0].len() >= 8
            && f[0].chars().all(|c| c.is_ascii_hexdigit());
        if header {
            let mut e = OEntry {
                offset: hex(f[0]) as usize,
                ..OEntry::default()
            };
            if f[1] == "ZERO" {
                e.terminator = true;
            } else {
                e.length = hex(f[1]);
                e.id = hex(f[2]);
                e.is_cie = f[3] == "CIE";
                if !e.is_cie {
                    e.cie = hex(f[4].trim_start_matches("cie=")) as usize;
                    let (a, b) = f[5].trim_start_matches("pc=").split_once("...").unwrap();
                    e.pc = (hex(a), hex(b));
                }
            }
            es.push(e);
            continue;
        }
        let Some(e) = es.last_mut() else { continue };
        if let Some(v) = value(t, "Version:") {
            e.version = v.parse().unwrap();
        } else if let Some(v) = value(t, "Augmentation:") {
            e.augmentation = v.trim_matches('"').to_string();
        } else if let Some(v) = value(t, "Code alignment factor:") {
            e.caf = v.parse().unwrap();
        } else if let Some(v) = value(t, "Data alignment factor:") {
            e.daf = v.parse().unwrap();
        } else if let Some(v) = value(t, "Return address column:") {
            e.ra = v.parse().unwrap();
        } else if let Some(v) = value(t, "Personality Address:") {
            e.personality = Some(hex(v));
        } else if let Some(v) = value(t, "LSDA Address:") {
            e.lsda = Some(hex(v));
        } else if let Some(v) = value(t, "Augmentation data:") {
            e.aug_data = v.split_whitespace().map(|b| hex(b) as u8).collect();
        } else if t.starts_with("CFA=") {
            e.cie_row = Some(t.to_string());
        } else if t.starts_with("0x") && t.contains(": CFA=") {
            let (a, rest) = t.split_once(": ").unwrap();
            e.rows.push((hex(a), rest.to_string()));
        }
    }
    Some(es)
}

#[derive(Debug)]
struct REntry {
    offset: usize,
    length: u64,
    terminator: bool,
    cie: Option<usize>,
    pc: (u64, u64),
}

struct Readelf {
    eh: Vec<REntry>,
    debug: Vec<REntry>,
    /// (location, FDE offset in .eh_frame) per table entry.
    hdr: Vec<(u64, usize)>,
}

fn readelf(path: &Path) -> Option<Readelf> {
    let out = Command::new("readelf")
        .arg("--debug-dump=frames")
        .arg("-W")
        .arg(path)
        .output()
        .ok()?;
    // readelf exits 1 on stripped files (nothing for its other debug dumps)
    // but still prints the frames.
    if out.stdout.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut r = Readelf {
        eh: Vec::new(),
        debug: Vec::new(),
        hdr: Vec::new(),
    };
    let mut which = 0; // 1 eh_frame, 2 debug_frame, 3 hdr
    for line in text.lines() {
        if line.starts_with("Contents of the .eh_frame_hdr") {
            which = 3;
            continue;
        } else if line.starts_with("Contents of the .eh_frame") {
            which = 1;
            continue;
        } else if line.starts_with("Contents of the .debug_frame") {
            which = 2;
            continue;
        } else if line.starts_with("Contents of") {
            which = 0;
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if which == 3 {
            // "0x29ac (offset: 0xa020) -> 0x644 fde=[    30]"
            if let (Some(p), true) = (line.find("(offset: "), line.contains("fde=[")) {
                let loc = hex(line[p + 9..].split(')').next().unwrap());
                let q = line.find("fde=[").unwrap();
                let off = hex(line[q + 5..].trim_end_matches(']').trim());
                r.hdr.push((loc, off as usize));
            }
            continue;
        }
        if which == 0 || f.len() < 2 || line.starts_with(' ') {
            continue;
        }
        if !f[0].chars().all(|c| c.is_ascii_hexdigit()) || f[0].len() < 8 {
            continue;
        }
        let mut e = REntry {
            offset: hex(f[0]) as usize,
            length: 0,
            terminator: false,
            cie: None,
            pc: (0, 0),
        };
        if f[1] == "ZERO" {
            e.terminator = true;
        } else {
            e.length = hex(f[1]);
            if f.len() > 4 && f[3] == "FDE" {
                e.cie = Some(hex(f[4].trim_start_matches("cie=")) as usize);
                let (a, b) = f[5].trim_start_matches("pc=").split_once("..").unwrap();
                e.pc = (hex(a), hex(b));
            } else if f.len() < 4 || f[3] != "CIE" {
                continue;
            }
        }
        if which == 1 {
            r.eh.push(e);
        } else {
            r.debug.push(e);
        }
    }
    Some(r)
}

// ---------------------------------------------------------------- compare

#[derive(Debug, Default, Clone, Copy)]
struct Totals {
    cies: usize,
    fdes: usize,
    rows: usize,
    row_lookups: usize,
    hdr_lookups: usize,
    expressions: usize,
    remember: usize,
    dwarf64: usize,
}

fn add(a: &mut Totals, b: Totals) {
    a.cies += b.cies;
    a.fdes += b.fdes;
    a.rows += b.rows;
    a.row_lookups += b.row_lookups;
    a.hdr_lookups += b.hdr_lookups;
    a.expressions += b.expressions;
    a.remember += b.remember;
    a.dwarf64 += b.dwarf64;
}

fn pointer_addr(p: Pointer) -> Option<u64> {
    match p {
        Pointer::Omitted => None,
        Pointer::Value(v) | Pointer::Indirect(v) => Some(v),
    }
}

/// Compares one frame section with both oracles.
fn compare_section(
    ctx_name: &str,
    sec: FrameSection,
    oracle: &[OEntry],
    relf: &[REntry],
) -> Totals {
    let data = sec.data();
    let mut t = Totals::default();
    let mut ctx = UnwindContext::new();
    let mut off = 0;
    let mut i = 0;
    let mut cies: BTreeMap<usize, Cie> = BTreeMap::new();
    while off < data.len() {
        let o = &oracle[i];
        let re = &relf[i];
        let c = format!("{ctx_name} entry {i} at {off:#x}");
        assert_eq!(o.offset, off, "{c}");
        assert_eq!(re.offset, off, "{c}");
        let h = sec
            .entry_header(off)
            .unwrap_or_else(|e| panic!("{c}: {e:?}"));
        if o.terminator {
            assert_eq!(h.kind, EntryKind::Terminator, "{c}");
            assert!(re.terminator, "{c}");
        } else {
            assert_eq!(o.length as usize, h.end - off - h.length_size, "{c}");
            assert_eq!(re.length, o.length, "{c}");
            if h.offset_size == 8 {
                t.dwarf64 += 1;
            }
        }
        match h.kind {
            EntryKind::Terminator => {}
            EntryKind::Cie => {
                assert!(o.is_cie && re.cie.is_none(), "{c}");
                let cie = sec.cie_at(off).unwrap_or_else(|e| panic!("{c}: {e:?}"));
                assert_eq!(cie.version, o.version, "{c}");
                assert_eq!(
                    sec.augmentation_string(cie).unwrap(),
                    o.augmentation.as_bytes(),
                    "{c}"
                );
                assert_eq!(cie.code_alignment_factor, o.caf, "{c}");
                assert_eq!(cie.data_alignment_factor, o.daf, "{c}");
                assert_eq!(cie.return_address_register, o.ra, "{c}");
                assert_eq!(pointer_addr(cie.personality), o.personality, "{c}");
                let ad =
                    &data[cie.augmentation_data..cie.augmentation_data + cie.augmentation_data_len];
                assert_eq!(ad, &o.aug_data[..], "{c}");
                sec.run_cie(cie, &mut ctx)
                    .unwrap_or_else(|e| panic!("{c}: {e:?}"));
                let mut regs = Vec::new();
                for r in 0..ldb_cfi::MAX_REGS as u64 {
                    if ctx.rule(r) != RegRule::Unspecified {
                        regs.push((r, ctx.rule(r)));
                    }
                }
                if ctx.cfa() != CfaRule::Unspecified || !regs.is_empty() {
                    let ours = row_text(data, ctx.cfa(), &regs);
                    let theirs = o.cie_row.clone().unwrap_or_default();
                    assert_eq!(normalise(&theirs, &ours), ours, "{c}");
                }
                cies.insert(off, cie);
                t.cies += 1;
            }
            EntryKind::Fde(cie_off) => {
                assert!(!o.is_cie, "{c}");
                assert_eq!(cie_off, o.cie, "{c}");
                assert_eq!(re.cie, Some(cie_off), "{c}");
                let (f, cie) = sec.fde_at(off).unwrap_or_else(|e| panic!("{c}: {e:?}"));
                assert_eq!(cies.get(&cie_off).copied().unwrap_or(cie), cie, "{c}");
                assert_eq!((f.initial_location, f.end_address()), o.pc, "{c}");
                assert_eq!(re.pc, o.pc, "{c}");
                assert_eq!(pointer_addr(f.lsda), o.lsda, "{c}");
                t.fdes += 1;
                compare_rows(&c, sec, cie, f, o, &mut ctx, &mut t);
            }
        }
        i += 1;
        off = h.end;
    }
    assert_eq!(i, oracle.len(), "{ctx_name}: entry count");
    assert_eq!(i, relf.len(), "{ctx_name}: readelf entry count");
    t
}

fn compare_rows(
    c: &str,
    sec: FrameSection,
    cie: Cie,
    f: ldb_cfi::Fde,
    o: &OEntry,
    ctx: &mut UnwindContext,
    t: &mut Totals,
) {
    let data = sec.data();
    let all =
        rows(sec, cie, f, f.end - f.instructions + 1).unwrap_or_else(|e| panic!("{c}: {e:?}"));
    // llvm-dwarfdump lists a row only once a CFA or register rule exists.
    let ours: Vec<&Row> = all
        .iter()
        .filter(|r| r.cfa != CfaRule::Unspecified || !r.regs.is_empty())
        .collect();
    assert_eq!(
        ours.len(),
        o.rows.len(),
        "{c}: row count\nours {ours:#?}\ntheirs {:#?}",
        o.rows
    );
    for (k, (r, (addr, text))) in ours.iter().zip(&o.rows).enumerate() {
        assert_eq!(r.start, *addr, "{c} row {k}");
        let mine = row_text(data, r.cfa, &r.regs);
        assert_eq!(normalise(text, &mine), mine, "{c} row {k} at {addr:#x}");
        if mine.contains("DW_OP") || mine.contains("<expr>") {
            t.expressions += 1;
        }
    }
    t.rows += ours.len();
    // unwind_row at each row boundary inside the FDE gives the last row
    // starting there, with the right extent.
    for (k, r) in all.iter().enumerate() {
        if r.start >= f.end_address() || r.start == r.end {
            continue;
        }
        let pc = r.start;
        sec.unwind_row(cie, f, pc, ctx)
            .unwrap_or_else(|e| panic!("{c} row {k}: {e:?}"));
        assert_eq!(ctx.location(), r.start, "{c} row {k}");
        assert_eq!(ctx.end(), r.end.min(f.end_address()), "{c} row {k}");
        assert_eq!(ctx.cfa(), r.cfa, "{c} row {k}");
        for reg in 0..ldb_cfi::MAX_REGS as u64 {
            let want = r
                .regs
                .iter()
                .find(|x| x.0 == reg)
                .map(|x| x.1)
                .unwrap_or(RegRule::Unspecified);
            assert_eq!(ctx.rule(reg), want, "{c} row {k} reg {reg}");
        }
        // And one before the next row.
        if r.end > r.start + 1 {
            sec.unwind_row(cie, f, r.end.min(f.end_address()) - 1, ctx)
                .unwrap();
            assert_eq!(ctx.location(), r.start, "{c} row {k} (end - 1)");
        }
        t.row_lookups += 1;
    }
    let prog = sec.fde_program(cie, f);
    let mut off = prog.start();
    sec.start_fde(cie, f, ctx).unwrap();
    while off < prog.end() {
        if data[off] == ldb_cfi::consts::DW_CFA_REMEMBER_STATE {
            t.remember += 1;
        }
        // Only for counting remember_state at instruction boundaries.
        match prog.step(ctx, off) {
            Ok(ldb_cfi::Step::Next(n)) | Ok(ldb_cfi::Step::Advance(n, _)) => off = n,
            Err(_) => break,
        }
    }
}

/// Checks `find_fde` through `.eh_frame_hdr` against both linear scans at
/// every FDE start, end - 1, and the addresses around them, and the table
/// against readelf.
fn compare_hdr(ctx_name: &str, s: &Sections, relf: &Readelf) -> usize {
    let (Some(eh), Some(hs)) = (&s.eh_frame, &s.eh_frame_hdr) else {
        return 0;
    };
    let sec = FrameSection::eh_frame(&eh.data, bases(s, eh));
    let h = EhFrameHdr::parse(&hs.data, hs.addr, 8).unwrap_or_else(|e| panic!("{ctx_name}: {e:?}"));
    let hd = h.header();
    assert_eq!(hd.eh_frame_ptr, Pointer::Value(eh.addr), "{ctx_name}");
    assert!(hd.searchable, "{ctx_name}");
    assert_eq!(hd.fde_count as usize, relf.hdr.len(), "{ctx_name}");
    let mut pcs = Vec::new();
    for (i, (loc, fde_off)) in relf.hdr.iter().enumerate() {
        let (l, a) = h.entry(i as u64).unwrap();
        assert_eq!(
            (l, a),
            (*loc, eh.addr + *fde_off as u64),
            "{ctx_name} table {i}"
        );
        let (f, _) = sec.fde_at(*fde_off).unwrap();
        assert_eq!(f.initial_location, *loc);
        let e = f.end_address();
        pcs.extend([l, l.wrapping_sub(1), l + 1, e.wrapping_sub(1), e, e + 1]);
    }
    pcs.extend([0, u64::MAX]);
    // The reference answer from a list of all FDEs in section order (the
    // first one covering the PC); `find_fde_linear` itself is quadratic over
    // all these PCs, so it is checked on a sample, and `find_slow` on fewer.
    let mut all = Vec::new();
    let mut off = 0;
    while off < eh.data.len() {
        let hd = sec.entry_header(off).unwrap();
        match hd.kind {
            EntryKind::Terminator => break,
            EntryKind::Fde(_) => {
                let (f, _) = sec.fde_at(off).unwrap();
                all.push((f.initial_location, f.end_address(), off));
            }
            EntryKind::Cie => {}
        }
        off = hd.end;
    }
    let mut n = 0;
    for (k, pc) in pcs.iter().copied().enumerate() {
        let want = all
            .iter()
            .find(|(a, e, _)| *a <= pc && pc < *e)
            .map(|x| x.2);
        assert_eq!(find_fde(h, sec, pc), Ok(want), "{ctx_name} hdr {pc:#x}");
        if k % 37 == 0 {
            assert_eq!(
                sec.find_fde_linear(pc),
                Ok(want),
                "{ctx_name} linear {pc:#x}"
            );
        }
        if k % 997 == 0 {
            assert_eq!(find_slow(sec, pc), want, "{ctx_name} slow {pc:#x}");
        }
        n += 1;
    }
    n
}

/// Compares everything in one file. `None` if the oracles cannot run on it.
fn compare(path: &Path) -> Option<Totals> {
    let s = sections(path)?;
    let relf = readelf(path)?;
    let name = path.display().to_string();
    let mut t = Totals::default();
    if let Some(eh) = &s.eh_frame {
        let o = dwarfdump(path, "--eh-frame")?;
        let sec = FrameSection::eh_frame(&eh.data, bases(&s, eh));
        add(
            &mut t,
            compare_section(&format!("{name} .eh_frame"), sec, &o, &relf.eh),
        );
    }
    if let Some(df) = &s.debug_frame {
        let o = dwarfdump(path, "--debug-frame")?;
        let sec = FrameSection::debug_frame(&df.data, bases(&s, df));
        add(
            &mut t,
            compare_section(&format!("{name} .debug_frame"), sec, &o, &relf.debug),
        );
    }
    t.hdr_lookups += compare_hdr(&name, &s, &relf);
    Some(t)
}

// ----------------------------------------------------------------- corpus

const C_SRC: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <alloca.h>
struct big { long v[64]; };
__attribute__((noinline)) static long leaf(long a, long b) { return a * b + (a ^ b); }
__attribute__((noinline)) long many(long a, long b, long c, long d, long e, long f, long g, long h) {
    long x = leaf(a, b) + leaf(c, d) + leaf(e, f) + leaf(g, h);
    if (x & 1) return x * 3;
    if (x & 2) return leaf(x, a);
    return x - h;
}
__attribute__((noinline)) long aligned_local(int n) {
    long buf[16] __attribute__((aligned(64)));
    for (int i = 0; i < 16; i++) buf[i] = n * i;
    return leaf(buf[n & 15], (long)&buf[0] & 63);
}
__attribute__((noinline)) long with_alloca(int n) {
    char *p = alloca(n + 16);
    memset(p, n, n + 16);
    return leaf(p[n / 2], n);
}
__attribute__((noinline)) long vla(int n) {
    long a[n + 1];
    for (int i = 0; i <= n; i++) a[i] = i * n;
    return a[n / 2] + many(n, n, n, n, n, n, n, a[0]);
}
__attribute__((noinline)) long by_value(struct big b) { return b.v[3] + b.v[60]; }
int main(int argc, char **argv) {
    (void)argv;
    struct big b;
    memset(&b, argc, sizeof b);
    long r = many(argc, 2, 3, 4, 5, 6, 7, 8) + aligned_local(argc) + with_alloca(argc * 8)
           + vla(argc + 3) + by_value(b);
    printf("%ld\n", r);
    return r == 42 ? 1 : 0;
}
"#;

const CPP_SRC: &str = r#"
#include <vector>
#include <string>
#include <stdexcept>
#include <cstdio>
#include <memory>
struct Guard { int *p; ~Guard() { if (p) ++*p; } };
__attribute__((noinline)) int thrower(int x) {
    if (x > 3) throw std::runtime_error("big " + std::to_string(x));
    return x * 2;
}
__attribute__((noinline)) int catcher(int x) {
    int count = 0;
    try {
        Guard g{&count};
        std::vector<std::string> v(x, "s");
        return thrower(x) + (int)v.size();
    } catch (const std::exception &e) {
        return -(int)std::string(e.what()).size() - count;
    }
}
template <typename T> struct Node { T v; std::unique_ptr<Node> next; };
int main(int argc, char **) {
    int s = 0;
    for (int i = 0; i < 6 + argc; i++) s += catcher(i);
    auto n = std::make_unique<Node<int>>();
    n->next = std::make_unique<Node<int>>();
    n->next->v = s;
    std::printf("%d\n", n->next->v);
    return 0;
}
"#;

fn work_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-cfi-oracle");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.c"), C_SRC).unwrap();
    std::fs::write(d.join("main.cc"), CPP_SRC).unwrap();
    d
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn build(dir: &Path, cc: &str, cpp: bool, flags: &[&str]) -> Option<PathBuf> {
    let out = dir.join(format!(
        "{}-{}{}",
        cc.replace('+', "x"),
        if cpp { "cc" } else { "c" },
        flags.join("").replace('=', "_")
    ));
    let st = Command::new(cc)
        .current_dir(dir)
        .args(flags)
        .arg("-gz=none")
        .arg("-o")
        .arg(&out)
        .arg(if cpp { "main.cc" } else { "main.c" })
        .output()
        .ok()?;
    if !st.status.success() {
        eprintln!(
            "{cc} {flags:?} failed: {}",
            String::from_utf8_lossy(&st.stderr)
        );
        return None;
    }
    Some(out)
}

#[test]
fn compiled_programs_match_oracles() {
    if !have("llvm-dwarfdump") || !have("readelf") {
        eprintln!("llvm-dwarfdump or readelf missing; skipping");
        return;
    }
    let dir = work_dir();
    let mut jobs: Vec<(&str, bool, Vec<&str>)> = Vec::new();
    for (cc, cpp) in [
        ("gcc", false),
        ("clang", false),
        ("g++", true),
        ("clang++", true),
    ] {
        if !have(cc) {
            eprintln!("{cc} missing; skipping it");
            continue;
        }
        for opt in ["-O0", "-O2"] {
            jobs.push((cc, cpp, vec![opt]));
            jobs.push((cc, cpp, vec![opt, "-fomit-frame-pointer"]));
            jobs.push((cc, cpp, vec![opt, "-fno-omit-frame-pointer"]));
            jobs.push((cc, cpp, vec![opt, "-fasynchronous-unwind-tables"]));
            jobs.push((cc, cpp, vec![opt, "-fno-asynchronous-unwind-tables", "-g"]));
        }
        // .debug_frame in every CIE version and in 64-bit DWARF.
        if !cpp {
            for v in ["-gdwarf-2", "-gdwarf-3", "-gdwarf-4", "-gdwarf-5"] {
                jobs.push((
                    cc,
                    cpp,
                    vec![
                        "-O2",
                        "-fno-asynchronous-unwind-tables",
                        "-fno-unwind-tables",
                        v,
                    ],
                ));
            }
            jobs.push((
                cc,
                cpp,
                vec![
                    "-O2",
                    "-fno-asynchronous-unwind-tables",
                    "-fno-unwind-tables",
                    "-g",
                    "-gdwarf64",
                ],
            ));
        }
    }
    let results: Vec<(String, Option<Totals>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs
            .iter()
            .map(|(cc, cpp, flags)| {
                let dir = &dir;
                sc.spawn(move || {
                    let name = format!("{cc} {}", flags.join(" "));
                    match build(dir, cc, *cpp, flags) {
                        None => (name, None),
                        Some(exe) => (name, compare(&exe)),
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut total = Totals::default();
    let mut compared = 0;
    let mut debug_frame_versions = std::collections::BTreeSet::new();
    for (name, t) in &results {
        eprintln!("{name}: {t:?}");
        if let Some(t) = t {
            compared += 1;
            add(&mut total, *t);
        }
    }
    // Which .debug_frame CIE versions were seen.
    for (cc, cpp, flags) in &jobs {
        let exe = dir.join(format!(
            "{}-{}{}",
            cc.replace('+', "x"),
            if *cpp { "cc" } else { "c" },
            flags.join("").replace('=', "_")
        ));
        if let Some(s) = sections(&exe) {
            if let Some(df) = &s.debug_frame {
                let sec = FrameSection::debug_frame(&df.data, bases(&s, df));
                if let Ok(c) = sec.cie_at(0) {
                    debug_frame_versions.insert((c.version, c.offset_size));
                }
            }
        }
    }
    eprintln!("total: {total:?}; .debug_frame (version, offset size): {debug_frame_versions:?}");
    assert!(compared >= jobs.len() / 2, "too few builds compared");
    assert!(total.rows > 0 && total.expressions > 0 && total.remember > 0);
    if have("clang") {
        for v in [(1, 4), (3, 4), (4, 4), (4, 8)] {
            assert!(debug_frame_versions.contains(&v), "no .debug_frame {v:?}");
        }
    }
}

#[test]
fn system_binaries_match_oracles() {
    if !have("llvm-dwarfdump") || !have("readelf") {
        eprintln!("llvm-dwarfdump or readelf missing; skipping");
        return;
    }
    let mut files: Vec<PathBuf> = [
        "/usr/bin/ls",
        "/bin/ls",
        "/usr/bin/bash",
        "/usr/lib64/libc.so.6",
        "/lib/x86_64-linux-gnu/libc.so.6",
        "/usr/lib/x86_64-linux-gnu/libc.so.6",
        "/usr/lib64/libstdc++.so.6",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Ok(me) = std::env::current_exe() {
        files.push(me);
    }
    if let Ok(extra) = std::env::var("LDB_CFI_EXTRA") {
        files.extend(
            extra
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        );
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| f.exists() && seen.insert(std::fs::canonicalize(f).unwrap()));
    let results: Vec<(PathBuf, Option<Totals>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = files
            .iter()
            .map(|f| sc.spawn(move || (f.clone(), compare(f))))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut compared = 0;
    for (f, t) in &results {
        eprintln!("{}: {t:?}", f.display());
        if let Some(t) = t {
            compared += 1;
            assert!(t.fdes > 0, "{}: no FDE", f.display());
        }
    }
    assert!(compared >= 3, "too few system files compared");
}
