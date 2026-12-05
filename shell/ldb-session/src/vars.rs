//! Variables: `args`, `locals`, `print <name>` and the arguments shown in backtraces.
//!
//! The pieces, all request/reply core crates driven here against the stopped process:
//!
//! 1. ldb-scope walks the scopes containing the frame's pc (pc-1 for caller frames) from
//!    the function's DIE (found in the symbol index) and yields each scope's variables
//!    with their location at that pc. Scopes are grouped into inline frames the way the
//!    backtrace shows them (each inlined call or function closes a frame).
//! 2. Each location expression runs on ldb-expr, answered from the frame: registers as
//!    recovered by the unwinder (unknown -> the variable is unavailable, never a wrong
//!    value), the CFA, the frame base (the function's `DW_AT_frame_base`, itself an
//!    expression), process memory through the same page cache as the unwinder.
//!    `DW_OP_entry_value` needs the caller's call-site value, which is not recovered yet:
//!    such variables show `<optimized out: needs entry value>`.
//! 3. ldb-fmt renders the value by its DWARF type under a byte budget, asking for memory
//!    and for other units as needed. Pointers are not followed (PRD F-25).

use crate::elffile::ElfFile;
use crate::frames::{LiveMem, Mem, PhysFrame};
use crate::index::{SymIndex, UnitIdx, View};
use crate::out::Failure;
use crate::session::Session;
use ldb_scope::{Item, Loc as SLoc, Var};
use ldb_symbols::{name_bytes, REF_INFO, REF_SIG8, REF_SUP, REF_UNIT};
use ldb_target::{Target, Tid};

/// Everything a variable's location needs about one frame.
#[derive(Clone, Copy, Debug)]
pub struct FrameCtx {
    pub phys: PhysFrame,
    pub lookup_pc: u64,
    pub cfa: Option<u64>,
    pub bias: u64,
}

/// Which variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Args,
    Locals,
    All,
}

/// One variable, rendered.
#[derive(Clone, Debug)]
pub struct VarOut {
    pub name: String,
    /// `param`, `local` or `static`.
    pub kind: &'static str,
    pub value: String,
    /// Where it lives (`memory 0x..`, `register rdi`, `constant`, ...).
    pub location: String,
    pub truncated: bool,
    /// Declared after the pc in its block (may be uninitialised).
    pub decl_line: u64,
    /// What the value's elision handles (`#H`) need to be resumed.
    pub ctx: Option<ValCtx>,
}

/// The context of a rendered value: the module and unit it was read in, and the bytes of
/// a value that is not in memory (a handle's `@r` location refers to them).
#[derive(Clone, Debug)]
pub struct ValCtx {
    pub module: std::path::PathBuf,
    pub src: u8,
    /// The unit's offset in the index (virtual for split units).
    pub unit: u64,
    pub direct: Vec<u8>,
    pub cxx: bool,
}

/// A value handle (`vN`) of the session: an ldb-fmt handle and its context.
#[derive(Clone, Debug)]
pub struct ValueHandle {
    pub ctx: ValCtx,
    pub handle: String,
}

/// Value handles of a session (`#v1`, `#v2`, ...), the last 512 kept.
#[derive(Default, Debug)]
pub struct ValueHandles {
    next: u32,
    map: std::collections::BTreeMap<u32, ValueHandle>,
}

impl ValueHandles {
    fn store(&mut self, h: ValueHandle) -> u32 {
        self.next += 1;
        self.map.insert(self.next, h);
        while self.map.len() > 512 {
            let k = *self.map.keys().next().unwrap();
            self.map.remove(&k);
        }
        self.next
    }

    pub fn get(&self, h: &str) -> Option<&ValueHandle> {
        self.map.get(&h.strip_prefix('v')?.parse().ok()?)
    }

    pub fn was_issued(&self, h: &str) -> bool {
        h.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 1 && n <= self.next)
    }
}

fn handle_char(c: u8) -> bool {
    c.is_ascii_hexdigit() || matches!(c, b'x' | b'i' | b't' | b'a' | b'g' | b'u' | b's' | b'r' | b'@' | b'*' | b'/' | b'.')
}

/// Replaces every ldb-fmt elision handle `#H` of `text` by a session handle `#vN` that
/// `ldb more vN` (or `ldb print --from vN`) resumes.
pub fn register_handles(hs: &mut ValueHandles, text: &str, ctx: Option<&ValCtx>) -> String {
    let Some(ctx) = ctx else { return text.to_string() };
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
            // A trailing '.' belongs to the text, not the handle.
            let mut k = j;
            while k > i + 1 && b[k - 1] == b'.' {
                k -= 1;
            }
            let tok = &text[i + 1..k];
            if !tok.is_empty() && ldb_fmt::handle::parse(tok.as_bytes()).is_ok() {
                let n = hs.store(ValueHandle { ctx: ctx.clone(), handle: tok.to_string() });
                out.push_str(&text[last..i]);
                out.push_str(&format!("#v{n}"));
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

/// Removes every ldb-fmt elision handle `#H` of `text` (for values that cannot be resumed
/// with `ldb more`: bytes that are no longer in the target).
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

/// The note after values with elided parts: the command that shows each part, with what
/// its marker says (`...+4#v1`: 4 more, `{...#v2}`: a deeper level, `...cut#v3`: cut by
/// the budget, `...#v4`: the rest of a string, `{...?#v5}`: an array of unknown bound).
pub fn elision_note(text: &str) -> String {
    let b = text.as_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut total = 0;
    let mut i = 0;
    while let Some(k) = text[i..].find("#v") {
        let at = i + k;
        let mut j = at + 2;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        i = j;
        if j == at + 2 {
            continue;
        }
        total += 1;
        if parts.len() >= 4 {
            continue;
        }
        let before = &text[..at];
        let what = if before.ends_with("...cut") {
            "cut by the budget".to_string()
        } else if before.ends_with("{...?") {
            "array of unknown length".to_string()
        } else if before.ends_with("{...") {
            "a deeper level".to_string()
        } else if let Some(p) = before.rfind("...+").filter(|p| before[p + 4..].bytes().all(|c| c.is_ascii_digit()) && before.len() > p + 4) {
            format!("{} more", &before[p + 4..])
        } else {
            "the rest".to_string()
        };
        parts.push(format!("ldb more {} ({what})", &text[at + 1..j]));
    }
    let mut n = format!("elided: {}", parts.join(" | "));
    if total > parts.len() {
        n.push_str(&format!(" | ... ({total} parts in all, each #vN: ldb more vN)"));
    }
    n
}

pub fn unavailable(what: &str) -> Failure {
    Failure::new("unavailable", format!("{what} are not available for this frame")).fix("ldb regs --frame F | ldb mem <addr> <len> | ldb frame F (source lines)")
}

const REG_NAMES: [&str; 17] = crate::frames::REG_NAMES;

// ---------------------------------------------------------------------------
// Location expressions

pub(crate) enum Located {
    Memory(u64),
    /// The value's bytes (a register, a computed value, pieces, a constant).
    Direct(Vec<u8>, String),
    Unavailable(String),
}

struct Eval<'a> {
    v: View<'a>,
    fc: FrameCtx,
    mem: &'a mut dyn Mem,
    enc: ldb_expr::Encoding,
    frame_base: SLoc,
    unit_off: u64,
    r: ldb_scope::Resolver<'a>,
}

impl Eval<'_> {
    fn reg(&self, r: u64) -> Option<u64> {
        self.fc.phys.regs.get(r)
    }

    fn base_type(&self, die: u64) -> ldb_expr::Reply {
        let off = (self.unit_off + die) as usize;
        let Ok(d) = self.r.unit.die_at(off) else { return ldb_expr::Reply::Unavailable };
        let size = self.r.unit.attr(d, 0x0b).ok().flatten().and_then(|a| attr_u64(a.value));
        let enc = self.r.unit.attr(d, 0x3e).ok().flatten().and_then(|a| attr_u64(a.value));
        match (size, enc) {
            (Some(s), Some(e)) if s <= 255 && e <= 255 => ldb_expr::Reply::BaseType { size: s as u8, encoding: e as u8 },
            _ => ldb_expr::Reply::Unavailable,
        }
    }

    /// Runs a location expression; `depth` guards the frame-base recursion.
    fn run(&mut self, expr: &[u8], depth: u32) -> Result<(ldb_expr::Location, Vec<ldb_expr::Piece>), String> {
        use ldb_expr::{Outcome, Reply, Request};
        let mut st = ldb_expr::State::location(self.enc, self.fc.bias).map_err(|e| format!("{e:?}"))?;
        let mut reply = Reply::None;
        let mut pieces = Vec::new();
        for _ in 0..100_000 {
            match ldb_expr::step(expr, st, reply).map_err(|e| format!("{e:?}"))? {
                Outcome::Continue(s) => {
                    st = s;
                    reply = Reply::None;
                }
                Outcome::Piece(s, p) => {
                    st = s;
                    reply = Reply::None;
                    pieces.push(p);
                }
                Outcome::Done(f) => return Ok((f.location, pieces)),
                Outcome::Need(s, req) => {
                    st = s;
                    reply = match req {
                        Request::Register { reg } => match self.reg(reg) {
                            Some(v) => Reply::Value(v),
                            None => return Err(format!("register {} not recovered in this frame", REG_NAMES.get(reg as usize).copied().unwrap_or("?"))),
                        },
                        Request::Memory { addr, size } => match self.mem.read(addr, size as usize) {
                            Some(b) => {
                                let mut v = [0u8; 8];
                                v[..b.len()].copy_from_slice(&b);
                                Reply::Value(u64::from_le_bytes(v))
                            }
                            None => return Err(format!("unreadable memory at {addr:#x}")),
                        },
                        Request::Cfa => match self.fc.cfa {
                            Some(c) => Reply::Value(c),
                            None => return Err("the frame's CFA is unknown".into()),
                        },
                        Request::FrameBase => {
                            if depth > 0 {
                                return Err("frame base refers to itself".into());
                            }
                            let fb = self.frame_base;
                            match fb {
                                SLoc::Expr(e) => {
                                    let bytes = ldb_scope::expr_bytes(self.v.r.secs, e).map_err(|e| format!("{e:?}"))?;
                                    let (loc, _) = self.run(bytes, depth + 1)?;
                                    match loc {
                                        ldb_expr::Location::Memory(a) => Reply::Value(a),
                                        ldb_expr::Location::Register(r) => match self.reg(r) {
                                            Some(v) => Reply::Value(v),
                                            None => return Err("frame base register not recovered".into()),
                                        },
                                        ldb_expr::Location::Value(v) => Reply::Value(v.bits),
                                        _ => return Err("frame base has no address".into()),
                                    }
                                }
                                _ => return Err("the function has no frame base".into()),
                            }
                        }
                        Request::BaseType { die } => self.base_type(die),
                        Request::EntryValue { .. } | Request::EntryRegister { .. } | Request::ParameterRef { .. } => {
                            return Err("optimized out: needs entry value".into())
                        }
                        Request::Tls { .. } => return Err("thread-local storage is not supported yet".into()),
                        _ => return Err(format!("expression needs {req:?} (not supported yet)")),
                    };
                }
            }
        }
        Err("expression did not finish".into())
    }

    fn reg_bytes(&self, r: u64) -> Result<Vec<u8>, String> {
        match self.reg(r) {
            Some(v) => Ok(v.to_le_bytes().to_vec()),
            None if r < 17 => Err(format!("register {} not recovered in this frame", REG_NAMES[r as usize])),
            None => Err(format!("in register {r} (vector/x87 registers not read yet)")),
        }
    }

    fn locate(&mut self, loc: SLoc) -> Located {
        let secs = self.v.r.secs;
        match loc {
            SLoc::OptimizedOut => Located::Unavailable("optimized out".into()),
            SLoc::Invalid => Located::Unavailable("unreadable location".into()),
            SLoc::Address(a) => Located::Memory(a.wrapping_add(self.fc.bias)),
            SLoc::Const(v) => Located::Direct(v.to_le_bytes().to_vec(), "constant".into()),
            SLoc::ConstSigned(v) => Located::Direct(v.to_le_bytes().to_vec(), "constant".into()),
            SLoc::Const16(lo, hi) => {
                let mut b = lo.to_le_bytes().to_vec();
                b.extend_from_slice(&hi.to_le_bytes());
                Located::Direct(b, "constant".into())
            }
            SLoc::ConstBlock(off, len) => match secs.info.get(off..off + len) {
                Some(b) => Located::Direct(b.to_vec(), "constant".into()),
                None => Located::Unavailable("bad constant".into()),
            },
            SLoc::ConstString(n) => match name_bytes(self.v.names, n) {
                Ok(b) => {
                    let mut v = b.to_vec();
                    v.push(0);
                    Located::Direct(v, "constant string".into())
                }
                Err(_) => Located::Unavailable("bad constant".into()),
            },
            SLoc::Expr(e) => {
                let bytes = match ldb_scope::expr_bytes(secs, e) {
                    Ok(b) => b,
                    Err(e) => return Located::Unavailable(format!("{e:?}")),
                };
                let (loc, pieces) = match self.run(bytes, 0) {
                    Ok(x) => x,
                    Err(m) => return Located::Unavailable(m),
                };
                use ldb_expr::Location as L;
                match loc {
                    L::Empty => Located::Unavailable("optimized out".into()),
                    L::Memory(a) => Located::Memory(a),
                    L::Register(r) => match self.reg_bytes(r) {
                        Ok(b) => Located::Direct(b, format!("register {}", REG_NAMES.get(r as usize).copied().unwrap_or("?"))),
                        Err(m) => Located::Unavailable(m),
                    },
                    L::Value(v) => Located::Direct(v.bits.to_le_bytes().to_vec(), "computed value".into()),
                    L::Bytes(off, len) => match bytes.get(off..off + len) {
                        Some(b) => Located::Direct(b.to_vec(), "implicit value".into()),
                        None => Located::Unavailable("bad implicit value".into()),
                    },
                    L::ImplicitPointer(_, _) => Located::Unavailable("synthetic pointer (optimized out)".into()),
                    L::Pieces(_) => {
                        let mut out = Vec::new();
                        for p in pieces {
                            let n = (p.size_bits / 8) as usize;
                            let part: Vec<u8> = match p.location {
                                L::Register(r) => match self.reg_bytes(r) {
                                    Ok(b) => b,
                                    Err(m) => return Located::Unavailable(m),
                                },
                                L::Memory(a) => match self.mem.read(a, n) {
                                    Some(b) => b,
                                    None => return Located::Unavailable(format!("unreadable memory at {a:#x}")),
                                },
                                L::Value(v) => v.bits.to_le_bytes().to_vec(),
                                L::Bytes(off, len) => bytes.get(off..off + len).map(|b| b.to_vec()).unwrap_or_default(),
                                _ => return Located::Unavailable("partly optimized out".into()),
                            };
                            let mut part = part;
                            part.resize(n, 0);
                            out.extend_from_slice(&part);
                        }
                        Located::Direct(out, "pieces".into())
                    }
                }
            }
        }
    }
}

fn attr_u64(v: ldb_dwarf::AttrValue) -> Option<u64> {
    match v {
        ldb_dwarf::AttrValue::Udata(x) => Some(x),
        ldb_dwarf::AttrValue::Sdata(x) => u64::try_from(x).ok(),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Rendering

pub(crate) fn ctx_of<'a>(elf: &'a ElfFile, idx: &'a SymIndex, u: &'a UnitIdx, direct: &'a [u8]) -> Option<ldb_fmt::Ctx<'a>> {
    let r = u.resolver(idx, elf)?;
    Some(ldb_fmt::Ctx::new(u.src, r.unit, r.bases.str_offsets_base, r.secs, direct))
}

/// The index offset of local offset 0 of section `src` in unit `u`'s file: ldb-fmt asks
/// for units and DIEs in the current unit's own offsets.
fn base_for(idx: &SymIndex, u: &UnitIdx, src: u8) -> u64 {
    match u.domain.and_then(|d| idx.split.domains.get(d as usize)) {
        Some(d) => d.base(src),
        None => 0,
    }
}

/// How much to show.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// `print`, `locals`: pointer type at the top only (gdb's), 16 elements, 3 levels.
    Full,
    /// Backtrace arguments: no pointer types, 4 elements, 1 level.
    Compact,
}

pub(crate) fn config(cxx: bool, style: Style) -> ldb_fmt::Config {
    let mut cfg = ldb_fmt::Config::DEFAULT;
    cfg.c_tags = !cxx;
    cfg.max_elements = 16;
    cfg.max_string = 64;
    cfg.max_depth = 3;
    cfg.pointer_types = ldb_fmt::consts::PT_TOP;
    // As gdb: a `char *` shows its string (bounded by `max_string`).
    cfg.follow_char_ptr = true;
    if style == Style::Compact {
        cfg.pointer_types = ldb_fmt::consts::PT_NEVER;
        cfg.max_depth = 1;
        cfg.max_elements = 4;
        cfg.max_string = 32;
    }
    cfg
}

/// Renders a value of type `ty` (a ldb-scope reference) located at `at`, in at most
/// `budget` bytes. Returns the text, whether it was cut, and its context (for handles).
#[allow(clippy::too_many_arguments)]
fn render(
    path: &std::path::Path,
    elf: &ElfFile,
    idx: &SymIndex,
    ux: &UnitIdx,
    ty: ldb_scope::DieRef,
    at: &Located,
    cxx: bool,
    budget: usize,
    mem: &mut dyn Mem,
    style: Style,
) -> (String, bool, Option<ValCtx>) {
    use ldb_fmt::{Root, TypeRef};
    let tref = match ty.kind {
        REF_UNIT | REF_INFO if ux.src == ldb_symbols::SRC_TYPES => TypeRef::Types(ty.offset),
        REF_UNIT | REF_INFO => TypeRef::Info(ty.offset),
        REF_SIG8 => TypeRef::Sig(ty.offset),
        REF_SUP => TypeRef::Sup(ty.offset),
        _ => return ("<no type>".into(), false, None),
    };
    let (loc, direct): (ldb_fmt::Loc, Vec<u8>) = match at {
        Located::Memory(a) => (ldb_fmt::Loc::memory(*a), Vec::new()),
        Located::Direct(b, _) => (ldb_fmt::Loc::direct(), b.clone()),
        Located::Unavailable(m) => return (format!("<{m}>"), false, None),
    };
    let ctx = ValCtx { module: path.to_path_buf(), src: ux.src, unit: ux.voff, direct, cxx };
    let mut cfg = config(cxx, style);
    // A reference counts as a level: in a backtrace (one level) a `const std::vector<T> &`
    // argument would show as `@0x..: {...}`; gdb shows the container there.
    if style == Style::Compact && matches!(ty.kind, REF_UNIT | REF_INFO) && is_reference(elf, idx, ux, ty.offset) {
        cfg.max_depth += 1;
    }
    let (text, cut) = render_root(elf, idx, ux, Root::new(tref, loc), &ctx.direct, cfg, budget, mem);
    (text, cut, Some(ctx))
}

/// The type at section offset `off` (in unit `ux`) is a C++ reference, through typedefs
/// and qualifiers.
fn is_reference(elf: &ElfFile, idx: &SymIndex, ux: &UnitIdx, off: u64) -> bool {
    let Some(r) = ux.resolver(idx, elf) else { return false };
    let mut off = off as usize;
    for _ in 0..8 {
        if off < r.unit.header.entries_off || off >= r.unit.header.end {
            return false;
        }
        let Ok(d) = r.unit.die_at(off) else { return false };
        match d.tag {
            0x10 | 0x42 => return true,
            // typedef, const, volatile: look through.
            0x16 | 0x26 | 0x35 => match r.unit.attr(d, 0x49) {
                Ok(Some(a)) => match a.value {
                    ldb_dwarf::AttrValue::UnitRef(x) => match r.unit.header.unit_ref_offset(x) {
                        Ok(o) => off = o,
                        Err(_) => return false,
                    },
                    ldb_dwarf::AttrValue::InfoRef(x) => off = x as usize,
                    _ => return false,
                },
                _ => return false,
            },
            _ => return false,
        }
    }
    false
}

/// Renders from a root (a variable, or a handle being resumed).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_root(elf: &ElfFile, idx: &SymIndex, ux: &UnitIdx, root: ldb_fmt::Root, direct: &[u8], cfg: ldb_fmt::Config, budget: usize, mem: &mut dyn Mem) -> (String, bool) {
    use ldb_fmt::{Outcome, Reply, Request};
    let mut out = vec![0u8; budget.max(8)];
    let mut cur: Option<std::sync::Arc<UnitIdx>> = None;
    let Some(ctx0) = ctx_of(elf, idx, ux, direct) else { return ("<bad unit>".into(), false) };
    let mut st = match ldb_fmt::start(ctx0, root, cfg, budget, out.len()) {
        Ok(s) => s,
        Err(e) => return (format!("<cannot render: {e:?}>"), false),
    };
    let mut reply = Reply::None;
    for _ in 0..1_000_000 {
        let u: &UnitIdx = cur.as_deref().unwrap_or(ux);
        let Some(ctx) = ctx_of(elf, idx, u, direct) else { return ("<bad unit>".into(), false) };
        match ldb_fmt::run(ctx, st, reply, &mut out, 10_000) {
            Err(e) => return (format!("<cannot render: {e:?}>"), false),
            Ok(Outcome::Continue(s)) => {
                st = s;
                reply = Reply::None;
            }
            Ok(Outcome::Done(sum)) => {
                return (String::from_utf8_lossy(&out[..sum.len]).into_owned(), sum.truncated);
            }
            Ok(Outcome::Need(s, req)) => {
                st = s;
                reply = match req {
                    Request::Memory { addr, size } => {
                        let n = (size as usize).min(ldb_fmt::consts::WINDOW);
                        // Read as much as is readable (a value near the end of a mapping).
                        let mut got = None;
                        let mut k = n;
                        while k > 0 {
                            if let Some(b) = mem.read(addr, k) {
                                got = Some(b);
                                break;
                            }
                            k = if k > 8 { k / 2 } else { k - 1 };
                        }
                        match got {
                            Some(b) => {
                                let mut data = [0u8; ldb_fmt::consts::WINDOW];
                                data[..b.len()].copy_from_slice(&b);
                                Reply::Memory { data, len: b.len() as u32 }
                            }
                            None => Reply::Unavailable,
                        }
                    }
                    req => match unit_for(elf, idx, u, req) {
                        Some(u) => {
                            cur = Some(u);
                            Reply::Unit
                        }
                        None => Reply::Unavailable,
                    },
                };
            }
        }
    }
    ("<rendering did not finish>".into(), true)
}

/// The unit an ldb-fmt unit request names, seen from unit `u` (which asks in its own
/// section offsets).
pub(crate) fn unit_for(elf: &ElfFile, idx: &SymIndex, u: &UnitIdx, req: ldb_fmt::Request) -> Option<std::sync::Arc<UnitIdx>> {
    match req {
        ldb_fmt::Request::Unit { src, offset } => idx.unit_idx(elf, src, base_for(idx, u, src) + offset),
        ldb_fmt::Request::UnitOf { src, die } => idx.unit_of_die(src, base_for(idx, u, src) + die).and_then(|x| idx.unit_idx(elf, src, x.offset)),
        ldb_fmt::Request::Signature { sig } => idx.type_unit(sig).and_then(|(src, off)| idx.unit_idx(elf, src, off)),
        ldb_fmt::Request::Memory { .. } => None,
    }
}

/// Resumes a value handle: renders the part of the value it names, in at most `budget`
/// bytes. Its own elisions get new handles.
pub fn resume(s: &mut Session, t: &Target, h: &str, budget: usize) -> Result<(String, bool), Failure> {
    let vh = s.vhandles.get(h).cloned().ok_or_else(|| {
        if s.vhandles.was_issued(h) {
            Failure::new("not-found", format!("value handle {h} has expired (the last 512 are kept)")).fix("print the variable again")
        } else {
            Failure::new("not-found", format!("no value handle {h}; they appear in values as #vN"))
        }
    })?;
    let m = s
        .modules
        .loaded
        .iter()
        .find(|l| l.path == vh.ctx.module)
        .map(|l| l.module.clone())
        .ok_or_else(|| Failure::new("stale", format!("{h} belongs to a module that is no longer loaded")).fix("print the variable again"))?;
    let root = ldb_fmt::handle::parse(vh.handle.as_bytes()).map_err(|e| Failure::new("internal", format!("bad handle {}: {e:?}", vh.handle)))?;
    let ux = m.index.unit_idx(&m.elf, vh.ctx.src, vh.ctx.unit).ok_or_else(|| Failure::new("symbols", "cannot read the value's unit"))?;
    let mut mem = LiveMem::new(t);
    let (text, cut) = render_root(&m.elf, &m.index, &ux, root, &vh.ctx.direct, config(vh.ctx.cxx, Style::Full), budget, &mut mem);
    let text = register_handles(&mut s.vhandles, &text, Some(&vh.ctx));
    Ok((text, cut))
}

// ---------------------------------------------------------------------------
// Frames

/// The context of display frame `n` of `tid` at the current stop (the backtrace must be
/// computed already).
pub fn frame_ctx(s: &Session, tid: Tid, n: usize) -> Option<FrameCtx> {
    let c = s.current.as_ref()?;
    let bt = c.bts.get(&tid)?;
    let f = bt.frames.get(n)?;
    let phys = *bt.phys.get(f.phys)?;
    let l = s.modules.find(phys.lookup_pc());
    Some(FrameCtx { phys, lookup_pc: phys.lookup_pc(), cfa: phys.cfa, bias: l.map(|l| l.bias).unwrap_or(0) })
}

fn kind_name(v: &Var) -> &'static str {
    match v.kind {
        ldb_scope::VAR_PARAMETER => "param",
        ldb_scope::VAR_STATIC => "static",
        _ => "local",
    }
}

/// The variables of display frame `n` of `tid` (its backtrace computed), rendered with
/// at most `budget` bytes each. Returns the function name and the variables.
pub fn frame_vars(s: &Session, t: &Target, tid: Tid, n: usize, which: Which, budget: usize) -> Result<(String, Vec<VarOut>), Failure> {
    frame_vars_cfg(s, t, tid, n, which, budget, Style::Full)
}

/// The scope of one display frame: its module, unit and variables, as `print`, `args`,
/// `locals` and expressions see them.
pub(crate) struct FrameScope {
    pub module: std::sync::Arc<crate::modules::Module>,
    /// The module's path (as loaded).
    pub path: std::path::PathBuf,
    /// The unit of the frame's function.
    pub ux: std::sync::Arc<UnitIdx>,
    /// The variables of the frame's scopes, innermost scope first.
    pub vars: Vec<Var>,
    pub frame_base: SLoc,
    pub fc: FrameCtx,
    pub cxx: bool,
    /// The function (or inlined function) of the frame.
    pub fname: String,
}

/// The unit is C++ (`DW_LANG_C_plus_plus*`).
pub(crate) fn is_cxx(m: &crate::modules::Module, src: u8, unit: u64) -> bool {
    m.index.unit_at(src, unit).is_some_and(|u| matches!(u.language, 0x4 | 0x1a | 0x21 | 0x2b | 0x2c))
}

/// The scope of display frame `n` of `tid` (its backtrace computed).
pub(crate) fn frame_scope(s: &Session, tid: Tid, n: usize) -> Result<FrameScope, Failure> {
    let c = s.current.as_ref().ok_or_else(|| s.no_process())?;
    let bt = c.bts.get(&tid).ok_or_else(|| Failure::new("internal", "no backtrace"))?;
    let f = bt.frames.get(n).ok_or_else(|| Failure::new("not-found", format!("no frame f{n}")).fix("ldb bt"))?;
    let fc = frame_ctx(s, tid, n).ok_or_else(|| Failure::new("internal", "no frame context"))?;
    // Which inline level of the physical frame this display frame is.
    let same: Vec<usize> = bt.frames.iter().filter(|x| x.phys == f.phys).map(|x| x.idx).collect();
    let k = same.iter().position(|&i| i == n).unwrap_or(0);
    scope_in(s, fc, same.len(), k, &f.func_text)
}

/// The scope of the display frame at inline level `k` (0: innermost shown) of the
/// physical frame `fc`, which shows `nsame` display frames; `func_text` names it in
/// errors. Probes use this at a breakpoint address with no stop recorded.
pub(crate) fn scope_in(s: &Session, fc: FrameCtx, nsame: usize, k: usize, func_text: &str) -> Result<FrameScope, Failure> {
    let l = s.modules.find(fc.lookup_pc).ok_or_else(|| unavailable("variables (the pc is in no module)"))?;
    let m = l.module.clone();
    let la = fc.lookup_pc.wrapping_sub(l.bias);
    let cr = m.index.function_range(la).ok_or_else(|| {
        Failure::new("unavailable", format!("{} has no DWARF description (ELF symbol only): its variables are unknown", func_text)).fix("ldb regs --frame F | ldb mem <addr> <len>")
    })?;
    let unreadable = || Failure::new("symbols", "cannot read the function's unit (its .dwo file may have changed since it was indexed)").fix("ldb open <binary> (indexes it again)");
    let ux = m.index.unit_idx(&m.elf, cr.src, cr.unit).ok_or_else(unreadable)?;
    let view = ux.view(&m.index, &m.elf).ok_or_else(unreadable)?;
    let r = view.r;
    let cxx = is_cxx(&m, cr.src, cr.unit);
    // Walk the scopes, grouped into inline frames.
    let mut path = [ldb_scope::scope::EMPTY_ENTRY; 64];
    let mut st = ldb_scope::scope::start(la, ux.local(cr.die));
    let mut groups: Vec<(Vec<Var>, Option<ldb_scope::Scope>)> = vec![(Vec::new(), None)];
    let mut close = false;
    let mut frame_base = SLoc::OptimizedOut;
    for _ in 0..1_000_000 {
        match ldb_scope::scope::next_item(r, st, &mut path) {
            Ok(Some((item, next))) => {
                st = next;
                match item {
                    Item::Scope(sc) => {
                        if close {
                            groups.push((Vec::new(), None));
                            close = false;
                        }
                        if sc.kind == ldb_scope::SCOPE_INLINED || sc.kind == ldb_scope::SCOPE_FUNCTION {
                            close = true;
                            groups.last_mut().unwrap().1 = Some(sc);
                        }
                        if sc.kind == ldb_scope::SCOPE_FUNCTION {
                            frame_base = sc.frame_base;
                        }
                    }
                    Item::Var(v) => groups.last_mut().unwrap().0.push(v),
                }
            }
            Ok(None) => break,
            Err(e) => return Err(Failure::new("symbols", format!("cannot read the scopes at {:#x}: {e:?}", fc.lookup_pc))),
        }
    }
    if groups.iter().all(|g| g.0.is_empty()) && !unit_has_variables(r.unit) {
        return Err(Failure::new(
            "unavailable",
            format!("{} has no variable information: its unit was compiled with line tables only (-gmlt, -g1, Chromium's symbol_level=1)", func_text),
        )
        .fix("ldb regs --frame F | ldb mem <addr> <len> (or rebuild with full debug info: -g, symbol_level=2)"));
    }
    // The display frames of this physical frame are the last `nsame` groups (the
    // innermost groups not shown at frame 0, as gdb hides inlined calls at their entry).
    let skip = groups.len().saturating_sub(nsame);
    let gi = (skip + k).min(groups.len() - 1);
    let (vars, scope) = groups.swap_remove(gi);
    let fname = scope.and_then(|sc| view.name(sc.name)).unwrap_or_else(|| func_text.to_string());
    Ok(FrameScope { module: m.clone(), path: l.path.clone(), ux: ux.clone(), vars, frame_base, fc, cxx, fname })
}

/// The location expression encoding of a unit.
fn encoding(r: &ldb_scope::Resolver<'_>) -> ldb_expr::Encoding {
    ldb_expr::Encoding { version: r.unit.header.version, address_size: 8, offset_size: r.unit.header.offset_size }
}

/// Where variable `v` of the frame is (its location expression run against the frame).
pub(crate) fn locate_var(fs: &FrameScope, view: View<'_>, mem: &mut dyn Mem, v: &Var) -> Located {
    let r = view.r;
    let mut ev = Eval { v: view, fc: fs.fc, mem, enc: encoding(&r), frame_base: fs.frame_base, unit_off: r.unit.header.offset as u64, r };
    ev.locate(v.loc)
}

/// The general register (its 64-bit name) a location is, when the variable is held
/// whole in one register there.
pub(crate) fn located_register(l: &Located) -> Option<&'static str> {
    match l {
        Located::Direct(_, w) => {
            let r = w.strip_prefix("register ")?;
            REG_NAMES.iter().copied().find(|x| *x == r)
        }
        _ => None,
    }
}

/// The register that holds variable `name` of display frame `n` of `tid` at its pc (the
/// variable `print name` shows: the innermost scope's), when it is held whole in one.
pub(crate) fn var_register(s: &Session, t: &Target, tid: Tid, n: usize, name: &str) -> Option<&'static str> {
    let fs = frame_scope(s, tid, n).ok()?;
    let m = fs.module.clone();
    let view = fs.ux.view(&m.index, &m.elf)?;
    let mut mem = LiveMem::new(t);
    let v = fs.vars.iter().find(|v| v.kind != ldb_scope::VAR_UNSPECIFIED && view.name(v.name).is_some_and(|x| x == name))?;
    located_register(&locate_var(&fs, view, &mut mem, v))
}

fn frame_vars_cfg(s: &Session, t: &Target, tid: Tid, n: usize, which: Which, budget: usize, style: Style) -> Result<(String, Vec<VarOut>), Failure> {
    let fs = frame_scope(s, tid, n)?;
    let m = fs.module.clone();
    let view = fs.ux.view(&m.index, &m.elf).ok_or_else(|| Failure::new("symbols", "cannot read the function's unit"))?;
    let mut mem = LiveMem::new(t);
    let mut out = Vec::new();
    for v in &fs.vars {
        let want = match which {
            Which::Args => v.kind == ldb_scope::VAR_PARAMETER,
            Which::Locals => v.kind != ldb_scope::VAR_PARAMETER && v.kind != ldb_scope::VAR_UNSPECIFIED,
            Which::All => v.kind != ldb_scope::VAR_UNSPECIFIED,
        };
        if !want || v.flags & ldb_scope::VF_ARTIFICIAL != 0 && v.kind != ldb_scope::VAR_PARAMETER {
            continue;
        }
        let name = view.name(v.name).filter(|n| !n.is_empty()).unwrap_or_else(|| "?".into());
        let located = locate_var(&fs, view, &mut mem, v);
        let where_ = match &located {
            Located::Memory(a) => format!("memory {a:#x}"),
            Located::Direct(_, w) => w.clone(),
            Located::Unavailable(m) => m.clone(),
        };
        let (value, truncated, ctx) = render(&fs.path, &m.elf, &m.index, &fs.ux, v.ty, &located, fs.cxx, budget, &mut mem, style);
        out.push(VarOut { name, kind: kind_name(v), value, location: where_, truncated, decl_line: v.decl_line, ctx });
    }
    Ok((fs.fname.clone(), out))
}

/// The unit has a variable, a parameter or a base type somewhere: false for units built
/// with line tables only, whose functions have no variables to show.
fn unit_has_variables(u: ldb_dwarf::Unit<'_>) -> bool {
    let mut off = u.header.entries_off;
    for _ in 0..50_000_000usize {
        let Ok(d) = u.die_at(off) else { return false };
        if matches!(d.tag, 0x05 | 0x34 | 0x24) {
            return true;
        }
        match u.attrs_end(d) {
            Ok(n) if n > off => off = n,
            _ => return false,
        }
    }
    false
}

/// A frame's arguments for a backtrace line (compact rendering, `budget` bytes each), or
/// `None` when they cannot be had. Unavailable values are shortened to `<optimized out>`
/// (`args --frame F` says why).
pub fn bt_args(s: &Session, t: &Target, tid: Tid, n: usize, budget: usize) -> Option<Vec<VarOut>> {
    let (_, vars) = frame_vars_cfg(s, t, tid, n, Which::Args, budget.clamp(16, 200), Style::Compact).ok()?;
    Some(
        vars.into_iter()
            .map(|mut v| {
                if v.value.starts_with("<optimized out") || v.value.starts_with("<register") || v.value.starts_with("<in register") {
                    v.value = "<optimized out>".to_string();
                }
                v
            })
            .collect(),
    )
}

/// A global (static-address) variable named `name` in any loaded module, rendered.
pub fn print_global(s: &Session, t: &Target, name: &str, budget: usize) -> Option<VarOut> {
    let mut mem = LiveMem::new(t);
    for l in &s.modules.loaded {
        let m = &l.module;
        let Some(&(addr, die, unit, src)) = m.index.lookup_variable(&m.elf, name).first() else { continue };
        let ux = m.index.unit_idx(&m.elf, src, unit)?;
        let r = ux.resolver(&m.index, &m.elf)?;
        let d = ldb_scope::attrs::describe(r, ux.local(die) as u64).ok()?;
        let cxx = m.index.unit_at(src, unit).is_some_and(|u| matches!(u.language, 0x4 | 0x1a | 0x21 | 0x2b | 0x2c));
        let at = addr.wrapping_add(l.bias);
        let (value, truncated, ctx) = render(&l.path, &m.elf, &m.index, &ux, d.ty, &Located::Memory(at), cxx, budget, &mut mem, Style::Full);
        return Some(VarOut { name: name.to_string(), kind: "global", value, location: format!("memory {at:#x} ({})", l.name()), truncated, decl_line: d.decl_line, ctx });
    }
    None
}
