//! C++ standard-library types (`Config::containers`): a structure or class
//! that ldb-cxx recognises is rendered through its view, as gdb's
//! libstdc++ pretty printers show it, by a `K_CXX` frame.
//!
//! The view's reads are served from the state's memory window and the
//! caller's direct bytes, through the same `Request::Memory` as every other
//! read, so the caller does nothing new. Text goes through `out::put` as
//! everywhere else, under the same budget.
//!
//! * Contiguous kinds (vector, span, string, string_view, array) write
//!   their summary (`std::vector of length 3, capacity 4 = `) and become an
//!   ordinary `K_ARRAY` or `K_STR` frame over the elements (`{1, 2, 3}`,
//!   `"hi"`), with its element limits, repeats, string limits and handles.
//! * Node kinds (list, forward_list, deque, the maps and sets, the
//!   unordered ones, `vector<bool>`) and tuples are aggregates of their own
//!   (`F_SEQ`): one element per child of the view, a resume path position
//!   per element (two per element for the maps: the key, then the value),
//!   `...+N#H` after `max_elements` with a handle that resumes at the next
//!   element, `<corrupt:..>` where the view stops on corruption.
//! * Single-value kinds (unique_ptr, shared_ptr, weak_ptr, atomic,
//!   optional, variant, function) write their summary and at most one value.
//!
//! A container whose fields are inconsistent is shown as
//! `std::vector <corrupt:order> = ` followed by its members (`F_RAW`).
//!
//! `K_CXX` frame fields: `tag` the kind, `ty` and `at` the object, `elem`
//! the element type (the value type of optional and atomic, the `_M_elems`
//! array of std::array), `dim` the slot (`State::cx`, by nesting level),
//! `size`/`ck`/`bit_off` the probed element size, character kind and tag,
//! `count` the stored size, `index` the path position, `shown` the elements
//! shown, `aux` the element being shown (map value, `vector<bool>` byte),
//! `run_end` its bit, `cur`/`stride` a tuple's `_Tuple_impl` and its
//! offset (`stride` is the `_M_elems` offset for std::array), `enc` the
//! closing text.

use crate::consts::*;
use crate::out::*;
use crate::render::*;
use crate::scalar::le;
use crate::ty::*;
use crate::{Ctx, Error, Loc, Outcome};
use ldb_cxx::consts as x;
use ldb_cxx::recog::{is_map, Shape, NO_SHAPE};
use ldb_cxx::view::{Event, Got, View, NO_VIEW, ST_ENGAGED, ST_EXPIRED, ST_NULL, ST_VALUELESS};
use ldb_cxx::Dies;
use ldb_dwarf::consts::*;

/// What a `K_CXX` frame keeps besides its frame: the view, and the types and
/// offsets of a map element's key and value.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slot {
    pub view: View,
    pub key: Ref,
    pub mapped: Ref,
    pub key_off: u64,
    pub mapped_off: u64,
    /// The template argument of the summary (`std::unique_ptr<T>`).
    pub name: Ref,
}

pub(crate) const NO_SLOT: Slot = Slot {
    view: NO_VIEW,
    key: NO_REF,
    mapped: NO_REF,
    key_off: 0,
    mapped_off: 0,
    name: NO_REF,
};

// Phases.
const C_PROBE: u8 = 0;
const C_INIT: u8 = 1;
const C_SUM: u8 = 2;
const C_NAME: u8 = 3;
const C_NEXT: u8 = 4;
const C_KEYED: u8 = 5;
const C_BIT: u8 = 6;
const C_TUPLE: u8 = 7;
const C_CLOSE: u8 = 8;
const C_SECOND: u8 = 9;

// `K_CXX` flags (above those of `render`).
/// The view gave a stored size (`count`).
const F_LEN: u32 = 0x20000;
/// Resuming inside the value of a map element: its key takes no resume
/// position.
const F_VALRES: u32 = 0x40000;

/// `enc`: the closing text of a single value.
const CLOSE_BRACE: u8 = 0;
const CLOSE_SPACED: u8 = 1;

/// View steps per renderer step.
const DRIVE: u32 = 256;

/// True if a `DW_FORM_ref_addr` of a unit of section `src` points into
/// that section (not for DWARF 4 `.debug_types`, whose point into
/// `.debug_info`).
fn refs_local(src: u8) -> bool {
    src != SRC_TYPES
}

/// The unit of `ctx` for ldb-cxx.
fn dies(ctx: Ctx<'_>) -> Dies<'_> {
    Dies {
        unit: ctx.unit,
        str: ctx.str,
        line_str: ctx.line_str,
        str_offsets: ctx.str_offsets,
        sup_str: ctx.sup_str,
        str_offsets_base: ctx.str_offsets_base,
        addr_refs_local: refs_local(ctx.src),
    }
}

/// An ldb-cxx result as a rendering error.
fn cx<T>(r: Result<T, ldb_cxx::Error>) -> Result<T, Error> {
    match r {
        Ok(v) => Ok(v),
        Err(_) => Err(Error::BadDwarf),
    }
}

fn kind_of(f: Frame) -> u8 {
    f.tag as u8
}

fn slot_of(f: Frame) -> usize {
    f.dim as usize
}

/// The state with the view of slot `k` replaced.
fn keep(st: State, k: usize, w: View) -> State {
    let mut s = st;
    if k < MAX_PATH {
        s.cx[k].view = w;
    }
    s
}

fn slot(st: State, f: Frame) -> Slot {
    let k = slot_of(f);
    if k < MAX_PATH {
        st.cx[k]
    } else {
        NO_SLOT
    }
}

/// True for the kinds whose view needs the object's own address (the end
/// of their node walk is a node inside the object).
fn needs_address(kind: u8) -> bool {
    kind == x::KIND_LIST || ldb_cxx::recog::is_tree(kind)
}

/// True for the kinds whose elements form a level of a resume path.
fn is_seq(kind: u8) -> bool {
    kind == x::KIND_VECBOOL
        || kind == x::KIND_LIST
        || kind == x::KIND_FLIST
        || kind == x::KIND_DEQUE
        || kind == x::KIND_TUPLE
        || kind == x::KIND_PAIR
        || ldb_cxx::recog::is_tree(kind)
        || ldb_cxx::recog::is_hash(kind)
}

/// True for the kinds whose view needs the element size.
fn needs_size(kind: u8) -> bool {
    kind == x::KIND_VECTOR
        || kind == x::KIND_SPAN
        || kind == x::KIND_DEQUE
        || kind == x::KIND_STRING
        || kind == x::KIND_STRVIEW
}

fn seq_flag(kind: u8) -> u32 {
    if is_seq(kind) {
        F_SEQ
    } else {
        0
    }
}

/// The shape of the structure entry at `off` for the value frame `f`
/// (`KIND_NONE` if it is not a type ldb-cxx recognises, or cannot be shown
/// through a view where it is).
pub(crate) fn recognize(ctx: Ctx<'_>, f: Frame, off: usize) -> Shape {
    if f.level as usize >= MAX_PATH {
        return NO_SHAPE;
    }
    let sh = match ldb_cxx::recognize(dies(ctx), off) {
        Ok(s) => s,
        Err(_) => return NO_SHAPE,
    };
    if f.at.direct && needs_address(sh.kind) {
        return NO_SHAPE;
    }
    sh
}

/// The reference a type attribute value makes, if there is one.
fn opt_ref(ctx: Ctx<'_>, has: bool, v: ldb_dwarf::AttrValue) -> Result<Ref, Error> {
    if !has {
        return Ok(NO_REF);
    }
    ref_of(ctx, v)
}

/// Turns the value frame `f` of the type entry `r` into a `K_CXX` frame
/// for shape `sh`.
pub(crate) fn begin(ctx: Ctx<'_>, st: State, f: Frame, r: Ref, sh: Shape) -> Result<Outcome, Error> {
    let k = f.level as usize;
    if k >= MAX_PATH {
        return raw(st, f);
    }
    let elem = opt_ref(ctx, sh.has_elem, sh.elem)?;
    let key = opt_ref(ctx, sh.has_key, sh.key)?;
    let mapped = opt_ref(ctx, sh.has_mapped, sh.mapped)?;
    let name = opt_ref(ctx, sh.has_name, sh.name)?;
    let mut g = f;
    g.kind = K_CXX;
    g.phase = C_PROBE;
    g.ty = r;
    g.tag = sh.kind as u64;
    g.elem = elem;
    g.dim = k as u8;
    g.flags = aggregate_flags(st, f.at, true) | seq_flag(sh.kind);
    g.index = 0;
    g.shown = 0;
    g.count = 0;
    g.aux = 0;
    g.cur = sh.die;
    g.stride = sh.lay.c[0];
    let mut s = st;
    s.cx[k] = Slot {
        view: ldb_cxx::view::new(sh.kind, sh.lay, f.at.addr, f.at.direct, 0, 0),
        key,
        mapped,
        key_off: sh.lay.c[5],
        mapped_off: sh.lay.c[6],
        name,
    };
    go(set_top(s, g))
}

/// The value frame `f` again, its members shown (`F_RAW`).
fn raw(st: State, f: Frame) -> Result<Outcome, Error> {
    let mut g = NO_FRAME;
    g.kind = K_VAL;
    g.phase = V_RESOLVE;
    g.ty = f.ty;
    g.at = f.at;
    g.level = f.level;
    g.pidx = f.pidx;
    g.flags = F_RAW;
    go(set_top(st, g))
}

pub(crate) fn cxx_step(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    match f.phase {
        C_PROBE => c_probe(st, f),
        C_INIT => c_init(st, f),
        C_SUM => c_sum(ctx, st, f, out),
        C_NAME => c_name(st, f, out),
        C_NEXT => c_next(ctx, st, f, out),
        C_KEYED => c_keyed(st, f, out),
        C_BIT => c_bit(ctx, st, f, out),
        C_TUPLE => c_tuple(ctx, st, f, out),
        C_CLOSE => c_close(st, f, out),
        C_SECOND => c_second(st, f, out),
        _ => go(pop(st)),
    }
}

/// Closes the top `K_CXX` frame with `mark` after a failure.
pub(crate) fn recover_cxx(st: State, f: Frame, out: &mut [u8], mark: &[u8]) -> Result<State, Error> {
    if f.flags & F_OPEN == 0 {
        let s = emit(st, out, mark)?;
        let s1 = emit_if(s, out, f.phase == C_CLOSE, b"}")?;
        return Ok(pop(s1));
    }
    let s = separator(st, f, out)?;
    let s1 = emit(s, out, mark)?;
    let mut g = f;
    g.flags |= F_SEP;
    let s2 = close_line(s1, g, out)?;
    let s3 = emit(s2, out, b"}")?;
    Ok(pop(s3))
}

// ---------------------------------------------------------------------------
// Driving the view

/// How far the view got in one renderer step.
enum Drive {
    /// An event other than a read.
    Ev(View, Event),
    /// A read that needs memory at this address.
    Ask(View, u64),
    /// Still reading after `DRIVE` steps.
    Busy(View),
}

/// Steps the view, answering its reads from the window and the direct
/// bytes.
fn drive(ctx: Ctx<'_>, st: State, v0: View) -> Drive {
    let mut vw = v0;
    let mut got = Got::Nothing;
    let mut i: u32 = 0;
    while i < DRIVE {
        let (w, e) = ldb_cxx::view::step(vw, got);
        match e {
            Event::Read { addr, size, direct } => match fetch(ctx, st, Loc { direct, addr }, size as u64) {
                Fetched::Ready(r) => {
                    vw = w;
                    got = Got::Value(le(r, 0, size as usize));
                }
                Fetched::Ask(a) => return Drive::Ask(w, a),
                Fetched::Bad => {
                    vw = w;
                    got = Got::Unreadable;
                }
            },
            other => return Drive::Ev(w, other),
        }
        i += 1;
    }
    Drive::Busy(vw)
}

/// Probes the element type if the view needs its size.
fn c_probe(st: State, f: Frame) -> Result<Outcome, Error> {
    let mut g = f;
    g.phase = C_INIT;
    let mut s = st;
    s.res = NO_PROBED;
    if !needs_size(kind_of(f)) || f.elem.kind == RK_NONE {
        return go(set_top(s, g));
    }
    go(push_frame(set_top(s, g), probe_frame(f.elem, F_SIZE))?)
}

/// The first element to show when resuming (a path position).
fn resume_pos(st: State, f: Frame) -> u64 {
    if f.flags & F_SEQ == 0 || kind_of(f) == x::KIND_TUPLE {
        return 0;
    }
    resume_start(st, f.pidx)
}

/// Starts the view with the probed element size and the resume position.
fn c_init(st: State, f: Frame) -> Result<Outcome, Error> {
    let r = st.res;
    let es = if r.found && r.has_size { r.size } else { 0 };
    let p = resume_pos(st, f);
    let map = keyed(kind_of(f));
    let k = slot_of(f);
    let mut s = st;
    if k < MAX_PATH {
        s.cx[k].view.esize = es;
        s.cx[k].view.skip = if map { p / 2 } else { p };
    }
    let mut g = f;
    g.size = es;
    g.ck = if r.found { r.ck } else { CK_NONE };
    g.bit_off = if r.found { r.tag } else { 0 };
    g.index = if map { p / 2 * 2 } else { p };
    if map && p % 2 == 1 {
        g.flags |= F_VALRES;
    }
    g.phase = C_SUM;
    go(set_top(s, g))
}

/// Reads the fields up to the summary, then writes it.
fn c_sum(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let k = slot_of(f);
    let sl = slot(st, f);
    if k >= MAX_PATH {
        return raw(st, f);
    }
    match drive(ctx, st, sl.view) {
        Drive::Ask(w, a) => need_mem(keep(st, k, w), a),
        Drive::Busy(w) => go(keep(st, k, w)),
        Drive::Ev(w, _) => summary(ctx, keep(st, k, w), f, w, out),
    }
}

fn summary(ctx: Ctx<'_>, st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    if w.problem == x::PR_UNREADABLE {
        return unreadable(st, out, f.at);
    }
    if w.problem == x::PR_ELEMENT {
        return raw(st, f);
    }
    if w.problem != x::PR_NONE {
        return corrupt(st, f, w, out);
    }
    match kind_of(f) {
        x::KIND_VECTOR | x::KIND_SPAN => sized(st, f, w, out),
        x::KIND_STRING | x::KIND_STRVIEW => string(st, f, w),
        x::KIND_ARRAY => array(st, f, w, out),
        x::KIND_UNIQUE | x::KIND_SHARED | x::KIND_WEAK | x::KIND_ATOMIC => named(st, f, out),
        x::KIND_OPTIONAL => optional(st, f, w, out),
        x::KIND_VARIANT => variant(ctx, st, f, w, out),
        x::KIND_TUPLE => tuple_open(st, f, out),
        x::KIND_FUNCTION => function(st, w, out),
        x::KIND_PAIR => pair_open(st, f, out),
        _ => seq_open(st, f, w, out),
    }
}

/// `std::vector <corrupt:order> = ` and the members.
fn corrupt(st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_tok(problem(st), out, kind_tok(kind_of(f)))?;
    let s1 = emit(s, out, b" ")?;
    let s2 = emit_tok(s1, out, corrupt_tok(w.problem, w.problem_at))?;
    let s3 = emit(s2, out, b" = ")?;
    raw(s3, f)
}

/// The text of a corruption marker.
fn corrupt_tok(what: u8, at: u64) -> Tok {
    let t = tok_of(b"<corrupt:");
    let t1 = match what {
        x::PR_ORDER => push_str(t, b"order"),
        x::PR_ALIGN => push_str(t, b"align"),
        x::PR_CAPACITY => push_str(t, b"capacity"),
        x::PR_NULL => push_str(t, b"null"),
        x::PR_REFCOUNT => push_str(t, b"refcount"),
        x::PR_INDEX => push_u64(push_str(t, b"index "), at),
        x::PR_FLAG => push_str(t, b"flag"),
        x::PR_LINK => push_hex(push_str(t, b"link@"), at),
        x::PR_SIZE => push_str(t, b"size"),
        x::PR_CYCLE => push_hex(push_str(t, b"cycle@"), at),
        x::PR_DEPTH => push_str(t, b"depth"),
        x::PR_LIMIT => push_str(t, b"limit"),
        x::PR_LENGTH => push_str(t, b"length"),
        _ => push(t, b'?'),
    };
    push(t1, b'>')
}

/// The name of a kind as gdb shows it.
fn kind_tok(kind: u8) -> Tok {
    match kind {
        x::KIND_VECTOR => tok_of(b"std::vector"),
        x::KIND_VECBOOL => tok_of(b"std::vector<bool>"),
        x::KIND_STRING => tok_of(b"std::basic_string"),
        x::KIND_STRVIEW => tok_of(b"std::basic_string_view"),
        x::KIND_ARRAY => tok_of(b"std::array"),
        x::KIND_SPAN => tok_of(b"std::span"),
        x::KIND_LIST => tok_of(b"std::list"),
        x::KIND_FLIST => tok_of(b"std::forward_list"),
        x::KIND_DEQUE => tok_of(b"std::deque"),
        x::KIND_MAP => tok_of(b"std::map"),
        x::KIND_MULTIMAP => tok_of(b"std::multimap"),
        x::KIND_SET => tok_of(b"std::set"),
        x::KIND_MULTISET => tok_of(b"std::multiset"),
        x::KIND_UMAP => tok_of(b"std::unordered_map"),
        x::KIND_UMULTIMAP => tok_of(b"std::unordered_multimap"),
        x::KIND_USET => tok_of(b"std::unordered_set"),
        x::KIND_UMULTISET => tok_of(b"std::unordered_multiset"),
        x::KIND_UNIQUE => tok_of(b"std::unique_ptr"),
        x::KIND_SHARED => tok_of(b"std::shared_ptr"),
        x::KIND_WEAK => tok_of(b"std::weak_ptr"),
        x::KIND_OPTIONAL => tok_of(b"std::optional"),
        x::KIND_TUPLE => tok_of(b"std::tuple"),
        x::KIND_VARIANT => tok_of(b"std::variant"),
        x::KIND_FUNCTION => tok_of(b"std::function"),
        x::KIND_ATOMIC => tok_of(b"std::atomic"),
        x::KIND_PAIR => tok_of(b"std::pair"),
        _ => tok_of(b"std::?"),
    }
}

// ---------------------------------------------------------------------------
// Contiguous kinds

/// `F_VERT` for elements of tag `tag` in structured mode.
fn vert_for(st: State, tag: u64) -> u32 {
    if st.cfg.structured && (is_record(tag) || tag == DW_TAG_array_type) {
        F_VERT
    } else {
        0
    }
}

/// An array frame over `n` elements at `ptr` (of the probed element type
/// of `f`), at the container's level and path index.
fn array_of(st: State, f: Frame, ptr: u64, n: u64) -> Frame {
    let mut g = NO_FRAME;
    g.kind = K_ARRAY;
    g.phase = A_OPEN;
    g.at = Loc::memory(ptr);
    g.elem = f.elem;
    g.count = n;
    g.size = f.size;
    g.stride = f.size;
    g.aux = 1;
    g.dim = 0;
    g.ck = f.ck;
    g.tag = f.bit_off;
    g.level = f.level;
    g.pidx = f.pidx;
    g.flags = vert_for(st, f.bit_off);
    g
}

/// vector and span: the summary, then the elements as an array.
fn sized(st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    let t = if kind_of(f) == x::KIND_SPAN {
        push_u64(tok_of(b"std::span of length "), w.len)
    } else {
        push_u64(
            push_str(push_u64(tok_of(b"std::vector of length "), w.len), b", capacity "),
            w.cap,
        )
    };
    let s = emit_tok(st, out, t)?;
    if w.len == 0 {
        return go(pop(s));
    }
    let s1 = emit(s, out, b" = ")?;
    go(set_top(s1, array_of(st, f, w.ptr, w.len)))
}

/// string and string_view: the characters (an array if the character type
/// is not one).
fn string(st: State, f: Frame, w: View) -> Result<Outcome, Error> {
    if f.ck == CK_NONE || !(f.size == 1 || f.size == 2 || f.size == 4) {
        return go(set_top(st, array_of(st, f, w.ptr, w.len)));
    }
    let mut g = NO_FRAME;
    g.kind = K_STR;
    g.phase = T_OPEN;
    g.at = Loc::memory(w.ptr);
    g.size = f.size;
    g.ck = f.ck;
    g.count = w.len;
    g.level = f.level;
    g.pidx = f.pidx;
    go(set_top(st, g))
}

/// std::array: the summary, then `_M_elems` as the array it is.
fn array(st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_tok(st, out, push_u64(tok_of(b"std::array of length "), w.len))?;
    if w.len == 0 || f.elem.kind == RK_NONE {
        return go(pop(s));
    }
    let at = match loc_plus(f.at, f.stride) {
        Some(l) => l,
        None => return go(pop(s)),
    };
    let s1 = emit(s, out, b" = ")?;
    let mut g = NO_FRAME;
    g.kind = K_VAL;
    g.phase = V_RESOLVE;
    g.ty = f.elem;
    g.at = at;
    g.level = f.level;
    g.pidx = f.pidx;
    go(set_top(s1, g))
}

// ---------------------------------------------------------------------------
// Single values

/// unique_ptr, shared_ptr, weak_ptr, atomic: `std::unique_ptr<` and the
/// type name.
fn named(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_tok(st, out, kind_tok(kind_of(f)))?;
    let nm = slot(st, f).name;
    let mut g = f;
    g.phase = C_NAME;
    let s1 = set_top(s, g);
    if nm.kind == RK_NONE {
        return go(s1);
    }
    let s2 = emit(s1, out, b"<")?;
    go(crate::name::push_name(s2, nm, 0)?)
}

/// After the type name: the rest of the summary.
fn c_name(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let sl = slot(st, f);
    let w = sl.view;
    let s = emit_if(st, out, sl.name.kind != RK_NONE, b">")?;
    match kind_of(f) {
        x::KIND_ATOMIC => {
            let s1 = emit(s, out, b" = { ")?;
            value_then_close(s1, f, f.elem, loc_plus(f.at, w.lay.c[0]), CLOSE_SPACED, out)
        }
        x::KIND_UNIQUE => finish_with(s, out, get_tok(w.ptr)),
        _ => {
            let s1 = emit_tok(s, out, counts_tok(w))?;
            finish_with(s1, out, get_tok(w.ptr))
        }
    }
}

/// ` = {get() = 0x..}`.
fn get_tok(p: u64) -> Tok {
    push(push_hex(tok_of(b" = {get() = "), p), b'}')
}

/// ` (use count U, weak count W)`, ` (expired, weak count W)`, ` (empty)`.
fn counts_tok(w: View) -> Tok {
    if w.state & ST_NULL != 0 {
        return tok_of(b" (empty)");
    }
    if w.state & ST_EXPIRED != 0 {
        return push(push_u64(tok_of(b" (expired, weak count "), w.weak_count), b')');
    }
    let weak = if w.weak_count > 0 { w.weak_count - 1 } else { 0 };
    push(
        push_u64(
            push_str(push_u64(tok_of(b" (use count "), w.use_count), b", weak count "),
            weak,
        ),
        b')',
    )
}

/// Pushes the value of type `ty` at `at` (one level deeper), the frame
/// closing with `close` after it.
fn value_then_close(
    st: State,
    f: Frame,
    ty: Ref,
    at: Option<Loc>,
    close: u8,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let mut g = f;
    g.phase = C_CLOSE;
    g.enc = close;
    let s = set_top(st, g);
    match at {
        Some(l) => {
            let mut e = NO_FRAME;
            e.kind = K_VAL;
            e.phase = V_RESOLVE;
            e.ty = ty;
            e.at = l;
            e.level = inc8(f.level);
            e.pidx = f.pidx;
            go(push_frame(s, e)?)
        }
        None => go(emit(problem(s), out, b"<unsupported:size>")?),
    }
}

fn c_close(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = emit_if(st, out, f.enc == CLOSE_SPACED, b" ")?;
    let s1 = emit(s, out, b"}")?;
    go(pop(s1))
}

fn optional(st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    if w.state & ST_ENGAGED == 0 {
        return finish_with(st, out, tok_of(b"std::optional [no contained value]"));
    }
    let s = emit(st, out, b"std::optional = {[contained value] = ")?;
    value_then_close(s, f, f.elem, loc_plus(f.at, w.lay.c[0]), CLOSE_BRACE, out)
}

fn variant(ctx: Ctx<'_>, st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    if w.state & ST_VALUELESS != 0 {
        return finish_with(st, out, tok_of(b"std::variant [no contained value]"));
    }
    match locate(ctx, f.ty) {
        Located::Here(_) => variant_here(ctx, st, f, w, out),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => Err(Error::BadDwarf),
    }
}

/// The active alternative, found in the variant's unit.
fn variant_here(ctx: Ctx<'_>, st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    let e = cx(ldb_cxx::recog::variant_alt(dies(ctx), f.cur, w.alt))?;
    if !e.found {
        return raw(st, f);
    }
    let ty = ref_of(ctx, e.ty)?;
    let off = match w.lay.c[0].checked_add(e.off) {
        Some(o) => o,
        None => return raw(st, f),
    };
    let t = push_str(push_u64(tok_of(b"std::variant [index "), w.alt), b"] = {");
    let s = emit_tok(st, out, t)?;
    value_then_close(s, f, ty, loc_plus(f.at, off), CLOSE_BRACE, out)
}

fn function(st: State, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    if w.state & ST_NULL != 0 {
        return finish_with(st, out, tok_of(b"std::function [empty]"));
    }
    finish_with(
        st,
        out,
        push(push_hex(tok_of(b"std::function = {target = "), w.ptr), b'}'),
    )
}

// ---------------------------------------------------------------------------
// Node kinds and tuples

/// ` with N elements` (or `1 element`).
fn with_elements(t: Tok, n: u64) -> Tok {
    let t1 = push_u64(push_str(t, b" with "), n);
    if n == 1 {
        push_str(t1, b" element")
    } else {
        push_str(t1, b" elements")
    }
}

fn seq_tok(kind: u8, w: View) -> Tok {
    match kind {
        x::KIND_VECBOOL => push_u64(
            push_str(
                push_u64(tok_of(b"std::vector<bool> of length "), w.len),
                b", capacity ",
            ),
            w.cap,
        ),
        x::KIND_FLIST => tok_of(b"std::forward_list"),
        _ => with_elements(kind_tok(kind), w.len),
    }
}

/// The summary of a node kind; the elements follow.
fn seq_open(st: State, f: Frame, w: View, out: &mut [u8]) -> Result<Outcome, Error> {
    if kind_of(f) == x::KIND_FLIST && w.f[0] == 0 {
        return finish_with(st, out, tok_of(b"empty std::forward_list"));
    }
    let s = emit_tok(st, out, seq_tok(kind_of(f), w))?;
    let mut g = f;
    g.phase = C_NEXT;
    g.count = w.len;
    if w.has_len {
        g.flags |= F_LEN;
    }
    go(set_top(s, g))
}

/// ` = {` (and `...` when resuming) before the first element.
fn open_once(st: State, f: Frame, out: &mut [u8]) -> Result<State, Error> {
    if f.flags & F_OPEN != 0 {
        return Ok(st);
    }
    let s = emit(st, out, b" = {")?;
    emit_dots_if(s, out, f.index > 0)
}

/// `f` after `open_once`.
fn opened(f: Frame) -> Frame {
    let mut g = f;
    g.flags |= F_OPEN;
    if f.index > 0 {
        g.flags |= F_SEP;
    }
    g
}

/// A value frame for an element of `f`.
fn item_frame(f: Frame, ty: Ref, at: Loc, pidx: u8) -> Frame {
    let mut e = NO_FRAME;
    e.kind = K_VAL;
    e.phase = V_RESOLVE;
    e.ty = ty;
    e.at = at;
    e.level = inc8(f.level);
    e.pidx = pidx;
    e
}

/// The next element of a node kind. The view is asked first, so that a
/// container of exactly `max_elements` elements is not shown as cut, and
/// corruption right after the last element shown is still reported.
fn c_next(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let k = slot_of(f);
    let sl = slot(st, f);
    match drive(ctx, st, sl.view) {
        Drive::Ask(w, a) => need_mem(keep(st, k, w), a),
        Drive::Busy(w) => go(keep(st, k, w)),
        Drive::Ev(w, ev) => seq_event(keep(st, k, w), f, ev, out),
    }
}

fn seq_event(st: State, f: Frame, ev: Event, out: &mut [u8]) -> Result<Outcome, Error> {
    match ev {
        Event::Child { addr, direct, bit } => {
            if f.shown >= st.cfg.max_elements as u64 {
                return seq_limit(st, f, out);
            }
            seq_child(st, f, Loc { direct, addr }, bit, out)
        }
        Event::Bad { what, at } => seq_bad(st, f, what, at, out),
        _ => seq_close(st, f, out),
    }
}

fn seq_child(st: State, f: Frame, at: Loc, bit: u8, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = open_once(st, f, out)?;
    let g0 = opened(f);
    let s1 = separator(leave_resume_if(s, g0), g0, out)?;
    let mut g = g0;
    g.shown = add_sat(f.shown, 1);
    g.flags |= F_SEP;
    if kind_of(f) == x::KIND_VECBOOL {
        g.aux = at.addr;
        g.run_end = bit as u64;
        g.index = add_sat(f.index, 1);
        g.phase = C_BIT;
        return go(set_top(s1, g));
    }
    if is_map(kind_of(f)) {
        return map_key(s1, g, at, out);
    }
    g.index = add_sat(f.index, 1);
    go(push_frame(set_top(s1, g), item_frame(f, f.elem, at, inc8(f.pidx)))?)
}

/// `[key` of a map element; the value follows (`C_KEYED`).
fn map_key(st: State, g: Frame, at: Loc, out: &mut [u8]) -> Result<Outcome, Error> {
    let sl = slot(st, g);
    let s = emit(st, out, b"[")?;
    let kp = if g.flags & F_VALRES != 0 {
        u8::MAX
    } else {
        inc8(g.pidx)
    };
    let mut h = g;
    h.flags &= !F_VALRES;
    h.aux = at.addr;
    h.index = add_sat(g.index, 1);
    h.phase = C_KEYED;
    match loc_plus(at, sl.key_off) {
        Some(l) => go(push_frame(set_top(s, h), item_frame(h, sl.key, l, kp))?),
        None => go(set_top(problem(s), h)),
    }
}

/// `] = value` of a map element.
fn c_keyed(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let sl = slot(st, f);
    let s = emit(st, out, b"] = ")?;
    let mut g = f;
    g.index = add_sat(f.index, 1);
    g.phase = C_NEXT;
    match loc_plus(Loc::memory(f.aux), sl.mapped_off) {
        Some(l) => go(push_frame(set_top(s, g), item_frame(f, sl.mapped, l, inc8(f.pidx)))?),
        None => go(set_top(problem(s), g)),
    }
}

/// A `vector<bool>` element: bit `run_end` of the byte at `aux`.
fn c_bit(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let mut g = f;
    g.phase = C_NEXT;
    match fetch(ctx, st, Loc::memory(f.aux), 1) {
        Fetched::Ready(r) => {
            let s = emit_if(st, out, bit_set(le(r, 0, 1), f.run_end), b"true")?;
            let s1 = emit_if(s, out, !bit_set(le(r, 0, 1), f.run_end), b"false")?;
            go(set_top(s1, g))
        }
        Fetched::Ask(a) => need_mem(st, a),
        Fetched::Bad => {
            let t = push(push_hex(tok_of(b"<unreadable@"), f.aux), b'>');
            let s = emit_tok(problem(st), out, t)?;
            go(set_top(s, g))
        }
    }
}

fn bit_set(byte: u64, bit: u64) -> bool {
    bit < 8 && (byte >> (bit as u32)) & 1 == 1
}

/// The traversal stopped: the marker, then close.
fn seq_bad(st: State, f: Frame, what: u8, at: u64, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = open_once(st, f, out)?;
    let g = opened(f);
    let s1 = separator(s, g, out)?;
    let s2 = emit_tok(problem(s1), out, corrupt_tok(what, at))?;
    let mut h = g;
    h.flags |= F_SEP;
    seq_close(s2, h, out)
}

fn seq_close(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.flags & F_OPEN == 0 {
        return go(pop(st));
    }
    agg_close(st, f, out)
}

/// True for the kinds with two path positions per element (key, value).
fn keyed(kind: u8) -> bool {
    is_map(kind) || kind == x::KIND_PAIR
}

/// Elements passed so far (the path position counts two per map element).
fn passed(f: Frame) -> u64 {
    if keyed(kind_of(f)) {
        f.index / 2
    } else {
        f.index
    }
}

/// `...+N#H` (or `...#H` without a stored size) after `max_elements`
/// elements, then close.
fn seq_limit(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let s = open_once(st, f, out)?;
    let g = opened(f);
    let s1 = separator(s, g, out)?;
    let t = if f.flags & F_LEN != 0 {
        push(push_u64(tok_of(b"...+"), sub_sat(f.count, passed(f))), b'#')
    } else {
        push(push_dots(EMPTY_TOK), b'#')
    };
    let t1 = push_tail_handle(t, set_top(s1, g));
    let s2 = emit_tok(elision(s1), out, t1)?;
    let mut h = g;
    h.flags |= F_SEP;
    agg_close(s2, h, out)
}

/// `std::tuple containing`; the elements follow (`C_TUPLE`).
fn tuple_open(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.cur == 0 {
        return finish_with(st, out, tok_of(b"empty std::tuple"));
    }
    let s = emit(st, out, b"std::tuple containing")?;
    let mut g = f;
    g.phase = C_TUPLE;
    go(set_top(s, g))
}

fn c_tuple(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.cur == 0 {
        return seq_close(st, f, out);
    }
    if f.shown >= st.cfg.max_elements as u64 {
        return seq_limit(st, f, out);
    }
    match locate(ctx, f.ty) {
        Located::Here(_) => tuple_next(ctx, st, f, out),
        Located::Ask(r) => need_unit(st, r),
        Located::Nowhere => Err(Error::BadDwarf),
    }
}

/// The next tuple element: `[i] = value`.
fn tuple_next(ctx: Ctx<'_>, st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    if f.cur == 0 {
        return seq_close(st, f, out);
    }
    let e = cx(ldb_cxx::recog::tuple_elem(dies(ctx), f.cur))?;
    if !e.found {
        return Err(Error::BadDwarf);
    }
    let off = match f.stride.checked_add(e.off) {
        Some(a) => a,
        None => return Err(Error::BadDwarf),
    };
    let next = match f.stride.checked_add(e.next_off) {
        Some(b) => b,
        None => return Err(Error::BadDwarf),
    };
    let mut g = f;
    g.cur = e.next;
    g.stride = next;
    if f.shown == 0 && f.index < resume_start(st, f.pidx) {
        g.index = add_sat(f.index, 1);
        return go(set_top(st, g));
    }
    let ty = ref_of(ctx, e.ty)?;
    tuple_item(st, g, f.index, ty, loc_plus(f.at, off), out)
}

fn tuple_item(
    st: State,
    f: Frame,
    i: u64,
    ty: Ref,
    at: Option<Loc>,
    out: &mut [u8],
) -> Result<Outcome, Error> {
    let s = open_once(st, f, out)?;
    let g0 = opened(f);
    let s1 = separator(leave_resume_if(s, g0), g0, out)?;
    let s2 = emit_tok(s1, out, push_str(push(push_u64(tok_of(b"["), i), b']'), b" = "))?;
    let mut g = g0;
    g.index = add_sat(i, 1);
    g.shown = add_sat(f.shown, 1);
    g.flags |= F_SEP;
    match at {
        Some(l) => go(push_frame(set_top(s2, g), item_frame(f, ty, l, inc8(f.pidx)))?),
        None => Err(Error::BadDwarf),
    }
}

// ---------------------------------------------------------------------------
// std::pair

/// `{first = `; the first value follows, then `C_SECOND`. Two path
/// positions, as a map element: resuming inside `second` shows `first`
/// without taking the resume path.
fn pair_open(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let sl = slot(st, f);
    let s1 = emit(st, out, b"{first = ")?;
    let kp = if f.flags & F_VALRES != 0 {
        u8::MAX
    } else {
        inc8(f.pidx)
    };
    let mut g = f;
    g.flags = (f.flags & !F_VALRES) | F_OPEN;
    g.index = 1;
    g.shown = 1;
    g.phase = C_SECOND;
    match loc_plus(f.at, sl.key_off) {
        Some(l) => go(push_frame(set_top(s1, g), item_frame(f, sl.key, l, kp))?),
        None => go(set_top(problem(s1), g)),
    }
}

/// `, second = ` and the second value, then `}`.
fn c_second(st: State, f: Frame, out: &mut [u8]) -> Result<Outcome, Error> {
    let sl = slot(st, f);
    let s = emit(st, out, b", second = ")?;
    let mut g = f;
    g.index = 2;
    g.shown = 2;
    g.phase = C_CLOSE;
    g.enc = CLOSE_BRACE;
    match loc_plus(f.at, sl.mapped_off) {
        Some(l) => go(push_frame(set_top(s, g), item_frame(f, sl.mapped, l, inc8(f.pidx)))?),
        None => go(set_top(problem(s), g)),
    }
}
