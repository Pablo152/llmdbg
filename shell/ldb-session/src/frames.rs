//! Backtraces: drives ldb-unwind's request/reply state machine against the stopped
//! process (memory through a page cache over ldb-target, unwind sections from the module's
//! ELF file), then expands each physical frame into its inlined frames.

use crate::json::{addr, Json};
use crate::modules::{ModuleSet, Symbolized};
use ldb_cfi::UnwindContext;
use ldb_target::{Regs as UserRegs, Target};
use ldb_unwind::x86_64::*;
use ldb_unwind::{step, Frame, Outcome, Regs, Reply, Request, SectionInfo, Sections, State, Stop, Strategy};
use std::collections::HashMap;

/// Steps allowed for one frame (a CFI expression could loop).
const STEP_FUEL: usize = 100_000;
const PAGE: u64 = 4096;

/// Process memory, read through a page cache valid while the process is stopped.
pub trait Mem {
    fn read(&mut self, addr: u64, len: usize) -> Option<Vec<u8>>;
}

pub struct LiveMem<'a> {
    target: &'a Target,
    pages: HashMap<u64, Option<Vec<u8>>>,
}

impl<'a> LiveMem<'a> {
    pub fn new(target: &'a Target) -> LiveMem<'a> {
        LiveMem { target, pages: HashMap::new() }
    }

    fn page(&mut self, p: u64) -> Option<&Vec<u8>> {
        if !self.pages.contains_key(&p) {
            let v = match self.target.read_memory(p, PAGE as usize) {
                Ok(m) if m.is_complete() => Some(m.data),
                _ => None,
            };
            self.pages.insert(p, v);
        }
        self.pages.get(&p).and_then(|v| v.as_ref())
    }
}

impl Mem for LiveMem<'_> {
    fn read(&mut self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let mut a = addr;
        let end = addr.checked_add(len as u64)?;
        while a < end {
            let p = a & !(PAGE - 1);
            let off = (a - p) as usize;
            let n = ((PAGE - (a - p)) as usize).min((end - a) as usize);
            let pg = self.page(p)?;
            out.extend_from_slice(&pg[off..off + n]);
            a += n as u64;
        }
        Some(out)
    }
}

/// A physical frame.
#[derive(Clone, Copy, Debug)]
pub struct PhysFrame {
    pub regs: Regs,
    pub strategy: Strategy,
    /// The pc is not a return address (frame 0, or interrupted by a signal).
    pub pc_exact: bool,
    /// The frame's CFA, when the step that unwound it computed one.
    pub cfa: Option<u64>,
}

impl PhysFrame {
    pub fn pc(&self) -> u64 {
        self.regs.pc().unwrap_or(0)
    }
    pub fn lookup_pc(&self) -> u64 {
        if self.pc_exact {
            self.pc()
        } else {
            self.pc().wrapping_sub(1)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unwound {
    pub frames: Vec<PhysFrame>,
    /// Why the unwind ended.
    pub end: String,
    /// It ended at the frame limit.
    pub limited: bool,
}

pub fn regs_from_user(r: &UserRegs) -> Regs {
    let vals = [
        (RAX, r.rax),
        (RDX, r.rdx),
        (RCX, r.rcx),
        (RBX, r.rbx),
        (RSI, r.rsi),
        (RDI, r.rdi),
        (RBP, r.rbp),
        (RSP, r.rsp),
        (R8, r.r8),
        (R9, r.r9),
        (R10, r.r10),
        (R11, r.r11),
        (R12, r.r12),
        (R13, r.r13),
        (R14, r.r14),
        (R15, r.r15),
        (RIP, r.rip),
    ];
    let mut x = Regs::empty();
    for (k, v) in vals {
        x = x.with(k, v);
    }
    x
}

pub const REG_NAMES: [&str; 17] =
    ["rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip"];

/// Section info and bytes for the module containing `pc`.
fn sections_for(mods: &ModuleSet, pc: u64) -> Option<(SectionInfo, usize)> {
    let i = mods.loaded.iter().position(|l| l.lo <= pc && pc < l.hi)?;
    let l = &mods.loaded[i];
    let e = &l.module.elf;
    let b = l.bias;
    let fstart = l.module.index.function_start_in(Some(e), pc.wrapping_sub(b));
    let got = e.sec_addr(".got.plt").or_else(|| e.sec_addr(".got"));
    let info = SectionInfo {
        eh_frame_hdr_addr: e.sec_addr(".eh_frame_hdr").unwrap_or(0).wrapping_add(b),
        eh_frame_addr: e.sec_addr(".eh_frame").unwrap_or(0).wrapping_add(b),
        has_text_base: e.sec_addr(".text").is_some(),
        text_base: e.sec_addr(".text").unwrap_or(0).wrapping_add(b),
        has_data_base: got.is_some(),
        data_base: got.unwrap_or(0).wrapping_add(b),
        load_bias: b,
        has_function_start: fstart.is_some(),
        function_start: fstart.unwrap_or(0).wrapping_add(b),
    };
    Some((info, i))
}

fn stop_text(s: Stop) -> String {
    match s {
        Stop::Outermost => "outermost frame".into(),
        Stop::PcZero => "return address is 0 (outermost)".into(),
        Stop::CfaNotIncreasing => "stack does not grow up (corrupt stack or loop)".into(),
        Stop::MemoryUnreadable(a) => format!("unreadable stack memory at {a:#x}"),
        Stop::RegisterUnknown(r) => format!("register {} unknown", REG_NAMES.get(r as usize).unwrap_or(&"?")),
        Stop::NoStrategy => "no unwind information and no heuristic applies".into(),
        Stop::BadCfi(e) => format!("malformed call-frame information ({e:?})"),
        Stop::BadExpression(e) => format!("CFA expression failed ({e:?})"),
    }
}

/// Unwinds from a thread's registers, at most `max` frames.
pub fn unwind(mem: &mut dyn Mem, mods: &ModuleSet, regs: &UserRegs, max: usize) -> Unwound {
    let mut ctx = Box::new(UnwindContext::new());
    let mut frames = vec![PhysFrame { regs: regs_from_user(regs), strategy: Strategy::Context, pc_exact: true, cfa: None }];
    let mut cur = Frame::innermost(regs_from_user(regs));
    loop {
        if frames.len() >= max {
            return Unwound { frames, end: format!("stopped at the frame limit ({max}); raise it with --max"), limited: true };
        }
        let mut st = State::new(cur);
        let mut reply = Reply::None;
        let mut module: Option<usize> = None;
        let mut outcome = None;
        for _ in 0..STEP_FUEL {
            let secs = match module {
                Some(i) => {
                    let e = &mods.loaded[i].module.elf;
                    Sections { eh_frame_hdr: e.sec(".eh_frame_hdr"), eh_frame: e.sec(".eh_frame"), debug_frame: e.sec(".debug_frame") }
                }
                None => Sections::none(),
            };
            match step(secs, st, reply, &mut ctx) {
                Err(e) => {
                    outcome = Some(Err(format!("unwinder error {e:?}")));
                    break;
                }
                Ok(Outcome::Continue(s)) => {
                    st = s;
                    reply = Reply::None;
                }
                Ok(Outcome::Need(s, req)) => {
                    st = s;
                    reply = match req {
                        Request::Sections { pc } => match sections_for(mods, pc) {
                            Some((info, i)) => {
                                module = Some(i);
                                Reply::Sections(info)
                            }
                            None => Reply::NoSections,
                        },
                        Request::Memory { addr, size } => match mem.read(addr, size as usize) {
                            Some(b) => {
                                let mut v = [0u8; 8];
                                v[..b.len()].copy_from_slice(&b);
                                Reply::Memory(u64::from_le_bytes(v))
                            }
                            None => Reply::Unreadable,
                        },
                        Request::Code { addr } => match mem.read(addr, CODE_WINDOW) {
                            Some(b) => {
                                let mut c = [0u8; CODE_WINDOW];
                                c.copy_from_slice(&b);
                                Reply::Code(c)
                            }
                            None => Reply::Unreadable,
                        },
                        Request::Expr(_) => Reply::Unreadable,
                    };
                }
                Ok(Outcome::Done(f)) => {
                    outcome = Some(Ok(Some((f, st.cfa()))));
                    break;
                }
                Ok(Outcome::Stop(why)) => {
                    let cfa = if st.cfa() != 0 { Some(st.cfa()) } else { None };
                    if let Some(last) = frames.last_mut() {
                        if last.cfa.is_none() {
                            last.cfa = cfa;
                        }
                    }
                    outcome = Some(Err(stop_text(why)));
                    break;
                }
            }
        }
        match outcome {
            Some(Ok(Some((f, _)))) => {
                if let Some(last) = frames.last_mut() {
                    last.cfa = Some(f.callee_cfa);
                }
                frames.push(PhysFrame { regs: f.regs, strategy: f.strategy, pc_exact: f.pc_exact, cfa: None });
                cur = f;
            }
            Some(Ok(None)) => unreachable!(),
            Some(Err(why)) => return Unwound { frames, end: why, limited: false },
            None => return Unwound { frames, end: "unwind step did not finish".into(), limited: false },
        }
    }
}

/// A frame as shown: a physical frame, or one inlined call level inside one.
#[derive(Clone, Debug)]
pub struct DisplayFrame {
    pub idx: usize,
    pub phys: usize,
    pub pc: u64,
    /// This level is an inlined call (not a real frame).
    pub inlined: bool,
    pub func: Option<String>,
    /// `func+0x..` when only an ELF symbol is known.
    pub func_text: String,
    pub file: Option<String>,
    pub path: Option<String>,
    pub line: Option<u64>,
    pub module: Option<String>,
    pub strategy: Strategy,
    pub cfa: Option<u64>,
    pub sp: Option<u64>,
}

impl DisplayFrame {
    pub fn location(&self) -> String {
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{f}:{l}"),
            _ => self.module.clone().unwrap_or_else(|| "??".into()),
        }
    }

    /// Identity for recursion detection: same function at the same pc and line.
    pub fn key(&self) -> (u64, Option<String>, Option<u64>, bool) {
        (self.pc, self.func.clone(), self.line, self.inlined)
    }

    pub fn strategy_text(&self) -> Option<&'static str> {
        match self.strategy {
            Strategy::FramePointer => Some("frame-pointer heuristic"),
            Strategy::ReturnAddressAtSp => Some("return-address-at-sp heuristic"),
            Strategy::EntryPoint => Some("function entry"),
            _ => None,
        }
    }

    pub fn strategy_name(&self) -> &'static str {
        match self.strategy {
            Strategy::Context => "context",
            Strategy::CfiEhFrame => "eh_frame",
            Strategy::CfiDebugFrame => "debug_frame",
            Strategy::FramePointer => "frame_pointer",
            Strategy::EntryPoint => "entry_point",
            Strategy::ReturnAddressAtSp => "ra_at_sp",
        }
    }

    pub fn json(&self, id: &str, full: bool) -> Json {
        let mut j = Json::obj()
            .with("id", id)
            .with("pc", addr(self.pc))
            .with("func", self.func_text.as_str())
            .with_opt("file", self.file.clone())
            .with_opt("line", self.line)
            .with_opt("module", self.module.clone());
        if self.inlined {
            j.set("inlined", true);
        }
        if self.strategy.is_heuristic() || full {
            j.set("unwind", self.strategy_name());
        }
        if full {
            j.set("path", Json::from(self.path.clone()));
            j.set("cfa", Json::from(self.cfa.map(addr)));
            j.set("sp", Json::from(self.sp.map(addr)));
            j.set("phys", self.phys);
        }
        j
    }

    pub fn text(&self, id: &str, full: bool) -> String {
        self.text_args(id, full, None)
    }

    /// The frame line, with the arguments after the function name when given.
    pub fn text_args(&self, id: &str, full: bool, args: Option<&str>) -> String {
        let mut s = format!("{id} {:#x} {}", self.pc, self.func_text);
        if let Some(a) = args {
            s.push_str(&format!("({a})"));
        }
        if self.inlined {
            s.push_str(" [inlined]");
        }
        s.push_str(&format!(" ({})", self.location()));
        if let Some(t) = self.strategy_text() {
            if self.strategy.is_heuristic() || full {
                s.push_str(&format!(" [{t}]"));
            }
        }
        if full {
            if let Some(p) = &self.path {
                s.push_str(&format!(" path={p}"));
            }
            if let Some(m) = &self.module {
                s.push_str(&format!(" module={m}"));
            }
            if let Some(c) = self.cfa {
                s.push_str(&format!(" cfa={c:#x}"));
            }
            if let Some(sp) = self.sp {
                s.push_str(&format!(" sp={sp:#x}"));
            }
            s.push_str(&format!(" unwind={}", self.strategy_name()));
        }
        s
    }
}

/// Expands physical frames into display frames (inlined calls first, innermost first).
///
/// As gdb does, at the stop pc (frame 0) an inlined call whose code starts exactly there is
/// not shown as entered yet: the frame is its caller, at the call site. `keep` names
/// functions not to skip that way (a breakpoint was set on them).
pub fn display_frames(mods: &ModuleSet, phys: &[PhysFrame], keep: &[String]) -> Vec<DisplayFrame> {
    let mut out = Vec::new();
    let mut cache: HashMap<u64, Symbolized> = HashMap::new();
    for (pi, f) in phys.iter().enumerate() {
        let pc = f.pc();
        let lookup = f.lookup_pc();
        let s = cache.entry(lookup).or_insert_with(|| mods.symbolize(lookup)).clone();
        let sp = f.regs.sp();
        let mk = |inlined: bool, func: Option<String>, func_text: String, file: Option<String>, path: Option<String>, line: Option<u64>| DisplayFrame {
            idx: 0,
            phys: pi,
            pc,
            inlined,
            func,
            func_text,
            file,
            path,
            line,
            module: s.module.clone(),
            strategy: f.strategy,
            cfa: f.cfa,
            sp,
        };
        if s.chain.len() > 1 {
            // Level 0 runs at the line-table row; each outer level at the call site of the
            // level inside it.
            let mut loc = s.line.clone();
            let mut skip = 0;
            if pi == 0 && f.pc_exact {
                while skip + 1 < s.chain.len() {
                    let l = &s.chain[skip];
                    let kept = keep.iter().any(|k| *k == l.name || l.name.ends_with(&format!("::{k}")));
                    if !l.inlined || Some(l.low) != s.link_addr || kept {
                        break;
                    }
                    loc = l.call.clone();
                    skip += 1;
                }
            }
            for lvl in &s.chain[skip..] {
                let (file, path, line) = match &loc {
                    Some(l) => (Some(l.file.clone()), Some(l.path.clone()), Some(l.line)),
                    None => (None, None, None),
                };
                out.push(mk(lvl.inlined, Some(lvl.name.clone()), lvl.name.clone(), file, path, line));
                loc = lvl.call.clone();
            }
        } else {
            let (file, path, line) = match &s.line {
                Some(l) => (Some(l.file.clone()), Some(l.path.clone()), Some(l.line)),
                None => (None, None, None),
            };
            let name = s.chain.first().map(|c| c.name.clone()).or_else(|| s.func.clone());
            let text = name.clone().unwrap_or_else(|| "??".into());
            out.push(mk(false, name, text, file, path, line));
        }
    }
    for (i, d) in out.iter_mut().enumerate() {
        d.idx = i;
    }
    out
}

/// A run of repeated frames: `[start, start + len)` repeats the `period` frames before
/// `start` (`count` more times).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub start: usize,
    pub len: usize,
    pub period: usize,
}

/// Finds recursion: blocks of 1 to 4 frames repeated at least 3 times in a row. The first
/// occurrence stays visible; the repetitions are the `Repeat`.
pub fn find_repeats(frames: &[DisplayFrame]) -> Vec<Repeat> {
    let keys: Vec<_> = frames.iter().map(|f| f.key()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        let mut best: Option<(usize, usize)> = None; // (period, repeated frames after the first block)
        for p in 1..=4 {
            if i + 2 * p > keys.len() {
                break;
            }
            let mut j = i + p;
            while j + p <= keys.len() && keys[j..j + p] == keys[i..i + p] {
                j += p;
            }
            let rep = j - (i + p);
            // Worth a marker line only for at least 3 repetitions and 4 frames.
            if rep >= 2 * p && rep >= 3 && best.is_none_or(|(_, r)| rep > r) {
                best = Some((p, rep));
            }
        }
        match best {
            Some((p, rep)) => {
                out.push(Repeat { start: i + p, len: rep, period: p });
                i += p + rep;
            }
            None => i += 1,
        }
    }
    out
}
