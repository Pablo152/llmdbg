//! Hand-built CIEs, FDEs, `.eh_frame_hdr` sections and pointer encodings,
//! well-formed and malformed, checked field by field.

mod common;

use common::*;
use ldb_cfi::consts::*;
use ldb_cfi::pointer::{read_encoded, read_value, Pointer, PointerContext};
use ldb_cfi::{
    find_fde, CfaRule, EhFrameHdr, EntryKind, Error, FrameSection, RegRule, SectionKind,
    UnwindContext, MAX_STACK,
};

const EH: SectionKind = SectionKind::EhFrame;
const DBG: SectionKind = SectionKind::DebugFrame;
const SEC_ADDR: u64 = 0x40_0000;

/// pcrel sdata4 encoding of `target` for a field at section offset `at`.
fn pcrel4(at: usize, target: u64) -> [u8; 4] {
    ((target.wrapping_sub(SEC_ADDR + at as u64)) as i32).to_le_bytes()
}

/// An `.eh_frame` with the default CIE at 0 and FDEs for each (start, len,
/// instructions), then a terminator. Returns the section and FDE offsets.
fn eh_section(fdes: &[(u64, u32, Vec<u8>)]) -> (Vec<u8>, Vec<usize>) {
    let mut sec = cie(EH, &CieSpec::new());
    let mut offs = Vec::new();
    for (start, len, insns) in fdes {
        let at = sec.len();
        // initial location field is at at + 8 (length 4, CIE pointer 4).
        let mut addr = pcrel4(at + 8, *start).to_vec();
        addr.extend_from_slice(&len.to_le_bytes());
        sec.extend(fde(EH, false, at, 0, &addr, true, &[], insns));
        offs.push(at);
    }
    sec.extend([0, 0, 0, 0]);
    (sec, offs)
}

fn ctx_ptr(address_size: u8) -> PointerContext {
    PointerContext {
        buffer_address: 0x1000,
        text: Some(0x2000),
        data: Some(0x3000),
        func: Some(0x4000),
        address_size,
    }
}

// ------------------------------------------------------------ pointers

#[test]
fn pointer_value_formats() {
    let c = ctx_ptr(8);
    let b = [0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f];
    assert_eq!(read_value(&b, 0, DW_EH_PE_ABSPTR, 8), Ok((u64::MAX - 1, 8)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_ABSPTR, 4), Ok((0xffff_fffe, 4)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_SIGNED, 4), Ok((u64::MAX - 1, 4)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_UDATA2, 8), Ok((0xfffe, 2)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_SDATA2, 8), Ok((u64::MAX - 1, 2)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_UDATA4, 8), Ok((0xffff_fffe, 4)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_SDATA4, 8), Ok((u64::MAX - 1, 4)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_UDATA8, 8), Ok((u64::MAX - 1, 8)));
    assert_eq!(read_value(&b, 0, DW_EH_PE_SDATA8, 8), Ok((u64::MAX - 1, 8)));
    assert_eq!(
        read_value(&[0xe5, 0x8e, 0x26], 0, DW_EH_PE_ULEB128, 8),
        Ok((624485, 3))
    );
    assert_eq!(
        read_value(&[0xc0, 0xbb, 0x78], 0, DW_EH_PE_SLEB128, 8),
        Ok(((-123456i64) as u64, 3))
    );
    assert_eq!(read_value(&b, 2, DW_EH_PE_UDATA8, 8), Err(Error::Truncated));
    assert_eq!(read_value(&b, 0, 0x05, 8), Err(Error::BadPointerEncoding));
    assert_eq!(
        read_value(&b, 0, DW_EH_PE_ABSPTR, 2),
        Err(Error::BadAddressSize)
    );
    let _ = c;
}

#[test]
fn pointer_applications() {
    let c = ctx_ptr(8);
    let b = 0x10u32.to_le_bytes();
    let v = |enc: u8| read_encoded(&b, 0, enc, c);
    assert_eq!(v(DW_EH_PE_UDATA4), Ok((Pointer::Value(0x10), 4)));
    assert_eq!(
        v(DW_EH_PE_PCREL | DW_EH_PE_UDATA4),
        Ok((Pointer::Value(0x1010), 4))
    );
    assert_eq!(
        v(DW_EH_PE_TEXTREL | DW_EH_PE_UDATA4),
        Ok((Pointer::Value(0x2010), 4))
    );
    assert_eq!(
        v(DW_EH_PE_DATAREL | DW_EH_PE_UDATA4),
        Ok((Pointer::Value(0x3010), 4))
    );
    assert_eq!(
        v(DW_EH_PE_FUNCREL | DW_EH_PE_UDATA4),
        Ok((Pointer::Value(0x4010), 4))
    );
    assert_eq!(
        v(DW_EH_PE_INDIRECT | DW_EH_PE_PCREL | DW_EH_PE_UDATA4),
        Ok((Pointer::Indirect(0x1010), 4))
    );
    assert_eq!(v(DW_EH_PE_OMIT), Ok((Pointer::Omitted, 0)));
    assert_eq!(v(0x60 | DW_EH_PE_UDATA4), Err(Error::BadPointerEncoding));
    // pcrel is relative to the field, not the buffer: at offset 4.
    let b2 = [0, 0, 0, 0, 0xf0, 0xff, 0xff, 0xff];
    assert_eq!(
        read_encoded(&b2, 4, DW_EH_PE_PCREL | DW_EH_PE_SDATA4, c),
        Ok((Pointer::Value(0x1004 - 0x10), 8))
    );
    // Missing bases.
    let mut nb = c;
    nb.text = None;
    nb.data = None;
    nb.func = None;
    for app in [DW_EH_PE_TEXTREL, DW_EH_PE_DATAREL, DW_EH_PE_FUNCREL] {
        assert_eq!(
            read_encoded(&b, 0, app | DW_EH_PE_UDATA4, nb),
            Err(Error::MissingBase)
        );
    }
    // Wrapping, and truncation to 32 bits for address size 4.
    let neg = (-0x2000i32).to_le_bytes();
    assert_eq!(
        read_encoded(&neg, 0, DW_EH_PE_PCREL | DW_EH_PE_SDATA4, c),
        Ok((Pointer::Value(0x1000u64.wrapping_sub(0x2000)), 4))
    );
    assert_eq!(
        read_encoded(&neg, 0, DW_EH_PE_PCREL | DW_EH_PE_SDATA4, ctx_ptr(4)),
        Ok((Pointer::Value(0xffff_f000), 4))
    );
    // aligned: the buffer is at 0x1001, so the value starts 7 bytes in.
    let mut ab = vec![0xaa; 7];
    ab.extend_from_slice(&0x1234_5678_9abc_def0u64.to_le_bytes());
    let mut c1 = c;
    c1.buffer_address = 0x1001;
    assert_eq!(
        read_encoded(&ab, 0, DW_EH_PE_ALIGNED, c1),
        Ok((Pointer::Value(0x1234_5678_9abc_def0), 15))
    );
    c1.buffer_address = 0x1000;
    assert_eq!(
        read_encoded(&ab, 0, DW_EH_PE_ALIGNED, c1),
        Ok((Pointer::Value(0xf0aa_aaaa_aaaa_aaaa), 8))
    );
    // From offset 1 the next multiple of 8 is offset 8: 16 bytes needed.
    assert_eq!(
        read_encoded(&ab, 1, DW_EH_PE_ALIGNED, c1),
        Err(Error::Truncated)
    );
    assert_eq!(
        read_encoded(&ab, 9, DW_EH_PE_ALIGNED, c1),
        Err(Error::Truncated)
    );
    let mut bad = c;
    bad.address_size = 3;
    assert_eq!(
        read_encoded(&b, 0, DW_EH_PE_UDATA4, bad),
        Err(Error::BadAddressSize)
    );
}

// ------------------------------------------------------------ entries

#[test]
fn eh_frame_basic() {
    let insns = vec![
        DW_CFA_ADVANCE_LOC | 1,
        DW_CFA_DEF_CFA_OFFSET,
        16,
        DW_CFA_OFFSET | 6,
        2,
        DW_CFA_ADVANCE_LOC | 3,
        DW_CFA_DEF_CFA_REGISTER,
        6,
        DW_CFA_ADVANCE_LOC1,
        0x20,
        DW_CFA_DEF_CFA,
        7,
        8,
        DW_CFA_NOP,
    ];
    let (data, offs) = eh_section(&[(0x1000, 0x40, insns), (0x2000, 0x10, vec![])]);
    let sec = FrameSection::eh_frame(&data, bases(SEC_ADDR));
    let h = sec.entry_header(0).unwrap();
    assert_eq!(h.kind, EntryKind::Cie);
    let c = sec.cie_at(0).unwrap();
    assert_eq!(c.version, 1);
    assert_eq!(sec.augmentation_string(c).unwrap(), b"zR");
    assert_eq!(c.code_alignment_factor, 1);
    assert_eq!(c.data_alignment_factor, -8);
    assert_eq!(c.return_address_register, 16);
    assert_eq!(c.fde_encoding, DW_EH_PE_PCREL | DW_EH_PE_SDATA4);
    assert_eq!(c.lsda_encoding, DW_EH_PE_OMIT);
    assert_eq!(c.personality, Pointer::Omitted);
    assert!(c.has_augmentation_data && !c.signal_frame);
    assert_eq!(c.augmentation_data_len, 1);
    assert_eq!(sec.entry_header(offs[0]).unwrap().kind, EntryKind::Fde(0));
    let (f, c2) = sec.fde_at(offs[0]).unwrap();
    assert_eq!(c2, c);
    assert_eq!(f.initial_location, 0x1000);
    assert_eq!(f.address_range, 0x40);
    assert_eq!(f.cie_offset, 0);
    assert_eq!(f.lsda, Pointer::Omitted);
    assert_eq!(sec.cie_at(offs[0]), Err(Error::NotCie));
    assert_eq!(sec.fde_at(0), Err(Error::NotFde));

    let rs = rows(sec, c, f, 100).unwrap();
    let rip = (16, RegRule::Offset(-8));
    let rbp = (6, RegRule::Offset(-16));
    let expect = vec![
        Row {
            start: 0x1000,
            end: 0x1001,
            cfa: CfaRule::RegisterOffset(7, 8),
            regs: vec![rip],
            args_size: 0,
        },
        Row {
            start: 0x1001,
            end: 0x1004,
            cfa: CfaRule::RegisterOffset(7, 16),
            regs: vec![rbp, rip],
            args_size: 0,
        },
        Row {
            start: 0x1004,
            end: 0x1024,
            cfa: CfaRule::RegisterOffset(6, 16),
            regs: vec![rbp, rip],
            args_size: 0,
        },
        Row {
            start: 0x1024,
            end: 0x1040,
            cfa: CfaRule::RegisterOffset(7, 8),
            regs: vec![rbp, rip],
            args_size: 0,
        },
    ];
    assert_eq!(rs, expect);
    // unwind_row agrees with the rows at every address.
    let mut ctx = UnwindContext::new();
    for pc in 0x1000..0x1040u64 {
        sec.unwind_row(c, f, pc, &mut ctx).unwrap();
        let r = expect.iter().find(|r| r.start <= pc && pc < r.end).unwrap();
        assert_eq!(snapshot(&ctx, ctx.location(), ctx.end()), *r, "{pc:#x}");
    }
    assert_eq!(
        sec.unwind_row(c, f, 0x1040, &mut ctx),
        Err(Error::PcOutOfRange)
    );
    assert_eq!(
        sec.unwind_row(c, f, 0xfff, &mut ctx),
        Err(Error::PcOutOfRange)
    );

    // Linear search.
    assert_eq!(sec.find_fde_linear(0x1000), Ok(Some(offs[0])));
    assert_eq!(sec.find_fde_linear(0x103f), Ok(Some(offs[0])));
    assert_eq!(sec.find_fde_linear(0x1040), Ok(None));
    assert_eq!(sec.find_fde_linear(0x2008), Ok(Some(offs[1])));
    assert_eq!(sec.find_fde_linear(0), Ok(None));
    // The terminator.
    let t = sec.entry_header(data.len() - 4).unwrap();
    assert_eq!(t.kind, EntryKind::Terminator);
    assert_eq!(t.end, data.len());
    // Offsets of addresses.
    assert_eq!(sec.offset_of(SEC_ADDR + 4), Ok(4));
    assert_eq!(sec.offset_of(SEC_ADDR - 1), Err(Error::BadFdePointer));
    assert_eq!(
        sec.offset_of(SEC_ADDR + data.len() as u64),
        Err(Error::BadFdePointer)
    );
}

#[test]
fn terminator_ends_eh_frame_search_but_not_debug_frame() {
    // CIE, terminator, FDE for 0x5000.
    let mut sec = cie(EH, &CieSpec::new());
    sec.extend([0, 0, 0, 0]);
    let at = sec.len();
    let mut addr = pcrel4(at + 8, 0x5000).to_vec();
    addr.extend(16u32.to_le_bytes());
    sec.extend(fde(EH, false, at, 0, &addr, true, &[], &[]));
    let s = FrameSection::eh_frame(&sec, bases(SEC_ADDR));
    assert_eq!(s.find_fde_linear(0x5000), Ok(None));
    assert!(s.fde_at(at).is_ok());

    let mut c = CieSpec::new();
    c.augmentation = String::new();
    let mut d = cie(DBG, &c);
    d.extend([0, 0, 0, 0]);
    let at = d.len();
    let mut addr = 0x5000u64.to_le_bytes().to_vec();
    addr.extend(16u64.to_le_bytes());
    d.extend(fde(DBG, false, at, 0, &addr, false, &[], &[]));
    let s = FrameSection::debug_frame(&d, bases(0));
    assert_eq!(s.find_fde_linear(0x5004), Ok(Some(at)));
}

#[test]
fn debug_frame_versions_and_formats() {
    for version in [1u8, 3, 4] {
        for dwarf64 in [false, true] {
            for asz in [4u8, 8] {
                if asz == 4 && version != 4 {
                    continue; // without the v4 field the section's size (8) is used
                }
                let mut c = CieSpec::new();
                c.dwarf64 = dwarf64;
                c.version = version;
                c.augmentation = String::new();
                c.address_size = asz;
                c.segment_size = if version == 4 { 2 } else { 0 };
                c.caf = 4;
                c.daf = -4;
                c.ra = if version == 1 { 30 } else { 300 };
                // The CIE the FDE uses is not the first one.
                let mut d = cie(
                    DBG,
                    &CieSpec {
                        augmentation: String::new(),
                        ..CieSpec::new()
                    },
                );
                let cie_off = d.len();
                d.extend(cie(DBG, &c));
                let at = d.len();
                let mut addr = Vec::new();
                if version == 4 {
                    addr.extend([0xaa, 0xbb]);
                }
                if asz == 8 {
                    addr.extend(0x1_0000_0000u64.to_le_bytes());
                    addr.extend(0x100u64.to_le_bytes());
                } else {
                    addr.extend(0x8000_0000u32.to_le_bytes());
                    addr.extend(0x100u32.to_le_bytes());
                }
                let insns = [DW_CFA_ADVANCE_LOC | 2, DW_CFA_OFFSET_EXTENDED, 29, 3];
                d.extend(fde(DBG, dwarf64, at, cie_off, &addr, false, &[], &insns));
                let s = FrameSection::debug_frame(&d, bases(0));
                let ctx_s = format!("v{version} d64={dwarf64} asz={asz}");
                let cie_parsed = s.cie_at(cie_off).unwrap();
                assert_eq!(cie_parsed.version, version, "{ctx_s}");
                assert_eq!(cie_parsed.offset_size, if dwarf64 { 8 } else { 4 });
                assert_eq!(cie_parsed.address_size, asz);
                assert_eq!(cie_parsed.return_address_register, c.ra);
                assert!(!cie_parsed.has_augmentation_data);
                let (f, _) = s.fde_at(at).unwrap();
                let start = if asz == 8 { 0x1_0000_0000 } else { 0x8000_0000 };
                assert_eq!(
                    (f.initial_location, f.address_range),
                    (start, 0x100),
                    "{ctx_s}"
                );
                assert_eq!(f.cie_offset, cie_off);
                let mut ctx = UnwindContext::new();
                s.unwind_row(cie_parsed, f, start + 8, &mut ctx).unwrap();
                assert_eq!(ctx.location(), start + 8);
                assert_eq!(ctx.rule(29), RegRule::Offset(-12));
                assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(7, 8));
                s.unwind_row(cie_parsed, f, start + 7, &mut ctx).unwrap();
                assert_eq!(ctx.rule(29), RegRule::Unspecified);
                assert_eq!(ctx.end(), start + 8);
                assert_eq!(s.find_fde_linear(start + 0xff), Ok(Some(at)));
            }
        }
    }
}

#[test]
fn augmentations() {
    // zPLRSBG with an indirect pcrel personality, LSDA in the FDE.
    let mut c = CieSpec::new();
    c.augmentation = "zPLRSBG".into();
    let enc_p = DW_EH_PE_INDIRECT | DW_EH_PE_PCREL | DW_EH_PE_SDATA4;
    // CIE layout: length 4, id 4, version 1, "zPLRSBG\0" 8, caf 1, daf 1,
    // ra 1, aug len 1 => personality value at 4+4+1+8+3+1+1 = 22.
    let mut aug = vec![enc_p];
    aug.extend(pcrel4(22, 0x9000));
    aug.push(DW_EH_PE_UDATA4); // L
    aug.push(DW_EH_PE_PCREL | DW_EH_PE_SDATA4); // R
    c.aug_data = aug;
    let mut sec = cie(EH, &c);
    let at = sec.len();
    let mut addr = pcrel4(at + 8, 0x1000).to_vec();
    addr.extend(0x10u32.to_le_bytes());
    sec.extend(fde(
        EH,
        false,
        at,
        0,
        &addr,
        true,
        &0x7777u32.to_le_bytes(),
        &[],
    ));
    let s = FrameSection::eh_frame(&sec, bases(SEC_ADDR));
    let p = s.cie_at(0).unwrap();
    assert_eq!(p.personality_encoding, enc_p);
    assert_eq!(p.personality, Pointer::Indirect(0x9000));
    assert_eq!(p.lsda_encoding, DW_EH_PE_UDATA4);
    assert_eq!(p.fde_encoding, DW_EH_PE_PCREL | DW_EH_PE_SDATA4);
    assert!(p.signal_frame && p.bti && p.mte_tagged);
    let (f, _) = s.fde_at(at).unwrap();
    assert_eq!(f.lsda, Pointer::Value(0x7777));
    assert_eq!(f.augmentation_data_len, 4);
    assert_eq!(f.initial_location, 0x1000);

    // Unknown character after z: the rest is skipped by length.
    let mut c = CieSpec::new();
    c.augmentation = "zRX".into();
    c.aug_data = vec![DW_EH_PE_UDATA4, 1, 2, 3];
    let s2 = cie(EH, &c);
    let p = FrameSection::eh_frame(&s2, bases(0)).cie_at(0).unwrap();
    assert_eq!(p.fde_encoding, DW_EH_PE_UDATA4);
    assert_eq!(p.augmentation_data_len, 4);
    assert_eq!(p.instructions, p.augmentation_data + 4);

    // Unknown augmentation without z.
    for a in ["eh", "R", "S"] {
        let mut c = CieSpec::new();
        c.augmentation = a.into();
        let s3 = cie(EH, &c);
        assert_eq!(
            FrameSection::eh_frame(&s3, bases(0)).cie_at(0),
            Err(Error::UnknownAugmentation),
            "{a}"
        );
    }
    // Bad encodings in the data.
    let mut c = CieSpec::new();
    c.aug_data = vec![0x0f];
    let s4 = cie(EH, &c);
    assert_eq!(
        FrameSection::eh_frame(&s4, bases(0)).cie_at(0),
        Err(Error::BadPointerEncoding)
    );
    // Augmentation data longer than the entry.
    let mut c = CieSpec::new();
    c.aug_data = vec![DW_EH_PE_UDATA4];
    let mut s5 = cie(EH, &c);
    s5[4 + 4 + 1 + 3 + 3] = 100; // the augmentation length byte
    assert_eq!(
        FrameSection::eh_frame(&s5, bases(0)).cie_at(0),
        Err(Error::Truncated)
    );
    // 'P' whose pointer runs past the augmentation data.
    let mut c = CieSpec::new();
    c.augmentation = "zP".into();
    c.aug_data = vec![DW_EH_PE_UDATA8, 1, 2];
    c.instructions = vec![0; 8];
    let s6 = cie(EH, &c);
    assert_eq!(
        FrameSection::eh_frame(&s6, bases(0)).cie_at(0),
        Err(Error::Truncated)
    );
}

#[test]
fn malformed_entries() {
    let good = cie(EH, &CieSpec::new());
    let s = |d: &[u8]| FrameSection::eh_frame(d, bases(0)).cie_at(0);
    // Reserved length values.
    for l in [0xffff_fff0u32, 0xffff_fffe] {
        let mut d = good.clone();
        d[..4].copy_from_slice(&l.to_le_bytes());
        assert_eq!(s(&d), Err(Error::BadLength));
    }
    // Length past the end.
    let mut d = good.clone();
    d[0] += 1;
    assert_eq!(s(&d), Err(Error::Truncated));
    // 64-bit length past the end.
    let mut d = vec![0xff, 0xff, 0xff, 0xff];
    d.extend(u64::MAX.to_le_bytes());
    assert!(matches!(
        s(&d),
        Err(Error::Truncated) | Err(Error::ValueTooLarge)
    ));
    // Too short for the id.
    let d = [2u8, 0, 0, 0, 0, 0];
    assert_eq!(s(&d), Err(Error::Truncated));
    // Bad versions.
    for v in [0u8, 2, 5, 255] {
        let mut d = good.clone();
        d[8] = v;
        assert_eq!(s(&d), Err(Error::BadVersion), "version {v}");
    }
    // No zero byte ending the augmentation string inside the entry.
    let mut d = vec![6u8, 0, 0, 0, 0, 0, 0, 0, 1, b'z'];
    d.extend([0u8; 0]);
    assert_eq!(s(&d), Err(Error::Truncated));
    // Version 4 with a bad address size and a bad segment size.
    let mut c = CieSpec::new();
    c.version = 4;
    c.address_size = 2;
    assert_eq!(s(&cie(EH, &c)), Err(Error::BadAddressSize));
    c.address_size = 8;
    c.segment_size = 9;
    assert_eq!(s(&cie(EH, &c)), Err(Error::BadSegmentSize));
    // Empty section, and offsets past the end.
    assert_eq!(s(&[]), Err(Error::Truncated));
    let sec = FrameSection::eh_frame(&good, bases(0));
    assert_eq!(sec.entry_header(good.len()), Err(Error::Truncated));
    assert_eq!(sec.entry_header(usize::MAX), Err(Error::Truncated));
    assert_eq!(sec.find_fde_linear(0), Ok(None));
}

#[test]
fn cie_pointers() {
    let (data, offs) = eh_section(&[(0x1000, 0x10, vec![])]);
    let at = offs[0];
    // eh_frame: pointer to itself (id = 4 means "the length field"), to
    // before the section, to the middle of the CIE, and to another FDE.
    let set = |d: &mut Vec<u8>, id: u32| d[at + 4..at + 8].copy_from_slice(&id.to_le_bytes());
    let mut d = data.clone();
    set(&mut d, 4);
    assert_eq!(
        FrameSection::eh_frame(&d, bases(SEC_ADDR)).fde_at(at),
        Err(Error::BadCiePointer)
    );
    let mut d = data.clone();
    set(&mut d, (at + 4 + 1) as u32);
    assert_eq!(
        FrameSection::eh_frame(&d, bases(SEC_ADDR)).entry_header(at),
        Err(Error::BadCiePointer)
    );
    let mut d = data.clone();
    set(&mut d, (at + 4 - 2) as u32);
    assert!(FrameSection::eh_frame(&d, bases(SEC_ADDR))
        .fde_at(at)
        .is_err());

    // Two FDEs, the second pointing at the first.
    let (mut d, offs) = eh_section(&[(0x1000, 0x10, vec![]), (0x2000, 0x10, vec![])]);
    let a2 = offs[1];
    d[a2 + 4..a2 + 8].copy_from_slice(&((a2 + 4 - offs[0]) as u32).to_le_bytes());
    let s = FrameSection::eh_frame(&d, bases(SEC_ADDR));
    assert_eq!(s.fde_at(a2), Err(Error::BadCiePointer));
    assert_eq!(s.find_fde_linear(0x2000), Err(Error::BadCiePointer));

    // debug_frame: pointer to itself, past the end, and huge.
    let mut c = CieSpec::new();
    c.augmentation = String::new();
    let mut d = cie(DBG, &c);
    let at = d.len();
    let mut addr = 0x5000u64.to_le_bytes().to_vec();
    addr.extend(16u64.to_le_bytes());
    d.extend(fde(DBG, false, at, at, &addr, false, &[], &[]));
    assert_eq!(
        FrameSection::debug_frame(&d, bases(0)).fde_at(at),
        Err(Error::BadCiePointer)
    );
    d[at + 4..at + 8].copy_from_slice(&0x7fff_0000u32.to_le_bytes());
    assert_eq!(
        FrameSection::debug_frame(&d, bases(0)).fde_at(at),
        Err(Error::Truncated)
    );
}

#[test]
fn fde_addresses() {
    // Indirect or omitted FDE encodings cannot give an address.
    for (enc, err) in [
        (DW_EH_PE_INDIRECT | DW_EH_PE_UDATA4, Error::IndirectPointer),
        (DW_EH_PE_OMIT, Error::BadPointerEncoding),
    ] {
        let mut c = CieSpec::new();
        c.aug_data = vec![enc];
        let mut d = cie(EH, &c);
        let at = d.len();
        d.extend(fde(EH, false, at, 0, &[0; 8], true, &[], &[]));
        assert_eq!(FrameSection::eh_frame(&d, bases(0)).fde_at(at), Err(err));
    }
    // A start address near the top: the end saturates, no error.
    let mut c = CieSpec::new();
    c.aug_data = vec![DW_EH_PE_UDATA8];
    let mut d = cie(EH, &c);
    let at = d.len();
    let mut addr = (u64::MAX - 4).to_le_bytes().to_vec();
    addr.extend(100u64.to_le_bytes());
    d.extend(fde(EH, false, at, 0, &addr, true, &[], &[]));
    let s = FrameSection::eh_frame(&d, bases(0));
    let (f, c) = s.fde_at(at).unwrap();
    assert_eq!(f.end_address(), u64::MAX);
    assert!(!f.contains(u64::MAX) && f.contains(u64::MAX - 1));
    let mut ctx = UnwindContext::new();
    s.unwind_row(c, f, u64::MAX - 1, &mut ctx).unwrap();
    assert_eq!(ctx.end(), u64::MAX);
    assert_eq!(
        s.unwind_row(c, f, u64::MAX, &mut ctx),
        Err(Error::PcOutOfRange)
    );
    // textrel and datarel FDE addresses use the bases.
    for (enc, base) in [(DW_EH_PE_TEXTREL, 0x1000u64), (DW_EH_PE_DATAREL, 0x8000)] {
        let mut c = CieSpec::new();
        c.aug_data = vec![enc | DW_EH_PE_UDATA4];
        let mut d = cie(EH, &c);
        let at = d.len();
        d.extend(fde(
            EH,
            false,
            at,
            0,
            &[4, 0, 0, 0, 8, 0, 0, 0],
            true,
            &[],
            &[],
        ));
        let (f, _) = FrameSection::eh_frame(&d, bases(0)).fde_at(at).unwrap();
        assert_eq!((f.initial_location, f.address_range), (base + 4, 8));
        let mut b = bases(0);
        b.text = None;
        b.data = None;
        assert_eq!(
            FrameSection::eh_frame(&d, b).fde_at(at),
            Err(Error::MissingBase)
        );
    }
}

// ------------------------------------------------------------ programs

/// Runs `insns` as the only FDE (at 0x1000, length 0x100) of the default
/// CIE with `daf`; returns the rules at `pc`.
fn run_at(insns: &[u8], pc: u64) -> Result<UnwindContext, Error> {
    run_with(CieSpec::new(), insns, pc)
}

fn run_with(c: CieSpec, insns: &[u8], pc: u64) -> Result<UnwindContext, Error> {
    let mut d = cie(EH, &c);
    let at = d.len();
    let mut addr = pcrel4(at + 8, 0x1000).to_vec();
    addr.extend(0x100u32.to_le_bytes());
    d.extend(fde(EH, false, at, 0, &addr, true, &[], insns));
    let s = FrameSection::eh_frame(&d, bases(SEC_ADDR));
    let (f, c) = s.fde_at(at)?;
    let mut ctx = UnwindContext::new();
    s.unwind_row(c, f, pc, &mut ctx)?;
    Ok(ctx)
}

#[test]
fn every_instruction() {
    let mut p = Vec::new();
    p.extend([DW_CFA_ADVANCE_LOC | 1]); // 0x1001
    p.extend([DW_CFA_OFFSET_EXTENDED, 3, 2]); // rbx: cfa-16
    p.extend([DW_CFA_OFFSET_EXTENDED_SF, 12, 0x7e]); // r12: -2*-8 = cfa+16
    p.extend([DW_CFA_VAL_OFFSET, 13, 1]); // r13 = cfa-8
    p.extend([DW_CFA_VAL_OFFSET_SF, 14, 0x7f]); // r14 = cfa+8
    p.extend([DW_CFA_UNDEFINED, 15]);
    p.extend([DW_CFA_SAME_VALUE, 1]);
    p.extend([DW_CFA_REGISTER, 2, 100]);
    p.extend([DW_CFA_EXPRESSION, 4, 2, 0x77, 0x08]);
    p.extend([DW_CFA_VAL_EXPRESSION, 5, 1, 0x30]);
    p.extend([DW_CFA_GNU_ARGS_SIZE, 0x20]);
    p.extend([DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED, 8, 3]); // r8: -(3*-8) = cfa+24
    p.extend([DW_CFA_DEF_CFA_SF, 6, 0x7e]); // rbp + 16
    p.extend([DW_CFA_ADVANCE_LOC2, 2, 0]); // 0x1003
    p.extend([DW_CFA_DEF_CFA_OFFSET_SF, 0x7d]); // rbp + 24
    p.extend([DW_CFA_REMEMBER_STATE]);
    p.extend([DW_CFA_DEF_CFA_EXPRESSION, 3, 0x77, 0x10, 0x06]);
    p.extend([DW_CFA_RESTORE | 16]); // back to the CIE's rule
    p.extend([DW_CFA_RESTORE_EXTENDED, 3]); // rbx: unspecified in the CIE
    p.extend([DW_CFA_ADVANCE_LOC4, 4, 0, 0, 0]); // 0x1007
    p.extend([DW_CFA_RESTORE_STATE]);
    p.extend([DW_CFA_ADVANCE_LOC | 1]); // 0x1008
    p.extend([DW_CFA_SET_LOC]);
    let field = 0; // filled below: needs its section offset
    let _ = field;
    let set_loc_at = p.len();
    p.extend([0, 0, 0, 0]);
    p.extend([DW_CFA_DEF_CFA, 7, 0x80, 0x01]); // rsp + 128
    p.extend([DW_CFA_NOP, DW_CFA_NOP]);

    // Assemble by hand to patch the set_loc operand (pcrel sdata4).
    let mut d = cie(EH, &CieSpec::new());
    let at = d.len();
    let mut addr = pcrel4(at + 8, 0x1000).to_vec();
    addr.extend(0x100u32.to_le_bytes());
    let mut e = fde(EH, false, at, 0, &addr, true, &[], &p);
    let insns_at = e.len() - p.len();
    let op_off = at + insns_at + set_loc_at;
    e[insns_at + set_loc_at..insns_at + set_loc_at + 4].copy_from_slice(&pcrel4(op_off, 0x1050));
    d.extend(e);
    let s = FrameSection::eh_frame(&d, bases(SEC_ADDR));
    let (f, c) = s.fde_at(at).unwrap();
    let rs = rows(s, c, f, 1000).unwrap();
    let starts: Vec<u64> = rs.iter().map(|r| r.start).collect();
    assert_eq!(starts, [0x1000, 0x1001, 0x1003, 0x1007, 0x1008, 0x1050]);
    let r1 = &rs[1];
    assert_eq!(r1.cfa, CfaRule::RegisterOffset(6, 16));
    let expr_at = at + insns_at + 1 + 3 + 3 + 3 + 3 + 2 + 2 + 3 + 3;
    let get = |r: &Row, n: u64| r.regs.iter().find(|x| x.0 == n).map(|x| x.1);
    assert_eq!(get(r1, 3), Some(RegRule::Offset(-16)));
    assert_eq!(get(r1, 12), Some(RegRule::Offset(16)));
    assert_eq!(get(r1, 13), Some(RegRule::ValOffset(-8)));
    assert_eq!(get(r1, 14), Some(RegRule::ValOffset(8)));
    assert_eq!(get(r1, 15), Some(RegRule::Undefined));
    assert_eq!(get(r1, 1), Some(RegRule::SameValue));
    assert_eq!(get(r1, 2), Some(RegRule::Register(100)));
    assert_eq!(get(r1, 4), Some(RegRule::Expression(expr_at, 2)));
    assert_eq!(&d[expr_at..expr_at + 2], &[0x77, 0x08]);
    assert_eq!(get(r1, 5), Some(RegRule::ValExpression(expr_at + 2 + 3, 1)));
    assert_eq!(get(r1, 8), Some(RegRule::Offset(24)));
    assert_eq!(get(r1, 16), Some(RegRule::Offset(-8)));
    assert_eq!(r1.args_size, 0x20);
    let r2 = &rs[2];
    assert!(matches!(r2.cfa, CfaRule::Expression(_, 3)));
    assert_eq!(get(r2, 3), None);
    assert_eq!(get(r2, 16), Some(RegRule::Offset(-8)));
    // restore_state brings back the CFA and rbx.
    let r3 = &rs[3];
    assert_eq!(r3.cfa, CfaRule::RegisterOffset(6, 24));
    assert_eq!(get(r3, 3), Some(RegRule::Offset(-16)));
    assert_eq!(rs[5].cfa, CfaRule::RegisterOffset(7, 128));
    assert_eq!(rs[5].end, 0x1100);
    // Through unwind_row.
    let mut ctx = UnwindContext::new();
    s.unwind_row(c, f, 0x1004, &mut ctx).unwrap();
    assert_eq!((ctx.location(), ctx.end()), (0x1003, 0x1007));
    assert_eq!(ctx.stack_depth(), 1);
    s.unwind_row(c, f, 0x1060, &mut ctx).unwrap();
    assert_eq!(ctx.stack_depth(), 0);
    assert_eq!(ctx.initial_rule(16), RegRule::Offset(-8));
    assert_eq!(ctx.rule(1000), RegRule::Unspecified);
}

#[test]
fn alignment_factors() {
    let mut c = CieSpec::new();
    c.caf = 4;
    c.daf = 0;
    let insns = [
        DW_CFA_OFFSET | 3,
        5,
        DW_CFA_ADVANCE_LOC | 2,
        DW_CFA_DEF_CFA_OFFSET_SF,
        3,
    ];
    let ctx = run_with(c.clone(), &insns, 0x1008).unwrap();
    assert_eq!(ctx.location(), 0x1008);
    assert_eq!(ctx.rule(3), RegRule::Offset(0));
    assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(7, 0));
    let ctx = run_with(c.clone(), &insns, 0x1007).unwrap();
    assert_eq!((ctx.location(), ctx.end()), (0x1000, 0x1008));
    // Code alignment 0: every advance is 0, rows are empty but fine.
    c.caf = 0;
    let ctx = run_with(c.clone(), &insns, 0x1000).unwrap();
    assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(7, 0));
    // Huge factors: offsets wrap, advances fail.
    c.caf = u64::MAX;
    c.daf = i64::MIN;
    assert_eq!(
        run_with(c.clone(), &insns, 0x1000).err(),
        Some(Error::AddressOverflow)
    );
    let ctx = run_with(c, &insns[..2], 0x1000).unwrap();
    assert_eq!(ctx.rule(3), RegRule::Offset(i64::MIN));
}

#[test]
fn program_errors() {
    let e = |insns: &[u8]| run_at(insns, 0x10ff).err();
    // Register numbers past the bound.
    assert_eq!(
        e(&[DW_CFA_UNDEFINED, 0x80, 0x01]),
        Some(Error::RegisterOutOfRange)
    );
    assert_eq!(e(&[DW_CFA_UNDEFINED, 0x7f]), None);
    assert_eq!(
        e(&[
            DW_CFA_OFFSET_EXTENDED,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0x01,
            0
        ]),
        Some(Error::RegisterOutOfRange)
    );
    assert_eq!(
        e(&[DW_CFA_RESTORE_EXTENDED, 200, 1]),
        Some(Error::RegisterOutOfRange)
    );
    // A register past the bound as a source or CFA register is fine.
    assert_eq!(e(&[DW_CFA_REGISTER, 1, 0xff, 0x7f]), None);
    assert_eq!(e(&[DW_CFA_DEF_CFA, 0xff, 0x7f, 0]), None);
    // The remember stack.
    assert_eq!(e(&[DW_CFA_RESTORE_STATE]), Some(Error::StackUnderflow));
    let mut p = vec![DW_CFA_REMEMBER_STATE; MAX_STACK];
    assert_eq!(e(&p), None);
    p.push(DW_CFA_REMEMBER_STATE);
    assert_eq!(e(&p), Some(Error::StackOverflow));
    // CFA rules.
    let mut c = CieSpec::new();
    c.instructions = vec![];
    assert_eq!(
        run_with(c.clone(), &[DW_CFA_DEF_CFA_OFFSET, 8], 0x1000).err(),
        Some(Error::BadCfaRule)
    );
    assert_eq!(
        run_with(c.clone(), &[DW_CFA_DEF_CFA_OFFSET_SF, 8], 0x1000).err(),
        Some(Error::BadCfaRule)
    );
    let ctx = run_with(c.clone(), &[DW_CFA_DEF_CFA_REGISTER, 6], 0x1000).unwrap();
    assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(6, 0));
    let ctx = run_with(
        c.clone(),
        &[DW_CFA_DEF_CFA_EXPRESSION, 0, DW_CFA_DEF_CFA_REGISTER, 6],
        0x1000,
    )
    .unwrap();
    assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(6, 0));
    // Recognised but unsupported, and unknown.
    for op in [
        DW_CFA_GNU_WINDOW_SAVE,
        DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC,
        DW_CFA_MIPS_ADVANCE_LOC8,
    ] {
        assert_eq!(e(&[op, 0, 0, 0, 0, 0, 0, 0, 0]), Some(Error::Unsupported));
    }
    for op in [0x17u8, 0x1c, 0x30, 0x3f] {
        assert_eq!(e(&[op]), Some(Error::UnknownInstruction));
    }
    // Truncated operands.
    for op in [
        DW_CFA_ADVANCE_LOC1,
        DW_CFA_ADVANCE_LOC2,
        DW_CFA_ADVANCE_LOC4,
        DW_CFA_OFFSET_EXTENDED,
        DW_CFA_DEF_CFA,
        DW_CFA_EXPRESSION,
        DW_CFA_DEF_CFA_EXPRESSION,
        DW_CFA_SET_LOC,
    ] {
        assert_eq!(e(&[op]), Some(Error::Truncated), "{op:#x}");
    }
    assert_eq!(
        e(&[DW_CFA_DEF_CFA_EXPRESSION, 5, 1, 2]),
        Some(Error::Truncated)
    );
    assert_eq!(
        e(&[
            DW_CFA_OFFSET | 1,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0x7f
        ]),
        Some(Error::Leb128Overflow)
    );
    // An expression length that overflows.
    assert_eq!(
        e(&[
            DW_CFA_DEF_CFA_EXPRESSION,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0x01
        ]),
        Some(Error::Truncated)
    );
    // Location advances in a CIE, and restore in a CIE.
    for insns in [
        vec![DW_CFA_ADVANCE_LOC | 1],
        vec![DW_CFA_ADVANCE_LOC1, 1],
        vec![DW_CFA_SET_LOC, 0, 0, 0, 0],
        vec![DW_CFA_RESTORE | 3],
        vec![DW_CFA_RESTORE_EXTENDED, 3],
    ] {
        let mut c = CieSpec::new();
        c.instructions = insns;
        assert_eq!(
            run_with(c, &[], 0x1000).err(),
            Some(Error::InstructionInCie)
        );
    }
    // An advance overflowing 64 bits.
    let mut c = CieSpec::new();
    c.aug_data = vec![DW_EH_PE_UDATA8];
    let mut d = cie(EH, &c);
    let at = d.len();
    let mut addr = (u64::MAX - 1).to_le_bytes().to_vec();
    addr.extend(1u64.to_le_bytes());
    d.extend(fde(
        EH,
        false,
        at,
        0,
        &addr,
        true,
        &[],
        &[DW_CFA_ADVANCE_LOC | 2],
    ));
    let s = FrameSection::eh_frame(&d, bases(0));
    let (f, c) = s.fde_at(at).unwrap();
    let mut ctx = UnwindContext::new();
    assert_eq!(
        s.unwind_row(c, f, u64::MAX - 1, &mut ctx),
        Err(Error::AddressOverflow)
    );
}

#[test]
fn advances_past_the_range_and_set_loc() {
    // An advance past the end of the FDE: the row ends at the FDE's end.
    let ctx = run_at(
        &[DW_CFA_ADVANCE_LOC2, 0, 0x10, DW_CFA_DEF_CFA, 6, 16],
        0x10ff,
    )
    .unwrap();
    assert_eq!((ctx.location(), ctx.end()), (0x1000, 0x1100));
    assert_eq!(ctx.cfa(), CfaRule::RegisterOffset(7, 8));
    // set_loc backwards.
    let mut c = CieSpec::new();
    c.aug_data = vec![DW_EH_PE_UDATA8];
    let mut d = cie(EH, &c);
    let at = d.len();
    let mut addr = 0x1000u64.to_le_bytes().to_vec();
    addr.extend(0x100u64.to_le_bytes());
    let mut insns = vec![DW_CFA_SET_LOC];
    insns.extend(0xfffu64.to_le_bytes());
    d.extend(fde(EH, false, at, 0, &addr, true, &[], &insns));
    let s = FrameSection::eh_frame(&d, bases(0));
    let (f, c) = s.fde_at(at).unwrap();
    let mut ctx = UnwindContext::new();
    assert_eq!(s.unwind_row(c, f, 0x1000, &mut ctx), Err(Error::BadSetLoc));
}

// ------------------------------------------------------------ .eh_frame_hdr

/// An `.eh_frame_hdr` at `hdr_addr` for an `.eh_frame` at SEC_ADDR, with
/// the given table entries (location, FDE section offset), datarel sdata4.
fn hdr(hdr_addr: u64, entries: &[(u64, usize)], table_enc: u8) -> Vec<u8> {
    let mut h = vec![
        1,
        DW_EH_PE_PCREL | DW_EH_PE_SDATA4,
        DW_EH_PE_UDATA4,
        table_enc,
    ];
    h.extend(((SEC_ADDR as i64 - (hdr_addr as i64 + 4)) as i32).to_le_bytes());
    h.extend((entries.len() as u32).to_le_bytes());
    for (loc, off) in entries {
        let fde_addr = SEC_ADDR + *off as u64;
        if table_enc == DW_EH_PE_DATAREL | DW_EH_PE_SDATA4 {
            h.extend(((*loc as i64 - hdr_addr as i64) as i32).to_le_bytes());
            h.extend(((fde_addr as i64 - hdr_addr as i64) as i32).to_le_bytes());
        } else {
            let mut l = Vec::new();
            uleb(&mut l, *loc);
            uleb(&mut l, fde_addr);
            h.extend(l);
        }
    }
    h
}

#[test]
fn eh_frame_hdr_lookup() {
    let fdes: Vec<(u64, u32, Vec<u8>)> = (0..20)
        .map(|i| (0x1000 + 0x100 * i as u64, 0x80, vec![]))
        .collect();
    let (data, offs) = eh_section(&fdes);
    let eh = FrameSection::eh_frame(&data, bases(SEC_ADDR));
    let haddr = 0x30_0000;
    let entries: Vec<(u64, usize)> = fdes.iter().zip(&offs).map(|(f, o)| (f.0, *o)).collect();
    let hb = hdr(haddr, &entries, DW_EH_PE_DATAREL | DW_EH_PE_SDATA4);
    let h = EhFrameHdr::parse(&hb, haddr, 8).unwrap();
    let hd = h.header();
    assert_eq!(hd.version, 1);
    assert_eq!(hd.eh_frame_ptr, Pointer::Value(SEC_ADDR));
    assert_eq!(hd.fde_count, 20);
    assert!(hd.searchable);
    assert_eq!(hd.value_size, 4);
    assert_eq!(h.entry(3), Ok((0x1300, SEC_ADDR + offs[3] as u64)));
    assert_eq!(h.entry(20), Err(Error::IndexOutOfRange));
    for pc in 0xf00..0x2500u64 {
        let want = find_slow(eh, pc);
        assert_eq!(find_fde(h, eh, pc), Ok(want), "{pc:#x}");
        assert_eq!(eh.find_fde_linear(pc), Ok(want), "{pc:#x}");
    }
    assert_eq!(h.lookup(0xfff), Ok(None));
    assert_eq!(
        h.lookup(u64::MAX),
        Ok(Some((0x2300, SEC_ADDR + offs[19] as u64)))
    );

    // A uleb table cannot be searched: find_fde falls back to the scan.
    let hb2 = hdr(haddr, &entries, DW_EH_PE_ULEB128);
    let h2 = EhFrameHdr::parse(&hb2, haddr, 8).unwrap();
    assert!(!h2.header().searchable);
    assert_eq!(h2.lookup(0x1000), Err(Error::NotSearchable));
    assert_eq!(h2.entry(0), Err(Error::NotSearchable));
    assert_eq!(find_fde(h2, eh, 0x1310), Ok(Some(offs[3])));

    // Omitted count and table.
    let mut hb3 = hb.clone();
    hb3[2] = DW_EH_PE_OMIT;
    let h3 = EhFrameHdr::parse(&hb3, haddr, 8).unwrap();
    assert_eq!(h3.header().fde_count, 0);
    assert!(!h3.header().searchable);

    // Malformed: version, truncated table, huge count, bad FDE pointer.
    let mut b = hb.clone();
    b[0] = 2;
    assert_eq!(
        EhFrameHdr::parse(&b, haddr, 8).err(),
        Some(Error::BadHdrVersion)
    );
    assert_eq!(
        EhFrameHdr::parse(&hb[..hb.len() - 1], haddr, 8).err(),
        Some(Error::Truncated)
    );
    let mut b = hb.clone();
    b[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        EhFrameHdr::parse(&b, haddr, 8).err(),
        Some(Error::Truncated)
    );
    let mut b = hb.clone();
    b[3] = DW_EH_PE_DATAREL | DW_EH_PE_UDATA8;
    b[8..12].copy_from_slice(&0x2000_0000u32.to_le_bytes());
    assert_eq!(
        EhFrameHdr::parse(&b, haddr, 8).err(),
        Some(Error::Truncated)
    );
    assert_eq!(
        EhFrameHdr::parse(&[], haddr, 8).err(),
        Some(Error::Truncated)
    );
    assert_eq!(
        EhFrameHdr::parse(&[1, 0xff, 0xff, 0xff], haddr, 8)
            .unwrap()
            .header()
            .eh_frame_ptr,
        Pointer::Omitted
    );
    let bad = hdr(
        haddr,
        &[(0x1000, data.len() + 4)],
        DW_EH_PE_DATAREL | DW_EH_PE_SDATA4,
    );
    let hb4 = EhFrameHdr::parse(&bad, haddr, 8).unwrap();
    assert_eq!(find_fde(hb4, eh, 0x1000), Err(Error::BadFdePointer));
    // An unsorted table gives a wrong candidate, which find_fde rejects.
    let mut rev = entries.clone();
    rev.reverse();
    let hb5 = hdr(haddr, &rev, DW_EH_PE_DATAREL | DW_EH_PE_SDATA4);
    let h5 = EhFrameHdr::parse(&hb5, haddr, 8).unwrap();
    for pc in [0x1000u64, 0x1350, 0x2370] {
        let r = find_fde(h5, eh, pc).unwrap();
        assert!(r.is_none() || r == find_slow(eh, pc));
    }
    assert!(walk_hdr(&hb, haddr, eh) == 20);
}

#[test]
fn walk_handbuilt() {
    let (data, _) = eh_section(&[(
        0x1000,
        0x40,
        vec![DW_CFA_ADVANCE_LOC | 4, DW_CFA_DEF_CFA_OFFSET, 16],
    )]);
    let s = walk(FrameSection::eh_frame(&data, bases(SEC_ADDR)), 1000);
    assert_eq!((s.cies, s.fdes, s.rows), (1, 1, 2));
}
