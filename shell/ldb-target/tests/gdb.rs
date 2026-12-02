//! gdb as a test oracle (PRD decision D3): the same inferior under gdb and under
//! ldb-target must show the same registers at a breakpoint and the same fault address and
//! pc at a SIGSEGV. Skipped when gdb is missing.

mod common;

use common::*;
use ldb_target::{LaunchOptions, StopEvent, Target};
use std::path::Path;
use std::process::Command;

/// Runs gdb in batch mode on `exe args` with an almost empty environment; returns stdout.
fn gdb(exe: &Path, args: &[&str], cmds: &[String]) -> String {
    let mut c = Command::new("gdb");
    c.env_clear().env("PATH", "/usr/bin:/bin").env("LDB_ORACLE", "1");
    c.args(["-nx", "-batch", "-ex", "set startup-with-shell off", "-ex", "set disable-randomization on"]);
    for cmd in cmds {
        c.arg("-ex").arg(cmd);
    }
    c.arg("--args").arg(exe).args(args);
    let out = c.output().expect("run gdb");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `name  0x...` lines of `info registers`.
fn gdb_reg(out: &str, name: &str) -> u64 {
    for l in out.lines() {
        let mut it = l.split_whitespace();
        if it.next() == Some(name) {
            if let Some(v) = it.next().and_then(|v| v.strip_prefix("0x")) {
                return u64::from_str_radix(v, 16).unwrap();
            }
        }
    }
    panic!("register {name} not in gdb output:\n{out}");
}

/// `$N = ... 0x...` value printed by `p`, by its history number.
fn gdb_value(out: &str, n: u32) -> u64 {
    let prefix = format!("${n} = ");
    let l = out.lines().find(|l| l.starts_with(&prefix)).unwrap_or_else(|| panic!("no ${n} in:\n{out}"));
    let hex = l.split_whitespace().find_map(|w| w.strip_prefix("0x")).unwrap();
    u64::from_str_radix(hex.trim_end_matches(|c: char| !c.is_ascii_hexdigit()), 16).unwrap()
}

/// The environment gdb gave the inferior (`show environment`), in order.
fn gdb_env(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            (!k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                .then(|| (k.to_string(), v.to_string()))
        })
        .collect()
}

fn launch_like_gdb(exe: &Path, args: &[&str], env: &[(String, String)]) -> Target {
    let mut o = LaunchOptions::new(exe);
    o.args = args.iter().map(|a| a.into()).collect();
    o.env = Some(env.iter().map(|(k, v)| (k.into(), v.into())).collect());
    o.stdout = ldb_target::Stdio::Null;
    Target::launch(o).unwrap()
}

#[test]
fn registers_at_breakpoint_match_gdb() {
    let exe = need_inferior!().to_path_buf();
    if !have_gdb() {
        eprintln!("gdb not found: skipping");
        return;
    }
    with_timeout(300, move || {
        let f = sym(&exe, "add_args");
        let regs = ["rip", "rdi", "rsi", "rdx", "rcx", "r8", "r9", "rsp", "rbp", "fs_base", "cs", "ss"];
        let out = gdb(
            &exe,
            &["args"],
            &[
                format!("break *{f:#x}"),
                "run".into(),
                format!("info registers {}", regs.join(" ")),
                format!("x/8xb {f:#x}"),
                "show environment".into(),
            ],
        );
        let env = gdb_env(&out);
        assert!(env.iter().any(|(k, _)| k == "LDB_ORACLE"), "environment not found in:\n{out}");
        let mut t = launch_like_gdb(&exe, &["args"], &env);
        t.insert_breakpoint(f).unwrap();
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        let r = t.regs(tid).unwrap();
        let ours = [r.rip, r.rdi, r.rsi, r.rdx, r.rcx, r.r8, r.r9, r.rsp, r.rbp, r.fs_base, r.cs, r.ss];
        for (name, v) in regs.iter().zip(ours) {
            assert_eq!(v, gdb_reg(&out, name), "{name}: ours {v:#x}\n{out}");
        }
        // gdb hides its breakpoint bytes like we do: same code bytes.
        let line = out.lines().find(|l| l.contains("<add_args>:")).expect("x/8xb output");
        let gdb_bytes: Vec<u8> = line
            .split_whitespace()
            .filter_map(|w| w.strip_prefix("0x"))
            .skip(1) // the address
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect();
        assert_eq!(gdb_bytes.len(), 8, "{line}");
        assert_eq!(t.read_memory(f, 8).unwrap().data, gdb_bytes);
    });
}

#[test]
fn fault_address_and_pc_match_gdb() {
    let exe = need_inferior!().to_path_buf();
    if !have_gdb() {
        eprintln!("gdb not found: skipping");
        return;
    }
    with_timeout(300, move || {
        let out = gdb(
            &exe,
            &["segv"],
            &["run".into(), "p $_siginfo._sifields._sigfault.si_addr".into(), "p/x $pc".into(), "p/x $rsp".into(), "show environment".into()],
        );
        assert!(out.contains("SIGSEGV"), "{out}");
        let (addr, pc, sp) = (gdb_value(&out, 1), gdb_value(&out, 2), gdb_value(&out, 3));
        let env = gdb_env(&out);
        let mut t = launch_like_gdb(&exe, &["segv"], &env);
        let StopEvent::Signal { tid, info } = resume(&mut t) else { panic!() };
        assert_eq!(info.fault_addr, Some(addr));
        let r = t.regs(tid).unwrap();
        assert_eq!(r.rip, pc);
        assert_eq!(r.rsp, sp);
    });
}

#[test]
fn xmm_and_watchpoint_match_gdb() {
    let exe = need_inferior!().to_path_buf();
    if !have_gdb() {
        eprintln!("gdb not found: skipping");
        return;
    }
    with_timeout(300, move || {
        let f = sym(&exe, "fp_fn");
        let out = gdb(
            &exe,
            &["args"],
            &[format!("break *{f:#x}"), "run".into(), "p/x $xmm0.v2_int64[0]".into(), "p/x $mxcsr".into(), "show environment".into()],
        );
        let env = gdb_env(&out);
        let mut t = launch_like_gdb(&exe, &["args"], &env);
        t.insert_breakpoint(f).unwrap();
        // add_args has no breakpoint here: the first stop is fp_fn.
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        let fp = t.fpregs(tid).unwrap();
        assert_eq!(u64::from_le_bytes(fp.xmm(0)[..8].try_into().unwrap()), gdb_value(&out, 1));
        assert_eq!(fp.mxcsr as u64, gdb_value(&out, 2));

        // A watchpoint: gdb's report of the pc after the write equals ours.
        let w = sym(&exe, "watched");
        let out = gdb(
            &exe,
            &["watch"],
            &[format!("watch *(long *){w:#x}"), "run".into(), "p/x $pc".into(), "show environment".into()],
        );
        let env = gdb_env(&out);
        let mut t = launch_like_gdb(&exe, &["watch"], &env);
        t.insert_watchpoint(w, 8, ldb_target::WatchKind::Write).unwrap();
        let StopEvent::Watchpoint { pc, .. } = resume(&mut t) else { panic!() };
        assert_eq!(pc, gdb_value(&out, 1), "{out}");
    });
}
