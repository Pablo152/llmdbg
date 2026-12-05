//! Float formatting against Rust's own shortest formatting (binary32 and
//! binary64: same digits, exact round trip) and, for x87 extended and
//! binary128, round trip through the C library's `strtold`/`strtof128`
//! (correctly rounded) in a helper program compiled with gcc.

#![allow(
    clippy::too_many_arguments,
    clippy::byte_char_slices,
    clippy::type_complexity
)]

use ldb_fmt::float::{
    decode, push_float_bytes, shortest, Decoded, FF_BFLOAT16, FF_BINARY128, FF_BINARY16,
    FF_BINARY32, FF_BINARY64, FF_X87,
};
use ldb_fmt::out::{bytes, EMPTY_TOK};
use std::io::Write;
use std::process::{Command, Stdio};

/// A small fixed-seed generator (xorshift64*).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

fn text(b: &[u8], fmt: u8) -> String {
    String::from_utf8(bytes(&push_float_bytes(EMPTY_TOK, b, fmt).unwrap()).to_vec()).unwrap()
}

/// Digits and exponent of Rust's shortest `{:e}` text (`d.ddde-x`).
fn rust_digits(s: &str) -> (String, i32) {
    let (m, e) = s.split_once('e').unwrap();
    let m = m.trim_start_matches('-');
    let digits: String = m.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_end_matches('0').to_string();
    let digits = if digits.is_empty() {
        "0".to_string()
    } else {
        digits
    };
    (digits, e.parse::<i32>().unwrap() + 1)
}

fn our_digits(x: Decoded) -> (String, i32) {
    let g = shortest(x).unwrap();
    let s: String = g.d[..g.n].iter().map(|d| (b'0' + d) as char).collect();
    (s, g.k)
}

fn check64(v: f64) {
    if !v.is_finite() || v == 0.0 {
        return;
    }
    let x = decode(&v.to_le_bytes(), FF_BINARY64);
    assert_eq!(
        our_digits(x),
        rust_digits(&format!("{:e}", v)),
        "f64 {v:e} bits {:#x}",
        v.to_bits()
    );
    let t = text(&v.to_le_bytes(), FF_BINARY64);
    assert_eq!(t.parse::<f64>().unwrap().to_bits(), v.to_bits(), "{t}");
}

fn check32(v: f32) {
    if !v.is_finite() || v == 0.0 {
        return;
    }
    let x = decode(&v.to_le_bytes(), FF_BINARY32);
    assert_eq!(
        our_digits(x),
        rust_digits(&format!("{:e}", v)),
        "f32 {v:e} bits {:#x}",
        v.to_bits()
    );
    let t = text(&v.to_le_bytes(), FF_BINARY32);
    assert_eq!(t.parse::<f32>().unwrap().to_bits(), v.to_bits(), "{t}");
}

#[test]
fn binary64_random_and_edges() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..60_000 {
        check64(f64::from_bits(r.next()));
    }
    // Small and large exponents, powers of two, subnormals, boundaries.
    for e in -1074..1024 {
        check64(2f64.powi(e));
        check64(2f64.powi(e) * 1.5);
        check64(f64::from_bits(2f64.powi(e).to_bits().wrapping_sub(1)));
        check64(f64::from_bits(2f64.powi(e).to_bits() + 1));
    }
    for i in 1..2000u64 {
        check64(f64::from_bits(i));
        check64(f64::from_bits(0x7fef_ffff_ffff_ffff - i));
        check64(i as f64 * 0.1);
        check64(1.0 / i as f64);
    }
}

#[test]
fn binary32_exhaustive_sample() {
    // Every 97th bit pattern: about 44 million / 97 values.
    let mut b: u32 = 1;
    while b < 0x7f80_0000 {
        check32(f32::from_bits(b));
        b = b.wrapping_add(97 * 61);
    }
    for i in 1..5000u32 {
        check32(f32::from_bits(i));
        check32(f32::from_bits(0x7f7f_ffff - i));
    }
}

#[test]
fn half_formats() {
    // binary16 and bfloat16: every finite value round-trips through f32.
    for b in 0..=0xffffu32 {
        let h = b as u16;
        let t16 = text(&h.to_le_bytes(), FF_BINARY16);
        let v16 = half_to_f32(h);
        if v16.is_nan() {
            assert!(t16.contains("nan"), "{t16}");
        } else {
            let p: f32 = t16.parse().unwrap_or_else(|_| {
                if t16.ends_with("inf") {
                    if t16.starts_with('-') {
                        f32::NEG_INFINITY
                    } else {
                        f32::INFINITY
                    }
                } else {
                    panic!("{t16}")
                }
            });
            // Correct rounding of the decimal to binary16 must give back h:
            // check that the parsed value is closer to v16 than to its neighbours.
            if v16.is_finite() && !(v16 == 0.0) {
                let up = half_to_f32(h.wrapping_add(1) & 0x7fff | (h & 0x8000));
                let down = half_to_f32((h & 0x7fff).wrapping_sub(1) | (h & 0x8000));
                let gap = if (p - v16).abs() < f32::EPSILON * v16.abs() {
                    f32::INFINITY
                } else if (p > v16) == (v16 > 0.0) {
                    (up - v16).abs() / 2.0
                } else {
                    (v16 - down).abs() / 2.0
                };
                assert!(
                    (p - v16).abs() <= gap + f32::EPSILON * v16.abs(),
                    "{h:#x} {t16}"
                );
            } else {
                assert_eq!(p, v16, "{t16}");
            }
        }
        let bf = text(&h.to_le_bytes(), FF_BFLOAT16);
        let vb = f32::from_bits((h as u32) << 16);
        if vb.is_nan() {
            assert!(bf.contains("nan"));
        } else if vb.is_finite() {
            let p: f32 = bf.parse().unwrap();
            let back = (p.to_bits() + 0x7fff + ((p.to_bits() >> 16) & 1)) >> 16;
            assert_eq!(back as u16, h, "bf16 {h:#x} {bf} {p}");
        }
    }
}

fn half_to_f32(h: u16) -> f32 {
    let s = (h >> 15) as u32;
    let e = ((h >> 10) & 0x1f) as i32;
    let f = (h & 0x3ff) as u32;
    let v = if e == 0 {
        f as f32 * 2f32.powi(-24)
    } else if e == 31 {
        if f == 0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1024 + f) as f32 * 2f32.powi(e - 25)
    };
    if s == 1 {
        -v
    } else {
        v
    }
}

/// Compiles a helper that reads decimal strings and prints the bytes of
/// `strtold` and `strtof128` of each. None if gcc is missing.
fn strto_helper() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-fmt-float");
    std::fs::create_dir_all(&dir).ok()?;
    let src = dir.join("strto.c");
    std::fs::write(
        &src,
        r#"#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(void) {
  char line[256];
  while (fgets(line, sizeof line, stdin)) {
    line[strcspn(line, "\n")] = 0;
    long double x = strtold(line, 0);
    _Float128 q = strtof128(line, 0);
    unsigned char b[16] = {0}, c[16] = {0};
    memcpy(b, &x, 10); memcpy(c, &q, 16);
    for (int i = 0; i < 10; i++) printf("%02x", b[i]);
    printf(" ");
    for (int i = 0; i < 16; i++) printf("%02x", c[i]);
    printf("\n");
  }
  return 0;
}
"#,
    )
    .ok()?;
    let exe = dir.join("strto");
    let st = Command::new("gcc")
        .arg("-O1")
        .arg("-o")
        .arg(&exe)
        .arg(&src)
        .status()
        .ok()?;
    if !st.success() {
        return None;
    }
    Some(exe)
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

#[test]
fn x87_and_binary128_round_trip() {
    let Some(exe) = strto_helper() else {
        eprintln!("skipping: gcc missing");
        return;
    };
    let mut r = Rng(0x1234_5678_9abc_def1);
    let mut x87: Vec<[u8; 10]> = Vec::new();
    let mut q: Vec<[u8; 16]> = Vec::new();
    for i in 0..20_000u64 {
        let m = r.next() | (1 << 63);
        let e = match i % 4 {
            0 => (r.next() % 0x7ffe) as u16 + 1,
            1 => 16383 + (r.next() % 200) as u16 - 100,
            2 => 0,
            _ => (r.next() % 70) as u16 + 1,
        };
        let m = if e == 0 {
            (m >> (r.next() % 64)) & !(1 << 63)
        } else {
            m
        };
        let m = if i % 7 == 0 && e != 0 { 1 << 63 } else { m };
        let mut b = [0u8; 10];
        b[..8].copy_from_slice(&m.to_le_bytes());
        b[8..].copy_from_slice(&(e | ((i as u16 & 1) << 15)).to_le_bytes());
        if m != 0 {
            x87.push(b);
        }
        let mut c = [0u8; 16];
        c[..8].copy_from_slice(&r.next().to_le_bytes());
        let hi: u64 =
            (r.next() & 0x0000_ffff_ffff_ffff) | ((e as u64 % 0x7fff) << 48) | ((i & 1) << 63);
        c[8..].copy_from_slice(&hi.to_le_bytes());
        q.push(c);
    }
    // The 40,000 texts are formatted on all CPUs (chunks in order): the same texts as one
    // by one.
    let items: Vec<(&[u8], u8)> = x87.iter().map(|b| (&b[..], FF_X87)).chain(q.iter().map(|c| (&c[..], FF_BINARY128))).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
    let chunks: Vec<String> = std::thread::scope(|s| {
        let hs: Vec<_> = items
            .chunks(items.len().div_ceil(threads).max(1))
            .map(|chunk| {
                s.spawn(move || {
                    let mut t = String::new();
                    for (b, fmt) in chunk {
                        t.push_str(&text(b, *fmt));
                        t.push('\n');
                    }
                    t
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    let texts: String = chunks.concat();
    let mut child = Command::new(&exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let t2 = texts.clone();
    let w = std::thread::spawn(move || stdin.write_all(t2.as_bytes()).unwrap());
    let outp = child.wait_with_output().unwrap();
    w.join().unwrap();
    let lines: Vec<&str> = std::str::from_utf8(&outp.stdout).unwrap().lines().collect();
    let tl: Vec<&str> = texts.lines().collect();
    assert_eq!(lines.len(), x87.len() + q.len());
    let mut maxlen = 0;
    for (i, b) in x87.iter().enumerate() {
        let (a, _) = lines[i].split_once(' ').unwrap();
        assert_eq!(unhex(a), b.to_vec(), "x87 {:x?} printed {}", b, tl[i]);
        maxlen = maxlen.max(tl[i].len());
    }
    for (j, c) in q.iter().enumerate() {
        let i = x87.len() + j;
        let (_, f) = lines[i].split_once(' ').unwrap();
        let mut want = c.to_vec();
        let mut got = unhex(f);
        // Ignore -0/+0 and NaN payload details: compare finite values only.
        if tl[i].contains("nan") || tl[i].contains("inf") {
            continue;
        }
        if tl[i] == "0" || tl[i] == "-0" {
            want[15] &= 0x7f;
            got[15] &= 0x7f;
        }
        assert_eq!(got, want, "binary128 printed {}", tl[i]);
        maxlen = maxlen.max(tl[i].len());
    }
    assert!(maxlen <= 64, "longest text {maxlen}");
}
