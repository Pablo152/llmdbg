//! Shared test helpers: a fixed-seed generator, the two disassemblers used
//! as oracles (GNU `objdump`, `llvm-objdump`), parsing of their output, and
//! the comparison of one oracle instruction with the decoder.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ldb_x86::{decode, flow, Error, Flow, Insn, Operand};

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
    pub fn byte(&mut self) -> u8 {
        self.next() as u8
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

pub fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn scratch_dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Oracle {
    Gnu,
    Llvm,
}

impl Oracle {
    pub fn name(self) -> &'static str {
        match self {
            Oracle::Gnu => "objdump",
            Oracle::Llvm => "llvm-objdump",
        }
    }
    /// `objdump -d` command for a file. `extra` adds options (e.g.
    /// `-j .text`).
    pub fn command(self, path: &Path) -> Command {
        let mut c = match self {
            Oracle::Gnu => {
                let mut c = Command::new("objdump");
                c.args(["-d", "--insn-width=15", "-w"]);
                c
            }
            Oracle::Llvm => {
                let mut c = Command::new("llvm-objdump");
                c.args(["-d", "--no-print-imm-hex"]);
                c
            }
        };
        c.arg(path);
        c
    }
}

/// One instruction line of `objdump -d` output.
#[derive(Clone, Debug)]
pub struct Line {
    pub addr: u64,
    pub bytes: Vec<u8>,
    /// The text after the bytes, with prefixes kept.
    pub text: String,
}

fn hex_byte(t: &str) -> Option<u8> {
    if t.len() == 2 {
        u8::from_str_radix(t, 16).ok()
    } else {
        None
    }
}

/// Parses `  addr:\tbytes\ttext` (GNU) or `  addr: bytes\ttext` (LLVM).
pub fn parse_line(l: &str) -> Option<Line> {
    let s = l.trim_start();
    let colon = s.find(':')?;
    let addr = u64::from_str_radix(&s[..colon], 16).ok()?;
    let rest = &s[colon + 1..];
    let rest = rest.strip_prefix('\t').or_else(|| rest.strip_prefix(' '))?;
    let (bytes_s, text) = match rest.find('\t') {
        Some(i) => (&rest[..i], rest[i + 1..].to_string()),
        None => (rest, String::new()),
    };
    let mut bytes = Vec::new();
    for t in bytes_s.split_whitespace() {
        bytes.push(hex_byte(t)?);
    }
    if bytes.is_empty() {
        return None;
    }
    Some(Line { addr, bytes, text })
}

/// Prefix words the disassemblers print before a mnemonic.
const PREFIX_WORDS: &[&str] = &[
    "lock", "rep", "repz", "repnz", "repe", "repne", "notrack", "bnd", "data16", "data32",
    "addr32", "cs", "ds", "es", "ss", "fs", "gs", "xacquire", "xrelease", "rex", "rex.W",
    "rex.B", "rex.X", "rex.R", "rex.WB", "rex.WX", "rex.WR", "rex.XB", "rex.RB", "rex.RX",
    "rex.WXB", "rex.WRB", "rex.WRX", "rex.RXB", "rex.WRXB", "{rex2}", "{rex}", "{evex}",
    "{vex}", "{vex3}", "{nf}", "{disp32}", "{disp8}", "{load}", "{store}", "{vex2}", "pn", "pt",
];

/// The mnemonic and the operand text, prefix words removed.
pub fn mnemonic(text: &str) -> (String, String) {
    let mut words = text.split_whitespace().peekable();
    let mut m = String::new();
    let mut in_brace = false;
    while let Some(w) = words.next() {
        // GNU's pseudo-prefixes such as `{rex2 0x10}`.
        if in_brace || w.starts_with('{') {
            in_brace = !w.ends_with('}');
            continue;
        }
        if PREFIX_WORDS.contains(&w) || w.starts_with("rex.") {
            continue;
        }
        m = w.to_string();
        break;
    }
    let ops: Vec<&str> = words.collect();
    (m, ops.join(" "))
}

/// A line that holds only prefix bytes printed as prefix words (`lock`,
/// `rex.W`, `data16`, ...), which the disassemblers sometimes print on their
/// own before the instruction they belong to.
pub fn prefix_only(l: &Line) -> bool {
    !oracle_invalid(&l.text) && !l.text.trim().is_empty() && mnemonic(&l.text).0.is_empty()
}

/// Joins a prefix-only line with the line after it.
pub fn merge(p: Line, l: Line) -> Line {
    let mut bytes = p.bytes;
    bytes.extend_from_slice(&l.bytes);
    Line {
        addr: p.addr,
        bytes,
        text: format!("{} {}", p.text.trim(), l.text),
    }
}

/// The oracle could not decode the instruction: `(bad)` and `.byte` (GNU),
/// `<unknown>` (LLVM), or a lone `rex2` (GNU, prefix without a decodable
/// instruction).
pub fn oracle_invalid(text: &str) -> bool {
    if text.contains("(bad)") || text.contains("<unknown>") || text.contains(".byte") {
        return true;
    }
    let (m, _) = mnemonic(text);
    m == "rex2"
}

/// Coarse control-flow kind from the disassembler's mnemonic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Seq,
    Call,
    CallInd,
    CallFar,
    Jmp,
    JmpInd,
    JmpFar,
    Jcc,
    Loop,
    Ret,
    RetFar,
    Iret,
    Syscall,
    Sysret,
    Sysenter,
    Sysexit,
    Int3,
    Int1,
    Int,
    Ud,
    Hlt,
    XBegin,
    XAbort,
    JmpAbs,
}

/// The oracle's kind and direct target (if printed) for an instruction.
pub fn oracle_kind(text: &str) -> (Kind, Option<u64>) {
    let (m, ops) = mnemonic(text);
    let first = ops.split_whitespace().next().unwrap_or("");
    let target = || {
        let t = first.trim_start_matches("0x");
        u64::from_str_radix(t, 16).ok()
    };
    let indirect = first.starts_with('*');
    let m = m.as_str();
    match m {
        "call" | "callq" | "callw" | "calll" => {
            if indirect {
                (Kind::CallInd, None)
            } else {
                (Kind::Call, target())
            }
        }
        "jmp" | "jmpq" | "jmpw" | "jmpl" => {
            if indirect {
                (Kind::JmpInd, None)
            } else {
                (Kind::Jmp, target())
            }
        }
        "lcall" | "lcallq" | "lcallw" | "lcalll" | "callf" => (Kind::CallFar, None),
        "ljmp" | "ljmpq" | "ljmpw" | "ljmpl" | "jmpf" => (Kind::JmpFar, None),
        "jrcxz" | "jecxz" | "jcxz" | "loop" | "loope" | "loopne" | "loopz" | "loopnz" | "loopq"
        | "loopl" | "loopeq" | "loopneq" => (Kind::Loop, target()),
        "ret" | "retq" | "retw" | "retl" => (Kind::Ret, None),
        "lret" | "lretq" | "lretw" | "lretl" | "retf" | "retfq" | "retfw" => (Kind::RetFar, None),
        "iret" | "iretq" | "iretw" | "iretl" | "iretd" => (Kind::Iret, None),
        "syscall" => (Kind::Syscall, None),
        "sysret" | "sysretq" | "sysretl" => (Kind::Sysret, None),
        "sysenter" => (Kind::Sysenter, None),
        "sysexit" | "sysexitq" | "sysexitl" => (Kind::Sysexit, None),
        "int3" => (Kind::Int3, None),
        "int1" | "icebp" => (Kind::Int1, None),
        "int" => (Kind::Int, None),
        "ud2" | "ud1" | "ud0" | "ud1l" | "ud1q" | "ud1w" | "ud0l" | "ud0q" | "ud0w" | "ud2a"
        | "ud2b" => (Kind::Ud, None),
        "hlt" => (Kind::Hlt, None),
        "xbegin" | "xbeginq" | "xbeginl" | "xbeginw" => (Kind::XBegin, target()),
        "xabort" => (Kind::XAbort, None),
        "jmpabs" => (Kind::JmpAbs, None),
        _ => {
            if m.starts_with('j') && m.len() >= 2 {
                (Kind::Jcc, target())
            } else {
                (Kind::Seq, None)
            }
        }
    }
}

/// Our kind and direct target.
pub fn our_kind(f: Flow) -> (Kind, Option<u64>) {
    match f {
        Flow::Sequential => (Kind::Seq, None),
        Flow::Jump(t) => (Kind::Jmp, Some(t)),
        Flow::CondJump(t) => (Kind::Jcc, Some(t)),
        Flow::Call(t) => (Kind::Call, Some(t)),
        Flow::Loop(t) => (Kind::Loop, Some(t)),
        Flow::XBegin(t) => (Kind::XBegin, Some(t)),
        Flow::XAbort(_) => (Kind::XAbort, None),
        Flow::JumpAbs(_) => (Kind::JmpAbs, None),
        Flow::JumpIndirect(_) => (Kind::JmpInd, None),
        Flow::CallIndirect(_) => (Kind::CallInd, None),
        Flow::JumpFar(_) => (Kind::JmpFar, None),
        Flow::CallFar(_) => (Kind::CallFar, None),
        Flow::Ret(_) => (Kind::Ret, None),
        Flow::RetFar(_) => (Kind::RetFar, None),
        Flow::Iret => (Kind::Iret, None),
        Flow::Syscall => (Kind::Syscall, None),
        Flow::Sysret => (Kind::Sysret, None),
        Flow::Sysenter => (Kind::Sysenter, None),
        Flow::Sysexit => (Kind::Sysexit, None),
        Flow::Int3 => (Kind::Int3, None),
        Flow::Int1 => (Kind::Int1, None),
        Flow::Int(_) => (Kind::Int, None),
        Flow::Ud => (Kind::Ud, None),
        Flow::Hlt => (Kind::Hlt, None),
    }
}

/// A short key naming the instruction's opcode identity, for grouping
/// mismatches.
pub fn ident(x: &Insn) -> String {
    format!(
        "{:?} map{} op{:02x} pp{}{}",
        x.encoding,
        x.map,
        x.opcode,
        x.pp,
        if x.has_modrm {
            format!(" /{}{}", x.modrm_reg(), if x.modrm_mod() == 3 { "r" } else { "m" })
        } else {
            String::new()
        }
    )
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

/// Mismatch classes with a count and a few examples each.
#[derive(Default)]
pub struct Classes {
    pub map: BTreeMap<String, (u64, Vec<String>)>,
}

impl Classes {
    pub fn add(&mut self, class: String, example: String) {
        let e = self.map.entry(class).or_default();
        e.0 += 1;
        if e.1.len() < 3 {
            e.1.push(example);
        }
    }
    pub fn total(&self) -> u64 {
        self.map.values().map(|v| v.0).sum()
    }
    pub fn merge(&mut self, o: Classes) {
        for (k, (n, ex)) in o.map {
            let e = self.map.entry(k).or_default();
            e.0 += n;
            for x in ex {
                if e.1.len() < 3 {
                    e.1.push(x);
                }
            }
        }
    }
    pub fn print(&self, title: &str) {
        eprintln!("{title}: {} in {} classes", self.total(), self.map.len());
        let mut v: Vec<_> = self.map.iter().collect();
        v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
        for (k, (n, ex)) in v {
            eprintln!("  {n:>9}  {k}");
            for e in ex {
                eprintln!("               e.g. {e}");
            }
        }
    }
}

/// Tallies from comparing an oracle's instruction list with the decoder.
#[derive(Default)]
pub struct Stats {
    pub insns: u64,
    /// Same length, both valid.
    pub agree: u64,
    /// Both say invalid.
    pub both_invalid: u64,
    pub flow_checked: u64,
    pub targets_checked: u64,
    pub rip_checked: u64,
    /// Lines that held only prefixes (`lock` on its own, GNU's lone
    /// `rex.W` before a legacy prefix) merged with the next instruction.
    pub merged: u64,
    /// Length or validity disagreements, by class.
    pub len: Classes,
    /// Control-flow kind or target disagreements, by class.
    pub flow: Classes,
}

impl Stats {
    pub fn merge(&mut self, o: Stats) {
        self.insns += o.insns;
        self.agree += o.agree;
        self.both_invalid += o.both_invalid;
        self.flow_checked += o.flow_checked;
        self.targets_checked += o.targets_checked;
        self.rip_checked += o.rip_checked;
        self.merged += o.merged;
        self.len.merge(o.len);
        self.flow.merge(o.flow);
    }
}

/// The RIP-relative address the disassembler prints in its comment
/// (`# 16afd8 <sym>` GNU, `# 0x16afd8` LLVM).
fn comment_address(text: &str) -> Option<u64> {
    let i = text.find("# ")?;
    let t = text[i + 2..].split_whitespace().next()?;
    u64::from_str_radix(t.trim_start_matches("0x"), 16).ok()
}

/// Prefix structure of the bytes at an instruction start, recomputed
/// here independently of the decoder: whether a REX byte is followed by
/// another prefix (so the processor ignores it), and the first byte after
/// the prefixes and its position.
pub struct PrefixInfo {
    pub stray_rex: bool,
    pub any_rex: bool,
    pub mandatory: bool,
    pub count: usize,
    pub next: Option<u8>,
}

pub fn prefix_info(code: &[u8]) -> PrefixInfo {
    let legacy = [0x26u8, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x66, 0x67, 0xf0, 0xf2, 0xf3];
    let mut pi = PrefixInfo { stray_rex: false, any_rex: false, mandatory: false, count: 0, next: None };
    let mut last_rex = false;
    for (i, &b) in code.iter().enumerate() {
        let is_rex = (0x40..=0x4f).contains(&b);
        if legacy.contains(&b) || is_rex {
            if last_rex {
                pi.stray_rex = true;
            }
            last_rex = is_rex;
            pi.any_rex |= is_rex;
            pi.mandatory |= matches!(b, 0x66 | 0xf0 | 0xf2 | 0xf3);
            continue;
        }
        pi.count = i;
        pi.next = Some(b);
        break;
    }
    pi
}

/// Known, documented differences between the decoder and an oracle, each
/// a class name; the reasons are in the crate documentation (`Oracle
/// differences`). `code` starts at the instruction. `None` means the
/// difference is unexplained.
pub fn explain(oracle: Oracle, line: &Line, ours: &Result<Insn, Error>, code: &[u8]) -> Option<&'static str> {
    let inv = oracle_invalid(&line.text);
    let pi = prefix_info(code);
    // The architectural limit is 15 bytes (#GP beyond); neither
    // disassembler enforces it.
    if !inv && line.bytes.len() > 15 {
        if let Err(Error::TooLong) = ours {
            return Some("oracle ignores the 15-byte limit");
        }
    }
    // A REX byte followed by another prefix is ignored (SDM vol. 2, 2.2.1;
    // checked on this machine's processor by tests/hardware.rs); both
    // disassemblers still apply its W bit (GNU also lets any REX cancel 66).
    if pi.stray_rex {
        return Some("oracle applies a REX byte that a later prefix makes the processor ignore");
    }
    // GNU prints `fwait` (9B) and the x87 instruction after it as one.
    if oracle == Oracle::Gnu && !inv {
        if let Ok(x) = ours {
            if x.encoding == ldb_x86::Encoding::Legacy && x.map == 0 && x.opcode == 0x9b && x.len < line.bytes.len() {
                return Some("GNU folds fwait into the following x87 instruction");
            }
        }
    }
    if let (Err(Error::Invalid), false) = (ours, inv) {
        match pi.next {
            // VEX/EVEX/XOP after 66/F2/F3/F0/REX is #UD; the oracles ignore
            // the prefix (GNU) or the REX (both).
            Some(0xc4 | 0xc5 | 0x62) if pi.mandatory || pi.any_rex => {
                return Some("oracle accepts VEX/EVEX after 66/F2/F3/F0/REX (#UD)");
            }
            Some(0x8f) if (pi.mandatory || pi.any_rex) && code.get(pi.count + 1).map(|b| b & 0x1f >= 8).unwrap_or(false) => {
                return Some("oracle accepts XOP after 66/F2/F3/F0/REX (#UD)");
            }
            // REX2: APX reserves map 0 rows 4, 7, A, E (except jmpabs) and
            // map 1 rows 3, 8 (#UD), forbids REX before REX2 and any prefix
            // or escape after it; the oracles decode these anyway.
            Some(0xd5) => {
                let payload = code.get(pi.count + 1).copied().unwrap_or(0);
                let op = code.get(pi.count + 2).copied().unwrap_or(0);
                let row = op >> 4;
                let m1 = payload & 0x80 != 0;
                let prefix_like = matches!(op, 0x0f | 0x26 | 0x2e | 0x36 | 0x3e | 0x64..=0x67 | 0xf0 | 0xf2 | 0xf3 | 0xc4 | 0xc5 | 0x62 | 0xd5);
                let reserved = if m1 { row == 3 || row == 8 } else { matches!(row, 4 | 7 | 0xa | 0xe) || prefix_like };
                let rex_before = pi.count > 0 && (0x40..=0x4f).contains(&code[pi.count - 1]);
                if rex_before {
                    return Some("oracle accepts REX before REX2 (#UD)");
                }
                if reserved {
                    return Some("oracle decodes REX2 on an APX-reserved opcode (#UD)");
                }
            }
            _ => {}
        }
    }
    // Bytes that decode as VEX/EVEX/XOP with an opcode the map does not
    // define (in this corpus: strings placed in .text). The decoder does
    // not check opcode existence in these maps (crate documentation).
    if inv {
        if let Ok(x) = ours {
            if !matches!(x.encoding, ldb_x86::Encoding::Legacy | ldb_x86::Encoding::Rex2) {
                return Some("accepted by design: VEX/EVEX/XOP opcode existence not checked");
            }
        }
    }
    // llvm-objdump rejects register forms of the reserved hint-NOP opcodes
    // 0F 19-0F 1F that GNU decodes as `nop` and processors execute as NOPs.
    if oracle == Oracle::Llvm && inv {
        if let Ok(x) = ours {
            if x.encoding == ldb_x86::Encoding::Legacy && x.map == 1 && matches!(x.opcode, 0x19 | 0x1c..=0x1f) {
                return Some("llvm-objdump rejects hint-NOP forms (0F 19, 0F 1C-1F)");
            }
        }
    }
    // MPX (0F 1A/1B): bound-register numbers above 3 and RIP-relative
    // bndldx/bndstx are #UD on MPX processors; the decoder does not check
    // operand constraints, and without MPX the opcodes are hint NOPs.
    if inv {
        if let Ok(x) = ours {
            if (x.encoding == ldb_x86::Encoding::Legacy || x.encoding == ldb_x86::Encoding::Rex2)
                && x.map == 1
                && (x.opcode == 0x1a || x.opcode == 0x1b)
            {
                return Some("MPX operand constraints not checked (0F 1A/1B)");
            }
        }
    }
    // Undocumented but executed aliases that llvm-objdump does not decode
    // and GNU objdump does: `int1`/`icebp` (F1), `test r/m, imm` as
    // `F6 /1`/`F7 /1`, `sal` as group 2 `/6`, and `ud0` (`0F FF /r`, #UD by
    // definition, decoded with its ModRM as the SDM gives it).
    if oracle == Oracle::Llvm && inv {
        if let Ok(x) = ours {
            let reg = x.modrm_reg();
            let legacy = x.encoding == ldb_x86::Encoding::Legacy;
            if legacy && x.map == 0 && x.opcode == 0xF1 {
                return Some("llvm-objdump rejects int1 (F1)");
            }
            if legacy && x.map == 0 && x.opcode == 0xD6 {
                return Some("llvm-objdump rejects udb (D6)");
            }
            if legacy && x.map == 0 && (x.opcode == 0xF6 || x.opcode == 0xF7) && reg == 1 {
                return Some("llvm-objdump rejects test alias F6/F7 /1");
            }
            if legacy && x.map == 0 && matches!(x.opcode, 0xC0 | 0xC1 | 0xD0 | 0xD1 | 0xD2 | 0xD3) && reg == 6 {
                return Some("llvm-objdump rejects sal alias (group 2 /6)");
            }
            if legacy && x.map == 1 && x.opcode == 0xFF {
                return Some("llvm-objdump rejects ud0 (0F FF /r)");
            }
        }
    }
    None
}

/// Compares one oracle line with the decoder run on `code` (the section
/// data) at `off`, the line's offset in it. Updates `st`.
/// `boundary` is the address of a symbol start the oracle printed after
/// this line, if any: the disassemblers restart decoding there, so an
/// instruction of ours that runs past it is cut short by the oracle.
pub fn compare(oracle: Oracle, line: &Line, code: &[u8], off: usize, boundary: Option<u64>, st: &mut Stats) {
    st.insns += 1;
    let ours = decode(code, off);
    let inv = oracle_invalid(&line.text);
    let n = line.bytes.len();
    let ctx = || {
        let end = (off + 15).min(code.len());
        format!("{:x}: {} | {} | ours {:?}", line.addr, hex(&code[off..end]), line.text.trim(), ours.map(|x| x.len))
    };
    match (&ours, inv) {
        (Err(_), true) => {
            st.both_invalid += 1;
            return;
        }
        (Ok(x), false) if x.len == n => {
            st.agree += 1;
        }
        _ => {
            let crosses = match (&ours, boundary) {
                (Ok(x), Some(b)) => line.addr + x.len as u64 > b && line.addr + (n as u64) <= b,
                _ => false,
            };
            let explained = if crosses {
                Some("instruction crosses a symbol start where the oracle restarts (data in code)")
            } else {
                explain(oracle, line, &ours, &code[off..])
            };
            let class = match explained {
                Some(c) => format!("explained: {c}"),
                None => match &ours {
                    Ok(x) if inv => format!("UNEXPLAINED oracle invalid, ours valid: {}", ident(x)),
                    Ok(x) => format!("UNEXPLAINED length {} vs {}: {}", x.len, n, ident(x)),
                    Err(e) => format!(
                        "UNEXPLAINED ours {:?}, oracle valid: {}",
                        e,
                        line.text.split_whitespace().next().unwrap_or("")
                    ),
                },
            };
            st.len.add(class, ctx());
            return;
        }
    }
    // Same length, both valid: compare the classification.
    let x = ours.unwrap();
    let (ok, ot) = oracle_kind(&line.text);
    let f = flow(x, line.addr);
    let (wk, wt) = our_kind(f);
    st.flow_checked += 1;
    if ok != wk {
        st.flow.add(
            format!("UNEXPLAINED kind ours {wk:?} oracle {ok:?}: {}", ident(&x)),
            ctx(),
        );
        return;
    }
    if let (Some(a), Some(b)) = (wt, ot) {
        st.targets_checked += 1;
        if a != b {
            st.flow.add(format!("UNEXPLAINED target: {}", ident(&x)), format!("{} ours {a:x}", ctx()));
        }
    }
    // RIP-relative operands: the oracle prints the absolute address.
    if let Some(m) = ldb_x86::memory_operand(x, line.addr) {
        if m.rip_relative && !matches!(f, Flow::CallIndirect(Operand::Reg(_))) {
            if let Some(a) = comment_address(&line.text) {
                st.rip_checked += 1;
                if a != m.rip_target {
                    st.flow.add(
                        format!("UNEXPLAINED rip target: {}", ident(&x)),
                        format!("{} ours {:x}", ctx(), m.rip_target),
                    );
                }
            }
        }
    }
}

/// An executable section: its address and bytes.
pub struct ExecSection {
    pub name: String,
    pub addr: u64,
    pub data: Vec<u8>,
}

pub fn exec_sections(path: &Path) -> Vec<ExecSection> {
    let Ok(data) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(elf) = ldb_elf::Elf::parse(&data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..elf.section_count() {
        let Ok(sh) = elf.section(i) else { continue };
        // SHF_EXECINSTR, SHT_PROGBITS.
        if sh.sh_flags & 4 == 0 || sh.sh_type != 1 {
            continue;
        }
        let name = elf
            .section_name(&sh)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        if let Ok(d) = elf.section_data(&sh) {
            out.push(ExecSection {
                name,
                addr: sh.sh_addr,
                data: d.to_vec(),
            });
        }
    }
    out
}

/// Runs an oracle over a whole file (all executable sections) and compares
/// every instruction it prints.
pub fn sweep_file(oracle: Oracle, path: &Path) -> Stats {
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
    // The comparison of each line waits until the oracle has printed 15
    // bytes past it, so that a symbol start inside the instruction (where
    // the disassemblers restart decoding) is known.
    let mut held: std::collections::VecDeque<(Line, usize, usize)> = std::collections::VecDeque::new();
    let mut starts: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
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
            // `0000000000401000 <sym>:`
            if l.ends_with(">:") {
                if let Some(a) = l.split_whitespace().next().and_then(|t| u64::from_str_radix(t, 16).ok()) {
                    starts.insert(a);
                }
            }
            continue;
        }
        let Some(mut line) = parse_line(&l) else { continue };
        if let Some(p) = pending.take() {
            if p.addr + p.bytes.len() as u64 == line.addr {
                line = merge(p, line);
                st.merged += 1;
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
        while let Some((h, _, _)) = held.front() {
            if h.addr + 16 > line.addr && h.addr <= line.addr {
                break;
            }
            let (h, hsi, hoff) = held.pop_front().unwrap();
            let b = starts.range(h.addr + 1..h.addr + 16).next().copied();
            compare(oracle, &h, &secs[hsi].data, hoff, b, &mut st);
        }
        held.push_back((line, si, off));
    }
    while let Some((h, hsi, hoff)) = held.pop_front() {
        let b = starts.range(h.addr + 1..h.addr + 16).next().copied();
        compare(oracle, &h, &secs[hsi].data, hoff, b, &mut st);
    }
    let _ = child.wait();
    st
}

/// Assembles `.byte` cases into an object file, one symbol per case, so
/// that both disassemblers restart at each case. Returns the object path.
pub fn assemble_cases(dir: &Path, name: &str, cases: &[Vec<u8>]) -> PathBuf {
    let s = dir.join(format!("{name}.s"));
    let o = dir.join(format!("{name}.o"));
    let mut f = std::io::BufWriter::new(std::fs::File::create(&s).unwrap());
    writeln!(f, ".text").unwrap();
    for (i, c) in cases.iter().enumerate() {
        write!(f, "c{i}:\n.byte ").unwrap();
        let v: Vec<String> = c.iter().map(|b| format!("0x{b:02x}")).collect();
        writeln!(f, "{}", v.join(",")).unwrap();
    }
    drop(f);
    let st = Command::new("as")
        .arg("--64")
        .arg("-o")
        .arg(&o)
        .arg(&s)
        .status()
        .expect("as");
    assert!(st.success(), "as failed on {}", s.display());
    o
}

/// The first instruction the oracle prints for each case of an object
/// made by `assemble_cases`, indexed by case number: (`bytes`, `text`).
pub fn first_insns(oracle: Oracle, obj: &Path, ncases: usize) -> Vec<Option<Line>> {
    let out = oracle
        .command(obj)
        .stderr(Stdio::null())
        .output()
        .expect("disassembler");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut res: Vec<Option<Line>> = vec![None; ncases];
    let mut cur: Option<usize> = None;
    let mut taken = false;
    let mut pending: Option<Line> = None;
    for l in text.lines() {
        if let Some(i) = l.find(" <c") {
            if l.ends_with(">:") {
                let num = &l[i + 3..l.len() - 2];
                cur = num.parse().ok();
                taken = false;
                pending = None;
                continue;
            }
        }
        if taken || !l.starts_with(' ') {
            continue;
        }
        let Some(c) = cur else { continue };
        if let Some(mut line) = parse_line(l) {
            if let Some(p) = pending.take() {
                line = merge(p, line);
            }
            if prefix_only(&line) {
                pending = Some(line);
                continue;
            }
            if c < ncases {
                res[c] = Some(line);
            }
            taken = true;
        }
    }
    res
}
