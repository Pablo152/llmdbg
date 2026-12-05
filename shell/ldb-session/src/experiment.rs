//! `ldb experiment`: probes run inside the daemon (PRD F-30 to F-33, principle 1).
//!
//! One command describes what to observe and when to stop; the daemon runs the program,
//! and at every hit of a probe's breakpoint (all threads stopped) evaluates the probe's
//! condition, captures and call-path digest itself, feeds them to the experiment engine of
//! the core (`ldb_probe::engine`), and resumes, without a round trip to the client. The
//! answer is one bounded report: per probe, hit counts; per capture, the frequent values,
//! distinct count, minimum, median, maximum and outliers; call paths and threads; the
//! first and last rows; then the stop report of where the program was left.
//!
//! - The text is parsed by `ldb_probe::spec` (a JSON form is converted to it first).
//! - Probe locations are resolved like breakpoints (`exec::resolve_in`), in every loaded
//!   module and again in each library that loads during the run; each address is a site.
//! - Expressions are compiled once per site by ldb-cexpr in the scope of the function at
//!   that address (what `print` would see stopped there), identifiers resolved at compile
//!   time; at each hit they are evaluated against the hit's registers and memory (read
//!   with `process_vm_readv` from this thread, not through the tracer thread), with the
//!   frame's CFA only when a local variable needs it.
//! - Breakpoints set with `ldb break` do not stop an experiment (they are passed and
//!   counted). Probe breakpoints are removed at the end; the program is left stopped
//!   where the experiment ended (the stop condition, a crash, the deadline) or has exited.
//! - Results are kept (`ldb experiment show xN`, `ldb experiment show xN.H` for one hit),
//!   summarised in the journal and published to the live viewer (`experiment` event).

use crate::cmdline::Args;
use crate::exec;
use crate::frames::{display_frames, regs_from_user, unwind, Mem, PhysFrame};
use crate::json::{addr as hex, Json};
use crate::out::{CmdResult, Doc, Failure, Item};
use crate::pexpr::{self, Found, Home, Names};
use crate::proto::Request as ClientRequest;
use crate::session::*;
use crate::vars::{self, FrameCtx, FrameScope, Style};
use ldb_cexpr::consts::*;
use ldb_cexpr::eval::Value;
use ldb_cexpr::{compile, eval, show, Error as XErr, Kind, Reply, Request, TypeRef, VarLoc};
use ldb_probe::engine::{self, Ask, Engine};
use ldb_probe::spec::{self, ProbeSpec, Span};
use ldb_probe::*;
use ldb_target::{Regs as UserRegs, StopEvent, Target, Tid};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Experiments whose results are kept.
pub const KEEP: usize = 16;
/// Default global hit budget (every probe hit, recorded or not).
pub const DEFAULT_MAX_HITS: u64 = 100_000;
/// Largest `--max-hits`.
pub const MAX_MAX_HITS: u64 = 100_000_000;
/// Bytes of a captured value's text.
const VALUE_BYTES: usize = 160;
/// Hit details kept before the ones the tables do not name are dropped.
const KEEP_DETAILS: usize = 4096;
/// Distinct call paths whose frames are kept before pruning.
const KEEP_PATHS: usize = 1024;
/// Top values shown per capture in text (JSON has them all).
const SHOW_TOP: usize = 5;
/// Frames of the stop report shown after the tables.
const STOP_FRAMES: usize = 4;

// ---------------------------------------------------------------------------
// Results

/// The experiments of a session.
#[derive(Default)]
pub struct Store {
    pub list: Vec<Done>,
    pub next: u32,
}

/// One call-path frame (outermost first in a path).
#[derive(Clone, Debug)]
pub struct PathFrame {
    pub func: String,
    pub file: Option<String>,
    pub line: Option<u64>,
    pub inlined: bool,
    pub module: Option<String>,
}

/// `name` with every outermost template argument list replaced by `<…>` (operators
/// `operator<`, `operator<<`, `operator->` are kept).
fn elide_template_args(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in name.chars() {
        match c {
            '<' if depth > 0 => depth += 1,
            '<' if !out.ends_with("operator") && !out.ends_with("operator<") => {
                depth = 1;
                out.push_str("<…");
            }
            '>' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    out.push('>');
                }
            }
            _ if depth > 0 => {}
            _ => out.push(c),
        }
    }
    if depth > 0 {
        return name.to_string();
    }
    out
}

impl PathFrame {
    /// `function:line` for call paths; the template arguments of standard-library frames
    /// (`std::function<...>`, `std::_Function_handler<...>`) are elided: long, and the
    /// frames around them say which code runs (the JSON keeps the full name).
    fn short(&self) -> String {
        let f = if self.func.starts_with("std::") { elide_template_args(&self.func) } else { self.func.clone() };
        match self.line {
            Some(l) => format!("{f}:{l}"),
            None => f,
        }
    }

    fn json(&self) -> Json {
        Json::obj()
            .with("fn", self.func.as_str())
            .with("file", Json::from(self.file.clone()))
            .with("line", Json::from(self.line))
            .with("inlined", self.inlined)
            .with_opt("module", self.module.clone())
    }
}

/// What was captured at one hit (kept for the hits the tables name).
#[derive(Clone, Debug)]
pub struct HitDetail {
    pub probe: usize,
    pub thread: u32,
    pub pc: u64,
    pub nth: u64,
    pub values: Vec<(String, bool)>,
    pub path: u64,
}

/// A probe as the report names it.
#[derive(Clone, Debug)]
pub struct ProbeInfo {
    /// `p1`.
    pub id: String,
    /// The name given with `as`.
    pub name: Option<String>,
    /// The location as written (`walk`, `prog.c:29`, `*0x401136`).
    pub at: String,
    /// Where its first location is (`walk (prog.c:29)`), if placed.
    pub where_: Option<String>,
    pub locations: usize,
    pub cond: Option<String>,
    pub caps: Vec<String>,
    /// First error of the condition, of each capture, of a `stop when` at this probe.
    pub cond_error: Option<String>,
    pub cap_errors: Vec<Option<String>>,
    pub when_error: Option<String>,
    /// Re-entries of the probed function by a tail call from a helper it had tail-jumped
    /// to (`crate::reentry`): the same call, not counted as hits.
    pub reentries: u64,
    /// The helpers they came from.
    pub reentered_from: Vec<String>,
}

impl ProbeInfo {
    fn label(&self) -> String {
        match &self.name {
            Some(n) => format!("{} ({n})", self.id),
            None => self.id.clone(),
        }
    }
}

/// A finished experiment.
pub struct Done {
    pub id: u32,
    pub text: String,
    pub spec: spec::Spec,
    pub engine: Box<Engine>,
    pub probes: Vec<ProbeInfo>,
    pub details: HashMap<u64, HitDetail>,
    pub paths: HashMap<u64, Vec<PathFrame>>,
    pub seconds: f64,
    /// Time the debugger spent per hit (evaluation, aggregation), microseconds.
    pub work_us: f64,
    /// The stop recorded when it ended.
    pub event: Option<u32>,
    /// Why it ended, in words.
    pub ended: String,
    pub user_passes: u64,
    pub notes: Vec<String>,
}

impl Done {
    fn when_texts(&self) -> Vec<String> {
        (0..self.spec.nwhen).map(|k| span_text(&self.text, self.spec.when[k])).collect()
    }

    fn probe_name(&self, p: usize) -> String {
        self.probes.get(p).map(|x| x.label()).unwrap_or_else(|| format!("p{}", p + 1))
    }

    /// `stop after 50 hits of p1`, ...: the reason in words.
    fn reason_text(&self) -> String {
        let e = &self.engine;
        let p = e.stop_probe as usize;
        match e.reason {
            R_AFTER => format!("stop after {}", counted(self.spec.after, "hit")),
            R_AFTER_OF => format!("stop after {} of {}", counted(self.spec.after_of.get(p).copied().unwrap_or(0), "hit"), self.probe_name(p)),
            R_WHEN => format!("stop when {}", self.when_texts().get(e.stop_when as usize).cloned().unwrap_or_default()),
            R_BUDGET => format!("the hit budget of {} (--max-hits)", counted(e.plan.max_hits, "hit")),
            R_LIMITS => "every probe reached its limit".to_string(),
            _ => self.ended.clone(),
        }
    }
}

/// `1 hit`, `2 hits`: a count with its noun, singular for one.
pub fn counted(n: u64, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

fn span_text(text: &str, s: Span) -> String {
    String::from_utf8_lossy(spec::bytes(text.as_bytes(), s)).trim().to_string()
}

// ---------------------------------------------------------------------------
// The text of an experiment

/// The experiment text from the command's arguments: positional arguments are lines;
/// a JSON object is converted to the text form.
fn spec_text(a: &Args) -> Result<String, Failure> {
    let text = a.pos.join("\n");
    if text.trim_start().starts_with('{') {
        return json_to_text(&text);
    }
    Ok(text)
}

/// The JSON form: `{"probes":[{"at":"walk","as":"w","if":"n > 3","capture":["a","b"],
/// "backtrace":6,"limit":100}],"stop":["after 50 hits of w","when x < 0"]}` (`stop` may
/// be one string).
pub fn json_to_text(src: &str) -> Result<String, Failure> {
    let bad = |m: &str| Failure::new("usage", format!("experiment JSON: {m}")).fix("ldb help experiment (JSON: {\"probes\":[{\"at\":\"f\",\"capture\":[\"x\"]}],\"stop\":\"after 10 hits\"})");
    let j = Json::parse(src).map_err(|e| bad(&format!("not valid JSON ({e})")))?;
    let one_line = |s: &str, what: &str| -> Result<String, Failure> {
        if s.contains('\n') || s.contains(';') && !s.contains('\'') && !s.contains('"') {
            Err(bad(&format!("{what} {s:?} must be one statement (no newline or `;`)")))
        } else {
            Ok(s.to_string())
        }
    };
    let mut out = Vec::new();
    let probes = j.get("probes").and_then(|p| p.as_arr()).ok_or_else(|| bad("needs \"probes\": [...]"))?;
    for p in probes {
        let at = p.get("at").and_then(|x| x.as_str()).ok_or_else(|| bad("every probe needs \"at\""))?;
        let mut line = format!("probe {}", one_line(at, "at")?);
        if let Some(n) = p.get("as").and_then(|x| x.as_str()) {
            line.push_str(&format!(" as {}", one_line(n, "as")?));
        }
        out.push(line);
        if let Some(c) = p.get("if").and_then(|x| x.as_str()) {
            out.push(format!("if {}", one_line(c, "if")?));
        }
        match p.get("capture") {
            Some(Json::Arr(a)) => {
                for c in a {
                    let c = c.as_str().ok_or_else(|| bad("\"capture\" holds strings"))?;
                    out.push(format!("capture {}", one_line(c, "capture")?));
                }
            }
            Some(Json::Str(c)) => out.push(format!("capture {}", one_line(c, "capture")?)),
            Some(_) => return Err(bad("\"capture\" is a string or an array of strings")),
            None => {}
        }
        if let Some(n) = p.get("backtrace").and_then(|x| x.as_u64()) {
            out.push(format!("backtrace {n}"));
        }
        if let Some(n) = p.get("limit").and_then(|x| x.as_u64()) {
            out.push(format!("limit {n}"));
        }
    }
    match j.get("stop") {
        Some(Json::Str(s)) => out.push(format!("stop {}", one_line(s, "stop")?)),
        Some(Json::Arr(a)) => {
            for s in a {
                let s = s.as_str().ok_or_else(|| bad("\"stop\" holds strings"))?;
                out.push(format!("stop {}", one_line(s, "stop")?));
            }
        }
        Some(_) => return Err(bad("\"stop\" is a string or an array of strings")),
        None => {}
    }
    Ok(out.join("\n"))
}

fn spec_error_text(kind: u8) -> &'static str {
    match kind {
        spec::E_NO_PROBES => "the experiment has no probe (write `probe <function|file:line|*address>`)",
        spec::E_TOO_LONG => "the experiment text is too long",
        spec::E_UNKNOWN => "unknown statement (statements: probe, if/where, capture, set, backtrace, limit, stop)",
        spec::E_TOO_MANY_SETS => "too many `set` actions for one probe (at most 4)",
        spec::E_NO_PROBE => "this statement belongs to a probe; write `probe <location>` before it",
        spec::E_TOO_MANY_PROBES => "too many probes (at most 8)",
        spec::E_TOO_MANY_CAPS => "too many captures for one probe (at most 10)",
        spec::E_TOO_MANY_WHEN => "too many `stop when` conditions (at most 4)",
        spec::E_NUMBER => "not a valid number here",
        spec::E_NO_LOCATION => "the probe has no location",
        spec::E_NO_EXPR => "an expression is missing",
        spec::E_UNKNOWN_PROBE => "no such probe (probes are p1, p2, ... in order, or a name given with `as`)",
        spec::E_DUPLICATE => "given twice",
        spec::E_BAD_STOP => "unknown stop condition (stop after N [hits] [of P] | stop when EXPR [at P] | stop at exit | stop at crash)",
        spec::E_QUOTE => "unterminated quote",
        spec::E_BAD_NAME => "a probe name is an identifier, not p<number>",
        spec::E_DEPTH => "backtrace depth must be 1 to 64",
        _ => "bad experiment",
    }
}

/// The error of a parse, with the text and the part it is about marked.
fn spec_failure(text: &str, e: spec::Error) -> Failure {
    let (a, b) = (e.start as usize, e.end as usize);
    let mut msg = spec_error_text(e.kind).to_string();
    if a <= b && b <= text.len() {
        // The line holding the error, with a caret under the part.
        let ls = text[..a].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let le = text[a..].find('\n').map(|i| a + i).unwrap_or(text.len());
        let line = &text[ls..le];
        let col = text[ls..a].chars().count();
        let width = text[a..b.min(le)].chars().count().max(1);
        msg.push_str(&format!("\n  {line}\n  {}{}", " ".repeat(col), "^".repeat(width)));
    }
    Failure::new("usage", msg).fix("ldb help experiment (probe LOC; if EXPR; capture EXPR, EXPR; backtrace N; limit N; stop after N hits | stop when EXPR)")
}

// ---------------------------------------------------------------------------
// Compiled expressions

/// What an identifier of a compiled expression is, decided when compiling.
#[derive(Clone, Copy, Debug)]
enum Ident {
    /// Variable `i` of the site's scope.
    Local(usize, TypeRef),
    Global(TypeRef, u64),
    Function(u64),
    Missing,
}

struct Compiled {
    expr: Box<ldb_cexpr::Expr>,
    idents: Vec<Ident>,
    home: Home,
    /// Uses a variable of the frame (needs the frame's registers and CFA).
    frame: bool,
}

/// The scope at a site: what `print` sees stopped there.
struct SiteScope {
    fs: FrameScope,
    names: Vec<String>,
}

/// The expressions of one probe at one site: compiled, or why not.
struct SiteProbe {
    probe: usize,
    cond: Option<Result<Compiled, String>>,
    caps: Vec<Result<Compiled, String>>,
    whens: Vec<Option<Result<Compiled, String>>>,
    /// `set` actions: the lvalue and the value.
    sets: Vec<Result<(Compiled, Compiled), String>>,
}

/// A breakpoint address of one or more probes.
struct Site {
    probes: Vec<usize>,
    /// The functions probed here (an inlined copy of one stays the innermost frame).
    keep: Vec<String>,
    ready: bool,
    scope: Option<SiteScope>,
    exprs: Vec<SiteProbe>,
    needs_cfa: bool,
    /// The entry of the probed function when helpers it tail-jumps to can jump back to
    /// it (`crate::reentry`): hits here are checked for re-entries.
    reentry_of: Option<u64>,
}

/// The variable of the scope named `name` (the rule of `pexpr::Names::find`).
fn find_local(sc: &SiteScope, name: &str) -> Option<usize> {
    sc.fs.vars.iter().zip(&sc.names).position(|(v, n)| n == name && v.kind != ldb_scope::VAR_UNSPECIFIED && v.ty.kind != ldb_symbols::REF_NONE)
}

enum CompileStop {
    Err(XErr),
    Rehome(Home),
    Fail(Failure),
}

fn compile_in(s: &Session, sc: Option<&SiteScope>, home: &Home, text: &str) -> Result<Compiled, CompileStop> {
    let lang = if home.cxx { LANG_CXX } else { LANG_C };
    let mut c = compile::Compiler::new(text.as_bytes(), lang).map_err(CompileStop::Err)?;
    let names = Names { s, fs: sc.map(|x| &x.fs), var_names: sc.map(|x| x.names.clone()).unwrap_or_default() };
    let mut idents: Vec<Ident> = Vec::new();
    let mut frame = false;
    let mut cur = home.ux.clone();
    let mut reply = Reply::None;
    for _ in 0..100_000 {
        let Some(ctx) = vars::ctx_of(&home.m.elf, &home.m.index, &cur, &[]) else {
            return Err(CompileStop::Fail(Failure::new("symbols", "cannot read the unit the expression is compiled in")));
        };
        match compile::run(ctx, &mut c, reply, 10_000).map_err(CompileStop::Err)? {
            compile::Outcome::Done => return Ok(Compiled { expr: Box::new(c.expr), idents, home: home.clone(), frame }),
            compile::Outcome::Continue => reply = Reply::None,
            compile::Outcome::Need(req) => {
                reply = match req {
                    Request::Ident { id } => {
                        let name = String::from_utf8_lossy(c.expr.ident(id as usize)).into_owned();
                        let (r, ident) = match sc.filter(|_| home.frame).and_then(|x| find_local(x, &name).map(|i| (x, i))) {
                            Some((x, i)) => match pexpr::type_ref(x.fs.vars[i].ty, home.ux.src) {
                                Some(ty) => {
                                    frame = true;
                                    (Reply::Var { ty, global: false, loc: VarLoc::Unavailable(UA_OTHER) }, Ident::Local(i, ty))
                                }
                                None => (Reply::NotFound, Ident::Missing),
                            },
                            None => match names.find(&name) {
                                Found::Local(_) if !home.frame => {
                                    return Err(CompileStop::Fail(Failure::new(
                                        "unavailable",
                                        format!("the expression uses the frame's variable {name:?} and a global of another module; types of two DWARF files cannot be combined in one expression"),
                                    )))
                                }
                                Found::Local(_) => (Reply::NotFound, Ident::Missing),
                                Found::Global { home: g, ty, addr } => {
                                    if !home.same_domain(&g.path, &g.ux) {
                                        return Err(CompileStop::Rehome(g));
                                    }
                                    match ty {
                                        Some(ty) => (Reply::Var { ty, global: true, loc: VarLoc::Unavailable(UA_OTHER) }, Ident::Global(ty, addr)),
                                        None => (Reply::NotFound, Ident::Missing),
                                    }
                                }
                                Found::Function(a) => (Reply::Function { addr: a }, Ident::Function(a)),
                                Found::None => (Reply::NotFound, Ident::Missing),
                            },
                        };
                        let id = id as usize;
                        if idents.len() <= id {
                            idents.resize(id + 1, Ident::Missing);
                        }
                        idents[id] = ident;
                        r
                    }
                    Request::Type { id } => {
                        let (tag, name) = c.expr.type_name(id as usize);
                        let name = String::from_utf8_lossy(name).into_owned();
                        match pexpr::find_type(home, pexpr::tags_for(tag), &name, false) {
                            Some(t) => Reply::Type(t),
                            None => Reply::NotFound,
                        }
                    }
                    Request::Complete { decl } => match pexpr::complete(home, decl) {
                        Some(t) => Reply::Type(t),
                        None => Reply::NotFound,
                    },
                    Request::Unit { .. } | Request::UnitOf { .. } | Request::Signature { .. } => match pexpr::switch_unit(home, &cur, req) {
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
    Err(CompileStop::Err(ldb_cexpr::err0(Kind::StepLimit)))
}

/// Compiles `text` at a site: in the scope's unit, or in the unit of a global it names
/// (as `print` does). The error is the one `print` would give, on one line.
fn compile_at(s: &Session, sc: Option<&SiteScope>, pc: u64, text: &str) -> Result<Compiled, String> {
    let mut home = match sc {
        Some(x) => Home { m: x.fs.module.clone(), path: x.fs.path.clone(), ux: x.fs.ux.clone(), cxx: x.fs.cxx, frame: true },
        None => pexpr::fallback_home(s, pc).ok_or_else(|| "no module here has DWARF type information to evaluate an expression in".to_string())?,
    };
    for _ in 0..4 {
        match compile_in(s, sc, &home, text) {
            Ok(c) => return Ok(c),
            Err(CompileStop::Err(e)) => return Err(pexpr::expr_failure(text, e, "f0", sc.is_some(), home.cxx).message),
            Err(CompileStop::Fail(f)) => return Err(f.message),
            Err(CompileStop::Rehome(h)) => home = h,
        }
    }
    Err("the expression mixes globals of several modules".into())
}

/// The scope of the function at `pc` (frame 0 of a stop there), `keep` naming the
/// function a probe was set on (its inlined copies count as entered, as for breakpoints).
fn site_scope(s: &Session, pc: u64, keep: &[String]) -> Option<SiteScope> {
    let l = s.modules.find(pc)?;
    let phys = PhysFrame { regs: ldb_unwind::Regs::empty().with(ldb_unwind::x86_64::RIP, pc), strategy: ldb_unwind::Strategy::Context, pc_exact: true, cfa: None };
    let frames = display_frames(&s.modules, &[phys], keep);
    let func = frames.first().map(|f| f.func_text.clone()).unwrap_or_else(|| "??".into());
    let fc = FrameCtx { phys, lookup_pc: pc, cfa: None, bias: l.bias };
    let fs = vars::scope_in(s, fc, frames.len().max(1), 0, &func).ok()?;
    let view = fs.ux.view(&fs.module.index, &fs.module.elf)?;
    let names = fs.vars.iter().map(|v| view.name(v.name).unwrap_or_default()).collect();
    Some(SiteScope { fs, names })
}

/// Compiles every expression that applies at a site.
fn prepare_site(s: &Session, site: &mut Site, pc: u64, run: &Running) {
    let keep: Vec<String> = site
        .probes
        .iter()
        .filter_map(|&p| match &run.locs[p].spec {
            BpSpec::Func(n) => Some(crate::index::last_component(n).to_string()),
            _ => None,
        })
        .collect();
    site.scope = site_scope(s, pc, &keep);
    site.keep = keep;
    let sc = site.scope.as_ref();
    let text = &run.text;
    let mut exprs = Vec::new();
    let mut frame = false;
    for &p in &site.probes {
        let ps = &run.spec.probes[p];
        let mut one = |sp: Span| {
            let c = compile_at(s, sc, pc, &span_text(text, sp));
            if let Ok(c) = &c {
                frame |= c.frame;
            }
            c
        };
        let cond = if spec::is_empty(ps.cond) { None } else { Some(one(ps.cond)) };
        let caps: Vec<_> = (0..ps.ncaps).map(|k| one(ps.caps[k])).collect();
        let whens: Vec<_> = (0..run.spec.nwhen)
            .map(|k| {
                let at = run.spec.when_at[k];
                (at == NO_PROBE || at as usize == p).then(|| one(run.spec.when[k]))
            })
            .collect();
        let sets: Vec<_> = (0..ps.nsets)
            .map(|k| {
                let t = span_text(text, ps.sets[k]);
                let (l, rv) = crate::call::split_assign(&t).ok_or_else(|| format!("`set {t}` is not an assignment <lvalue> = <expr>"))?;
                Ok((one_set(s, sc, pc, &l, &mut frame)?, one_set(s, sc, pc, &rv, &mut frame)?))
            })
            .collect();
        exprs.push(SiteProbe { probe: p, cond, caps, whens, sets });
    }
    site.exprs = exprs;
    site.needs_cfa = frame;
    site.ready = true;
}

fn one_set(s: &Session, sc: Option<&SiteScope>, pc: u64, text: &str, frame: &mut bool) -> Result<Compiled, String> {
    let c = compile_at(s, sc, pc, text)?;
    *frame |= c.frame;
    Ok(c)
}

// ---------------------------------------------------------------------------
// Memory and evaluation at a hit

/// Process memory read from this thread with `process_vm_readv`, a page cache valid for
/// one hit; pages holding a breakpoint are read through the target (which shows the
/// original bytes under it).
struct FastMem<'a> {
    t: &'a Target,
    pid: i32,
    bps: &'a [u64],
    pages: Vec<(u64, Option<Box<[u8; 4096]>>)>,
}

impl<'a> FastMem<'a> {
    fn new(t: &'a Target, bps: &'a [u64]) -> FastMem<'a> {
        FastMem { t, pid: t.pid(), bps, pages: Vec::new() }
    }

    fn page(&mut self, p: u64) -> Option<&[u8; 4096]> {
        if let Some(i) = self.pages.iter().position(|x| x.0 == p) {
            return self.pages[i].1.as_deref();
        }
        let has_bp = self.bps.iter().any(|&a| a >= p && a < p + 4096);
        let mut buf = Box::new([0u8; 4096]);
        let ok = if has_bp {
            match self.t.read_memory(p, 4096) {
                Ok(m) if m.is_complete() => {
                    buf.copy_from_slice(&m.data);
                    true
                }
                _ => false,
            }
        } else {
            match ldb_sys::process_vm_readv(self.pid, &mut buf[..], &[(p, 4096)]) {
                Ok(4096) => true,
                Ok(_) | Err(ldb_sys::Errno::EFAULT) | Err(ldb_sys::Errno::EIO) => false,
                Err(_) => match self.t.read_memory(p, 4096) {
                    Ok(m) if m.is_complete() => {
                        buf.copy_from_slice(&m.data);
                        true
                    }
                    _ => false,
                },
            }
        };
        self.pages.push((p, if ok { Some(buf) } else { None }));
        self.pages.last().and_then(|x| x.1.as_deref())
    }
}

impl Mem for FastMem<'_> {
    fn read(&mut self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let mut a = addr;
        let end = addr.checked_add(len as u64)?;
        while a < end {
            let p = a & !4095;
            let off = (a - p) as usize;
            let n = (4096 - off).min((end - a) as usize);
            let pg = self.page(p)?;
            out.extend_from_slice(&pg[off..off + n]);
            a += n as u64;
        }
        Some(out)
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

/// The registers of a hit.
struct HitRegs {
    user: UserRegs,
    phys: PhysFrame,
}

fn evaluate(c: &Compiled, sc: Option<&SiteScope>, regs: &HitRegs, mem: &mut dyn Mem) -> Result<Value, XErr> {
    let e = &*c.expr;
    let view = match (sc, c.frame) {
        (Some(x), true) => x.fs.ux.view(&x.fs.module.index, &x.fs.module.elf),
        _ => None,
    };
    let mut st = eval::start(e);
    let mut reply = Reply::None;
    for _ in 0..100_000 {
        match eval::run(e, &mut st, reply, 10_000)? {
            eval::Outcome::Done(v) => return Ok(v),
            eval::Outcome::Continue => reply = Reply::None,
            eval::Outcome::Need(req) => {
                reply = match req {
                    Request::Ident { id } => match c.idents.get(id as usize).copied().unwrap_or(Ident::Missing) {
                        Ident::Local(i, ty) => match (sc, view) {
                            (Some(x), Some(view)) if i < x.fs.vars.len() => {
                                Reply::Var { ty, global: false, loc: pexpr::var_loc(vars::locate_var(&x.fs, view, mem, &x.fs.vars[i])) }
                            }
                            _ => Reply::NotFound,
                        },
                        Ident::Global(ty, a) => Reply::Var { ty, global: true, loc: VarLoc::Memory(a) },
                        Ident::Function(a) => Reply::Function { addr: a },
                        Ident::Missing => Reply::NotFound,
                    },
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
                            0..=16 => regs.phys.regs.get(reg),
                            REG_EFLAGS => Some(regs.user.eflags),
                            REG_FS_BASE => Some(regs.user.fs_base),
                            REG_GS_BASE => Some(regs.user.gs_base),
                            REG_ORIG_RAX => Some(regs.user.orig_rax),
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

/// A one-line error of an expression at a hit.
fn eval_error(text: &str, e: XErr, cxx: bool) -> String {
    let f = pexpr::expr_failure(text, e, "f0", true, cxx);
    f.message.lines().next().unwrap_or("").to_string()
}

/// The value class and 64 bits of a value, for the tables.
fn classify(v: &Value) -> (u8, u64) {
    let loaded = v.loaded || !v.in_memory;
    if !loaded || v.count > 0 {
        return (C_TEXT, 0);
    }
    match v.cls.kind {
        K_INT => (if v.cls.signed { C_SIGNED } else { C_UNSIGNED }, v.as_u64()),
        K_BOOL => (C_UNSIGNED, v.as_u64() & 1),
        K_PTR => (C_POINTER, v.as_u64()),
        K_FLOAT => {
            let b = v.bytes();
            match v.cls.size {
                8 if b.len() >= 8 => (C_FLOAT, u64::from_le_bytes(b[..8].try_into().unwrap_or([0; 8]))),
                4 if b.len() >= 4 => (C_FLOAT, (f32::from_bits(u32::from_le_bytes(b[..4].try_into().unwrap_or([0; 4]))) as f64).to_bits()),
                _ => (C_TEXT, 0),
            }
        }
        _ => (C_TEXT, 0),
    }
}

/// Removes ldb-fmt elision handles (`#H`) from a rendered value: experiment values are
/// not resumable with `ldb more`.
fn strip_handles(t: &str) -> String {
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        if b[i] == b'#' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_hexdigit() || matches!(b[j], b'x' | b'i' | b't' | b'a' | b'g' | b'u' | b's' | b'r' | b'@' | b'*' | b'/' | b'.')) {
                j += 1;
            }
            if j > i + 1 {
                out.push_str(&t[last..i]);
                last = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&t[last..]);
    out
}

/// The text of a value (compact: as backtrace arguments show values), and whether it
/// was cut.
fn value_text(c: &Compiled, v: &Value, mem: &mut dyn Mem) -> Result<(String, bool), XErr> {
    let e = &*c.expr;
    let small = |v: &Value| {
        let mut buf = [0u8; 512];
        let k = show::text(e, v, &mut buf);
        String::from_utf8_lossy(&buf[..k]).into_owned()
    };
    let h = &c.home;
    let mut cfg = vars::config(h.cxx, Style::Compact);
    cfg.max_string = 48;
    Ok(match show::plan(e, v)? {
        show::Show::Fmt(root) => {
            let direct: Vec<u8> = if root.loc.direct { v.bytes().to_vec() } else { Vec::new() };
            let (t, cut) = vars::render_root(&h.m.elf, &h.m.index, &h.ux, root, &direct, cfg, VALUE_BYTES, mem);
            (strip_handles(&t), cut)
        }
        show::Show::Text => (small(v), false),
        show::Show::TextCstr(root) => {
            let head = small(v);
            let (t, cut) = vars::render_root(&h.m.elf, &h.m.index, &h.ux, root, &[], cfg, VALUE_BYTES.saturating_sub(head.len() + 1).max(16), mem);
            (format!("{head} {}", strip_handles(&t)), cut)
        }
    })
}

// ---------------------------------------------------------------------------
// Running

/// The state of an experiment while it runs.
struct Running {
    id: u32,
    text: String,
    spec: spec::Spec,
    engine: Box<Engine>,
    probes: Vec<ProbeInfo>,
    /// Locations of each probe, as breakpoints (never in `Session::bps`).
    locs: Vec<UserBp>,
    sites: HashMap<u64, Site>,
    /// Addresses of every breakpoint (probes, user, library loads): pages holding one
    /// are read through the target.
    bp_addrs: Vec<u64>,
    /// Modules whose probe locations are resolved.
    placed: Vec<std::path::PathBuf>,
    details: HashMap<u64, HitDetail>,
    paths: HashMap<u64, Vec<PathFrame>>,
    work: Duration,
    user_passes: u64,
    /// Sites on a debug register.
    hw_sites: usize,
    /// The watchpoints of `watch` probes (probe, target id) and their sites (by probe and
    /// the pc after each writing instruction).
    watch_ids: Vec<(usize, ldb_target::BpId)>,
    watch_sites: HashMap<(usize, u64), Site>,
    /// Per probe, per `set`: (writes, failures, the first failure).
    set_stats: Vec<Vec<(u64, u64, Option<String>)>>,
    /// Jumps back into a probed function from a helper it tail-jumps to, by address
    /// (breakpoints of their own, `crate::reentry`).
    jumps_back: HashMap<u64, JumpBack>,
    /// The latest entries of each watched function per thread: (entry, thread) to
    /// (stack pointer at the entry, return address), the newest last.
    entries: HashMap<(u64, u32), Vec<(u64, u64)>>,
    /// A thread about to re-enter a function by a jump back: thread to (entry, stack
    /// pointer, the helper).
    pending: HashMap<u32, (u64, u64, String)>,
    notes: Vec<String>,
    /// `probe *ADDR` probes whose address names a symbol of a library not loaded yet
    /// (the experiment started the program): evaluated again at each library load.
    addr_pending: Vec<(usize, String)>,
    last_progress: Instant,
    started: Instant,
}

/// A breakpoint on a jump back to a probed function's entry.
struct JumpBack {
    /// The function's entry (run-time address).
    entry: u64,
    /// The helper the jump is in.
    from: String,
    id: ldb_target::BpId,
}

/// Entries of a function kept per thread to recognise a re-entry.
const KEEP_ENTRIES: usize = 8;

/// How a run ended.
enum End {
    /// The engine stopped it at a hit of `probe` in `tid` at `addr`.
    Probe { tid: Tid, addr: u64, probe: usize },
    /// Something else: the stop to record.
    Other { kind: StopKind, tid: Option<Tid> },
}

/// The watchpoints of `probe watch EXPR`: the expression evaluated at the current stop
/// (frame 0 of its thread), or with globals only when the experiment started the program;
/// returns the target's watchpoints and a description.
fn watch_probe(s: &mut Session, t: &mut Target, expr: &str, launched: bool) -> Result<(Vec<ldb_target::BpId>, String), Failure> {
    let tid = if launched { t.pid() } else { s.pick_thread(None)? };
    if !launched {
        s.bt(Some(t), tid, 2)?;
    }
    let fid = s.frame_id(tid, 0);
    let failed = |f: Failure| {
        let fix = if launched {
            "the experiment starts the program, so `probe watch` can name only globals and fixed addresses; to watch a local or a heap object, stop where it exists first (ldb break <function>, ldb run), then run the experiment from there".to_string()
        } else {
            f.fix.clone().unwrap_or_else(|| "ldb print '<expr>' (the expression at this stop)".into())
        };
        Failure::new(&f.code, format!("probe watch {expr}: {}", f.message)).fix(fix)
    };
    let (addr, size) = match pexpr::evaluate_in_frame(s, t, tid, 0, &fid, expr) {
        Ok(ev) if ev.value.in_memory => (ev.value.addr, ev.value.cls.size),
        Ok(_) => return Err(Failure::new("usage", format!("probe watch {expr}: not an object in memory")).fix("watch an lvalue: a variable, p->field, a[i], *(int *)0x4052a0")),
        // A fixed address not mapped yet when the program starts (the heap): its address
        // and size need no read, and debug registers watch unmapped addresses too.
        Err(f) if launched && f.message.contains("Cannot access memory") => match pexpr::evaluate_in_frame(s, t, tid, 0, &fid, &format!("&({expr})")) {
            Ok(p) if p.value.cls.kind == ldb_cexpr::consts::K_PTR && p.value.cls.has_tsize => (p.value.as_u64(), p.value.cls.tsize),
            _ => return Err(failed(f)),
        },
        Err(f) => return Err(failed(f)),
    };
    let pieces = crate::watch::pieces(addr, size);
    let free = crate::watch::SLOTS.saturating_sub(crate::watch::used_slots(t));
    if size == 0 || pieces.len() > free {
        return Err(Failure::new("unavailable", format!("probe watch {expr}: {size} bytes at {:#x} need {} debug registers; {free} are free", addr, pieces.len()))
            .fix("watch a member or element of 8 bytes or less (ldb breaks lists the watchpoints in use)"));
    }
    let mut ids = Vec::new();
    for (a, l) in pieces {
        match t.insert_watchpoint(a, l, ldb_target::WatchKind::Write) {
            Ok(id) => ids.push(id),
            Err(e) => {
                for id in ids {
                    let _ = t.remove_breakpoint(id);
                }
                return Err(Failure::new("target", format!("probe watch {expr}: cannot set the debug registers: {e}")));
            }
        }
    }
    Ok((ids, format!("writes to {expr} ({size} bytes at {:#x})", addr)))
}

fn probe_bpspec(s: &mut Session, t: &Target, text: &str, p: &ProbeSpec) -> Result<BpSpec, Failure> {
    let loc = span_text(text, p.loc);
    match p.kind {
        LOC_FUNC => Ok(BpSpec::Func(loc)),
        LOC_LINE => Ok(BpSpec::Line(loc, p.line as u64)),
        LOC_ADDR => Ok(BpSpec::Addr(s.eval_addr(Some(t), &loc, None)?)),
        _ => Err(Failure::new("unavailable", format!("probes on system calls and signals are not supported yet: {}", span_text(text, p.stmt)))
            .fix("probe a function that makes the call instead (e.g. probe write; capture $rdi)")),
    }
}

/// Resolves every probe in the loaded modules not handled yet; places and inserts the
/// new locations, adding their sites.
fn place_probes(s: &mut Session, t: &mut Target, r: &mut Running) {
    let mut still = Vec::new();
    for (p, loc) in std::mem::take(&mut r.addr_pending) {
        match s.eval_addr(Some(&*t), &loc, None) {
            Ok(x) => r.locs[p].locs.push(BpLoc { module: None, link: x, addr: Some(x), target_id: None, inlined: false, desc: String::new() }),
            Err(_) => still.push((p, loc)),
        }
    }
    r.addr_pending = still;
    let fresh: Vec<crate::modules::Loaded> = s.modules.loaded.iter().filter(|l| !r.placed.contains(&l.path)).cloned().collect();
    for l in &fresh {
        r.placed.push(l.path.clone());
        for b in r.locs.iter_mut() {
            if !matches!(b.spec, BpSpec::Addr(_)) {
                exec::resolve_in(b, l.module.clone(), l.path.clone());
            }
        }
    }
    for b in r.locs.iter_mut() {
        exec::prune_inlined(b, Some(&mut *t));
    }
    for (p, b) in r.locs.iter_mut().enumerate() {
        if r.engine.probes[p].disabled || r.spec.probes[p].kind == LOC_WATCH {
            continue;
        }
        let keep = exec::bp_function(b);
        for l in b.locs.iter_mut() {
            if l.addr.is_none() {
                l.addr = match &l.module {
                    None => Some(l.link),
                    Some(path) => s.modules.loaded.iter().find(|m| &m.path == path).map(|m| l.link.wrapping_add(m.bias)),
                };
            }
            let Some(a) = l.addr else { continue };
            if l.desc.is_empty() {
                l.desc = s.describe_entry(a, keep.as_deref());
            }
            if l.target_id.is_none() {
                // A debug-register breakpoint costs one stop per hit (the kernel resumes
                // past it), a software one two (the trap, then a single step over the
                // original instruction): the first sites get the four debug registers,
                // unless a user breakpoint shares the address.
                let hw = if s.bps_at(a).is_empty() { t.insert_hw_breakpoint(a).ok() } else { None };
                let ins = match hw {
                    Some(id) => {
                        r.hw_sites += 1;
                        Ok(id)
                    }
                    None => t.insert_breakpoint(a),
                };
                match ins {
                    Ok(id) => {
                        l.target_id = Some(id);
                        if !r.bp_addrs.contains(&a) {
                            r.bp_addrs.push(a);
                        }
                    }
                    Err(e) => {
                        if r.notes.len() < 8 {
                            r.notes.push(format!("p{}: cannot insert a breakpoint at {a:#x}: {e}", p + 1));
                        }
                        continue;
                    }
                }
            }
            let site = r.sites.entry(a).or_insert_with(|| Site { probes: Vec::new(), keep: Vec::new(), ready: false, scope: None, exprs: Vec::new(), needs_cfa: false, reentry_of: None });
            if !site.probes.contains(&p) {
                site.probes.push(p);
                site.ready = false;
            }
            if keep.is_some() && !l.inlined && site.reentry_of.is_none() {
                site.reentry_of = place_jump_backs(s, t, &mut r.jumps_back, &mut r.bp_addrs, a);
            }
        }
        let info = &mut r.probes[p];
        info.locations = b.locs.iter().filter(|l| l.target_id.is_some()).count();
        if info.where_.is_none() {
            info.where_ = b.locs.iter().find(|l| l.target_id.is_some()).map(|l| l.desc.clone());
        }
    }
    if let Some((a, _)) = s.solib_bp {
        if !r.bp_addrs.contains(&a) {
            r.bp_addrs.push(a);
        }
    }
    for b in &s.bps {
        for l in &b.locs {
            if let Some(a) = l.addr.filter(|_| l.target_id.is_some()) {
                if !r.bp_addrs.contains(&a) {
                    r.bp_addrs.push(a);
                }
            }
        }
    }
}

/// Removes the breakpoints of probe `p`.
fn remove_probe(t: &mut Target, r: &mut Running, p: usize) {
    for (_, id) in r.watch_ids.iter().filter(|(q, _)| *q == p) {
        let _ = t.remove_breakpoint(*id);
    }
    r.watch_ids.retain(|(q, _)| *q != p);
    if let Some(b) = r.locs.get_mut(p) {
        for l in b.locs.iter_mut() {
            if let Some(id) = l.target_id.take() {
                let _ = t.remove_breakpoint(id);
            }
        }
    }
}

fn remove_all(t: &mut Target, r: &mut Running) {
    for p in 0..r.locs.len() {
        remove_probe(t, r, p);
    }
    for (_, j) in r.jumps_back.drain() {
        let _ = t.remove_breakpoint(j.id);
    }
}

/// For a function probe at `a`: the jumps back to the function's entry from the helpers it
/// tail-jumps to get a breakpoint each (`crate::reentry`). Returns the function's entry
/// when there are any.
fn place_jump_backs(s: &Session, t: &mut Target, jumps: &mut HashMap<u64, JumpBack>, bp_addrs: &mut Vec<u64>, a: u64) -> Option<u64> {
    let l = s.modules.find(a)?;
    let f = l.module.index.function_at(&l.module.elf, a.wrapping_sub(l.bias)).filter(|h| !h.data)?;
    let entry = f.low.wrapping_add(l.bias);
    let mut any = jumps.values().any(|j| j.entry == entry);
    for j in crate::reentry::jumps_back(&l.module, f.low) {
        let at = j.site.wrapping_add(l.bias);
        if jumps.contains_key(&at) {
            continue;
        }
        if let Ok(id) = t.insert_breakpoint(at) {
            jumps.insert(at, JumpBack { entry, from: j.from, id });
            if !bp_addrs.contains(&at) {
                bp_addrs.push(at);
            }
            any = true;
        }
    }
    any.then_some(entry)
}

/// A jump back to a probed function was reached: when the function's latest entries in
/// this thread include one with this stack pointer and return address, the thread is
/// back in that call, and its next probe hit there is a re-entry.
fn on_jump_back(s: &mut Session, t: &mut Target, r: &mut Running, tid: Tid, addr: u64, regs: Option<UserRegs>) {
    let Some(j) = r.jumps_back.get(&addr) else { return };
    let user = match regs {
        Some(x) => x,
        None => match t.regs(tid) {
            Ok(x) => x,
            Err(_) => return,
        },
    };
    let thread = s.threads.id(tid);
    let ret = {
        let mut mem = FastMem::new(t, &r.bp_addrs);
        mem.read(user.rsp, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap()))
    };
    let Some(ret) = ret else { return };
    if r.entries.get(&(j.entry, thread)).is_some_and(|v| v.contains(&(user.rsp, ret))) {
        r.pending.insert(thread, (j.entry, user.rsp, j.from.clone()));
    }
}

fn verdict(r: Result<Value, String>) -> (u8, Option<String>) {
    match r {
        Ok(v) => (if v.is_true() { V_TRUE } else { V_FALSE }, None),
        Err(m) => (V_ERROR, Some(m)),
    }
}

/// Evaluates a compiled expression (or its compile error) at a hit.
fn eval_at(c: &Result<Compiled, String>, text: &str, sc: Option<&SiteScope>, regs: &HitRegs, mem: &mut dyn Mem) -> Result<Value, String> {
    match c {
        Ok(c) => evaluate(c, sc, regs, mem).map_err(|e| eval_error(text, e, c.home.cxx)),
        Err(m) => Err(m.lines().next().unwrap_or("").to_string()),
    }
}

/// The digest of the `depth` innermost frames, and the frames (outermost first).
fn call_path(s: &Session, regs: &UserRegs, depth: u8, mem: &mut dyn Mem, known: &HashMap<u64, Vec<PathFrame>>, keep: &[String]) -> (u64, Option<Vec<PathFrame>>) {
    let u = unwind(mem, &s.modules, regs, depth as usize);
    let mut h = ldb_probe::hash::FNV_OFFSET;
    for f in &u.frames {
        h = ldb_probe::hash::mix_u64(h, f.pc());
    }
    if h == 0 {
        h = 1;
    }
    if known.contains_key(&h) {
        return (h, None);
    }
    let mut frames = display_frames(&s.modules, &u.frames, keep);
    // Frames below the outermost `main` (`__libc_start_call_main`, `_start`) are left out,
    // the rule `bt` and the viewer's stop backtraces follow, so a call path and a stop's
    // backtrace through the same calls start at the same frame.
    if let Some(i) = frames.iter().rposition(|f| f.func.as_deref() == Some("main")) {
        frames.truncate(i + 1);
    }
    let mut out: Vec<PathFrame> = frames
        .iter()
        .map(|f| PathFrame { func: f.func.clone().unwrap_or_else(|| f.func_text.clone()), file: f.file.clone(), line: f.line, inlined: f.inlined, module: f.module.clone() })
        .collect();
    out.reverse();
    (h, Some(out))
}

/// A write of a `set` action, made once the hit's reads are done.
enum Write {
    Mem(u64, Vec<u8>),
    /// A register of the hit's thread (its 64-bit name) and the value's bytes.
    Reg(&'static str, Vec<u8>),
}

/// The register a `set` action's left side `text` (`LHS = RHS`) names at a hit: `$reg`, or
/// a variable of the site held whole in one register there.
fn register_lvalue(text: &str, lc: &Compiled, sc: Option<&SiteScope>, mem: &mut dyn Mem) -> Option<&'static str> {
    let (lhs, _) = crate::call::split_assign(text)?;
    let lhs = lhs.trim();
    if let Some(r) = lhs.strip_prefix('$') {
        return crate::call::register_slot(r).map(|(long, _)| long);
    }
    if !pexpr::plain_name(lhs) {
        return None;
    }
    match lc.idents.as_slice() {
        [Ident::Local(i, _)] => {
            let x = sc?;
            let view = x.fs.ux.view(&x.fs.module.index, &x.fs.module.elf)?;
            vars::located_register(&vars::locate_var(&x.fs, view, mem, x.fs.vars.get(*i)?))
        }
        _ => None,
    }
}

/// One hit of the probes at `addr`: drives the engine. Returns the probe that stopped
/// the experiment, if one did.
fn on_hit(s: &mut Session, t: &mut Target, r: &mut Running, tid: Tid, addr: u64, regs: Option<UserRegs>) -> Result<Option<usize>, Failure> {
    let user = match regs {
        Some(x) => x,
        None => t.regs(tid).map_err(exec::target_failure)?,
    };
    let thread = s.threads.id(tid);
    let Some(mut site) = r.sites.remove(&addr) else { return Ok(None) };
    if !site.ready {
        prepare_site(s, &mut site, addr, r);
    }
    let result = hit_site(s, t, r, &mut site, tid, thread, addr, user);
    r.sites.insert(addr, site);
    result
}

#[allow(clippy::too_many_arguments)]
fn hit_site(s: &mut Session, t: &mut Target, r: &mut Running, site: &mut Site, tid: Tid, thread: u32, addr: u64, user: UserRegs) -> Result<Option<usize>, Failure> {
    let bps = std::mem::take(&mut r.bp_addrs);
    let mut writes: Vec<Write> = Vec::new();
    let res = {
        let mut mem = FastMem::new(t, &bps);
        let at_entry = site.reentry_of == Some(addr);
        let cfa = if site.needs_cfa || site.reentry_of.is_some() && !at_entry { unwind(&mut mem, &s.modules, &user, 2).frames.first().and_then(|f| f.cfa) } else { None };
        let phys = PhysFrame { regs: regs_from_user(&user), strategy: ldb_unwind::Strategy::Context, pc_exact: true, cfa };
        let regs = HitRegs { user, phys };
        // A re-entry of the probed function by a jump back from its helper is the same
        // call: not a hit. Otherwise the entry is remembered for the jumps back to come.
        let pending = r.pending.remove(&thread);
        let mut reentry = None;
        if let Some(entry) = site.reentry_of {
            let sp = if at_entry { Some(user.rsp) } else { cfa.map(|c| c.wrapping_sub(8)) };
            if let Some(sp) = sp {
                match pending {
                    Some((e, psp, from)) if e == entry && psp == sp => reentry = Some(from),
                    _ => {
                        if let Some(ret) = mem.read(sp, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap())) {
                            let v = r.entries.entry((entry, thread)).or_default();
                            v.retain(|x| *x != (sp, ret));
                            v.push((sp, ret));
                            if v.len() > KEEP_ENTRIES {
                                v.remove(0);
                            }
                        }
                    }
                }
            }
        }
        if let Some(from) = &reentry {
            for &p in &site.probes {
                let info = &mut r.probes[p];
                info.reentries += 1;
                if !info.reentered_from.contains(from) {
                    info.reentered_from.push(from.clone());
                }
            }
        }
        if let Some(sc) = site.scope.as_mut() {
            sc.fs.fc = FrameCtx { phys, lookup_pc: addr, cfa, bias: sc.fs.fc.bias };
        }
        let mut stop = None;
        let mut disable = Vec::new();
        for sp in site.exprs.iter().filter(|_| reentry.is_none()) {
            let p = sp.probe;
            let before = r.engine.seq;
            let mut values: Vec<(String, bool)> = Vec::new();
            let mut ask = engine::hit(&mut r.engine, p, thread, addr).map_err(protocol)?;
            let sc = site.scope.as_ref();
            loop {
                ask = match ask {
                    Ask::Cond { .. } => {
                        let text = r.probes[p].cond.clone().unwrap_or_default();
                        let (v, err) = match &sp.cond {
                            Some(c) => verdict(eval_at(c, &text, sc, &regs, &mut mem)),
                            None => (V_TRUE, None),
                        };
                        if let Some(m) = err {
                            r.probes[p].cond_error.get_or_insert(m);
                        }
                        engine::cond(&mut r.engine, v).map_err(protocol)?
                    }
                    Ask::Capture { k, .. } => {
                        let k = k as usize;
                        let text = r.probes[p].caps.get(k).cloned().unwrap_or_default();
                        let (cls, bits, txt, cut) = match sp.caps.get(k) {
                            Some(Ok(c)) => match evaluate(c, sc, &regs, &mut mem) {
                                Ok(v) => {
                                    let (cls, bits) = classify(&v);
                                    match value_text(c, &v, &mut mem) {
                                        Ok((t, cut)) => (cls, bits, t, cut),
                                        Err(e) => (C_ERROR, 0, format!("<{}>", eval_error(&text, e, c.home.cxx)), false),
                                    }
                                }
                                Err(e) => (C_ERROR, 0, format!("<{}>", eval_error(&text, e, c.home.cxx)), false),
                            },
                            Some(Err(m)) => (C_ERROR, 0, format!("<{}>", m.lines().next().unwrap_or("")), false),
                            None => (C_ERROR, 0, "<no such capture>".to_string(), false),
                        };
                        if cls == C_ERROR {
                            if let Some(slot) = r.probes[p].cap_errors.get_mut(k) {
                                slot.get_or_insert_with(|| txt.trim_start_matches('<').trim_end_matches('>').to_string());
                            }
                        }
                        let a = engine::capture(&mut r.engine, cls, bits, txt.as_bytes(), cut).map_err(protocol)?;
                        values.push((txt, cut));
                        a
                    }
                    Ask::Path { depth, .. } => {
                        let (h, frames) = call_path(s, &user, depth, &mut mem, &r.paths, &site.keep);
                        if let Some(f) = frames {
                            r.paths.insert(h, f);
                        }
                        engine::path(&mut r.engine, h).map_err(protocol)?
                    }
                    Ask::When { k, .. } => {
                        let k = k as usize;
                        let text = span_text(&r.text, r.spec.when[k.min(MAX_WHEN - 1)]);
                        let (v, err) = match sp.whens.get(k) {
                            Some(Some(c)) => verdict(eval_at(c, &text, sc, &regs, &mut mem)),
                            _ => (V_FALSE, None),
                        };
                        if let Some(m) = err {
                            r.probes[p].when_error.get_or_insert(m);
                        }
                        engine::when(&mut r.engine, v).map_err(protocol)?
                    }
                    Ask::Resume => break,
                    Ask::Disable { .. } => {
                        disable.push(p);
                        break;
                    }
                    Ask::Stop { .. } => {
                        stop = Some(p);
                        break;
                    }
                };
            }
            if r.engine.seq > before {
                let row = &r.engine.row;
                r.details.insert(r.engine.seq, HitDetail { probe: p, thread, pc: addr, nth: row.nth, values, path: row.path });
                // `set` actions, at recorded hits: written once the hit's reads are done.
                for (k, st) in sp.sets.iter().enumerate() {
                    let text = span_text(&r.text, r.spec.probes[p].sets[k.min(MAX_SETS - 1)]);
                    let sc = site.scope.as_ref();
                    let out = match st {
                        Ok((lc, rc)) => match (evaluate(lc, sc, &regs, &mut mem), evaluate(rc, sc, &regs, &mut mem)) {
                            (Ok(lv), Ok(rv)) if lv.in_memory => crate::call::assign_bytes(&lv, &rv, &text, &mut mem).map(|b| Write::Mem(lv.addr, b)),
                            (Ok(lv), Ok(rv)) => match register_lvalue(&text, lc, sc, &mut mem) {
                                Some(reg) => crate::call::assign_bytes(&lv, &rv, &text, &mut mem).map(|b| Write::Reg(reg, b)),
                                None => Err("the left side is not an object in memory or in one register (a computed value, a constant, or a value split over registers)".to_string()),
                            },
                            (Err(e), _) => Err(eval_error(&text, e, lc.home.cxx)),
                            (_, Err(e)) => Err(eval_error(&text, e, rc.home.cxx)),
                        },
                        Err(m) => Err(m.clone()),
                    };
                    let stat = &mut r.set_stats[p][k];
                    match out {
                        Ok(w) => {
                            writes.push(w);
                            stat.0 += 1;
                        }
                        Err(m) => {
                            stat.1 += 1;
                            stat.2.get_or_insert(m);
                        }
                    }
                }
            }
            if stop.is_some() {
                break;
            }
        }
        Ok::<_, Failure>((stop, disable))
    };
    r.bp_addrs = bps;
    for w in writes {
        match w {
            Write::Mem(a, b) => {
                if let Err(e) = t.write_memory(a, &b) {
                    r.notes.push(format!("a set action could not write {} bytes at {a:#x}: {e}", b.len()));
                }
            }
            Write::Reg(reg, b) => {
                if let Err(e) = crate::call::write_register(t, tid, reg, &b) {
                    r.notes.push(format!("a set action could not write register {reg}: {}", e.message));
                }
            }
        }
    }
    let (stop, disable) = res?;
    for p in disable {
        remove_probe(t, r, p);
    }
    if r.details.len() > KEEP_DETAILS {
        let e = &r.engine;
        r.details.retain(|seq, _| engine::retained(e, *seq));
    }
    if r.paths.len() > KEEP_PATHS {
        let e = &r.engine;
        r.paths.retain(|h, _| e.probes.iter().any(|ps| ps.paths.slots[..ps.paths.n.min(SLOTS)].iter().any(|x| x.key == *h)));
    }
    Ok(stop)
}

fn protocol(e: Error) -> Failure {
    Failure::new("internal", format!("experiment engine protocol error: {e:?}"))
}

/// Runs the program until the experiment ends. The session lock is taken at each event.
fn run(shared: &Shared, t: &mut Target, r: &mut Running, deadline: Instant) -> Result<End, Failure> {
    let interrupt = shared.lock().interrupt.clone();
    loop {
        let (ev, regs) = t.resume_regs(deadline).map_err(exec::target_failure)?;
        let t0 = Instant::now();
        match ev {
            StopEvent::Breakpoint { tid, addr, .. } => {
                let mut s = shared.lock();
                if r.jumps_back.contains_key(&addr) {
                    on_jump_back(&mut s, t, r, tid, addr, regs);
                    if !r.sites.contains_key(&addr) {
                        if !s.bps_at(addr).is_empty() {
                            r.user_passes += 1;
                        }
                        continue;
                    }
                }
                if r.sites.contains_key(&addr) {
                    let stop = on_hit(&mut s, t, r, tid, addr, regs)?;
                    r.work += t0.elapsed();
                    if r.last_progress.elapsed() >= Duration::from_secs(1) {
                        r.last_progress = Instant::now();
                        progress(&s, r);
                    }
                    if let Some(p) = stop {
                        return Ok(End::Probe { tid, addr, probe: p });
                    }
                    continue;
                }
                if s.solib_bp.is_some_and(|(x, _)| x == addr) {
                    exec::sync_process(&mut s, t);
                    place_probes(&mut s, t, r);
                    continue;
                }
                if !s.bps_at(addr).is_empty() {
                    r.user_passes += 1;
                }
                continue;
            }
            StopEvent::Signal { tid, info } => {
                engine::end(&mut r.engine, R_SIGNAL);
                return Ok(End::Other { kind: StopKind::Signal { info }, tid: Some(tid) });
            }
            StopEvent::Watchpoint { tid, id, addr, pc } => {
                let mut s = shared.lock();
                if let Some(p) = r.watch_ids.iter().find(|(_, w)| *w == id).map(|(p, _)| *p) {
                    let user = t.regs(tid).map_err(exec::target_failure)?;
                    let thread = s.threads.id(tid);
                    let mut site = r.watch_sites.remove(&(p, pc)).unwrap_or_else(|| Site { probes: vec![p], keep: Vec::new(), ready: false, scope: None, exprs: Vec::new(), needs_cfa: false, reentry_of: None });
                    if !site.ready {
                        prepare_site(&s, &mut site, pc, r);
                    }
                    let res = hit_site(&mut s, t, r, &mut site, tid, thread, pc, user);
                    r.watch_sites.insert((p, pc), site);
                    r.work += t0.elapsed();
                    if let Some(p) = res? {
                        return Ok(End::Probe { tid, addr: pc, probe: p });
                    }
                    continue;
                }
                if crate::watch::experiment_pass(&mut s, t, id) {
                    r.user_passes += 1;
                    continue;
                }
                engine::end(&mut r.engine, R_ERROR);
                return Ok(End::Other { kind: StopKind::Watchpoint { addr }, tid: Some(tid) });
            }
            StopEvent::Step { tid } => {
                engine::end(&mut r.engine, R_ERROR);
                return Ok(End::Other { kind: StopKind::Step { done: 1, asked: 1 }, tid: Some(tid) });
            }
            StopEvent::ThreadCreated { .. } | StopEvent::ThreadExited { .. } | StopEvent::Forked { .. } => continue,
            StopEvent::Exec { .. } => {
                let mut s = shared.lock();
                let path = t.exe_path().map(|p| p.display().to_string()).unwrap_or_default();
                s.solib_bp = None;
                s.modules.clear_process();
                if let Ok(m) = s.modules.get_or_load(&std::path::PathBuf::from(&path)) {
                    s.modules.main = Some(m);
                }
                for b in &mut s.bps {
                    for l in &mut b.locs {
                        l.target_id = None;
                        l.addr = None;
                    }
                }
                // exec removed every breakpoint: place the probes again in the new program.
                for b in r.locs.iter_mut() {
                    b.locs.clear();
                }
                r.sites.clear();
                r.placed.clear();
                r.bp_addrs.clear();
                r.jumps_back.clear();
                r.entries.clear();
                r.pending.clear();
                r.watch_ids.clear();
                r.watch_sites.clear();
                crate::watch::exec_happened(&mut s);
                exec::sync_process(&mut s, t);
                place_probes(&mut s, t, r);
                r.notes.push(format!("the process exec'd {path}; probes were placed again"));
                continue;
            }
            StopEvent::Exited { code } => {
                engine::end(&mut r.engine, R_EXITED);
                return Ok(End::Other { kind: StopKind::Exited { code }, tid: None });
            }
            StopEvent::Killed { sig, .. } => {
                engine::end(&mut r.engine, R_SIGNAL);
                return Ok(End::Other { kind: StopKind::Killed { sig }, tid: None });
            }
            StopEvent::DeadlineExpired { unresponsive } => {
                let secs = r.started.elapsed().as_secs_f64();
                let kind = if interrupt.load(Ordering::Relaxed) {
                    engine::end(&mut r.engine, R_INTERRUPTED);
                    StopKind::Interrupted { secs, unresponsive }
                } else {
                    engine::end(&mut r.engine, R_DEADLINE);
                    StopKind::Deadline { secs, unresponsive }
                };
                return Ok(End::Other { kind, tid: None });
            }
        }
    }
}

/// `experiment.progress` for the live viewer (at most once a second).
fn progress(s: &Session, r: &Running) {
    if !s.obs.enabled() {
        return;
    }
    let probes: Vec<Json> = (0..r.spec.n)
        .map(|p| Json::obj().with("id", format!("p{}", p + 1)).with("hits", r.engine.probes[p].hits).with("recorded", r.engine.probes[p].recorded))
        .collect();
    s.obs.emit(
        "experiment.progress",
        Json::obj()
            .with("id", format!("x{}", r.id))
            .with("elapsed", (r.started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0)
            .with("hits", r.engine.hits)
            .with("recorded", r.engine.seq)
            .with("probes", probes),
    );
}

/// `ldb experiment '<spec>' [--deadline S] [--restart] [--max-hits N]`.
pub fn cmd_experiment(shared: &Shared, tg: &mut Option<Target>, a: &Args, deadline: Instant, req: &ClientRequest) -> CmdResult {
    let text = spec_text(a)?;
    let sp = spec::parse(text.as_bytes()).map_err(|e| spec_failure(&text, e))?;
    let max_hits = match a.num("max-hits")? {
        None => DEFAULT_MAX_HITS,
        Some(n) if (1..=MAX_MAX_HITS).contains(&n) => n,
        Some(n) => return Err(Failure::new("usage", format!("--max-hits {n} is out of range (1 to {MAX_MAX_HITS})"))),
    };
    let mut s = shared.lock();
    s.need_program()?;
    let mut notes = Vec::new();
    let alive = s.proc.is_some() && tg.is_some();
    if alive && a.has("restart") {
        if let Some(t) = tg.take() {
            let _ = t.kill();
        }
        exec::process_gone(&mut s);
    }
    let mut launched = false;
    if tg.is_none() || s.proc.is_none() {
        let mut t = exec::launch(&mut s)?;
        exec::sync_process(&mut s, &mut t);
        *tg = Some(t);
        launched = true;
        if !alive {
            notes.push("started the program".to_string());
        }
    }
    let Some(t) = tg.as_mut() else { return Err(s.no_process()) };
    // The probes.
    let mut probes = Vec::new();
    let mut locs = Vec::new();
    let mut watch_ids: Vec<(usize, ldb_target::BpId)> = Vec::new();
    let mut watch_where: Vec<Option<String>> = vec![None; sp.n];
    let undo = |t: &mut Target, ids: &[(usize, ldb_target::BpId)]| {
        for (_, id) in ids {
            let _ = t.remove_breakpoint(*id);
        }
    };
    for (p, ps) in sp.probes[..sp.n].iter().enumerate() {
        if ps.kind == LOC_WATCH {
            // Watched first: the debug registers go to watch probes before breakpoints.
            match watch_probe(&mut s, t, &span_text(&text, ps.loc), launched) {
                Ok((ids, w)) => {
                    watch_ids.extend(ids.into_iter().map(|id| (p, id)));
                    watch_where[p] = Some(w);
                }
                Err(f) => {
                    undo(t, &watch_ids);
                    if launched {
                        if let Some(t) = tg.take() {
                            let _ = t.kill();
                        }
                        exec::process_gone(&mut s);
                    }
                    return Err(f);
                }
            }
        }
    }
    let mut addr_pending: Vec<(usize, String)> = Vec::new();
    for (p, ps) in sp.probes[..sp.n].iter().enumerate() {
        let bs = if ps.kind == LOC_WATCH {
            BpSpec::Addr(0)
        } else {
            match probe_bpspec(&mut s, t, &text, ps) {
                Ok(b) => b,
                // `*sym+off` in a library the program has not loaded yet: placed when it is.
                Err(f) if launched && ps.kind == LOC_ADDR && f.code == "not-found" => {
                    addr_pending.push((p, span_text(&text, ps.loc)));
                    BpSpec::Addr(0)
                }
                Err(f) => {
                    undo(t, &watch_ids);
                    if launched {
                        if let Some(t) = tg.take() {
                            let _ = t.kill();
                        }
                        exec::process_gone(&mut s);
                    }
                    return Err(f);
                }
            }
        };
        let name = (!spec::is_empty(ps.name)).then(|| span_text(&text, ps.name));
        let at = span_text(&text, ps.stmt).trim_start_matches("probe").trim().trim_start_matches("at ").to_string();
        let at = match &name {
            Some(n) => at.trim_end().trim_end_matches(n.as_str()).trim_end().trim_end_matches(" as").trim_end().to_string(),
            None => at,
        };
        probes.push(ProbeInfo {
            id: format!("p{}", p + 1),
            name,
            at: at.clone(),
            where_: None,
            locations: 0,
            cond: (!spec::is_empty(ps.cond)).then(|| span_text(&text, ps.cond)),
            caps: (0..ps.ncaps).map(|k| span_text(&text, ps.caps[k])).collect(),
            cond_error: None,
            cap_errors: vec![None; ps.ncaps],
            when_error: None,
            reentries: 0,
            reentered_from: Vec::new(),
        });
        if ps.kind == LOC_WATCH {
            if let Some(info) = probes.last_mut() {
                info.where_ = watch_where[p].clone();
                info.locations = 1;
            }
        }
        let mut b = UserBp { id: 0, spec: bs.clone(), text: at, temporary: true, hits: 0, locs: Vec::new(), line_used: None, error: None };
        if let (BpSpec::Addr(x), false, false) = (bs, ps.kind == LOC_WATCH, addr_pending.iter().any(|(q, _)| *q == p)) {
            b.locs.push(BpLoc { module: None, link: x, addr: Some(x), target_id: None, inlined: false, desc: String::new() });
        }
        locs.push(b);
    }
    s.experiments.next += 1;
    let id = s.experiments.next;
    let mut r = Running {
        id,
        text: text.clone(),
        spec: sp,
        engine: Box::new(engine::new(engine::plan_of(&sp, max_hits))),
        probes,
        locs,
        sites: HashMap::new(),
        bp_addrs: Vec::new(),
        placed: Vec::new(),
        details: HashMap::new(),
        paths: HashMap::new(),
        work: Duration::ZERO,
        user_passes: 0,
        hw_sites: 0,
        watch_ids,
        watch_sites: HashMap::new(),
        set_stats: (0..sp.n).map(|p| vec![(0, 0, None); sp.probes[p].nsets]).collect(),
        jumps_back: HashMap::new(),
        entries: HashMap::new(),
        pending: HashMap::new(),
        notes: Vec::new(),
        addr_pending,
        last_progress: Instant::now(),
        started: Instant::now(),
    };
    place_probes(&mut s, t, &mut r);
    // Compile at every placed site now: an expression that fails everywhere is refused
    // before the program runs.
    let addrs: Vec<u64> = r.sites.keys().copied().collect();
    for a in addrs {
        if let Some(mut site) = r.sites.remove(&a) {
            prepare_site(&s, &mut site, a, &r);
            r.sites.insert(a, site);
        }
    }
    if let Some(f) = refuse(&r) {
        remove_all(t, &mut r);
        undo(t, &r.watch_ids);
        s.experiments.next -= 1;
        if launched {
            // Started for nothing: back to not started.
            if let Some(t) = tg.take() {
                let _ = t.kill();
            }
            exec::process_gone(&mut s);
        }
        return Err(f);
    }
    // Probes not placed yet: said at the end if no library that loads has them.
    let unplaced: Vec<(usize, &'static str)> = r
        .probes
        .iter()
        .enumerate()
        .filter(|(_, info)| info.locations == 0)
        .map(|(p, _)| {
            let what = match &r.locs[p].spec {
                BpSpec::Func(_) => "no such function in the modules loaded so far (it would be placed when a library that has it loads)",
                BpSpec::Line(..) => "no code at that line in the modules loaded so far (it would be placed when a library that has it loads)",
                BpSpec::Addr(_) if r.addr_pending.iter().any(|(q, _)| *q == p) => "no such symbol in the modules loaded so far (it would be placed when a library that has it loads)",
                BpSpec::Addr(_) => "the breakpoint could not be inserted",
            };
            (p, what)
        })
        .collect();
    let out_from = s.output_len();
    s.output_mark = out_from;
    drop(s);
    let r_end = run(shared, t, &mut r, deadline);
    // The end: remove the probes, record the stop, report.
    let mut s = shared.lock();
    let end = match r_end {
        Ok(e) => e,
        Err(f) => {
            if let Some(t) = tg.as_mut() {
                if let Ok(ldb_target::ProcState::Exited(_) | ldb_target::ProcState::Killed(_)) = t.state() {
                    exec::process_gone(&mut s);
                    *tg = None;
                } else {
                    remove_all(t, &mut r);
                }
            }
            return Err(f);
        }
    };
    let seconds = r.started.elapsed().as_secs_f64();
    // Keep the details of the hits the tables name, and the frames of their call paths.
    {
        let e = &r.engine;
        r.details.retain(|seq, _| engine::retained(e, *seq));
        r.paths.retain(|h, _| e.probes.iter().any(|ps| ps.paths.slots[..ps.paths.n.min(SLOTS)].iter().any(|x| x.key == *h)));
    }
    let (kind, tid) = match end {
        End::Probe { tid, addr, probe } => {
            let label = r.probes[probe].label();
            let d = done_view(&r, seconds);
            let why = d.reason_text();
            (StopKind::Probe { addr, xid: r.id, probe: label, hit: r.engine.stop_seq, why }, Some(tid))
        }
        End::Other { kind, tid } => (kind, tid),
    };
    let exited = kind.is_exit();
    if !exited {
        if let Some(t) = tg.as_mut() {
            remove_all(t, &mut r);
        }
    }
    let ended = match &kind {
        StopKind::Probe { .. } => String::new(),
        StopKind::Signal { info } => signal_name(info.sig),
        StopKind::Exited { code } => format!("the program exited with code {code}"),
        StopKind::Killed { sig } => format!("the program was killed by {}", signal_name(*sig)),
        StopKind::Deadline { secs, .. } => format!("the deadline ({secs:.1} s)"),
        StopKind::Interrupted { .. } => "interrupted (ldb interrupt)".to_string(),
        k => k.reason(),
    };
    exec::record_stop(&mut s, tg.as_mut(), kind, tid);
    if exited {
        *tg = None;
    }
    let event = s.current.as_ref().map(|c| c.id);
    let hits = r.engine.hits.max(1) as f64;
    let mut all_notes = notes;
    for (p, what) in unplaced {
        let info = &r.probes[p];
        if info.locations == 0 {
            all_notes.push(format!("{} {}: {what}", info.label(), info.at));
        }
    }
    all_notes.append(&mut r.notes);
    if r.user_passes > 0 {
        all_notes.push(format!("breakpoints and watchpoints set with `ldb break`/`ldb watch` were passed {} (they do not stop an experiment)", counted(r.user_passes, "time")));
    }
    let mut written = 0;
    for (p, sets) in r.set_stats.iter().enumerate() {
        for (k, (ok, bad, first)) in sets.iter().enumerate() {
            let t = span_text(&r.text, r.spec.probes[p].sets[k]);
            written += ok;
            let mut n = format!("p{} set {t}: written at {ok} hit{} (the run after that is not the unmodified program's)", p + 1, if *ok == 1 { "" } else { "s" });
            if *bad > 0 {
                n.push_str(&format!(", failed at {bad} ({})", first.clone().unwrap_or_default()));
            }
            all_notes.push(n);
        }
    }
    if written > 0 {
        crate::call::mark_modified(&mut s, "set", format!("experiment x{}: {written} writes by set actions", r.id));
    }
    let done = Done {
        id: r.id,
        text: r.text,
        spec: r.spec,
        engine: r.engine,
        probes: r.probes,
        details: r.details,
        paths: r.paths,
        seconds,
        work_us: r.work.as_secs_f64() * 1e6 / hits,
        event,
        ended,
        user_passes: r.user_passes,
        notes: all_notes,
    };
    let stop_doc = exec::stop_report(&mut s, tg.as_ref(), Vec::new(), Some(out_from));
    let doc = results_doc(&s, &done, Some(stop_doc));
    // Journal and viewer.
    let summary = summary_lines(&done);
    let xid = format!("x{}", done.id);
    s.journal.experiment(&xid, &done.text, &summary);
    if s.obs.enabled() {
        let j = event_json(&s, &done);
        s.obs.emit("experiment", j);
    }
    s.experiments.list.push(done);
    while s.experiments.list.len() > KEEP {
        s.experiments.list.remove(0);
    }
    let _ = req;
    Ok(doc)
}

/// The fix of an expression of a probe that compiles nowhere (`m`, the compiler's message).
fn expr_fix(m: &str, at: &str) -> String {
    if m.contains("expression too long") || m.contains("expression too complex") {
        return "shorten it: compare several bytes at once through a cast (*(long *)a->name != *(long *)b->name), or make a part a capture".to_string();
    }
    format!("ldb break {at} then ldb run, and try it with ldb print (the names in scope: ldb locals, ldb args)")
}

/// A refusal before running: an expression that compiles at none of its probe's sites.
fn refuse(r: &Running) -> Option<Failure> {
    for (p, info) in r.probes.iter().enumerate() {
        let sites: Vec<&Site> = r.sites.values().filter(|s| s.probes.contains(&p) && s.ready).collect();
        if sites.is_empty() {
            continue;
        }
        let sp_of = |s: &&Site| s.exprs.iter().find(|x| x.probe == p).map(|x| (x.cond.as_ref().map(|c| c.as_ref().err().cloned()), x.caps.iter().map(|c| c.as_ref().err().cloned()).collect::<Vec<_>>()));
        let all: Vec<_> = sites.iter().filter_map(sp_of).collect();
        if all.is_empty() {
            continue;
        }
        // The condition.
        if let Some(c) = &info.cond {
            if all.iter().all(|(cond, _)| matches!(cond, Some(Some(_)))) {
                let m = all[0].0.clone().flatten().unwrap_or_default();
                return Some(
                    Failure::new("usage", format!("the condition of {} at {} cannot be evaluated: {m}\n  if {c}", info.label(), info.where_.clone().unwrap_or_else(|| info.at.clone())))
                        .fix(expr_fix(&m, &info.at)),
                );
            }
        }
        let sets_of = |st: &&Site| st.exprs.iter().find(|x| x.probe == p).map(|x| x.sets.iter().map(|c| c.as_ref().err().cloned()).collect::<Vec<_>>());
        let all_sets: Vec<_> = sites.iter().filter_map(sets_of).collect();
        for k in 0..r.spec.probes[p].nsets {
            if !all_sets.is_empty() && all_sets.iter().all(|v| v.get(k).is_some_and(|e| e.is_some())) {
                let m = all_sets[0].get(k).cloned().flatten().unwrap_or_default();
                let t = span_text(&r.text, r.spec.probes[p].sets[k]);
                return Some(Failure::new("usage", format!("`set {t}` of {} at {} cannot be compiled: {m}", info.label(), info.where_.clone().unwrap_or_else(|| info.at.clone())))
                    .fix(format!("ldb break {} then ldb run, and try it with ldb set (or ldb print each side)", info.at)));
            }
        }
        for (k, cap) in info.caps.iter().enumerate() {
            if all.iter().all(|(_, caps)| caps.get(k).is_some_and(|e| e.is_some())) {
                let m = all[0].1.get(k).cloned().flatten().unwrap_or_default();
                return Some(
                    Failure::new("usage", format!("capture {cap:?} of {} at {} cannot be evaluated: {m}", info.label(), info.where_.clone().unwrap_or_else(|| info.at.clone())))
                        .fix(expr_fix(&m, &info.at)),
                );
            }
        }
    }
    // A `stop when` compiled at no site where it applies would never end the experiment.
    for k in 0..r.spec.nwhen {
        let compiled: Vec<&Result<Compiled, String>> =
            r.sites.values().filter(|s| s.ready).flat_map(|s| s.exprs.iter()).filter_map(|x| x.whens.get(k).and_then(|w| w.as_ref())).collect();
        if !compiled.is_empty() && compiled.iter().all(|c| c.is_err()) {
            let m = compiled[0].as_ref().err().cloned().unwrap_or_default();
            let text = span_text(&r.text, r.spec.when[k]);
            return Some(Failure::new("usage", format!("the stop condition `{text}` cannot be evaluated at any probe it applies to: {m}")).fix("stop when EXPR at pN (evaluate it at one probe), and check the names with ldb print at a breakpoint there"));
        }
    }
    None
}

/// A `Done` view of a running experiment, for texts that need it.
fn done_view(r: &Running, seconds: f64) -> Done {
    Done {
        id: r.id,
        text: r.text.clone(),
        spec: r.spec,
        engine: r.engine.clone(),
        probes: r.probes.clone(),
        details: HashMap::new(),
        paths: HashMap::new(),
        seconds,
        work_us: 0.0,
        event: None,
        ended: String::new(),
        user_passes: 0,
        notes: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Reporting

/// A number of class `cls` as text.
fn num_text(cls: u8, bits: u64) -> String {
    match cls {
        C_SIGNED => (bits as i64).to_string(),
        C_POINTER => format!("{bits:#x}"),
        C_FLOAT => {
            let f = f64::from_bits(bits);
            if f.is_finite() && f.abs() >= 1e16 {
                format!("{f:e}")
            } else {
                format!("{f}")
            }
        }
        _ => bits.to_string(),
    }
}

fn class_name(cls: u8) -> &'static str {
    match cls {
        C_SIGNED => "signed",
        C_UNSIGNED => "unsigned",
        C_POINTER => "pointer",
        C_FLOAT => "float",
        C_TEXT => "text",
        C_ERROR => "error",
        _ => "none",
    }
}

fn cell_text(c: &ldb_probe::stats::Cell) -> String {
    let t = String::from_utf8_lossy(ldb_probe::stats::text_of(c)).into_owned();
    if c.cut {
        format!("{t}...")
    } else {
        t
    }
}

fn hit_ref(seq: u64) -> String {
    format!("#{seq}")
}

/// The capture's quantile `num/den` as text (`~` when approximate: the bucket range).
fn quant_text(st: &ldb_probe::stats::Stats, num: u64, den: u64) -> Option<(String, Json)> {
    let q = ldb_probe::report::quantile(st, num, den);
    if !q.has {
        return None;
    }
    let cls = st.num_cls;
    let lo = num_text(cls, ldb_probe::num::bits_of(cls, q.lo));
    let hi = num_text(cls, ldb_probe::num::bits_of(cls, q.hi));
    if q.exact || q.lo == q.hi {
        Some((lo.clone(), Json::obj().with("value", lo).with("exact", q.exact)))
    } else {
        Some((format!("~{lo}..{hi}"), Json::obj().with("lo", lo).with("hi", hi).with("exact", false)))
    }
}

/// One capture's line and JSON.
fn capture_item(d: &Done, p: usize, k: usize) -> Item {
    let x = format!("x{}", d.id);
    let info = &d.probes[p];
    let name = info.caps.get(k).cloned().unwrap_or_default();
    let st = &d.engine.probes[p].stats[k];
    let order = ldb_probe::report::top_order(st);
    let dist = ldb_probe::report::distinct(st);
    let mut j = Json::obj()
        .with("probe", info.id.as_str())
        .with("capture", name.as_str())
        .with("class", class_name(engine::capture_class(&d.engine, p, k)))
        .with("values", st.n)
        .with("distinct", dist.n)
        .with("distinct_exact", dist.exact)
        .with("errors", st.errors);
    let tops: Vec<(String, u64, u64, u64)> = order.iter().take_while(|&&i| i < TOP && i < st.ntop).map(|&i| (cell_text(&st.top[i].cell), st.top[i].count, st.top[i].err, st.top[i].first)).collect();
    j.set(
        "top",
        tops.iter().map(|(v, c, e, f)| Json::obj().with("value", v.as_str()).with("count", *c).with("overcount", *e).with("hit", format!("{x}.{f}"))).collect::<Vec<_>>(),
    );
    let mut t = format!("  {name} =");
    if st.n == 0 {
        t.push_str(" (no values)");
        return Item::new(t, j);
    }
    let approx = if st.evictions > 0 { "~" } else { "" };
    let single = tops.len() == 1 && st.evictions == 0;
    let all_distinct = st.n >= 2 && st.evictions == 0 && tops.iter().all(|x| x.1 == 1);
    if single {
        t.push_str(&format!(" {} (all {}, first {})", tops[0].0, tops[0].1, hit_ref(tops[0].3)));
    } else if all_distinct {
        t.push_str(&format!(" all {} values distinct (the rows show them)", st.n));
    } else {
        // Once slots were replaced, a count may be too high by its overcount: show only
        // values seen at least twice for sure.
        let sure: Vec<&(String, u64, u64, u64)> = tops.iter().filter(|x| st.evictions == 0 || x.1 - x.2 >= 2).collect();
        let shown: Vec<String> = sure.iter().take(SHOW_TOP).map(|(v, c, _, f)| format!("{v} ×{approx}{c} {}", hit_ref(*f))).collect();
        if shown.is_empty() {
            t.push_str(" no value seen twice for sure");
        } else {
            t.push_str(&format!(" {}", shown.join(", ")));
        }
        let more = if dist.exact { dist.n.saturating_sub(shown.len() as u64) } else { 0 };
        if more > 0 {
            t.push_str(&format!(", +{more} more"));
        }
        t.push_str(&format!(" ({}{} distinct of {})", if dist.exact { "" } else { "~" }, dist.n, st.n));
    }
    if st.nnum > 0 && st.nlo > 0 && st.nhi > 0 && !single {
        let cls = st.num_cls;
        let lo = &st.lo[0];
        let hi = &st.hi[0];
        let min = num_text(cls, lo.bits);
        let max = num_text(cls, hi.bits);
        j.set("min", Json::obj().with("value", min.as_str()).with("hit", format!("{x}.{}", lo.seq)));
        j.set("max", Json::obj().with("value", max.as_str()).with("hit", format!("{x}.{}", hi.seq)));
        let mut parts = vec![format!("min {min} {}", hit_ref(lo.seq))];
        // A median of addresses says nothing.
        if cls != C_POINTER {
            if let Some((m, mj)) = quant_text(st, 1, 2) {
                parts.push(format!("median {m}"));
                j.set("median", mj);
            }
        }
        parts.push(format!("max {max} {}", hit_ref(hi.seq)));
        t.push_str(&format!("; {}", parts.join(", ")));
        let o = ldb_probe::report::outliers(st);
        if o.n > 0 {
            let list: Vec<String> = o.list[..o.n].iter().map(|e| format!("{} {}", num_text(cls, e.bits), hit_ref(e.seq))).collect();
            t.push_str(&format!("; outliers {}", list.join(", ")));
            j.set("outliers", o.list[..o.n].iter().map(|e| Json::obj().with("value", num_text(cls, e.bits)).with("hit", format!("{x}.{}", e.seq))).collect::<Vec<_>>());
        }
        if st.mixed > 0 {
            t.push_str(&format!("; {} of another type not counted", st.mixed));
        }
    }
    if st.errors > 0 {
        let first = info.cap_errors.get(k).cloned().flatten().unwrap_or_default();
        t.push_str(&format!("; {} failed: {first}", st.errors));
        j.set("first_error", first.as_str());
    }
    Item::new(t, j)
}

/// The probe header line.
fn probe_item(d: &Done, p: usize) -> Item {
    let info = &d.probes[p];
    let ps = &d.engine.probes[p];
    let mut t = format!("{} {}", info.label(), info.where_.clone().unwrap_or_else(|| format!("{} (not placed)", info.at)));
    if info.locations > 1 {
        t.push_str(&format!(" [{} locations]", info.locations));
    }
    t.push_str(&format!(": {}", counted(ps.hits, "hit")));
    if ps.recorded != ps.hits {
        t.push_str(&format!(", {} recorded", ps.recorded));
    }
    if info.reentries > 0 {
        t.push_str(&format!(
            " (and {} by a tail call from {}: the same call, not counted)",
            if info.reentries == 1 { "1 re-entry".to_string() } else { format!("{} re-entries", info.reentries) },
            info.reentered_from.join(", ")
        ));
    }
    let mut j = Json::obj()
        .with("probe", info.id.as_str())
        .with_opt("name", info.name.clone())
        .with("at", info.at.as_str())
        .with("where", Json::from(info.where_.clone()))
        .with("locations", info.locations)
        .with("hits", ps.hits)
        .with("recorded", ps.recorded);
    if info.reentries > 0 {
        j.set("reentries", info.reentries);
        j.set("reentered_from", info.reentered_from.iter().map(|x| Json::from(x.as_str())).collect::<Vec<_>>());
    }
    if let Some(c) = &info.cond {
        t.push_str(&format!(" (if {c}: false {}", ps.cond_false));
        if ps.cond_errors > 0 {
            t.push_str(&format!(", failed {}: {}", ps.cond_errors, info.cond_error.clone().unwrap_or_default()));
        }
        t.push(')');
        j.set("condition", c.as_str());
        j.set("condition_false", ps.cond_false);
        j.set("condition_errors", ps.cond_errors);
    }
    if ps.disabled {
        t.push_str(&format!("; limit reached at {}", hit_ref(ps.disabled_at)));
        j.set("disabled_at", format!("x{}.{}", d.id, ps.disabled_at));
    }
    if ps.when_errors > 0 {
        t.push_str(&format!("; stop condition failed {}: {}", counted(ps.when_errors, "time"), info.when_error.clone().unwrap_or_default()));
        j.set("stop_errors", ps.when_errors);
    }
    Item::new(t, j)
}

/// Threads of a probe, when more than one hit it.
fn threads_item(d: &Done, p: usize) -> Option<Item> {
    let c = &d.engine.probes[p].threads;
    if c.n <= 1 {
        return None;
    }
    let order = ldb_probe::report::counter_order(c);
    let list: Vec<(u64, u64, u64)> = order.iter().take_while(|&&i| i < c.n.min(SLOTS)).map(|&i| (c.slots[i].key, c.slots[i].count, c.slots[i].first)).collect();
    let t = format!(
        "  threads: {}{}",
        list.iter().map(|(k, n, f)| format!("t{k} ×{n} {}", hit_ref(*f))).collect::<Vec<_>>().join(", "),
        if c.evictions > 0 { " (more threads not counted separately)" } else { "" }
    );
    let j = Json::obj().with("probe", d.probes[p].id.as_str()).with(
        "threads",
        list.iter().map(|(k, n, f)| Json::obj().with("thread", format!("t{k}")).with("count", *n).with("hit", format!("x{}.{f}", d.id))).collect::<Vec<_>>(),
    );
    Some(Item::new(t, j))
}

/// Call-path groups of a probe, one line each.
fn path_items(d: &Done, p: usize) -> Vec<Item> {
    let depth = d.engine.plan.depth[p];
    let c = &d.engine.probes[p].paths;
    if depth == 0 || c.n == 0 {
        return Vec::new();
    }
    let order = ldb_probe::report::counter_order(c);
    let mut out = Vec::new();
    let head = format!(
        "  call paths ({depth} frames, {}{} distinct):",
        if c.evictions > 0 { "at least " } else { "" },
        if c.evictions > 0 { c.n as u64 } else { c.distinct }
    );
    out.push(Item::new(head, Json::obj().with("probe", d.probes[p].id.as_str()).with("paths", c.distinct).with("depth", depth as u64)));
    for &i in order.iter().take_while(|&&i| i < c.n.min(SLOTS)) {
        let sl = &c.slots[i];
        let frames = d.paths.get(&sl.key);
        let text = frames.map(|f| f.iter().map(|x| x.short()).collect::<Vec<_>>().join(" > ")).unwrap_or_else(|| "(frames not kept)".into());
        let approx = if sl.err > 0 { "~" } else { "" };
        out.push(Item::new(
            format!("    ×{approx}{} {}: {text}", sl.count, hit_ref(sl.first)),
            Json::obj()
                .with("probe", d.probes[p].id.as_str())
                .with("count", sl.count)
                .with("overcount", sl.err)
                .with("hit", format!("x{}.{}", d.id, sl.first))
                .with("frames", frames.map(|f| f.iter().map(|x| x.json()).collect::<Vec<_>>()).unwrap_or_default()),
        ));
    }
    out
}

/// The rows of a probe: the first ones, then the last ones not among them.
fn rows_of(d: &Done, p: usize) -> Vec<engine::Row> {
    let ps = &d.engine.probes[p];
    let mut rows: Vec<engine::Row> = ps.first[..ps.nfirst.min(ROWS)].to_vec();
    let n = ps.nlast.min(ROWS as u64) as usize;
    let start = if ps.nlast > ROWS as u64 { (ps.nlast % ROWS as u64) as usize } else { 0 };
    for i in 0..n {
        let r = ps.last[(start + i) % ROWS];
        if !rows.iter().any(|x| x.seq == r.seq) {
            rows.push(r);
        }
    }
    rows
}

fn row_items(d: &Done, p: usize) -> Vec<Item> {
    let info = &d.probes[p];
    let ps = &d.engine.probes[p];
    let rows = rows_of(d, p);
    if rows.is_empty() {
        return Vec::new();
    }
    let all = rows.len() as u64 == ps.recorded;
    let head = if all { format!("rows {} (all {}):", info.label(), rows.len()) } else { format!("rows {} (first {}, last {} of {}):", info.label(), ps.nfirst, rows.len() - ps.nfirst, ps.recorded) };
    if info.caps.is_empty() && d.engine.plan.depth[p] == 0 {
        // Nothing captured: the hits and their threads on one line.
        let mut threads: Vec<u32> = rows.iter().map(|r| r.thread).collect();
        threads.sort_unstable();
        threads.dedup();
        let refs: Vec<String> = rows.iter().map(|r| if threads.len() > 1 { format!("{} t{}", hit_ref(r.seq), r.thread) } else { hit_ref(r.seq) }).collect();
        let t = if threads.len() == 1 { format!(" (t{})", threads[0]) } else { String::new() };
        let ids: Vec<Json> = rows.iter().map(|r| Json::from(format!("x{}.{}", d.id, r.seq))).collect();
        return vec![Item::new(
            format!("{head} {}{t}", refs.join(" ")),
            Json::obj().with("probe", info.id.as_str()).with("rows", rows.len()).with("recorded", ps.recorded).with("hits", Json::Arr(ids)),
        )];
    }
    let mut out = vec![Item::new(head, Json::obj().with("probe", info.id.as_str()).with("rows", rows.len()).with("recorded", ps.recorded))];
    for r in rows {
        let mut t = format!("  {} t{}", hit_ref(r.seq), r.thread);
        let mut vals = Json::obj();
        for k in 0..r.ncells.min(MAX_CAPS) {
            let name = info.caps.get(k).cloned().unwrap_or_default();
            let v = cell_text(&r.cells[k]);
            t.push_str(&format!(" {name}={v}"));
            vals.set(&name, v.as_str());
        }
        if d.engine.plan.depth[p] > 0 {
            if let Some(f) = d.paths.get(&r.path) {
                let caller = f.iter().rev().nth(1).map(|x| x.short()).unwrap_or_default();
                if !caller.is_empty() {
                    t.push_str(&format!(" from {caller}"));
                }
            }
        }
        out.push(Item::new(
            t,
            Json::obj().with("row", format!("x{}.{}", d.id, r.seq)).with("probe", info.id.as_str()).with("thread", format!("t{}", r.thread)).with("nth", r.nth).with("values", vals),
        ));
    }
    out
}

/// A hit worth suggesting for `show`: an outlier, else the last recorded.
fn suggested_hit(d: &Done) -> Option<u64> {
    for p in 0..d.probes.len() {
        for k in 0..d.probes[p].caps.len() {
            let o = ldb_probe::report::outliers(&d.engine.probes[p].stats[k]);
            if o.n > 0 {
                return Some(o.list[0].seq);
            }
        }
    }
    (d.engine.seq > 0).then_some(d.engine.seq)
}

/// The results document: the tables (and, right after the run, the stop report).
fn results_doc(s: &Session, d: &Done, stop: Option<Doc>) -> Doc {
    let x = format!("x{}", d.id);
    let e = &d.engine;
    let ended = if d.ended.is_empty() { d.reason_text() } else { d.ended.clone() };
    let mut head = format!(
        "{x} experiment: {} probe{}, {} ({} recorded) in {:.2} s; ended: {ended}",
        d.probes.len(),
        if d.probes.len() == 1 { "" } else { "s" },
        counted(e.hits, "hit"),
        e.seq,
        d.seconds
    );
    if e.seq > 0 {
        head.push_str(&format!("; #N is hit {x}.N"));
    }
    // Not the spec's text: the head is always shown, and the operator wrote it (the
    // journal and the viewer's event keep it).
    let mut hj = Json::obj()
        .with("experiment", x.as_str())
        .with("probes", d.probes.len())
        .with("hits", e.hits)
        .with("recorded", e.seq)
        .with("seconds", (d.seconds * 1000.0).round() / 1000.0)
        .with("debugger_us_per_hit", (d.work_us * 10.0).round() / 10.0)
        .with("ended", ended.as_str())
        .with("reason", reason_code(e.reason))
        .with("event", Json::from(d.event.map(|e| format!("e{e}"))));
    if e.stop_probe != NO_PROBE {
        hj.set("stop_probe", format!("p{}", e.stop_probe as usize + 1));
        hj.set("stop_hit", format!("{x}.{}", e.stop_seq));
    }
    let mut items = Vec::new();
    for p in 0..d.probes.len() {
        items.push(probe_item(d, p));
        for k in 0..d.probes[p].caps.len() {
            items.push(capture_item(d, p, k));
        }
        if let Some(i) = threads_item(d, p) {
            items.push(i);
        }
        items.extend(path_items(d, p));
    }
    for p in 0..d.probes.len() {
        items.extend(row_items(d, p));
    }
    let mut notes: Vec<String> = d.notes.iter().map(|n| format!("note: {n}")).collect();
    let mut doc = Doc::new("experiment", head, hj).key("items");
    if let Some(st) = stop {
        doc.head_text.push('\n');
        doc.head_text.push_str(&st.head_text);
        doc.head.set("stop", st.head.clone());
        for it in st.items.into_iter().take(STOP_FRAMES) {
            items.push(it);
        }
        // The stop report's notes, except its `next:` line (ours follows).
        for n in st.notes {
            if !n.starts_with("next:") {
                notes.push(n);
            }
        }
    } else if let Some(ev) = d.event {
        let cur = s.current.as_ref().map(|c| c.id);
        if cur != Some(ev) {
            notes.push(format!("note: the experiment ended at e{ev}; the program has moved on since (now {})", cur.map(|c| format!("e{c}")).unwrap_or_else(|| "no stop".into())));
        }
    }
    doc.items = items;
    let show = suggested_hit(d).map(|h| format!("ldb experiment show {x}.{h} (one hit: every value in full, its frames) | ")).unwrap_or_default();
    notes.push(format!("next: {show}ldb frame f0 | ldb continue | ldb experiment '...' (another run: refine probes, captures, stop)"));
    doc.notes = notes;
    doc
}

fn reason_code(r: u8) -> &'static str {
    match r {
        R_AFTER => "after",
        R_AFTER_OF => "after_of",
        R_WHEN => "when",
        R_BUDGET => "budget",
        R_LIMITS => "limits",
        R_EXITED => "exited",
        R_SIGNAL => "signal",
        R_DEADLINE => "deadline",
        R_INTERRUPTED => "interrupted",
        R_ERROR => "error",
        _ => "none",
    }
}

/// A few lines for the journal: per probe its hits, per capture its frequent values.
fn summary_lines(d: &Done) -> Vec<String> {
    let mut out = Vec::new();
    let ended = if d.ended.is_empty() { d.reason_text() } else { d.ended.clone() };
    out.push(format!("{} ({} recorded) in {:.2} s; ended: {ended}", counted(d.engine.hits, "hit"), d.engine.seq, d.seconds));
    for p in 0..d.probes.len() {
        out.push(crate::journal::clip(&probe_item(d, p).text, 200));
        for k in 0..d.probes[p].caps.len() {
            out.push(crate::journal::clip(capture_item(d, p, k).text.trim_start(), 300));
        }
    }
    out
}

/// The `experiment` event of the live viewer: counts, and each probe's call paths with
/// their frames (outermost first) so the explored-paths tree can count hits.
fn event_json(s: &Session, d: &Done) -> Json {
    let probes: Vec<Json> = (0..d.probes.len())
        .map(|p| {
            let info = &d.probes[p];
            let ps = &d.engine.probes[p];
            let c = &ps.paths;
            let order = ldb_probe::report::counter_order(c);
            let mut paths: Vec<Json> = order
                .iter()
                .take_while(|&&i| i < c.n.min(SLOTS))
                .filter_map(|&i| {
                    let sl = &c.slots[i];
                    let f = d.paths.get(&sl.key)?;
                    Some(Json::obj().with("count", sl.count).with("hit", format!("x{}.{}", d.id, sl.first)).with("frames", f.iter().map(|x| x.json()).collect::<Vec<_>>()))
                })
                .collect();
            if paths.is_empty() && ps.recorded > 0 {
                // Without a backtrace digest: the probe's own frame.
                let r = &ps.first[0];
                let sym = s.modules.symbolize(r.pc);
                let line = sym.line.as_ref();
                let f = PathFrame {
                    func: sym.chain.first().map(|c| c.name.clone()).or_else(|| sym.func.clone()).unwrap_or_else(|| "??".into()),
                    file: line.map(|l| l.file.clone()),
                    line: line.map(|l| l.line),
                    inlined: sym.chain.first().is_some_and(|c| c.inlined),
                    module: sym.module.clone(),
                };
                paths.push(Json::obj().with("count", ps.recorded).with("hit", format!("x{}.{}", d.id, r.seq)).with("frames", vec![f.json()]).with("partial", true));
            }
            Json::obj()
                .with("id", info.id.as_str())
                .with_opt("name", info.name.clone())
                .with("at", info.at.as_str())
                .with("where", Json::from(info.where_.clone()))
                .with("hits", ps.hits)
                .with("recorded", ps.recorded)
                .with("depth", d.engine.plan.depth[p] as u64)
                .with("paths", paths)
        })
        .collect();
    let ended = if d.ended.is_empty() { d.reason_text() } else { d.ended.clone() };
    Json::obj()
        .with("id", format!("x{}", d.id))
        .with("text", d.text.as_str())
        .with("event", Json::from(d.event.map(|e| format!("e{e}"))))
        .with("hits", d.engine.hits)
        .with("recorded", d.engine.seq)
        .with("seconds", (d.seconds * 1000.0).round() / 1000.0)
        .with("reason", reason_code(d.engine.reason))
        .with("ended", ended)
        .with("probes", probes)
}

// ---------------------------------------------------------------------------
// `ldb experiment show`

/// `ldb experiment show [xN | xN.H]`.
pub fn cmd_show(s: &mut Session, a: &Args) -> CmdResult {
    let what = a.pos.get(1).map(|x| x.trim().to_string());
    if a.pos.len() > 2 {
        return Err(Failure::new("usage", "experiment show takes one id: xN (the tables) or xN.H (one hit)").fix("ldb experiment show x1.12"));
    }
    let last = s.experiments.list.last().map(|d| d.id);
    let (xid, hit) = match &what {
        None => (last.ok_or_else(|| Failure::new("not-found", "no experiment has run in this session").fix("ldb experiment 'probe <function>; capture <expr>'"))?, None),
        Some(w) => {
            let w = w.trim_start_matches('x');
            let (x, h) = match w.split_once('.') {
                Some((x, h)) => (x, Some(h.trim_start_matches('#'))),
                None => (w, None),
            };
            let bad = || Failure::new("usage", format!("bad experiment id {:?}: use x1 or x1.12", what.clone().unwrap_or_default())).fix("ldb experiment show x1");
            let x: u32 = x.parse().map_err(|_| bad())?;
            let h: Option<u64> = match h {
                Some(h) => Some(h.parse().map_err(|_| bad())?),
                None => None,
            };
            (x, h)
        }
    };
    let Some(d) = s.experiments.list.iter().find(|d| d.id == xid) else {
        let kept: Vec<String> = s.experiments.list.iter().map(|d| format!("x{}", d.id)).collect();
        return Err(Failure::new("not-found", format!("no experiment x{xid} (kept: {})", if kept.is_empty() { "none".into() } else { kept.join(" ") })).fix("ldb journal (every experiment's summary is there)"));
    };
    match hit {
        None => Ok(results_doc(s, d, None)),
        Some(h) => hit_doc(d, h),
    }
}

/// Why a hit is kept: which tables name it.
fn kept_because(d: &Done, seq: u64) -> Vec<String> {
    let mut why = Vec::new();
    let (mut small, mut large, mut first) = (Vec::new(), Vec::new(), Vec::new());
    for p in 0..d.probes.len() {
        let ps = &d.engine.probes[p];
        if rows_of(d, p).iter().any(|r| r.seq == seq) {
            why.push(format!("a row of {}", d.probes[p].label()));
        }
        for k in 0..d.probes[p].caps.len() {
            let st = &ps.stats[k];
            let cap = d.probes[p].caps[k].clone();
            if st.lo[..st.nlo.min(EXT)].iter().any(|x| x.seq == seq) {
                small.push(cap.clone());
            }
            if st.hi[..st.nhi.min(EXT)].iter().any(|x| x.seq == seq) {
                large.push(cap.clone());
            }
            if st.top[..st.ntop.min(TOP)].iter().any(|x| x.first == seq) {
                first.push(cap);
            }
        }
        if ps.paths.slots[..ps.paths.n.min(SLOTS)].iter().any(|x| x.first == seq) {
            why.push("the first hit of a call path".into());
        }
    }
    if !small.is_empty() {
        why.push(format!("among the {EXT} smallest of {}", small.join(", ")));
    }
    if !large.is_empty() {
        why.push(format!("among the {EXT} largest of {}", large.join(", ")));
    }
    if !first.is_empty() {
        why.push(format!("the first hit of its value of {}", first.join(", ")));
    }
    why
}

fn hit_doc(d: &Done, h: u64) -> CmdResult {
    let x = format!("x{}", d.id);
    let Some(det) = d.details.get(&h) else {
        let kept: Vec<u64> = {
            let mut v: Vec<u64> = d.details.keys().copied().collect();
            v.sort();
            v
        };
        let shown: Vec<String> = kept.iter().take(40).map(|k| format!("#{k}")).collect();
        let msg = if h == 0 || h > d.engine.seq {
            format!("{x} recorded hits #1 to #{}; there is no #{h}", d.engine.seq)
        } else {
            format!(
                "hit {x}.{h} was not kept: an experiment keeps the details of the first and last {ROWS} hits of each probe, of the hits with extreme values, and of the first hit of each frequent value, call path and thread (kept: {}{})",
                shown.join(" "),
                if kept.len() > 40 { " ..." } else { "" }
            )
        };
        return Err(Failure::new("not-found", msg).fix(format!("ldb experiment show {x} (its tables name the kept hits as #N)")));
    };
    let info = &d.probes[det.probe];
    let mut doc = Doc::new(
        "experiment",
        format!("{x}.{h}: {} {}, hit {} of the probe (conditions false included), thread t{}, pc {:#x}", info.label(), info.where_.clone().unwrap_or_else(|| info.at.clone()), det.nth, det.thread, det.pc),
        Json::obj()
            .with("hit", format!("{x}.{h}"))
            .with("probe", info.id.as_str())
            .with("where", Json::from(info.where_.clone()))
            .with("nth", det.nth)
            .with("thread", format!("t{}", det.thread))
            .with("pc", hex(det.pc)),
    )
    .key("items");
    for (k, (v, cut)) in det.values.iter().enumerate() {
        let name = info.caps.get(k).cloned().unwrap_or_default();
        doc.push(format!("{name} = {v}{}", if *cut { " (cut)" } else { "" }), Json::obj().with("capture", name.as_str()).with("value", v.as_str()).with("cut", *cut));
    }
    if let Some(frames) = d.paths.get(&det.path) {
        doc.push(format!("call path ({} frames, innermost first):", frames.len()), Json::obj().with("frames", frames.len()));
        for (i, f) in frames.iter().rev().enumerate() {
            let loc = match (&f.file, f.line) {
                (Some(file), Some(l)) => format!("{file}:{l}"),
                _ => f.module.clone().unwrap_or_else(|| "??".into()),
            };
            doc.push(format!("  {i} {}{} ({loc})", f.func, if f.inlined { " [inlined]" } else { "" }), f.json());
        }
    }
    let why = kept_because(d, h);
    if !why.is_empty() {
        doc.note(format!("kept as: {}", why.join("; ")));
    }
    doc.note(format!("note: values as captured at that hit; the program has run on since (x{} ended at {})", d.id, d.event.map(|e| format!("e{e}")).unwrap_or_else(|| "?".into())));
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::elide_template_args as e;

    #[test]
    fn template_arguments_are_elided() {
        assert_eq!(e("std::function<void(const ExecReport&)>::operator()"), "std::function<…>::operator()");
        assert_eq!(
            e("std::_Function_handler<void(Order*), Engine::Engine(const RefData&)::<lambda(Order*)> >::_M_invoke"),
            "std::_Function_handler<…>::_M_invoke"
        );
        assert_eq!(e("std::vector<unsigned int, std::allocator<unsigned int> >::push_back"), "std::vector<…>::push_back");
        assert_eq!(e("std::operator<< <char>"), "std::operator<< <…>");
        assert_eq!(e("std::unique_ptr<T>::operator->"), "std::unique_ptr<…>::operator->");
        assert_eq!(e("std::less<int>::operator<"), "std::less<…>::operator<");
        assert_eq!(e("std::broken<"), "std::broken<");
    }
}
