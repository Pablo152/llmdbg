//! Deterministic mutation test: corrupts hand-built and compiler-made
//! `.debug_line` sections many thousands of times with a fixed-seed
//! generator, parses every unit, runs every program to completion with an
//! opcode cap and calls every accessor. Any panic, or a program that does not
//! finish within the cap, is a failure.

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::Command;

use common::*;
use ldb_elf::Elf;
use ldb_line::consts::*;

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

const INTERESTING: [u64; 12] = [
    0,
    1,
    2,
    0x7f,
    0x80,
    0xff,
    0xffff,
    0xffff_fff0,
    0xffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    0x1_0000_0000,
];

fn mutate(rng: &mut Rng, buf: &mut Vec<u8>) {
    let n = 1 + rng.below(4);
    for _ in 0..n {
        if buf.is_empty() {
            return;
        }
        let off = rng.below(buf.len());
        match rng.below(9) {
            0 => buf[off] = rng.next() as u8,
            1 => buf[off] ^= 1 << rng.below(8),
            2 => buf[off] = buf[off].wrapping_add(1 + rng.below(3) as u8),
            3 => buf[off] = 0xff,
            4 => buf[off] = 0,
            5 => {
                let v = match rng.below(3) {
                    0 => INTERESTING[rng.below(INTERESTING.len())],
                    1 => (buf.len() as u64).wrapping_sub(rng.below(16) as u64),
                    _ => rng.next(),
                };
                let width = [1, 2, 4, 8][rng.below(4)];
                for k in 0..width {
                    if off + k < buf.len() {
                        buf[off + k] = (v >> (8 * k)) as u8;
                    }
                }
            }
            6 => {
                // A run of LEB128 continuation bytes.
                let len = 1 + rng.below(12);
                for k in 0..len {
                    if off + k < buf.len() {
                        buf[off + k] = 0x80 | rng.next() as u8;
                    }
                }
            }
            7 => {
                // Insert or delete a byte, shifting everything after it.
                if rng.below(2) == 0 {
                    buf.insert(off, rng.next() as u8);
                } else {
                    buf.remove(off);
                }
            }
            _ => {
                let len = rng.below(buf.len() + 1);
                buf.truncate(len);
            }
        }
    }
}

/// Runs `iterations` mutations of `line` (with fixed string sections);
/// returns how many units parsed and how many rows were produced in total, so
/// the caller can check the mutants were not all trivially rejected.
fn run_mutations(
    name: &str,
    line: &[u8],
    line_str: &[u8],
    strs: &[u8],
    iterations: usize,
    seed: u64,
) -> (usize, usize) {
    let mut rng = Rng(seed);
    let (mut units, mut rows) = (0, 0);
    // The mutants are made one by one from the seed (the same ones as in a sequential
    // loop), in batches, and each batch is walked on 16 threads.
    let mut it = 0;
    while it < iterations {
        let batch: Vec<(usize, Vec<u8>)> = (it..(it + 8192).min(iterations))
            .map(|i| {
                let mut buf = line.to_vec();
                mutate(&mut rng, &mut buf);
                (i, buf)
            })
            .collect();
        it += batch.len();
        let parts: Vec<(usize, usize)> = std::thread::scope(|s| {
            let hs: Vec<_> = batch
                .chunks(batch.len().div_ceil(16))
                .map(|c| {
                    s.spawn(move || {
                        let (mut units, mut rows) = (0, 0);
                        for (it, buf) in c {
                            // One opcode consumes at least one byte.
                            let cap = buf.len() + 1;
                            let r = catch_unwind(AssertUnwindSafe(|| walk(buf, line_str, strs, cap)));
                            match r {
                                Ok(seen) => {
                                    units += seen.units;
                                    rows += seen.rows;
                                }
                                Err(_) => {
                                    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                                        .join(format!("ldb-line-crash-{name}-{it}"));
                                    let _ = std::fs::write(&path, buf);
                                    panic!(
                                        "panic on {name}, iteration {it}; input saved to {}",
                                        path.display()
                                    );
                                }
                            }
                        }
                        (units, rows)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        });
        for (u, r) in parts {
            units += u;
            rows += r;
        }
    }
    (units, rows)
}

/// A section of hand-built units covering every version, both formats, the
/// DWARF 5 forms, define_file, unknown opcodes and VLIW.
fn handbuilt_section() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let line_str = b"\0/work\0main.c\0".to_vec();
    let strs = b"xx\0inc\0hdr.h\0".to_vec();
    let mut prog = Vec::new();
    set_address(&mut prog, 0x1000);
    advance_line(&mut prog, 9);
    std_op(&mut prog, DW_LNS_SET_COLUMN, &[5]);
    std_op(&mut prog, DW_LNS_COPY, &[]);
    special(&mut prog, 4, 1);
    std_op(&mut prog, DW_LNS_SET_FILE, &[2]);
    ext(&mut prog, DW_LNE_SET_DISCRIMINATOR, &[3]);
    std_op(&mut prog, DW_LNS_NEGATE_STMT, &[]);
    special(&mut prog, 2, -2);
    std_op(&mut prog, DW_LNS_CONST_ADD_PC, &[]);
    prog.push(DW_LNS_FIXED_ADVANCE_PC);
    prog.extend_from_slice(&3u16.to_le_bytes());
    std_op(&mut prog, DW_LNS_SET_PROLOGUE_END, &[]);
    std_op(&mut prog, DW_LNS_SET_EPILOGUE_BEGIN, &[]);
    std_op(&mut prog, DW_LNS_SET_BASIC_BLOCK, &[]);
    std_op(&mut prog, DW_LNS_SET_ISA, &[1]);
    std_op(&mut prog, 13, &[1, 2]);
    let mut entry = Vec::new();
    cstr(&mut entry, "gen.c");
    entry.extend([1, 2, 3]);
    ext(&mut prog, DW_LNE_DEFINE_FILE, &entry);
    ext(&mut prog, 0x80, &[1, 2, 3]);
    std_op(&mut prog, DW_LNS_ADVANCE_PC, &[10]);
    end_sequence(&mut prog);
    set_address(&mut prog, 0x2000);
    special(&mut prog, 1, 1);
    std_op(&mut prog, DW_LNS_ADVANCE_PC, &[4]);
    end_sequence(&mut prog);

    let v4t = v4_tables(
        &["/usr/include", "src"],
        &[("a.c", 2, 0, 0), ("b.h", 1, 5, 6)],
    );
    let mut sec = Vec::new();
    for version in [2u16, 3, 4] {
        for dwarf64 in [false, true] {
            let mut h = with_opcode_13(Hdr::new(version));
            h.dwarf64 = dwarf64;
            if version == 4 && dwarf64 {
                h.max_ops = 3;
                h.min_inst = 4;
            }
            sec.extend(unit(&h, &v4t, &prog));
        }
    }
    for dwarf64 in [false, true] {
        let off = |s: u64| -> Vec<u8> {
            if dwarf64 {
                s.to_le_bytes().to_vec()
            } else {
                (s as u32).to_le_bytes().to_vec()
            }
        };
        let dir_fmt = [(DW_LNCT_PATH, DW_FORM_LINE_STRP)];
        let dirs = [off(1), off(3)].concat();
        let file_fmt = [
            (DW_LNCT_PATH, DW_FORM_STRING),
            (DW_LNCT_DIRECTORY_INDEX, DW_FORM_UDATA),
            (DW_LNCT_MD5, DW_FORM_DATA16),
            (DW_LNCT_SIZE, DW_FORM_DATA4),
            (DW_LNCT_TIMESTAMP, DW_FORM_BLOCK),
            (0x2001, DW_FORM_STRP),
            (0x2002, DW_FORM_STRX2),
        ];
        let mut files = Vec::new();
        for k in 0..3u8 {
            cstr(&mut files, "f.c");
            uleb(&mut files, k as u64 % 2);
            files.extend([k; 16]);
            files.extend(1234u32.to_le_bytes());
            files.extend([1, k]);
            files.extend(off(3));
            files.extend([k, 0]);
        }
        let tables = [v5_list(&dir_fmt, 2, &dirs), v5_list(&file_fmt, 3, &files)].concat();
        let mut h = with_opcode_13(Hdr::new(5));
        h.dwarf64 = dwarf64;
        sec.extend(unit(&h, &tables, &prog));
    }
    (sec, line_str, strs)
}

/// A header where opcode 13 is a standard opcode with two operands.
fn with_opcode_13(mut h: Hdr) -> Hdr {
    h.opcode_base = 14;
    h.std_lengths = [&STD_LENGTHS[..], &[2]].concat();
    h
}

#[test]
fn mutate_handbuilt() {
    let (sec, line_str, strs) = handbuilt_section();
    // Sanity: the original is fully valid.
    let seen = walk(&sec, &line_str, &strs, sec.len() + 1);
    assert_eq!(seen.units, 8);
    assert_eq!(seen.rows, 8 * 6);
    let (units, rows) = run_mutations(
        "handbuilt",
        &sec,
        &line_str,
        &strs,
        100_000,
        0x1234_5678_9abc_def1,
    );
    eprintln!("handbuilt: {units} units parsed, {rows} rows");
    assert!(units > 100_000 * 4, "only {units} units parsed");
}

/// The uncompressed `.debug_line`, `.debug_line_str` and `.debug_str` of
/// an executable built here, or `None` if the compiler is missing.
fn compiled(cc: &str, dwarf: &str, extra: &[&str]) -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-line-mutate");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("m.c");
    std::fs::write(
        &src,
        "static inline int sq(int v) { return v * v; }\n\
         int f(int a) { int s = 0; for (int i = 0; i < a; i++) s += sq(i) ^ a; return s; }\n\
         int main(int c, char **v) { (void)v; return f(c) + sq(c); }\n",
    )
    .unwrap();
    let exe = dir.join(format!("m-{cc}{dwarf}{}", extra.join("")));
    let ok = Command::new(cc)
        .args([dwarf, "-O2", "-gz=none"])
        .args(extra)
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return None;
    }
    let data = std::fs::read(&exe).unwrap();
    let elf = Elf::parse(&data).unwrap();
    let get = |n: &[u8]| -> Vec<u8> {
        match elf.section_index_by_name(n).unwrap() {
            Some(i) => elf.section_data(&elf.section(i).unwrap()).unwrap().to_vec(),
            None => Vec::new(),
        }
    };
    Some((
        get(b".debug_line"),
        get(b".debug_line_str"),
        get(b".debug_str"),
    ))
}

#[test]
fn mutate_compiled() {
    let builds: [(&str, &str, &[&str], u64); 4] = [
        ("gcc", "-gdwarf-4", &[], 0xfeed_face_dead_beef),
        ("gcc", "-gdwarf-5", &[], 0x0dd_ba11_cafe_f00d),
        ("clang", "-gdwarf-5", &[], 0x5eed_0000_0000_0001),
        ("clang", "-gdwarf-5", &["-gdwarf64"], 0x5eed_0000_0000_0002),
    ];
    for (cc, dwarf, extra, seed) in builds {
        let Some((line, line_str, strs)) = compiled(cc, dwarf, extra) else {
            eprintln!("{cc} missing or failed; skipping");
            continue;
        };
        let seen = walk(&line, &line_str, &strs, line.len() + 1);
        assert!(seen.units > 0 && seen.rows > 0);
        let name = format!("{cc}{dwarf}{}", extra.join(""));
        let (units, rows) = run_mutations(&name, &line, &line_str, &strs, 25_000, seed);
        eprintln!("{name}: {units} units parsed, {rows} rows");
        // A single unit each: a third of the mutants must still parse.
        assert!(units > 25_000 / 3, "only {units} units parsed");
    }
}
