//! `ldb call <function>(<args>)` and `ldb set <lvalue> = <expr>`: the two commands that
//! change the target on purpose. `print` and every other inspection command never do.
//!
//! Safety rules of `call` (docs/cli/call.md):
//! - Only while the process is stopped (a control command: `busy` otherwise), in one
//!   thread (the stop's, or `--thread`); every other thread stays stopped
//!   (`Target::run_alone`).
//! - The function must be known: DWARF (its parameter and return types are checked) or
//!   an ELF symbol (integer arguments, the raw `rax` back). IFUNC resolvers, floating-point
//!   and structure arguments, structure and `long double` returns, more than six
//!   arguments are refused before anything runs.
//! - The call is set up as the System V x86-64 ABI says: arguments in rdi, rsi, rdx, rcx,
//!   r8, r9; rax = 0 (no vector registers for a variadic callee); the stack pointer below
//!   the 128-byte red zone, 16-byte aligned at the call; the return address is the
//!   program's entry point, where a temporary breakpoint waits (gdb's method). `orig_rax`
//!   is -1 so that the kernel does not restart an interrupted system call into the callee.
//! - It ends at that breakpoint (in the same thread, with the stack pointer just above the
//!   return address), at the deadline (`--deadline`, default 10 s), at `ldb interrupt`,
//!   or at anything else that stops the thread: a breakpoint, a watchpoint, a signal. In
//!   every case the registers (general, x87/SSE/AVX state), the 64 KiB below the stack
//!   pointer and the thread's pending signal are restored, and the answer says what
//!   happened; an interrupted call is an error (exit code 1). Memory the call wrote stays
//!   written: every answer says so, and the session is marked as modified (status line).
//!
//! `set` writes a value converted by C's rules: integer narrowing that would lose bits,
//! a float to an integer, a nonzero integer to a pointer are refused unless the value is
//! cast explicitly. Registers of frame 0 can be set too (`$rax`, `$pc`).

use crate::cmdline::Args;
use crate::frames::{display_frames, unwind, LiveMem, Mem};
use crate::json::{addr as hex, Json};
use crate::out::{CmdResult, Doc, Failure};
use crate::pexpr::{self, Evaluated};
use crate::session::*;
use ldb_cexpr::consts::*;
use ldb_cexpr::eval::Value;
use ldb_cexpr::TypeRef;
use ldb_target::{Regs as UserRegs, StopEvent, Target, Tid};
use std::time::Instant;

/// Default `--deadline` of `call`, seconds.
pub const DEFAULT_DEADLINE: f64 = 10.0;
/// Bytes below the stack pointer saved before a call and written back after.
const STACK_SAVE: u64 = 64 * 1024;
/// Below the stack pointer, left alone: the red zone (128 bytes) and a margin.
const RED_ZONE: u64 = 256;
const ARG_REGS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];
/// Bytes of a rendered value.
const VALUE_BYTES: usize = 600;

fn live<'a>(s: &Session, tg: &'a mut Option<Target>, what: &str) -> Result<&'a mut Target, Failure> {
    match tg.as_mut() {
        Some(t) if s.proc.is_some() && s.current.is_some() => Ok(t),
        _ => {
            let f = s.no_process();
            Err(Failure::new(&f.code, format!("{}: {what} needs the stopped program", f.message)).fix("ldb break <function>, then ldb run (or ldb batch for both)"))
        }
    }
}

/// Records that the target was changed by `what` (`kind`: `set` or `call`): the status
/// line, `status` and the viewer's state say so until the process ends.
pub fn mark_modified(s: &mut Session, kind: &'static str, what: String) {
    let e = s.current.as_ref().map(|c| format!("e{}: ", c.id)).unwrap_or_default();
    s.modified.push((kind, format!("{e}{what}")));
    crate::observe::sync(s);
}

// ---------------------------------------------------------------------------
// Types

/// The class of a type of `home`'s unit (typedefs and qualifiers followed).
fn classify(home: &pexpr::Home, t: TypeRef) -> Option<Cls> {
    let ctx = crate::vars::ctx_of(&home.m.elf, &home.m.index, &home.ux, &[])?;
    let r = ldb_cexpr::dw::ref_from(ctx, t).ok()?;
    match ldb_cexpr::dw::resolve(ctx, r, 0).ok()? {
        ldb_cexpr::dw::Res::Here(v) => ldb_cexpr::dw::class_of(ctx, v, 0).ok(),
        _ => None,
    }
}

use ldb_cexpr::expr::Cls;

fn kind_word(c: &Cls) -> &'static str {
    match c.kind {
        K_INT if c.is_enum => "enumeration",
        K_INT => "integer",
        K_BOOL => "boolean",
        K_FLOAT => "floating-point",
        K_PTR => "pointer",
        K_REF => "reference",
        K_ARRAY => "array",
        K_RECORD => "structure",
        K_FUNC => "function",
        K_VOID => "void",
        _ => "value",
    }
}

// ---------------------------------------------------------------------------
// The function

struct Param {
    name: String,
    cls: Option<Cls>,
}

struct Callee {
    addr: u64,
    name: String,
    /// The unit of its DWARF description.
    home: Option<pexpr::Home>,
    /// `None`: no DWARF (an ELF symbol only).
    params: Option<Vec<Param>>,
    variadic: bool,
    /// The return type (`None`: void); meaningful with `home`.
    ret: Option<(TypeRef, Option<Cls>)>,
    matches: usize,
}

/// `name(args)`: the name and the argument texts.
pub(crate) fn parse_call(text: &str) -> Result<(String, Vec<String>), Failure> {
    let bad = || {
        Failure::new("usage", format!("cannot read {text:?} as a function call: write name(arg, ...), e.g. dump(prog, 3) or reset()"))
            .fix("ldb call 'name(arg1, arg2)' (quote it for the shell)")
    };
    let t = text.trim();
    let open = t.find('(').ok_or_else(bad)?;
    if !t.ends_with(')') {
        return Err(bad());
    }
    let name = t[..open].trim().to_string();
    if name.is_empty() || !pexpr::plain_name(&name) {
        return Err(bad());
    }
    let inner = &t[open + 1..t.len() - 1];
    Ok((name, split_args(inner)))
}

/// Arguments split at the commas outside brackets and quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut esc = false;
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// The ELF symbol at link address `la` of a module is a GNU indirect function.
fn is_ifunc(m: &crate::modules::Module, la: u64) -> bool {
    let Ok(e) = ldb_elf::Elf::parse(m.elf.data()) else { return false };
    for t in [e.symtab(), e.dynsym()].into_iter().flatten().flatten() {
        for i in 0..t.count() {
            let Ok(sym) = t.symbol(i) else { continue };
            if sym.st_value == la && sym.kind() == 10 && sym.st_shndx != 0 {
                return true;
            }
        }
    }
    false
}

fn find_callee(s: &Session, name: &str) -> Result<Callee, Failure> {
    let found: Vec<(u64, String, bool)> = s.lookup_function(name).into_iter().filter(|f| !f.2).collect();
    let Some((addr, fname, _)) = found.first().cloned() else {
        return Err(Failure::new("not-found", format!("no function {name:?} in the loaded modules (neither DWARF nor an ELF symbol names one)")).fix(format!("ldb info {name} | ldb modules (is its library loaded yet?)")));
    };
    let l = s.modules.find(addr).ok_or_else(|| Failure::new("not-found", format!("{name} at {addr:#x} is in no loaded module")))?;
    let m = l.module.clone();
    let la = addr.wrapping_sub(l.bias);
    if is_ifunc(&m, la) {
        return Err(Failure::new("unavailable", format!("{name} is a GNU indirect function: its symbol is a resolver that returns the implementation's address, not the function itself"))
            .fix(format!("call the implementation by its own name (ldb info {name}; e.g. __strlen_avx2)")));
    }
    let mut c = Callee { addr, name: fname, home: None, params: None, variadic: false, ret: None, matches: found.len() };
    let Some(cr) = m.index.function_range(la).filter(|cr| cr.low == la) else { return Ok(c) };
    let Some(ux) = m.index.unit_idx(&m.elf, cr.src, cr.unit) else { return Ok(c) };
    let Some(view) = ux.view(&m.index, &m.elf) else { return Ok(c) };
    let r = view.r;
    let func = ux.local(cr.func);
    let Ok(d) = ldb_scope::attrs::describe(r, func as u64) else { return Ok(c) };
    let cxx = crate::vars::is_cxx(&m, cr.src, cr.unit);
    let home = pexpr::Home { m: m.clone(), path: l.path.clone(), ux: ux.clone(), cxx, frame: false };
    c.ret = pexpr::type_ref(d.ty, ux.src).map(|t| (t, classify(&home, t)));
    // The parameters: the children of the function's DIE (of its abstract origin's, for an
    // out-of-line copy of an inline function: the concrete DIE has them too).
    let mut params = Vec::new();
    if let Ok(die) = r.unit.die_at(func) {
        let mut off = r.unit.first_child(die).ok().flatten();
        let mut guard = 0;
        while let Some(o) = off {
            guard += 1;
            let Ok(ch) = r.unit.die_at(o) else { break };
            if ch.is_null() || guard > 10_000 {
                break;
            }
            match ch.tag {
                0x05 => {
                    if let Ok(pd) = ldb_scope::attrs::describe(r, o as u64) {
                        if let Some(ty) = pexpr::type_ref(pd.ty, ux.src) {
                            params.push(Param { name: view.name(pd.name).unwrap_or_default(), cls: classify(&home, ty) });
                        }
                    }
                }
                0x18 => c.variadic = true,
                _ => {}
            }
            off = r.unit.sibling(ch).ok();
        }
    }
    c.params = Some(params);
    c.home = Some(home);
    Ok(c)
}

/// The 64-bit word an argument passes: an integer, a pointer, an array or function (its
/// address), converted to the parameter's type when it has one.
fn arg_word(text: &str, ev: &Evaluated, p: Option<&Param>) -> Result<u64, Failure> {
    let v = &ev.value;
    let unsupported = |what: &str| Failure::new("unavailable", format!("argument {text:?} is {what}: ldb call passes integers and pointers only")).fix("pass a pointer to it (&x), or call a function that takes one");
    if let Some(Param { cls: Some(pc), name, .. }) = p {
        match pc.kind {
            K_FLOAT => return Err(Failure::new("unavailable", format!("parameter {name} is floating-point: ldb call does not pass floating-point arguments (they go in xmm registers)")).fix("call a function with integer or pointer parameters")),
            K_RECORD => return Err(Failure::new("unavailable", format!("parameter {name} is a structure passed by value: not supported")).fix("call a function that takes a pointer to it")),
            K_REF => {
                if !v.in_memory {
                    let f = Failure::new("usage", format!("parameter {name} is a reference: argument {text:?} must be an object in memory (ldb passes its address)"));
                    return Err(match text.trim().strip_prefix('&') {
                        Some(obj) => f.fix(format!("pass the object itself, not its address: {}", obj.trim())),
                        None => f.fix("pass an object in memory: a variable, *p, p->m, a[i]"),
                    });
                }
                return Ok(v.addr);
            }
            _ => {}
        }
    }
    let w = match v.cls.kind {
        K_INT | K_BOOL | K_PTR => {
            if v.in_memory && !v.loaded {
                return Err(Failure::new("target", format!("argument {text:?} cannot be read at {:#x}", v.addr)));
            }
            v.as_u64()
        }
        K_ARRAY | K_FUNC if v.in_memory => v.addr,
        K_FUNC => v.as_u64(),
        K_FLOAT => return Err(unsupported("floating-point")),
        K_RECORD => return Err(unsupported("a structure (by value)")),
        _ => return Err(unsupported(kind_word(&v.cls))),
    };
    Ok(match p.and_then(|p| p.cls) {
        Some(pc) if matches!(pc.kind, K_INT) && pc.size > 0 && pc.size < 8 => {
            let bits = pc.size * 8;
            let low = w & ((1u64 << bits) - 1);
            if pc.signed && low >> (bits - 1) == 1 {
                low | !((1u64 << bits) - 1)
            } else {
                low
            }
        }
        Some(pc) if pc.kind == K_BOOL => (w != 0) as u64,
        _ => w,
    })
}

/// How a call ended.
enum Outcome {
    Returned { regs: UserRegs, fp: Option<Box<ldb_target::FpRegs>> },
    /// Something else stopped the thread first; its registers then.
    Stopped(StopEvent, Option<UserRegs>),
    Gone(StopEvent),
    Error(Failure),
}

fn run_call(t: &mut Target, tid: Tid, regs: &UserRegs, sp: u64, ret_addr: u64, deadline: Instant) -> Outcome {
    if let Err(e) = t.set_regs(tid, regs) {
        return Outcome::Error(crate::exec::target_failure(e));
    }
    let ev = match t.run_alone(tid, deadline) {
        Ok(ev) => ev,
        Err(e) => return Outcome::Error(crate::exec::target_failure(e)),
    };
    if ev.is_exit() {
        return Outcome::Gone(ev);
    }
    let now = t.regs(tid).ok();
    if let (StopEvent::Breakpoint { tid: bt, addr, .. }, Some(r)) = (&ev, now) {
        if *bt == tid && *addr == ret_addr && r.rsp == sp + 8 {
            let fp = t.fpregs(tid).ok().map(Box::new);
            return Outcome::Returned { regs: r, fp };
        }
    }
    Outcome::Stopped(ev, now)
}

/// Up to `n` frames of the call from `regs`, as text lines, ending at the return to the
/// debugger (`ret_addr`).
fn short_bt(s: &Session, t: &Target, regs: &UserRegs, n: usize, ret_addr: u64) -> Vec<String> {
    let mut mem = LiveMem::new(t);
    let u = unwind(&mut mem, &s.modules, regs, n + 2);
    let frames = display_frames(&s.modules, &u.frames, &[]);
    let mut out = Vec::new();
    for f in frames.iter().take(n) {
        if f.pc == ret_addr && f.idx > 0 {
            out.push(format!("  #{} (the call made by ldb)", f.idx));
            return out;
        }
        out.push(format!("  #{} {:#x} {}", f.idx, f.pc, crate::exec::frame_desc(&frames, f.idx)));
    }
    out
}

/// The saved stack area: the readable bytes just below the stack pointer.
fn save_stack(t: &Target, sp: u64) -> Option<(u64, Vec<u8>)> {
    let lo = sp.saturating_sub(STACK_SAVE);
    let m = t.read_memory(lo, (sp - lo) as usize).ok()?;
    // Keep the part above the highest unreadable page.
    let start = m.unreadable.iter().map(|(_, hi)| *hi).max().unwrap_or(lo).max(lo);
    if start >= sp {
        return None;
    }
    let off = (start - lo) as usize;
    Some((start, m.data[off..].to_vec()))
}

/// `ldb call '<function>(<args>)'`.
pub fn cmd_call(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant) -> CmdResult {
    let mut s = shared.lock();
    let t = live(&s, tg, "a call")?;
    let text = a.pos.join(" ");
    let (name, arg_texts) = parse_call(&text)?;
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, a.get("thread"))?,
        None => (s.pick_thread(a.get("thread"))?, 0),
    };
    s.bt(Some(t), tid, n + 2)?;
    let fid = s.frame_id(tid, n);
    let callee = find_callee(&s, &name)?;
    let shown = format!("{}({})", callee.name, arg_texts.join(", "));
    // The signature.
    if let Some(params) = &callee.params {
        let fixed = params.len();
        if arg_texts.len() < fixed || (arg_texts.len() > fixed && !callee.variadic) {
            let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
            return Err(Failure::new("usage", format!("{} takes {fixed} argument{} ({}), not {}", callee.name, if fixed == 1 { "" } else { "s" }, names.join(", "), arg_texts.len()))
                .fix(format!("ldb call '{}({})'", callee.name, names.join(", "))));
        }
    }
    if arg_texts.len() > ARG_REGS.len() {
        return Err(Failure::new("unavailable", format!("{} arguments: ldb call passes at most 6 (the integer argument registers; stack arguments are not supported)", arg_texts.len())));
    }
    let ret_cls = match (&callee.home, &callee.ret) {
        (Some(_), Some((_, Some(c)))) => Some(*c),
        _ => None,
    };
    if let Some(c) = ret_cls {
        match c.kind {
            K_RECORD | K_ARRAY => {
                return Err(Failure::new("unavailable", format!("{} returns a {} by value: ldb call does not support that (it is returned in registers or through a hidden pointer)", callee.name, kind_word(&c)))
                    .fix("call a function that returns a pointer, or fills a structure you pass"))
            }
            K_FLOAT if c.size > 8 => return Err(Failure::new("unavailable", format!("{} returns a long double (x87 st0): not supported", callee.name))),
            _ => {}
        }
    }
    // The arguments, evaluated in the frame now.
    let mut words = Vec::new();
    let mut arg_json = Vec::new();
    for (i, at) in arg_texts.iter().enumerate() {
        let ev = pexpr::evaluate_in_frame(&s, t, tid, n, &fid, at)?;
        let p = callee.params.as_ref().and_then(|ps| ps.get(i));
        let w = arg_word(at, &ev, p)?;
        arg_json.push(Json::obj().with("text", at.as_str()).with("value", hex(w)).with("register", ARG_REGS[i]));
        words.push(w);
    }
    // Where it returns to: the program's entry point (never executed again).
    let main = s.modules.main_loaded().ok_or_else(|| Failure::new("symbols", "the main program is not among the loaded modules"))?;
    let entry = main.module.elf.entry;
    if entry == 0 {
        return Err(Failure::new("symbols", "the program has no entry point to return to"));
    }
    let ret_addr = entry.wrapping_add(main.bias);
    let out_from = s.output_len();
    drop(s);

    // Save, set up, run.
    let regs0 = t.regs(tid).map_err(crate::exec::target_failure)?;
    let xs0 = t.xstate(tid).ok();
    let fp0 = t.fpregs(tid).ok();
    let stack = save_stack(t, regs0.rsp);
    let mut regs = regs0;
    let mut sp = (regs0.rsp - RED_ZONE) & !0xf;
    sp -= 8;
    if let Err(e) = t.write_memory(sp, &ret_addr.to_le_bytes()) {
        return Err(Failure::new("target", format!("cannot write the return address on the stack at {sp:#x}: {e}")));
    }
    regs.rsp = sp;
    regs.rip = callee.addr;
    regs.rax = 0;
    regs.orig_rax = u64::MAX;
    regs.eflags &= !((1 << 10) | (1 << 8)); // DF and TF clear, as the ABI requires
    for (i, w) in words.iter().enumerate() {
        match i {
            0 => regs.rdi = *w,
            1 => regs.rsi = *w,
            2 => regs.rdx = *w,
            3 => regs.rcx = *w,
            4 => regs.r8 = *w,
            _ => regs.r9 = *w,
        }
    }
    let bp = match t.insert_breakpoint(ret_addr) {
        Ok(b) => b,
        Err(e) => {
            if let Some((a, b)) = &stack {
                let _ = t.write_memory(*a, b);
            }
            return Err(Failure::new("target", format!("cannot set the return breakpoint at the entry point {ret_addr:#x}: {e}")));
        }
    };
    let started = Instant::now();
    let outcome = run_call(t, tid, &regs, sp, ret_addr, deadline);
    let secs = started.elapsed().as_secs_f64();

    let mut s = shared.lock();
    let interrupted = s.interrupt.load(std::sync::atomic::Ordering::Relaxed);
    // What it did, read before the registers go back.
    let mut lines_bt = Vec::new();
    if let Outcome::Stopped(_, Some(r)) = &outcome {
        lines_bt = short_bt(&s, t, r, 6, ret_addr);
    }
    let gone = matches!(outcome, Outcome::Gone(_));
    if !gone {
        let _ = t.remove_breakpoint(bp);
        let _ = t.set_regs(tid, &regs0);
        match (&xs0, &fp0) {
            (Some(x), _) => {
                let _ = t.set_xstate(tid, x);
            }
            (None, Some(f)) => {
                let _ = t.set_fpregs(tid, f);
            }
            _ => {}
        }
        if let Some((a, b)) = &stack {
            let _ = t.write_memory(*a, b);
        }
    }
    let (out_total, out_lines) = s.output_since(out_from, 20, 2400);
    mark_modified(&mut s, "call", format!("call {shown}"));
    let warning = "the call ran the program's code: memory it wrote stays written (registers, signal state and stack were restored)";
    match outcome {
        Outcome::Returned { regs: rr, fp } => {
            crate::watch::refresh_values(&mut s, t);
            let (value, vjson) = render_return(&mut s, t, &callee, &rr, fp.as_deref());
            let mut d = Doc::new(
                "call",
                format!("call {shown} = {value}"),
                Json::obj()
                    .with("function", callee.name.as_str())
                    .with("addr", hex(callee.addr))
                    .with("thread", s.threads.name(tid))
                    .with("args", arg_json)
                    .with("returned", true)
                    .with("value", vjson)
                    .with("rax", hex(rr.rax))
                    .with("seconds", (secs * 1e6).round() / 1e6)
                    .with("output_lines", out_total)
                    .with("modified", true),
            )
            .key("lines");
            d.push(format!("returned after {} in {}", dur(secs), s.threads.name(tid)), Json::obj().with("returned_after", (secs * 1e6).round() / 1e6));
            if callee.home.is_none() {
                d.note(format!("note: {} has no DWARF: its return type is unknown; rax is shown (as a signed int: {})", callee.name, rr.rax as u32 as i32));
            }
            if callee.matches > 1 {
                d.note(format!("note: {} functions are named {name}; this called the one at {:#x} (ldb info {name})", callee.matches, callee.addr));
            }
            output_notes(&mut d, out_total, &out_lines);
            d.note(format!("warning: {warning}"));
            if let Some(h) = pointer_hint(&value) {
                d.note(format!("next: {h}"));
            }
            Ok(d)
        }
        Outcome::Stopped(ev, now) => {
            let pc = now.map(|r| r.rip).unwrap_or(0);
            let here = if pc != 0 { format!(" at {pc:#x} {}", s.describe(pc)) } else { String::new() };
            let why = match &ev {
                StopEvent::Signal { info, .. } => {
                    let mut x = signal_name(info.sig);
                    if let Some(m) = signal_code_text(info.sig, info.code) {
                        x.push_str(&format!(" ({m})"));
                    }
                    if let Some(f) = info.fault_addr.filter(|_| info.code != 128) {
                        x.push_str(&format!(" fault address {f:#x}"));
                    }
                    x
                }
                StopEvent::Breakpoint { addr, .. } => {
                    let b = s.bps_at(*addr);
                    if b.is_empty() {
                        "a breakpoint".to_string()
                    } else {
                        format!("breakpoint {}", b.iter().map(|x| format!("b{x}")).collect::<Vec<_>>().join(", "))
                    }
                }
                StopEvent::Watchpoint { id, .. } => match s.watches.iter().find(|w| w.armed.contains(id)) {
                    Some(w) => format!("watchpoint w{} ({}): the function accessed it", w.id, w.expr),
                    None => "a watchpoint".to_string(),
                },
                StopEvent::DeadlineExpired { .. } if interrupted => "ldb interrupt".to_string(),
                StopEvent::DeadlineExpired { .. } => format!("the deadline ({:.1} s; it may loop or wait: --deadline S for a slow function)", secs),
                other => format!("{other:?}"),
            };
            crate::watch::refresh_values(&mut s, t);
            let mut msg = format!("the call {shown} did not return: stopped by {why}{here}; it was abandoned and the thread put back where it was (e{})", s.current.as_ref().map(|c| c.id).unwrap_or(0));
            for l in &lines_bt {
                msg.push_str(&format!("\n{l}"));
            }
            if out_total > 0 {
                msg.push_str(&format!("\nprogram output during the call: {out_total} line(s)"));
                for l in &out_lines {
                    msg.push_str(&format!("\n| {l}"));
                }
            }
            msg.push_str(&format!("\nwarning: {warning}"));
            let fix = match &ev {
                StopEvent::Breakpoint { .. } => "ldb delete bN (the breakpoint inside it), then call again".to_string(),
                StopEvent::Watchpoint { .. } => "ldb delete wN, then call again".to_string(),
                StopEvent::DeadlineExpired { .. } => "ldb call ... --deadline 60 (if it is only slow)".to_string(),
                _ => format!("ldb break {} then call again to stop inside it, or check its arguments with ldb print", callee.name),
            };
            Err(Failure::new("target", msg).fix(fix))
        }
        Outcome::Gone(ev) => {
            let kind = match ev {
                StopEvent::Exited { code } => StopKind::Exited { code },
                StopEvent::Killed { sig, .. } => StopKind::Killed { sig },
                _ => StopKind::Exited { code: -1 },
            };
            let what = kind.reason();
            crate::exec::record_stop(&mut s, None, kind, None);
            *tg = None;
            let mut msg = format!("the program ended during the call {shown} ({what}); the process is gone");
            for l in &out_lines {
                msg.push_str(&format!("\n| {l}"));
            }
            Err(Failure::new("no-process", msg).fix("ldb run (start it again)"))
        }
        Outcome::Error(f) => {
            crate::watch::refresh_values(&mut s, t);
            Err(Failure::new(&f.code, format!("the call {shown} failed: {}; registers and stack restored", f.message)))
        }
    }
}

fn dur(secs: f64) -> String {
    if secs < 0.001 {
        format!("{:.0} us", secs * 1e6)
    } else if secs < 1.0 {
        format!("{:.1} ms", secs * 1e3)
    } else {
        format!("{secs:.2} s")
    }
}

fn output_notes(d: &mut Doc, total: usize, lines: &[String]) {
    if total > 0 {
        d.note(format!("program output during the call: {total} line{} (last {} below; all: ldb output)", if total == 1 { "" } else { "s" }, lines.len()));
        for l in lines {
            d.note(format!("| {l}"));
        }
    } else {
        d.note("program output during the call: none".to_string());
    }
}

/// `ldb print '*(struct node *)0x4052a0'` for a returned structure pointer.
fn pointer_hint(value: &str) -> Option<String> {
    let rest = value.strip_prefix('(')?;
    let (ty, after) = rest.split_once(") ")?;
    let addr = after.split_whitespace().next()?;
    if !ty.ends_with('*') || !addr.starts_with("0x") || ty.starts_with("char") || ty.contains("char *") {
        return None;
    }
    Some(format!("ldb print '*({ty}){addr}' (what it points to)"))
}

/// The return value rendered by its DWARF type.
fn render_return(s: &mut Session, t: &Target, c: &Callee, r: &UserRegs, fp: Option<&ldb_target::FpRegs>) -> (String, Json) {
    let (Some(home), Some((ty, cls))) = (&c.home, &c.ret) else {
        if c.home.is_some() {
            return ("(void)".to_string(), Json::Null);
        }
        let v = format!("rax={:#x}", r.rax);
        return (v.clone(), Json::from(v));
    };
    let size = cls.map(|c| c.size).filter(|s| *s > 0 && *s <= 8).unwrap_or(8) as usize;
    let bytes: Vec<u8> = match cls.map(|c| c.kind) {
        Some(K_FLOAT) => match fp {
            Some(f) => {
                let mut b = Vec::new();
                for w in &f.xmm_space[..2] {
                    b.extend_from_slice(&w.to_le_bytes());
                }
                b.truncate(size);
                b
            }
            None => return ("<xmm0 unreadable>".into(), Json::Null),
        },
        _ => r.rax.to_le_bytes()[..size].to_vec(),
    };
    let root = ldb_fmt::Root::new(*ty, ldb_fmt::Loc::direct());
    let mut mem = LiveMem::new(t);
    let (txt, _) = crate::vars::render_root(&home.m.elf, &home.m.index, &home.ux, root, &bytes, crate::vars::config(home.cxx, crate::vars::Style::Full), VALUE_BYTES, &mut mem);
    let ctx = crate::vars::ValCtx { module: home.path.clone(), src: home.ux.src, unit: home.ux.voff, direct: bytes, cxx: home.cxx };
    let txt = crate::vars::register_handles(&mut s.vhandles, &txt, Some(&ctx));
    (txt.clone(), Json::from(txt))
}

// ---------------------------------------------------------------------------
// set

/// `lhs = rhs` split at the assignment (not `==`, `<=`, `>=`, `!=`).
pub(crate) fn split_assign(text: &str) -> Option<(String, String)> {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    for i in 0..b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q && (i == 0 || b[i - 1] != b'\\') {
                quote = None;
            }
            continue;
        }
        match c {
            b'\'' | b'"' => quote = Some(c),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { 0 };
                let next = b.get(i + 1).copied().unwrap_or(0);
                if next == b'=' || matches!(prev, b'=' | b'<' | b'>' | b'!') {
                    continue;
                }
                let l = text[..i].trim();
                let r = text[i + 1..].trim();
                if l.is_empty() || r.is_empty() {
                    return None;
                }
                return Some((l.to_string(), r.to_string()));
            }
            _ => {}
        }
    }
    None
}

fn fits_signed(v: i128, bits: u64) -> bool {
    let lo = -(1i128 << (bits - 1));
    let hi = (1i128 << (bits - 1)) - 1;
    v >= lo && v <= hi
}

fn fits_unsigned(v: i128, bits: u64) -> bool {
    v >= 0 && v < (1i128 << bits)
}

fn int_cast_name(c: &Cls) -> &'static str {
    match (c.size, c.signed) {
        (1, true) => "signed char",
        (1, false) => "unsigned char",
        (2, true) => "short",
        (2, false) => "unsigned short",
        (4, true) => "int",
        (4, false) => "unsigned int",
        (_, true) => "long",
        (_, false) => "unsigned long",
    }
}

/// The value of an integer or boolean `Value` as an `i128`.
fn int_of(v: &Value) -> i128 {
    let u = v.as_u64();
    if v.cls.signed {
        u as i64 as i128
    } else {
        u as i128
    }
}

fn float_of(v: &Value) -> Option<f64> {
    let b = v.bytes();
    match v.cls.size {
        8 if b.len() >= 8 => Some(f64::from_le_bytes(b[..8].try_into().ok()?)),
        4 if b.len() >= 4 => Some(f32::from_le_bytes(b[..4].try_into().ok()?) as f64),
        _ => None,
    }
}

/// The bytes `src` converts to for an object like `dst` (C's assignment rules, refusing
/// conversions that lose information unless they are explicit casts). `rhs` is the text
/// of the value (for the messages); `mem` reads a structure in memory.
pub(crate) fn assign_bytes(dst: &Value, src: &Value, rhs: &str, mem: &mut dyn Mem) -> Result<Vec<u8>, String> {
    let d = dst.cls;
    let sv = src.cls;
    if src.in_memory && !src.loaded && matches!(sv.kind, K_INT | K_BOOL | K_PTR | K_FLOAT) {
        return Err(format!("{rhs} cannot be read at {:#x}", src.addr));
    }
    match d.kind {
        K_BOOL => match sv.kind {
            K_INT | K_BOOL | K_PTR => Ok(vec![(src.as_u64() != 0) as u8; 1].into_iter().chain(std::iter::repeat_n(0, d.size.saturating_sub(1) as usize)).collect()),
            _ => Err(format!("{rhs} is {}: cannot be assigned to a boolean", kind_word(&sv))),
        },
        K_INT => {
            let bits = d.size.clamp(1, 8) * 8;
            match sv.kind {
                K_INT | K_BOOL => {
                    let v = int_of(src);
                    if sv.size > d.size {
                        let ok = if d.signed { fits_signed(v, bits) } else { fits_unsigned(v, bits) };
                        if !ok {
                            let shown = if rhs.trim() == v.to_string() { rhs.to_string() } else { format!("{rhs} = {v}") };
                            return Err(format!(
                                "{shown} does not fit in a {}-byte {} integer: the assignment would lose bits; cast it to write the truncated value: ({}){rhs}",
                                d.size,
                                if d.signed { "signed" } else { "unsigned" },
                                int_cast_name(&d)
                            ));
                        }
                    }
                    Ok((v as u64).to_le_bytes()[..d.size.clamp(1, 8) as usize].to_vec())
                }
                K_PTR => Err(format!("{rhs} is a pointer: assigning it to an integer needs a cast: (long){rhs}")),
                K_FLOAT => Err(format!("{rhs} is floating-point: converting it to an integer drops the fraction; cast it: ({}){rhs}", int_cast_name(&d))),
                _ => Err(format!("{rhs} is {}: cannot be assigned to an integer", kind_word(&sv))),
            }
        }
        K_PTR => match sv.kind {
            K_PTR => Ok(src.as_u64().to_le_bytes().to_vec()),
            K_ARRAY | K_FUNC if src.in_memory => Ok(src.addr.to_le_bytes().to_vec()),
            K_INT | K_BOOL if src.as_u64() == 0 => Ok(vec![0; 8]),
            K_INT => Err(format!("{rhs} is an integer: storing it in a pointer needs a cast: (T *){rhs}")),
            _ => Err(format!("{rhs} is {}: cannot be assigned to a pointer", kind_word(&sv))),
        },
        K_FLOAT => {
            let x = match sv.kind {
                K_FLOAT => float_of(src).ok_or_else(|| format!("{rhs}: long double values are not supported"))?,
                K_INT | K_BOOL => {
                    let v = int_of(src);
                    let f = v as f64;
                    if f as i128 != v {
                        return Err(format!("{rhs} = {v} is not exactly representable as a double; cast it: (double){rhs}"));
                    }
                    f
                }
                _ => return Err(format!("{rhs} is {}: cannot be assigned to a floating-point object", kind_word(&sv))),
            };
            match d.size {
                8 => Ok(x.to_le_bytes().to_vec()),
                4 => {
                    let f = x as f32;
                    if (f as f64) != x && !x.is_nan() && sv.size != 4 {
                        return Err(format!("{rhs} = {x} is not exactly representable as a float; cast it: (float){rhs}"));
                    }
                    Ok(f.to_le_bytes().to_vec())
                }
                _ => Err("long double objects are not supported by set".to_string()),
            }
        }
        K_RECORD => {
            if sv.kind != K_RECORD || sv.die != d.die || sv.size != d.size {
                return Err(format!("{rhs} is not a structure of the same type"));
            }
            if src.in_memory {
                mem.read(src.addr, d.size as usize).ok_or_else(|| format!("{rhs} cannot be read at {:#x}", src.addr))
            } else {
                Ok(src.bytes().to_vec())
            }
        }
        K_ARRAY => Err("an array cannot be assigned (C): set one element, a[i] = ...".to_string()),
        _ => Err(format!("an object of this type ({}) cannot be set", kind_word(&d))),
    }
}

/// The 64-bit register a register name writes and the bytes it covers: `rax`..`r15`,
/// `rip`/`pc`, `rsp`/`sp`, `rbp`/`fp`, `eflags` (8 bytes); `eax`..`edi`, `ebp`, `esp`,
/// `r8d`..`r15d` (4 bytes, zero-extended on write as x86-64 does).
pub(crate) fn register_slot(name: &str) -> Option<(&'static str, usize)> {
    const LONG: [&str; 17] = ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip"];
    let name = name.trim();
    if let Some(r) = LONG.iter().find(|r| **r == name) {
        return Some((r, 8));
    }
    let long = match name {
        "pc" => "rip",
        "sp" => "rsp",
        "fp" => "rbp",
        "eflags" | "rflags" => return Some(("eflags", 8)),
        "eax" => "rax",
        "ebx" => "rbx",
        "ecx" => "rcx",
        "edx" => "rdx",
        "esi" => "rsi",
        "edi" => "rdi",
        "ebp" => "rbp",
        "esp" => "rsp",
        _ => {
            let n = name.strip_prefix('r')?.strip_suffix('d')?;
            return LONG.iter().find(|r| r.strip_prefix('r') == Some(n) && n.parse::<u8>().is_ok_and(|k| (8..=15).contains(&k))).map(|r| (*r, 4));
        }
    };
    Some((LONG.iter().find(|r| **r == long)?, if name.len() == 3 && name.starts_with('e') { 4 } else { 8 }))
}

/// A register's new 64 bits when `bytes` (little-endian, of a value of that width) are
/// written to it: 8 bytes replace it, 4 are zero-extended (as a 32-bit write does), fewer
/// replace only the low bytes.
pub(crate) fn merge_register(old: u64, bytes: &[u8]) -> u64 {
    let n = bytes.len().min(8);
    let mut b = [0u8; 8];
    b[..n].copy_from_slice(&bytes[..n]);
    let v = u64::from_le_bytes(b);
    match n {
        8 | 4 => v,
        0 => old,
        _ => (old & !((1u64 << (8 * n)) - 1)) | v,
    }
}

fn set_register(regs: &mut UserRegs, name: &str, v: u64) -> bool {
    let r = match name {
        "rax" => &mut regs.rax,
        "rbx" => &mut regs.rbx,
        "rcx" => &mut regs.rcx,
        "rdx" => &mut regs.rdx,
        "rsi" => &mut regs.rsi,
        "rdi" => &mut regs.rdi,
        "rbp" | "fp" => &mut regs.rbp,
        "rsp" | "sp" => &mut regs.rsp,
        "r8" => &mut regs.r8,
        "r9" => &mut regs.r9,
        "r10" => &mut regs.r10,
        "r11" => &mut regs.r11,
        "r12" => &mut regs.r12,
        "r13" => &mut regs.r13,
        "r14" => &mut regs.r14,
        "r15" => &mut regs.r15,
        "rip" | "pc" => &mut regs.rip,
        "eflags" => &mut regs.eflags,
        _ => return false,
    };
    *r = v;
    true
}

/// Writes `bytes` (a value of the register's width or less) to register `reg` (a 64-bit
/// name, `register_slot`) of thread `tid`: returns the old and new 64 bits.
pub(crate) fn write_register(t: &mut Target, tid: Tid, reg: &str, bytes: &[u8]) -> Result<(u64, u64, UserRegs), Failure> {
    let mut regs = t.regs(tid).map_err(crate::exec::target_failure)?;
    let old = crate::session::reg_value(&regs, reg).ok_or_else(|| Failure::new("usage", format!("unknown register ${reg}")))?;
    let new = merge_register(old, bytes);
    if !set_register(&mut regs, reg, new) {
        return Err(Failure::new("usage", format!("unknown register ${reg}: settable are rax..r15 (eax.., r8d..), rip/pc, rsp/sp, rbp/fp, eflags")));
    }
    t.set_regs(tid, &regs).map_err(crate::exec::target_failure)?;
    Ok((old, new, regs))
}

/// The answer of a `set` that wrote register `reg` of `tid`.
#[allow(clippy::too_many_arguments)]
fn register_set_doc(s: &mut Session, tid: Tid, lhs: &str, rhs: &str, reg: &str, old: u64, new: u64, regs: UserRegs) -> Doc {
    if let Some(c) = s.current.as_mut() {
        if let Some(th) = c.threads.iter_mut().find(|x| x.tid == tid) {
            th.regs = Some(regs);
        }
        c.bts.remove(&tid);
    }
    mark_modified(s, "set", format!("set {lhs} = {rhs}"));
    let mut d = Doc::new("set", format!("set {lhs} = {rhs}: {old:#x} -> {new:#x}"), Json::obj().with("lvalue", lhs).with("register", reg).with("old", hex(old)).with("new", hex(new)).with("modified", true));
    d.note(format!("note: ${reg} of {} now holds {new:#x}; backtraces are computed again from the new registers", s.threads.name(tid)));
    d
}

/// `ldb set <lvalue> = <expr> [--frame F]`.
pub fn cmd_set(shared: &Shared, tg: &mut Option<Target>, a: &Args) -> CmdResult {
    let mut s = shared.lock();
    let t = live(&s, tg, "set")?;
    let text = a.pos.join(" ");
    let (lhs, rhs) = split_assign(&text).ok_or_else(|| Failure::new("usage", format!("set needs an assignment <lvalue> = <expr>, not {text:?}")).fix("ldb set 'depth = 5' | ldb set 'p->refs = 1' | ldb set '$rax = 0'"))?;
    let (tid, n) = match a.get("frame") {
        Some(f) => s.parse_frame(f, a.get("thread"))?,
        None => (s.pick_thread(a.get("thread"))?, 0),
    };
    s.bt(Some(t), tid, n + 2)?;
    let fid = s.frame_id(tid, n);
    let rv = pexpr::evaluate_in_frame(&s, t, tid, n, &fid, &rhs)?;
    // A register of frame 0.
    if let Some(reg) = lhs.strip_prefix('$') {
        if n != 0 {
            return Err(Failure::new("unavailable", "registers can be set in frame 0 only (a caller's registers are reconstructed by the unwinder)").fix(format!("ldb set '${reg} = {rhs}'")));
        }
        let v = match rv.value.cls.kind {
            K_INT | K_BOOL | K_PTR => rv.value.as_u64(),
            _ => return Err(Failure::new("usage", format!("{rhs} is {}: a register takes an integer or a pointer", kind_word(&rv.value.cls)))),
        };
        let Some((long, width)) = register_slot(reg) else {
            return Err(Failure::new("usage", format!("unknown register ${reg}: settable are rax..r15 (eax.., r8d..), rip/pc, rsp/sp, rbp/fp, eflags")));
        };
        let (old, new, regs) = write_register(t, tid, long, &v.to_le_bytes()[..width])?;
        return Ok(register_set_doc(&mut s, tid, &lhs, &rhs, long, old, new, regs));
    }
    let lv = pexpr::evaluate_in_frame(&s, t, tid, n, &fid, &lhs)?;
    if !lv.value.in_memory && pexpr::plain_name(&lhs) {
        // A variable that lives in a register at this pc: write the register (frame 0).
        if let Some(reg) = crate::vars::var_register(&s, t, tid, n, lhs.trim()) {
            if n != 0 {
                return Err(Failure::new("unavailable", format!("{lhs} is kept in register {reg} in frame f{n}: a caller's registers are reconstructed by the unwinder, so only frame 0's can be set"))
                    .fix("set it where its function is frame 0: a breakpoint in that function, then ldb set"));
            }
            let bytes = {
                let mut mem = LiveMem::new(t);
                assign_bytes(&lv.value, &rv.value, &rhs, &mut mem).map_err(|m| Failure::new("usage", format!("cannot set {lhs}: {m}")).fix(format!("ldb print '{lhs}' and ldb print '{rhs}' (their types)")))?
            };
            let (old, new, regs) = write_register(t, tid, reg, &bytes)?;
            let mut d = register_set_doc(&mut s, tid, &lhs, &rhs, reg, old, new, regs);
            d.head_text = format!("set {lhs} = {rhs} (in register {reg}): {old:#x} -> {new:#x}");
            return Ok(d);
        }
    }
    if lv.expr.result().flags & ldb_cexpr::consts::NF_BITS != 0 {
        return Err(Failure::new("unavailable", format!("{lhs} is a bit field: set writes whole bytes; write the word that holds it through a cast pointer")).fix(format!("ldb print '&{lhs}' is refused for bit fields: print the structure, then ldb set '*(unsigned int *)<address> = <value>'")));
    }
    let v = lv.value;
    if !v.in_memory {
        return Err(Failure::new("unavailable", format!("{lhs} is not an object in memory (a computed value, a constant, or a value split over registers at this pc): set writes memory or one register")).fix("set an lvalue: a variable in memory or in one register, p->field, a[i], *(int *)0x4052a0; or a register of frame 0: ldb set '$rbx = ...' (ldb regs)"));
    }
    if v.count > 0 {
        return Err(Failure::new("usage", format!("{lhs} is {} objects (@): set one of them", v.count)));
    }
    let size = v.cls.size as usize;
    let bytes = {
        let mut mem = LiveMem::new(t);
        assign_bytes(&v, &rv.value, &rhs, &mut mem).map_err(|m| Failure::new("usage", format!("cannot set {lhs}: {m}")).fix(format!("ldb print '{lhs}' and ldb print '{rhs}' (their types)")))?
    };
    let old = t.read_memory(v.addr, size).ok().filter(|m| m.is_complete()).map(|m| m.data);
    t.write_memory(v.addr, &bytes).map_err(|e| Failure::new("target", format!("cannot write {size} bytes at {:#x}: {e}", v.addr)))?;
    let new = t.read_memory(v.addr, size).ok().filter(|m| m.is_complete()).map(|m| m.data).unwrap_or_else(|| bytes.clone());
    let (old_text, new_text) = {
        let mut mem = LiveMem::new(t);
        (old.as_ref().map(|b| pexpr::render_bytes(&lv, b, &mut mem, VALUE_BYTES)).unwrap_or_else(|| "<unreadable>".into()), pexpr::render_bytes(&lv, &new, &mut mem, VALUE_BYTES))
    };
    crate::watch::refresh_values(&mut s, t);
    mark_modified(&mut s, "set", format!("set {lhs} = {rhs}"));
    let mut d = Doc::new(
        "set",
        format!("set {lhs} = {rhs}: {old_text} -> {new_text}"),
        Json::obj()
            .with("frame", fid.as_str())
            .with("lvalue", lhs.as_str())
            .with("expr", rhs.as_str())
            .with("addr", hex(v.addr))
            .with("size", size)
            .with("old", old_text.as_str())
            .with("new", new_text.as_str())
            .with("modified", true),
    );
    d.note(format!("note: wrote {size} byte{} at {:#x}; the status line says MODIFIED until the process ends", if size == 1 { "" } else { "s" }, v.addr));
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_and_assignments_parse() {
        assert_eq!(parse_call("f()").unwrap(), ("f".to_string(), Vec::<String>::new()));
        assert_eq!(parse_call(" dump(prog, (int)i, a[1], g(1,2)) ").unwrap().1, vec!["prog", "(int)i", "a[1]", "g(1,2)"]);
        assert_eq!(parse_call("trl::dump_function(*prog, 3)").unwrap().0, "trl::dump_function");
        assert!(parse_call("f").is_err());
        assert!(parse_call("1+f(2)").is_err());
        assert_eq!(split_args("'a', \"b,c\", x"), vec!["'a'", "\"b,c\"", "x"]);
        assert_eq!(split_assign("depth = 5"), Some(("depth".into(), "5".into())));
        assert_eq!(split_assign("f.code[122].a = 124"), Some(("f.code[122].a".into(), "124".into())));
        assert_eq!(split_assign("x = a == b"), Some(("x".into(), "a == b".into())));
        assert_eq!(split_assign("a[i==1] = b<=c"), Some(("a[i==1]".into(), "b<=c".into())));
        assert_eq!(split_assign("x == 1"), None);
        assert_eq!(split_assign("= 1"), None);
        assert_eq!(pointer_hint("(struct node *) 0x4052a0"), Some("ldb print '*(struct node *)0x4052a0' (what it points to)".into()));
        assert_eq!(pointer_hint("0x4052a0 \"abc\""), None);
        assert!(fits_signed(-128, 8) && !fits_signed(128, 8) && fits_unsigned(255, 8) && !fits_unsigned(-1, 8));
    }
}
