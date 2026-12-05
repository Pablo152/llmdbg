//! Deterministic mutation test: corrupts hand-built and compiler-made
//! `.eh_frame`, `.debug_frame` and `.eh_frame_hdr` sections many thousands
//! of times with a fixed-seed generator, parses every entry, runs every
//! FDE's instructions with an instruction cap, looks rows up at several PCs
//! and searches the header table. Any panic, or a program that does not
//! finish within the cap, is a failure.

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::Command;

use common::*;
use ldb_cfi::consts::*;
use ldb_cfi::{Bases, FrameSection, SectionKind};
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

const INTERESTING: [u64; 13] = [
    0,
    1,
    2,
    4,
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

/// Byte values that are interesting in CFI: opcodes, encodings, ids.
const BYTES: [u8; 20] = [
    DW_CFA_REMEMBER_STATE,
    DW_CFA_RESTORE_STATE,
    DW_CFA_DEF_CFA_EXPRESSION,
    DW_CFA_SET_LOC,
    DW_CFA_ADVANCE_LOC4,
    DW_CFA_GNU_ARGS_SIZE,
    DW_CFA_DEF_CFA_OFFSET,
    DW_CFA_RESTORE | 16,
    DW_CFA_OFFSET | 63,
    DW_CFA_ADVANCE_LOC | 63,
    DW_EH_PE_OMIT,
    DW_EH_PE_ALIGNED,
    DW_EH_PE_INDIRECT | DW_EH_PE_PCREL | DW_EH_PE_SDATA4,
    DW_EH_PE_FUNCREL | DW_EH_PE_ULEB128,
    DW_EH_PE_TEXTREL | DW_EH_PE_SLEB128,
    b'z',
    b'P',
    b'L',
    b'R',
    0,
];

fn mutate(rng: &mut Rng, buf: &mut Vec<u8>) {
    let n = 1 + rng.below(4);
    for _ in 0..n {
        if buf.is_empty() {
            return;
        }
        let off = rng.below(buf.len());
        match rng.below(10) {
            0 => buf[off] = rng.next() as u8,
            1 => buf[off] ^= 1 << rng.below(8),
            2 => buf[off] = buf[off].wrapping_add(1 + rng.below(3) as u8),
            3 => buf[off] = BYTES[rng.below(BYTES.len())],
            4 => buf[off] = if rng.below(2) == 0 { 0 } else { 0xff },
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
                if rng.below(2) == 0 {
                    buf.insert(off, rng.next() as u8);
                } else {
                    buf.remove(off);
                }
            }
            8 => {
                // Copy a chunk elsewhere (moves entries and pointers around).
                let len = 1 + rng.below(16);
                let src = rng.below(buf.len());
                for k in 0..len {
                    if src + k < buf.len() && off + k < buf.len() {
                        buf[off + k] = buf[src + k];
                    }
                }
            }
            _ => {
                let len = rng.below(buf.len() + 1);
                buf.truncate(len);
            }
        }
    }
}

/// What to mutate: a frame section and maybe its `.eh_frame_hdr`.
struct Input {
    name: String,
    kind: SectionKind,
    data: Vec<u8>,
    bases: Bases,
    hdr: Option<(Vec<u8>, u64)>,
}

fn section(kind: SectionKind, data: &[u8], b: Bases) -> FrameSection<'_> {
    match kind {
        SectionKind::EhFrame => FrameSection::eh_frame(data, b),
        SectionKind::DebugFrame => FrameSection::debug_frame(data, b),
    }
}

fn run_mutations(inp: &Input, iterations: usize, seed: u64) -> (usize, usize, usize) {
    let mut rng = Rng(seed);
    // The mutants are made one by one from the seed (the same ones as in a sequential
    // loop) and checked on all CPUs.
    let make = |_: usize| {
        let mut buf = inp.data.clone();
        let mut hdr = inp.hdr.clone();
        // A quarter of the time, corrupt the header instead (or as well).
        let which = rng.below(4);
        if which != 0 {
            mutate(&mut rng, &mut buf);
        }
        if which <= 1 {
            if let Some((h, _)) = hdr.as_mut() {
                mutate(&mut rng, h);
            }
        }
        (buf, hdr)
    };
    let check = |it: usize, (buf, hdr): &(Vec<u8>, Option<(Vec<u8>, u64)>)| {
        // One instruction consumes at least one byte.
        let cap = buf.len() + 1;
        let r = catch_unwind(AssertUnwindSafe(|| {
            let sec = section(inp.kind, buf, inp.bases);
            let s = walk(sec, cap);
            let n = match hdr {
                Some((h, a)) => walk_hdr(h, *a, sec),
                None => 0,
            };
            (s, n)
        }));
        match r {
            Ok((s, n)) => (s.fdes, s.rows, n),
            Err(_) => {
                let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
                let path = dir.join(format!("ldb-cfi-crash-{}-{it}", inp.name));
                let _ = std::fs::write(&path, buf);
                if let Some((h, _)) = hdr {
                    let _ =
                        std::fs::write(dir.join(format!("ldb-cfi-crash-{}-{it}.hdr", inp.name)), h);
                }
                panic!(
                    "panic on {}, iteration {it}; input saved to {}",
                    inp.name,
                    path.display()
                );
            }
        }
    };
    let (mut fdes, mut rows, mut hdr_entries) = (0, 0, 0);
    for (f, r, h) in par_mutants(iterations, make, check) {
        fdes += f;
        rows += r;
        hdr_entries += h;
    }
    (fdes, rows, hdr_entries)
}

/// Checks `n` mutants on up to 16 threads: `make(it)` makes mutant `it` in order (it may
/// draw from a random generator, so the mutants are those of a sequential loop), and
/// `check` tests each; the results come back in order, and a panic is re-raised.
fn par_mutants<M: Send + Sync, R: Send>(n: usize, mut make: impl FnMut(usize) -> M, check: impl Fn(usize, &M) -> R + Sync) -> Vec<R> {
    const BATCH: usize = 4096;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
    let mut out = Vec::with_capacity(n);
    let mut it = 0;
    while it < n {
        let batch: Vec<(usize, M)> = (it..(it + BATCH).min(n)).map(|i| (i, make(i))).collect();
        it += batch.len();
        let per = batch.len().div_ceil(threads).max(1);
        let check = &check;
        let parts: Vec<Vec<R>> = std::thread::scope(|s| {
            let hs: Vec<_> = batch.chunks(per).map(|c| s.spawn(move || c.iter().map(|(i, m)| check(*i, m)).collect::<Vec<R>>())).collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        });
        for p in parts {
            out.extend(p);
        }
    }
    out
}

/// Hand-built `.eh_frame` covering every augmentation, encoding and
/// instruction, with an `.eh_frame_hdr`.
fn handbuilt_eh() -> Input {
    let addr = 0x40_0000u64;
    let mut sec = Vec::new();
    let mut cies = Vec::new();
    // CIE 1: zR pcrel sdata4.
    cies.push(sec.len());
    sec.extend(cie(SectionKind::EhFrame, &CieSpec::new()));
    // CIE 2: zPLRS with an indirect personality, udata8 FDE addresses,
    // version 3, remember/restore in the initial instructions.
    let mut c = CieSpec::new();
    c.version = 3;
    c.augmentation = "zPLRS".into();
    let mut aug = vec![
        DW_EH_PE_INDIRECT | DW_EH_PE_PCREL | DW_EH_PE_SDATA4,
        0x10,
        0,
        0,
        0,
    ];
    aug.push(DW_EH_PE_PCREL | DW_EH_PE_SDATA4);
    aug.push(DW_EH_PE_UDATA8);
    c.aug_data = aug;
    c.instructions.extend([
        DW_CFA_REMEMBER_STATE,
        DW_CFA_RESTORE_STATE,
        DW_CFA_SAME_VALUE,
        3,
    ]);
    cies.push(sec.len());
    sec.extend(cie(SectionKind::EhFrame, &c));
    // CIE 3: version 4, aligned FDE addresses, 64-bit length.
    let mut c = CieSpec::new();
    c.version = 4;
    c.dwarf64 = true;
    c.augmentation = "zRBG".into();
    c.aug_data = vec![DW_EH_PE_UDATA8];
    cies.push(sec.len());
    sec.extend(cie(SectionKind::EhFrame, &c));

    let mut every = Vec::new();
    every.extend([DW_CFA_ADVANCE_LOC | 1, DW_CFA_OFFSET_EXTENDED, 3, 2]);
    every.extend([
        DW_CFA_OFFSET_EXTENDED_SF,
        12,
        0x7e,
        DW_CFA_VAL_OFFSET,
        13,
        1,
    ]);
    every.extend([
        DW_CFA_VAL_OFFSET_SF,
        14,
        0x7f,
        DW_CFA_UNDEFINED,
        15,
        DW_CFA_SAME_VALUE,
        1,
    ]);
    every.extend([DW_CFA_REGISTER, 2, 100, DW_CFA_EXPRESSION, 4, 2, 0x77, 0x08]);
    every.extend([
        DW_CFA_VAL_EXPRESSION,
        5,
        1,
        0x30,
        DW_CFA_GNU_ARGS_SIZE,
        0x20,
    ]);
    every.extend([
        DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED,
        8,
        3,
        DW_CFA_DEF_CFA_SF,
        6,
        0x7e,
    ]);
    every.extend([
        DW_CFA_ADVANCE_LOC2,
        2,
        0,
        DW_CFA_DEF_CFA_OFFSET_SF,
        0x7d,
        DW_CFA_REMEMBER_STATE,
    ]);
    every.extend([
        DW_CFA_DEF_CFA_EXPRESSION,
        3,
        0x77,
        0x10,
        0x06,
        DW_CFA_RESTORE | 16,
    ]);
    every.extend([DW_CFA_RESTORE_EXTENDED, 3, DW_CFA_ADVANCE_LOC4, 4, 0, 0, 0]);
    every.extend([
        DW_CFA_RESTORE_STATE,
        DW_CFA_ADVANCE_LOC1,
        9,
        DW_CFA_DEF_CFA,
        7,
        8,
    ]);
    every.extend([
        DW_CFA_DEF_CFA_REGISTER,
        6,
        DW_CFA_DEF_CFA_OFFSET,
        16,
        DW_CFA_NOP,
    ]);

    let mut table = Vec::new();
    for i in 0..12u64 {
        let start = 0x1000 + 0x100 * i;
        let at = sec.len();
        let which = (i % 3) as usize;
        let mut insns = every.clone();
        let (dwarf64, z_aug, addrs) = match which {
            0 => {
                let id = at + 4;
                let field = id + 4;
                let mut a = ((start as i64 - (addr as i64 + field as i64)) as i32)
                    .to_le_bytes()
                    .to_vec();
                a.extend(0x80u32.to_le_bytes());
                (false, vec![], a)
            }
            1 => {
                let mut a = start.to_le_bytes().to_vec();
                a.extend(0x80u64.to_le_bytes());
                // set_loc with this CIE's (udata8) encoding.
                insns.push(DW_CFA_SET_LOC);
                insns.extend((start + 0x40).to_le_bytes());
                insns.extend([DW_CFA_UNDEFINED, 16]);
                (false, 0x1234u32.to_le_bytes().to_vec(), a)
            }
            _ => {
                let mut a = start.to_le_bytes().to_vec();
                a.extend(0x80u64.to_le_bytes());
                (true, vec![], a)
            }
        };
        sec.extend(fde(
            SectionKind::EhFrame,
            dwarf64,
            at,
            cies[which],
            &addrs,
            true,
            &z_aug,
            &insns,
        ));
        table.push((start, at));
    }
    sec.extend([0, 0, 0, 0]);
    let haddr = 0x30_0000u64;
    let mut h = vec![
        1,
        DW_EH_PE_PCREL | DW_EH_PE_SDATA4,
        DW_EH_PE_UDATA4,
        DW_EH_PE_DATAREL | DW_EH_PE_SDATA4,
    ];
    h.extend(((addr as i64 - (haddr as i64 + 4)) as i32).to_le_bytes());
    h.extend((table.len() as u32).to_le_bytes());
    for (loc, off) in &table {
        h.extend(((*loc as i64 - haddr as i64) as i32).to_le_bytes());
        h.extend(((addr + *off as u64) as i64 - haddr as i64).to_le_bytes()[..4].to_vec());
    }
    Input {
        name: "handbuilt-eh".into(),
        kind: SectionKind::EhFrame,
        data: sec,
        bases: bases(addr),
        hdr: Some((h, haddr)),
    }
}

/// Hand-built `.debug_frame` with CIEs of versions 1, 3 and 4 (address size
/// 4 with a segment selector) and both formats.
fn handbuilt_debug() -> Input {
    let mut sec = Vec::new();
    for (version, dwarf64, asz) in [(1u8, false, 8u8), (3, true, 8), (4, false, 4), (4, true, 8)] {
        let mut c = CieSpec::new();
        c.version = version;
        c.dwarf64 = dwarf64;
        c.augmentation = String::new();
        c.address_size = asz;
        c.segment_size = if version == 4 { 1 } else { 0 };
        c.caf = 4;
        let cie_off = sec.len();
        sec.extend(cie(SectionKind::DebugFrame, &c));
        for k in 0..3u64 {
            let at = sec.len();
            let mut a = Vec::new();
            if version == 4 {
                a.push(7);
            }
            let start = 0x2000 + 0x1000 * version as u64 + 0x100 * k;
            if asz == 8 {
                a.extend(start.to_le_bytes());
                a.extend(0x80u64.to_le_bytes());
            } else {
                a.extend((start as u32).to_le_bytes());
                a.extend(0x80u32.to_le_bytes());
            }
            let insns = [
                DW_CFA_ADVANCE_LOC | 1,
                DW_CFA_DEF_CFA_OFFSET,
                16,
                DW_CFA_OFFSET | 6,
                2,
                DW_CFA_ADVANCE_LOC | 2,
                DW_CFA_REMEMBER_STATE,
                DW_CFA_DEF_CFA,
                7,
                8,
                DW_CFA_ADVANCE_LOC | 1,
                DW_CFA_RESTORE_STATE,
            ];
            sec.extend(fde(
                SectionKind::DebugFrame,
                dwarf64,
                at,
                cie_off,
                &a,
                false,
                &[],
                &insns,
            ));
        }
    }
    Input {
        name: "handbuilt-debug".into(),
        kind: SectionKind::DebugFrame,
        data: sec,
        bases: bases(0),
        hdr: None,
    }
}

#[test]
fn mutate_handbuilt() {
    for (inp, seed) in [
        (handbuilt_eh(), 0x1234_5678_9abc_def1u64),
        (handbuilt_debug(), 0x0bad_cafe_0000_0001),
    ] {
        // Sanity: the original is valid and fully walked.
        let sec = section(inp.kind, &inp.data, inp.bases);
        let s = walk(sec, inp.data.len() + 1);
        assert_eq!(s.fdes, 12, "{}", inp.name);
        assert!(s.rows >= 12 * 3, "{}: {s:?}", inp.name);
        if let Some((h, a)) = &inp.hdr {
            assert_eq!(walk_hdr(h, *a, sec), 12);
        }
        let n = 50_000;
        let (fdes, rows, hdr) = run_mutations(&inp, n, seed);
        eprintln!(
            "{}: {n} mutants, {fdes} FDEs parsed, {rows} rows, {hdr} header entries",
            inp.name
        );
        assert!(fdes > n * 4, "only {fdes} FDEs parsed");
    }
}

/// The frame sections of an executable built here.
fn compiled(cc: &str, flags: &[&str]) -> Option<Input> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-cfi-mutate");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("m.c");
    std::fs::write(
        &src,
        "#include <string.h>\n#include <alloca.h>\n\
         static int sq(int v) { return v * v; }\n\
         __attribute__((noinline)) int f(int a) { char *p = alloca(a + 1); memset(p, a, a + 1);\n\
           int s = 0; for (int i = 0; i < a; i++) s += sq(i) ^ p[i]; if (s > 7) return s; return f(s + 1); }\n\
         int main(int c, char **v) { (void)v; return f(c) + sq(c); }\n",
    )
    .unwrap();
    let exe = dir.join(format!("m-{cc}{}", flags.join("")));
    let ok = Command::new(cc)
        .args(flags)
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
    let get = |n: &[u8]| -> Option<(Vec<u8>, u64)> {
        let i = elf.section_index_by_name(n).unwrap()?;
        let sh = elf.section(i).unwrap();
        Some((elf.section_data(&sh).unwrap().to_vec(), sh.sh_addr))
    };
    let debug = flags.contains(&"-fno-asynchronous-unwind-tables");
    let (kind, (data, addr), hdr) = if debug {
        (SectionKind::DebugFrame, get(b".debug_frame")?, None)
    } else {
        (
            SectionKind::EhFrame,
            get(b".eh_frame")?,
            get(b".eh_frame_hdr"),
        )
    };
    Some(Input {
        name: format!("{cc}{}", flags.join("")),
        kind,
        data,
        bases: Bases {
            section: addr,
            text: None,
            data: None,
            address_size: 8,
        },
        hdr,
    })
}

#[test]
fn mutate_compiled() {
    let builds: [(&str, &[&str], u64); 4] = [
        ("gcc", &["-O2"], 0xfeed_face_dead_beef),
        ("clang", &["-O0"], 0x0dd_ba11_cafe_f00d),
        (
            "gcc",
            &[
                "-O2",
                "-fno-asynchronous-unwind-tables",
                "-fno-unwind-tables",
                "-g",
            ],
            0x5eed_0000_0000_0001,
        ),
        (
            "clang",
            &[
                "-O2",
                "-fno-asynchronous-unwind-tables",
                "-fno-unwind-tables",
                "-g",
                "-gdwarf64",
            ],
            0x5eed_0000_0000_0002,
        ),
    ];
    for (cc, flags, seed) in builds {
        let Some(inp) = compiled(cc, flags) else {
            eprintln!("{cc} missing or failed; skipping");
            continue;
        };
        let sec = section(inp.kind, &inp.data, inp.bases);
        let s = walk(sec, inp.data.len() + 1);
        assert!(s.fdes > 0 && s.rows > 0, "{}", inp.name);
        let n = 15_000;
        let (fdes, rows, hdr) = run_mutations(&inp, n, seed);
        eprintln!(
            "{}: {n} mutants, {fdes} FDEs parsed, {rows} rows, {hdr} header entries",
            inp.name
        );
        // The mutants must not be trivially rejected: on average at least
        // half an FDE each still parses (the small .debug_frame sections
        // share one CIE, so one hit there loses every FDE).
        assert!(
            fdes > n / 2,
            "only {fdes} FDEs parsed ({} unmutated)",
            s.fdes
        );
    }
}
