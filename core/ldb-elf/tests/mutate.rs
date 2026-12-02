//! Deterministic mutation test: corrupts real and hand-built ELF files many
//! thousands of times with a fixed-seed generator and walks every accessor
//! on each result. Any panic is a failure.

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::Command;

use common::walk;
use ldb_elf::consts::*;
use ldb_elf::Elf;

/// xorshift64*: small, fixed, reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

/// Byte ranges where corruption matters most: the file header, the header
/// tables, and the contents of the sections the parser interprets.
fn hot_ranges(data: &[u8]) -> Vec<(usize, usize)> {
    let mut v = vec![(0, EHDR_SIZE.min(data.len()))];
    let elf = Elf::parse(data).expect("corpus file parses");
    let h = elf.header();
    let shoff = h.e_shoff as usize;
    v.push((shoff, shoff + elf.section_count() * SHDR_SIZE));
    let phoff = h.e_phoff as usize;
    v.push((phoff, phoff + elf.program_header_count() * PHDR_SIZE));
    for i in 0..elf.section_count() {
        let sh = elf.section(i).unwrap();
        let interesting = matches!(
            sh.sh_type,
            SHT_SYMTAB | SHT_DYNSYM | SHT_STRTAB | SHT_NOTE | SHT_DYNAMIC
        ) || sh.is_compressed();
        if interesting && sh.sh_type != SHT_NOBITS {
            let start = sh.sh_offset as usize;
            // Large tables: only their first entries.
            let end = start + (sh.sh_size as usize).min(4096);
            v.push((start, end));
        }
    }
    v.retain(|&(a, b)| a < b && b <= data.len());
    v
}

const INTERESTING: [u64; 10] = [
    0,
    1,
    0x7f,
    0xff,
    0xffff,
    0xffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    u64::MAX - 7,
    0x1_0000_0000,
];

fn mutate(rng: &mut Rng, buf: &mut Vec<u8>, ranges: &[(usize, usize)]) {
    let n = 1 + rng.below(4);
    for _ in 0..n {
        if buf.is_empty() {
            return;
        }
        let off = if rng.below(10) < 8 && !ranges.is_empty() {
            let (a, b) = ranges[rng.below(ranges.len())];
            a + rng.below(b - a)
        } else {
            rng.below(buf.len())
        };
        let off = off.min(buf.len() - 1);
        match rng.below(7) {
            0 => buf[off] = rng.next() as u8,
            1 => buf[off] ^= 1 << rng.below(8),
            2 => buf[off] = buf[off].wrapping_add(1 + rng.below(3) as u8),
            3 => buf[off] = 0xff,
            4 => {
                // A 4- or 8-byte interesting value, little-endian.
                let v = match rng.below(3) {
                    0 => INTERESTING[rng.below(INTERESTING.len())],
                    1 => (buf.len() as u64).wrapping_sub(rng.below(16) as u64),
                    _ => rng.next(),
                };
                let width = if rng.below(2) == 0 { 4 } else { 8 };
                for k in 0..width {
                    if off + k < buf.len() {
                        buf[off + k] = (v >> (8 * k)) as u8;
                    }
                }
            }
            5 => buf[off] = 0,
            _ => {
                let len = rng.below(buf.len() + 1);
                buf.truncate(len);
            }
        }
    }
}

/// Runs `iterations` mutations of `original`; returns how many mutants still
/// parsed, so the caller can check the mutations were not all trivially
/// rejected.
fn run(name: &str, original: &[u8], iterations: usize, seed: u64) -> usize {
    let ranges = hot_ranges(original);
    let mut rng = Rng(seed);
    let mut parsed = 0;
    for it in 0..iterations {
        let mut buf = original.to_vec();
        mutate(&mut rng, &mut buf, &ranges);
        let r = catch_unwind(AssertUnwindSafe(|| walk(&buf)));
        match r {
            Ok(Ok(_)) => parsed += 1,
            Ok(Err(_)) => {}
            Err(_) => {
                let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                    .join(format!("ldb-elf-crash-{name}-{it}"));
                let _ = std::fs::write(&path, &buf);
                panic!(
                    "panic on {name}, iteration {it}; input saved to {}",
                    path.display()
                );
            }
        }
    }
    parsed
}

#[test]
fn mutate_handbuilt() {
    let (f, _) = common::build();
    let parsed = run("handbuilt", &f, 100_000, 0x1234_5678_9abc_def1);
    assert!(parsed > 25_000, "only {parsed} mutants parsed");
}

#[test]
fn mutate_system_binary() {
    let p = "/usr/bin/ls";
    let Ok(data) = std::fs::read(p) else {
        eprintln!("{p} missing; skipping");
        return;
    };
    if data.len() < 5 || data[4] != ELFCLASS64 {
        eprintln!("{p} is not ELF64; skipping");
        return;
    }
    let parsed = run("ls", &data, 30_000, 0x0dd_ba11_cafe_f00d);
    assert!(parsed > 6_000, "only {parsed} mutants parsed");
}

#[test]
fn mutate_object_file() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-elf-mutate");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("m.c");
    std::fs::write(&src, "int x = 1;\nint f(int a) { return a * x; }\n").unwrap();
    let obj = dir.join("m.o");
    let ok = Command::new("gcc")
        .args(["-g", "-gz=zlib", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("gcc missing or failed; skipping");
        return;
    }
    let data = std::fs::read(&obj).unwrap();
    let parsed = run("object", &data, 50_000, 0xfeed_face_dead_beef);
    assert!(parsed > 12_000, "only {parsed} mutants parsed");
}
