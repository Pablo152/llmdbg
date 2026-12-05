//! `ldb watch <expr>`: hardware watchpoints (the debug registers ldb-target manages) on
//! the location of an lvalue.
//!
//! - The expression is compiled and evaluated once, as `print` does (ldb-cexpr), in the
//!   selected frame; its result must be an object in memory. Its address and size are
//!   watched, like gdb's `watch -l`: later changes of the pointers that led there do not
//!   move the watchpoint. An object of more than 8 bytes, or not aligned, is covered by
//!   several aligned 1/2/4/8-byte slots (the CPU has four).
//! - A hit is a SIGTRAP after the accessing instruction. The watched bytes are read again
//!   and compared with the last value seen: a write that leaves the value unchanged is not
//!   reported (gdb does the same), only counted; x86 has no read-only watchpoints, so
//!   `--read` uses read/write slots and passes the triggers that changed the value.
//! - Lifetime. An expression naming no frame variable and no register (a global, a fixed
//!   address) is re-armed at the same address when the program is started again (address
//!   randomisation is off). One found through the frame's variables lives with the
//!   process; if its object is on a stack, with the frame that owns it: a breakpoint at
//!   that frame's return address deletes it (and stops) when the frame returns.

use crate::cmdline::Args;
use crate::frames::LiveMem;
use crate::json::{addr as hex, Json};
use crate::out::{CmdResult, Doc, Failure};
use crate::pexpr::{self, Evaluated};
use crate::session::*;
use ldb_target::{BpId, BpKind, Target, Tid, WatchKind};

/// Debug-register slots of the CPU.
pub const SLOTS: usize = 4;
/// Bytes of an old or new value's text.
const VALUE_BYTES: usize = 400;
/// Characters of a value in the stop headline.
const HEAD_VALUE: usize = 48;

/// What a watchpoint reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Changes (writes that leave the value as it was are passed).
    Write,
    /// Reads (`--read`).
    Read,
    /// Reads and writes (`--access`).
    Access,
}

impl Access {
    pub fn word(self) -> &'static str {
        match self {
            Access::Write => "write",
            Access::Read => "read",
            Access::Access => "access",
        }
    }
}

/// How long a watchpoint lives.
#[derive(Clone, Debug)]
pub enum Scope {
    /// No frame variable and no register: re-armed at the same address after a restart.
    Fixed,
    /// Found through the frame's variables (`p->refs`), not on a stack: lives with the
    /// process.
    Process { frame: String },
    /// On the stack, in frame `func` of `tid` (its CFA): deleted when that frame returns
    /// to `ret` (breakpoint `bp`).
    Frame { tid: Tid, cfa: u64, ret: u64, func: String, bp: Option<BpId> },
}

/// One watchpoint, `wN`.
pub struct Watch {
    pub id: u32,
    pub expr: String,
    pub access: Access,
    pub temporary: bool,
    pub addr: u64,
    pub size: u64,
    /// Aligned (address, length) slots covering the object.
    pub slots: Vec<(u64, u8)>,
    /// The target's watchpoints of the slots (empty: not armed, no process).
    pub armed: Vec<BpId>,
    pub hits: u64,
    /// Triggers not reported since the last report (same value written; writes for
    /// `--read`).
    pub passed: u64,
    pub scope: Scope,
    /// The last value seen (`None`: unreadable then).
    pub old: Option<Vec<u8>>,
    /// The expression, how to render its bytes.
    pub(crate) eval: Evaluated,
}

/// What a reported hit says (the stop's kind holds it).
#[derive(Clone, Debug)]
pub struct WatchStop {
    pub wid: u32,
    pub expr: String,
    pub hit: u64,
    pub addr: u64,
    pub size: u64,
    pub access: Access,
    /// `changed`, `read`, or `accessed` (read, or written with the same value).
    pub what: &'static str,
    pub old: Option<String>,
    pub new: String,
    /// The instruction before the pc: the one that made the access.
    pub insn: Option<(u64, String)>,
    pub insn_line: Option<String>,
    pub passed: u64,
    /// A temporary watchpoint, deleted now.
    pub deleted: bool,
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(n).collect::<String>())
    }
}

impl WatchStop {
    /// `n->refs changed 2 -> 1`, values clipped for the headline.
    pub fn summary(&self, max: usize) -> String {
        match (self.what, &self.old) {
            ("changed", Some(o)) => format!("{} changed {} -> {}", self.expr, clip(o, max), clip(&self.new, max)),
            ("changed", None) => format!("{} changed <unreadable> -> {}", self.expr, clip(&self.new, max)),
            ("read", _) => format!("{} read: {}", self.expr, clip(&self.new, max)),
            _ => format!("{} accessed (read, or written with the same value): {}", self.expr, clip(&self.new, max)),
        }
    }

    /// Whether the headline cut a value (the report then gives them whole).
    pub fn clipped(&self) -> bool {
        self.new.chars().count() > HEAD_VALUE || self.old.as_ref().is_some_and(|o| o.chars().count() > HEAD_VALUE)
    }

    pub fn by_line(&self) -> Option<String> {
        let (a, text) = self.insn.as_ref()?;
        let verb = match self.what {
            "changed" => "written by",
            "read" => "read by",
            _ => "accessed by",
        };
        let line = self.insn_line.as_ref().map(|l| format!(" ({l})")).unwrap_or_default();
        Some(format!("{verb} {a:#x} {text}{line}"))
    }

    pub fn json(&self) -> Json {
        Json::obj()
            .with("watch", format!("w{}", self.wid))
            .with("expr", self.expr.as_str())
            .with("hit", self.hit)
            .with("addr", hex(self.addr))
            .with("size", self.size)
            .with("access", self.access.word())
            .with("what", self.what)
            .with("old", Json::from(self.old.clone()))
            .with("new", self.new.as_str())
            .with("insn_addr", Json::from(self.insn.as_ref().map(|x| hex(x.0))))
            .with("insn", Json::from(self.insn.as_ref().map(|x| x.1.clone())))
            .with("insn_line", Json::from(self.insn_line.clone()))
            .with("passed", self.passed)
            .with("deleted", self.deleted)
    }
}

/// Aligned 1/2/4/8-byte pieces covering `[addr, addr + size)`.
pub fn pieces(addr: u64, size: u64) -> Vec<(u64, u8)> {
    let mut out = Vec::new();
    let mut a = addr;
    let end = addr.saturating_add(size);
    while a < end {
        let len = [8u64, 4, 2, 1].into_iter().find(|&l| a.is_multiple_of(l) && a + l <= end).unwrap_or(1);
        out.push((a, len as u8));
        a += len;
        if out.len() > 64 {
            break;
        }
    }
    out
}

fn kind_of(a: Access) -> WatchKind {
    match a {
        Access::Write => WatchKind::Write,
        _ => WatchKind::ReadWrite,
    }
}

/// Debug-register slots the target uses.
pub fn used_slots(t: &Target) -> usize {
    t.breakpoints().map(|v| v.iter().filter(|b| !matches!(b.kind, BpKind::Software)).count()).unwrap_or(0)
}

fn read_bytes(t: &Target, addr: u64, size: u64) -> Option<Vec<u8>> {
    t.read_memory(addr, size as usize).ok().filter(|m| m.is_complete()).map(|m| m.data)
}

/// Inserts the slots of `w` (all or none).
fn arm(t: &mut Target, w: &mut Watch) -> Result<(), String> {
    let mut ids = Vec::new();
    for &(a, l) in &w.slots {
        match t.insert_watchpoint(a, l, kind_of(w.access)) {
            Ok(id) => ids.push(id),
            Err(e) => {
                for id in ids {
                    let _ = t.remove_breakpoint(id);
                }
                return Err(format!("{e}"));
            }
        }
    }
    w.armed = ids;
    Ok(())
}

/// Removes the slots and the scope breakpoint of `w` from the target.
fn disarm(t: Option<&mut Target>, w: &mut Watch) {
    if let Some(t) = t {
        for id in w.armed.drain(..) {
            let _ = t.remove_breakpoint(id);
        }
        if let Scope::Frame { bp: Some(b), .. } = &w.scope {
            let _ = t.remove_breakpoint(*b);
        }
    }
    w.armed.clear();
    if let Scope::Frame { bp, .. } = &mut w.scope {
        *bp = None;
    }
}

/// The frame whose stack area holds `addr`: (thread, its CFA, its return address, its
/// function).
fn stack_owner(s: &mut Session, t: &Target, addr: u64) -> Option<(Tid, u64, u64, String)> {
    let m = s.modules.mapping(addr)?.clone();
    let stop = s.current.as_ref()?;
    let tids: Vec<Tid> = stop.threads.iter().filter(|th| th.regs.is_some_and(|r| m.start <= r.rsp && r.rsp < m.end)).map(|th| th.tid).collect();
    for tid in tids {
        let Ok(bt) = s.bt(Some(t), tid, 1024) else { continue };
        for (i, p) in bt.phys.iter().enumerate() {
            let Some(cfa) = p.cfa else { continue };
            if addr < cfa {
                let ret = bt.phys.get(i + 1)?.pc();
                let func = bt.frames.iter().find(|f| f.phys == i && !f.inlined).or_else(|| bt.frames.iter().find(|f| f.phys == i)).map(|f| f.func_text.clone()).unwrap_or_else(|| "??".into());
                return Some((tid, cfa, ret, func));
            }
        }
    }
    None
}

fn need_process<'a>(s: &Session, tg: &'a mut Option<Target>) -> Result<&'a mut Target, Failure> {
    match tg.as_mut() {
        Some(t) if s.proc.is_some() => Ok(t),
        _ => {
            let f = s.no_process();
            Err(Failure::new(&f.code, format!("{}: a watchpoint's expression is evaluated in the stopped program", f.message))
                .fix("ldb tbreak main, ldb run, then ldb watch '<expr>' (in one call: ldb batch)"))
        }
    }
}

/// `ldb watch <expr> [--read|--access] [--temp] [--frame F]`.
pub fn cmd_watch(shared: &Shared, tg: &mut Option<Target>, a: &Args) -> CmdResult {
    let mut s = shared.lock();
    let t = need_process(&s, tg)?;
    let text = a.pos.join(" ");
    let access = match (a.has("read"), a.has("access")) {
        (true, true) => return Err(Failure::new("usage", "--read and --access exclude each other (--access reports reads and changes)").fix("ldb watch '<expr>' --access")),
        (true, false) => Access::Read,
        (false, true) => Access::Access,
        _ => Access::Write,
    };
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, a.get("thread"))?,
        None => (s.pick_thread(a.get("thread"))?, 0),
    };
    s.bt(Some(t), tid, n + 2)?;
    let fid = s.frame_id(tid, n);
    let ev = pexpr::evaluate_in_frame(&s, t, tid, n, &fid, &text)?;
    let v = ev.value;
    if !v.in_memory {
        return Err(Failure::new("usage", format!("{text} is not an object in memory (a computed value, a constant or a register variable): there is nothing to watch"))
            .fix("watch an lvalue: a variable, p->field, a[i], *(int *)0x4052a0"));
    }
    let size = if v.count > 0 { v.cls.size.saturating_mul(v.count) } else { v.cls.size };
    if !v.cls.has_size || size == 0 {
        return Err(Failure::new("usage", format!("{text} has no known size (void or an incomplete type)")).fix("cast it: ldb watch '*(int *)<address>'"));
    }
    let slots = pieces(v.addr, size);
    let free = SLOTS.saturating_sub(used_slots(t));
    if slots.len() > free {
        let others = if free < SLOTS { format!("; {} are in use (ldb breaks)", SLOTS - free) } else { String::new() };
        return Err(Failure::new(
            "unavailable",
            format!(
                "{text} is {size} bytes at {:#x}: watching it needs {} debug registers (each covers 1, 2, 4 or 8 aligned bytes), and {free} of the CPU's {SLOTS} are free{others}",
                v.addr,
                slots.len()
            ),
        )
        .fix(format!("watch one part of it: ldb watch '{}' (a member or an element of 8 bytes or less needs one register)", part_hint(&text))));
    }
    // How long it lives.
    let scope = if !ev.frame_used {
        Scope::Fixed
    } else {
        match stack_owner(&mut s, t, v.addr) {
            Some((otid, cfa, ret, func)) => Scope::Frame { tid: otid, cfa, ret, func, bp: None },
            None => Scope::Process { frame: fid.clone() },
        }
    };
    let old = read_bytes(t, v.addr, size);
    s.next_watch += 1;
    let id = s.next_watch;
    let mut w = Watch { id, expr: text.clone(), access, temporary: a.has("temp"), addr: v.addr, size, slots, armed: Vec::new(), hits: 0, passed: 0, scope, old, eval: ev };
    if let Err(e) = arm(t, &mut w) {
        s.next_watch -= 1;
        return Err(Failure::new("target", format!("cannot set the debug registers for {text}: {e}")).fix("ldb breaks (watchpoints in use)"));
    }
    if let Scope::Frame { ret, bp, .. } = &mut w.scope {
        *bp = t.insert_breakpoint(*ret).ok();
    }
    let value = {
        let mut mem = LiveMem::new(t);
        match &w.old {
            Some(b) => pexpr::render_bytes(&w.eval, b, &mut mem, VALUE_BYTES),
            None => "<unreadable now>".to_string(),
        }
    };
    let mut d = Doc::new("watch", watch_text(&w), watch_json(&w).with("value", value.as_str()));
    d.push(format!("value {value}"), Json::obj().with("value", value.as_str()));
    d.note(format!("note: {}", scope_text(&w)));
    if access == Access::Read {
        d.note("note: x86 has no read-only watchpoints: --read traps reads and writes and reports the reads (a write of the same value looks like a read)".to_string());
    }
    d.note(format!("next: ldb continue (stops at the next {}) | ldb breaks | ldb delete w{id}", match access {
        Access::Write => "change",
        Access::Read => "read",
        Access::Access => "read or write",
    }));
    s.watches.push(w);
    Ok(d)
}

/// A shorter expression to suggest for a too-large object.
fn part_hint(text: &str) -> String {
    let t = text.trim();
    if t.ends_with(']') || t.contains("->") || t.contains('.') {
        format!("{t}.<member>")
    } else {
        format!("{t}[0]' or '{t}.<member>")
    }
}

fn scope_text(w: &Watch) -> String {
    match &w.scope {
        Scope::Fixed => "no frame variable in the expression: kept and re-armed at the same address when the program is run again".to_string(),
        Scope::Process { frame } => format!("found through the variables of {frame}; the object is not on a stack: kept while this process lives (removed when it ends)"),
        Scope::Frame { func, .. } => format!("the object is on the stack of {func}: deleted when that frame returns (the program stops there)"),
    }
}

fn scope_word(w: &Watch) -> &'static str {
    match w.scope {
        Scope::Fixed => "fixed",
        Scope::Process { .. } => "process",
        Scope::Frame { .. } => "frame",
    }
}

/// The `breaks` line of a watchpoint.
pub fn watch_text(w: &Watch) -> String {
    let regs = if w.slots.len() == 1 { "1 debug register".to_string() } else { format!("{} debug registers", w.slots.len()) };
    let mut t = format!("w{} watch {} ({}): {} bytes at {:#x}, {regs}", w.id, w.expr, w.access.word(), w.size, w.addr);
    if w.temporary {
        t.push_str(" [temp]");
    }
    match &w.scope {
        Scope::Fixed => t.push_str(" [kept across runs]"),
        Scope::Process { .. } => t.push_str(" [this process]"),
        Scope::Frame { func, .. } => t.push_str(&format!(" [until {func} returns]")),
    }
    if w.armed.is_empty() {
        t.push_str(" not armed (no process; armed at the next run)");
    }
    t.push_str(&format!(" hits {}", w.hits));
    t
}

pub fn watch_json(w: &Watch) -> Json {
    Json::obj()
        .with("id", format!("w{}", w.id))
        .with("expr", w.expr.as_str())
        .with("access", w.access.word())
        .with("addr", hex(w.addr))
        .with("size", w.size)
        .with("slots", w.slots.iter().map(|(a, l)| Json::obj().with("addr", hex(*a)).with("len", *l as u64)).collect::<Vec<_>>())
        .with("temporary", w.temporary)
        .with("scope", scope_word(w))
        .with("armed", !w.armed.is_empty())
        .with("hits", w.hits)
}

/// The instruction before `pc` (the one that accessed the watched bytes) and its line.
fn accessor(s: &Session, t: &Target, pc: u64) -> (Option<(u64, String)>, Option<String>) {
    let mut read = |a: u64, n: usize| t.read_memory(a, n).ok().map(|m| {
        let end = m.unreadable.first().map(|(lo, _)| lo.saturating_sub(a) as usize).unwrap_or(m.data.len()).min(m.data.len());
        m.data[..end].to_vec()
    }).unwrap_or_default();
    let before = crate::inspect::before_pc(s, &mut read, pc);
    let Some(&ia) = before.last() else { return (None, None) };
    let bytes = read(ia, 16);
    let x = crate::inspect::insn_text(s, &bytes, 0, ia);
    let Some(text) = x.text else { return (None, None) };
    let sym = crate::inspect::sym_text(s, ia).map(|t| format!("<{t}> ")).unwrap_or_default();
    let line = s.symbolize(ia).line.map(|l| format!("{}:{}", l.file, l.line));
    (Some((ia, format!("{sym}{text}"))), line)
}

/// The outcome of a watchpoint trigger.
pub enum Trigger {
    /// Report this stop.
    Report(StopKind),
    /// Not worth a stop (an unchanged write, a write for `--read`): run on.
    Pass,
}

/// A watchpoint trigger of the target's watchpoint `id` in `tid` (pc after the access).
pub fn on_trigger(s: &mut Session, t: &mut Target, tid: Tid, id: BpId, pc: u64, addr: u64) -> Trigger {
    let _ = tid;
    let Some(i) = s.watches.iter().position(|w| w.armed.contains(&id)) else {
        return Trigger::Report(StopKind::Watchpoint { addr });
    };
    let new = read_bytes(t, s.watches[i].addr, s.watches[i].size);
    let w = &mut s.watches[i];
    let changed = new != w.old;
    let what = match (w.access, changed) {
        (Access::Write, false) => {
            w.passed += 1;
            return Trigger::Pass;
        }
        (Access::Read, true) => {
            w.old = new;
            w.passed += 1;
            return Trigger::Pass;
        }
        (_, true) => "changed",
        (Access::Read, false) => "read",
        (Access::Access, false) => "accessed",
    };
    w.hits += 1;
    let (old_text, new_text) = {
        let mut mem = LiveMem::new(t);
        let old_text = if changed { w.old.as_ref().map(|b| pexpr::render_bytes(&w.eval, b, &mut mem, VALUE_BYTES)) } else { None };
        let new_text = match &new {
            Some(b) => pexpr::render_bytes(&w.eval, b, &mut mem, VALUE_BYTES),
            None => "<unreadable>".to_string(),
        };
        (old_text, new_text)
    };
    let passed = std::mem::take(&mut w.passed);
    w.old = new;
    let mut stop = WatchStop {
        wid: w.id,
        expr: w.expr.clone(),
        hit: w.hits,
        addr: w.addr,
        size: w.size,
        access: w.access,
        what,
        old: old_text,
        new: new_text,
        insn: None,
        insn_line: None,
        passed,
        deleted: w.temporary,
    };
    if w.temporary {
        let mut w = s.watches.remove(i);
        disarm(Some(t), &mut w);
    }
    let (insn, line) = accessor(s, t, pc);
    stop.insn = insn;
    stop.insn_line = line;
    Trigger::Report(StopKind::Watch(Box::new(stop)))
}

/// A breakpoint hit at `a` by `tid`: if it is the return of a frame holding a watched
/// local (the thread's stack pointer back at or above that frame's CFA), the watchpoint
/// is deleted. Returns the stop to report and a note for a stop reported for another
/// reason at the same time.
pub fn frame_returned(s: &mut Session, t: &mut Target, tid: Tid, a: u64) -> Option<(StopKind, String)> {
    if !s.watches.iter().any(|w| matches!(&w.scope, Scope::Frame { ret, .. } if *ret == a)) {
        return None;
    }
    let sp = t.regs(tid).ok()?.rsp;
    let i = s.watches.iter().position(|w| matches!(&w.scope, Scope::Frame { tid: wt, ret, cfa, .. } if *wt == tid && *ret == a && sp >= *cfa))?;
    let mut w = s.watches.remove(i);
    disarm(Some(t), &mut w);
    let func = match &w.scope {
        Scope::Frame { func, .. } => func.clone(),
        _ => String::new(),
    };
    let note = format!("watchpoint w{} ({}) was deleted: {func} returned and its stack frame is gone", w.id, w.expr);
    // Others of the same frame go too.
    let mut more = Vec::new();
    while let Some(j) = s.watches.iter().position(|x| matches!(&x.scope, Scope::Frame { tid: wt, ret, cfa, .. } if *wt == tid && *ret == a && sp >= *cfa)) {
        let mut x = s.watches.remove(j);
        disarm(Some(t), &mut x);
        more.push(format!("w{}", x.id));
    }
    if !more.is_empty() {
        s.pending_notes.push(format!("watchpoints {} of the same frame were deleted too", more.join(" ")));
    }
    Some((StopKind::WatchScope { wid: w.id, expr: w.expr.clone(), func }, note))
}

/// The process is gone (exit, kill, restart): watchpoints that depended on it are deleted
/// with a note; fixed ones stay, unarmed.
pub fn process_gone(s: &mut Session) {
    let mut keep = Vec::new();
    for mut w in std::mem::take(&mut s.watches) {
        disarm(None, &mut w);
        match &w.scope {
            Scope::Fixed => keep.push(w),
            Scope::Process { frame } => s.pending_notes.push(format!("watchpoint w{} ({}) was deleted with the process (it was found through the variables of {frame}); watch its address to keep it: ldb watch '*({} *){:#x}'", w.id, w.expr, type_hint(w.size), w.addr)),
            Scope::Frame { func, .. } => s.pending_notes.push(format!("watchpoint w{} ({}, on the stack of {func}) was deleted with the process", w.id, w.expr)),
        }
    }
    s.watches = keep;
}

fn type_hint(size: u64) -> &'static str {
    match size {
        1 => "char",
        2 => "short",
        4 => "int",
        _ => "long",
    }
}

/// A new process (after `exec` the address space is a new one): fixed watchpoints are
/// armed again at their addresses.
pub fn rearm(s: &mut Session, t: &mut Target) {
    for i in 0..s.watches.len() {
        let w = &mut s.watches[i];
        if !matches!(w.scope, Scope::Fixed) || !w.armed.is_empty() {
            continue;
        }
        w.old = read_bytes(t, w.addr, w.size);
        w.passed = 0;
        let note = match arm(t, w) {
            Ok(()) => format!("watchpoint w{} ({}) re-armed at {:#x}", w.id, w.expr, w.addr),
            Err(e) => format!("watchpoint w{} ({}) could not be re-armed: {e}", w.id, w.expr),
        };
        s.pending_notes.push(note);
    }
}

/// The program exec'd another one: every watchpoint is deleted.
pub fn exec_happened(s: &mut Session) {
    for w in std::mem::take(&mut s.watches) {
        s.pending_notes.push(format!("watchpoint w{} ({}) was deleted: the process exec'd a new program", w.id, w.expr));
    }
}

/// `delete wN`: removes one watchpoint.
pub fn delete(s: &mut Session, t: Option<&mut Target>, id: u32) -> Result<(), Failure> {
    let i = s.watches.iter().position(|w| w.id == id).ok_or_else(|| Failure::new("not-found", format!("no watchpoint w{id}")).fix("ldb breaks"))?;
    let mut w = s.watches.remove(i);
    disarm(t, &mut w);
    Ok(())
}

/// A trigger of user watchpoint `id` during an experiment (which does not stop for it):
/// the value is taken as seen, the trigger counted as passed. False if `id` is not one.
pub fn experiment_pass(s: &mut Session, t: &Target, id: BpId) -> bool {
    let Some(w) = s.watches.iter_mut().find(|w| w.armed.contains(&id)) else { return false };
    w.old = read_bytes(t, w.addr, w.size);
    w.passed += 1;
    true
}

/// After `ldb call` ran code: the last values seen are read again (a change made by the
/// call is not reported later as a change).
pub fn refresh_values(s: &mut Session, t: &Target) {
    for w in s.watches.iter_mut() {
        if !w.armed.is_empty() {
            w.old = read_bytes(t, w.addr, w.size);
        }
    }
}

/// The extra header lines of a watchpoint stop report.
pub fn report_lines(w: &WatchStop) -> Vec<String> {
    let mut v = Vec::new();
    if w.clipped() {
        match (&w.old, w.what) {
            (Some(o), "changed") => {
                v.push(format!("old {o}"));
                v.push(format!("new {}", w.new));
            }
            _ => v.push(format!("value {}", w.new)),
        }
    }
    if let Some(b) = w.by_line() {
        v.push(b);
    }
    v
}

/// The headline's description of a watchpoint stop.
pub fn headline(w: &WatchStop) -> String {
    let mut x = w.summary(HEAD_VALUE);
    if w.passed > 0 {
        let what = if w.access == Access::Read { "writes" } else { "writes of the same value" };
        x.push_str(&format!(" ({} {what} passed before)", w.passed));
    }
    if w.deleted {
        x.push_str("; temporary, deleted");
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_cover_and_align() {
        assert_eq!(pieces(0x1000, 4), vec![(0x1000, 4)]);
        assert_eq!(pieces(0x1000, 16), vec![(0x1000, 8), (0x1008, 8)]);
        assert_eq!(pieces(0x1002, 4), vec![(0x1002, 2), (0x1004, 2)]);
        assert_eq!(pieces(0x1001, 8), vec![(0x1001, 1), (0x1002, 2), (0x1004, 4), (0x1008, 1)]);
        assert_eq!(pieces(0x1000, 3), vec![(0x1000, 2), (0x1002, 1)]);
        for a in 0x1000..0x1010u64 {
            for n in 1..40u64 {
                let p = pieces(a, n);
                let mut at = a;
                for &(x, l) in &p {
                    assert_eq!(x, at);
                    assert!(matches!(l, 1 | 2 | 4 | 8) && x % l as u64 == 0);
                    at += l as u64;
                }
                assert_eq!(at, a + n);
            }
        }
    }
}
