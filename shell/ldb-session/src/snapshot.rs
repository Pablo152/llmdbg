//! The viewer's snapshot of one stop (PRD F-82; schema in `docs/viz-protocol.md`,
//! section 5): threads, frames, registers per frame, register changes, the faulting
//! operand, stack words, code around the pc, source lines and variables, bounded.
//!
//! It reuses what `bt`, `regs`, `mem`, `disas`, `frame` and `locals` use (the cached
//! backtraces, `vars`, ldb-x86), producing data instead of text, and only reads the
//! stopped process. `cancelled` is polled between steps: when it says so the build stops
//! and nothing is published.

use crate::frames::{LiveMem, Mem, REG_NAMES};
use crate::inspect::{self, Annotator};
use crate::json::{addr, Json};
use crate::observe::StopRegs;
use crate::session::{reg_value, Bt, Session};
use ldb_target::{Regs as UserRegs, Target, Tid};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub const MAX_THREADS: usize = 1024;
pub const FOCUS_FRAMES: usize = 64;
pub const OTHER_FRAMES: usize = 8;
pub const FRAME_THREADS: usize = 64;
pub const DETAIL_THREADS: usize = 8;
pub const STACK_WORDS: usize = 32;
pub const INSNS: usize = 24;
pub const INSNS_BEFORE: usize = 8;
pub const SOURCE_LINES: usize = 15;
pub const VAR_BYTES: usize = 2048;
pub const VARS_PER_FRAME: usize = 64;
pub const ARG_BYTES: usize = 160;
/// Frames of a detailed thread whose arguments are shown in the frame list.
const ARG_FRAMES: usize = 16;
/// Frames of the focus thread whose variables are included.
const VAR_FRAMES: usize = 8;
const SOURCE_CHARS: usize = 200;

/// The register list of a snapshot, in order.
pub const SNAP_REGS: [&str; 21] =
    ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip", "eflags", "fs_base", "gs_base", "orig_rax"];

/// How frame 0 of `tid` is named at the current stop (the backtrace's rule).
pub fn frame0_where(s: &Session, tid: Tid) -> Option<String> {
    let pc = s.current.as_ref()?.regs(tid)?.rip;
    Some(s.describe_stop_pc(pc))
}

/// The faulting operand of `tid` at the current stop, as JSON.
pub fn fault_json(s: &Session, t: &Target, tid: Tid) -> Option<Json> {
    let mut mem = LiveMem::new(t);
    inspect::fault(s, &mut mem, tid).map(|f| f.json())
}

fn handle_char(c: u8) -> bool {
    c.is_ascii_hexdigit() || matches!(c, b'x' | b'i' | b't' | b'a' | b'g' | b'u' | b's' | b'r' | b'@' | b'*' | b'/' | b'.')
}

/// Removes ldb-fmt's elision handles (`#H`) from a rendered value: the viewer cannot ask
/// for the elided part (decision V2), and registering session handles would change what
/// the agent sees.
pub fn strip_handles(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        if b[i] == b'#' {
            let mut j = i + 1;
            while j < b.len() && handle_char(b[j]) {
                j += 1;
            }
            let mut k = j;
            while k > i + 1 && b[k - 1] == b'.' {
                k -= 1;
            }
            let tok = &text[i + 1..k];
            if !tok.is_empty() && ldb_fmt::handle::parse(tok.as_bytes()).is_ok() {
                out.push_str(&text[last..i]);
                last = k;
                i = k;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[last..]);
    out
}

fn eflags_names(v: u64) -> String {
    let bits = [(0, "CF"), (2, "PF"), (4, "AF"), (6, "ZF"), (7, "SF"), (8, "TF"), (9, "IF"), (10, "DF"), (11, "OF")];
    bits.iter().filter(|(b, _)| v >> b & 1 == 1).map(|(_, n)| *n).collect::<Vec<_>>().join(" ")
}

/// DWARF register number of a snapshot register (the unwinder's numbering).
fn dwarf_reg(name: &str) -> Option<u64> {
    REG_NAMES.iter().position(|n| *n == name).map(|i| i as u64)
}

struct Ctx<'a> {
    t: &'a Target,
    mem: LiveMem<'a>,
    ann: Annotator,
    files: HashMap<String, Option<Arc<Vec<String>>>>,
}

impl Ctx<'_> {
    fn annotate(&mut self, s: &Session, v: u64) -> Json {
        self.ann.annotate(s, &mut self.mem, v).json()
    }
}

/// Builds the snapshot of the current stop. `None` when cancelled or when there is no
/// live stop.
pub fn build(s: &mut Session, t: &Target, run: u32, prev: Option<&StopRegs>, cancelled: &dyn Fn() -> bool) -> Option<Json> {
    let started = Instant::now();
    let c = s.current.clone()?;
    if c.kind.is_exit() {
        return None;
    }
    let names: Vec<(Tid, String)> = c.threads.iter().map(|th| (th.tid, s.threads.name(th.tid))).collect();
    let focus = s.pick_thread(None).ok()?;
    let focus_name = s.threads.name(focus);
    let mut order: Vec<Tid> = vec![focus];
    order.extend(c.threads.iter().map(|th| th.tid).filter(|x| *x != focus));
    // Phase 1: backtraces (they need the session mutably, to cache them).
    let mut bts: Vec<(Tid, Arc<Bt>, usize)> = Vec::new();
    for (i, &tid) in order.iter().take(FRAME_THREADS).enumerate() {
        if cancelled() {
            return None;
        }
        let max = if i == 0 { FOCUS_FRAMES } else { OTHER_FRAMES };
        if c.regs(tid).is_none() {
            continue;
        }
        if let Ok(b) = s.bt(Some(t), tid, max) {
            bts.push((tid, b, max));
        }
    }
    let s: &Session = s;
    let detail: Vec<Tid> = order.iter().copied().take(DETAIL_THREADS).collect();
    let mut cx = Ctx { t, mem: LiveMem::new(t), ann: Annotator::new(s), files: HashMap::new() };
    let tname = |tid: Tid| names.iter().find(|x| x.0 == tid).map(|x| x.1.clone()).unwrap_or_else(|| s.threads.name(tid));
    let bt_of = |tid: Tid| bts.iter().find(|x| x.0 == tid).map(|x| (x.1.clone(), x.2));

    // Frames (and, for detailed threads, arguments).
    let mut frames = Json::obj();
    let mut frame_counts: HashMap<Tid, (usize, bool, String)> = HashMap::new();
    for (tid, bt, max) in &bts {
        let shown_main = crate::exec::shown_frames(bt);
        let n = bt.frames.len().min(*max);
        let more = bt.frames.len() > *max || bt.limited;
        frame_counts.insert(*tid, (n, more, bt.end.clone()));
        let detailed = detail.contains(tid);
        let mut list = Vec::new();
        for f in bt.frames.iter().take(n) {
            if cancelled() {
                return None;
            }
            let args = if detailed && f.idx < ARG_FRAMES {
                crate::vars::bt_args(s, t, *tid, f.idx, ARG_BYTES).map(|vs| vs.iter().map(|v| format!("{}={}", v.name, strip_handles(&v.value))).collect::<Vec<_>>().join(", "))
            } else {
                None
            };
            list.push(
                Json::obj()
                    .with("id", format!("f{}", f.idx))
                    .with("pc", addr(f.pc))
                    .with("fn", f.func_text.as_str())
                    .with("args", Json::from(args))
                    .with("file", Json::from(f.file.clone()))
                    .with("line", Json::from(f.line))
                    .with("path", Json::from(f.path.clone()))
                    .with("module", Json::from(f.module.clone()))
                    .with("inlined", f.inlined)
                    .with("phys", f.phys)
                    .with("unwind", f.strategy_name())
                    .with("cfa", Json::from(f.cfa.map(addr)))
                    .with("sp", Json::from(f.sp.map(addr)))
                    .with("below_main", f.idx >= shown_main),
            );
        }
        frames.set(&tname(*tid), Json::Arr(list));
    }

    // Registers: every frame of the focus thread, frame 0 of the other detailed threads.
    let mut regs = Json::obj();
    for &tid in &detail {
        let Some(r0) = c.regs(tid) else { continue };
        let tn = tname(tid);
        let Some((bt, max)) = bt_of(tid) else {
            regs.set(&format!("{tn}.f0"), frame0_regs(s, &mut cx, &r0));
            continue;
        };
        let n = if tid == focus { bt.frames.len().min(max) } else { 1 };
        let mut by_phys: HashMap<usize, Json> = HashMap::new();
        for f in bt.frames.iter().take(n) {
            if cancelled() {
                return None;
            }
            let list = match by_phys.get(&f.phys) {
                Some(l) => l.clone(),
                None => {
                    let l = if f.phys == 0 { frame0_regs(s, &mut cx, &r0) } else { caller_regs(s, &mut cx, &bt, f.phys, &r0) };
                    by_phys.insert(f.phys, l.clone());
                    l
                }
            };
            regs.set(&format!("{tn}.f{}", f.idx), list);
        }
        if bt.frames.is_empty() {
            regs.set(&format!("{tn}.f0"), frame0_regs(s, &mut cx, &r0));
        }
    }

    // Registers changed since the previous stop of this run.
    let changed = prev.map(|p| {
        let mut j = Json::obj();
        for th in &c.threads {
            let tn = tname(th.tid);
            let (Some(now), Some((_, before))) = (th.regs, p.regs.iter().find(|x| x.0 == tn)) else { continue };
            let diff: Vec<&str> = SNAP_REGS.iter().copied().filter(|n| reg_value(&now, n) != reg_value(before, n)).collect();
            j.set(&tn, diff);
        }
        j
    });

    if cancelled() {
        return None;
    }
    let fault = c.tid.and_then(|tid| inspect::fault(s, &mut cx.mem, tid)).map(|f| f.json());

    // Stack, code and source of each detailed thread.
    let mut stack = Json::obj();
    let mut code = Json::obj();
    let mut source = Json::obj();
    let mut selected: HashMap<Tid, Option<usize>> = HashMap::new();
    for &tid in &detail {
        if cancelled() {
            return None;
        }
        let Some(r0) = c.regs(tid) else { continue };
        let tn = tname(tid);
        let bt = bt_of(tid).map(|x| x.0);
        stack.set(&tn, stack_json(s, &mut cx, &r0, bt.as_deref()));
        if cancelled() {
            return None;
        }
        code.set(&tn, code_json(s, &mut cx, r0.rip));
        let sel = bt.as_ref().and_then(|b| b.frames.iter().take(if tid == focus { FOCUS_FRAMES } else { OTHER_FRAMES }).find(|f| f.line.is_some()).map(|f| f.idx));
        selected.insert(tid, sel);
        source.set(&tn, source_json(&mut cx, bt.as_deref(), sel));
    }

    // Variables: the selected frame of each detailed thread, the first frames of the focus.
    let mut vars = Json::obj();
    let mut want: Vec<(Tid, usize)> = Vec::new();
    for &tid in &detail {
        if let Some(Some(i)) = selected.get(&tid) {
            want.push((tid, *i));
        }
    }
    if let Some((bt, max)) = bt_of(focus) {
        let shown_main = crate::exec::shown_frames(&bt);
        for f in bt.frames.iter().take(max.min(VAR_FRAMES).min(shown_main)) {
            if !want.contains(&(focus, f.idx)) {
                want.push((focus, f.idx));
            }
        }
    }
    for (tid, n) in want {
        if cancelled() {
            return None;
        }
        vars.set(&format!("{}.f{n}", tname(tid)), vars_json(s, t, tid, n));
    }

    // Threads.
    let mut threads = Vec::new();
    for (i, th) in c.threads.iter().take(MAX_THREADS).enumerate() {
        if i % 16 == 15 && cancelled() {
            return None;
        }
        let tn = tname(th.tid);
        let pc = th.regs.map(|r| r.rip);
        let (count, more, end) = match frame_counts.get(&th.tid) {
            Some((n, m, e)) => (Json::from(*n), *m, Json::from(e.as_str())),
            None => (Json::Null, false, Json::Null),
        };
        let src = bt_of(th.tid).and_then(|(b, max)| b.frames.iter().take(max).find(|f| f.line.is_some()).filter(|f| f.idx > 0).cloned());
        let sys = th.regs.and_then(|r| inspect::syscall(s, &mut cx.mem, &r)).map(|x| x.json());
        threads.push(
            Json::obj()
                .with("id", tn.as_str())
                .with("tid", th.tid)
                .with("name", th.name.as_str())
                .with("pc", Json::from(pc.map(addr)))
                .with("where", pc.map(|p| s.describe_stop_pc(p)).unwrap_or_else(|| "??".into()))
                .with("src_frame", Json::from(src.as_ref().map(|f| format!("f{}", f.idx))))
                .with("src_where", Json::from(src.as_ref().map(|f| format!("{} ({})", f.func_text, f.location()))))
                .with("stopped", Some(th.tid) == c.tid)
                .with("frame_count", count)
                .with("more_frames", more)
                .with("unwind_end", end)
                .with("syscall", sys.unwrap_or(Json::Null)),
        );
    }

    let kj = crate::session::kind_json(s, &c.kind);
    let sel = selected.get(&focus).copied().flatten().map(|i| format!("{focus_name}.f{i}"));
    let mut j = Json::obj()
        .with("event", format!("e{}", c.id))
        .with("run", run)
        .with("pid", Json::from(s.proc.as_ref().map(|p| p.pid)))
        .with("reason", kj.get("reason").cloned().unwrap_or(Json::Null))
        .with("thread", Json::from(c.tid.map(&tname)))
        .with("focus", focus_name.as_str())
        .with("selected", Json::from(sel))
        .with("detail", detail.iter().map(|x| tname(*x)).collect::<Vec<_>>())
        .with("threads", threads)
        .with("threads_total", c.threads.len())
        .with("frames", frames)
        .with("regs", regs)
        .with("changed", changed.unwrap_or(Json::Null))
        .with("fault", fault.unwrap_or(Json::Null))
        .with("stack", stack)
        .with("code", code)
        .with("source", source)
        .with("vars", vars)
        .with(
            "limits",
            Json::obj()
                .with("threads", MAX_THREADS)
                .with("frames", FOCUS_FRAMES)
                .with("other_frames", OTHER_FRAMES)
                .with("frame_threads", FRAME_THREADS)
                .with("detail_threads", DETAIL_THREADS)
                .with("stack_words", STACK_WORDS)
                .with("insns", INSNS)
                .with("insns_before", INSNS_BEFORE)
                .with("source_lines", SOURCE_LINES)
                .with("var_bytes", VAR_BYTES)
                .with("vars_per_frame", VARS_PER_FRAME)
                .with("arg_bytes", ARG_BYTES),
        )
        .with("trimmed", Json::Arr(Vec::new()))
        .with("ms", 0u64);
    trim(&mut j);
    j.set("ms", Json::Float((started.elapsed().as_secs_f64() * 1e6).round() / 1000.0));
    Some(j)
}

/// Keeps the serialized snapshot under the line limit (with room for the envelope).
fn trim(j: &mut Json) {
    let limit = crate::observe::MAX_LINE - 4096;
    let mut trimmed: Vec<&str> = Vec::new();
    let size = |j: &Json| j.to_string().len();
    if size(j) <= limit {
        return;
    }
    j.set("vars", Json::obj());
    trimmed.push("vars");
    if size(j) > limit {
        // Frames of threads other than the focus.
        let focus = j.get("focus").and_then(|f| f.as_str()).unwrap_or("").to_string();
        if let Some(Json::Obj(m)) = j.get("frames").cloned().as_ref() {
            let keep: Vec<(String, Json)> = m.iter().filter(|(k, _)| *k == focus).cloned().collect();
            j.set("frames", Json::Obj(keep));
        }
        trimmed.push("frames");
    }
    if size(j) > limit {
        if let Some(Json::Obj(m)) = j.get("regs").cloned().as_ref() {
            let keep: Vec<(String, Json)> = m.iter().filter(|(k, _)| k.split('.').nth(1).and_then(|f| f.trim_start_matches('f').parse::<usize>().ok()).is_some_and(|n| n < 8)).cloned().collect();
            j.set("regs", Json::Obj(keep));
        }
        trimmed.push("regs");
    }
    if size(j) > limit {
        if let Some(Json::Arr(a)) = j.get("threads").cloned().as_ref() {
            j.set("threads", Json::Arr(a.iter().take(256).cloned().collect()));
        }
        trimmed.push("threads");
    }
    j.set("trimmed", trimmed);
}

fn frame0_regs(s: &Session, cx: &mut Ctx, r: &UserRegs) -> Json {
    let mut list = Vec::new();
    for n in SNAP_REGS {
        let v = reg_value(r, n).unwrap_or(0);
        let ann = match n {
            "eflags" => Json::obj().with("flags", eflags_names(v)),
            "orig_rax" if (v as i64) >= 0 => Json::obj().with("syscall", inspect::syscall_name(v).map(String::from).unwrap_or_else(|| format!("syscall {v}"))),
            "orig_rax" | "fs_base" | "gs_base" => Json::obj(),
            _ => cx.annotate(s, v),
        };
        list.push(Json::Arr(vec![n.into(), addr(v), ann]));
    }
    Json::Arr(list)
}

fn caller_regs(s: &Session, cx: &mut Ctx, bt: &Bt, phys: usize, r0: &UserRegs) -> Json {
    let p = bt.phys[phys];
    let mut list = Vec::new();
    for n in SNAP_REGS {
        let v = match n {
            "fs_base" => Some(r0.fs_base),
            "gs_base" => Some(r0.gs_base),
            "eflags" | "orig_rax" => None,
            _ => dwarf_reg(n).and_then(|d| p.regs.get(d)),
        };
        let ann = match (n, v) {
            (_, None) | ("fs_base" | "gs_base", _) => Json::obj(),
            (_, Some(v)) => cx.annotate(s, v),
        };
        list.push(Json::Arr(vec![n.into(), Json::from(v.map(addr)), ann]));
    }
    Json::Arr(list)
}

fn stack_json(s: &Session, cx: &mut Ctx, r0: &UserRegs, bt: Option<&Bt>) -> Json {
    let sp = r0.rsp;
    // Stack areas of the physical frames: [sp, cfa).
    let areas: Vec<(usize, u64, u64)> = bt
        .map(|b| b.phys.iter().enumerate().filter_map(|(k, p)| Some((k, p.regs.sp()?, p.cfa?))).collect())
        .unwrap_or_default();
    // The real (outermost) display frame of a physical frame: inlined calls do not return.
    let first_frame = |k: usize| bt.and_then(|b| b.frames.iter().rev().find(|f| f.phys == k)).map(|f| format!("f{}", f.idx));
    let mut words = Vec::new();
    for i in 0..STACK_WORDS {
        let a = sp.wrapping_add(i as u64 * 8);
        let v = cx.mem.read(a, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap()));
        let mut ann = match v {
            Some(v) => cx.annotate(s, v),
            None => Json::obj(),
        };
        if let Some(&(k, _, cfa)) = areas.iter().find(|(_, lo, hi)| *lo <= a && a < *hi) {
            ann.set("phys", k);
            if let Some(f) = first_frame(k) {
                ann.set("frame", f.as_str());
                let caller_pc = bt.and_then(|b| b.phys.get(k + 1)).map(|p| p.pc());
                if a.wrapping_add(8) == cfa && v.is_some() && v == caller_pc {
                    ann.set("ret", f.as_str());
                    // The caller's line, not the line after the call.
                    if let Some(cf) = bt.and_then(|b| b.frames.iter().find(|x| x.phys == k + 1)) {
                        if let (Some(file), Some(line)) = (&cf.file, cf.line) {
                            ann.set("src", format!("{file}:{line}"));
                        }
                    }
                }
            }
        }
        words.push(Json::Arr(vec![addr(a), Json::from(v.map(addr)), ann]));
    }
    Json::obj().with("sp", addr(sp)).with("words", words)
}

/// Readable bytes from `a`, at most `n` (up to the first unreadable byte).
fn read_prefix(t: &Target, a: u64, n: usize) -> Vec<u8> {
    match t.read_memory(a, n) {
        Ok(m) => {
            let end = m.unreadable.first().map(|(lo, _)| lo.saturating_sub(a) as usize).unwrap_or(m.data.len()).min(m.data.len());
            m.data[..end].to_vec()
        }
        Err(_) => Vec::new(),
    }
}

fn code_json(s: &Session, cx: &mut Ctx, pc: u64) -> Json {
    // Instructions before the pc (`inspect::before_pc`, as `ldb disas` finds them).
    let t = cx.t;
    let before = crate::inspect::before_pc(s, &mut |a, n| read_prefix(t, a, n), pc);
    let first = before.get(before.len().saturating_sub(INSNS_BEFORE)).copied().unwrap_or(pc);
    let bytes = read_prefix(cx.t, first, ((pc - first) as usize) + (INSNS - before.len().min(INSNS_BEFORE)) * 15);
    let mut insns = Vec::new();
    let mut off = 0usize;
    while insns.len() < INSNS && off < bytes.len() {
        let a = first + off as u64;
        let bps: Vec<String> = s.bps_at(a).iter().map(|b| format!("b{b}")).collect();
        let x = crate::inspect::insn_text(s, &bytes, off, a);
        let len = x.len.min(bytes.len() - off).max(1);
        insns.push(
            Json::obj()
                .with("addr", addr(a))
                .with("sym", Json::from(crate::inspect::sym_text(s, a)))
                .with("bytes", bytes[off..off + len].iter().map(|b| format!("{b:02x}")).collect::<String>())
                .with("len", len)
                .with("flow", x.flow)
                .with("target", Json::from(x.target.map(addr)))
                .with("target_sym", Json::from(x.target.and_then(|tg| crate::inspect::sym_text(s, tg))))
                .with("text", Json::from(x.text))
                .with("bp", bps)
                .with("pc", a == pc),
        );
        off += len;
    }
    let error = if insns.is_empty() { Json::from(format!("cannot read code at {pc:#x}")) } else { Json::Null };
    Json::obj().with("pc", addr(pc)).with("insns", insns).with("error", error)
}

fn source_json(cx: &mut Ctx, bt: Option<&Bt>, sel: Option<usize>) -> Json {
    let Some(f) = sel.and_then(|i| bt?.frames.get(i)) else { return Json::obj().with("frame", Json::Null) };
    let (Some(file), Some(line)) = (f.file.clone(), f.line) else { return Json::obj().with("frame", Json::Null) };
    let path = f.path.clone().unwrap_or_else(|| file.clone());
    let text = cx
        .files
        .entry(path.clone())
        .or_insert_with(|| std::fs::read_to_string(&path).ok().map(|t| Arc::new(t.lines().map(|l| crate::journal::clip(l, SOURCE_CHARS)).collect())))
        .clone();
    let mut j = Json::obj().with("frame", format!("f{}", f.idx)).with("file", file.as_str()).with("path", path.as_str()).with("line", line);
    match text {
        Some(lines) => {
            let total = lines.len() as u64;
            let half = (SOURCE_LINES as u64) / 2;
            let mut first = line.saturating_sub(half).max(1);
            let last = (first + SOURCE_LINES as u64 - 1).min(total.max(1));
            if last + 1 - first < SOURCE_LINES as u64 {
                first = (last + 1).saturating_sub(SOURCE_LINES as u64).max(1);
            }
            let shown: Vec<String> = (first..=last).filter_map(|n| lines.get(n as usize - 1).cloned()).collect();
            j.set("first", first);
            j.set("lines", shown);
            j.set("error", Json::Null);
        }
        None => {
            j.set("first", line);
            j.set("lines", Json::Null);
            j.set("error", format!("source file {path} is not readable here"));
        }
    }
    j
}

fn vars_json(s: &Session, t: &Target, tid: Tid, n: usize) -> Json {
    match crate::vars::frame_vars(s, t, tid, n, crate::vars::Which::All, VAR_BYTES) {
        Ok((fname, vs)) => {
            let mut args = Vec::new();
            let mut locals = Vec::new();
            let (mut more_a, mut more_l) = (0usize, 0usize);
            for v in vs {
                let pair = Json::Arr(vec![v.name.as_str().into(), strip_handles(&v.value).into()]);
                if v.kind == "param" {
                    if args.len() < VARS_PER_FRAME {
                        args.push(pair);
                    } else {
                        more_a += 1;
                    }
                } else if locals.len() < VARS_PER_FRAME {
                    locals.push(pair);
                } else {
                    more_l += 1;
                }
            }
            Json::obj()
                .with("function", fname.as_str())
                .with("args", args)
                .with("locals", locals)
                .with_opt("more_args", (more_a > 0).then_some(more_a))
                .with_opt("more_locals", (more_l > 0).then_some(more_l))
                .with("error", Json::Null)
        }
        Err(f) => {
            let fname = s.current.as_ref().and_then(|c| c.bts.get(&tid)).and_then(|b| b.frames.get(n)).map(|f| f.func_text.clone()).unwrap_or_default();
            Json::obj().with("function", fname.as_str()).with("args", Json::Arr(Vec::new())).with("locals", Json::Arr(Vec::new())).with("error", f.message.as_str())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_stripped() {
        assert_eq!(strip_handles("{1, 2, ...+4#i4f2@0x7ffd1000*9/3.1.17}"), "{1, 2, ...+4}");
        assert_eq!(strip_handles("{...#i4f2@0x7ffd1000}."), "{...}.");
        assert_eq!(strip_handles("no handles #here"), "no handles #here");
    }

    #[test]
    fn boundaries_find_the_pc() {
        // nop; nop; mov eax, 1; ret
        let code = [0x90, 0x90, 0xb8, 1, 0, 0, 0, 0xc3];
        assert_eq!(crate::inspect::boundaries(&code, 0x1000, 0x1007), Some(vec![0x1000, 0x1001, 0x1002]));
        assert_eq!(crate::inspect::boundaries(&code, 0x1000, 0x1003), None);
    }
}
