//! Compiling: parse, ask about ambiguous names, type-check every node
//! (`check`), name the result's type. A request/reply state machine like
//! ldb-fmt's: the caller passes the context (`ldb_fmt::Ctx`) of the unit
//! last asked for, starting with the unit of the frame the expression is
//! about.
//!
//! Protocol:
//!
//! * `Request::Ident`, `Request::Type` and `Request::Complete` are
//!   answered with `Reply::Var`/`Reply::Function`, `Reply::Type` or
//!   `Reply::NotFound` (`Reply::Unavailable` counts as not found).
//! * `Request::Unit`/`UnitOf`/`Signature` are answered by passing that
//!   unit's context with `Reply::Unit` (checked: `Kind::WrongUnit`) or
//!   `Reply::Unavailable` (`Kind::TypeUnavailable`).
//! * Any other reply, or one with nothing asked, is
//!   `Kind::UnexpectedReply`. After an error the compiler is not
//!   resumable.
//!
//! Every step reads DIEs of one unit and does a bounded amount of work; the
//! number of steps is bounded by the nodes, `MAX_HOPS` per type and
//! `MAX_SEARCH` structures per member search.

use crate::check;
use crate::consts::*;
use crate::dw::{self, Queue, SizeSt, EMPTY_QUEUE};
use crate::expr::*;
use crate::parse;
use crate::{err0, err_at, Error, Kind, Reply, Request, TypeRef};
use ldb_fmt::consts::SRC_SUP;
use ldb_fmt::ty::{Ref, NO_REF};
use ldb_fmt::Ctx;

// Stages.
pub(crate) const ST_PROBE: u8 = 0;
pub(crate) const ST_CHECK: u8 = 1;
pub(crate) const ST_NAME: u8 = 2;
pub(crate) const ST_DONE: u8 = 3;

// Outstanding requests.
pub(crate) const PEND_NONE: u8 = 0;
pub(crate) const PEND_IDENT: u8 = 1;
pub(crate) const PEND_TYPE: u8 = 2;
pub(crate) const PEND_UNIT: u8 = 3;

// Replies received (`Got::kind`).
pub(crate) const G_NONE: u8 = 0;
pub(crate) const G_VAR: u8 = 1;
pub(crate) const G_FUNC: u8 = 2;
pub(crate) const G_TYPE: u8 = 3;
pub(crate) const G_NOTFOUND: u8 = 4;
pub(crate) const G_UNIT: u8 = 5;

/// The reply of this step, checked against the request.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Got {
    pub kind: u8,
    pub ty: TypeRef,
    pub global: bool,
}

pub(crate) const NO_GOT: Got = Got {
    kind: G_NONE,
    ty: NO_TYPEREF,
    global: false,
};

/// Progress of the walks of the node being checked.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Work {
    /// Classification of `cty` into `cls`.
    pub cty: Ty,
    pub cls: Cls,
    pub cstage: u8,
    pub cur: Ref,
    pub hops: u32,
    pub completed: bool,
    pub size: SizeSt,
    /// Member search.
    pub q: Queue,
    pub mcur: Ref,
    pub mhops: u32,
    pub moff: u64,
    pub mvirt: bool,
    pub mactive: bool,
    pub searched: u32,
    /// An identifier found as a global, kept while a member of `*this` is
    /// tried first.
    pub saved: bool,
    pub saved_ty: TypeRef,
    /// The `this` identifier and its type.
    pub this_id: usize,
    pub this_ty: TypeRef,
    /// A type name resolved (casts, `sizeof`).
    pub tn_ty: Ty,
    /// Pointer levels met while naming the result's type.
    pub nstars: u8,
}

pub(crate) const NO_WORK: Work = Work {
    cty: NO_TY,
    cls: NO_CLS,
    cstage: 0,
    cur: NO_REF,
    hops: 0,
    completed: false,
    size: SizeSt {
        cur: NO_REF,
        dim: 0,
        acc: 1,
        hops: 0,
    },
    q: EMPTY_QUEUE,
    mcur: NO_REF,
    mhops: 0,
    moff: 0,
    mvirt: false,
    mactive: false,
    searched: 0,
    saved: false,
    saved_ty: NO_TYPEREF,
    this_id: 0,
    this_ty: NO_TYPEREF,
    tn_ty: NO_TY,
    nstars: 0,
};

/// A compilation in progress; `expr` is the result once `Outcome::Done`.
#[derive(Debug, Clone, Copy)]
pub struct Compiler {
    pub expr: Expr,
    pub(crate) stage: u8,
    pub(crate) cand: usize,
    pub(crate) i: usize,
    pub(crate) phase: u8,
    pub(crate) tstack: [usize; MAX_STACK],
    pub(crate) tsp: usize,
    pub(crate) w: Work,
    pub(crate) pend: u8,
    pub(crate) pend_ref: Ref,
    pub(crate) got: Got,
    pub(crate) steps: u64,
}

/// The result of one `step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Call `step` again with `Reply::None`.
    Continue,
    /// Answer the request in the next `step`.
    Need(Request),
    /// `Compiler::expr` is ready for evaluation.
    Done,
}

impl Compiler {
    /// Starts compiling `text` (language `LANG_C` or `LANG_CXX`): syntax
    /// errors come here.
    pub fn new(text: &[u8], lang: u8) -> Result<Compiler, Error> {
        if text.len() > MAX_TEXT {
            return Err(err_at(Kind::TooLong, MAX_TEXT, text.len()));
        }
        let mut e = EMPTY_EXPR;
        copy_text(&mut e, text);
        e.lang = if lang == LANG_CXX { LANG_CXX } else { LANG_C };
        e.hints = 0;
        parse::parse(&mut e)?;
        let stage = if e.ncands > 0 { ST_PROBE } else { ST_CHECK };
        Ok(Compiler {
            expr: e,
            stage,
            cand: 0,
            i: 0,
            phase: 0,
            tstack: [0; MAX_STACK],
            tsp: 0,
            w: NO_WORK,
            pend: PEND_NONE,
            pend_ref: NO_REF,
            got: NO_GOT,
            steps: 0,
        })
    }
}

fn copy_text(e: &mut Expr, text: &[u8]) {
    let mut i: usize = 0;
    while i < text.len() && i < MAX_TEXT {
        e.src[i] = text[i];
        i += 1;
    }
    e.len = i;
    e.used = i;
}

/// Does one step of the compilation. See the module documentation.
pub fn step(ctx: Ctx<'_>, c: &mut Compiler, reply: Reply) -> Result<Outcome, Error> {
    if ctx.src > SRC_SUP {
        return Err(err0(Kind::BadContext));
    }
    take_reply(ctx, c, reply)?;
    if c.steps >= MAX_STEPS {
        return Err(err0(Kind::StepLimit));
    }
    c.steps += 1;
    match c.stage {
        ST_PROBE => probe(c),
        ST_CHECK => check::node_step(ctx, c),
        ST_NAME => name_result(ctx, c),
        _ => Err(err0(Kind::Finished)),
    }
}

/// Repeats `step` until a request, the end, or `fuel` steps (then
/// `Outcome::Continue`).
pub fn run(ctx: Ctx<'_>, c: &mut Compiler, reply: Reply, fuel: u64) -> Result<Outcome, Error> {
    let mut r = reply;
    let mut n: u64 = 0;
    while n < fuel {
        match step(ctx, c, r)? {
            Outcome::Continue => r = Reply::None,
            other => return Ok(other),
        }
        n += 1;
    }
    Ok(Outcome::Continue)
}

/// Consumes the reply to the outstanding request into `c.got`.
fn take_reply(ctx: Ctx<'_>, c: &mut Compiler, reply: Reply) -> Result<(), Error> {
    c.got = NO_GOT;
    let pend = c.pend;
    c.pend = PEND_NONE;
    match pend {
        PEND_NONE => match reply {
            Reply::None => Ok(()),
            _ => Err(err0(Kind::UnexpectedReply)),
        },
        PEND_IDENT => ident_reply(c, reply),
        PEND_TYPE => type_reply(c, reply),
        _ => unit_reply(ctx, c, reply),
    }
}

fn ident_reply(c: &mut Compiler, reply: Reply) -> Result<(), Error> {
    match reply {
        Reply::Var { ty, global, loc: _ } => {
            c.got = Got {
                kind: G_VAR,
                ty,
                global,
            };
            Ok(())
        }
        Reply::Function { addr: _ } => {
            c.got.kind = G_FUNC;
            Ok(())
        }
        Reply::NotFound | Reply::Unavailable => {
            c.got.kind = G_NOTFOUND;
            Ok(())
        }
        _ => Err(err0(Kind::UnexpectedReply)),
    }
}

fn type_reply(c: &mut Compiler, reply: Reply) -> Result<(), Error> {
    match reply {
        Reply::Type(t) => {
            c.got.kind = G_TYPE;
            c.got.ty = t;
            Ok(())
        }
        Reply::NotFound | Reply::Unavailable => {
            c.got.kind = G_NOTFOUND;
            Ok(())
        }
        _ => Err(err0(Kind::UnexpectedReply)),
    }
}

fn unit_reply(ctx: Ctx<'_>, c: &mut Compiler, reply: Reply) -> Result<(), Error> {
    match reply {
        Reply::Unit => {
            if !dw::is_here(ctx, c.pend_ref) {
                return Err(err0(Kind::WrongUnit));
            }
            c.got.kind = G_UNIT;
            Ok(())
        }
        Reply::Unavailable => Err(check::node_err(c, Kind::TypeUnavailable)),
        _ => Err(err0(Kind::UnexpectedReply)),
    }
}

/// Asks for a unit: the walk resumes when `r` is in the context.
pub(crate) fn need_unit(c: &mut Compiler, q: Request, r: Ref) -> Outcome {
    c.pend = PEND_UNIT;
    c.pend_ref = r;
    Outcome::Need(q)
}

// ---------------------------------------------------------------------------
// Candidates

/// Asks whether each candidate name is a type, then parses again.
fn probe(c: &mut Compiler) -> Result<Outcome, Error> {
    if c.cand > 0 && c.cand <= MAX_CANDS && is_type_answer(c) {
        c.expr.hints |= 1u32 << (c.cand - 1);
    }
    if c.cand < c.expr.ncands && c.cand < MAX_CANDS {
        c.cand += 1;
        c.pend = PEND_TYPE;
        return Ok(Outcome::Need(Request::Type {
            id: CAND_BASE + (c.cand - 1) as u8,
        }));
    }
    parse::parse(&mut c.expr)?;
    c.stage = ST_CHECK;
    c.i = 0;
    c.phase = 0;
    c.tsp = 0;
    Ok(Outcome::Continue)
}

/// True if the answer about the last candidate says it is a type (a
/// fixed-width typedef name counts even if the program lacks it).
fn is_type_answer(c: &Compiler) -> bool {
    if c.got.kind == G_TYPE {
        return true;
    }
    let name = c.expr.type_name(CAND_BASE as usize + c.cand - 1).1;
    c.got.kind == G_NOTFOUND && crate::types::std_typedef(name) != P_DIE
}

// ---------------------------------------------------------------------------
// The result's type name

/// For a result that is a pointer the DWARF does not spell, the name of
/// the type it points to; for `x@n` of a primitive, a base type DIE.
fn name_result(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let r = c.expr.result();
    if r.op == N_AT && r.ty.prim != P_DIE && r.ty.ptr == 0 {
        return at_base(ctx, c);
    }
    if r.ty.ptr == 0 || r.ty.prim != P_DIE {
        return finish_compile(c);
    }
    if c.w.cur == NO_REF {
        c.w.cur = r.ty.die;
        c.w.nstars = r.ty.ptr;
    }
    match dw::name_step(ctx, c.w.cur, c.w.nstars, c.expr.lang)? {
        dw::NameOut::Ask(q, at, stars) => {
            c.w.cur = at;
            c.w.nstars = stars;
            Ok(need_unit(c, q, at))
        }
        dw::NameOut::Done(text, n, stars) => {
            c.expr.name = text;
            c.expr.name_len = n;
            c.expr.name_ptrs = stars;
            finish_compile(c)
        }
    }
}

/// `x@n` of a primitive type: the matching base type DIE of the unit, so
/// ldb-fmt can show the array.
fn at_base(ctx: Ctx<'_>, c: &mut Compiler) -> Result<Outcome, Error> {
    let r = c.expr.result();
    match dw::find_base(ctx, r.ty.prim)? {
        Some(b) => {
            let last = c.expr.n - 1;
            c.expr.nodes[last].ty = die_ty(b);
            finish_compile(c)
        }
        None => Err(Error {
            kind: Kind::Unsupported,
            start: r.start,
            end: r.end,
            aux: 0,
            aux2: 0,
            what: 0,
        }),
    }
}

fn finish_compile(c: &mut Compiler) -> Result<Outcome, Error> {
    c.stage = ST_DONE;
    c.expr.ready = true;
    Ok(Outcome::Done)
}

/// Starts the result-naming stage (called by the checker at the end).
pub(crate) fn start_naming(c: &mut Compiler) -> Outcome {
    c.stage = ST_NAME;
    c.w = NO_WORK;
    Outcome::Continue
}
