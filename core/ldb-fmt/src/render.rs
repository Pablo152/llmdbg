//! The renderer: a resumable state machine with a fixed-size state.
//!
//! The state holds an explicit stack of frames (`MAX_FRAMES`), one per
//! aggregate being rendered plus a few helper frames on top; nothing
//! recurses. Each `step` looks at the top frame and does one small piece of
//! work: resolve one typedef, read one member DIE and push a frame for its
//! value, print one scalar, one character, one part of a type name. A frame
//! that needs a DIE of another unit or target memory returns a request and
//! is resumed with the reply.
//!
//! Frame kinds:
//!
//! * `K_VAL`: a value of a type still to be resolved; becomes a scalar, a
//!   pointer, or turns itself into an aggregate frame.
//! * `K_STRUCT`, `K_ARRAY`, `K_STR`: an aggregate being walked (members,
//!   elements of one array dimension, characters).
//! * `K_PROBE`: resolves a type for the frame below (pointee, element type,
//!   enum base) into `State::res`.
//! * `K_NAME`: prints a type name (see `name`).
//!
//! Output goes through `out::put` only, so the budget holds whatever a
//! frame does. A step whose text does not fit fails with `Error::Full`; the
//! step is then undone (its text is past `pos`, overwritten later) and the
//! truncation marker is written instead. DWARF errors, missing units and
//! unreadable memory are rendered in place and the frame is closed.

use crate::consts::*;
use crate::float::FF_NONE;
use crate::out::*;
use crate::scalar::{le, push_base, raw_from, same_raw, Base, Raw, NO_RAW};
use crate::ty::*;
use crate::{Config, Ctx, Error, Loc, Outcome, Reply, Request, Root, Summary, TypeRef};
use ldb_bytes::read;
use ldb_dwarf::consts::*;

// Frame kinds.
pub(crate) const K_NONE: u8 = 0;
pub(crate) const K_VAL: u8 = 1;
pub(crate) const K_STRUCT: u8 = 2;
pub(crate) const K_ARRAY: u8 = 3;
pub(crate) const K_STR: u8 = 4;
pub(crate) const K_PROBE: u8 = 5;
pub(crate) const K_NAME: u8 = 6;
/// A C++ standard-library type shown through its ldb-cxx view (`cxx`).
pub(crate) const K_CXX: u8 = 7;

// Frame flags.
/// The root value (`Config::pointer_types == PT_TOP`).
pub(crate) const F_TOP: u32 = 0x1;
/// `K_VAL`: a base class, printed `<Name> = value`.
pub(crate) const F_BASE: u32 = 0x2;
/// An aggregate whose `ty` and `at` name it in a handle (a DIE in memory).
pub(crate) const F_ANCHOR: u32 = 0x4;
/// `K_STR`: a C string (ends at the first NUL).
pub(crate) const F_CSTR: u32 = 0x8;
/// `K_PROBE`: compute the size through arrays without `DW_AT_byte_size`.
pub(crate) const F_SIZE: u32 = 0x10;
/// Aggregate laid out one element per line.
pub(crate) const F_VERT: u32 = 0x20;
/// `K_PROBE`: `State::res` holds the first concrete type already.
pub(crate) const F_FIRST: u32 = 0x40;
/// `K_VAL` enum: `State::res` holds the underlying type.
pub(crate) const F_ENUM_BASE: u32 = 0x80;
/// Aggregate: something was written inside, the next element needs a
/// separator.
pub(crate) const F_SEP: u32 = 0x100;
/// `K_VAL` pointer: the type was printed, `) ` follows.
pub(crate) const F_TYPED: u32 = 0x200;
/// `K_STR`: stopped at a NUL.
pub(crate) const F_NUL: u32 = 0x400;
/// `K_ARRAY`: the explicit `DW_AT_byte_stride` is in `stride`.
pub(crate) const F_STRIDE: u32 = 0x800;
/// `K_ARRAY`: `State::rep` holds the element starting a run.
pub(crate) const F_REP: u32 = 0x1000;
/// `K_VAL`: the member's location is not supported; after the base class
/// label (if any), `<unsupported:location>`.
pub(crate) const F_NOLOC: u32 = 0x2000;
/// `K_VAL`: show a structure's members even if ldb-cxx recognises it (a
/// container whose fields are inconsistent).
pub(crate) const F_RAW: u32 = 0x4000;
/// `K_CXX`: the container's elements are a level of a resume path.
pub(crate) const F_SEQ: u32 = 0x8000;
/// `K_CXX`: ` = {` was written.
pub(crate) const F_OPEN: u32 = 0x10000;

// `K_VAL` phases.
pub(crate) const V_RESOLVE: u8 = 0;
const V_SCALAR: u8 = 1;
const V_ENUM: u8 = 2;
const V_PTR: u8 = 3;
const V_PTR_ADDR: u8 = 4;
const V_PTR_STR: u8 = 5;
const V_ARRAY_ELEM: u8 = 6;
const V_FUNC_ADDR: u8 = 7;
const V_MEMBPTR: u8 = 8;
const V_ART: u8 = 9;
const V_ART_ELEM: u8 = 10;
const V_UNSPEC: u8 = 11;

// Aggregate phases.
pub(crate) const A_OPEN: u8 = 0;
const A_NEXT: u8 = 1;
const A_CLOSE: u8 = 2;
const A_RUN: u8 = 3;
const A_REPEAT: u8 = 4;

// `K_STR` phases.
pub(crate) const T_OPEN: u8 = 0;
const T_BODY: u8 = 1;
const T_CLOSE: u8 = 2;

// Outstanding request.
const PEND_NONE: u8 = 0;
const PEND_MEM: u8 = 1;
const PEND_UNIT: u8 = 2;

// The reply received in this step.
pub(crate) const GOT_NONE: u8 = 0;
pub(crate) const GOT_UNIT: u8 = 1;
pub(crate) const GOT_NO_UNIT: u8 = 2;

/// Elements a repeat scan compares at most.
const MAX_RUN: u64 = 65536;

/// One frame of the stack. Plain data; fields are used per kind.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub kind: u8,
    pub phase: u8,
    /// Nesting level (aggregates and followed references below).
    pub level: u8,
    /// Index of this aggregate's position in a path.
    pub pidx: u8,
    /// `K_ARRAY`: dimension; `K_NAME`: namer level.
    pub dim: u8,
    pub enc: u8,
    pub ck: u8,
    pub fmt: u8,
    pub flags: u32,
    pub hops: u32,
    pub tag: u64,
    /// The type (`K_VAL`, `K_PROBE`), the aggregate's DIE.
    pub ty: Ref,
    /// Element, pointee or member type.
    pub elem: Ref,
    pub at: Loc,
    pub bit_off: u64,
    pub bit_size: u64,
    /// Byte size of a scalar or of an array element; character size.
    pub size: u64,
    /// Child cursor (section offset; 0 at the end).
    pub cur: usize,
    /// Position of the next element.
    pub index: u64,
    pub count: u64,
    pub stride: u64,
    /// Elements shown (towards `max_elements`).
    pub shown: u64,
    pub aux: u64,
    /// `K_ARRAY`: elements below this index equal the one before the run
    /// (no new scan); `K_STR`: index where the string stops.
    pub run_end: u64,
}

pub(crate) const NO_LOC: Loc = Loc {
    direct: false,
    addr: 0,
};

pub(crate) const NO_FRAME: Frame = Frame {
    kind: K_NONE,
    phase: 0,
    level: 0,
    pidx: 0,
    dim: 0,
    enc: 0,
    ck: 0,
    fmt: 0,
    flags: 0,
    hops: 0,
    tag: 0,
    ty: NO_REF,
    elem: NO_REF,
    at: NO_LOC,
    bit_off: 0,
    bit_size: 0,
    size: 0,
    cur: 0,
    index: 0,
    count: 0,
    stride: 0,
    shown: 0,
    aux: 0,
    run_end: 0,
};

/// What a `K_PROBE` found.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Probed {
    pub found: bool,
    pub tag: u64,
    pub enc: u8,
    pub ck: u8,
    pub size: u64,
    pub has_size: bool,
}

pub(crate) const NO_PROBED: Probed = Probed {
    found: false,
    tag: 0,
    enc: 0,
    ck: CK_NONE,
    size: 0,
    has_size: false,
};

/// One modifier of a type name (see `name`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mod {
    pub kind: u8,
    pub cv: u8,
    pub has_count: bool,
    pub count: u64,
    pub die: Ref,
}

pub(crate) const NO_MOD: Mod = Mod {
    kind: 0,
    cv: 0,
    has_count: false,
    count: 0,
    die: NO_REF,
};

/// The state of one type-name printer (see `name`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Namer {
    pub ty: Ref,
    pub mods: [Mod; MAX_MODS],
    pub n: usize,
    pub cv: u8,
    pub phase: u8,
    pub i: usize,
    pub hops: u32,
    pub pcur: usize,
    pub pcount: u32,
    pub proto: bool,
}

pub(crate) const NO_NAMER: Namer = Namer {
    ty: NO_REF,
    mods: [NO_MOD; MAX_MODS],
    n: 0,
    cv: 0,
    phase: 0,
    i: 0,
    hops: 0,
    pcur: 0,
    pcount: 0,
    proto: false,
};

/// Rendering state. Fixed size, `Copy`; fields are private.
#[derive(Debug, Clone, Copy)]
pub struct State {
    pub(crate) cfg: Config,
    pub(crate) o: Out,
    pub(crate) root: Ref,
    pub(crate) root_loc: Loc,
    pub(crate) root_count: u64,
    pub(crate) root_cstr: bool,
    pub(crate) resume: [u64; MAX_PATH],
    pub(crate) resume_len: usize,
    pub(crate) frames: [Frame; MAX_FRAMES],
    pub(crate) n: usize,
    pub(crate) res: Probed,
    pub(crate) names: [Namer; 2],
    pub(crate) rep: Raw,
    pub(crate) win: [u8; WINDOW],
    pub(crate) win_addr: u64,
    pub(crate) win_len: usize,
    pub(crate) win_valid: bool,
    pub(crate) pend: u8,
    pub(crate) pend_addr: u64,
    pub(crate) got: u8,
    pub(crate) steps: u64,
    pub(crate) elided: u32,
    pub(crate) problems: u32,
    /// The views of the `K_CXX` frames, by nesting level.
    pub(crate) cx: [crate::cxx::Slot; MAX_PATH],
}

const INIT: State = State {
    cfg: Config::DEFAULT,
    o: Out {
        pos: 0,
        limit: 0,
        reserve: 0,
    },
    root: NO_REF,
    root_loc: NO_LOC,
    root_count: 0,
    root_cstr: false,
    resume: [0; MAX_PATH],
    resume_len: 0,
    frames: [NO_FRAME; MAX_FRAMES],
    n: 0,
    res: NO_PROBED,
    names: [NO_NAMER; 2],
    rep: NO_RAW,
    win: [0; WINDOW],
    win_addr: 0,
    win_len: 0,
    win_valid: false,
    pend: PEND_NONE,
    pend_addr: 0,
    got: GOT_NONE,
    steps: 0,
    elided: 0,
    problems: 0,
    cx: [crate::cxx::NO_SLOT; MAX_PATH],
};

impl State {
    /// Bytes written so far.
    pub fn written(self) -> usize {
        self.o.pos
    }

    /// Number of `step` calls so far.
    pub fn steps(self) -> u64 {
        self.steps
    }

    /// Frames on the stack.
    pub fn depth(self) -> usize {
        self.n
    }
}

// ---------------------------------------------------------------------------
// Starting

/// The limits actually used: depth at most `MAX_PATH`, at least one element
/// and character, indent at most 8.
fn clamp_config(c: Config) -> Config {
    let mut r = c;
    if r.max_depth as usize > MAX_PATH {
        r.max_depth = MAX_PATH as u8;
    }
    if r.max_elements == 0 {
        r.max_elements = 1;
    }
    if r.max_string == 0 {
        r.max_string = 1;
    }
    if r.indent > 8 {
        r.indent = 8;
    }
    r
}

/// The reference a root's type makes from `ctx`.
fn root_ref(ctx: Ctx<'_>, t: TypeRef) -> Result<Ref, Error> {
    match t {
        TypeRef::Unit(rel) => match ctx.unit.header.unit_ref_offset(rel) {
            Ok(off) => Ok(here(ctx, off)),
            Err(_) => Err(Error::BadRoot),
        },
        TypeRef::Info(off) => Ok(far_ref(ctx, SRC_INFO, off)),
        TypeRef::Types(off) => Ok(far_ref(ctx, SRC_TYPES, off)),
        TypeRef::Sup(off) => Ok(far_ref(ctx, SRC_SUP, off)),
        TypeRef::Sig(sig) => Ok(Ref {
            kind: RK_SIG,
            src: 0,
            unit: 0,
            off: sig,
        }),
    }
}

/// The first frame for `root`.
fn root_frame(r: Ref, root: Root) -> Frame {
    let mut f = NO_FRAME;
    f.ty = r;
    f.at = root.loc;
    f.flags = F_TOP;
    if root.cstr {
        f.kind = K_STR;
        f.phase = T_OPEN;
        f.flags = F_CSTR;
        f.size = 1;
        f.ck = CK_CHAR;
        f.count = u64::MAX;
    } else if root.count > 0 {
        f.kind = K_VAL;
        f.phase = V_ART;
    } else {
        f.kind = K_VAL;
        f.phase = V_RESOLVE;
    }
    f
}

/// Starts rendering `root` with the limits of `cfg`, into a buffer of
/// `out_len` bytes with a budget of `budget` bytes. `ctx` must be the unit
/// a `TypeRef::Unit` root is relative to (any unit otherwise).
pub fn start(
    ctx: Ctx<'_>,
    root: Root,
    cfg: Config,
    budget: usize,
    out_len: usize,
) -> Result<State, Error> {
    if ctx.src > SRC_SUP {
        return Err(Error::BadContext);
    }
    let r = root_ref(ctx, root.ty)?;
    let mut st = INIT;
    st.cfg = clamp_config(cfg);
    st.o = Out::new(budget, out_len);
    st.root = r;
    st.root_loc = root.loc;
    st.root_count = root.count;
    st.root_cstr = root.cstr;
    st.resume = root.path;
    st.resume_len = if root.path_len <= MAX_PATH {
        root.path_len
    } else {
        MAX_PATH
    };
    st.frames[0] = root_frame(r, root);
    st.n = 1;
    Ok(st)
}

// ---------------------------------------------------------------------------
// Stepping

/// Consumes the reply to the outstanding request.
fn take_reply(st: State, reply: Reply) -> Result<State, Error> {
    let mut s = st;
    s.got = GOT_NONE;
    match st.pend {
        PEND_MEM => match reply {
            Reply::Memory { data, len } => fill_window(s, data, len),
            Reply::Unavailable => {
                s.pend = PEND_NONE;
                s.win_addr = st.pend_addr;
                s.win_len = 0;
                s.win_valid = true;
                Ok(s)
            }
            _ => Err(Error::UnexpectedReply),
        },
        PEND_UNIT => match reply {
            Reply::Unit => {
                s.pend = PEND_NONE;
                s.got = GOT_UNIT;
                Ok(s)
            }
            Reply::Unavailable => {
                s.pend = PEND_NONE;
                s.got = GOT_NO_UNIT;
                Ok(s)
            }
            _ => Err(Error::UnexpectedReply),
        },
        _ => match reply {
            Reply::None => Ok(s),
            _ => Err(Error::UnexpectedReply),
        },
    }
}

/// Stores a memory reply as the window at the requested address.
fn fill_window(st: State, data: [u8; WINDOW], len: u32) -> Result<State, Error> {
    if len as usize > WINDOW {
        return Err(Error::BadReply);
    }
    let mut s = st;
    s.win = copy_window(data, len as usize);
    s.win_addr = st.pend_addr;
    s.win_len = len as usize;
    s.win_valid = true;
    s.pend = PEND_NONE;
    Ok(s)
}

fn copy_window(data: [u8; WINDOW], len: usize) -> [u8; WINDOW] {
    let mut w = [0u8; WINDOW];
    let mut i: usize = 0;
    while i < len && i < WINDOW {
        w[i] = data[i];
        i += 1;
    }
    w
}

/// Does one step. See the crate documentation for the protocol.
pub fn step(ctx: Ctx<'_>, st: State, reply: Reply, out: &mut [u8]) -> Result<Outcome, Error> {
    if ctx.src > SRC_SUP {
        return Err(Error::BadContext);
    }
    let st1 = take_reply(st, reply)?;
    let st2 = count_step(st1)?;
    let r = advance(ctx, st2, out);
    settle(st2, r, out)
}

/// Repeats `step` until a request, the end, or `fuel` steps; returns
/// `Continue` when the fuel runs out.
pub fn run(
    ctx: Ctx<'_>,
    st: State,
    reply: Reply,
    out: &mut [u8],
    fuel: u64,
) -> Result<Outcome, Error> {
    let mut s = st;
    let mut r = reply;
    let mut i: u64 = 0;
    while i < fuel {
        match step(ctx, s, r, out)? {
            Outcome::Continue(next) => {
                s = next;
                r = Reply::None;
            }
            other => return Ok(other),
        }
        i += 1;
    }
    Ok(Outcome::Continue(s))
}

fn count_step(st: State) -> Result<State, Error> {
    let mut s = st;
    match st.steps.checked_add(1) {
        Some(n) => s.steps = n,
        None => return Err(Error::StepLimit),
    }
    Ok(s)
}

/// Turns the internal errors of a step into rendering: truncation, or a
/// marker in place of the failed frame.
fn settle(st: State, r: Result<Outcome, Error>, out: &mut [u8]) -> Result<Outcome, Error> {
    match r {
        Ok(o) => Ok(clear_got(o)),
        Err(Error::Full) => truncate(st, out),
        Err(Error::BadDwarf) => recover(st, out, b"<bad-dwarf>"),
        Err(Error::NoType) => recover(st, out, b"<type-unavailable>"),
        Err(Error::NumOverflow) => recover(st, out, b"<bad-number>"),
        Err(e) => Err(e),
    }
}

fn clear_got(o: Outcome) -> Outcome {
    match o {
        Outcome::Continue(s) => {
            let mut t = s;
            t.got = GOT_NONE;
            Outcome::Continue(t)
        }
        Outcome::Need(s, q) => {
            let mut t = s;
            t.got = GOT_NONE;
            Outcome::Need(t, q)
        }
        other => other,
    }
}

/// Closes the top frame with `mark` after a failure.
fn recover(st: State, out: &mut [u8], mark: &[u8]) -> Result<Outcome, Error> {
    match recover_top(st, out, mark) {
        Ok(s) => Ok(clear_got(Outcome::Continue(s))),
        Err(Error::Full) => truncate(st, out),
        Err(e) => Err(e),
    }
}

fn recover_top(st: State, out: &mut [u8], mark: &[u8]) -> Result<State, Error> {
    let f = top(st);
    let s = problem(st);
    match f.kind {
        K_PROBE => {
            let mut s1 = pop(st);
            s1.res = NO_PROBED;
            Ok(s1)
        }
        K_NAME => {
            let s1 = emit(s, out, b"?")?;
            Ok(pop(s1))
        }
        K_CXX => crate::cxx::recover_cxx(s, f, out, mark),
        K_STRUCT | K_ARRAY => {
            let s0 = if f.phase == A_OPEN {
                emit(s, out, b"{")?
            } else {
                s
            };
            let s1 = separator(s0, f, out)?;
            let s2 = emit(s1, out, mark)?;
            let mut g = f;
            g.phase = A_CLOSE;
            g.flags |= F_SEP;
            Ok(set_top(s2, g))
        }
        _ => {
            let s1 = emit(s, out, mark)?;
            Ok(pop(s1))
        }
    }
}

/// Ends with the truncation marker: the longest of `...cut#<handle>`,
/// `...cut` and `...` that fits.
fn truncate(st: State, out: &mut [u8]) -> Result<Outcome, Error> {
    let t = push_path_from(push_root(tok_of(b"...cut#"), st), st, 0);
    let o = mark_fallback(out, st.o, t);
    Ok(Outcome::Done(Summary {
        len: o.pos,
        truncated: true,
        elided: st.elided,
        problems: st.problems,
    }))
}

fn mark_fallback(out: &mut [u8], o: Out, t: Tok) -> Out {
    match put_mark(out, o, bytes(&t)) {
        Ok(x) => x,
        Err(_) => match put_mark(out, o, b"...cut") {
            Ok(x) => x,
            Err(_) => match put_mark(out, o, bytes(&push_dots(EMPTY_TOK))) {
                Ok(x) => x,
                Err(_) => o,
            },
        },
    }
}

/// Runs the top frame.
fn advance(ctx: Ctx<'_>, st: State, out: &mut [u8]) -> Result<Outcome, Error> {
    if st.n == 0 || st.n > MAX_FRAMES {
        return Ok(Outcome::Done(Summary {
            len: st.o.pos,
            truncated: false,
            elided: st.elided,
            problems: st.problems,
        }));
    }
    let f = st.frames[st.n - 1];
    match f.kind {
        K_VAL => val_step(ctx, st, f, out),
        K_STRUCT => struct_step(ctx, st, f, out),
        K_ARRAY => array_step(ctx, st, f, out),
        K_STR => str_step(ctx, st, f, out),
        K_PROBE => probe_step(ctx, st, f),
        K_NAME => crate::name::name_step(ctx, st, f, out),
        K_CXX => crate::cxx::cxx_step(ctx, st, f, out),
        _ => Ok(Outcome::Continue(pop(st))),
    }
}

// ---------------------------------------------------------------------------
// Stack and output helpers

pub(crate) fn top(st: State) -> Frame {
    if st.n > 0 && st.n <= MAX_FRAMES {
        st.frames[st.n - 1]
    } else {
        NO_FRAME
    }
}

pub(crate) fn set_top(st: State, f: Frame) -> State {
    let mut s = st;
    if st.n > 0 && st.n <= MAX_FRAMES {
        s.frames[st.n - 1] = f;
    }
    s
}

pub(crate) fn pop(st: State) -> State {
    let mut s = st;
    if s.n > 0 {
        s.n -= 1;
    }
    s
}

pub(crate) fn push_frame(st: State, f: Frame) -> Result<State, Error> {
    if st.n >= MAX_FRAMES {
        return Err(Error::BadDwarf);
    }
    let mut s = st;
    s.frames[st.n] = f;
    s.n = st.n + 1;
    Ok(s)
}

pub(crate) fn go(st: State) -> Result<Outcome, Error> {
    Ok(Outcome::Continue(st))
}

pub(crate) fn emit(st: State, out: &mut [u8], s: &[u8]) -> Result<State, Error> {
    let o = put(out, st.o, s)?;
    let mut r = st;
    r.o = o;
    Ok(r)
}

pub(crate) fn emit_tok(st: State, out: &mut [u8], t: Tok) -> Result<State, Error> {
    emit(st, out, bytes(&t))
}

/// Writes `...` if `c`.
pub(crate) fn emit_dots_if(st: State, out: &mut [u8], c: bool) -> Result<State, Error> {
    if c {
        emit_tok(st, out, push_dots(EMPTY_TOK))
    } else {
        Ok(st)
    }
}

/// Writes `s` if `c`.
pub(crate) fn emit_if(st: State, out: &mut [u8], c: bool, s: &[u8]) -> Result<State, Error> {
    if c {
        emit(st, out, s)
    } else {
        Ok(st)
    }
}

/// `x + 1`, saturating.
pub(crate) fn inc8(x: u8) -> u8 {
    if x < u8::MAX {
        x + 1
    } else {
        x
    }
}

/// `a + b`, saturating.
pub(crate) fn add_sat(a: u64, b: u64) -> u64 {
    match a.checked_add(b) {
        Some(x) => x,
        None => u64::MAX,
    }
}

/// `a - b`, or 0.
pub(crate) fn sub_sat(a: u64, b: u64) -> u64 {
    if a > b {
        a - b
    } else {
        0
    }
}

pub(crate) fn problem(st: State) -> State {
    let mut s = st;
    if s.problems < u32::MAX {
        s.problems += 1;
    }
    s
}

pub(crate) fn elision(st: State) -> State {
    let mut s = st;
    if s.elided < u32::MAX {
        s.elided += 1;
    }
    s
}

/// Asks for the unit of a reference, unless that was just answered.
pub(crate) fn need_unit(st: State, req: Request) -> Result<Outcome, Error> {
    match st.got {
        GOT_UNIT => Err(Error::WrongUnit),
        GOT_NO_UNIT => Err(Error::NoType),
        _ => {
            let mut s = st;
            s.pend = PEND_UNIT;
            Ok(Outcome::Need(s, req))
        }
    }
}

/// Asks for the memory window at `addr`.
pub(crate) fn need_mem(st: State, addr: u64) -> Result<Outcome, Error> {
    let mut s = st;
    s.pend = PEND_MEM;
    s.pend_addr = addr;
    Ok(Outcome::Need(
        s,
        Request::Memory {
            addr,
            size: WINDOW as u32,
        },
    ))
}

/// Writes the text of `t` and pops the frame.
pub(crate) fn finish_with(st: State, out: &mut [u8], t: Tok) -> Result<Outcome, Error> {
    let s = emit_tok(st, out, t)?;
    go(pop(s))
}

/// Writes a `<...>` marker for a value that cannot be shown and pops.
pub(crate) fn give_up(st: State, out: &mut [u8], mark: &[u8]) -> Result<Outcome, Error> {
    let s = emit(problem(st), out, mark)?;
    go(pop(s))
}

/// `<unreadable@0xaddr>` (or `<unreadable>` for direct bytes) and pop.
pub(crate) fn unreadable(st: State, out: &mut [u8], at: Loc) -> Result<Outcome, Error> {
    if at.direct {
        return give_up(st, out, b"<unreadable>");
    }
    let t = push(push_hex(tok_of(b"<unreadable@"), at.addr), b'>');
    finish_with(problem(st), out, t)
}

/// Indentation of nesting level `level`.
fn indent(st: State, level: u64) -> usize {
    let n = level * (st.cfg.indent as u64);
    if n > 120 {
        120
    } else {
        n as usize
    }
}

/// The separator before an element of aggregate `f`.
pub(crate) fn separator(st: State, f: Frame, out: &mut [u8]) -> Result<State, Error> {
    if f.flags & F_VERT != 0 {
        let s = emit_if(st, out, f.flags & F_SEP != 0, b",")?;
        let o = put_newline(out, s.o, indent(st, f.level as u64 + 1))?;
        let mut r = s;
        r.o = o;
        Ok(r)
    } else {
        emit_if(st, out, f.flags & F_SEP != 0, b", ")
    }
}

/// Closes an aggregate: `}`, on its own line in structured mode.
pub(crate) fn agg_close(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = close_line(st, f, out)?;
    let s1 = emit(s, out, b"}")?;
    go(pop(s1))
}

pub(crate) fn close_line(st: State, f: Frame, out: &mut [u8]) -> Result<State, Error> {
    if f.flags & F_VERT != 0 && f.flags & F_SEP != 0 {
        let o = put_newline(out, st.o, indent(st, f.level as u64))?;
        let mut r = st;
        r.o = o;
        Ok(r)
    } else {
        Ok(st)
    }
}

/// The first position to show in an aggregate with path index `pidx`.
pub(crate) fn resume_start(st: State, pidx: u8) -> u64 {
    let i = pidx as usize;
    if i < st.resume_len && i < MAX_PATH {
        st.resume[i]
    } else {
        0
    }
}

/// After the first element of the aggregate at `pidx`, deeper levels start
/// at 0.
pub(crate) fn leave_resume(st: State, pidx: u8) -> State {
    let mut s = st;
    let keep = pidx as usize + 1;
    if s.resume_len > keep {
        s.resume_len = keep;
    }
    s
}

/// True if `f` is an aggregate frame (a level of a path).
fn is_agg(f: Frame) -> bool {
    f.kind == K_STRUCT || f.kind == K_ARRAY || f.kind == K_STR || (f.kind == K_CXX && f.flags & F_SEQ != 0)
}

// ---------------------------------------------------------------------------
// Handles

/// Appends a type reference: `i<hex>`, `t<hex>`, `a<hex>`, `g<hex>`.
pub(crate) fn push_tref(t: Tok, r: Ref) -> Tok {
    match r.kind {
        RK_DIE | RK_FIND => {
            let c = match r.src {
                SRC_TYPES => b't',
                SRC_SUP => b'a',
                _ => b'i',
            };
            push_hex_digits(push(t, c), r.off)
        }
        RK_SIG => push_hex_digits(push(t, b'g'), r.off),
        _ => push(t, b'?'),
    }
}

/// Appends `@` and a location.
fn push_at(t: Tok, at: Loc) -> Tok {
    if at.direct {
        push_str(t, b"@r")
    } else {
        push_hex(push(t, b'@'), at.addr)
    }
}

/// Appends the root's handle (without a path).
pub(crate) fn push_root(t: Tok, st: State) -> Tok {
    if st.root_cstr {
        return push_at(push_str(t, b"str"), st.root_loc);
    }
    let t1 = push_at(push_tref(t, st.root), st.root_loc);
    if st.root_count > 0 {
        push_u64(push(t1, b'*'), st.root_count)
    } else {
        t1
    }
}

/// Appends `/p.p...`: the positions of the aggregate frames from `from` up
/// (the top frame's next element, the current element of the others).
pub(crate) fn push_path_from(t: Tok, st: State, from: usize) -> Tok {
    let mut r = t;
    let mut i = from;
    let mut first = true;
    let n = if st.n <= MAX_FRAMES { st.n } else { MAX_FRAMES };
    while i < n {
        let f = st.frames[i];
        if is_agg(f) {
            let p = if i + 1 == n || f.index == 0 {
                f.index
            } else {
                f.index - 1
            };
            r = push_u64(push(r, if first { b'/' } else { b'.' }), p);
            first = false;
        }
        i += 1;
    }
    r
}

/// The deepest frame that can start a handle (an aggregate DIE in memory),
/// or `MAX_FRAMES` if none.
fn find_anchor(st: State) -> usize {
    let mut i = if st.n <= MAX_FRAMES { st.n } else { MAX_FRAMES };
    while i > 0 {
        i -= 1;
        if st.frames[i].flags & F_ANCHOR != 0 {
            return i;
        }
    }
    MAX_FRAMES
}

/// Appends the handle of the rest of the top aggregate (from its next
/// element).
pub(crate) fn push_tail_handle(t: Tok, st: State) -> Tok {
    let a = find_anchor(st);
    if a < MAX_FRAMES {
        let f = st.frames[a];
        push_path_from(push_at(push_tref(t, f.ty), f.at), st, a)
    } else {
        push_path_from(push_root(t, st), st, 0)
    }
}

/// `{...#H}` for an aggregate of type `r` at `at` below the depth limit;
/// pops the frame.
fn elide_depth(st: State, out: &mut [u8], r: Ref, at: Loc) -> Result<Outcome, Error> {
    let t = if at.direct || r.kind == RK_NONE {
        push_path_from(push_root(tok_of(b"{...#"), st), st, 0)
    } else {
        push_at(push_tref(tok_of(b"{...#"), r), at)
    };
    finish_with(elision(st), out, push(t, b'}'))
}

// ---------------------------------------------------------------------------
// Fetching value bytes

/// Bytes of a value: ready, to ask for, or unreadable.
pub(crate) enum Fetched {
    Ready(Raw),
    Ask(u64),
    Bad,
}

/// `n` (at most `MAX_SCALAR`) bytes at `at`.
pub(crate) fn fetch(ctx: Ctx<'_>, st: State, at: Loc, n: u64) -> Fetched {
    if n > MAX_SCALAR as u64 {
        return Fetched::Bad;
    }
    if at.direct {
        fetch_direct(ctx.direct, at.addr, n as usize)
    } else {
        fetch_memory(st, at.addr, n)
    }
}

fn fetch_direct(d: &[u8], addr: u64, n: usize) -> Fetched {
    if addr > d.len() as u64 {
        return Fetched::Bad;
    }
    let off = addr as usize;
    match read::range_end(d, off, n) {
        Ok(_) => Fetched::Ready(raw_from(d, off, n)),
        Err(_) => Fetched::Bad,
    }
}

fn fetch_memory(st: State, addr: u64, n: u64) -> Fetched {
    // The last byte must have an address (a value may end at 2^64).
    if n == 0 || n - 1 > u64::MAX - addr {
        return Fetched::Bad;
    }
    if st.win_valid && addr >= st.win_addr {
        let rel = addr - st.win_addr;
        if rel <= st.win_len as u64 && n <= st.win_len as u64 - rel {
            return Fetched::Ready(raw_from(&st.win, rel as usize, n as usize));
        }
    }
    if st.win_valid && st.win_addr == addr {
        return Fetched::Bad;
    }
    Fetched::Ask(addr)
}

/// `at` moved by `off` bytes; `None` on overflow.
pub(crate) fn loc_plus(at: Loc, off: u64) -> Option<Loc> {
    match at.addr.checked_add(off) {
        Some(a) => Some(Loc {
            direct: at.direct,
            addr: a,
        }),
        None => None,
    }
}

/// Address of element `i` of stride `stride` from `at`.
fn elem_loc(at: Loc, i: u64, stride: u64) -> Option<Loc> {
    match i.checked_mul(stride) {
        Some(o) => loc_plus(at, o),
        None => None,
    }
}

// ---------------------------------------------------------------------------
// K_VAL

fn val_step(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match f.phase {
        V_RESOLVE => val_resolve(ctx, st, f, out),
        V_SCALAR => val_scalar(ctx, st, f, out),
        V_ENUM => val_enum(ctx, st, f, out),
        V_PTR => val_ptr(ctx, st, f, out),
        V_PTR_ADDR => val_ptr_addr(st, f, out),
        V_PTR_STR => val_ptr_str(st, f, out),
        V_ARRAY_ELEM => val_array_elem(st, f, out),
        V_FUNC_ADDR => val_func_addr(st, f, out),
        V_MEMBPTR => val_membptr(ctx, st, f, out),
        V_ART => val_art(st, f),
        V_ART_ELEM => val_art_elem(st, f, out),
        V_UNSPEC => val_unspec(ctx, st, f, out),
        _ => go(pop(st)),
    }
}

fn val_resolve(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match locate(ctx, f.ty) {
        Located::Here(off) => val_die(ctx, st, f, off, out),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => give_up(st, out, b"<void>"),
    }
}

/// True if a type DIE only renames, qualifies or declares another.
fn follows(t: Attrs) -> bool {
    is_transparent(t.tag) || (t.declaration && t.has_signature)
}

/// The type a transparent DIE stands for.
fn follow_ref(ctx: Ctx<'_>, t: Attrs) -> Result<Ref, Error> {
    if t.declaration && t.has_signature {
        ref_of(ctx, t.signature)
    } else if t.has_ty {
        ref_of(ctx, t.ty)
    } else {
        Ok(NO_REF)
    }
}

fn val_die(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let t = attrs_at(ctx, off)?;
    if follows(t) {
        return val_follow(ctx, st, f, t, out);
    }
    let s = base_label(ctx, st, f, t, out)?;
    if f.flags & F_NOLOC != 0 {
        return give_up(s, out, b"<unsupported:location>");
    }
    val_kind(ctx, s, f, t, off, out)
}

fn val_follow(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    if f.hops >= MAX_HOPS {
        return give_up(st, out, b"<type-loop>");
    }
    let next = follow_ref(ctx, t)?;
    let mut g = f;
    g.ty = next;
    g.hops = f.hops + 1;
    g.ck = char_hint(ctx, t, f.ck)?;
    go(set_top(st, g))
}

/// The character kind a typedef on the way gives (the outermost wins).
fn char_hint(ctx: Ctx<'_>, t: Attrs, cur: u8) -> Result<u8, Error> {
    if cur != CK_NONE || t.tag != DW_TAG_typedef {
        return Ok(cur);
    }
    let name = name_of(ctx, t)?;
    Ok(typedef_char_kind(name))
}

/// `<Name> = ` before a base class.
fn base_label(ctx: Ctx<'_>, st: State, f: Frame, t: Attrs, out: &mut [u8]) -> Result<State, Error> {
    if f.flags & F_BASE == 0 {
        return Ok(st);
    }
    let name = name_of(ctx, t)?;
    let s = emit(st, out, b"<")?;
    let s1 = emit(s, out, name)?;
    emit(s1, out, b"> = ")
}

fn val_kind(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    match t.tag {
        DW_TAG_base_type => val_base(ctx, st, f, t, out),
        DW_TAG_enumeration_type => val_enum_setup(ctx, st, f, t, off, out),
        DW_TAG_pointer_type | DW_TAG_reference_type | DW_TAG_rvalue_reference_type => {
            val_ptr_setup(ctx, st, f, t, off, out)
        }
        DW_TAG_ptr_to_member_type => val_membptr_setup(ctx, st, f, t, out),
        DW_TAG_structure_type | DW_TAG_class_type | DW_TAG_union_type | DW_TAG_interface_type => {
            val_record(ctx, st, f, t, off, out)
        }
        DW_TAG_array_type => val_array(ctx, st, f, t, off, out),
        DW_TAG_subroutine_type => val_func(ctx, st, f, off, out),
        DW_TAG_unspecified_type => val_unspec_setup(ctx, st, f, t, out),
        _ => give_up(st, out, b"<unsupported:type>"),
    }
}

/// The location and size of a scalar's bytes: a whole value, or the bytes
/// holding a bit field.
fn scalar_span(f: Frame) -> Option<(Loc, u64)> {
    if f.bit_size == 0 {
        return Some((f.at, f.size));
    }
    if f.bit_size > 64 {
        return None;
    }
    let first = f.bit_off / 8;
    let bits = (f.bit_off % 8) + f.bit_size;
    match loc_plus(f.at, first) {
        Some(l) => Some((l, (bits + 7) / 8)),
        None => None,
    }
}

fn val_base(ctx: Ctx<'_>, st: State, f: Frame, t: Attrs, out: &mut [u8]) -> Result<Outcome, Error> {
    let size = match byte_size(t) {
        Some(s) => s,
        None => return give_up(st, out, b"<unsupported:size>"),
    };
    if t.encoding > 0xff || (f.bit_size == 0 && size > MAX_SCALAR as u64) {
        return give_up(st, out, b"<unsupported:size>");
    }
    let name = name_of(ctx, t)?;
    let enc = t.encoding as u8;
    let mut g = f;
    g.size = size;
    g.enc = enc;
    g.ck = hinted_kind(f.ck, enc, size, name);
    g.fmt = base_format(enc, size, name);
    g.phase = V_SCALAR;
    val_scalar(ctx, set_top(st, g), g, out)
}

/// The float format of a base type (`FF_NONE` for non-floats).
fn base_format(enc: u8, size: u64, name: &[u8]) -> u8 {
    match enc {
        DW_ATE_float | DW_ATE_imaginary_float => crate::scalar::float_format(size, name),
        DW_ATE_complex_float => crate::scalar::complex_format(size, name),
        _ => FF_NONE,
    }
}

fn val_scalar(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match scalar_span(f) {
        Some((at, n)) => match fetch(ctx, st, at, n) {
            Fetched::Ready(raw) => scalar_out(st, f, raw, out),
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => unreadable(st, out, at),
        },
        None => give_up(st, out, b"<unsupported:bit-field>"),
    }
}

fn scalar_out(st: State, f: Frame, raw: Raw, out: &mut [u8]) -> Result<Outcome, Error> {
    let b = Base {
        enc: f.enc,
        size: f.size,
        ck: f.ck,
        fmt: f.fmt,
        bit_shift: f.bit_off % 8,
        bit_size: f.bit_size,
    };
    let t = push_base(EMPTY_TOK, b, raw)?;
    finish_with(st, out, t)
}

// Enumerations

fn val_enum_setup(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let size = match byte_size(t) {
        Some(s) => s,
        None => return give_up(st, out, b"<unsupported:size>"),
    };
    if size == 0 || (f.bit_size == 0 && size > 8) {
        return give_up(st, out, b"<unsupported:size>");
    }
    let mut g = f;
    g.size = size;
    g.ty = here(ctx, off);
    g.phase = V_ENUM;
    if !t.has_ty {
        return val_enum(ctx, set_top(st, g), g, out);
    }
    g.flags |= F_ENUM_BASE;
    let p = probe_frame(ref_of(ctx, t.ty)?, 0);
    go(push_frame(set_top(st, g), p)?)
}

fn val_enum(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match scalar_span(f) {
        Some((at, n)) => match fetch(ctx, st, at, n) {
            Fetched::Ready(raw) => enum_value(ctx, st, f, raw, out),
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => unreadable(st, out, at),
        },
        None => give_up(st, out, b"<unsupported:bit-field>"),
    }
}

fn enum_value(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    raw: Raw,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    match locate(ctx, f.ty) {
        Located::Here(off) => {
            let bits = if f.bit_size > 0 {
                f.bit_size
            } else if f.size >= 8 {
                64
            } else {
                f.size * 8
            };
            let v = if f.bit_size > 0 {
                crate::scalar::bitfield(raw, f.bit_off % 8, f.bit_size)
            } else {
                crate::scalar::mask(le(raw, 0, 8), bits)
            };
            let signed = signed_base(st, f);
            let o = crate::name::enum_text(ctx, st.o, out, off, v, bits, signed)?;
            let mut s = st;
            s.o = o;
            go(pop(s))
        }
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => give_up(st, out, b"<bad-dwarf>"),
    }
}

/// True if the enum of `f` has a signed underlying type (probed).
fn signed_base(st: State, f: Frame) -> bool {
    f.flags & F_ENUM_BASE != 0 && st.res.found && crate::scalar::is_signed(st.res.enc)
}

// Pointers and references

fn val_ptr_setup(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let size = match byte_size(t) {
        Some(s) => s,
        None => ctx.unit.header.address_size as u64,
    };
    if size == 0 || size > 8 {
        return give_up(st, out, b"<unsupported:size>");
    }
    let mut g = f;
    g.size = size;
    g.tag = t.tag;
    g.ty = here(ctx, off);
    g.elem = if t.has_ty { ref_of(ctx, t.ty)? } else { NO_REF };
    g.phase = V_PTR;
    val_ptr(ctx, set_top(st, g), g, out)
}

fn val_ptr(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match fetch(ctx, st, f.at, f.size) {
        Fetched::Ready(raw) => ptr_value(st, f, le(raw, 0, f.size as usize), out),
        Fetched::Ask(a) => need_mem(st, a),
        Fetched::Bad => unreadable(st, out, f.at),
    }
}

/// True if a pointer of frame `f` shows its type.
fn shows_type(st: State, f: Frame) -> bool {
    st.cfg.pointer_types == PT_ALWAYS || (st.cfg.pointer_types == PT_TOP && f.flags & F_TOP != 0)
}

fn ptr_value(st: State, f: Frame, v: u64, out: &mut [u8]) -> Result<Outcome, Error> {
    let mut g = f;
    g.aux = v;
    g.phase = V_PTR_ADDR;
    if !shows_type(st, f) {
        return val_ptr_addr(set_top(st, g), g, out);
    }
    g.flags |= F_TYPED;
    let s = emit(set_top(st, g), out, b"(")?;
    go(crate::name::push_name(s, f.ty, 0)?)
}

fn val_ptr_addr(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_if(st, out, f.flags & F_TYPED != 0, b") ")?;
    if f.tag == DW_TAG_pointer_type {
        return ptr_done(s, f, out);
    }
    // A reference: `@0xaddr: value`, the value one level deeper.
    let s1 = emit_tok(s, out, push_str(push_hex(tok_of(b"@"), f.aux), b": "))?;
    let mut g = NO_FRAME;
    g.kind = K_VAL;
    g.phase = V_RESOLVE;
    g.ty = f.elem;
    g.at = Loc::memory(f.aux);
    g.level = inc8(f.level);
    g.pidx = f.pidx;
    go(set_top(s1, g))
}

/// The address of a pointer, then its string if asked for.
fn ptr_done(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_tok(st, out, push_hex(EMPTY_TOK, f.aux))?;
    if !st.cfg.follow_char_ptr || f.aux == 0 {
        return go(pop(s));
    }
    let mut g = f;
    g.phase = V_PTR_STR;
    go(push_frame(set_top(s, g), probe_frame(f.elem, 0))?)
}

fn val_ptr_str(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let r = st.res;
    if !r.found || r.ck == CK_NONE || !(r.size == 1 || r.size == 2 || r.size == 4) {
        return go(pop(st));
    }
    let s = emit(st, out, b" ")?;
    let mut g = NO_FRAME;
    g.kind = K_STR;
    g.phase = T_OPEN;
    g.flags = F_CSTR;
    g.at = Loc::memory(f.aux);
    g.size = r.size;
    g.ck = r.ck;
    g.count = u64::MAX;
    g.level = inc8(f.level);
    g.pidx = f.pidx;
    go(set_top(s, g))
}

// Pointers to members

fn val_membptr_setup(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let size = match byte_size(t) {
        Some(s) => s,
        None => ctx.unit.header.address_size as u64,
    };
    if size == 0 || size > 16 {
        return give_up(st, out, b"<unsupported:size>");
    }
    let mut g = f;
    g.size = size;
    g.phase = V_MEMBPTR;
    val_membptr(ctx, set_top(st, g), g, out)
}

/// A data member pointer (an offset, -1 for null) in decimal; a member
/// function pointer as `{ptr = 0x.., adj = n}`.
fn val_membptr(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.size == 0 || f.size > 16 {
        return give_up(st, out, b"<unsupported:size>");
    }
    match fetch(ctx, st, f.at, f.size) {
        Fetched::Ready(raw) => {
            if f.size <= 8 {
                let v = le(raw, 0, f.size as usize);
                finish_with(
                    st,
                    out,
                    push_i64(EMPTY_TOK, crate::scalar::sext(v, f.size * 8)),
                )
            } else {
                let h = f.size / 2;
                let p = le(raw, 0, h as usize);
                let a = crate::scalar::sext(le(raw, h as usize, h as usize), h * 8);
                let t = push(
                    push_i64(push_str(push_hex(tok_of(b"{ptr = "), p), b", adj = "), a),
                    b'}',
                );
                finish_with(st, out, t)
            }
        }
        Fetched::Ask(a) => need_mem(st, a),
        Fetched::Bad => unreadable(st, out, f.at),
    }
}

// Other kinds

/// A value of an unspecified type: its bits, if it has a size. Without
/// `DW_AT_byte_size` the size of an address is used (`decltype(nullptr)`,
/// the only such type of C and C++, has none in GCC's and Clang's DWARF).
fn val_unspec_setup(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let size = match byte_size(t) {
        Some(s) => s,
        None => ctx.unit.header.address_size as u64,
    };
    match Some(size) {
        Some(s) => {
            if s == 0 || s > 8 {
                return give_up(st, out, b"<unspecified>");
            }
            let mut g = f;
            g.size = s;
            g.phase = V_UNSPEC;
            val_unspec(ctx, set_top(st, g), g, out)
        }
        None => give_up(st, out, b"<unspecified>"),
    }
}

/// A value of an unspecified type (`decltype(nullptr)`): its bits in hex.
fn val_unspec(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match fetch(ctx, st, f.at, f.size) {
        Fetched::Ready(raw) => {
            finish_with(st, out, push_hex(EMPTY_TOK, le(raw, 0, f.size as usize)))
        }
        Fetched::Ask(a) => need_mem(st, a),
        Fetched::Bad => unreadable(st, out, f.at),
    }
}

/// A function: `{type} 0xaddr`.
fn val_func(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let mut g = f;
    g.phase = V_FUNC_ADDR;
    let s = emit(set_top(st, g), out, b"{")?;
    go(crate::name::push_name(s, here(ctx, off), 0)?)
}

fn val_func_addr(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let t = if f.at.direct {
        tok_of(b"} <direct>")
    } else {
        push_hex(tok_of(b"} "), f.at.addr)
    };
    finish_with(st, out, t)
}

// Structures, classes, unions

fn val_record(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    if t.declaration {
        return give_up(st, out, b"<incomplete-type>");
    }
    let r = here(ctx, off);
    if f.level >= st.cfg.max_depth {
        return elide_depth(st, out, r, f.at);
    }
    if st.cfg.containers && f.flags & F_RAW == 0 {
        let sh = crate::cxx::recognize(ctx, f, off);
        if sh.kind != ldb_cxx::consts::KIND_NONE {
            return crate::cxx::begin(ctx, st, f, r, sh);
        }
    }
    let mut g = f;
    g.kind = K_STRUCT;
    g.phase = A_OPEN;
    g.ty = r;
    g.tag = t.tag;
    g.flags = aggregate_flags(st, f.at, true);
    g.index = 0;
    g.shown = 0;
    go(set_top(st, g))
}

/// Flags of a new aggregate frame at `at`.
pub(crate) fn aggregate_flags(st: State, at: Loc, anchor: bool) -> u32 {
    let a = if anchor && !at.direct { F_ANCHOR } else { 0 };
    let v = if st.cfg.structured { F_VERT } else { 0 };
    a | v
}

fn struct_step(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match f.phase {
        A_OPEN => struct_open(ctx, st, f, out),
        A_NEXT => match locate(ctx, f.ty) {
            Located::Here(_) => struct_next(ctx, st, f, out),
            Located::Ask(r) => need_unit(st, r),
            Located::Nowhere => Err(Error::BadDwarf),
        },
        _ => agg_close(st, f, out),
    }
}

fn struct_open(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match locate(ctx, f.ty) {
        Located::Here(off) => match readable(ctx, st, f.at) {
            Fetched::Ready(_) => struct_begin(ctx, st, f, off, out),
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => unreadable(st, out, f.at),
        },
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => Err(Error::BadDwarf),
    }
}

/// The first byte of an aggregate, to tell an unreadable one at once.
fn readable(ctx: Ctx<'_>, st: State, at: Loc) -> Fetched {
    if at.direct {
        return Fetched::Ready(NO_RAW);
    }
    fetch(ctx, st, at, 1)
}

fn struct_begin(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let first = match first_child(ctx, off)? {
        Some(c) => c,
        None => 0,
    };
    let skip = resume_start(st, f.pidx);
    let (cur, idx) = skip_members(ctx, first, skip)?;
    let s = emit(st, out, b"{")?;
    let s1 = emit_dots_if(s, out, idx > 0)?;
    let mut g = f;
    g.cur = cur;
    g.index = idx;
    g.phase = A_NEXT;
    if idx > 0 {
        g.flags |= F_SEP;
    }
    go(set_top(s1, g))
}

/// True for the children of a structure that are shown: data members that
/// are not static, and base classes.
fn shown_member(t: Attrs) -> bool {
    t.tag == DW_TAG_inheritance || (t.tag == DW_TAG_member && !t.external && !t.declaration)
}

/// Section offset of the first shown member at or after `cur` (0 if
/// none).
fn find_member(ctx: Ctx<'_>, cur: usize) -> Result<usize, Error> {
    let mut off = cur;
    while off != 0 && off < ctx.unit.data.len() {
        let t = attrs_at(ctx, off)?;
        if t.tag == 0 {
            return Ok(0);
        }
        if shown_member(t) {
            return Ok(off);
        }
        off = next_sibling(ctx, off)?;
    }
    Ok(0)
}

/// Skips `skip` shown members from `cur`: the cursor after them and how
/// many were skipped.
fn skip_members(ctx: Ctx<'_>, cur: usize, skip: u64) -> Result<(usize, u64), Error> {
    let mut off = cur;
    let mut k: u64 = 0;
    while k < skip && off != 0 && off < ctx.unit.data.len() {
        let m = find_member(ctx, off)?;
        if m == 0 {
            return Ok((0, k));
        }
        off = next_sibling(ctx, m)?;
        k += 1;
    }
    Ok((off, k))
}

/// The number of shown members from `cur`.
fn count_members(ctx: Ctx<'_>, cur: usize) -> Result<u64, Error> {
    let mut off = cur;
    let mut k: u64 = 0;
    while off != 0 && off < ctx.unit.data.len() {
        let m = find_member(ctx, off)?;
        if m == 0 {
            return Ok(k);
        }
        off = next_sibling(ctx, m)?;
        k += 1;
    }
    Ok(k)
}

fn struct_next(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let m = find_member(ctx, f.cur)?;
    if m == 0 {
        return agg_close(st, f, out);
    }
    if f.shown >= st.cfg.max_elements as u64 {
        return struct_limit(ctx, st, f, m, out);
    }
    let t = attrs_at(ctx, m)?;
    let next = next_sibling(ctx, m)?;
    let s = separator(leave_resume_if(st, f), f, out)?;
    let s1 = member_label(ctx, s, t, out)?;
    let mut g = f;
    g.cur = next;
    g.index = add_sat(f.index, 1);
    g.shown = add_sat(f.shown, 1);
    g.flags |= F_SEP;
    push_member(ctx, set_top(s1, g), f, t, out)
}

/// Leaves the resume path if this aggregate already pushed an element.
pub(crate) fn leave_resume_if(st: State, f: Frame) -> State {
    if f.shown > 0 {
        leave_resume(st, f.pidx)
    } else {
        st
    }
}

/// `name = ` before a named data member.
fn member_label(ctx: Ctx<'_>, st: State, t: Attrs, out: &mut [u8]) -> Result<State, Error> {
    if t.tag != DW_TAG_member || !t.has_name {
        return Ok(st);
    }
    let name = name_of(ctx, t)?;
    let s = emit(st, out, name)?;
    emit(s, out, b" = ")
}

/// Where a member is: its location and, for a bit field, the bit offset
/// from that location and the bit size.
fn member_place(ctx: Ctx<'_>, f: Frame, t: Attrs) -> Option<(Loc, u64, u64)> {
    let byte_off = if t.has_member_location {
        member_offset(ctx, t.member_location)
    } else {
        Some(0)
    };
    match byte_off {
        Some(b) => {
            if t.has_bit_size {
                bit_place(f.at, t, b)
            } else {
                match loc_plus(f.at, b) {
                    Some(l) => Some((l, 0, 0)),
                    None => None,
                }
            }
        }
        None => None,
    }
}

/// A bit field's place: DWARF 4 `DW_AT_data_bit_offset`, or the DWARF 2
/// and 3 `DW_AT_bit_offset` from the top of a `DW_AT_byte_size` storage
/// unit (little-endian).
fn bit_place(at: Loc, t: Attrs, byte_off: u64) -> Option<(Loc, u64, u64)> {
    let size = match constant(t.bit_size) {
        Some(s) => s,
        None => return None,
    };
    if size == 0 || size > 128 || byte_off > u64::MAX / 16 {
        return None;
    }
    if t.has_data_bit_offset {
        return match constant(t.data_bit_offset) {
            Some(b) => Some((at, b, size)),
            None => None,
        };
    }
    if !t.has_bit_offset {
        return Some((at, byte_off * 8, size));
    }
    let storage = match byte_size(t) {
        Some(s) => s,
        None => return None,
    };
    match constant(t.bit_offset) {
        Some(bo) => {
            if storage > 16 || bo > 128 || size > 128 || bo + size > storage * 8 {
                return None;
            }
            Some((at, byte_off * 8 + storage * 8 - bo - size, size))
        }
        None => None,
    }
}

/// Pushes the value frame of a member. A member whose location is not
/// supported still gets a frame (with `F_NOLOC`), so that a base class
/// shows its name first.
fn push_member(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let _ = out;
    let ty = if t.has_ty { ref_of(ctx, t.ty)? } else { NO_REF };
    let base = if t.tag == DW_TAG_inheritance {
        F_BASE
    } else {
        0
    };
    let mut g = NO_FRAME;
    g.kind = K_VAL;
    g.phase = V_RESOLVE;
    g.ty = ty;
    g.level = inc8(f.level);
    g.pidx = inc8(f.pidx);
    match member_place(ctx, f, t) {
        Some((at, bo, bs)) => {
            g.at = at;
            g.bit_off = bo;
            g.bit_size = bs;
            g.flags = base;
        }
        None => {
            g.at = f.at;
            g.flags = base | F_NOLOC;
        }
    }
    go(push_frame(st, g)?)
}

/// `...+N#H` for the members not shown, then close.
fn struct_limit(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    m: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let n = count_members(ctx, m)?;
    let s = separator(st, f, out)?;
    let t = push_tail_handle(push(push_u64(tok_of(b"...+"), n), b'#'), s);
    let s1 = emit_tok(elision(s), out, t)?;
    let mut g = f;
    g.flags |= F_SEP;
    agg_close(s1, g, out)
}

// Arrays

fn val_array(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    t: Attrs,
    off: usize,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let r = here(ctx, off);
    if f.level >= st.cfg.max_depth {
        return elide_depth(st, out, r, f.at);
    }
    if !t.has_ty || t.has_bit_stride {
        return give_up(st, out, b"<unsupported:array>");
    }
    let elem = ref_of(ctx, t.ty)?;
    let d = dims(ctx, off, 0)?;
    if d.status == DIM_VLA {
        return give_up(st, out, b"<unsupported:vla>");
    }
    if d.status == DIM_UNKNOWN || d.n == 0 {
        return unknown_bound(st, f, elem, out);
    }
    let mut g = f;
    g.ty = r;
    g.elem = elem;
    g.count = d.count;
    g.aux = d.n as u64;
    g.stride = d.after;
    g.flags = f.flags & F_TOP;
    match explicit_stride(t) {
        Some(s) => {
            g.size = s;
            g.flags |= F_STRIDE;
        }
        None => {}
    }
    g.phase = V_ARRAY_ELEM;
    go(push_frame(set_top(st, g), probe_frame(elem, F_SIZE))?)
}

fn explicit_stride(t: Attrs) -> Option<u64> {
    if t.has_byte_stride {
        constant(t.byte_stride)
    } else {
        None
    }
}

/// `{...?#T@0xaddr}` for an array of unknown bound: the handle renders one
/// element.
fn unknown_bound(st: State, f: Frame, elem: Ref, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.at.direct {
        return finish_with(elision(st), out, tok_of(b"{...?}"));
    }
    let t = push(push_at(push_tref(tok_of(b"{...?#"), elem), f.at), b'}');
    finish_with(elision(st), out, t)
}

/// After the element type of an array was probed.
fn val_array_elem(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let r = st.res;
    if !r.found || !r.has_size {
        return give_up(st, out, b"<unsupported:element>");
    }
    let stride = if f.flags & F_STRIDE != 0 {
        Some(f.size)
    } else {
        r.size.checked_mul(f.stride)
    };
    match stride {
        Some(s) => array_frame(st, f, r, s, f.aux, out),
        None => give_up(st, out, b"<unsupported:size>"),
    }
}

/// Turns the value frame into the frame of dimension 0.
fn array_frame(
    st: State,
    f: Frame,
    r: Probed,
    stride: u64,
    ndims: u64,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    if ndims == 1 && r.ck != CK_NONE && (r.size == 1 || r.size == 2 || r.size == 4) {
        return go(set_top(st, string_frame(st, f, f.ty, f.count, r)));
    }
    let _ = out;
    let mut g = f;
    g.kind = K_ARRAY;
    g.phase = A_OPEN;
    g.dim = 0;
    g.size = r.size;
    g.stride = stride;
    g.aux = ndims;
    g.ck = r.ck;
    g.tag = r.tag;
    g.index = 0;
    g.shown = 0;
    g.run_end = 0;
    g.flags = (aggregate_flags(st, f.at, f.ty.kind != RK_NONE) & F_ANCHOR)
        | vertical_elems(st, r, ndims, 0);
    go(set_top(st, g))
}

/// `F_VERT` if the elements of dimension `dim` are aggregates other than
/// strings.
fn vertical_elems(st: State, r: Probed, ndims: u64, dim: u64) -> u32 {
    if !st.cfg.structured {
        return 0;
    }
    if dim + 1 < ndims {
        if dim + 2 == ndims && r.ck != CK_NONE {
            return 0;
        }
        return F_VERT;
    }
    if is_record(r.tag) || r.tag == DW_TAG_array_type {
        F_VERT
    } else {
        0
    }
}

/// A string frame for a character array of `count` characters.
fn string_frame(st: State, f: Frame, ty: Ref, count: u64, r: Probed) -> Frame {
    let mut g = NO_FRAME;
    g.kind = K_STR;
    g.phase = T_OPEN;
    g.ty = ty;
    g.at = f.at;
    g.size = r.size;
    g.ck = r.ck;
    g.count = count;
    g.level = f.level;
    g.pidx = f.pidx;
    g.flags = aggregate_flags(st, f.at, ty.kind != RK_NONE) & F_ANCHOR;
    g
}

/// An array of `root_count` objects: probe the element first.
fn val_art(st: State, f: Frame) -> Result<Outcome, Error> {
    let mut g = f;
    g.phase = V_ART_ELEM;
    go(push_frame(set_top(st, g), probe_frame(f.ty, F_SIZE))?)
}

fn val_art_elem(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let r = st.res;
    if !r.found || !r.has_size {
        return give_up(st, out, b"<unsupported:element>");
    }
    if st.cfg.max_depth == 0 {
        return elide_depth(st, out, NO_REF, f.at);
    }
    let mut g = f;
    g.elem = f.ty;
    g.ty = NO_REF;
    g.count = st.root_count;
    array_frame(st, g, r, r.size, 1, out)
}

fn array_step(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match f.phase {
        A_OPEN => array_open(ctx, st, f, out),
        A_NEXT => array_next(ctx, st, f, out),
        A_RUN => array_run(ctx, st, f, out),
        A_REPEAT => array_repeat(st, f, out),
        _ => agg_close(st, f, out),
    }
}

fn array_open(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.count == 0 {
        return array_begin(st, f, out);
    }
    match readable(ctx, st, f.at) {
        Fetched::Ready(_) => array_begin(st, f, out),
        Fetched::Ask(a) => need_mem(st, a),
        Fetched::Bad => unreadable(st, out, f.at),
    }
}

fn array_begin(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let r = resume_start(st, f.pidx);
    let start = if r < f.count { r } else { f.count };
    let s = emit(st, out, b"{")?;
    let s1 = emit_dots_if(s, out, start > 0)?;
    let mut g = f;
    g.index = start;
    g.run_end = start;
    g.phase = A_NEXT;
    if start > 0 {
        g.flags |= F_SEP;
    }
    go(set_top(s1, g))
}

/// True if runs of equal elements of `f` are looked for.
fn scans_runs(st: State, f: Frame) -> bool {
    st.cfg.repeats > 1
        && (f.dim as u64) + 1 >= f.aux
        && f.size > 0
        && f.size <= MAX_SCALAR as u64
        && f.stride == f.size
        && is_scalar_tag(f.tag)
}

fn is_scalar_tag(tag: u64) -> bool {
    tag == DW_TAG_base_type || tag == DW_TAG_enumeration_type || tag == DW_TAG_pointer_type
}

fn array_next(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.index >= f.count {
        return agg_close(st, f, out);
    }
    if f.shown >= st.cfg.max_elements as u64 {
        return array_limit(st, f, out);
    }
    if scans_runs(st, f) && f.index >= f.run_end {
        let mut g = f;
        g.phase = A_RUN;
        g.flags &= !F_REP;
        g.run_end = add_sat(f.index, 1);
        return go(set_top(st, g));
    }
    array_push(ctx, st, f, 1, out)
}

/// `...+N#H` for the elements not shown, then close.
fn array_limit(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = separator(st, f, out)?;
    let t = push_tail_handle(
        push(push_u64(tok_of(b"...+"), sub_sat(f.count, f.index)), b'#'),
        s,
    );
    let s1 = emit_tok(elision(s), out, t)?;
    let mut g = f;
    g.flags |= F_SEP;
    agg_close(s1, g, out)
}

/// Pushes element `f.index` (which stands for `weight` elements towards
/// the limit).
fn array_push(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    weight: u64,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let at = match elem_loc(f.at, f.index, f.stride) {
        Some(l) => l,
        None => return give_up(st, out, b"<unsupported:size>"),
    };
    let s = separator(leave_resume_if(st, f), f, out)?;
    let mut g = f;
    g.index = add_sat(f.index, 1);
    g.shown = add_sat(f.shown, weight);
    g.flags |= F_SEP;
    let s1 = set_top(s, g);
    if (f.dim as u64) + 1 < f.aux {
        return push_inner(ctx, s1, f, at, out);
    }
    let mut e = NO_FRAME;
    e.kind = K_VAL;
    e.phase = V_RESOLVE;
    e.ty = f.elem;
    e.at = at;
    e.level = inc8(f.level);
    e.pidx = inc8(f.pidx);
    go(push_frame(s1, e)?)
}

/// Pushes the frame of the next dimension for the element at `at`.
fn push_inner(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    at: Loc,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let off = match locate(ctx, f.ty) {
        Located::Here(o) => o,
        Located::Ask(r) => return need_unit(st, r),
        Located::Nowhere => return Err(Error::BadDwarf),
    };
    let dim = f.dim as u32 + 1;
    let d = dims(ctx, off, dim)?;
    let stride = match f.size.checked_mul(d.after) {
        Some(s) => s,
        None => return give_up(st, out, b"<unsupported:size>"),
    };
    if inc8(f.level) >= st.cfg.max_depth {
        let t = push(push_tail_handle(tok_of(b"{...#"), with_index(st, f)), b'}');
        let s = emit_tok(elision(st), out, t)?;
        return go(s);
    }
    let r = Probed {
        found: true,
        tag: f.tag,
        enc: 0,
        ck: f.ck,
        size: f.size,
        has_size: true,
    };
    let mut g = f;
    g.at = at;
    g.dim = dim as u8;
    g.count = d.count;
    g.stride = stride;
    g.level = inc8(f.level);
    g.pidx = inc8(f.pidx);
    g.index = 0;
    g.shown = 0;
    g.run_end = 0;
    g.flags = vertical_elems(st, r, f.aux, dim as u64);
    g.phase = A_OPEN;
    if (dim as u64) + 1 == f.aux && f.ck != CK_NONE && (f.size == 1 || f.size == 2 || f.size == 4) {
        let s = string_frame(st, g, NO_REF, d.count, r);
        return go(push_frame(st, s)?);
    }
    go(push_frame(st, g)?)
}

/// The state with the top frame's index pointing at element `f.index`
/// (for a handle of the element being elided).
fn with_index(st: State, f: Frame) -> State {
    set_top(st, f)
}

/// Scans for a run of elements equal to element `f.index`; `run_end` is
/// the next one to compare.
fn array_run(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.flags & F_REP == 0 {
        let at = match elem_loc(f.at, f.index, f.stride) {
            Some(l) => l,
            None => return give_up(st, out, b"<unsupported:size>"),
        };
        return match fetch(ctx, st, at, f.size) {
            Fetched::Ready(raw) => {
                let mut s = st;
                s.rep = raw;
                let mut g = f;
                g.flags |= F_REP;
                go(set_top(s, g))
            }
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => run_found(ctx, st, f, add_sat(f.index, 1), out),
        };
    }
    let (j, ask, need) = run_scan(ctx, st, f);
    if need {
        let mut g = f;
        g.run_end = j;
        return need_mem(set_top(st, g), ask);
    }
    run_found(ctx, st, f, j, out)
}

/// Compares elements from `f.run_end` with `State::rep` while they are at
/// hand: the first index that differs (or the scan bound), and whether
/// memory must be asked for first (at the returned address).
fn run_scan(ctx: Ctx<'_>, st: State, f: Frame) -> (u64, u64, bool) {
    let limit = if sub_sat(f.count, f.index) > MAX_RUN {
        add_sat(f.index, MAX_RUN)
    } else {
        f.count
    };
    let mut j = f.run_end;
    while j < limit {
        let at = match elem_loc(f.at, j, f.stride) {
            Some(l) => l,
            None => return (j, 0, false),
        };
        match fetch(ctx, st, at, f.size) {
            Fetched::Ready(raw) => {
                if !same_raw(raw, st.rep) {
                    return (j, 0, false);
                }
            }
            Fetched::Ask(a) => return (j, a, true),
            Fetched::Bad => return (j, 0, false),
        }
        j += 1;
    }
    (j, 0, false)
}

/// Elements `f.index .. end` are equal: show one with `<repeats N times>`
/// if the run is long enough, else show them one by one.
fn run_found(
    ctx: Ctx<'_>,
    st: State,
    f: Frame,
    end: u64,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let n = sub_sat(end, f.index);
    let mut g = f;
    g.flags &= !F_REP;
    if n >= st.cfg.repeats as u64 {
        g.phase = A_REPEAT;
        g.run_end = n;
        return array_push(ctx, set_top(st, g), g, st.cfg.repeats as u64, out);
    }
    g.phase = A_NEXT;
    g.run_end = end;
    array_push(ctx, set_top(st, g), g, 1, out)
}

/// After the first element of a run: ` <repeats N times>`.
fn array_repeat(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let n = f.run_end;
    let t = push_str(push_u64(tok_of(b" <repeats "), n), b" times>");
    let s = emit_tok(st, out, t)?;
    let mut g = f;
    g.phase = A_NEXT;
    g.index = add_sat(f.index, if n > 0 { n - 1 } else { 0 });
    g.run_end = g.index;
    go(set_top(s, g))
}

// Strings

fn str_step(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match f.phase {
        T_OPEN => str_open(ctx, st, f, out),
        T_BODY => str_body(ctx, st, f, out),
        T_CLOSE => str_close(st, f, out),
        _ => go(pop(st)),
    }
}

/// Location of character `i`.
fn char_loc(f: Frame, i: u64) -> Option<Loc> {
    elem_loc(f.at, i, f.size)
}

fn str_open(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.flags & F_CSTR == 0 && f.level >= st.cfg.max_depth {
        return elide_depth(st, out, f.ty, f.at);
    }
    let r = resume_start(st, f.pidx);
    let start = if r < f.count { r } else { f.count };
    if start >= f.count {
        return str_begin(st, f, start, out);
    }
    match char_loc(f, start) {
        Some(at) => match fetch(ctx, st, at, f.size) {
            Fetched::Ready(_) => str_begin(st, f, start, out),
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => unreadable(st, out, at),
        },
        None => give_up(st, out, b"<unsupported:size>"),
    }
}

fn str_begin(st: State, f: Frame, start: u64, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_dots_if(st, out, start > 0)?;
    let s1 = emit_tok(
        s,
        out,
        push(crate::scalar::push_char_prefix(EMPTY_TOK, f.ck), b'"'),
    )?;
    let mut g = f;
    g.index = start;
    let room = sub_sat(f.count, start);
    g.run_end = if room > st.cfg.max_string as u64 {
        start + st.cfg.max_string as u64
    } else {
        f.count
    };
    g.aux = 0;
    g.phase = T_BODY;
    go(set_top(s1, g))
}

fn str_body(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.index >= f.run_end {
        return str_close(st, f, out);
    }
    match char_loc(f, f.index) {
        Some(at) => match fetch(ctx, st, at, f.size) {
            Fetched::Ready(raw) => str_char(st, f, le(raw, 0, f.size as usize), out),
            Fetched::Ask(a) => need_mem(st, a),
            Fetched::Bad => str_unreadable(st, f, at, out),
        },
        None => str_close(st, f, out),
    }
}

/// One character: NULs are held back (trailing ones are not shown), and
/// end a C string.
fn str_char(st: State, f: Frame, c: u64, out: &mut [u8]) -> Result<Outcome, Error> {
    let mut g = f;
    g.index = add_sat(f.index, 1);
    if c == 0 {
        if f.flags & F_CSTR != 0 {
            g.flags |= F_NUL;
            return str_close(st, g, out);
        }
        g.aux = add_sat(f.aux, 1);
        return go(set_top(st, g));
    }
    let s = put_nuls(st, f.aux, out)?;
    let s1 = emit_tok(s, out, crate::scalar::push_escaped(EMPTY_TOK, c, b'"'))?;
    g.aux = 0;
    go(set_top(s1, g))
}

/// Writes `n` held-back NULs as `\000`.
fn put_nuls(st: State, n: u64, out: &mut [u8]) -> Result<State, Error> {
    let mut s = st;
    let mut i: u64 = 0;
    while i < n {
        s = emit(s, out, b"\\000")?;
        i += 1;
    }
    Ok(s)
}

fn str_unreadable(st: State, f: Frame, at: Loc, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = put_nuls(st, f.aux, out)?;
    let s1 = emit(s, out, b"\"")?;
    unreadable(s1, out, at)
}

/// Closes a string: the quote, then what was not shown.
fn str_close(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let cut = array_cut(f);
    let s = if cut { put_nuls(st, f.aux, out)? } else { st };
    let s1 = emit(s, out, b"\"")?;
    if cut {
        let t = push_tail_handle(
            push(push_u64(tok_of(b"...+"), sub_sat(f.count, f.index)), b'#'),
            set_top(s1, f),
        );
        return finish_with(elision(s1), out, t);
    }
    if f.flags & F_CSTR != 0 && f.flags & F_NUL == 0 {
        return cstr_cut(s1, f, out);
    }
    go(pop(s1))
}

/// True if a character array stopped before its end.
fn array_cut(f: Frame) -> bool {
    f.flags & F_CSTR == 0 && f.index < f.count
}

/// `...#str@0xaddr` after a C string cut at `max_string`.
fn cstr_cut(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match char_loc(f, f.index) {
        Some(at) => {
            let t = push_hex(tok_of(b"...#str@"), at.addr);
            finish_with(elision(st), out, t)
        }
        None => go(pop(st)),
    }
}

// ---------------------------------------------------------------------------
// K_PROBE

/// A probe of type `r`.
pub(crate) fn probe_frame(r: Ref, flags: u32) -> Frame {
    let mut p = NO_FRAME;
    p.kind = K_PROBE;
    p.ty = r;
    p.flags = flags;
    p.aux = 1;
    p
}

fn probe_step(ctx: Ctx<'_>, st: State, f: Frame) -> Result<Outcome, Error> {
    match locate(ctx, f.ty) {
        Located::Here(off) => probe_die(ctx, st, f, off),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => {
            let mut s = pop(st);
            s.res = NO_PROBED;
            go(s)
        }
    }
}

fn probe_die(ctx: Ctx<'_>, st: State, f: Frame, off: usize) -> Result<Outcome, Error> {
    let t = attrs_at(ctx, off)?;
    if follows(t) {
        return probe_follow(ctx, st, f, t);
    }
    if t.tag == DW_TAG_array_type && f.flags & F_SIZE != 0 && !byte_size(t).is_some() {
        return probe_array(ctx, st, f, t, off);
    }
    probe_done(ctx, st, f, t)
}

fn probe_follow(ctx: Ctx<'_>, st: State, f: Frame, t: Attrs) -> Result<Outcome, Error> {
    if f.hops >= MAX_HOPS {
        let mut s = pop(st);
        s.res = NO_PROBED;
        return go(s);
    }
    let mut g = f;
    g.ty = follow_ref(ctx, t)?;
    g.hops = f.hops + 1;
    g.ck = char_hint(ctx, t, f.ck)?;
    go(set_top(st, g))
}

/// What a probe records of a concrete type DIE (`hint`: the character kind
/// of a typedef on the way).
fn probed(ctx: Ctx<'_>, t: Attrs, hint: u8) -> Result<Probed, Error> {
    let name = name_of(ctx, t)?;
    let size = match byte_size(t) {
        Some(s) => Some(s),
        None => pointer_size(ctx, t.tag),
    };
    let enc = if t.encoding <= 0xff {
        t.encoding as u8
    } else {
        0
    };
    Ok(Probed {
        found: true,
        tag: t.tag,
        enc,
        ck: if t.tag == DW_TAG_base_type {
            hinted_kind(hint, enc, size.unwrap_or(0), name)
        } else {
            CK_NONE
        },
        size: size.unwrap_or(0),
        has_size: size.is_some(),
    })
}

/// The size of pointer-like types without `DW_AT_byte_size`.
fn pointer_size(ctx: Ctx<'_>, tag: u64) -> Option<u64> {
    match tag {
        DW_TAG_pointer_type | DW_TAG_reference_type | DW_TAG_rvalue_reference_type => {
            Some(ctx.unit.header.address_size as u64)
        }
        _ => None,
    }
}

/// An array without a byte size: multiply by its element count and go on
/// with the element type.
fn probe_array(ctx: Ctx<'_>, st: State, f: Frame, t: Attrs, off: usize) -> Result<Outcome, Error> {
    let d = dims(ctx, off, 0)?;
    if d.status != DIM_OK || !t.has_ty || f.hops >= MAX_HOPS {
        let mut s = pop(st);
        s.res = NO_PROBED;
        return go(s);
    }
    let mut s = st;
    let mut g = f;
    if f.flags & F_FIRST == 0 {
        let mut p = probed(ctx, t, f.ck)?;
        p.has_size = false;
        s.res = p;
        g.flags |= F_FIRST;
    }
    g.aux = match f.aux.checked_mul(d.total) {
        Some(x) => x,
        None => u64::MAX,
    };
    g.ty = ref_of(ctx, t.ty)?;
    g.hops = f.hops + 1;
    go(set_top(s, g))
}

fn probe_done(ctx: Ctx<'_>, st: State, f: Frame, t: Attrs) -> Result<Outcome, Error> {
    let p = probed(ctx, t, f.ck)?;
    let total = p.size.checked_mul(f.aux);
    let mut s = pop(st);
    if f.flags & F_FIRST != 0 {
        s.res.size = total.unwrap_or(0);
        s.res.has_size = p.has_size && total.is_some();
    } else {
        s.res = p;
        s.res.size = total.unwrap_or(0);
        s.res.has_size = p.has_size && total.is_some();
    }
    go(s)
}
