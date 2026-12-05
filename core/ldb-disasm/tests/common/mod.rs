//! Shared test helpers (adapted from `ldb-x86`'s `tests/common`): a
//! fixed-seed generator, the two disassemblers used as oracles (GNU
//! `objdump -M intel`, `llvm-objdump --x86-asm-syntax=intel`), parsing and
//! normalising their output, and the executable sections of ELF files.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    pub fn command(self, path: &Path) -> Command {
        let mut c = match self {
            Oracle::Gnu => {
                let mut c = Command::new("objdump");
                c.args(["-d", "-M", "intel", "--insn-width=15", "-w"]);
                c
            }
            Oracle::Llvm => {
                let mut c = Command::new("llvm-objdump");
                c.args(["-d", "--x86-asm-syntax=intel"]);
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

const PREFIX_WORDS: &[&str] = &[
    "lock", "rep", "repz", "repnz", "repe", "repne", "notrack", "bnd", "data16", "data32",
    "addr32", "cs", "ds", "es", "ss", "fs", "gs", "xacquire", "xrelease", "rex", "{rex2}", "{rex}",
    "{evex}", "{vex}", "{vex3}", "{nf}", "{disp32}", "{disp8}", "{load}", "{store}", "{vex2}",
];

/// The mnemonic and the operand text, prefix words removed.
pub fn mnemonic(text: &str) -> (String, String) {
    let mut words = text.split_whitespace();
    let mut m = String::new();
    let mut in_brace = false;
    for w in words.by_ref() {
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

pub fn oracle_invalid(text: &str) -> bool {
    text.contains("(bad)")
        || text.contains("{bad}")
        || text.contains("<unknown>")
        || text.contains(".byte")
}

/// A line that holds only prefix words (printed on their own before the
/// instruction they belong to).
pub fn prefix_only(l: &Line) -> bool {
    !oracle_invalid(&l.text) && !l.text.trim().is_empty() && mnemonic(&l.text).0.is_empty()
}

pub fn merge(p: Line, l: Line) -> Line {
    let mut bytes = p.bytes;
    bytes.extend_from_slice(&l.bytes);
    Line {
        addr: p.addr,
        bytes,
        text: format!("{} {}", p.text.trim(), l.text),
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// GNU text as it would print for a file without symbols: `401020 <foo>`
/// becomes `0x401020`, the `<sym>` after a `0x...` address goes, and
/// trailing blanks go.
pub fn gnu_normalise(text: &str) -> String {
    let t = text.trim_end();
    let mut out = String::with_capacity(t.len());
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // A hex number followed by ` <...>`.
        if b[i].is_ascii_hexdigit() && (i == 0 || matches!(b[i - 1], b' ' | b',')) {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b' ' && b[j + 1] == b'<' {
                if let Some(k) = t[j..].find('>') {
                    out.push_str("0x");
                    out.push_str(&t[i..j]);
                    i = j + k + 1;
                    continue;
                }
            }
            out.push_str(&t[i..j]);
            i = j;
            continue;
        }
        if b[i] == b'x' && i >= 1 && b[i - 1] == b'0' {
            // `0x... <sym>`: keep the number, drop the symbol.
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            out.push_str(&t[i..j]);
            if j + 1 < b.len() && b[j] == b' ' && b[j + 1] == b'<' {
                if let Some(k) = t[j..].find('>') {
                    i = j + k + 1;
                    continue;
                }
            }
            i = j;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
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
    pub fn print(&self, title: &str, limit: usize) {
        eprintln!("{title}: {} in {} classes", self.total(), self.map.len());
        let mut v: Vec<_> = self.map.iter().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.1 .0));
        for (k, (n, ex)) in v.into_iter().take(limit) {
            eprintln!("  {n:>9}  {k}");
            for e in ex {
                eprintln!("               e.g. {e}");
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

/// Assembles `.byte` cases into an object file, one symbol per case.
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

/// Our text for the instruction at `code[off..]` (address `addr`).
pub fn ours(code: &[u8], off: usize, addr: u64) -> (ldb_disasm::Disasm, String) {
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let r = ldb_disasm::disasm(code, off, addr, &mut buf);
    (r, String::from_utf8_lossy(&buf[..r.written]).into_owned())
}

/// The first instruction the oracle prints for each case of an object
/// made by `assemble_cases`, indexed by case number.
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

/// Prefix structure of the bytes at an instruction start: whether a REX
/// byte is followed by another prefix (so the processor ignores it).
pub fn stray_rex(code: &[u8]) -> bool {
    let legacy = [
        0x26u8, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x66, 0x67, 0xf0, 0xf2, 0xf3,
    ];
    let mut last_rex = false;
    for &b in code.iter().take(15) {
        let is_rex = (0x40..=0x4f).contains(&b);
        if legacy.contains(&b) || is_rex {
            if last_rex {
                return true;
            }
            last_rex = is_rex;
            continue;
        }
        break;
    }
    false
}

/// A short key naming the instruction's opcode identity.
pub fn ident(x: &ldb_x86::Insn) -> String {
    let enc = match x.encoding {
        ldb_x86::Encoding::Vex2 | ldb_x86::Encoding::Vex3 => "Vex".to_string(),
        e => format!("{e:?}"),
    };
    format!(
        "{} map{} op{:02x} pp{}{}",
        enc,
        x.map,
        x.opcode,
        x.pp,
        if x.has_modrm {
            if x.modrm_mod() == 3 {
                " r"
            } else {
                " m"
            }
        } else {
            ""
        }
    )
}

/// A text reduced to what both disassemblers' conventions agree on, for
/// comparing with `llvm-objdump` (see `canon`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canon {
    /// lock, rep (F3) and repne (F2) words, in order.
    pub prefixes: Vec<&'static str>,
    pub mnemonic: String,
    pub operands: Vec<String>,
    /// Masking, zeroing and rounding decorations, sorted.
    pub decorations: Vec<String>,
}

const REG_WORDS: &[&str] = &[
    "byte", "word", "dword", "fword", "qword", "tbyte", "oword", "xmmword", "ymmword", "zmmword",
];

/// A number in either syntax as the smallest two's-complement value
/// that prints it: `0xfffffffffffffff0`, `0xfffffff0` and `-0x10` all
/// become -16, `0x80` becomes -128 (the widths are not in the text).
fn canon_number(t: &str) -> Option<i128> {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i128>().ok()?
    };
    if neg {
        return Some(-v);
    }
    for bits in [8u32, 16, 32, 64] {
        if v < (1i128 << bits) {
            if v >= (1i128 << (bits - 1)) {
                return Some(v - (1i128 << bits));
            }
            return Some(v);
        }
    }
    Some(v)
}

fn is_reg_like(t: &str) -> bool {
    t.chars()
        .next()
        .map(|c| c.is_ascii_alphabetic())
        .unwrap_or(false)
}

/// `[rax+rbx*4-0x8]`, `[8*rbx + rax - 0x8]`, `ds:0x10`, `fs:[0x28]` as
/// `[base,index*scale,disp]` with ES/CS/SS/DS dropped (no effect in
/// 64-bit mode) and riz/eiz dropped.
fn canon_mem(size: &str, bcst: bool, rest: &str) -> String {
    let mut seg = String::new();
    let mut body = rest.to_string();
    if let Some(i) = body.find(':') {
        if !body[..i].contains('[') {
            seg = body[..i].to_string();
            body = body[i + 1..].to_string();
        }
    }
    if matches!(seg.as_str(), "es" | "cs" | "ss" | "ds") {
        seg.clear();
    }
    let inner = body
        .trim_start_matches('[')
        .trim_end_matches(']')
        .replace(' ', "");
    let mut base = String::new();
    let mut index = String::new();
    let mut scale = 1i128;
    let mut disp: i128 = 0;
    let mut i = 0;
    let b = inner.as_bytes();
    while i < b.len() {
        let neg = b[i] == b'-';
        if b[i] == b'+' || b[i] == b'-' {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i] != b'+' && b[i] != b'-' {
            i += 1;
        }
        let term = &inner[start..i];
        if term.is_empty() {
            continue;
        }
        if let Some((a, c)) = term.split_once('*') {
            let (r, s) = if is_reg_like(a) { (a, c) } else { (c, a) };
            index = r.to_string();
            scale = s.parse().unwrap_or(1);
        } else if is_reg_like(term) && !term.starts_with("0x") {
            if base.is_empty() {
                base = term.to_string();
            } else {
                index = term.to_string();
            }
        } else {
            let v = if let Some(h) = term.strip_prefix("0x") {
                i128::from_str_radix(h, 16).unwrap_or(0)
            } else {
                term.parse::<i128>().unwrap_or(0)
            };
            disp += if neg { -v } else { v };
        }
    }
    if index == "riz" || index == "eiz" {
        index.clear();
        scale = 1;
    }
    let disp = disp as u64 as i64;
    let size = if size == "oword" { "xmmword" } else { size };
    format!(
        "{size}{}{seg}[{base},{index}*{scale},{disp}]",
        if bcst { " bcst " } else { " " }
    )
}

fn canon_operand(op: &str, decorations: &mut Vec<String>, first: bool) -> Option<String> {
    let mut t = op.trim().to_string();
    let mut bcst = false;
    // Decorations: {k1} {z} {1to16} {rn-sae} {sae}.
    while let Some(i) = t.find('{') {
        let j = t[i..].find('}').map(|j| i + j + 1).unwrap_or(t.len());
        let d = t[i..j].to_string();
        t = format!("{}{}", &t[..i], &t[j..]);
        if d.starts_with("{1to") {
            bcst = true;
            continue;
        }
        if d.ends_with("sae}") || first || d.starts_with("{k") || d == "{z}" {
            decorations.push(d);
        }
    }
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    // Strip a symbol `<...>` after a number.
    let t = match t.find(" <") {
        Some(i) => &t[..i],
        None => t,
    };
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() >= 2
        && REG_WORDS.contains(&words[0])
        && (words[1] == "ptr" || words[1] == "bcst")
    {
        return Some(canon_mem(
            words[0],
            bcst || words[1] == "bcst",
            &words[2..].join(" "),
        ));
    }
    if t.contains('[') || (t.contains(':') && !t.contains('(')) {
        return Some(canon_mem("", false, t));
    }
    if let Some(v) = canon_number(t) {
        return Some(format!("{v}"));
    }
    Some(t.replace(' ', ""))
}

/// Splits on commas outside brackets and braces.
fn split_operands(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '[' | '{' | '(' => depth += 1,
            ']' | '}' | ')' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            out.push(cur.clone());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// Reduces a line of either disassembler (or ours) to `Canon`: lowercase,
/// comments dropped, prefix words reduced to lock/rep/repne, segment
/// words and data16/addr32/notrack/bnd-as-repne and pseudo-prefixes
/// dropped, memory operands and numbers normalised.
pub fn canon(text: &str) -> Canon {
    let lower = text.to_lowercase().replace('\t', " ");
    let body = match lower.find('#') {
        Some(i) => lower[..i].to_string(),
        None => lower,
    };
    let mut words = body.split_whitespace();
    let mut prefixes = Vec::new();
    let mut mnemonic = String::new();
    let mut in_brace = false;
    for w in words.by_ref() {
        if in_brace || w.starts_with('{') {
            in_brace = !w.ends_with('}');
            continue;
        }
        match w {
            "lock" => prefixes.push("lock"),
            "rep" | "repz" | "repe" | "xrelease" => prefixes.push("rep"),
            "repnz" | "repne" | "bnd" | "xacquire" => prefixes.push("repne"),
            _ => {
                if PREFIX_WORDS.contains(&w) || w.starts_with("rex") {
                    continue;
                }
                mnemonic = w.to_string();
                break;
            }
        }
    }
    let rest: Vec<&str> = words.collect();
    let rest = rest.join(" ");
    let mut decorations = Vec::new();
    let mut operands = Vec::new();
    for (i, op) in split_operands(&rest).iter().enumerate() {
        if let Some(o) = canon_operand(op, &mut decorations, i == 0) {
            operands.push(o);
        }
    }
    decorations.sort();
    Canon {
        prefixes,
        mnemonic,
        operands,
        decorations,
    }
}
