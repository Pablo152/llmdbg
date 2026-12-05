//! Reading meaning into raw values at a stop, shared by the stop report and the viewer's
//! snapshots (`snapshot`): what a 64-bit value points to (`annotate`), which memory
//! operand a faulting instruction used and the address it computed (`fault`), and which
//! system call a thread is blocked in (`syscall`). Everything here only reads: registers
//! recorded at the stop, the memory map of the last refresh, process memory through `Mem`.

use crate::frames::Mem;
use crate::json::{addr, Json};
use crate::session::{Session, StopKind};
use ldb_target::{Regs as UserRegs, Tid};

/// Longest string shown for a pointer to text.
pub const MAX_STR: usize = 64;

/// The value lies in one of the two canonical halves of the 48-bit address space.
pub fn canonical(a: u64) -> bool {
    (((a as i64) << 16) >> 16) as u64 == a
}

/// What a value points to. Every field is optional; an empty annotation says nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ann {
    /// `code`, `stack`, `heap`, `data` or `anon`.
    pub region: Option<&'static str>,
    /// The mapping: a file name, `[heap]`, `[stack]`, or `""` (anonymous).
    pub map: Option<String>,
    pub perms: Option<String>,
    /// The thread whose stack holds the address.
    pub thread: Option<String>,
    /// `symbol+0x10`, or `module+0x1f4ac8` inside a module without a covering symbol.
    pub sym: Option<String>,
    /// The symbol alone (no offset), when the address is its start.
    pub sym_exact: bool,
    /// For code: `file:line`.
    pub src: Option<String>,
    /// The 8 bytes at the address (readable non-code mappings).
    pub deref: Option<u64>,
    /// A NUL-terminated printable string at the address.
    pub string: Option<String>,
    pub note: Option<&'static str>,
}

impl Ann {
    pub fn is_empty(&self) -> bool {
        *self == Ann::default()
    }

    pub fn json(&self) -> Json {
        Json::obj()
            .with_opt("region", self.region)
            .with_opt("map", self.map.clone())
            .with_opt("perms", self.perms.clone())
            .with_opt("thread", self.thread.clone())
            .with_opt("sym", self.sym.clone())
            .with_opt("src", self.src.clone())
            .with_opt("deref", self.deref.map(addr))
            .with_opt("str", self.string.clone())
            .with_opt("note", self.note)
    }

    /// A short description for text output: `recent+0x10 (data rw-) -> 0x404370`.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(s) = &self.sym {
            parts.push(s.clone());
        } else if let Some(m) = &self.map {
            parts.push(if m.is_empty() { "anonymous mapping".into() } else { m.clone() });
        }
        if let (Some(r), Some(p)) = (self.region, &self.perms) {
            parts.push(format!("({r} {p})"));
        }
        if let Some(t) = &self.thread {
            parts.push(format!("[{t} stack]"));
        }
        if let Some(s) = &self.string {
            parts.push(format!("{s:?}"));
        } else if let Some(d) = self.deref {
            parts.push(format!("-> {d:#x}"));
        }
        if let Some(n) = self.note {
            parts.push(n.to_string());
        }
        parts.join(" ")
    }
}

/// Annotates values at the current stop. Built once per stop and reused (it caches
/// symbol lookups and knows which mapping is which thread's stack).
pub struct Annotator {
    /// (start, end, thread name) of mappings holding a thread's stack pointer.
    stacks: Vec<(u64, u64, String)>,
    cache: std::collections::HashMap<u64, Ann>,
}

impl Annotator {
    pub fn new(s: &Session) -> Annotator {
        let mut stacks = Vec::new();
        if let Some(c) = &s.current {
            for th in &c.threads {
                if let Some(r) = th.regs {
                    if let Some(m) = s.modules.mapping(r.rsp) {
                        if !stacks.iter().any(|(a, _, _): &(u64, u64, String)| *a == m.start) {
                            stacks.push((m.start, m.end, s.threads.name(th.tid)));
                        }
                    }
                }
            }
        }
        Annotator { stacks, cache: Default::default() }
    }

    /// What `v` points to.
    pub fn annotate(&mut self, s: &Session, mem: &mut dyn Mem, v: u64) -> Ann {
        if let Some(a) = self.cache.get(&v) {
            return a.clone();
        }
        let a = self.compute(s, mem, v);
        if self.cache.len() < 65_536 {
            self.cache.insert(v, a.clone());
        }
        a
    }

    fn compute(&self, s: &Session, mem: &mut dyn Mem, v: u64) -> Ann {
        let mut a = Ann::default();
        if !canonical(v) {
            a.note = Some("not canonical");
            return a;
        }
        let Some(m) = s.modules.mapping(v).cloned() else { return a };
        let stack_of = self.stacks.iter().find(|(lo, hi, _)| *lo <= v && v < *hi).map(|x| x.2.clone());
        let region = if m.exec {
            "code"
        } else if m.path == "[stack]" || stack_of.is_some() {
            "stack"
        } else if m.path == "[heap]" {
            "heap"
        } else if !m.path.is_empty() {
            "data"
        } else {
            "anon"
        };
        a.region = Some(region);
        a.perms = Some(format!("{}{}{}", if m.read { "r" } else { "-" }, if m.write { "w" } else { "-" }, if m.exec { "x" } else { "-" }));
        a.map = Some(if m.path.starts_with('[') || m.path.is_empty() { m.path.clone() } else { crate::index::basename(std::path::Path::new(&m.path)) });
        if region == "stack" {
            a.thread = stack_of;
        }
        if let Some(l) = s.modules.find(v) {
            let la = v.wrapping_sub(l.bias);
            match l.module.index.function_at(&l.module.elf, la) {
                Some(h) => {
                    let off = la.wrapping_sub(h.low);
                    a.sym_exact = off == 0;
                    a.sym = Some(if off == 0 { h.name } else { format!("{}+{off:#x}", h.name) });
                }
                None => a.sym = Some(format!("{}+{la:#x}", l.name())),
            }
            if region == "code" {
                if let Some(ll) = l.module.index.line_at(&l.module.elf, la) {
                    a.src = Some(format!("{}:{}", ll.file, ll.line));
                }
            }
        }
        if region != "code" && m.read {
            // Within the mapping: a read crossing into an unreadable page fails whole.
            let room = (m.end - v).min(MAX_STR as u64 + 1) as usize;
            if let Some(b) = mem.read(v, room) {
                if b.len() >= 8 {
                    a.deref = Some(u64::from_le_bytes(b[..8].try_into().unwrap()));
                }
                a.string = c_string(&b);
            } else if let Some(b) = mem.read(v, 8) {
                a.deref = Some(u64::from_le_bytes(b[..8].try_into().unwrap()));
            }
        }
        a
    }
}

/// At least 4 printable ASCII characters, then NUL (or the limit): the string.
fn c_string(b: &[u8]) -> Option<String> {
    let n = b.iter().position(|&c| !(0x20..0x7f).contains(&c) && c != b'\t').unwrap_or(b.len());
    if n < 4 {
        return None;
    }
    if n < b.len() && b[n] != 0 {
        return None;
    }
    let n2 = n.min(MAX_STR);
    let mut t = String::from_utf8_lossy(&b[..n2]).into_owned();
    if n > MAX_STR {
        t.push_str("...");
    }
    Some(t)
}

/// What `v` points to at the current stop (a one-off `Annotator`).
pub fn annotate(s: &Session, mem: &mut dyn Mem, v: u64) -> Ann {
    Annotator::new(s).annotate(s, mem, v)
}

/// `0x4030a0 <audit>` (the covering symbol) or `0x4030a0`.
pub fn ptr_text(s: &Session, v: u64) -> String {
    if v == 0 {
        return "NULL".into();
    }
    if let Some(l) = s.modules.find(v) {
        if let Some(h) = l.module.index.function_at(&l.module.elf, v.wrapping_sub(l.bias)) {
            let off = v.wrapping_sub(l.bias).wrapping_sub(h.low);
            return if off == 0 { format!("{v:#x} <{}>", h.name) } else { format!("{v:#x} <{}+{off:#x}>", h.name) };
        }
    }
    format!("{v:#x}")
}

// ---------------------------------------------------------------------------
// Registers by x86 encoding number

pub const GPR64: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
pub const GPR32: [&str; 16] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d"];

/// General register `n` (x86 encoding: 0 rax, 1 rcx, ...).
pub fn gpr(r: &UserRegs, n: u8) -> Option<u64> {
    Some(match n {
        0 => r.rax,
        1 => r.rcx,
        2 => r.rdx,
        3 => r.rbx,
        4 => r.rsp,
        5 => r.rbp,
        6 => r.rsi,
        7 => r.rdi,
        8 => r.r8,
        9 => r.r9,
        10 => r.r10,
        11 => r.r11,
        12 => r.r12,
        13 => r.r13,
        14 => r.r14,
        15 => r.r15,
        _ => return None,
    })
}

fn signed_hex(d: i64) -> String {
    if d < 0 {
        format!("-{:#x}", d.unsigned_abs())
    } else {
        format!("{d:#x}")
    }
}

// ---------------------------------------------------------------------------
// Instructions

/// One instruction as `ldb disas`, the stop report and the viewer show it.
#[derive(Clone, Debug, PartialEq)]
pub struct InsnText {
    /// Bytes it occupies (1 for bytes that do not decode).
    pub len: usize,
    /// Intel syntax as objdump spells it (single spaces), with ` <sym+off>` after a
    /// branch target or a RIP-relative address; `None` when the bytes do not decode or no
    /// table entry names the instruction (objdump's `(bad)`).
    pub text: Option<String>,
    /// Control-flow class (`seq`, `jmp`, `call`, ...; `bad` for undecodable bytes).
    pub flow: &'static str,
    /// Direct branch target.
    pub target: Option<u64>,
}

/// `name+0x10` (`name` at offset 0) of the symbol covering `a`, else `module+0x...`.
/// Without a process, addresses are the program file's link-time addresses.
pub fn sym_text(s: &Session, a: u64) -> Option<String> {
    let (m, bias, name) = match s.modules.find(a) {
        Some(l) => (l.module.clone(), l.bias, l.name()),
        None if s.modules.loaded.is_empty() => {
            let m = s.modules.main.clone()?;
            let (lo, hi) = m.elf.load_range();
            if a < lo || a >= hi {
                return None;
            }
            let n = m.name();
            (m, 0, n)
        }
        None => return None,
    };
    let la = a.wrapping_sub(bias);
    match m.index.function_at(&m.elf, la) {
        Some(h) => {
            let off = la.wrapping_sub(h.low);
            Some(if off == 0 { h.name } else { format!("{}+{off:#x}", h.name) })
        }
        None => Some(format!("{name}+{la:#x}")),
    }
}

/// Decodes the instruction at `bytes[off..]` (located at `addr`) with ldb-disasm.
pub fn insn_text(s: &Session, bytes: &[u8], off: usize, addr: u64) -> InsnText {
    let Ok(d) = ldb_disasm::decode(bytes, off, addr) else {
        return InsnText { len: 1, text: None, flow: "bad", target: None };
    };
    let (flow, target) = crate::commands::flow_text(ldb_x86::flow(d.insn, addr));
    if !d.known {
        return InsnText { len: d.insn.len, text: None, flow, target };
    }
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let (n, _) = ldb_disasm::write_text(d, &mut buf);
    let raw = String::from_utf8_lossy(&buf[..n]);
    let mut text = raw.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    // The address a branch or a RIP-relative operand names (the text ends with it).
    let named = d.ops[..(d.nops as usize).min(4)]
        .iter()
        .find(|o| o.kind == ldb_disasm::operand::OK_TARGET || o.kind == ldb_disasm::operand::OK_MEM && matches!(o.base_cls, ldb_disasm::regs::RC_RIP | ldb_disasm::regs::RC_EIP))
        .map(|o| o.value);
    if let Some(sym) = named.and_then(|a| sym_text(s, a)) {
        text.push_str(&format!(" <{sym}>"));
    }
    InsnText { len: d.insn.len, text: Some(text), flow, target }
}

/// Start addresses of the instructions before `pc`, decoded forward from the start of
/// its function when that is near (within 4 KiB), else from the farthest nearby address
/// (up to 64 bytes back) that decodes onto `pc`. `read(a, n)` gives up to `n` code bytes
/// at `a`.
pub fn before_pc(s: &Session, read: &mut dyn FnMut(u64, usize) -> Vec<u8>, pc: u64) -> Vec<u64> {
    let fstart = s.modules.find(pc).and_then(|l| {
        let la = pc.wrapping_sub(l.bias);
        l.module.index.function_at(&l.module.elf, la).filter(|h| !h.data).map(|h| h.low.wrapping_add(l.bias))
    });
    if let Some(f) = fstart.filter(|f| *f <= pc && pc - *f <= 4096) {
        let bytes = read(f, (pc - f) as usize + 16);
        if let Some(b) = boundaries(&bytes, f, pc) {
            return b;
        }
    }
    if fstart == Some(pc) {
        return Vec::new();
    }
    let lo = pc.saturating_sub(64);
    let bytes = read(lo, 64 + 16);
    for d in (1..=64u64).rev() {
        let st = pc - d;
        if st < lo || ((st - lo) as usize) > bytes.len() {
            continue;
        }
        if let Some(b) = boundaries(&bytes[(st - lo) as usize..], st, pc) {
            return b;
        }
    }
    Vec::new()
}

/// The start of the instruction that holds `addr`, found by decoding from the start of its
/// function (`addr` itself when it starts one, or when its function is not known).
pub fn insn_start(s: &Session, read: &mut dyn FnMut(u64, usize) -> Vec<u8>, addr: u64) -> u64 {
    let fstart = match s.modules.find(addr) {
        Some(l) => {
            let la = addr.wrapping_sub(l.bias);
            l.module.index.function_at(&l.module.elf, la).filter(|h| !h.data).map(|h| h.low.wrapping_add(l.bias))
        }
        // Not started: the program's own link-time addresses.
        None if s.modules.loaded.is_empty() => s.modules.main.as_ref().and_then(|m| m.index.function_at(&m.elf, addr).filter(|h| !h.data).map(|h| h.low)),
        None => None,
    };
    let Some(f) = fstart.filter(|f| *f < addr && addr - *f <= 1 << 16) else { return addr };
    let bytes = read(f, (addr - f) as usize + 16);
    let mut off = 0usize;
    let mut last = f;
    loop {
        let here = f + off as u64;
        if here == addr {
            return addr;
        }
        if here > addr {
            return last;
        }
        last = here;
        match ldb_x86::decode(&bytes, off) {
            Ok(x) if x.len > 0 => off += x.len,
            _ => return addr,
        }
    }
}

/// Instruction start addresses from `start`, decoding `bytes` (read at `start`) up to `pc`.
pub fn boundaries(bytes: &[u8], start: u64, pc: u64) -> Option<Vec<u64>> {
    let mut v = Vec::new();
    let mut off = 0usize;
    while start + (off as u64) < pc {
        v.push(start + off as u64);
        let x = ldb_x86::decode(bytes, off).ok()?;
        off += x.len;
    }
    (start + off as u64 == pc).then_some(v)
}

// ---------------------------------------------------------------------------
// Faults

/// The memory access that made an instruction fault.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub thread: String,
    pub insn: u64,
    /// `read`, `write`, `read-write`, `address`, `execute`, `unknown`; `None` when no
    /// operand was found.
    pub access: Option<&'static str>,
    pub operand: Option<String>,
    pub base: Option<String>,
    pub index: Option<String>,
    pub scale: u8,
    pub disp: i64,
    pub seg: Option<&'static str>,
    pub address: Option<u64>,
    pub kernel_addr: Option<u64>,
    /// Where `address` is (region, mapping, permissions), when mapped.
    pub ann: Option<Ann>,
    /// The faulting instruction (`insn_text`), when the pc holds one.
    pub insn_text: Option<String>,
}

impl Fault {
    pub fn canonical(&self) -> Option<bool> {
        self.address.map(canonical)
    }

    pub fn mapped(&self) -> Option<bool> {
        self.address.map(|_| self.ann.as_ref().is_some_and(|a| a.region.is_some()))
    }

    /// `read [rax+0x18] = 0xddddddddddddddf5 (not canonical)`.
    pub fn text(&self) -> String {
        let what = match (self.access, &self.operand) {
            (Some("execute"), _) => "execute".to_string(),
            (Some("unknown"), Some(o)) => format!("access {o}"),
            (Some(a), Some(o)) => format!("{a} {o}"),
            (None, _) | (_, None) => "memory access".to_string(),
        };
        let mut t = match self.address {
            Some(a) => {
                let where_ = if !canonical(a) {
                    "not canonical".to_string()
                } else {
                    match &self.ann {
                        Some(x) if x.region.is_some() => {
                            let m = x.map.clone().unwrap_or_default();
                            let m = if m.is_empty() { "anonymous mapping".to_string() } else { m };
                            format!("{m} {}", x.perms.clone().unwrap_or_default())
                        }
                        _ => "unmapped".to_string(),
                    }
                };
                format!("{what} = {a:#x} ({where_})")
            }
            None => what,
        };
        if let Some(k) = self.kernel_addr {
            let near = self.address.is_some_and(|a| k >= a && k - a < 64);
            if !near {
                t.push_str(&format!("; the kernel reported {k:#x}"));
            }
        }
        t
    }

    pub fn json(&self) -> Json {
        Json::obj()
            .with("thread", self.thread.as_str())
            .with("insn", addr(self.insn))
            .with("access", Json::from(self.access))
            .with("operand", Json::from(self.operand.clone()))
            .with("base", Json::from(self.base.clone()))
            .with("index", Json::from(self.index.clone()))
            .with("scale", self.scale as u64)
            .with("disp", signed_hex(self.disp))
            .with("seg", Json::from(self.seg))
            .with("address", Json::from(self.address.map(addr)))
            .with("canonical", Json::from(self.canonical()))
            .with("mapped", Json::from(self.mapped()))
            .with("region", Json::from(self.ann.as_ref().and_then(|a| a.region)))
            .with("kernel_addr", Json::from(self.kernel_addr.map(addr)))
            .with("text", self.text())
            .with("insn_text", Json::from(self.insn_text.clone()))
    }
}

fn mem_access_name(x: ldb_x86::Insn) -> &'static str {
    match ldb_x86::flow::mem_access(x) {
        ldb_x86::flow::MemAccess::Read => "read",
        ldb_x86::flow::MemAccess::Write => "write",
        ldb_x86::flow::MemAccess::ReadWrite => "read-write",
        ldb_x86::flow::MemAccess::AddressOnly => "address",
        ldb_x86::flow::MemAccess::None | ldb_x86::flow::MemAccess::Unknown => "unknown",
    }
}

/// The faulting access of a SIGSEGV or SIGBUS of `tid` at the current stop: the
/// instruction at the pc, decoded by ldb-x86, its memory operand evaluated with frame 0's
/// registers. `None` for other stops.
pub fn fault(s: &Session, mem: &mut dyn Mem, tid: Tid) -> Option<Fault> {
    let c = s.current.as_ref()?;
    let StopKind::Signal { info } = &c.kind else { return None };
    if !(info.sig == 11 || info.sig == 7) || c.tid != Some(tid) {
        return None;
    }
    let r = c.regs(tid)?;
    let pc = r.rip;
    let kernel_addr = info.fault_addr.filter(|_| info.code != 128);
    let mut f = Fault {
        thread: s.threads.name(tid),
        insn: pc,
        access: None,
        operand: None,
        base: None,
        index: None,
        scale: 1,
        disp: 0,
        seg: None,
        address: None,
        kernel_addr,
        ann: None,
        insn_text: None,
    };
    let mut ann = Annotator::new(s);
    let exec_ok = s.modules.mapping(pc).is_some_and(|m| m.exec);
    // Up to 15 bytes, fewer before an unreadable page.
    let bytes = (1..=15usize).rev().find_map(|n| mem.read(pc, n));
    let Some(bytes) = bytes.filter(|_| exec_ok) else {
        f.access = Some("execute");
        f.operand = None;
        f.address = Some(pc);
        f.ann = Some(ann.annotate(s, mem, pc));
        return Some(f);
    };
    f.insn_text = insn_text(s, &bytes, 0, pc).text;
    let Ok(d) = ldb_disasm::decode(&bytes, 0, pc) else { return Some(f) };
    let x = d.insn;
    // The memory operands ldb-disasm decoded (ModRM, string, absolute), with the address
    // each computes from frame 0's registers.
    let mems: Vec<(ldb_disasm::Operand, Option<u64>)> = if d.known {
        d.ops[..(d.nops as usize).min(4)].iter().filter(|o| o.kind == ldb_disasm::operand::OK_MEM).map(|o| (*o, operand_address(o, &r))).collect()
    } else {
        Vec::new()
    };
    // Several (movs, cmps): the one that cannot be accessed.
    let bad = |a: &Option<u64>| a.is_some_and(|a| !canonical(a) || s.modules.mapping(a).is_none());
    if let Some((o, a)) = mems.iter().find(|(_, a)| bad(a)).or(mems.first()) {
        f.scale = o.scale.max(1);
        f.disp = o.disp;
        f.seg = match o.seg {
            5 => Some("fs"),
            6 => Some("gs"),
            _ => None,
        };
        f.base = reg_name(o.base_cls, o.base);
        f.index = reg_name(o.index_cls, o.index);
        let mut buf = [0u8; 96];
        let (n, _) = ldb_disasm::put_operand_text(*o, &mut buf);
        f.operand = Some(String::from_utf8_lossy(&buf[..n]).into_owned());
        f.access = Some(match (x.map, x.opcode, f.base.as_deref()) {
            // String instructions: `movs`/`stos` write [rdi]; `movs`, `lods`, `cmps` and
            // `scas` read the other operands.
            (0, 0xA4 | 0xA5 | 0xAA | 0xAB, Some("rdi" | "edi")) => "write",
            (0, 0xA4..=0xA7 | 0xAC..=0xAF, _) => "read",
            _ => mem_access_name(x),
        });
        f.address = *a;
    } else if let Some((access, reg, disp, text)) = implicit_access(x, &r) {
        f.access = Some(access);
        f.base = Some(reg.to_string());
        f.disp = disp;
        f.operand = Some(text);
        let base = if reg == "rsp" { r.rsp } else if reg == "rsi" { r.rsi } else if reg == "rdi" { r.rdi } else { r.rbp };
        f.address = Some(base.wrapping_add(disp as u64));
    }
    if let Some(a) = f.address {
        f.ann = Some(ann.annotate(s, mem, a));
    }
    Some(f)
}

/// The name of register `n` of class `cls` (`RC_*`), `None` for no register.
fn reg_name(cls: u8, n: u8) -> Option<String> {
    if cls == ldb_disasm::regs::RC_NONE {
        return None;
    }
    let mut buf = [0u8; 16];
    let k = ldb_disasm::regs::put_reg(&mut buf, 0, cls, n).min(buf.len());
    Some(String::from_utf8_lossy(&buf[..k]).into_owned())
}

/// The address a memory operand computes from frame 0's registers (with the FS or GS
/// base); `None` when a register is not known here (APX r16-r31, a vector index).
fn operand_address(o: &ldb_disasm::Operand, r: &UserRegs) -> Option<u64> {
    use ldb_disasm::regs::*;
    let reg = |cls: u8, n: u8| -> Option<u64> {
        match cls {
            RC_NONE | RC_RIZ | RC_EIZ => Some(0),
            RC_GPR64 if n < 16 => gpr(r, n),
            RC_GPR32 if n < 16 => gpr(r, n).map(|v| v & 0xffff_ffff),
            _ => None,
        }
    };
    let mut ea = match o.base_cls {
        // RIP-relative (and absolute `moffs`): ldb-disasm computed the address.
        RC_RIP | RC_EIP => o.value,
        RC_NONE if o.index_cls == RC_NONE => o.disp as u64,
        _ => reg(o.base_cls, o.base)?.wrapping_add(reg(o.index_cls, o.index)?.wrapping_mul(o.scale.max(1) as u64)).wrapping_add(o.disp as u64),
    };
    if matches!(o.base_cls, RC_GPR32 | RC_EIP) || matches!(o.index_cls, RC_GPR32 | RC_EIZ) {
        ea &= 0xffff_ffff;
    }
    match o.seg {
        5 => ea = ea.wrapping_add(r.fs_base),
        6 => ea = ea.wrapping_add(r.gs_base),
        _ => {}
    }
    Some(ea)
}

/// Stack and string instructions that access memory without a ModRM operand.
fn implicit_access(x: ldb_x86::Insn, r: &UserRegs) -> Option<(&'static str, &'static str, i64, String)> {
    let legacy = matches!(x.encoding, ldb_x86::Encoding::Legacy | ldb_x86::Encoding::Rex2) && x.map == 0;
    if !legacy {
        return None;
    }
    let push = ("write", "rsp", -8i64, "[rsp-0x8]".to_string());
    let pop = ("read", "rsp", 0i64, "[rsp]".to_string());
    match x.opcode {
        0x50..=0x57 | 0x68 | 0x6A | 0x9C | 0xE8 => Some(push),
        0x58..=0x5F | 0x9D | 0xC2 | 0xC3 => Some(pop),
        0xFF if x.modrm >> 6 == 3 && matches!(x.modrm_reg(), 2 | 6) => Some(push),
        0xC9 => Some(("read", "rbp", 0, "[rbp]".to_string())),
        0xAA | 0xAB => Some(("write", "rdi", 0, "[rdi]".to_string())),
        0xAC | 0xAD => Some(("read", "rsi", 0, "[rsi]".to_string())),
        // movs and cmps read [rsi] (and [rdi]): name the operand that cannot be accessed.
        0xA4..=0xA7 => {
            if canonical(r.rsi) || !canonical(r.rdi) {
                Some(("read", "rsi", 0, "[rsi]".to_string()))
            } else {
                Some((if x.opcode <= 0xA5 { "write" } else { "read" }, "rdi", 0, "[rdi]".to_string()))
            }
        }
        0xAE | 0xAF => Some(("read", "rdi", 0, "[rdi]".to_string())),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// System calls

/// A thread stopped inside a system call.
#[derive(Clone, Debug, PartialEq)]
pub struct Syscall {
    pub nr: u64,
    pub name: Option<&'static str>,
    pub args: Vec<String>,
    pub raw: [u64; 6],
    pub rax: u64,
}

impl Syscall {
    pub fn text(&self) -> String {
        match self.name {
            Some(n) => format!("{n}({})", self.args.join(", ")),
            None => format!("syscall {}({})", self.nr, self.args.join(", ")),
        }
    }

    pub fn json(&self) -> Json {
        Json::obj()
            .with("nr", self.nr)
            .with("name", Json::from(self.name))
            .with("args", self.args.clone())
            .with("raw", self.raw.iter().map(|v| addr(*v)).collect::<Vec<_>>())
            .with("rax", addr(self.rax))
            .with("text", self.text())
    }
}

/// (number, name, argument count) of common system calls (x86-64).
const SYSCALLS: &[(u64, &str, usize)] = &[
    (0, "read", 3), (1, "write", 3), (2, "open", 3), (3, "close", 1), (4, "stat", 2), (5, "fstat", 2), (7, "poll", 3), (8, "lseek", 3),
    (9, "mmap", 6), (10, "mprotect", 3), (11, "munmap", 2), (12, "brk", 1), (13, "rt_sigaction", 4), (14, "rt_sigprocmask", 4), (16, "ioctl", 3),
    (17, "pread64", 4), (18, "pwrite64", 4), (19, "readv", 3), (20, "writev", 3), (21, "access", 2), (22, "pipe", 1), (23, "select", 5),
    (24, "sched_yield", 0), (25, "mremap", 5), (32, "dup", 1), (33, "dup2", 2), (34, "pause", 0), (35, "nanosleep", 2), (39, "getpid", 0),
    (41, "socket", 3), (42, "connect", 3), (43, "accept", 3), (44, "sendto", 6), (45, "recvfrom", 6), (46, "sendmsg", 3), (47, "recvmsg", 3),
    (56, "clone", 5), (57, "fork", 0), (58, "vfork", 0), (59, "execve", 3), (60, "exit", 1), (61, "wait4", 4), (62, "kill", 2), (63, "uname", 1),
    (72, "fcntl", 3), (73, "flock", 2), (74, "fsync", 1), (78, "getdents", 3), (89, "readlink", 3), (96, "gettimeofday", 2), (101, "ptrace", 4),
    (128, "rt_sigtimedwait", 4), (130, "rt_sigsuspend", 2), (186, "gettid", 0), (200, "tkill", 2), (202, "futex", 6), (208, "io_getevents", 5),
    (217, "getdents64", 3), (228, "clock_gettime", 2), (230, "clock_nanosleep", 4), (231, "exit_group", 1), (232, "epoll_wait", 4),
    (233, "epoll_ctl", 4), (234, "tgkill", 3), (247, "waitid", 5), (257, "openat", 4), (270, "pselect6", 6), (271, "ppoll", 5),
    (281, "epoll_pwait", 6), (288, "accept4", 4), (299, "recvmmsg", 5), (307, "sendmmsg", 4), (318, "getrandom", 3), (426, "io_uring_enter", 6),
    (435, "clone3", 2), (441, "epoll_pwait2", 6), (449, "futex_waitv", 5),
];

/// The name of system call `nr`, if it is one of the common ones.
pub fn syscall_name(nr: u64) -> Option<&'static str> {
    SYSCALLS.iter().find(|x| x.0 == nr).map(|x| x.1)
}

fn int(v: u64) -> String {
    (v as u32 as i32).to_string()
}

fn timespec(mem: &mut dyn Mem, p: u64) -> String {
    if p == 0 {
        return "NULL".into();
    }
    match mem.read(p, 16) {
        Some(b) => {
            let s = i64::from_le_bytes(b[..8].try_into().unwrap());
            let ns = i64::from_le_bytes(b[8..16].try_into().unwrap());
            format!("{{tv_sec={s}, tv_nsec={ns}}}")
        }
        None => format!("{p:#x}"),
    }
}

fn pollfds(mem: &mut dyn Mem, p: u64, n: u64) -> String {
    if p == 0 {
        return "NULL".into();
    }
    let k = n.min(4) as usize;
    let Some(b) = mem.read(p, k * 8) else { return format!("{p:#x}") };
    let mut v = Vec::new();
    for i in 0..k {
        let fd = i32::from_le_bytes(b[i * 8..i * 8 + 4].try_into().unwrap());
        let ev = u16::from_le_bytes(b[i * 8 + 4..i * 8 + 6].try_into().unwrap());
        let names: Vec<&str> = [(1, "POLLIN"), (2, "POLLPRI"), (4, "POLLOUT"), (8, "POLLERR"), (16, "POLLHUP"), (0x2000, "POLLRDHUP")]
            .iter()
            .filter(|(bit, _)| ev & bit != 0)
            .map(|(_, n)| *n)
            .collect();
        v.push(format!("{{fd={fd}, events={}}}", if names.is_empty() { format!("{ev:#x}") } else { names.join("|") }));
    }
    if n as usize > k {
        v.push("...".into());
    }
    format!("[{}]", v.join(", "))
}

fn futex_op(op: u64) -> String {
    let cmd = op & 0x7f;
    let name = match cmd {
        0 => "FUTEX_WAIT",
        1 => "FUTEX_WAKE",
        2 => "FUTEX_FD",
        3 => "FUTEX_REQUEUE",
        4 => "FUTEX_CMP_REQUEUE",
        5 => "FUTEX_WAKE_OP",
        6 => "FUTEX_LOCK_PI",
        7 => "FUTEX_UNLOCK_PI",
        8 => "FUTEX_TRYLOCK_PI",
        9 => "FUTEX_WAIT_BITSET",
        10 => "FUTEX_WAKE_BITSET",
        11 => "FUTEX_WAIT_REQUEUE_PI",
        12 => "FUTEX_CMP_REQUEUE_PI",
        13 => "FUTEX_LOCK_PI2",
        _ => return format!("{op:#x}"),
    };
    let mut t = name.to_string();
    if op & 128 != 0 {
        t.push_str("_PRIVATE");
    }
    if op & 256 != 0 {
        t.push_str("|FUTEX_CLOCK_REALTIME");
    }
    t
}

fn clock_name(c: u64) -> String {
    match c {
        0 => "CLOCK_REALTIME".into(),
        1 => "CLOCK_MONOTONIC".into(),
        2 => "CLOCK_PROCESS_CPUTIME_ID".into(),
        3 => "CLOCK_THREAD_CPUTIME_ID".into(),
        4 => "CLOCK_MONOTONIC_RAW".into(),
        5 => "CLOCK_REALTIME_COARSE".into(),
        6 => "CLOCK_MONOTONIC_COARSE".into(),
        7 => "CLOCK_BOOTTIME".into(),
        _ => int(c),
    }
}

fn wait_options(o: u64) -> String {
    let names: Vec<&str> = [(1, "WNOHANG"), (2, "WUNTRACED"), (8, "WCONTINUED"), (0x2000_0000, "__WNOTHREAD"), (0x4000_0000, "__WALL"), (0x8000_0000, "__WCLONE")]
        .iter()
        .filter(|(b, _)| o & b != 0)
        .map(|(_, n)| *n)
        .collect();
    if names.is_empty() {
        "0".into()
    } else {
        names.join("|")
    }
}

/// The system call a thread is stopped in (`orig_rax >= 0`), with its arguments decoded
/// for the calls that matter for hangs.
pub fn syscall(s: &Session, mem: &mut dyn Mem, r: &UserRegs) -> Option<Syscall> {
    if (r.orig_rax as i64) < 0 {
        return None;
    }
    let nr = r.orig_rax;
    let raw = [r.rdi, r.rsi, r.rdx, r.r10, r.r8, r.r9];
    let name = syscall_name(nr);
    let p = |v: u64| ptr_text(s, v);
    let args: Vec<String> = match name {
        Some("futex") => {
            let cmd = raw[1] & 0x7f;
            let mut a = vec![p(raw[0]), futex_op(raw[1]), int(raw[2])];
            match cmd {
                0 | 9 | 11 => a.push(timespec(mem, raw[3])),
                3 | 4 | 12 => {
                    a.push(int(raw[3]));
                    a.push(p(raw[4]));
                }
                _ => {}
            }
            if cmd == 9 || cmd == 10 {
                a.push(format!("{:#x}", raw[5]));
            }
            a
        }
        Some("read") | Some("write") => vec![int(raw[0]), p(raw[1]), raw[2].to_string()],
        Some("poll") => vec![pollfds(mem, raw[0], raw[1]), raw[1].to_string(), int(raw[2])],
        Some("ppoll") => vec![pollfds(mem, raw[0], raw[1]), raw[1].to_string(), timespec(mem, raw[2]), p(raw[3]), raw[4].to_string()],
        Some("nanosleep") => vec![timespec(mem, raw[0]), p(raw[1])],
        Some("clock_nanosleep") => vec![clock_name(raw[0]), if raw[1] & 1 != 0 { "TIMER_ABSTIME".into() } else { "0".into() }, timespec(mem, raw[2]), p(raw[3])],
        Some("wait4") => vec![int(raw[0]), p(raw[1]), wait_options(raw[2]), p(raw[3])],
        Some("epoll_wait") => vec![int(raw[0]), p(raw[1]), int(raw[2]), int(raw[3])],
        Some("epoll_pwait") => vec![int(raw[0]), p(raw[1]), int(raw[2]), int(raw[3]), p(raw[4]), raw[5].to_string()],
        Some(_) => {
            let n = SYSCALLS.iter().find(|x| x.0 == nr).map(|x| x.2).unwrap_or(6);
            raw[..n].iter().map(|v| format!("{v:#x}")).collect()
        }
        None => raw.iter().map(|v| format!("{v:#x}")).collect(),
    };
    Some(Syscall { nr, name, args, raw, rax: r.rax })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_halves() {
        assert!(canonical(0));
        assert!(canonical(0x7fff_ffff_ffff));
        assert!(!canonical(0x8000_0000_0000));
        assert!(canonical(0xffff_8000_0000_0000));
        assert!(!canonical(0xdddd_dddd_dddd_dddd));
    }

    #[test]
    fn strings_need_four_printable_bytes_and_a_nul() {
        assert_eq!(c_string(b"bolts\0xyz"), Some("bolts".into()));
        assert_eq!(c_string(b"abc\0"), None);
        assert_eq!(c_string(b"abcd\x01"), None);
        let long = [b'a'; 80];
        assert_eq!(c_string(&long).unwrap().len(), MAX_STR + 3);
    }

    #[test]
    fn futex_ops_are_named() {
        assert_eq!(futex_op(0x80), "FUTEX_WAIT_PRIVATE");
        assert_eq!(futex_op(0x189), "FUTEX_WAIT_BITSET_PRIVATE|FUTEX_CLOCK_REALTIME");
        assert_eq!(futex_op(1), "FUTEX_WAKE");
    }

    #[test]
    fn fault_text_forms() {
        let f = Fault {
            thread: "t1".into(),
            insn: 0x401420,
            access: Some("read"),
            operand: Some("[rax+0x18]".into()),
            base: Some("rax".into()),
            index: None,
            scale: 1,
            disp: 0x18,
            seg: None,
            address: Some(0xdddd_dddd_dddd_ddf5),
            kernel_addr: None,
            ann: Some(Ann { note: Some("not canonical"), ..Default::default() }),
            insn_text: None,
        };
        assert_eq!(f.text(), "read [rax+0x18] = 0xddddddddddddddf5 (not canonical)");
        let g = Fault { address: Some(0x18), ann: Some(Ann::default()), kernel_addr: Some(0x18), ..f.clone() };
        assert_eq!(g.text(), "read [rax+0x18] = 0x18 (unmapped)");
        assert_eq!(g.json().get("mapped"), Some(&Json::Bool(false)));
    }
}
