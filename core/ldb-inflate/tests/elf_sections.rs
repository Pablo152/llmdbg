//! End to end: decompresses every `SHF_COMPRESSED` section of a gcc
//! `-g -gz=zlib` build (an object file and a linked executable) and compares
//! it with the same section of the same program built `-gz=none`.

mod common;

use std::path::Path;

use common::*;
use ldb_elf::consts::*;
use ldb_elf::Elf;

/// Returns the number of compressed sections checked and their total
/// uncompressed size.
fn compare(zlib: &Path, none: &Path) -> (usize, usize) {
    let zdata = std::fs::read(zlib).unwrap();
    let ndata = std::fs::read(none).unwrap();
    let z = Elf::parse(&zdata).unwrap();
    let n = Elf::parse(&ndata).unwrap();
    let mut count = 0;
    let mut bytes = 0;
    for i in 0..z.section_count() {
        let sh = z.section(i).unwrap();
        let Some(ch) = z.compression_header(&sh).unwrap() else {
            continue;
        };
        let name = z.section_name(&sh).unwrap();
        let label = String::from_utf8_lossy(name).into_owned();
        assert_eq!(ch.ch_type, ELFCOMPRESS_ZLIB, "{label}");
        let body = &z.section_data(&sh).unwrap()[CHDR_SIZE..];
        let mut out = vec![0u8; ch.ch_size as usize];
        let used = ldb_inflate::zlib_decompress(body, &mut out)
            .unwrap_or_else(|e| panic!("{}: {label}: {e:?}", zlib.display()));
        assert!(used <= body.len());
        // Object files built with -g3 have several `.debug_macro` sections
        // (one per COMDAT group), so pair sections by index when both files
        // have the same layout, and by name otherwise.
        let same_layout = n.section_count() == z.section_count()
            && n.section_name(&n.section(i).unwrap()).unwrap() == name;
        let j = if same_layout {
            i
        } else {
            n.section_index_by_name(name)
                .unwrap()
                .unwrap_or_else(|| panic!("{label} missing from {}", none.display()))
        };
        let nsh = n.section(j).unwrap();
        assert!(!nsh.is_compressed());
        let expect = n.section_data(&nsh).unwrap();
        assert!(out == expect, "{}: {label} differs", zlib.display());
        count += 1;
        bytes += out.len();
    }
    (count, bytes)
}

#[test]
fn gcc_gz_zlib_sections() {
    let Some(b) = builds() else {
        eprintln!("gcc missing or failed; skipping");
        return;
    };
    let (c1, b1) = compare(&b.obj_zlib, &b.obj_none);
    eprintln!("object file: {c1} compressed sections, {b1} bytes");
    let (c2, b2) = compare(&b.exe_zlib, &b.exe_none);
    eprintln!("executable: {c2} compressed sections, {b2} bytes");
    assert!(c1 >= 5 && c2 >= 5, "too few compressed sections");
    assert!(b2 > 10 << 20);
}
