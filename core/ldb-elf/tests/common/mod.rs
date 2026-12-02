//! Shared test helpers: a builder for small hand-made ELF files, and a walker
//! that calls every accessor of the parser on a file.

#![allow(dead_code)]

use ldb_elf::consts::*;
use ldb_elf::notes::{note_align, note_at};
use ldb_elf::{Elf, Error};

pub fn put16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn put32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn put64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn align(v: &mut Vec<u8>, a: usize) {
    while !v.len().is_multiple_of(a) {
        v.push(0);
    }
}

/// Base virtual address of the single `PT_LOAD` segment, which maps the
/// whole file.
pub const BASE: u64 = 0x40_0000;

/// Offsets of interesting places in the file made by `build`.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub shoff: usize,
    pub phoff: usize,
    pub shnum: usize,
    pub shstrtab_off: usize,
    pub symtab_off: usize,
    pub note_off: usize,
    pub dynamic_off: usize,
    pub dynstr_off: usize,
    pub zdebug_off: usize,
}

/// Section indices in the file made by `build`.
pub const S_SHSTRTAB: usize = 1;
pub const S_SYMTAB: usize = 2;
pub const S_STRTAB: usize = 3;
pub const S_NOTE: usize = 4;
pub const S_DYNSTR: usize = 5;
pub const S_DYNAMIC: usize = 6;
pub const S_DEBUG: usize = 7;
pub const S_BSS: usize = 8;
pub const SHNUM: usize = 9;

pub const BUILD_ID: [u8; 8] = [0xde, 0xad, 0xbe, 0xef, 0x01, 0x02, 0x03, 0x04];

struct Sec {
    name: u32,
    ty: u32,
    flags: u64,
    off: usize,
    size: usize,
    link: u32,
    info: u32,
    align: u64,
    entsize: u64,
}

fn name_off(table: &[u8], name: &str) -> u32 {
    let needle: Vec<u8> = [name.as_bytes(), &[0]].concat();
    table
        .windows(needle.len())
        .position(|w| w == needle.as_slice())
        .expect("name in table") as u32
}

/// Builds a small ELF64 executable-like file with a symbol table, a build ID
/// note, a dynamic section, a compressed section and a `.bss`.
pub fn build() -> (Vec<u8>, Layout) {
    let mut f = vec![0u8; EHDR_SIZE];
    let phoff = f.len();
    f.resize(phoff + 3 * PHDR_SIZE, 0);

    let shstrtab: &[u8] =
        b"\0.shstrtab\0.symtab\0.strtab\0.note.gnu.build-id\0.dynstr\0.dynamic\0.debug_info\0.bss\0";
    let shstrtab_off = f.len();
    f.extend_from_slice(shstrtab);

    let strtab: &[u8] = b"\0main\0foo\0";
    let strtab_off = f.len();
    f.extend_from_slice(strtab);

    align(&mut f, 8);
    let symtab_off = f.len();
    f.extend_from_slice(&[0u8; SYM_SIZE]); // null symbol
    let mut sym = |name: u32, info: u8, shndx: u16, value: u64, size: u64| {
        let mut s = [0u8; SYM_SIZE];
        put32(&mut s, 0, name);
        s[4] = info;
        s[5] = 0;
        put16(&mut s, 6, shndx);
        put64(&mut s, 8, value);
        put64(&mut s, 16, size);
        f.extend_from_slice(&s);
    };
    sym(1, (STB_GLOBAL << 4) | STT_FUNC, 1, BASE + 0x100, 42);
    sym(
        6,
        (STB_LOCAL << 4) | STT_OBJECT,
        S_BSS as u16,
        BASE + 0x200,
        8,
    );

    align(&mut f, 4);
    let note_off = f.len();
    // An ABI tag note first, then the build ID.
    let note = |name: &[u8], ty: u32, desc: &[u8], f: &mut Vec<u8>| {
        f.extend_from_slice(&(name.len() as u32).to_le_bytes());
        f.extend_from_slice(&(desc.len() as u32).to_le_bytes());
        f.extend_from_slice(&ty.to_le_bytes());
        f.extend_from_slice(name);
        align(f, 4);
        f.extend_from_slice(desc);
        align(f, 4);
    };
    note(
        b"GNU\0",
        NT_GNU_ABI_TAG,
        &[0, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
        &mut f,
    );
    note(b"GNU\0", NT_GNU_BUILD_ID, &BUILD_ID, &mut f);
    let note_size = f.len() - note_off;

    let dynstr: &[u8] = b"\0libc.so.6\0libfoo.so\0";
    let dynstr_off = f.len();
    f.extend_from_slice(dynstr);

    align(&mut f, 8);
    let dynamic_off = f.len();
    let dynent = |tag: i64, val: u64, f: &mut Vec<u8>| {
        f.extend_from_slice(&tag.to_le_bytes());
        f.extend_from_slice(&val.to_le_bytes());
    };
    dynent(DT_NEEDED, 1, &mut f);
    dynent(DT_NEEDED, 11, &mut f);
    dynent(DT_STRTAB, BASE + dynstr_off as u64, &mut f);
    dynent(DT_STRSZ, dynstr.len() as u64, &mut f);
    dynent(DT_NULL, 0, &mut f);
    dynent(DT_NULL, 0, &mut f); // padding slot after the terminator
    let dynamic_size = f.len() - dynamic_off;

    align(&mut f, 8);
    let zdebug_off = f.len();
    let mut chdr = [0u8; CHDR_SIZE];
    put32(&mut chdr, 0, ELFCOMPRESS_ZLIB);
    put64(&mut chdr, 8, 1000);
    put64(&mut chdr, 16, 1);
    f.extend_from_slice(&chdr);
    f.extend_from_slice(&[0x78, 0x9c, 1, 2, 3, 4, 5, 6]);
    let zdebug_size = f.len() - zdebug_off;

    let n = |s: &str| name_off(shstrtab, s);
    let secs = [
        Sec {
            name: 0,
            ty: SHT_NULL,
            flags: 0,
            off: 0,
            size: 0,
            link: 0,
            info: 0,
            align: 0,
            entsize: 0,
        },
        Sec {
            name: n(".shstrtab"),
            ty: SHT_STRTAB,
            flags: 0,
            off: shstrtab_off,
            size: shstrtab.len(),
            link: 0,
            info: 0,
            align: 1,
            entsize: 0,
        },
        Sec {
            name: n(".symtab"),
            ty: SHT_SYMTAB,
            flags: 0,
            off: symtab_off,
            size: 3 * SYM_SIZE,
            link: S_STRTAB as u32,
            info: 2,
            align: 8,
            entsize: SYM_SIZE as u64,
        },
        Sec {
            name: n(".strtab"),
            ty: SHT_STRTAB,
            flags: 0,
            off: strtab_off,
            size: strtab.len(),
            link: 0,
            info: 0,
            align: 1,
            entsize: 0,
        },
        Sec {
            name: n(".note.gnu.build-id"),
            ty: SHT_NOTE,
            flags: SHF_ALLOC,
            off: note_off,
            size: note_size,
            link: 0,
            info: 0,
            align: 4,
            entsize: 0,
        },
        Sec {
            name: n(".dynstr"),
            ty: SHT_STRTAB,
            flags: SHF_ALLOC,
            off: dynstr_off,
            size: dynstr.len(),
            link: 0,
            info: 0,
            align: 1,
            entsize: 0,
        },
        Sec {
            name: n(".dynamic"),
            ty: SHT_DYNAMIC,
            flags: SHF_ALLOC | SHF_WRITE,
            off: dynamic_off,
            size: dynamic_size,
            link: S_DYNSTR as u32,
            info: 0,
            align: 8,
            entsize: DYN_SIZE as u64,
        },
        Sec {
            name: n(".debug_info"),
            ty: SHT_PROGBITS,
            flags: SHF_COMPRESSED,
            off: zdebug_off,
            size: zdebug_size,
            link: 0,
            info: 0,
            align: 8,
            entsize: 0,
        },
        // NOBITS with an offset and size past the end of the file: legal.
        Sec {
            name: n(".bss"),
            ty: SHT_NOBITS,
            flags: SHF_ALLOC | SHF_WRITE,
            off: 0x10_0000,
            size: 0x10_0000,
            link: 0,
            info: 0,
            align: 8,
            entsize: 0,
        },
    ];
    assert_eq!(secs.len(), SHNUM);

    align(&mut f, 8);
    let shoff = f.len();
    for s in &secs {
        let mut h = [0u8; SHDR_SIZE];
        put32(&mut h, 0, s.name);
        put32(&mut h, 4, s.ty);
        put64(&mut h, 8, s.flags);
        put64(
            &mut h,
            16,
            if s.flags & SHF_ALLOC != 0 {
                BASE + s.off as u64
            } else {
                0
            },
        );
        put64(&mut h, 24, s.off as u64);
        put64(&mut h, 32, s.size as u64);
        put32(&mut h, 40, s.link);
        put32(&mut h, 44, s.info);
        put64(&mut h, 48, s.align);
        put64(&mut h, 56, s.entsize);
        f.extend_from_slice(&h);
    }

    // Program headers: PT_LOAD of the whole file, PT_NOTE, PT_DYNAMIC.
    let total = f.len() as u64;
    let phdrs = [
        (PT_LOAD, PF_R, 0u64, total, 0x1000u64),
        (PT_NOTE, PF_R, note_off as u64, note_size as u64, 4),
        (
            PT_DYNAMIC,
            PF_R | PF_W,
            dynamic_off as u64,
            dynamic_size as u64,
            8,
        ),
    ];
    for (i, (ty, flags, off, size, al)) in phdrs.iter().enumerate() {
        let o = phoff + i * PHDR_SIZE;
        put32(&mut f, o, *ty);
        put32(&mut f, o + 4, *flags);
        put64(&mut f, o + 8, *off);
        put64(&mut f, o + 16, BASE + *off);
        put64(&mut f, o + 24, BASE + *off);
        put64(&mut f, o + 32, *size);
        put64(&mut f, o + 40, *size);
        put64(&mut f, o + 48, *al);
    }

    // File header.
    f[0..4].copy_from_slice(b"\x7fELF");
    f[4] = ELFCLASS64;
    f[5] = ELFDATA2LSB;
    f[6] = EV_CURRENT;
    put16(&mut f, 16, ET_EXEC);
    put16(&mut f, 18, EM_X86_64);
    put32(&mut f, 20, 1);
    put64(&mut f, 24, BASE + 0x100);
    put64(&mut f, 32, phoff as u64);
    put64(&mut f, 40, shoff as u64);
    put16(&mut f, 52, EHDR_SIZE as u16);
    put16(&mut f, 54, PHDR_SIZE as u16);
    put16(&mut f, 56, 3);
    put16(&mut f, 58, SHDR_SIZE as u16);
    put16(&mut f, 60, SHNUM as u16);
    put16(&mut f, 62, S_SHSTRTAB as u16);

    let layout = Layout {
        shoff,
        phoff,
        shnum: SHNUM,
        shstrtab_off,
        symtab_off,
        note_off,
        dynamic_off,
        dynstr_off,
        zdebug_off,
    };
    (f, layout)
}

/// Offset of field `field_off` of section header `i`.
pub fn sh_field(l: &Layout, i: usize, field_off: usize) -> usize {
    l.shoff + i * SHDR_SIZE + field_off
}

/// Counts of what `walk` saw, so callers can check it did real work.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub sections: usize,
    pub names: usize,
    pub segments: usize,
    pub symbols: usize,
    pub notes: usize,
    pub dyn_entries: usize,
    pub compressed: usize,
}

/// Calls every accessor on `data`, ignoring errors. Panics only if the
/// parser does.
pub fn walk(data: &[u8]) -> Result<Seen, Error> {
    let elf = Elf::parse(data)?;
    let mut seen = Seen::default();
    let _ = elf.header();
    let _ = elf.data();
    let _ = elf.section_name_table();
    let _ = elf.section_name_table_index();
    // One past the end too, to exercise the index check.
    for i in 0..=elf.section_count() {
        let sh = match elf.section(i) {
            Ok(sh) => sh,
            Err(_) => continue,
        };
        seen.sections += 1;
        if elf.section_name(&sh).is_ok() {
            seen.names += 1;
        }
        let _ = elf.section_data(&sh);
        if let Ok(Some(_)) = elf.compression_header(&sh) {
            seen.compressed += 1;
        }
        if sh.sh_type == SHT_NOTE {
            if let Ok(d) = elf.section_data(&sh) {
                seen.notes += walk_notes(d, note_align(sh.sh_addralign));
            }
        }
        if sh.sh_type == SHT_SYMTAB || sh.sh_type == SHT_DYNSYM {
            if let Ok(t) = elf.symbol_table_at(i) {
                seen.symbols += walk_symbols(t);
            }
        }
        // Sections of any type, to exercise the type checks.
        let _ = elf.symbol_table_at(i);
    }
    for i in 0..=elf.program_header_count() {
        let ph = match elf.program_header(i) {
            Ok(ph) => ph,
            Err(_) => continue,
        };
        seen.segments += 1;
        let _ = elf.segment_data(&ph);
        let _ = elf.vaddr_to_offset(ph.p_vaddr);
        let _ = elf.vaddr_to_offset(ph.p_vaddr.wrapping_add(ph.p_filesz));
        if ph.p_type == PT_NOTE {
            if let Ok(d) = elf.segment_data(&ph) {
                seen.notes += walk_notes(d, note_align(ph.p_align));
            }
        }
    }
    let _ = elf.section_index_by_name(b".text");
    let _ = elf.section_index_by_name(b"");
    let _ = elf.section_index_by_type(SHT_PROGBITS);
    let _ = elf.program_header_index_by_type(PT_LOAD);
    let _ = elf.build_id();
    if let Ok(Some(t)) = elf.symtab() {
        let _ = t.symbol(t.count());
    }
    if let Ok(Some(t)) = elf.dynsym() {
        let _ = t.symbol(usize::MAX);
    }
    if let Ok(Some(d)) = elf.dynamic() {
        for i in 0..=d.count() {
            if let Ok(e) = d.entry(i) {
                seen.dyn_entries += 1;
                let _ = d.string(&e);
            }
        }
        let _ = d.find(DT_SONAME);
    }
    let _ = elf.vaddr_to_offset(u64::MAX);
    Ok(seen)
}

fn walk_symbols(t: ldb_elf::SymbolTable) -> usize {
    let mut n = 0;
    for i in 0..t.count() {
        if let Ok(s) = t.symbol(i) {
            n += 1;
            let _ = t.symbol_name(&s);
            let _ = (s.bind(), s.kind(), s.visibility());
        }
    }
    n
}

fn walk_notes(d: &[u8], align: usize) -> usize {
    let mut off = 0;
    let mut n = 0;
    while let Ok(Some((_note, next))) = note_at(d, off, align) {
        assert!(next > off, "note_at did not advance");
        n += 1;
        off = next;
    }
    n
}
