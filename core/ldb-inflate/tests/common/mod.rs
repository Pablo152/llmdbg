//! Shared test helpers: a bit writer for hand-made streams, a fixed-seed
//! generator, Python's `zlib` as a compressor, and gcc builds with
//! compressed and uncompressed debug sections.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use ldb_elf::consts::*;
use ldb_elf::Elf;

/// xorshift64*: small, fixed, reproducible.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// Writes a DEFLATE bit stream, least significant bit first.
#[derive(Default)]
pub struct BitWriter {
    pub out: Vec<u8>,
    nbits: usize,
}

impl BitWriter {
    /// Writes the low `n` bits of `v`, first bit first (for header fields
    /// and extra bits).
    pub fn bits(&mut self, v: u32, n: u32) {
        for i in 0..n {
            if self.nbits.is_multiple_of(8) {
                self.out.push(0);
            }
            if i < 32 && (v >> i) & 1 != 0 {
                *self.out.last_mut().unwrap() |= 1 << (self.nbits % 8);
            }
            self.nbits += 1;
        }
    }
    /// Writes a Huffman codeword of `n` bits, most significant bit first.
    pub fn code(&mut self, code: u32, n: u32) {
        for i in (0..n).rev() {
            self.bits((code >> i) & 1, 1);
        }
    }
    /// Pads to a byte boundary with zeros.
    pub fn align(&mut self) {
        self.nbits = self.out.len() * 8;
    }
    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

/// Canonical codewords for `lens` (RFC 1951, section 3.2.2).
pub fn canonical(lens: &[u8]) -> Vec<u32> {
    let mut bl_count = [0u32; 16];
    for &l in lens {
        if l != 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut next = [0u32; 16];
    let mut code = 0;
    for b in 1..16 {
        code = (code + bl_count[b - 1]) << 1;
        next[b] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                0
            } else {
                let c = next[l as usize];
                next[l as usize] += 1;
                c
            }
        })
        .collect()
}

/// Fixed-code codeword and length for literal/length symbol `s`.
pub fn fixed_lit(s: u32) -> (u32, u32) {
    match s {
        0..=143 => (0x30 + s, 8),
        144..=255 => (0x190 + s - 144, 9),
        256..=279 => (s - 256, 7),
        _ => (0xc0 + s - 280, 8),
    }
}

/// Wraps a raw DEFLATE stream in a zlib header and trailer.
pub fn zlib_wrap(raw: &[u8], data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x78, 0x9c];
    v.extend_from_slice(raw);
    v.extend_from_slice(&ldb_inflate::adler32(data).to_be_bytes());
    v
}

/// Decompresses a zlib stream into a buffer of `size` bytes.
pub fn zdec(input: &[u8], size: usize) -> Result<(Vec<u8>, usize), ldb_inflate::Error> {
    let mut out = vec![0u8; size];
    let n = ldb_inflate::zlib_decompress(input, &mut out)?;
    Ok((out, n))
}

/// Decompresses a raw DEFLATE stream into a buffer of `size` bytes.
pub fn rdec(input: &[u8], size: usize) -> Result<(Vec<u8>, usize), ldb_inflate::Error> {
    let mut out = vec![0u8; size];
    let n = ldb_inflate::inflate(input, &mut out)?;
    Ok((out, n))
}

pub fn have_python() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import zlib"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// One `zlib.compressobj` configuration.
#[derive(Debug, Clone, Copy)]
pub struct Cfg {
    pub level: i32,
    /// 9..=15 for zlib streams, -15..=-9 for raw DEFLATE.
    pub wbits: i32,
    pub mem_level: i32,
    pub strategy: i32,
}

const PY_COMPRESS: &str = r#"
import sys, zlib, struct
data = sys.stdin.buffer.read()
out = sys.stdout.buffer
for arg in sys.argv[1:]:
    level, wbits, mem, strat = (int(x) for x in arg.split(','))
    c = zlib.compressobj(level, zlib.DEFLATED, wbits, mem, strat)
    z = c.compress(data) + c.flush()
    out.write(struct.pack('<Q', len(z)))
    out.write(z)
"#;

/// Compresses `data` with Python's `zlib` once per configuration.
pub fn py_compress(data: &[u8], cfgs: &[Cfg]) -> Vec<Vec<u8>> {
    let args: Vec<String> = cfgs
        .iter()
        .map(|c| format!("{},{},{},{}", c.level, c.wbits, c.mem_level, c.strategy))
        .collect();
    let mut child = Command::new("python3")
        .args(["-I", "-c", PY_COMPRESS])
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3");
    let mut stdin = child.stdin.take().unwrap();
    let data = data.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&data).unwrap());
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "python3 failed");
    let mut v = Vec::new();
    let mut o = 0;
    let s = &out.stdout;
    while o < s.len() {
        let n = u64::from_le_bytes(s[o..o + 8].try_into().unwrap()) as usize;
        v.push(s[o + 8..o + 8 + n].to_vec());
        o += 8 + n;
    }
    assert_eq!(v.len(), cfgs.len());
    v
}

/// The same gcc program built twice, with `-gz=zlib` and `-gz=none`, plus an
/// object file built both ways.
pub struct Builds {
    pub exe_zlib: PathBuf,
    pub exe_none: PathBuf,
    pub obj_zlib: PathBuf,
    pub obj_none: PathBuf,
}

/// Number of generated translation units and functions per unit. About
/// 35 MB of uncompressed debug sections in the executable.
const UNITS: usize = 16;
const FUNCS: usize = 3000;

fn gen_unit(u: usize, rng: &mut Rng) -> String {
    let types = ["int", "long", "double", "char *", "unsigned char", "short"];
    let mut s = String::from(
        "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <stdint.h>\n",
    );
    for i in 0..FUNCS {
        s += &format!("struct u{u}s{i} {{\n");
        for j in 0..2 + rng.below(7) {
            s += &format!("  {} f{j};\n", types[rng.below(types.len())]);
        }
        if i > 0 {
            s += &format!("  struct u{u}s{} *prev;\n", i - 1);
        }
        s += "};\n";
        s += &format!(
            "static inline int u{u}h{i}(struct u{u}s{i} *p, int x) {{ int y = x * {}; \
             for (int k = 0; k < x; k++) y += k ^ {i}; return y + (int)sizeof(*p); }}\n",
            1 + rng.below(99)
        );
        let call = if i > 0 {
            format!("if (b > {i}) t += u{u}f{}(a + 1, b - 1);", i - 1)
        } else {
            String::new()
        };
        s += &format!(
            "int u{u}f{i}(int a, int b) {{ struct u{u}s{i} v; memset(&v, 0, sizeof v); \
             int t = u{u}h{i}(&v, a); {call} return t; }}\n"
        );
    }
    s += &format!(
        "int u{u}_entry(int c) {{ return u{u}f{}(c, c); }}\n",
        FUNCS - 1
    );
    s
}

fn gcc(args: &[&str], dir: &Path) -> bool {
    Command::new("gcc")
        .args(args)
        .current_dir(dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn build_all() -> Option<Builds> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-inflate-gcc-v2");
    let b = Builds {
        exe_zlib: dir.join("prog_zlib"),
        exe_none: dir.join("prog_none"),
        obj_zlib: dir.join("u0_zlib.o"),
        obj_none: dir.join("u0_none.o"),
    };
    if b.exe_zlib.exists() && b.exe_none.exists() && b.obj_zlib.exists() && b.obj_none.exists() {
        return Some(b);
    }
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng(0x5eed_0fc0de);
    let mut units = Vec::new();
    for u in 0..UNITS {
        let name = format!("u{u}.c");
        std::fs::write(dir.join(&name), gen_unit(u, &mut rng)).unwrap();
        units.push(name);
    }
    let mut main = String::new();
    for u in 0..UNITS {
        main += &format!("int u{u}_entry(int c);\n");
    }
    main += "int main(int c, char **v) { (void)v; int t = 0;\n";
    for u in 0..UNITS {
        main += &format!("  t += u{u}_entry(c);\n");
    }
    main += "  return t & 1; }\n";
    std::fs::write(dir.join("main.c"), main).unwrap();
    units.push("main.c".to_string());

    // Compile the units in parallel, both ways.
    let mut handles = Vec::new();
    for gz in ["zlib", "none"] {
        for unit in &units {
            let dir = dir.clone();
            let unit = unit.clone();
            let gz = gz.to_string();
            handles.push(std::thread::spawn(move || {
                let obj = format!("{}_{gz}.o", unit.trim_end_matches(".c"));
                let opt = format!("-gz={gz}");
                // No recorded switches: DW_AT_producer would differ in -gz.
                gcc(
                    &[
                        "-g3",
                        "-gno-record-gcc-switches",
                        "-O1",
                        &opt,
                        "-c",
                        &unit,
                        "-o",
                        &obj,
                    ],
                    &dir,
                )
            }));
        }
    }
    if !handles.into_iter().all(|h| h.join().unwrap()) {
        return None;
    }
    for gz in ["zlib", "none"] {
        let objs: Vec<String> = units
            .iter()
            .map(|u| format!("{}_{gz}.o", u.trim_end_matches(".c")))
            .collect();
        let exe = format!("prog_{gz}.tmp");
        let opt = format!("-gz={gz}");
        let mut args: Vec<&str> = vec![&opt, "-o", &exe];
        args.extend(objs.iter().map(|s| s.as_str()));
        if !gcc(&args, &dir) {
            return None;
        }
        std::fs::rename(dir.join(&exe), dir.join(format!("prog_{gz}"))).unwrap();
    }
    Some(b)
}

/// Builds (once per test binary; cached on disk) the gcc programs. `None`
/// if gcc is missing or fails.
pub fn builds() -> Option<&'static Builds> {
    static B: OnceLock<Option<Builds>> = OnceLock::new();
    B.get_or_init(build_all).as_ref()
}

/// Every section of `file` whose name starts with `.debug`, as
/// (name, compression header if compressed, raw section bytes).
pub fn debug_sections(data: &[u8]) -> Vec<(String, Option<ldb_elf::CompressionHeader>, Vec<u8>)> {
    let elf = Elf::parse(data).unwrap();
    let mut v = Vec::new();
    for i in 0..elf.section_count() {
        let sh = elf.section(i).unwrap();
        if sh.sh_type == SHT_NOBITS {
            continue;
        }
        let name = String::from_utf8_lossy(elf.section_name(&sh).unwrap()).into_owned();
        if !name.starts_with(".debug") {
            continue;
        }
        let ch = elf.compression_header(&sh).unwrap();
        v.push((name, ch, elf.section_data(&sh).unwrap().to_vec()));
    }
    v
}

/// The uncompressed `.debug*` sections of the `-gz=none` executable, largest
/// first.
pub fn real_sections() -> Option<Vec<(String, Vec<u8>)>> {
    let b = builds()?;
    let data = std::fs::read(&b.exe_none).unwrap();
    let mut v: Vec<(String, Vec<u8>)> = debug_sections(&data)
        .into_iter()
        .map(|(n, ch, d)| {
            assert!(ch.is_none());
            (n, d)
        })
        .collect();
    v.sort_by_key(|(_, d)| std::cmp::Reverse(d.len()));
    Some(v)
}

/// Runs `f` on every job on up to 16 threads (the jobs are independent: each spawns its
/// own `python3` and checks its own streams), returning the results in job order and
/// re-raising the first panic with its message.
pub fn par_map<T: Sync, R: Send>(jobs: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = (0..jobs.len()).map(|_| None).collect();
    let done: Vec<(usize, R)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads.min(jobs.len()))
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= jobs.len() {
                            break mine;
                        }
                        mine.push((i, f(&jobs[i])));
                    }
                })
            })
            .collect();
        let mut all = Vec::new();
        for h in hs {
            all.extend(h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        }
        all
    });
    for (i, r) in done {
        out[i] = Some(r);
    }
    out.into_iter().map(|r| r.expect("every job ran")).collect()
}
