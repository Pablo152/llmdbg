//! `print <expression>`: C and C++ expressions (ldb-cexpr) compiled in the context of the
//! selected frame's unit and evaluated against the stopped process.
//!
//! - Compiling asks for identifiers, named types and other units. Identifiers are looked
//!   up as `print <name>` does: the frame's variables (ldb-scope, innermost scope first),
//!   then a global of that name in the loaded modules (symbol index), then a function.
//!   Types come from the symbol index, units as `vars::render_root` switches them.
//! - The type references an expression holds are section offsets of one DWARF "domain"
//!   (one ELF file, or one split unit's file). A global of another module or split file
//!   cannot be typed in the frame's unit: the expression is then compiled again with that
//!   global's unit as its context (the frame's locals are then out of reach: an expression
//!   mixing both is refused with a clear message).
//! - Evaluating asks for each identifier's location (ldb-expr against the unwound frame,
//!   exactly as `args`/`locals` locate variables), memory and registers.
//! - Values whose type DWARF spells are rendered by ldb-fmt through `vars::render_root`,
//!   so the budget, the elision handles (`#vN`, `ldb more vN`) and the C++ containers work
//!   as for `print <name>`; computed values (`a + 1`, `&x`, casts to base types) are
//!   written by ldb-cexpr's `show`.

use crate::frames::{LiveMem, Mem};
use crate::index::UnitIdx;
use crate::modules::Module;
use crate::out::Failure;
use crate::session::Session;
use crate::vars::{self, FrameScope, Located, ValCtx};
use ldb_cexpr::consts::*;
use ldb_cexpr::eval::Value;
use ldb_cexpr::{compile, eval, show, Error as XErr, Kind, Reply, Request, TypeRef, VarLoc};
use ldb_symbols::{REF_INFO, REF_NONE, REF_SIG8, REF_SUP, REF_UNIT, SRC_INFO, SRC_TYPES};
use ldb_target::Target;
use std::path::PathBuf;
use std::sync::Arc;

/// gdb's output formats `print/x` and `print/r`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrintFormat {
    /// `/x`: integers, pointers, booleans and characters in hexadecimal.
    pub hex: bool,
    /// `/r`: raw, the members of C++ standard-library types instead of their contents.
    pub raw: bool,
}

impl PrintFormat {
    /// Parses the letters after `print/` (`x`, `r`, `xr`).
    pub fn parse(letters: &str) -> Result<PrintFormat, Failure> {
        let mut f = PrintFormat::default();
        for c in letters.chars() {
            match c {
                'x' => f.hex = true,
                'r' => f.raw = true,
                _ => {
                    return Err(Failure::new("usage", format!("unknown print format /{letters}: ldb knows /x (hexadecimal scalars) and /r (raw: no C++ container printing)")).fix("ldb print/x <expr> | ldb print/r <expr>"))
                }
            }
        }
        if letters.is_empty() {
            return Err(Failure::new("usage", "print/ needs a format letter (/x or /r)").fix("ldb print/x <expr>"));
        }
        Ok(f)
    }

    pub fn is_default(&self) -> bool {
        !self.hex && !self.raw
    }
}

/// A C identifier, or a qualified C++ name (`ns::C::x`): `print` shows these exactly as
/// it did before expressions (`args`/`locals` rendering, the location line).
pub fn plain_name(t: &str) -> bool {
    !t.is_empty()
        && t.split("::").all(|p| {
            let mut c = p.chars();
            matches!(c.next(), Some(x) if x.is_ascii_alphabetic() || x == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
        })
}

/// The result of `print <expression>`.
pub struct Printed {
    /// The value's text (session handles `#vN` already registered).
    pub value: String,
    pub truncated: bool,
    /// `memory 0x... (sym+0x8)` for a value in memory, `None` for a computed one.
    pub location: Option<String>,
    pub notes: Vec<String>,
}

/// The unit an expression is compiled and rendered in.
#[derive(Clone)]
pub(crate) struct Home {
    pub(crate) m: Arc<Module>,
    pub(crate) path: PathBuf,
    pub(crate) ux: Arc<UnitIdx>,
    pub(crate) cxx: bool,
    /// It is the frame's unit (its variables can be named).
    pub(crate) frame: bool,
}

impl Home {
    pub(crate) fn same_domain(&self, path: &std::path::Path, ux: &UnitIdx) -> bool {
        self.path == path && self.ux.domain == ux.domain
    }
}

/// What a name is.
pub(crate) enum Found {
    Local(ldb_scope::Var),
    Global { home: Home, ty: Option<TypeRef>, addr: u64 },
    Function(u64),
    None,
}

/// Why a compilation stopped before an expression was made.
enum Stop {
    Err(XErr),
    /// Compile again with this context (a global of another module or split file).
    Rehome(Home),
    Fail(Failure),
}

/// The frame's identifiers and how to answer for them.
pub(crate) struct Names<'a> {
    pub(crate) s: &'a Session,
    pub(crate) fs: Option<&'a FrameScope>,
    /// Names of `fs.vars`, in order.
    pub(crate) var_names: Vec<String>,
}

/// A ldb-scope type reference as an ldb-fmt one (as `vars::render` maps them).
pub(crate) fn type_ref(ty: ldb_scope::DieRef, src: u8) -> Option<TypeRef> {
    match ty.kind {
        REF_UNIT | REF_INFO if src == SRC_TYPES => Some(TypeRef::Types(ty.offset)),
        REF_UNIT | REF_INFO => Some(TypeRef::Info(ty.offset)),
        REF_SIG8 => Some(TypeRef::Sig(ty.offset)),
        REF_SUP => Some(TypeRef::Sup(ty.offset)),
        _ => None,
    }
}

impl Names<'_> {
    pub(crate) fn find(&self, name: &str) -> Found {
        if let Some(fs) = self.fs {
            for (v, n) in fs.vars.iter().zip(&self.var_names) {
                if n == name && v.kind != ldb_scope::VAR_UNSPECIFIED && v.ty.kind != REF_NONE {
                    return Found::Local(*v);
                }
            }
        }
        // A global of that name in the loaded modules, as `print <name>` finds it.
        for l in &self.s.modules.loaded {
            let m = &l.module;
            let Some(&(addr, die, unit, src)) = m.index.lookup_variable(&m.elf, name).first() else { continue };
            let Some(ux) = m.index.unit_idx(&m.elf, src, unit) else { continue };
            let ty = ux.resolver(&m.index, &m.elf).and_then(|r| ldb_scope::attrs::describe(r, ux.local(die) as u64).ok()).and_then(|d| type_ref(d.ty, ux.src));
            let cxx = vars::is_cxx(m, src, unit);
            let home = Home { m: m.clone(), path: l.path.clone(), ux, cxx, frame: false };
            return Found::Global { home, ty, addr: addr.wrapping_add(l.bias) };
        }
        match self.s.lookup_function(name).into_iter().find(|f| !f.2) {
            Some(f) => Found::Function(f.0),
            None => Found::None,
        }
    }
}

/// Which DWARF tags a type name of kind `tag` (`TG_*`) may name.
pub(crate) fn tags_for(tag: u8) -> &'static [u16] {
    match tag {
        TG_STRUCT | TG_CLASS => &[0x13, 0x02],
        TG_UNION => &[0x17],
        TG_ENUM => &[0x04],
        _ => &[0x24, 0x13, 0x02, 0x17, 0x04, 0x16],
    }
}

/// A type named `name` in the home domain, definitions first; `want_def`: only a
/// definition (completing a declaration).
pub(crate) fn find_type(home: &Home, tags: &[u16], name: &str, want_def: bool) -> Option<TypeRef> {
    let m = &home.m;
    for (die, _unit, src, decl) in m.index.lookup_type(&m.elf, tags, name) {
        if want_def && decl {
            continue;
        }
        let dom = m.index.split.domain_of(src, die);
        if dom.map(|d| d.0) != home.ux.domain {
            continue;
        }
        let local = die - dom.map(|d| d.1.base(src)).unwrap_or(0);
        return Some(if src == SRC_TYPES { TypeRef::Types(local) } else { TypeRef::Info(local) });
    }
    None
}

/// The definition of the structure declared at `decl` (a reference in the home domain).
pub(crate) fn complete(home: &Home, decl: TypeRef) -> Option<TypeRef> {
    let (src, local) = match decl {
        TypeRef::Info(o) => (SRC_INFO, o),
        TypeRef::Types(o) => (SRC_TYPES, o),
        _ => return None,
    };
    let base = home.ux.domain.and_then(|d| home.m.index.split.domains.get(d as usize)).map(|d| d.base(src)).unwrap_or(0);
    let (name, tag) = home.m.index.entity_name_at(&home.m.elf, local + base, src)?;
    let tags: Vec<u16> = match tag {
        0x13 | 0x02 => vec![0x13, 0x02],
        t => vec![t],
    };
    find_type(home, &tags, &name, true)
}

/// The unit a unit request names (the rule of `vars::render_root`).
pub(crate) fn switch_unit(home: &Home, cur: &UnitIdx, req: Request) -> Option<Arc<UnitIdx>> {
    let r = match req {
        Request::Unit { src, offset } => ldb_fmt::Request::Unit { src, offset },
        Request::UnitOf { src, die } => ldb_fmt::Request::UnitOf { src, die },
        Request::Signature { sig } => ldb_fmt::Request::Signature { sig },
        _ => return None,
    };
    vars::unit_for(&home.m.elf, &home.m.index, cur, r)
}

fn compile_in(n: &Names<'_>, home: &Home, text: &str) -> Result<ldb_cexpr::Expr, Stop> {
    let lang = if home.cxx { LANG_CXX } else { LANG_C };
    let mut c = compile::Compiler::new(text.as_bytes(), lang).map_err(Stop::Err)?;
    let mut cur = home.ux.clone();
    let mut reply = Reply::None;
    for _ in 0..100_000 {
        let Some(ctx) = vars::ctx_of(&home.m.elf, &home.m.index, &cur, &[]) else {
            return Err(Stop::Fail(Failure::new("symbols", "cannot read the unit the expression is compiled in")));
        };
        match compile::run(ctx, &mut c, reply, 10_000).map_err(Stop::Err)? {
            compile::Outcome::Done => return Ok(c.expr),
            compile::Outcome::Continue => reply = Reply::None,
            compile::Outcome::Need(req) => {
                reply = match req {
                    Request::Ident { id } => {
                        let name = String::from_utf8_lossy(c.expr.ident(id as usize)).into_owned();
                        match n.find(&name) {
                            Found::Local(v) => {
                                if !home.frame {
                                    return Err(Stop::Fail(mixed(&name)));
                                }
                                match type_ref(v.ty, home.ux.src) {
                                    Some(ty) => Reply::Var { ty, global: false, loc: VarLoc::Unavailable(UA_OTHER) },
                                    None => Reply::NotFound,
                                }
                            }
                            Found::Global { home: g, ty, .. } => {
                                if !home.same_domain(&g.path, &g.ux) {
                                    return Err(Stop::Rehome(g));
                                }
                                match ty {
                                    Some(ty) => Reply::Var { ty, global: true, loc: VarLoc::Unavailable(UA_OTHER) },
                                    None => Reply::NotFound,
                                }
                            }
                            Found::Function(addr) => Reply::Function { addr },
                            Found::None => Reply::NotFound,
                        }
                    }
                    Request::Type { id } => {
                        let (tag, name) = c.expr.type_name(id as usize);
                        let name = String::from_utf8_lossy(name).into_owned();
                        match find_type(home, tags_for(tag), &name, false) {
                            Some(t) => Reply::Type(t),
                            None => Reply::NotFound,
                        }
                    }
                    Request::Complete { decl } => match complete(home, decl) {
                        Some(t) => Reply::Type(t),
                        None => Reply::NotFound,
                    },
                    Request::Unit { .. } | Request::UnitOf { .. } | Request::Signature { .. } => match switch_unit(home, &cur, req) {
                        Some(u) => {
                            cur = u;
                            Reply::Unit
                        }
                        None => Reply::Unavailable,
                    },
                    _ => Reply::Unavailable,
                };
            }
        }
    }
    Err(Stop::Err(ldb_cexpr::err0(Kind::StepLimit)))
}

fn mixed(name: &str) -> Failure {
    Failure::new(
        "unavailable",
        format!("the expression uses the frame's variable {name:?} and a global of another module or split-DWARF file; types of two DWARF files cannot be combined in one expression"),
    )
    .fix("print the parts separately (ldb print <global>, ldb print <local>)")
}

/// `UA_*` for a variable that cannot be located.
pub(crate) fn ua_of(why: &str) -> u8 {
    if why.contains("entry value") {
        UA_ENTRY_VALUE
    } else if why.starts_with("register") || why.contains("not recovered") {
        UA_REGISTER
    } else if why.contains("optimized out") {
        UA_OPTIMIZED_OUT
    } else {
        UA_OTHER
    }
}

pub(crate) fn var_loc(l: Located) -> VarLoc {
    match l {
        Located::Memory(a) => VarLoc::Memory(a),
        Located::Direct(b, _) if b.len() <= MAX_IMM => {
            let mut data = [0u8; MAX_IMM];
            data[..b.len()].copy_from_slice(&b);
            VarLoc::Bytes { data, len: b.len() as u8 }
        }
        Located::Direct(..) => VarLoc::Unavailable(UA_OTHER),
        Located::Unavailable(why) => VarLoc::Unavailable(ua_of(&why)),
    }
}

/// Up to `size` bytes at `addr`, as many as are readable from the start.
fn read_prefix(mem: &mut dyn Mem, addr: u64, size: usize) -> Option<Vec<u8>> {
    let mut k = size;
    while k > 0 {
        if let Some(b) = mem.read(addr, k) {
            return Some(b);
        }
        k -= 1;
    }
    None
}

/// Evaluates `e`; `phys` is the selected frame (its registers), `tid` its thread.
fn evaluate(n: &Names<'_>, home: &Home, e: &ldb_cexpr::Expr, phys: Option<crate::frames::PhysFrame>, tid: ldb_target::Tid, mem: &mut dyn Mem) -> Result<Value, XErr> {
    let fs = n.fs.filter(|_| home.frame);
    let view = fs.and_then(|f| f.ux.view(&f.module.index, &f.module.elf));
    let thread_regs = n.s.current.as_ref().and_then(|c| c.regs(tid));
    let mut st = eval::start(e);
    let mut reply = Reply::None;
    for _ in 0..100_000 {
        match eval::run(e, &mut st, reply, 10_000)? {
            eval::Outcome::Done(v) => return Ok(v),
            eval::Outcome::Continue => reply = Reply::None,
            eval::Outcome::Need(req) => {
                reply = match req {
                    Request::Ident { id } => {
                        let name = String::from_utf8_lossy(e.ident(id as usize)).into_owned();
                        match n.find(&name) {
                            Found::Local(v) => match (fs, view, type_ref(v.ty, home.ux.src)) {
                                (Some(fs), Some(view), Some(ty)) => Reply::Var { ty, global: false, loc: var_loc(vars::locate_var(fs, view, mem, &v)) },
                                _ => Reply::NotFound,
                            },
                            Found::Global { ty: Some(ty), addr, .. } => Reply::Var { ty, global: true, loc: VarLoc::Memory(addr) },
                            Found::Global { ty: None, .. } => Reply::NotFound,
                            Found::Function(addr) => Reply::Function { addr },
                            Found::None => Reply::NotFound,
                        }
                    }
                    Request::Memory { addr, size } => match read_prefix(mem, addr, size as usize) {
                        Some(b) => {
                            let mut data = [0u8; MAX_READ];
                            let k = b.len().min(MAX_READ);
                            data[..k].copy_from_slice(&b[..k]);
                            Reply::Memory { data, len: k as u8 }
                        }
                        None => Reply::Unavailable,
                    },
                    Request::Register { reg } => {
                        let v = match reg {
                            0..=16 => phys.and_then(|p| p.regs.get(reg)),
                            REG_EFLAGS => thread_regs.map(|r| r.eflags),
                            REG_FS_BASE => thread_regs.map(|r| r.fs_base),
                            REG_GS_BASE => thread_regs.map(|r| r.gs_base),
                            REG_ORIG_RAX => thread_regs.map(|r| r.orig_rax),
                            _ => None,
                        };
                        match v {
                            Some(v) => Reply::Register(v),
                            None => Reply::Unavailable,
                        }
                    }
                    _ => Reply::Unavailable,
                };
            }
        }
    }
    Err(ldb_cexpr::err0(Kind::OutOfFuel))
}

/// A unit to compile in when the frame has none: the first compile unit of the module
/// holding the pc, else of the program.
pub(crate) fn fallback_home(s: &Session, pc: u64) -> Option<Home> {
    let mut cands: Vec<&crate::modules::Loaded> = Vec::new();
    if let Some(l) = s.modules.find(pc) {
        cands.push(l);
    }
    if let Some(main) = &s.modules.main {
        if let Some(l) = s.modules.loaded.iter().find(|l| Arc::ptr_eq(&l.module, main)) {
            cands.push(l);
        }
    }
    cands.extend(s.modules.loaded.iter());
    for l in cands {
        let m = &l.module;
        for u in m.index.units.iter().filter(|u| u.src == SRC_INFO && u.flags & (ldb_symbols::UF_NEEDS_DWO | ldb_symbols::UF_TYPE_UNIT) == 0) {
            if let Some(ux) = m.index.unit_idx(&m.elf, u.src, u.offset) {
                let cxx = vars::is_cxx(m, u.src, u.offset);
                return Some(Home { m: m.clone(), path: l.path.clone(), ux, cxx, frame: false });
            }
        }
    }
    None
}

/// `symbol+0x8` for a static address, when a symbol covers it.
fn data_sym(s: &Session, a: u64) -> Option<String> {
    let l = s.modules.find(a)?;
    let la = a.wrapping_sub(l.bias);
    let h = l.module.index.function_at(&l.module.elf, la)?;
    let off = la.wrapping_sub(h.low);
    Some(if off == 0 { h.name } else { format!("{}+{off:#x}", h.name) })
}

/// Hexadecimal text of a scalar value (`/x`), `None` for other values.
fn hex_text(v: &Value) -> Option<String> {
    if !matches!(v.cls.kind, K_INT | K_BOOL | K_PTR) || v.count > 0 || !(v.loaded || !v.in_memory) {
        return None;
    }
    let size = v.cls.size.clamp(1, 8);
    let mask = if size >= 8 { u64::MAX } else { (1u64 << (size * 8)) - 1 };
    Some(format!("{:#x}", v.as_u64() & mask))
}

/// Evaluates and renders `text` in display frame `n` of `tid`.
#[allow(clippy::too_many_arguments)]
pub fn print(s: &mut Session, t: &Target, tid: ldb_target::Tid, n: usize, frame_id: &str, text: &str, fmt: PrintFormat, budget: usize) -> Result<Printed, Failure> {
    let fs = vars::frame_scope(s, tid, n).ok();
    let phys = s.current.as_ref().and_then(|c| c.bts.get(&tid)).and_then(|bt| bt.frames.get(n).and_then(|f| bt.phys.get(f.phys)).copied());
    print_in(s, t, tid, fs.as_ref(), phys, frame_id, text, fmt, budget)
}

#[allow(clippy::too_many_arguments)]
fn print_in(s: &mut Session, t: &Target, tid: ldb_target::Tid, fs: Option<&FrameScope>, phys: Option<crate::frames::PhysFrame>, frame_id: &str, text: &str, fmt: PrintFormat, budget: usize) -> Result<Printed, Failure> {
    let var_names: Vec<String> = match fs {
        Some(f) => {
            let view = f.ux.view(&f.module.index, &f.module.elf);
            f.vars.iter().map(|v| view.and_then(|w| w.name(v.name)).unwrap_or_default()).collect()
        }
        None => Vec::new(),
    };
    let mut home = match fs {
        Some(f) => Home { m: f.module.clone(), path: f.path.clone(), ux: f.ux.clone(), cxx: f.cxx, frame: true },
        None => fallback_home(s, phys.map(|p| p.lookup_pc()).unwrap_or(0)).ok_or_else(|| {
            Failure::new("symbols", "no module here has DWARF type information to evaluate an expression in").fix("ldb regs | ldb mem <address-expr> [length] (registers and memory need no types)")
        })?,
    };
    let (expr, value) = {
        let names = Names { s, fs, var_names };
        let mut tries = 0;
        let expr = loop {
            tries += 1;
            match compile_in(&names, &home, text) {
                Ok(e) => break e,
                Err(Stop::Err(e)) => return Err(expr_failure(text, e, frame_id, fs.is_some(), home.cxx)),
                Err(Stop::Fail(f)) => return Err(f),
                Err(Stop::Rehome(h)) if tries < 4 => home = h,
                Err(Stop::Rehome(_)) => return Err(mixed("?")),
            }
        };
        let mut mem = LiveMem::new(t);
        let v = evaluate(&names, &home, &expr, phys, tid, &mut mem).map_err(|e| expr_failure(text, e, frame_id, fs.is_some(), home.cxx))?;
        (expr, v)
    };
    let mut notes = Vec::new();
    let location = value.in_memory.then(|| match data_sym(s, value.addr) {
        Some(sym) => format!("memory {:#x} ({sym})", value.addr),
        None => format!("memory {:#x}", value.addr),
    });
    if fmt.hex {
        if let Some(h) = hex_text(&value) {
            return Ok(Printed { value: h, truncated: false, location, notes });
        }
        notes.push("note: /x shows integers, pointers and booleans in hexadecimal; this value is shown as usual".to_string());
    }
    let plan = show::plan(&expr, &value).map_err(|e| expr_failure(text, e, frame_id, fs.is_some(), home.cxx))?;
    let mut cfg = vars::config(home.cxx, vars::Style::Full);
    cfg.containers = !fmt.raw;
    let mut mem = LiveMem::new(t);
    let small = |e: &ldb_cexpr::Expr, v: &Value| {
        let mut buf = [0u8; 512];
        let k = show::text(e, v, &mut buf);
        String::from_utf8_lossy(&buf[..k]).into_owned()
    };
    let (value_text, cut, ctx) = match plan {
        show::Show::Fmt(root) => {
            let direct: Vec<u8> = if root.loc.direct { value.bytes().to_vec() } else { Vec::new() };
            let (txt, cut) = vars::render_root(&home.m.elf, &home.m.index, &home.ux, root, &direct, cfg, budget, &mut mem);
            (txt, cut, Some(ValCtx { module: home.path.clone(), src: home.ux.src, unit: home.ux.voff, direct, cxx: home.cxx }))
        }
        show::Show::Text => (small(&expr, &value), false, None),
        show::Show::TextCstr(root) => {
            let head = small(&expr, &value);
            let (txt, cut) = vars::render_root(&home.m.elf, &home.m.index, &home.ux, root, &[], cfg, budget.saturating_sub(head.len() + 1).max(16), &mut mem);
            (format!("{head} {txt}"), cut, Some(ValCtx { module: home.path.clone(), src: home.ux.src, unit: home.ux.voff, direct: Vec::new(), cxx: home.cxx }))
        }
    };
    let value_text = vars::register_handles(&mut s.vhandles, &value_text, ctx.as_ref());
    Ok(Printed { value: value_text, truncated: cut, location, notes })
}

/// An expression evaluated for `ldb watch` and `ldb call`: the compiled expression, its
/// value, the unit it was compiled in, and whether it needed the frame (a variable of the
/// frame, `this` or a register): then its result is only meaningful in that frame.
pub(crate) struct Evaluated {
    pub(crate) expr: Box<ldb_cexpr::Expr>,
    pub(crate) value: Value,
    pub(crate) home: Home,
    pub(crate) frame_used: bool,
}

/// Compiles and evaluates `text` in display frame `n` of `tid` (its backtrace computed),
/// as `print` does, without rendering it.
pub(crate) fn evaluate_in_frame(s: &Session, t: &Target, tid: ldb_target::Tid, n: usize, frame_id: &str, text: &str) -> Result<Evaluated, Failure> {
    let fs = vars::frame_scope(s, tid, n).ok();
    let phys = s.current.as_ref().and_then(|c| c.bts.get(&tid)).and_then(|bt| bt.frames.get(n).and_then(|f| bt.phys.get(f.phys)).copied());
    let fs = fs.as_ref();
    let var_names: Vec<String> = match fs {
        Some(f) => {
            let view = f.ux.view(&f.module.index, &f.module.elf);
            f.vars.iter().map(|v| view.and_then(|w| w.name(v.name)).unwrap_or_default()).collect()
        }
        None => Vec::new(),
    };
    let mut home = match fs {
        Some(f) => Home { m: f.module.clone(), path: f.path.clone(), ux: f.ux.clone(), cxx: f.cxx, frame: true },
        None => fallback_home(s, phys.map(|p| p.lookup_pc()).unwrap_or(0)).ok_or_else(|| {
            Failure::new("symbols", "no module here has DWARF type information to evaluate an expression in").fix("ldb regs | ldb mem <address-expr> [length] (registers and memory need no types)")
        })?,
    };
    let names = Names { s, fs, var_names };
    let mut tries = 0;
    let expr = loop {
        tries += 1;
        match compile_in(&names, &home, text) {
            Ok(e) => break e,
            Err(Stop::Err(e)) => return Err(expr_failure(text, e, frame_id, fs.is_some(), home.cxx)),
            Err(Stop::Fail(f)) => return Err(f),
            Err(Stop::Rehome(h)) if tries < 4 => home = h,
            Err(Stop::Rehome(_)) => return Err(mixed("?")),
        }
    };
    let mut mem = LiveMem::new(t);
    let value = evaluate(&names, &home, &expr, phys, tid, &mut mem).map_err(|e| expr_failure(text, e, frame_id, fs.is_some(), home.cxx))?;
    // A register, or an identifier that is one of the frame's variables (`this` too).
    let mut frame_used = text.contains('$');
    for id in 0..expr.nidents {
        let name = String::from_utf8_lossy(expr.ident(id)).into_owned();
        if home.frame && matches!(names.find(&name), Found::Local(_)) {
            frame_used = true;
        }
    }
    Ok(Evaluated { expr: Box::new(expr), value, home, frame_used })
}

/// Renders `bytes` as a value of the type `e` gave (`ldb watch` old and new values, `ldb
/// call` results): as `print` shows it, elision handles removed, at most `budget` bytes.
pub(crate) fn render_bytes(e: &Evaluated, bytes: &[u8], mem: &mut dyn Mem, budget: usize) -> String {
    let mut v = e.value;
    v.in_memory = false;
    v.loaded = true;
    v.count = 0;
    let n = bytes.len().min(MAX_IMM);
    v.data = [0; MAX_IMM];
    v.data[..n].copy_from_slice(&bytes[..n]);
    v.len = n;
    let small = |v: &Value| {
        let mut buf = [0u8; 512];
        let k = show::text(&e.expr, v, &mut buf);
        String::from_utf8_lossy(&buf[..k]).into_owned()
    };
    let h = &e.home;
    let cfg = vars::config(h.cxx, vars::Style::Full);
    let raw = match show::plan(&e.expr, &v) {
        Ok(show::Show::Fmt(root)) => vars::render_root(&h.m.elf, &h.m.index, &h.ux, root, bytes, cfg, budget, mem).0,
        Ok(show::Show::Text) => small(&v),
        Ok(show::Show::TextCstr(root)) => {
            let head = small(&v);
            let (t, _) = vars::render_root(&h.m.elf, &h.m.index, &h.ux, root, &[], cfg, budget.saturating_sub(head.len() + 1).max(16), mem);
            format!("{head} {t}")
        }
        Err(_) => bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
    };
    vars::strip_handles(&raw)
}

/// The error of an expression: ldb-cexpr's gdb-like message, the expression with the
/// offending part marked, and the command that helps.
pub fn expr_failure(text: &str, e: XErr, frame_id: &str, has_scope: bool, cxx: bool) -> Failure {
    let mut buf = [0u8; 512];
    let k = show::message(text.as_bytes(), e, &mut buf);
    let mut msg = String::from_utf8_lossy(&buf[..k]).into_owned();
    let (mut a, b) = (e.start as usize, e.end as usize);
    let part = if a <= b && b <= text.len() { &text[a..b] } else { "" };
    if e.kind == Kind::NoMember {
        // Point at the member name, not at the whole `p->name`.
        a = b - (part.len() - part.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_').len());
    }
    if a <= b && b <= text.len() && (b > a || a > 0) {
        let width = (b - a).max(1);
        msg.push_str(&format!("\n  {text}\n  {}{}", " ".repeat(a), "^".repeat(width)));
    }
    let syntax = matches!(
        e.kind,
        Kind::Empty
            | Kind::TooLong
            | Kind::BadChar
            | Kind::BadNumber
            | Kind::NumberTooLarge
            | Kind::BadEscape
            | Kind::Unterminated
            | Kind::UnknownRegister
            | Kind::ExpectedOperand
            | Kind::ExpectedOperator
            | Kind::ExpectedMember
            | Kind::Unbalanced
            | Kind::MissingColon
            | Kind::TooComplex
            | Kind::TooDeep
    );
    let (code, fix) = match e.kind {
        Kind::NoSymbol if has_scope => ("not-found", format!("ldb locals --frame {frame_id} | ldb args --frame {frame_id} (the names in scope)")),
        Kind::NoSymbol => ("not-found", format!("ldb info {part} (is it a function or a global?)")),
        Kind::NoType => ("not-found", "ldb help print (type names: base types, struct/union/enum names, typedefs)".to_string()),
        Kind::NoMember | Kind::NotStruct => {
            // The members of the object on the left.
            let mut base = part.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_').trim_end();
            let arrow = base.ends_with("->");
            base = base.trim_end_matches("->").trim_end_matches('.').trim_end();
            if base.is_empty() {
                ("usage", "ldb help print".to_string())
            } else if e.kind == Kind::NotStruct {
                ("usage", format!("ldb print '{base}' (its type and value)"))
            } else if arrow {
                ("not-found", format!("ldb print '*{base}' (shows its members)"))
            } else {
                ("not-found", format!("ldb print '{base}' (shows its members)"))
            }
        }
        Kind::NotPointer => {
            // The object that is not a pointer: before `->`, `[`, or after a leading `*`.
            let base = match part.rfind("->") {
                Some(i) => &part[..i],
                None => match part.find('[') {
                    Some(i) => &part[..i],
                    None => part.strip_prefix('*').unwrap_or(part),
                },
            }
            .trim();
            if cxx && part.contains('[') && !part.contains("->") {
                ("usage", format!("ldb print '{base}' (its type and value; [i] works on pointers, arrays, std::vector, std::array, std::span, std::deque, strings and smart pointers)"))
            } else {
                ("usage", format!("ldb print '{base}' (its type and value)"))
            }
        }
        Kind::IndexRange | Kind::IndexNegative => ("usage", format!("ldb print '{}' (its length and elements)", cx_object(part))),
        Kind::Corrupt => ("target", format!("ldb print/r '{}' (its raw members)", cx_object(part))),
        Kind::NoValue => ("unavailable", format!("ldb print '{}' (its state)", cx_object(part))),
        Kind::CxxUnsupported => ("usage", format!("ldb print '{}' (lists its elements)", cx_object(part))),
        Kind::MethodCall => ("usage", format!("ldb print '{}' (a container shows its length and elements; index it with [i])", cx_object(part))),
        Kind::Call => ("usage", call_fix(text, a)),
        Kind::Assignment if crate::call::split_assign(text).is_some() => ("usage", format!("ldb set '{}' (writes it: the status line then says MODIFIED)", text.trim())),
        Kind::Memory => ("target", format!("ldb info {:#x} (what that address is)", e.aux)),
        Kind::OptimizedOut | Kind::Register | Kind::NotInMemory => ("unavailable", format!("ldb args --frame {frame_id} | ldb regs --frame {frame_id}")),
        Kind::TypeUnavailable | Kind::BadDwarf => ("symbols", "ldb print <name> (each variable alone)".to_string()),
        Kind::UnexpectedReply | Kind::BadReply | Kind::WrongUnit | Kind::BadContext | Kind::StepLimit | Kind::Finished | Kind::NotCompiled | Kind::OutOfFuel => {
            ("internal", "ldb print <name> (each variable alone)".to_string())
        }
        _ if syntax => ("usage", "quote the expression for the shell: ldb print 'p->next->key' (C syntax; no calls or assignments)".to_string()),
        _ => ("usage", "ldb help print".to_string()),
    };
    Failure::new(code, msg).fix(fix)
}

/// The fix of an expression that calls a function (the call's `(` at byte `at`): `ldb
/// call` runs it in the program; inside a larger expression, run the call first.
fn call_fix(text: &str, at: usize) -> String {
    let t = text.trim();
    if crate::call::parse_call(t).is_ok() {
        return format!("ldb call '{t}' (runs it in the program: the status line then says MODIFIED)");
    }
    // The call alone: the name before `(` and the arguments up to the matching `)`.
    let b = text.as_bytes();
    let open = (at..b.len()).find(|&i| b[i] == b'(').unwrap_or(b.len());
    let mut start = open;
    while start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_' || b[start - 1] == b':') {
        start -= 1;
    }
    let mut depth = 0i32;
    let mut end = None;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    match end {
        Some(e) if start < open => format!("ldb call '{}' first (runs it in the program), then use the value it returns", &text[start..e]),
        _ => "ldb call 'f(args)' runs a function of the program; an expression only reads".to_string(),
    }
}

/// The C++ object an operator applies to, from the text of the failing node: `v` of
/// `v[i]` (and `v[i]@n`), `p` of `*p` and `p->m`, `v` of the method call `v.size(`.
fn cx_object(part: &str) -> &str {
    let mut p = part.trim();
    if let Some(i) = p.rfind('@') {
        p = p[..i].trim_end();
    }
    p = p.strip_suffix('(').unwrap_or(p).trim_end();
    if let Some(rest) = p.strip_suffix(']') {
        let mut depth = 0;
        for (i, c) in rest.char_indices().rev() {
            match c {
                ']' => depth += 1,
                '[' if depth == 0 => return rest[..i].trim(),
                '[' => depth -= 1,
                _ => {}
            }
        }
    }
    // The last member access (`q->v.at`: `q->v`).
    match (p.rfind("->"), p.rfind('.')) {
        (Some(a), Some(d)) => return p[..a.max(d)].trim(),
        (Some(i), None) | (None, Some(i)) => return p[..i].trim(),
        (None, None) => {}
    }
    p.strip_prefix('*').unwrap_or(p).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names() {
        assert!(plain_name("counter"));
        assert!(plain_name("geo::g_scale"));
        assert!(plain_name("_x1"));
        assert!(!plain_name("items[2]"));
        assert!(!plain_name("a->b"));
        assert!(!plain_name("1x"));
        assert!(!plain_name(""));
        assert!(!plain_name("a::"));
    }

    #[test]
    fn formats() {
        assert_eq!(PrintFormat::parse("x").unwrap(), PrintFormat { hex: true, raw: false });
        assert_eq!(PrintFormat::parse("rx").unwrap(), PrintFormat { hex: true, raw: true });
        assert!(PrintFormat::parse("q").is_err());
        assert!(PrintFormat::parse("").is_err());
    }

    #[test]
    fn errors_point_at_the_column() {
        let e = ldb_cexpr::err(Kind::NoMember, 0, 13);
        let f = expr_failure("g_head->nosuch", ldb_cexpr::Error { end: 14, ..e }, "e1.f0", true, false);
        assert_eq!(f.message, "There is no member named nosuch.\n  g_head->nosuch\n          ^^^^^^");
        assert_eq!(f.fix.as_deref(), Some("ldb print '*g_head' (shows its members)"));
        let f = expr_failure("itmes[2]", ldb_cexpr::err(Kind::NoSymbol, 0, 5), "e1.f0", true, false);
        assert!(f.message.starts_with("No symbol \"itmes\" in current context.\n  itmes[2]\n  ^^^^^"), "{}", f.message);
        assert_eq!(f.code, "not-found");
    }

    #[test]
    fn container_errors_name_the_container() {
        assert_eq!(cx_object("v[7]"), "v");
        assert_eq!(cx_object("vv[1][7]"), "vv[1]");
        assert_eq!(cx_object("m[k[2]]"), "m");
        assert_eq!(cx_object("v[2]@4"), "v");
        assert_eq!(cx_object("*p"), "p");
        assert_eq!(cx_object("p->x"), "p");
        assert_eq!(cx_object("box.items.size("), "box.items");
        assert_eq!(cx_object("q->v.at ("), "q->v");
        let e = ldb_cexpr::Error { aux: 5, aux2: 7, what: 1, ..ldb_cexpr::err(Kind::IndexRange, 0, 4) }; // what: KIND_VECTOR
        let f = expr_failure("v[7]", e, "e1.f0", true, true);
        assert_eq!(f.message, "index 7 out of range: std::vector of length 5\n  v[7]\n  ^^^^");
        assert_eq!(f.fix.as_deref(), Some("ldb print 'v' (its length and elements)"));
        let f = expr_failure("v.size()", ldb_cexpr::err(Kind::MethodCall, 0, 7), "e1.f0", true, true);
        assert!(f.message.starts_with("method calls are not supported"), "{}", f.message);
        assert_eq!(f.fix.as_deref(), Some("ldb print 'v' (a container shows its length and elements; index it with [i])"));
    }
}
