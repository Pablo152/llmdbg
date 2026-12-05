//! Linear-sweep text oracle: for every instruction GNU `objdump -d -M
//! intel` (and `llvm-objdump --x86-asm-syntax=intel`) prints for the
//! executable sections of real binaries, disassemble at the same address
//! and compare the text. Instructions whose length the oracle and
//! `ldb-x86` disagree on are counted apart (that is `ldb-x86`'s own
//! oracle test). Differences are grouped into classes.
//!
//! `cargo test --release -p ldb-disasm --test sweep -- --ignored --nocapture`
//!
//! `LDB_DISASM_SWEEP=/a:/b` replaces the file list of `sweep_full`;
//! `LDB_DISASM_ORACLE=gnu|llvm` restricts it to one oracle.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use common::*;
use ldb_x86::Encoding;

#[derive(Default)]
struct Stats {
    lines: u64,
    /// Oracle and ldb-x86 disagree on the length or validity.
    len_differs: u64,
    both_invalid: u64,
    /// LLVM: identical after `canon` (the text differs only in the
    /// conventions it normalises).
    canon_same: u64,
    /// Per instruction class: (compared, identical).
    by_class: BTreeMap<String, (u64, u64)>,
    diffs: Classes,
}

impl Stats {
    fn merge(&mut self, o: Stats) {
        self.lines += o.lines;
        self.len_differs += o.len_differs;
        self.both_invalid += o.both_invalid;
        self.canon_same += o.canon_same;
        for (k, (a, b)) in o.by_class {
            let e = self.by_class.entry(k).or_default();
            e.0 += a;
            e.1 += b;
        }
        self.diffs.merge(o.diffs);
    }
}

/// A coarse class for the report.
fn class_of(d: &ldb_disasm::Decoded) -> String {
    let x = d.insn;
    let enc = match x.encoding {
        Encoding::Legacy => "legacy",
        Encoding::Rex2 => "rex2",
        Encoding::Vex2 | Encoding::Vex3 => "vex",
        Encoding::Evex => "evex",
        Encoding::Xop => "xop",
    };
    if enc != "legacy" {
        return enc.to_string();
    }
    if x.map == 0 && x.opcode >= 0xD8 && x.opcode <= 0xDF {
        return "x87".to_string();
    }
    let f = ldb_x86::flow(x, d.addr);
    if !matches!(f, ldb_x86::Flow::Sequential) {
        return "control-flow".to_string();
    }
    let mut vec = false;
    let mut mmx = false;
    for o in d.ops.iter().take(d.nops as usize) {
        if o.kind == ldb_disasm::operand::OK_REG {
            vec |= o.cls == ldb_disasm::regs::RC_XMM;
            mmx |= o.cls == ldb_disasm::regs::RC_MM;
        }
        if o.kind == ldb_disasm::operand::OK_MEM && o.msize == ldb_disasm::operand::MS_XMM {
            vec = true;
        }
    }
    if mmx {
        return "mmx".to_string();
    }
    if vec {
        return "sse".to_string();
    }
    "general".to_string()
}

/// Known reasons for a difference with GNU objdump.
fn gnu_explained(
    code: &[u8],
    d: &ldb_disasm::Decoded,
    ours: &str,
    theirs: &str,
) -> Option<&'static str> {
    if stray_rex(code) {
        return Some("stray REX: GNU prints it as its own line, then decodes the rest without it");
    }
    let _ = (ours, theirs);
    unsupported(d)
}

/// Encodings the tables leave out on purpose (printed `(bad)`).
fn unsupported(d: &ldb_disasm::Decoded) -> Option<&'static str> {
    if !d.known && d.insn.encoding == Encoding::Evex && d.insn.map == 4 {
        return Some(
            "APX EVEX map 4 (NDD/NF forms of the integer instructions) is not in the tables",
        );
    }
    if !d.known
        && d.insn.encoding == Encoding::Evex
        && (d.insn.map == 2 || d.insn.map == 3)
        && d.insn.opcode >= 0xf0
    {
        return Some("APX EVEX-promoted BMI instructions (map 2/3, F0-F7) are not in the tables");
    }
    None
}

/// The conventions in which llvm-objdump differs from GNU objdump (and
/// so from us) beyond what `canon` normalises.
fn llvm_explained(a: &Canon, b: &Canon) -> Option<&'static str> {
    let (om, lm) = (a.mnemonic.as_str(), b.mnemonic.as_str());
    let string_op = ["movs", "stos", "lods", "scas", "cmps", "ins", "outs"];
    if string_op.contains(&om) && lm.len() == om.len() + 1 && lm.starts_with(om) {
        return Some("llvm puts the operand size in string mnemonics (movsb, stosq)");
    }
    if om == "xchg" && lm == "nop" {
        return Some("llvm prints 66 90 as nop, GNU and we as xchg ax,ax");
    }
    if (om.starts_with("pclmul") || om.starts_with("vpclmul")) && lm.ends_with("pclmulqdq") {
        return Some("llvm does not use the pclmulqdq predicate aliases");
    }
    let shifts = ["shl", "shr", "sar", "sal", "rol", "ror", "rcl", "rcr"];
    if shifts.contains(&om)
        && om == lm
        && a.operands.len() == 2
        && b.operands.len() == 1
        && a.operands[1] == "1"
    {
        return Some("llvm omits the 1 of the shift-by-one forms");
    }
    if om == "xchg"
        && lm == "xchg"
        && a.operands.len() == 2
        && a.operands[0] == b.operands[1]
        && a.operands[1] == b.operands[0]
    {
        return Some("llvm orders xchg operands differently");
    }
    match (om, lm) {
        ("fucomip", "fucompi") | ("fcomip", "fcompi") => {
            return Some("llvm spells fucomip/fcomip as fucompi/fcompi")
        }
        ("pushf", "pushfq") | ("popf", "popfq") => {
            return Some("llvm spells pushf/popf as pushfq/popfq")
        }
        ("fwait", "wait") => return Some("llvm spells fwait as wait"),
        ("udb", "<unknown>") => return Some("llvm does not decode udb (D6)"),

        _ => {}
    }
    if om == lm && a.operands.len() == b.operands.len() {
        let mut only_size = true;
        for (x, y) in a.operands.iter().zip(&b.operands) {
            if x != y {
                let strip = |s: &str| {
                    s.split_once('[')
                        .map(|p| p.1.to_string())
                        .unwrap_or_default()
                };
                if strip(x).is_empty() || strip(x) != strip(y) {
                    only_size = false;
                }
            }
        }
        if only_size {
            return match om {
                "movabs" | "mov" => {
                    Some("moffs operands: llvm prints a size keyword, GNU and we none")
                }
                "lddqu" => Some("lddqu: llvm prints xmmword, GNU and we no size"),
                "rstorssp" => Some("rstorssp m64: llvm prints dword"),
                _ => None,
            };
        }
    }
    None
}

/// The class of a difference with llvm-objdump that `canon` does not
/// absorb.
fn llvm_class(d: &ldb_disasm::Decoded, a: &Canon, b: &Canon) -> String {
    let x = d.insn;
    let enc = match x.encoding {
        Encoding::Legacy => "legacy",
        Encoding::Rex2 => "rex2",
        Encoding::Vex2 | Encoding::Vex3 => "vex",
        Encoding::Evex => "evex",
        Encoding::Xop => "xop",
    };
    if a.mnemonic != b.mnemonic {
        return format!("{enc}: mnemonic: ours {} | llvm {}", a.mnemonic, b.mnemonic);
    }
    if a.operands.len() != b.operands.len() {
        return format!(
            "{enc}: {}: operand count ours {} llvm {}",
            a.mnemonic,
            a.operands.len(),
            b.operands.len()
        );
    }
    if a.prefixes != b.prefixes {
        return format!(
            "{enc}: {}: prefixes ours {:?} llvm {:?}",
            a.mnemonic, a.prefixes, b.prefixes
        );
    }
    if a.decorations != b.decorations {
        return format!(
            "{enc}: {}: decorations ours {:?} llvm {:?}",
            a.mnemonic, a.decorations, b.decorations
        );
    }
    for i in 0..a.operands.len() {
        if a.operands[i] != b.operands[i] {
            let kind = |s: &str| {
                if s.contains('[') {
                    "mem"
                } else if s.parse::<i128>().is_ok() {
                    "number"
                } else {
                    "reg"
                }
            };
            return format!(
                "{enc}: {}: operand {} ({} vs {})",
                a.mnemonic,
                i,
                kind(&a.operands[i]),
                kind(&b.operands[i])
            );
        }
    }
    format!("{enc}: other")
}

fn compare(oracle: Oracle, line: &Line, code: &[u8], off: usize, st: &mut Stats) {
    st.lines += 1;
    let inv = oracle_invalid(&line.text);
    let dec = ldb_disasm::decode(code, off, line.addr);
    let d = match (&dec, inv) {
        (Err(_), true) => {
            st.both_invalid += 1;
            return;
        }
        (Ok(d), true) if !d.known => {
            st.both_invalid += 1;
            return;
        }
        (Ok(d), false) if d.insn.len == line.bytes.len() => *d,
        (Ok(d), true) if d.insn.len == line.bytes.len() => *d,
        _ => {
            st.len_differs += 1;
            return;
        }
    };
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let (n, _) = ldb_disasm::write_text(d, &mut buf);
    let ourt = String::from_utf8_lossy(&buf[..n]).into_owned();
    let theirs = match oracle {
        Oracle::Gnu => gnu_normalise(&line.text),
        Oracle::Llvm => line.text.trim_end().to_string(),
    };
    let class = class_of(&d);
    let e = st.by_class.entry(class.clone()).or_default();
    e.0 += 1;
    if ourt == theirs {
        e.1 += 1;
        return;
    }
    let (om, _) = mnemonic(&ourt);
    let (tm, _) = mnemonic(&theirs);
    let key = if oracle == Oracle::Llvm {
        let (a, b) = (canon(&ourt), canon(&theirs));
        if a == b {
            st.canon_same += 1;
            e.1 += 1;
            return;
        }
        let c = llvm_class(&d, &a, &b);
        match llvm_explained(&a, &b).or_else(|| unsupported(&d)) {
            Some(why) => format!("explained ({why}): {c}"),
            None => format!("UNEXPLAINED {c}"),
        }
    } else {
        let c = format!(
            "{class}: {} | ours {om} | {} {tm}",
            ident(&d.insn),
            oracle.name()
        );
        let code = &code[off..(off + d.insn.len).min(code.len())];
        match gnu_explained(code, &d, &ourt, &theirs) {
            Some(why) => format!("explained ({why}): {c}"),
            None => format!("UNEXPLAINED {c}"),
        }
    };
    let end = (off + 15).min(code.len());
    st.diffs.add(
        key,
        format!(
            "{:x}: {} | {} | ours: {}",
            line.addr,
            hex(&code[off..end.min(off + d.insn.len.max(1))]),
            theirs,
            ourt
        ),
    );
}

fn sweep_file(oracle: Oracle, path: &Path) -> Stats {
    let secs = exec_sections(path);
    let mut st = Stats::default();
    if secs.is_empty() {
        return st;
    }
    let mut child = oracle
        .command(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn disassembler");
    let out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    let mut cur: Option<usize> = None;
    let mut pending: Option<Line> = None;
    for l in out.lines() {
        let Ok(l) = l else { break };
        if l.starts_with("Disassembly of section ") {
            let name = l
                .trim_start_matches("Disassembly of section ")
                .trim_end_matches(':')
                .to_string();
            cur = secs.iter().position(|s| s.name == name);
            continue;
        }
        let Some(si) = cur else { continue };
        if !l.starts_with(' ') {
            continue;
        }
        let Some(mut line) = parse_line(&l) else {
            continue;
        };
        if let Some(p) = pending.take() {
            if p.addr + p.bytes.len() as u64 == line.addr {
                line = merge(p, line);
            }
        }
        if prefix_only(&line) {
            pending = Some(line);
            continue;
        }
        let s = &secs[si];
        if line.addr < s.addr || line.addr >= s.addr + s.data.len() as u64 {
            continue;
        }
        let off = (line.addr - s.addr) as usize;
        compare(oracle, &line, &s.data, off, &mut st);
    }
    let _ = child.wait();
    st
}

fn run(files: &[PathBuf], oracles: &[Oracle], threads: usize) -> Vec<(Oracle, Stats)> {
    let work: Mutex<Vec<(Oracle, PathBuf)>> = Mutex::new(
        files
            .iter()
            .flat_map(|f| oracles.iter().map(move |o| (*o, f.clone())))
            .collect(),
    );
    let res: Mutex<BTreeMap<Oracle, Stats>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let Some((o, f)) = work.lock().unwrap().pop() else {
                    break;
                };
                let t = std::time::Instant::now();
                let st = sweep_file(o, &f);
                eprintln!(
                    "{:>13} {:>10} lines {:>6.1}s  {}",
                    o.name(),
                    st.lines,
                    t.elapsed().as_secs_f64(),
                    f.display()
                );
                res.lock().unwrap().entry(o).or_default().merge(st);
            });
        }
    });
    res.into_inner().unwrap().into_iter().collect()
}

fn report(o: Oracle, st: &Stats) {
    let (mut n, mut same) = (0, 0);
    for (a, b) in st.by_class.values() {
        n += a;
        same += b;
    }
    eprintln!(
        "\n== {}: {} lines; {} compared, {} identical ({:.3}%; {} of them only after normalising conventions); {} length/validity differ (ldb-x86 vs oracle), {} both invalid",
        o.name(),
        st.lines,
        n,
        same,
        100.0 * same as f64 / n.max(1) as f64,
        st.canon_same,
        st.len_differs,
        st.both_invalid
    );
    for (k, (a, b)) in &st.by_class {
        eprintln!(
            "  {k:>14}: {a:>10} compared, {b:>10} identical ({:.3}%)",
            100.0 * *b as f64 / (*a).max(1) as f64
        );
    }
    let limit = std::env::var("LDB_DISASM_CLASSES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    st.diffs.print("difference classes", limit);
}

fn unexplained(st: &Stats) -> u64 {
    st.diffs
        .map
        .iter()
        .filter(|(k, _)| k.starts_with("UNEXPLAINED"))
        .map(|(_, v)| v.0)
        .sum()
}

fn existing(paths: &[&str]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect()
}

fn oracles() -> Vec<Oracle> {
    match std::env::var("LDB_DISASM_ORACLE").as_deref() {
        Ok("gnu") => vec![Oracle::Gnu],
        Ok("llvm") => vec![Oracle::Llvm],
        _ => vec![Oracle::Gnu, Oracle::Llvm],
    }
}

#[test]
#[ignore]
fn sweep_full() {
    if !have("objdump") || !have("llvm-objdump") {
        eprintln!("objdump or llvm-objdump missing; skipping");
        return;
    }
    let files: Vec<PathBuf> = match std::env::var("LDB_DISASM_SWEEP") {
        Ok(v) => v.split(':').map(PathBuf::from).collect(),
        Err(_) => existing(&["/usr/lib64/libc.so.6", "/usr/bin/bash"]),
    };
    let res = run(&files, &oracles(), 16);
    let mut bad = 0;
    for (o, st) in &res {
        report(*o, st);
        bad += unexplained(st);
    }
    assert_eq!(bad, 0, "unexplained differences");
}

/// The C file of `tests/c`, compiled with gcc and clang at several
/// `-march` levels (none if the compilers are missing).
fn vector_builds() -> Vec<PathBuf> {
    let dir = scratch_dir("sweep-build");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/vec.c");
    let mut jobs = Vec::new();
    for cc in ["gcc", "clang"] {
        for march in [
            "x86-64",
            "x86-64-v2",
            "x86-64-v3",
            "x86-64-v4",
            "sapphirerapids",
            "znver4",
        ] {
            for opt in ["-O2", "-O3"] {
                jobs.push((cc, march, opt));
            }
        }
    }
    // The 24 compilations are independent: all at once, in the order above.
    std::thread::scope(|s| {
        let hs: Vec<_> = jobs
            .iter()
            .map(|&(cc, march, opt)| {
                let (dir, src) = (&dir, &src);
                s.spawn(move || {
                    let o = dir.join(format!("vec-{cc}-{march}{opt}.o"));
                    let ok = Command::new(cc)
                        .args([opt, &format!("-march={march}"), "-c", "-o"])
                        .arg(&o)
                        .arg(src)
                        .stderr(Stdio::null())
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    ok.then_some(o)
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().unwrap()).collect()
    })
}

/// Runs by default: libc, bash and the compiled vector code against both
/// oracles; every difference must be in a named class.
#[test]
fn sweep_small() {
    if !have("objdump") || !have("llvm-objdump") {
        eprintln!("objdump or llvm-objdump missing; skipping");
        return;
    }
    let mut files = existing(&["/usr/lib64/libc.so.6", "/usr/bin/bash"]);
    files.extend(vector_builds());
    let res = run(&files, &oracles(), 16);
    let mut bad = 0;
    for (o, st) in &res {
        report(*o, st);
        bad += unexplained(st);
        assert!(st.lines > 0);
    }
    assert_eq!(bad, 0, "unexplained differences");
}
