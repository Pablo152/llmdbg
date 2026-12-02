//! Parses real binaries on this machine and compares the results with
//! `readelf` (GNU binutils) as an oracle. Skips if `readelf` is missing.
//!
//! Extra files can be added with `LDB_ELF_EXTRA=/path/a:/path/b`.

use std::path::{Path, PathBuf};
use std::process::Command;

use ldb_elf::consts::*;
use ldb_elf::{Elf, Error, SymbolTable};

fn readelf(args: &[&str], file: &Path) -> Option<String> {
    let out = Command::new("readelf")
        .env("LC_ALL", "C")
        .args(args)
        .arg(file)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn have_readelf() -> bool {
    Command::new("readelf").arg("--version").output().is_ok()
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

/// `readelf -W -S`: (name, offset, size, compressed flag) per section.
fn oracle_sections(file: &Path) -> Vec<(String, u64, u64, bool)> {
    let text = readelf(&["-W", "-S"], file).unwrap();
    let mut v = Vec::new();
    for line in text.lines() {
        let t = line.trim_start();
        if !t.starts_with('[') || t.starts_with("[Nr]") {
            continue;
        }
        let close = t.find(']').unwrap();
        let idx: usize = t[1..close].trim().parse().unwrap();
        let toks: Vec<&str> = t[close + 1..].split_whitespace().collect();
        assert_eq!(idx, v.len());
        if idx == 0 {
            v.push((String::new(), hex(toks[2]), hex(toks[3]), false));
        } else {
            // name type addr off size es [flags] lk inf al
            let flags = if toks.len() == 10 { toks[6] } else { "" };
            v.push((
                toks[0].to_string(),
                hex(toks[3]),
                hex(toks[4]),
                flags.contains('C'),
            ));
        }
    }
    v
}

/// `readelf -W -s` or `--dyn-syms`: per table, (value, size, name) of each
/// symbol, names stripped of version suffixes.
fn oracle_symbols(file: &Path, table: &str) -> Option<Vec<(u64, u64, String)>> {
    let arg = if table == ".dynsym" {
        "--dyn-syms"
    } else {
        "--syms"
    };
    let text = readelf(&["-W", arg], file).unwrap();
    let header = format!("Symbol table '{table}' contains ");
    let mut lines = text.lines();
    let count: usize = loop {
        let l = lines.next()?;
        if let Some(rest) = l.strip_prefix(&header) {
            break rest.split_whitespace().next().unwrap().parse().unwrap();
        }
    };
    lines.next(); // column titles
    let mut v = Vec::new();
    for l in lines.take(count) {
        let toks: Vec<&str> = l.split_whitespace().collect();
        let size = if let Some(h) = toks[2].strip_prefix("0x") {
            u64::from_str_radix(h, 16).unwrap()
        } else {
            toks[2].parse().unwrap()
        };
        let name = toks.get(7).map(|s| s.to_string()).unwrap_or_default();
        let name = match name.find('@') {
            Some(i) if table == ".dynsym" => name[..i].to_string(),
            _ => name,
        };
        v.push((hex(toks[1]), size, name));
    }
    assert_eq!(v.len(), count);
    Some(v)
}

fn oracle_build_id(file: &Path) -> Option<String> {
    let text = readelf(&["-n"], file).unwrap();
    text.lines().find_map(|l| {
        l.trim()
            .strip_prefix("Build ID: ")
            .map(|s| s.trim().to_string())
    })
}

fn oracle_phnum(file: &Path) -> usize {
    let text = readelf(&["-W", "-l"], file).unwrap();
    for l in text.lines() {
        if l.contains("There are no program headers") {
            return 0;
        }
        if let Some(rest) = l.strip_prefix("There are ") {
            return rest.split_whitespace().next().unwrap().parse().unwrap();
        }
        if l.starts_with("There is 1 program header") {
            return 1;
        }
    }
    panic!("no program header count in readelf output");
}

/// `readelf -W -d`: entry count and the strings of NEEDED and SONAME.
fn oracle_dynamic(file: &Path) -> Option<(usize, Vec<String>)> {
    let text = readelf(&["-W", "-d"], file).unwrap();
    let mut count = None;
    let mut names = Vec::new();
    for l in text.lines() {
        if l.starts_with("Dynamic section at offset") {
            let i = l.find("contains ").unwrap() + "contains ".len();
            count = Some(l[i..].split_whitespace().next().unwrap().parse().unwrap());
        }
        if l.contains("(NEEDED)") || l.contains("(SONAME)") {
            let a = l.find('[').unwrap();
            let b = l.rfind(']').unwrap();
            names.push(l[a + 1..b].to_string());
        }
    }
    count.map(|c| (c, names))
}

fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn check_symbols(elf: Elf, t: SymbolTable, oracle: &[(u64, u64, String)], file: &Path) {
    assert_eq!(t.count(), oracle.len(), "{}: symbol count", file.display());
    for (i, (value, size, name)) in oracle.iter().enumerate() {
        let sym = t.symbol(i).unwrap();
        assert_eq!(sym.st_value, *value, "{}: symbol {i} value", file.display());
        assert_eq!(sym.st_size, *size, "{}: symbol {i} size", file.display());
        let mut ours = s(t.symbol_name(&sym).unwrap());
        // readelf shows a section symbol by its section's name.
        if ours.is_empty() && sym.kind() == STT_SECTION {
            if let Ok(sh) = elf.section(sym.st_shndx as usize) {
                ours = s(elf.section_name(&sh).unwrap());
            }
        }
        assert_eq!(&ours, name, "{}: symbol {i} name", file.display());
    }
}

/// Compares everything with readelf; returns the number of checks made.
fn compare(file: &Path) -> usize {
    let data = std::fs::read(file).unwrap();
    let elf = Elf::parse(&data).unwrap_or_else(|e| panic!("{}: {e:?}", file.display()));
    let name = file.display();
    let mut checks = 0;

    let sections = oracle_sections(file);
    assert_eq!(elf.section_count(), sections.len(), "{name}: section count");
    for (i, (sname, off, size, compressed)) in sections.iter().enumerate() {
        let sh = elf.section(i).unwrap();
        assert_eq!(
            &s(elf.section_name(&sh).unwrap()),
            sname,
            "{name}: section {i} name"
        );
        assert_eq!(sh.sh_offset, *off, "{name}: section {i} offset");
        assert_eq!(sh.sh_size, *size, "{name}: section {i} size");
        assert_eq!(
            sh.is_compressed(),
            *compressed,
            "{name}: section {i} compressed"
        );
        let data = elf.section_data(&sh).unwrap();
        if sh.sh_type != SHT_NOBITS {
            assert_eq!(data.len() as u64, *size);
        }
        let ch = elf.compression_header(&sh).unwrap();
        if *compressed {
            let ch = ch.unwrap();
            assert!(ch.ch_type == ELFCOMPRESS_ZLIB || ch.ch_type == ELFCOMPRESS_ZSTD);
            assert!(ch.ch_size > 0);
        } else {
            assert!(ch.is_none());
        }
        if !sname.is_empty() {
            let found = elf
                .section_index_by_name(sname.as_bytes())
                .unwrap()
                .unwrap();
            assert_eq!(sections[found].0, *sname);
            assert!(found <= i);
        }
        checks += 1;
    }

    assert_eq!(
        elf.program_header_count(),
        oracle_phnum(file),
        "{name}: phnum"
    );
    for i in 0..elf.program_header_count() {
        let ph = elf.program_header(i).unwrap();
        assert_eq!(elf.segment_data(&ph).unwrap().len() as u64, ph.p_filesz);
    }

    for table in [".symtab", ".dynsym"] {
        let ours = if table == ".symtab" {
            elf.symtab()
        } else {
            elf.dynsym()
        }
        .unwrap();
        match (ours, oracle_symbols(file, table)) {
            (None, None) => {}
            (Some(t), Some(o)) => {
                check_symbols(elf, t, &o, file);
                checks += o.len();
            }
            (a, b) => panic!(
                "{name}: {table}: ours {:?}, readelf {:?}",
                a.is_some(),
                b.is_some()
            ),
        }
    }

    let id = elf.build_id().unwrap();
    let id_hex = id.map(|b| b.iter().map(|x| format!("{x:02x}")).collect::<String>());
    assert_eq!(id_hex, oracle_build_id(file), "{name}: build ID");
    checks += 1;

    let dynamic = elf.dynamic().unwrap();
    match (dynamic, oracle_dynamic(file)) {
        (None, None) => {}
        (Some(d), Some((count, names))) => {
            assert_eq!(d.count(), count, "{name}: dynamic count");
            let mut ours = Vec::new();
            for i in 0..d.count() {
                let e = d.entry(i).unwrap();
                if e.d_tag == DT_NEEDED || e.d_tag == DT_SONAME {
                    ours.push(s(d.string(&e).unwrap()));
                }
            }
            assert_eq!(ours, names, "{name}: NEEDED/SONAME");
            checks += count;
        }
        (a, b) => panic!(
            "{name}: dynamic: ours {:?}, readelf {:?}",
            a.is_some(),
            b.is_some()
        ),
    }
    checks
}

/// Compiles small C programs into an object, an executable and a shared
/// library, with zlib-compressed debug sections. Empty if gcc is missing.
fn compiled() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-elf-readelf");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("t.c");
    std::fs::write(
        &src,
        "int g = 3;\nstatic int s;\n__thread int tl;\n\
         int add(int a, int b) { return a + b + g + s + tl; }\n\
         int main(void) { return add(1, 2); }\n",
    )
    .unwrap();
    let mut out = Vec::new();
    let jobs: [(&str, &[&str]); 4] = [
        ("t.o", &["-g", "-gz=zlib", "-c"]),
        ("t_plain.o", &["-O1", "-c"]),
        ("t_exe", &["-g", "-gz=zlib", "-Wl,--build-id"]),
        (
            "libt.so",
            &[
                "-g",
                "-shared",
                "-fPIC",
                "-Wl,-soname,libt.so.1",
                "-Wl,--build-id",
            ],
        ),
    ];
    for (name, flags) in jobs {
        let path = dir.join(name);
        let ok = Command::new("gcc")
            .args(flags)
            .arg(&src)
            .arg("-o")
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            out.push(path);
        } else {
            eprintln!("gcc failed or missing for {name}; skipping it");
        }
    }
    out
}

/// True if `p` exists and is ELF64 (some distributions keep 32-bit
/// libraries under /usr/lib).
fn is_elf64(p: &Path) -> bool {
    match std::fs::read(p) {
        Ok(d) => d.len() > 4 && d[..4] == *b"\x7fELF" && d[4] == ELFCLASS64,
        Err(_) => false,
    }
}

fn system_files() -> Vec<PathBuf> {
    let candidates = [
        "/usr/bin/ls",
        "/usr/bin/bash",
        "/usr/lib/libc.so.6",
        "/usr/lib64/libc.so.6",
        "/lib/x86_64-linux-gnu/libc.so.6",
        "/usr/lib/x86_64-linux-gnu/libc.so.6",
        "/usr/lib/libm.so.6",
    ];
    let mut v: Vec<PathBuf> = candidates
        .iter()
        .map(PathBuf::from)
        .filter(|p| is_elf64(p))
        .collect();
    // This test binary: a large Rust executable with full debug info.
    v.push(std::env::current_exe().unwrap());
    if let Ok(extra) = std::env::var("LDB_ELF_EXTRA") {
        v.extend(
            extra
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        );
    }
    v
}

#[test]
fn matches_readelf() {
    if !have_readelf() {
        eprintln!("readelf not found; skipping");
        return;
    }
    let mut files = system_files();
    files.extend(compiled());
    let mut total = 0;
    for f in &files {
        let n = compare(f);
        eprintln!("{}: {n} checks", f.display());
        total += n;
    }
    assert!(files.len() >= 3, "too few files to compare");
    assert!(total > 0);
}

/// 32-bit ELF files are rejected cleanly, if one is present.
#[test]
fn rejects_elf32() {
    for p in [
        "/usr/lib/ld-linux.so.2",
        "/usr/lib32/libc.so.6",
        "/lib/ld-linux.so.2",
    ] {
        if let Ok(data) = std::fs::read(p) {
            if data.len() > 4 && data[4] == 1 {
                assert_eq!(Elf::parse(&data).map(|_| ()), Err(Error::UnsupportedClass));
            }
        }
    }
}
