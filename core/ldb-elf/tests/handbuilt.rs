//! Tests on small ELF files built byte by byte, including truncated and
//! malformed ones.

mod common;

use common::*;
use ldb_elf::consts::*;
use ldb_elf::notes::{build_id_in, is_gnu, note_at, note_header_at};
use ldb_elf::{string_at, CompressionHeader, Elf, Error};

#[test]
fn parses_good_file() {
    let (f, l) = build();
    let elf = Elf::parse(&f).unwrap();
    let h = elf.header();
    assert_eq!(h.e_type, ET_EXEC);
    assert_eq!(h.e_machine, EM_X86_64);
    assert_eq!(h.e_entry, BASE + 0x100);
    assert_eq!(elf.section_count(), SHNUM);
    assert_eq!(elf.program_header_count(), 3);
    assert_eq!(elf.section_name_table_index(), S_SHSTRTAB);

    let names: Vec<Vec<u8>> = (0..SHNUM)
        .map(|i| elf.section_name(&elf.section(i).unwrap()).unwrap().to_vec())
        .collect();
    let expected: [&[u8]; SHNUM] = [
        b"",
        b".shstrtab",
        b".symtab",
        b".strtab",
        b".note.gnu.build-id",
        b".dynstr",
        b".dynamic",
        b".debug_info",
        b".bss",
    ];
    for i in 0..SHNUM {
        assert_eq!(names[i], expected[i], "section {i}");
    }
    assert_eq!(elf.section_index_by_name(b".dynamic"), Ok(Some(S_DYNAMIC)));
    assert_eq!(elf.section_index_by_name(b".bss"), Ok(Some(S_BSS)));
    assert_eq!(elf.section_index_by_name(b".text"), Ok(None));
    assert_eq!(elf.section_index_by_name(b".dyn"), Ok(None));
    assert_eq!(elf.section_index_by_type(SHT_NOTE), Ok(Some(S_NOTE)));
    assert_eq!(elf.section_index_by_type(SHT_REL), Ok(None));
    assert_eq!(elf.program_header_index_by_type(PT_DYNAMIC), Ok(Some(2)));
    assert_eq!(elf.section(SHNUM), Err(Error::IndexOutOfRange));
    assert_eq!(elf.section(usize::MAX), Err(Error::IndexOutOfRange));
    assert_eq!(elf.program_header(3), Err(Error::IndexOutOfRange));

    let strtab = elf.section(S_STRTAB).unwrap();
    assert_eq!(elf.section_data(&strtab).unwrap(), b"\0main\0foo\0");
    let bss = elf.section(S_BSS).unwrap();
    assert_eq!(elf.section_data(&bss), Ok(&b""[..]));
    let load = elf.program_header(0).unwrap();
    assert_eq!(elf.segment_data(&load).unwrap().len(), f.len());
    assert_eq!(elf.vaddr_to_offset(BASE + 7), Ok(Some(7)));
    assert_eq!(elf.vaddr_to_offset(BASE - 1), Ok(None));
    assert_eq!(elf.vaddr_to_offset(BASE + f.len() as u64), Ok(None));
    let _ = l;
}

#[test]
fn symbols() {
    let (f, _) = build();
    let elf = Elf::parse(&f).unwrap();
    let t = elf.symtab().unwrap().unwrap();
    assert_eq!(t.section_index, S_SYMTAB);
    assert_eq!(t.count(), 3);
    let main = t.symbol(1).unwrap();
    assert_eq!(t.symbol_name(&main), Ok(&b"main"[..]));
    assert_eq!(main.bind(), STB_GLOBAL);
    assert_eq!(main.kind(), STT_FUNC);
    assert_eq!(main.st_value, BASE + 0x100);
    assert_eq!(main.st_size, 42);
    let foo = t.symbol(2).unwrap();
    assert_eq!(t.symbol_name(&foo), Ok(&b"foo"[..]));
    assert_eq!(foo.bind(), STB_LOCAL);
    assert_eq!(foo.kind(), STT_OBJECT);
    assert_eq!(foo.st_shndx as usize, S_BSS);
    assert_eq!(t.symbol_name(&t.symbol(0).unwrap()), Ok(&b""[..]));
    assert_eq!(t.symbol(3), Err(Error::IndexOutOfRange));
    assert_eq!(elf.dynsym(), Ok(None));
    assert_eq!(elf.symbol_table_at(S_STRTAB), Err(Error::WrongSectionType));
    assert_eq!(elf.symbol_table_at(99), Err(Error::IndexOutOfRange));
}

#[test]
fn notes_and_build_id() {
    let (f, l) = build();
    let elf = Elf::parse(&f).unwrap();
    assert_eq!(elf.build_id(), Ok(Some(&BUILD_ID[..])));
    let sh = elf.section(S_NOTE).unwrap();
    let d = elf.section_data(&sh).unwrap();
    let (n1, next) = note_at(d, 0, 4).unwrap().unwrap();
    assert_eq!(n1.n_type, NT_GNU_ABI_TAG);
    assert_eq!(n1.name, b"GNU");
    assert_eq!(n1.desc.len(), 16);
    assert_eq!(next, 32);
    let (n2, next2) = note_at(d, next, 4).unwrap().unwrap();
    assert_eq!(n2.n_type, NT_GNU_BUILD_ID);
    assert_eq!(n2.desc, BUILD_ID);
    assert_eq!(next2, d.len());
    assert_eq!(note_at(d, next2, 4), Ok(None));
    assert_eq!(build_id_in(d, 4), Some(&BUILD_ID[..]));
    assert!(is_gnu(b"GNU") && is_gnu(b"GNU\0") && !is_gnu(b"GNUX") && !is_gnu(b"GN"));

    // The build ID is still found through PT_NOTE when the section's type is
    // changed.
    let mut g = f.clone();
    put32(&mut g, sh_field(&l, S_NOTE, 4), SHT_PROGBITS);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(elf.build_id(), Ok(Some(&BUILD_ID[..])));

    // A descriptor size running past the area is rejected.
    let mut g = f.clone();
    put32(&mut g, l.note_off + 32 + 4, 0xffff_fff0);
    let elf = Elf::parse(&g).unwrap();
    let d = elf.section_data(&elf.section(S_NOTE).unwrap()).unwrap();
    assert_eq!(note_at(d, 32, 4), Err(Error::BadNote));
    assert_eq!(note_header_at(d, 32, 4), Err(Error::BadNote));
    assert_eq!(build_id_in(d, 4), None);
    // Both the section and the segment are now broken.
    assert_eq!(elf.build_id(), Ok(None));

    // A header cut short.
    assert_eq!(note_at(&d[..8], 0, 4), Err(Error::BadNote));
    assert_eq!(note_at(&d[..8], 9, 4), Err(Error::BadNote));
    // The final padding may be missing.
    let short: [u8; 13] = [1, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, b'X'];
    let (n, next) = note_at(&short, 0, 4).unwrap().unwrap();
    assert_eq!(
        (n.n_type, n.name, n.desc, next),
        (7, &b"X"[..], &b""[..], 13)
    );
}

#[test]
fn notes_aligned_to_eight() {
    // namesz 4 ("GNU\0"), descsz 12, type 5: desc padded to 16 with 8-byte
    // alignment.
    let mut d = vec![4, 0, 0, 0, 12, 0, 0, 0, 5, 0, 0, 0];
    d.extend_from_slice(b"GNU\0");
    d.extend_from_slice(&[1; 12]);
    d.extend_from_slice(&[0; 4]);
    d.extend_from_slice(&[4, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0]);
    d.extend_from_slice(b"GNU\0");
    d.extend_from_slice(&[0xab, 0, 0, 0, 0, 0, 0, 0]);
    let (n, next) = note_at(&d, 0, 8).unwrap().unwrap();
    assert_eq!((n.n_type, n.desc.len(), next), (5, 12, 32));
    assert_eq!(build_id_in(&d, 8), Some(&[0xab][..]));
}

#[test]
fn dynamic() {
    let (f, l) = build();
    let elf = Elf::parse(&f).unwrap();
    let d = elf.dynamic().unwrap().unwrap();
    assert_eq!(d.count(), 5);
    let e0 = d.entry(0).unwrap();
    assert_eq!(e0.d_tag, DT_NEEDED);
    assert_eq!(d.string(&e0), Ok(&b"libc.so.6"[..]));
    assert_eq!(d.string(&d.entry(1).unwrap()), Ok(&b"libfoo.so"[..]));
    assert_eq!(d.entry(4).unwrap().d_tag, DT_NULL);
    assert_eq!(d.entry(5), Err(Error::IndexOutOfRange));
    assert_eq!(d.find(DT_STRSZ), Ok(Some(21)));
    assert_eq!(d.find(DT_SONAME), Ok(None));

    // Without section headers, the table comes from PT_DYNAMIC and the
    // strings through DT_STRTAB.
    let mut g = f.clone();
    put64(&mut g, 40, 0);
    put16(&mut g, 60, 0);
    put16(&mut g, 62, 0);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(elf.section_count(), 0);
    assert_eq!(elf.section_name_table(), Err(Error::NoSectionNameTable));
    let d = elf.dynamic().unwrap().unwrap();
    assert_eq!(d.count(), 5);
    assert_eq!(d.string(&d.entry(1).unwrap()), Ok(&b"libfoo.so"[..]));
    assert_eq!(elf.build_id(), Ok(Some(&BUILD_ID[..])));

    // DT_STRTAB pointing nowhere: entries readable, strings not.
    let mut h = g.clone();
    put64(&mut h, l.dynamic_off + 2 * 16 + 8, 0x1234);
    let elf = Elf::parse(&h).unwrap();
    let d = elf.dynamic().unwrap().unwrap();
    assert_eq!(d.count(), 5);
    assert_eq!(d.string(&d.entry(0).unwrap()), Err(Error::BadString));

    // The dynamic section's link must be a string table.
    let mut g = f.clone();
    put32(&mut g, sh_field(&l, S_DYNAMIC, 40), S_SYMTAB as u32);
    assert_eq!(
        Elf::parse(&g).unwrap().dynamic(),
        Err(Error::WrongSectionType)
    );
}

#[test]
fn compressed_section() {
    let (f, l) = build();
    let elf = Elf::parse(&f).unwrap();
    let sh = elf.section(S_DEBUG).unwrap();
    assert!(sh.is_compressed());
    assert_eq!(
        elf.compression_header(&sh),
        Ok(Some(CompressionHeader {
            ch_type: ELFCOMPRESS_ZLIB,
            ch_size: 1000,
            ch_addralign: 1,
        }))
    );
    assert_eq!(
        elf.compression_header(&elf.section(S_SYMTAB).unwrap()),
        Ok(None)
    );
    let mut g = f.clone();
    put64(&mut g, sh_field(&l, S_DEBUG, 32), 10);
    let elf = Elf::parse(&g).unwrap();
    let sh = elf.section(S_DEBUG).unwrap();
    assert_eq!(
        elf.compression_header(&sh),
        Err(Error::BadCompressionHeader)
    );
}

#[test]
fn header_errors() {
    let (f, _) = build();
    assert_eq!(Elf::parse(&[]).unwrap_err(), Error::Truncated);
    assert_eq!(Elf::parse(&f[..63]).unwrap_err(), Error::Truncated);
    let bad = |off: usize, v: u8| {
        let mut g = f.clone();
        g[off] = v;
        Elf::parse(&g).map(|_| ()).unwrap_err()
    };
    assert_eq!(bad(0, 0), Error::BadMagic);
    assert_eq!(bad(3, b'G'), Error::BadMagic);
    assert_eq!(bad(4, 1), Error::UnsupportedClass);
    assert_eq!(bad(5, 2), Error::UnsupportedEncoding);
    assert_eq!(bad(6, 0), Error::UnsupportedVersion);
    assert_eq!(bad(58, 40), Error::BadHeaderEntrySize);
    assert_eq!(bad(54, 32), Error::BadHeaderEntrySize);

    let with = |off: usize, width: usize, v: u64| {
        let mut g = f.clone();
        match width {
            2 => put16(&mut g, off, v as u16),
            8 => put64(&mut g, off, v),
            _ => unreachable!(),
        }
        Elf::parse(&g).map(|_| ())
    };
    assert_eq!(with(40, 8, f.len() as u64), Err(Error::TableOutOfBounds));
    assert_eq!(with(40, 8, u64::MAX), Err(Error::TableOutOfBounds));
    assert_eq!(with(40, 8, u64::MAX - 10), Err(Error::TableOutOfBounds));
    assert_eq!(with(60, 2, 0xfff0), Err(Error::TableOutOfBounds));
    assert_eq!(with(32, 8, u64::MAX), Err(Error::TableOutOfBounds));
    assert_eq!(with(56, 2, 0xfffe), Err(Error::TableOutOfBounds));
    // No program headers when the count is 0, whatever the entry size.
    let mut g = f.clone();
    put16(&mut g, 56, 0);
    put16(&mut g, 54, 0);
    assert_eq!(Elf::parse(&g).unwrap().program_header_count(), 0);
}

#[test]
fn extended_numbering() {
    let (f, l) = build();
    let mut g = f.clone();
    put16(&mut g, 60, 0); // e_shnum
    put16(&mut g, 62, SHN_XINDEX); // e_shstrndx
    put16(&mut g, 56, PN_XNUM); // e_phnum
    put64(&mut g, sh_field(&l, 0, 32), SHNUM as u64); // sh_size of section 0
    put32(&mut g, sh_field(&l, 0, 40), S_SHSTRTAB as u32); // sh_link
    put32(&mut g, sh_field(&l, 0, 44), 3); // sh_info
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(elf.section_count(), SHNUM);
    assert_eq!(elf.section_name_table_index(), S_SHSTRTAB);
    assert_eq!(elf.program_header_count(), 3);
    assert_eq!(elf.section_index_by_name(b".symtab"), Ok(Some(S_SYMTAB)));

    // An extended count larger than the file.
    put64(&mut g, sh_field(&l, 0, 32), u64::MAX);
    assert_eq!(Elf::parse(&g).map(|_| ()), Err(Error::TableOutOfBounds));
}

#[test]
fn section_errors() {
    let (f, l) = build();

    // Section-name table index out of range or not a string table.
    let mut g = f.clone();
    put16(&mut g, 62, 200);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(elf.section_name_table(), Err(Error::NoSectionNameTable));
    assert_eq!(
        elf.section_index_by_name(b".bss"),
        Err(Error::NoSectionNameTable)
    );
    assert_eq!(
        elf.section_name(&elf.section(1).unwrap()),
        Err(Error::NoSectionNameTable)
    );
    let mut g = f.clone();
    put16(&mut g, 62, S_SYMTAB as u16);
    assert_eq!(
        Elf::parse(&g).unwrap().section_name_table(),
        Err(Error::NoSectionNameTable)
    );

    // A name offset past the table, and a table with no final zero.
    let mut g = f.clone();
    put32(&mut g, sh_field(&l, S_STRTAB, 0), 0xffff_ffff);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(
        elf.section_name(&elf.section(S_STRTAB).unwrap()),
        Err(Error::BadString)
    );
    // Unreadable names are skipped by lookup.
    assert_eq!(elf.section_index_by_name(b".dynamic"), Ok(Some(S_DYNAMIC)));
    let mut g = f.clone();
    let shstr_size = elf.section(S_SHSTRTAB).unwrap().sh_size;
    put64(&mut g, sh_field(&l, S_SHSTRTAB, 32), shstr_size - 1);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(
        elf.section_name(&elf.section(S_BSS).unwrap()),
        Err(Error::BadString)
    );
    assert_eq!(string_at(b"abc", 0), Err(Error::BadString));
    assert_eq!(string_at(b"abc\0", 3), Ok(&b""[..]));
    assert_eq!(string_at(b"abc\0", 4), Err(Error::BadString));
    assert_eq!(string_at(b"abc\0", u64::MAX), Err(Error::BadString));

    // Section data out of the file, with overflowing offset + size.
    let mut g = f.clone();
    put64(&mut g, sh_field(&l, S_STRTAB, 24), u64::MAX - 2);
    let elf = Elf::parse(&g).unwrap();
    assert_eq!(
        elf.section_data(&elf.section(S_STRTAB).unwrap()),
        Err(Error::Truncated)
    );
    assert_eq!(elf.symtab().map(|_| ()), Err(Error::Truncated));

    // Symbol table: wrong entry size, bad link.
    let mut g = f.clone();
    put64(&mut g, sh_field(&l, S_SYMTAB, 56), 16);
    assert_eq!(
        Elf::parse(&g).unwrap().symtab().map(|_| ()),
        Err(Error::BadEntrySize)
    );
    let mut g = f.clone();
    put32(&mut g, sh_field(&l, S_SYMTAB, 40), S_NOTE as u32);
    assert_eq!(
        Elf::parse(&g).unwrap().symtab().map(|_| ()),
        Err(Error::WrongSectionType)
    );
    let mut g = f.clone();
    put32(&mut g, sh_field(&l, S_SYMTAB, 40), 1000);
    assert_eq!(
        Elf::parse(&g).unwrap().symtab().map(|_| ()),
        Err(Error::IndexOutOfRange)
    );
    // A symbol table whose size is not a multiple of the entry size.
    let mut g = f.clone();
    put64(&mut g, sh_field(&l, S_SYMTAB, 32), 3 * SYM_SIZE as u64 - 1);
    assert_eq!(
        Elf::parse(&g).unwrap().symtab().unwrap().unwrap().count(),
        2
    );
    // A symbol name past its string table.
    let mut g = f.clone();
    put32(&mut g, l.symtab_off + SYM_SIZE, 500);
    let elf = Elf::parse(&g).unwrap();
    let t = elf.symtab().unwrap().unwrap();
    assert_eq!(t.symbol_name(&t.symbol(1).unwrap()), Err(Error::BadString));
}

/// Every prefix of the file parses or fails cleanly, and walking it never
/// panics.
#[test]
fn every_truncation() {
    let (f, _) = build();
    let full = walk(&f).unwrap();
    assert_eq!(
        full,
        Seen {
            sections: SHNUM,
            names: SHNUM,
            segments: 3,
            symbols: 3,
            notes: 4,
            dyn_entries: 5,
            compressed: 1,
        }
    );
    for len in 0..f.len() {
        let _ = walk(&f[..len]);
    }
}
