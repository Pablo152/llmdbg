//! The processor of this machine as an oracle, for the cases where the two
//! disassemblers agree with each other and disagree with the decoder: a
//! REX byte followed by another prefix, and `66` on near branches. A small
//! C program (`tests/hw/probe.c`) runs byte sequences and reports rax. The
//! sequences are built so that each length interpretation leaves a
//! different value in rax.

mod common;

use std::path::Path;
use std::process::Command;

use ldb_x86::{decode, flow, Flow};

fn probe(seqs: &[&str]) -> Option<Vec<String>> {
    let dir = common::scratch_dir("hardware");
    let exe = dir.join("probe");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hw/probe.c");
    let ok = Command::new("gcc").arg("-O1").arg("-o").arg(&exe).arg(&src).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return None;
    }
    let out = Command::new(&exe).args(seqs).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn vendor() -> String {
    let c = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    c.lines().find(|l| l.starts_with("vendor_id")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()).unwrap_or_default()
}

#[test]
fn stray_rex_is_ignored() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    // xor eax,eax; <insn>; [nop nop nop nop]; ret. If the REX byte were
    // applied, `05` would take an imm32 and swallow the nops.
    let cases = [
        // 66 48 2e 05 iw: REX ignored -> add ax, 0x2211.
        ("31c066482e05112290909090c3", "0x2211", 6),
        // 48 2e 05 id: REX ignored -> add eax (zero-extends), no sign extension.
        ("31c0482e0511223384c3", "0x84332211", 7),
        // 66 40 2e 05: a REX byte with W=0, then a prefix: 66 applies.
        ("31c066402e05112290909090c3", "0x2211", 6),
        // 66 48 05: REX last, W wins over 66.
        ("31c066480511223344c3", "0x44332211", 7),
    ];
    let seqs: Vec<&str> = cases.iter().map(|c| c.0).collect();
    let Some(out) = probe(&seqs) else {
        eprintln!("gcc missing; skipping");
        return;
    };
    for ((seq, want, len), got) in cases.iter().zip(&out) {
        assert_eq!(got, want, "processor result for {seq}");
        let b = hex(seq);
        assert_eq!(decode(&b, 2).map(|x| x.len), Ok(*len), "decoder on {seq}");
    }
}

#[test]
fn opsize_prefix_on_near_jmp() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    // 66 e9 00 00 00 00 c3: Intel ignores 66 and jumps by rel32 = 0 to the
    // `ret`; AMD reads rel16 = 0 and truncates the target to 16 bits, an
    // unmapped address, so the child dies with SIGSEGV.
    let Some(out) = probe(&["31c066e900000000c3"]) else {
        eprintln!("gcc missing; skipping");
        return;
    };
    let v = vendor();
    eprintln!("{v}: {}", out[0]);
    let b = hex("66e900000000c3");
    let x = decode(&b, 0).unwrap();
    assert_eq!(x.len, 4);
    assert_eq!(flow(x, 0x7f12_3456_0000), Flow::Jump(4));
    if v == "AuthenticAMD" {
        assert_eq!(out[0], "signal 11", "AMD: 16-bit target");
    } else if v == "GenuineIntel" {
        // The decoder follows AMD here; see the crate documentation.
        assert_eq!(out[0], "0");
    }
}
