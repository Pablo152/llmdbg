//! Linear-sweep and control-flow oracle: for every instruction GNU
//! `objdump -d` and `llvm-objdump -d` print for the executable sections of
//! real binaries, decode at the same address and compare the length,
//! validity, control-flow kind, direct branch target and RIP-relative
//! address. Differences are grouped into classes; known differences are
//! named in `common::explain` and the test fails on any other.
//!
//! `sweep_small` runs by default on a few system binaries and on code
//! compiled here for `-march=x86-64-v4`. `sweep_full` is ignored by default
//! and covers the large corpus:
//!
//! `cargo test --release -p ldb-x86 --test sweep -- --ignored --nocapture`
//!
//! `LDB_X86_SWEEP=/a:/b` replaces the file list of `sweep_full`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use common::*;

fn existing(paths: &[&str]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect()
}

/// C compiled here with AVX-512 enabled, so the corpus has EVEX code even
/// where no system library has it. `None` if gcc is missing.
fn avx512_build() -> Option<Vec<PathBuf>> {
    let dir = scratch_dir("sweep-build");
    let src = dir.join("v4.c");
    std::fs::write(
        &src,
        r#"
#include <stddef.h>
#include <string.h>
#include <math.h>
void saxpy(float *y, const float *x, float a, size_t n) { for (size_t i = 0; i < n; i++) y[i] += a * x[i]; }
double dot(const double *a, const double *b, size_t n) { double s = 0; for (size_t i = 0; i < n; i++) s += a[i] * b[i]; return s; }
void gather(int *out, const int *tab, const int *idx, size_t n) { for (size_t i = 0; i < n; i++) out[i] = tab[idx[i]]; }
void scatter(int *tab, const int *idx, const int *v, size_t n) { for (size_t i = 0; i < n; i++) tab[idx[i]] = v[i]; }
unsigned popc(const unsigned long *a, size_t n) { unsigned c = 0; for (size_t i = 0; i < n; i++) c += __builtin_popcountl(a[i]); return c; }
void conv(short *o, const unsigned char *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (short)a[i] * 3 - 7; }
void mask(float *o, const float *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = a[i] > 0 ? sqrtf(a[i]) : -a[i]; }
long sw(int k, long a) { switch (k) { case 0: return a+1; case 1: return a*3; case 2: return a-9; case 3: return a<<2; case 4: return a^7; case 5: return a/3; default: return 0; } }
int main(int c, char **v) { float y[64], x[64]; memset(x, c, sizeof x); saxpy(y, x, 2.0f, 64); return (int)y[3] + (int)sw(c, (long)v); }
"#,
    )
    .unwrap();
    let mut outs = Vec::new();
    let variants: &[(&str, &[&str])] = &[
        ("gcc", &["-O3", "-march=x86-64-v4"]),
        ("gcc", &["-O3", "-march=sapphirerapids"]),
        ("gcc", &["-O2", "-march=znver5", "-fcf-protection=full"]),
        ("clang", &["-O3", "-march=x86-64-v4"]),
        ("clang", &["-O3", "-march=sapphirerapids", "-mprefer-vector-width=512"]),
        ("gcc", &["-O2", "-mapxf", "-march=x86-64-v3"]),
        ("clang", &["-O2", "-mapxf", "-march=x86-64-v4"]),
        ("gcc", &["-O0"]),
    ];
    for (i, (cc, flags)) in variants.iter().enumerate() {
        let out = dir.join(format!("v4-{i}"));
        let ok = Command::new(cc)
            .args(*flags)
            .arg("-o")
            .arg(&out)
            .arg(&src)
            .arg("-lm")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            outs.push(out);
        } else {
            eprintln!("note: {cc} {flags:?} failed; skipped");
        }
    }
    if outs.is_empty() {
        None
    } else {
        Some(outs)
    }
}

/// Hand-written assembly with exotic encodings, assembled with `llvm-mc`
/// (and `as` where it accepts the file).
fn exotic_objects() -> Vec<PathBuf> {
    let dir = scratch_dir("sweep-asm");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/asm");
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&src) else {
        return out;
    };
    let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    files.sort();
    for f in files {
        if f.extension().map(|e| e != "s").unwrap_or(true) {
            continue;
        }
        let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
        let o = dir.join(format!("{stem}.llvm.o"));
        let st = Command::new("llvm-mc")
            .args(["-triple=x86_64", "-filetype=obj", "-o"])
            .arg(&o)
            .arg(&f)
            .status();
        if st.map(|s| s.success()).unwrap_or(false) {
            out.push(o);
        } else {
            panic!("llvm-mc failed on {}", f.display());
        }
        let o = dir.join(format!("{stem}.gas.o"));
        let st = Command::new("as").args(["--64", "-o"]).arg(&o).arg(&f).output();
        if st.map(|s| s.status.success()).unwrap_or(false) {
            out.push(o);
        }
    }
    out
}

fn run(files: &[PathBuf], threads: usize) -> (Stats, Stats) {
    let work: Mutex<Vec<(Oracle, PathBuf)>> = Mutex::new(
        files
            .iter()
            .flat_map(|f| [(Oracle::Gnu, f.clone()), (Oracle::Llvm, f.clone())])
            .collect(),
    );
    let res: Mutex<(Stats, Stats)> = Mutex::new((Stats::default(), Stats::default()));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let Some((o, f)) = work.lock().unwrap().pop() else { break };
                let t = std::time::Instant::now();
                let st = sweep_file(o, &f);
                eprintln!(
                    "{:>13} {:>10} insns {:>6.1}s  {}",
                    o.name(),
                    st.insns,
                    t.elapsed().as_secs_f64(),
                    f.display()
                );
                let mut r = res.lock().unwrap();
                match o {
                    Oracle::Gnu => r.0.merge(st),
                    Oracle::Llvm => r.1.merge(st),
                }
            });
        }
    });
    res.into_inner().unwrap()
}

fn report(name: &str, st: &Stats) -> u64 {
    eprintln!(
        "\n== {name}: {} instructions ({} prefix-only lines merged), {} same length, {} both invalid; {} classified ({} direct targets, {} RIP-relative addresses compared)",
        st.insns, st.merged, st.agree, st.both_invalid, st.flow_checked, st.targets_checked, st.rip_checked
    );
    st.len.print("length/validity differences");
    st.flow.print("classification differences");
    let bad = |c: &Classes| {
        c.map
            .iter()
            .filter(|(k, _)| k.starts_with("UNEXPLAINED"))
            .map(|(_, v)| v.0)
            .sum::<u64>()
    };
    bad(&st.len) + bad(&st.flow)
}

fn check(files: Vec<PathBuf>, threads: usize) {
    if !have("objdump") || !have("llvm-objdump") {
        eprintln!("objdump or llvm-objdump missing; skipping");
        return;
    }
    let (g, l) = run(&files, threads);
    let bad = report("GNU objdump", &g) + report("llvm-objdump", &l);
    assert!(g.insns > 0 && l.insns > 0);
    assert_eq!(bad, 0, "unexplained differences");
}

#[test]
fn sweep_small() {
    let mut files = existing(&["/usr/lib64/libc.so.6", "/usr/bin/bash", "/usr/lib64/libssl.so.3.5.9"]);
    if let Some(v) = avx512_build() {
        files.extend(v);
    }
    files.extend(exotic_objects());
    check(files, 8);
}

#[test]
#[ignore]
fn sweep_full() {
    let files: Vec<PathBuf> = match std::env::var("LDB_X86_SWEEP") {
        Ok(v) => v.split(':').map(PathBuf::from).collect(),
        Err(_) => {
            let mut f = existing(&[
                "/usr/lib64/libc.so.6",
                "/usr/lib64/libstdc++.so.6.0.36",
                "/usr/lib64/libcrypto.so.3.5.9",
                "/usr/lib64/libcrypto.so.4.0.3",
                "/usr/lib64/libssl.so.3.5.9",
                "/usr/bin/bash",
                "/usr/libexec/gcc/x86_64-redhat-linux/16/cc1",
                "/usr/libexec/gcc/x86_64-redhat-linux/16/cc1plus",
                "/usr/lib64/libLLVM.so.23.1",
                "/usr/lib64/libclang-cpp.so.23.1",
                "/usr/bin/qemu-system-x86_64",
                "/usr/lib64/libpython3.15.so.1.0",
                "/usr/lib64/libopenblaso-r0.3.34.so",
                "/usr/lib64/libavcodec.so.63.1.102",
                "/usr/lib64/libgallium-26.2.6.so",
                "/usr/lib64/libnode.so.127",
                "/usr/lib64/libz3.so.5.3.2.0",
            ]);
            // Rust-built binaries: the rustc driver and this crate's own
            // test executables.
            for d in [
                "/home/frieren/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib",
            ] {
                if let Ok(rd) = std::fs::read_dir(d) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().into_owned();
                        if n.starts_with("librustc_driver") {
                            f.push(e.path());
                        }
                    }
                }
            }
            if let Ok(exe) = std::env::current_exe() {
                f.push(exe);
            }
            if let Some(v) = avx512_build() {
                f.extend(v);
            }
            f.extend(exotic_objects());
            f
        }
    };
    check(files, 16);
}
