//! Views: the traversal of a recognised container as a request/reply state
//! machine. The view never reads memory: `step` returns `Event::Read` and is
//! called again with the value (`Got::Value`) or `Got::Unreadable`.
//!
//! A view first reads the fields of its `Lay` and emits `Event::Summary`;
//! the summary (`len`, `cap`, `ptr`, `state`, `alt`, the reference counts)
//! is then in the view's fields, with `problem` set if the fields are
//! inconsistent (`PR_*`). Then each `step` gives the next child
//! (`Event::Child`, the address of an element), `Event::End`, or
//! `Event::Bad` when the traversal meets corruption. Contiguous kinds
//! (vector, string, span, array) and the single-value kinds have no
//! children here: the caller renders them from the summary.
//!
//! Every pointer a traversal follows is checked: nonzero, 8-aligned, at
//! least 4096 and canonical (`plausible`). Cycles are found with Brent's
//! algorithm on the sequence of nodes visited, a tree walk is bounded by
//! the height of a valid red-black tree (`MAX_WALK`), the whole traversal
//! by `MAX_VISITS` node visits, and the number of nodes is checked against
//! the stored size at both ends. Each `step` does a constant amount of
//! work, so the number of steps is bounded by those limits.
//!
//! For expressions (`v[i]`, `*p`, `o->m`), `element` and `target` say where
//! an element or a held value is once the summary has been emitted:
//! contiguous kinds by address, deque and `vector<bool>` elements by stepping
//! on to the next `Event::Child` of a view made with `skip` = the index.

use crate::consts::*;
use crate::recog::{is_hash, is_tree, Lay, NO_LAY};

/// The answer to the outstanding read.
#[derive(Debug, Clone, Copy)]
pub enum Got {
    /// No read is outstanding (or the caller has no answer yet: the read
    /// is asked again).
    Nothing,
    /// The little-endian value of the bytes read.
    Value(u64),
    Unreadable,
}

#[derive(Debug, Clone, Copy)]
pub enum Event {
    /// Read `size` (1, 2, 4 or 8) bytes at `addr`, of the caller's direct
    /// bytes if `direct`, else of target memory.
    Read { addr: u64, size: u8, direct: bool },
    /// The summary fields of the view are set.
    Summary,
    /// The next element is at `addr` (bit `bit` of the byte there, for
    /// `vector<bool>`). Its index is `index - 1`.
    Child { addr: u64, direct: bool, bit: u8 },
    /// No more elements.
    End,
    /// The traversal stopped at corruption `what` (`PR_*`) at `at`.
    Bad { what: u8, at: u64 },
}

// Summary state bits (`View::state`).
/// unique_ptr: null pointer; shared_ptr/weak_ptr: no control block;
/// function: no target.
pub const ST_NULL: u8 = 0x1;
/// optional: engaged.
pub const ST_ENGAGED: u8 = 0x2;
/// variant: valueless by exception.
pub const ST_VALUELESS: u8 = 0x4;
/// shared_ptr/weak_ptr: use count 0.
pub const ST_EXPIRED: u8 = 0x8;
/// string: the characters are in the object (small-string optimisation).
pub const ST_SSO: u8 = 0x10;

// Phases.
const V_FIELDS: u8 = 0;
const V_USE: u8 = 1;
const V_WEAK: u8 = 2;
const V_SUMMARY: u8 = 3;
const V_START: u8 = 4;
const V_INDEX: u8 = 5;
const V_DQ_NODE: u8 = 6;
const V_LINK: u8 = 7;
const V_LINK_ADV: u8 = 8;
const V_LINK_NEXT: u8 = 9;
const V_RB: u8 = 10;
const V_RB_RIGHT: u8 = 12;
const V_RB_DOWN: u8 = 13;
const V_RB_PARENT: u8 = 14;
const V_RB_UP: u8 = 15;
const V_RB_FIN: u8 = 16;
const V_END: u8 = 17;
const V_BAD: u8 = 18;
const V_RB_SUCC: u8 = 19;
const V_RB_FIRST: u8 = 20;

/// A view. Plain data, fixed size; the caller keeps it between steps.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub kind: u8,
    pub phase: u8,
    pub lay: Lay,
    /// The object: an address, or an offset in the caller's direct bytes.
    pub base: u64,
    pub direct: bool,
    /// Element size (character size for strings), from the caller; 0 if
    /// not needed or unknown.
    pub esize: u64,
    /// The fields read.
    pub f: [u64; NF],
    pub nread: usize,
    /// The outstanding read.
    pub pend: bool,
    pub pend_addr: u64,
    pub pend_size: u8,
    pub pend_direct: bool,
    /// The node whose field is being read (reported if it is unreadable).
    pub pend_node: u64,
    // Summary.
    /// Number of elements (characters for strings, the extent of arrays and
    /// spans), if `has_len`.
    pub len: u64,
    pub has_len: bool,
    /// Capacity in elements (vector, vector<bool>, string).
    pub cap: u64,
    /// The data pointer (vector, string, string_view, span, deque start),
    /// the pointer of a smart pointer, the first word of a function's
    /// functor.
    pub ptr: u64,
    /// shared_ptr/weak_ptr: the counts as stored (`_M_weak_count` includes
    /// the owners' one).
    pub use_count: u64,
    pub weak_count: u64,
    /// variant: the active alternative.
    pub alt: u64,
    /// `ST_*` bits.
    pub state: u8,
    /// Why the fields are inconsistent (`PR_*`), and where.
    pub problem: u8,
    pub problem_at: u64,
    // Traversal.
    pub cur: u64,
    pub end: u64,
    pub up: u64,
    /// Elements passed (skipped or emitted).
    pub index: u64,
    /// Elements to pass without emitting them (resuming from a handle).
    pub skip: u64,
    pub visits: u64,
    pub walk: u32,
    /// Brent's cycle finding: the node compared, the power of two and the
    /// distance travelled since it was set.
    pub tort: u64,
    pub power: u64,
    pub lam: u64,
    /// The first node visited (a loop back to it is found at once).
    pub first: u64,
    /// The link read from the current node before its element is emitted
    /// (its next node, or its right child).
    pub link: u64,
    /// deque: the map slot whose buffer pointer is cached in `buf`.
    pub slot: u64,
    pub buf: u64,
    pub has_buf: bool,
    pub bad: u8,
    pub bad_at: u64,
}

pub const NO_VIEW: View = View {
    kind: KIND_NONE,
    phase: V_END,
    lay: NO_LAY,
    base: 0,
    direct: false,
    esize: 0,
    f: [0; NF],
    nread: 0,
    pend: false,
    pend_addr: 0,
    pend_size: 0,
    pend_direct: false,
    pend_node: 0,
    len: 0,
    has_len: false,
    cap: 0,
    ptr: 0,
    use_count: 0,
    weak_count: 0,
    alt: 0,
    state: 0,
    problem: PR_NONE,
    problem_at: 0,
    cur: 0,
    end: 0,
    up: 0,
    index: 0,
    skip: 0,
    visits: 0,
    walk: 0,
    tort: 0,
    power: 1,
    lam: 0,
    first: 0,
    link: 0,
    slot: 0,
    buf: 0,
    has_buf: false,
    bad: PR_NONE,
    bad_at: 0,
};

/// A view of the object of kind `kind` and layout `lay` at `base` (an
/// offset in the caller's direct bytes if `direct`), with element size
/// `esize`, emitting children from index `skip`.
pub fn new(kind: u8, lay: Lay, base: u64, direct: bool, esize: u64, skip: u64) -> View {
    let mut v = NO_VIEW;
    v.kind = kind;
    v.lay = lay;
    v.base = base;
    v.direct = direct;
    v.esize = esize;
    v.skip = skip;
    v.phase = V_FIELDS;
    v
}

/// `x + 1`, saturating.
fn inc(x: u64) -> u64 {
    if x < u64::MAX {
        x + 1
    } else {
        x
    }
}

/// True if `p` can be the address of a node or buffer: nonzero, 8-aligned,
/// not in the first page, and canonical on x86-64.
pub fn plausible(p: u64) -> bool {
    p >= 4096 && p & 7 == 0 && (p < 0x0000_8000_0000_0000 || p >= 0xffff_8000_0000_0000)
}

/// True if `p` is a canonical x86-64 address (data of any alignment).
fn canonical(p: u64) -> bool {
    p < 0x0000_8000_0000_0000 || p >= 0xffff_8000_0000_0000
}

/// Does one step: consumes the answer to the outstanding read, if any, and
/// returns the next event.
pub fn step(v: View, got: Got) -> (View, Event) {
    if v.pend {
        return answer(v, got);
    }
    advance(v)
}

fn answer(v: View, got: Got) -> (View, Event) {
    match got {
        Got::Nothing => (
            v,
            Event::Read {
                addr: v.pend_addr,
                size: v.pend_size,
                direct: v.pend_direct,
            },
        ),
        Got::Value(x) => {
            let mut w = v;
            w.pend = false;
            on_value(w, x)
        }
        Got::Unreadable => {
            let mut w = v;
            w.pend = false;
            on_unreadable(w)
        }
    }
}

/// Asks for `size` bytes at `addr`.
fn ask(v: View, addr: u64, size: u8, direct: bool) -> (View, Event) {
    let mut w = v;
    w.pend = true;
    w.pend_addr = addr;
    w.pend_size = size;
    w.pend_direct = direct;
    w.pend_node = addr;
    (
        w,
        Event::Read {
            addr,
            size,
            direct,
        },
    )
}

/// Asks for the pointer at offset `off` of node `node`.
fn ask_node(v: View, node: u64, off: u64) -> (View, Event) {
    match node.checked_add(off) {
        Some(a) => {
            let (w, e) = ask(v, a, 8, false);
            let mut x = w;
            x.pend_node = node;
            (x, e)
        }
        None => bad(v, PR_LINK, node),
    }
}

/// Stops the traversal with problem `what` at `at`.
fn bad(v: View, what: u8, at: u64) -> (View, Event) {
    let mut w = v;
    w.phase = V_BAD;
    w.bad = what;
    w.bad_at = at;
    (w, Event::Bad { what, at })
}

fn advance(v: View) -> (View, Event) {
    match v.phase {
        V_FIELDS => next_field(v),
        V_SUMMARY => {
            let mut w = v;
            w.phase = V_START;
            (w, Event::Summary)
        }
        V_START => start_children(v),
        V_INDEX => index_child(v),
        V_LINK => link_at(v),
        V_LINK_ADV => link_advance(v),
        V_RB => rb_at(v),
        V_RB_SUCC => {
            let mut w = v;
            w.phase = V_RB_RIGHT;
            rb_right(w, v.link)
        }
        V_BAD => (
            v,
            Event::Bad {
                what: v.bad,
                at: v.bad_at,
            },
        ),
        _ => (v, Event::End),
    }
}

fn on_value(v: View, x: u64) -> (View, Event) {
    match v.phase {
        V_FIELDS => {
            let mut w = v;
            if v.nread < NF {
                w.f[v.nread] = x;
            }
            w.nread = if v.nread < NF { v.nread + 1 } else { NF };
            next_field(w)
        }
        V_USE => {
            let mut w = v;
            w.use_count = x;
            w.phase = V_WEAK;
            ask(w, w.f[1].wrapping_add(w.lay.c[1]), 4, false)
        }
        V_WEAK => {
            let mut w = v;
            w.weak_count = x;
            counts_done(w)
        }
        V_DQ_NODE => dq_buffer(v, x),
        V_LINK_NEXT => link_read(v, x),
        V_RB_FIRST => rb_read(v, x),
        _ => rb_value(v, x),
    }
}

fn on_unreadable(v: View) -> (View, Event) {
    match v.phase {
        V_FIELDS => summary_problem(v, PR_UNREADABLE, v.pend_addr),
        V_USE | V_WEAK => summary_problem(v, PR_LINK, v.f[1]),
        _ => bad(v, PR_LINK, v.pend_node),
    }
}

// ---------------------------------------------------------------------------
// Fields and summary

fn next_field(v: View) -> (View, Event) {
    if v.nread < v.lay.n && v.nread < NF {
        let k = v.nread;
        return match v.base.checked_add(v.lay.off[k]) {
            Some(a) => ask(v, a, v.lay.size[k], v.direct),
            None => summary_problem(v, PR_UNREADABLE, v.base),
        };
    }
    summarize(v)
}

/// Emits the summary with problem `what` at `at`.
fn summary_problem(v: View, what: u8, at: u64) -> (View, Event) {
    let mut w = v;
    w.problem = what;
    w.problem_at = at;
    w.phase = V_START;
    (w, Event::Summary)
}

/// Emits the summary computed from the fields.
fn summarize(v: View) -> (View, Event) {
    let w = summary(v);
    if w.kind == KIND_SHARED || w.kind == KIND_WEAK {
        return shared_counts(w);
    }
    let mut x = w;
    x.phase = V_START;
    (x, Event::Summary)
}

fn summary(v: View) -> View {
    match v.kind {
        KIND_VECTOR => sum_vector(v),
        KIND_VECBOOL => sum_vecbool(v),
        KIND_STRING => sum_string(v),
        KIND_STRVIEW => sum_strview(v),
        KIND_ARRAY => with_len(v, v.lay.c[1]),
        KIND_SPAN => sum_span(v),
        KIND_LIST => sum_list(v),
        KIND_FLIST => v,
        KIND_DEQUE => sum_deque(v),
        KIND_UNIQUE => sum_pointer(v),
        KIND_OPTIONAL => sum_optional(v),
        KIND_VARIANT => sum_variant(v),
        KIND_FUNCTION => sum_function(v),
        _ => sum_nodes(v),
    }
}

/// `v` with a problem (the first one found is kept).
fn problem(v: View, what: u8, at: u64) -> View {
    let mut w = v;
    if v.problem == PR_NONE {
        w.problem = what;
        w.problem_at = at;
    }
    w
}

fn with_len(v: View, n: u64) -> View {
    let mut w = v;
    w.len = n;
    w.has_len = true;
    w
}

/// The number of `size`-byte elements in `bytes`, or the problem with it.
fn elems(bytes: u64, size: u64) -> Result<u64, u8> {
    if size == 0 {
        return Err(PR_ELEMENT);
    }
    if bytes > MAX_SPAN {
        return Err(PR_LENGTH);
    }
    if bytes % size != 0 {
        return Err(PR_ALIGN);
    }
    Ok(bytes / size)
}

fn sum_vector(v: View) -> View {
    let s = v.f[0];
    let e = v.f[1];
    let c = v.f[2];
    let w0 = with_len(v, 0);
    let mut w = w0;
    w.ptr = s;
    if s == 0 {
        if e != 0 || c != 0 {
            return problem(w, PR_NULL, e);
        }
        return w;
    }
    if !canonical(s) {
        return problem(w, PR_LINK, s);
    }
    if s > e || e > c {
        return problem(w, PR_ORDER, s);
    }
    let n = match elems(e - s, v.esize) {
        Ok(x) => x,
        Err(p) => return problem(w, p, s),
    };
    let k = match elems(c - s, v.esize) {
        Ok(x) => x,
        Err(p) => return problem(w, p, s),
    };
    w.len = n;
    w.cap = k;
    w
}

fn sum_vecbool(v: View) -> View {
    let sp = v.f[0];
    let so = v.f[1];
    let fp = v.f[2];
    let fo = v.f[3];
    let e = v.f[4];
    let mut w = with_len(v, 0);
    w.ptr = sp;
    if sp == 0 {
        if fp != 0 || e != 0 || fo != 0 {
            return problem(w, PR_NULL, fp);
        }
        return w;
    }
    if sp > fp || fp > e || !canonical(sp) {
        return problem(w, PR_ORDER, sp);
    }
    if so >= 64 || fo >= 64 || (fp - sp) % 8 != 0 || (e - sp) % 8 != 0 {
        return problem(w, PR_ALIGN, sp);
    }
    if e - sp > MAX_SPAN {
        return problem(w, PR_LENGTH, sp);
    }
    let bits = (fp - sp) * 8 + fo;
    if bits < so {
        return problem(w, PR_ORDER, sp);
    }
    w.len = bits - so;
    w.cap = (e - sp) * 8;
    w
}

fn sum_string(v: View) -> View {
    let p = v.f[0];
    let n = v.f[1];
    let mut w = with_len(v, n);
    w.ptr = p;
    if v.esize == 0 || v.esize > SSO_BYTES {
        return problem(w, PR_ELEMENT, p);
    }
    if p == 0 {
        return problem(w, PR_NULL, p);
    }
    if !canonical(p) {
        return problem(w, PR_LINK, p);
    }
    if n > MAX_SPAN / v.esize {
        return problem(w, PR_LENGTH, p);
    }
    if v.direct {
        // The object's own address is unknown: no capacity check.
        return w;
    }
    string_capacity(w, p, n)
}

/// The capacity of a string, from where its characters are.
fn string_capacity(v: View, p: u64, n: u64) -> View {
    if v.esize == 0 || v.esize > SSO_BYTES {
        return problem(v, PR_ELEMENT, p);
    }
    let mut w = v;
    let local = v.base.checked_add(v.lay.c[0]);
    let sso = match local {
        Some(l) => l == p,
        None => false,
    };
    if sso {
        w.state |= ST_SSO;
        w.cap = SSO_BYTES / v.esize - 1;
    } else {
        w.cap = v.f[2];
    }
    if n > w.cap {
        return problem(w, PR_CAPACITY, p);
    }
    w
}

fn sum_strview(v: View) -> View {
    let n = v.f[0];
    let p = v.f[1];
    let mut w = with_len(v, n);
    w.ptr = p;
    if v.esize == 0 {
        return problem(w, PR_ELEMENT, p);
    }
    if p == 0 && n != 0 {
        return problem(w, PR_NULL, p);
    }
    if n > MAX_SPAN / v.esize || !canonical(p) {
        return problem(w, PR_LENGTH, p);
    }
    w
}

fn sum_span(v: View) -> View {
    let p = v.f[0];
    let n = if v.lay.c[2] == 1 { v.f[1] } else { v.lay.c[1] };
    let mut w = with_len(v, n);
    w.ptr = p;
    if v.esize == 0 {
        return problem(w, PR_ELEMENT, p);
    }
    if p == 0 && n != 0 {
        return problem(w, PR_NULL, p);
    }
    if n > MAX_SPAN / v.esize || !canonical(p) {
        return problem(w, PR_LENGTH, p);
    }
    w
}

fn sum_list(v: View) -> View {
    let w = with_len(v, v.f[1]);
    if v.direct {
        return problem(w, PR_UNREADABLE, v.base);
    }
    if v.f[1] > MAX_SPAN / 16 {
        return problem(w, PR_LENGTH, v.f[0]);
    }
    if !plausible(v.f[0]) {
        return problem(w, PR_LINK, v.f[0]);
    }
    w
}

/// Trees and hash tables: the stored size.
fn sum_nodes(v: View) -> View {
    if !is_tree(v.kind) && !is_hash(v.kind) {
        return v;
    }
    let w = with_len(v, v.f[1]);
    if is_tree(v.kind) && v.direct {
        return problem(w, PR_UNREADABLE, v.base);
    }
    if v.f[1] > MAX_SPAN / 16 {
        return problem(w, PR_LENGTH, v.f[0]);
    }
    if is_tree(v.kind) && !plausible(v.f[0]) {
        return problem(w, PR_LINK, v.f[0]);
    }
    w
}

fn sum_pointer(v: View) -> View {
    let mut w = v;
    w.ptr = v.f[0];
    if v.f[0] == 0 {
        w.state |= ST_NULL;
    }
    w
}

fn sum_optional(v: View) -> View {
    let mut w = v;
    if v.f[0] == 1 {
        w.state |= ST_ENGAGED;
    } else if v.f[0] != 0 {
        return problem(w, PR_FLAG, v.f[0]);
    }
    w
}

/// The value of `size` bytes with all bits set (`variant_npos` cast to the
/// index type).
fn all_ones(size: u64) -> u64 {
    match size {
        1 => 0xff,
        2 => 0xffff,
        4 => 0xffff_ffff,
        _ => u64::MAX,
    }
}

fn sum_variant(v: View) -> View {
    let mut w = v;
    let x = v.f[0];
    w.alt = x;
    if x == all_ones(v.lay.c[2]) {
        w.state |= ST_VALUELESS;
        return w;
    }
    if x >= v.lay.c[1] {
        return problem(w, PR_INDEX, x);
    }
    w
}

fn sum_function(v: View) -> View {
    let mut w = v;
    w.ptr = v.f[0];
    if v.f[1] == 0 {
        w.state |= ST_NULL;
    }
    w
}

/// shared_ptr/weak_ptr: reads the counts from the control block.
fn shared_counts(v: View) -> (View, Event) {
    let mut w = v;
    w.ptr = v.f[0];
    let pi = v.f[1];
    if pi == 0 {
        w.state |= ST_NULL;
        w.phase = V_START;
        return (w, Event::Summary);
    }
    if !plausible(pi) {
        return summary_problem(w, PR_LINK, pi);
    }
    w.phase = V_USE;
    ask(w, pi.wrapping_add(v.lay.c[0]), 4, false)
}

fn counts_done(v: View) -> (View, Event) {
    let u = v.use_count;
    let k = v.weak_count;
    if u > 0x7fff_ffff || k > 0x7fff_ffff || (u > 0 && k == 0) {
        return summary_problem(v, PR_REFCOUNT, v.f[1]);
    }
    let mut w = v;
    if u == 0 {
        w.state |= ST_EXPIRED;
    }
    w.phase = V_START;
    (w, Event::Summary)
}

// ---------------------------------------------------------------------------
// deque

/// The buffer size in elements for elements of `es` bytes.
fn deque_buf(es: u64) -> u64 {
    if es == 0 {
        return 1;
    }
    if es < DEQUE_BUF {
        DEQUE_BUF / es
    } else {
        1
    }
}

fn sum_deque(v: View) -> View {
    let w = with_len(v, 0);
    let es = v.esize;
    if es == 0 {
        return problem(w, PR_ELEMENT, v.f[0]);
    }
    if v.f[0] == 0 {
        return deque_empty(w);
    }
    // `deque_buf(es) * es` is at most `max(DEQUE_BUF, es)`.
    let bytes = match deque_buf(es).checked_mul(es) {
        Some(b) => b,
        None => return problem(w, PR_LENGTH, v.f[2]),
    };
    let s_off = match deque_iter_ok(v.f[3], v.f[2], v.f[4], bytes, es) {
        Ok(x) => x,
        Err(p) => return problem(w, p, v.f[2]),
    };
    let f_off = match deque_iter_ok(v.f[7], v.f[6], v.f[8], bytes, es) {
        Ok(x) => x,
        Err(p) => return problem(w, p, v.f[6]),
    };
    deque_nodes(w, es, s_off, f_off)
}

/// A null map: every pointer must be null too.
fn deque_empty(v: View) -> View {
    if v.f[2] != 0 || v.f[5] != 0 || v.f[6] != 0 || v.f[9] != 0 {
        return problem(v, PR_NULL, v.f[2]);
    }
    v
}

/// Checks an iterator: `first <= cur <= last`, `last - first` is a whole
/// buffer, `cur` on an element boundary.
fn deque_iter_ok(first: u64, cur: u64, last: u64, bytes: u64, es: u64) -> Result<u64, u8> {
    if es == 0 {
        return Err(PR_ELEMENT);
    }
    if first > cur || cur > last || !canonical(first) {
        return Err(PR_ORDER);
    }
    if last - first != bytes || (cur - first) % es != 0 {
        return Err(PR_ALIGN);
    }
    Ok((cur - first) / es)
}

/// The node range and the size: `bufsz * (nodes from start to finish) +
/// finish offset - start offset` (the offsets of the start and finish
/// iterators in their buffers, in elements).
fn deque_nodes(v: View, es: u64, s_off: u64, f_off: u64) -> View {
    let map = v.f[0];
    let msize = v.f[1];
    let sn = v.f[5];
    let fnode = v.f[9];
    if msize > MAX_SPAN / 8 || sn < map || fnode < sn || (fnode - sn) % 8 != 0 || (sn - map) % 8 != 0 {
        return problem(v, PR_ORDER, sn);
    }
    if fnode - map >= msize * 8 {
        return problem(v, PR_ORDER, fnode);
    }
    let bufsz = deque_buf(es);
    if f_off > DEQUE_BUF || s_off > DEQUE_BUF {
        return problem(v, PR_ALIGN, v.f[2]);
    }
    // nodes < 2^45 and bufsz <= 512: no overflow.
    let total = (fnode - sn) / 8 * bufsz + f_off;
    if total < s_off {
        return problem(v, PR_ORDER, v.f[6]);
    }
    let mut w = with_len(v, total - s_off);
    w.ptr = v.f[2];
    w
}

/// The deque element `v.index`: its buffer may need reading.
fn deque_child(v: View) -> (View, Event) {
    let es = v.esize;
    if es == 0 {
        return (v, Event::End);
    }
    let bufsz = deque_buf(es);
    if v.f[2] < v.f[3] {
        return bad(v, PR_ORDER, v.f[2]);
    }
    let k = match ((v.f[2] - v.f[3]) / es).checked_add(v.index) {
        Some(x) => x,
        None => return bad(v, PR_LIMIT, v.f[2]),
    };
    let slot = match (k / bufsz).checked_mul(8) {
        Some(o) => v.f[5].checked_add(o),
        None => None,
    };
    let s = match slot {
        Some(x) => x,
        None => return bad(v, PR_LINK, v.f[5]),
    };
    if v.has_buf && v.slot == s {
        return deque_emit(v, k % bufsz);
    }
    let mut w = v;
    w.slot = s;
    w.phase = V_DQ_NODE;
    ask(w, s, 8, false)
}

fn dq_buffer(v: View, x: u64) -> (View, Event) {
    if !plausible(x) {
        return bad(v, PR_LINK, x);
    }
    let mut w = v;
    w.buf = x;
    w.has_buf = true;
    w.phase = V_INDEX;
    index_child(w)
}

/// Emits element `j` of the cached buffer.
fn deque_emit(v: View, j: u64) -> (View, Event) {
    match j.checked_mul(v.esize) {
        Some(o) => match v.buf.checked_add(o) {
            Some(a) => emit(v, a, 0),
            None => bad(v, PR_LINK, v.buf),
        },
        None => bad(v, PR_LINK, v.buf),
    }
}

/// Emits a child at `addr` and counts it.
fn emit(v: View, addr: u64, bit: u8) -> (View, Event) {
    let mut w = v;
    w.index = inc(v.index);
    (
        w,
        Event::Child {
            addr,
            direct: false,
            bit,
        },
    )
}

// ---------------------------------------------------------------------------
// Children

fn start_children(v: View) -> (View, Event) {
    let mut w = v;
    w.index = 0;
    if v.problem != PR_NONE {
        w.phase = V_END;
        return (w, Event::End);
    }
    match v.kind {
        KIND_VECBOOL | KIND_DEQUE => {
            w.phase = V_INDEX;
            index_child(w)
        }
        KIND_LIST => {
            w.cur = v.f[0];
            w.end = v.base.wrapping_add(v.lay.c[0]);
            w.phase = V_LINK;
            link_at(w)
        }
        KIND_FLIST => {
            w.cur = v.f[0];
            w.end = 0;
            w.phase = V_LINK;
            link_at(w)
        }
        _ => start_nodes(w),
    }
}

fn start_nodes(v: View) -> (View, Event) {
    let mut w = v;
    if is_hash(v.kind) {
        w.cur = v.f[0];
        w.end = 0;
        w.phase = V_LINK;
        return link_at(w);
    }
    if is_tree(v.kind) {
        w.cur = v.f[0];
        w.end = v.base.wrapping_add(v.lay.c[0]);
        w.phase = V_RB;
        return rb_at(w);
    }
    w.phase = V_END;
    (w, Event::End)
}

/// Index-based children: vector<bool> bits and deque elements.
fn index_child(v: View) -> (View, Event) {
    let mut w = v;
    if w.index < w.skip {
        w.index = if w.skip < w.len { w.skip } else { w.len };
    }
    if w.index >= w.len {
        w.phase = V_END;
        return (w, Event::End);
    }
    if v.kind == KIND_DEQUE {
        return deque_child(w);
    }
    vecbool_bit(w)
}

/// The byte and bit of `vector<bool>` element `index`.
fn vecbool_bit(v: View) -> (View, Event) {
    let b = match v.f[1].checked_add(v.index) {
        Some(x) => x,
        None => return bad(v, PR_LIMIT, v.f[0]),
    };
    let byte = match v.f[0].checked_add((b / 64) * 8 + (b % 64) / 8) {
        Some(x) => x,
        None => return bad(v, PR_LINK, v.f[0]),
    };
    emit(v, byte, (b % 8) as u8)
}

/// Counts one node visit and checks the node against the previous ones
/// (Brent): a problem, or the view updated.
fn visit(v: View, node: u64) -> Result<View, u8> {
    let mut w = v;
    if v.visits >= MAX_VISITS {
        return Err(PR_LIMIT);
    }
    w.visits = v.visits + 1;
    if v.index == 0 {
        w.tort = node;
        w.power = 1;
        w.lam = 0;
        w.first = node;
        return Ok(w);
    }
    if node == v.tort || node == v.first {
        return Err(PR_CYCLE);
    }
    w.lam = inc(v.lam);
    if w.lam >= v.power {
        w.tort = node;
        w.power = if v.power < 0x4000_0000_0000_0000 {
            v.power * 2
        } else {
            v.power
        };
        w.lam = 0;
    }
    Ok(w)
}

/// At the end node: the stored size must match the nodes passed.
fn at_end(v: View) -> (View, Event) {
    if v.has_len && v.index != v.len {
        return bad(v, PR_SIZE, v.cur);
    }
    let mut w = v;
    w.phase = V_END;
    (w, Event::End)
}

/// The checks on a node about to be passed.
fn node_checks(v: View) -> Result<View, (u8, u64)> {
    if v.has_len && v.index >= v.len {
        return Err((PR_SIZE, v.cur));
    }
    if !plausible(v.cur) {
        return Err((PR_LINK, v.cur));
    }
    match visit(v, v.cur) {
        Ok(w) => Ok(w),
        Err(p) => Err((p, v.cur)),
    }
}

/// Linked lists (list, forward_list, hash tables), at node `cur`.
fn link_at(v: View) -> (View, Event) {
    if v.cur == v.end {
        return at_end(v);
    }
    let w = match node_checks(v) {
        Ok(x) => x,
        Err((p, a)) => return bad(v, p, a),
    };
    let mut x = w;
    x.phase = V_LINK_NEXT;
    ask_node(x, w.cur, w.lay.c[1])
}

/// `x` is the next link of node `cur` (so the node is readable): emit the
/// node's element, unless skipping it.
fn link_read(v: View, x: u64) -> (View, Event) {
    let mut w = v;
    w.link = x;
    if v.index < v.skip {
        w.index = inc(v.index);
        w.cur = x;
        w.phase = V_LINK;
        return link_at(w);
    }
    match v.cur.checked_add(v.lay.c[2]) {
        Some(a) => {
            w.phase = V_LINK_ADV;
            emit(w, a, 0)
        }
        None => bad(v, PR_LINK, v.cur),
    }
}

/// After a child of a linked list: on to the next node.
fn link_advance(v: View) -> (View, Event) {
    let mut w = v;
    w.cur = v.link;
    w.phase = V_LINK;
    link_at(w)
}

/// Red-black trees, at node `cur` (the next in order).
fn rb_at(v: View) -> (View, Event) {
    if v.cur == v.end {
        return at_end(v);
    }
    let w = match node_checks(v) {
        Ok(x) => x,
        Err((p, a)) => return bad(v, p, a),
    };
    let mut x = w;
    x.phase = V_RB_FIRST;
    ask_node(x, w.cur, w.lay.c[2])
}

/// `x` is the right link of node `cur` (so the node is readable): emit the
/// node's element, unless skipping it, then go on with the successor.
fn rb_read(v: View, x: u64) -> (View, Event) {
    let mut w = v;
    w.link = x;
    if v.index < v.skip {
        w.index = inc(v.index);
        w.phase = V_RB_RIGHT;
        return rb_right(w, x);
    }
    match v.cur.checked_add(v.lay.c[4]) {
        Some(a) => {
            w.phase = V_RB_SUCC;
            emit(w, a, 0)
        }
        None => bad(v, PR_LINK, v.cur),
    }
}

/// One more step of a walk up or down the tree.
fn walked(v: View) -> Result<View, u8> {
    if v.walk >= MAX_WALK {
        return Err(PR_DEPTH);
    }
    if v.visits >= MAX_VISITS {
        return Err(PR_LIMIT);
    }
    let mut w = v;
    w.walk = v.walk + 1;
    w.visits = v.visits + 1;
    Ok(w)
}

/// The successor computation (`_Rb_tree_increment`): `x` is the link read.
fn rb_value(v: View, x: u64) -> (View, Event) {
    match v.phase {
        V_RB_RIGHT => rb_right(v, x),
        V_RB_DOWN => rb_down(v, x),
        V_RB_PARENT => rb_parent(v, x),
        V_RB_UP => rb_up(v, x),
        V_RB_FIN => {
            let mut w = v;
            if x != v.up {
                w.cur = v.up;
            }
            w.phase = V_RB;
            rb_at(w)
        }
        _ => advance(v),
    }
}

/// `x` is `cur->_M_right`: down to its leftmost node, or up.
fn rb_right(v: View, x: u64) -> (View, Event) {
    let mut w = v;
    w.walk = 0;
    if x == 0 {
        w.phase = V_RB_PARENT;
        return ask_node(w, v.cur, v.lay.c[3]);
    }
    if !plausible(x) {
        return bad(v, PR_LINK, x);
    }
    w.cur = x;
    w.phase = V_RB_DOWN;
    ask_node(w, x, v.lay.c[1])
}

/// `x` is `cur->_M_left` on the way down.
fn rb_down(v: View, x: u64) -> (View, Event) {
    if x == 0 {
        let mut w = v;
        w.phase = V_RB;
        return rb_at(w);
    }
    if !plausible(x) {
        return bad(v, PR_LINK, x);
    }
    match walked(v) {
        Ok(w) => {
            let mut y = w;
            y.cur = x;
            ask_node(y, x, v.lay.c[1])
        }
        Err(p) => bad(v, p, x),
    }
}

/// `x` is `cur->_M_parent` on the way up.
fn rb_parent(v: View, x: u64) -> (View, Event) {
    if !plausible(x) {
        return bad(v, PR_LINK, x);
    }
    let mut w = v;
    w.up = x;
    w.phase = V_RB_UP;
    ask_node(w, x, v.lay.c[2])
}

/// `x` is `up->_M_right`: go on up while `cur` is it.
fn rb_up(v: View, x: u64) -> (View, Event) {
    if x != v.cur {
        let mut w = v;
        w.phase = V_RB_FIN;
        return ask_node(w, v.cur, v.lay.c[2]);
    }
    match walked(v) {
        Ok(w) => {
            let mut y = w;
            y.cur = v.up;
            y.phase = V_RB_PARENT;
            ask_node(y, v.up, v.lay.c[3])
        }
        Err(p) => bad(v, p, v.up),
    }
}

// ---------------------------------------------------------------------------
// Elements and held values, for expressions

/// Where element `i` of a summarised view is (`element`).
#[derive(Debug, Clone, Copy)]
pub enum Elem {
    /// At `addr`, an offset in the caller's direct bytes if `direct`.
    At { addr: u64, direct: bool },
    /// The index is not below the length `len`.
    Range { len: u64 },
    /// Step the view on: its next event is `Event::Child` for the element
    /// (or `Event::Bad`), if the view was made with `skip` = the index.
    Walk,
    /// Not a kind with indexed elements, or the summary has a problem.
    No,
}

/// Element `i` of a view that has emitted its summary: for vector, string,
/// string_view and span the data pointer plus `i` elements; for array the
/// `_M_elems` member plus `i` elements (in the object, so in the direct
/// bytes for a direct view); deque and `vector<bool>` elements are found by
/// the traversal (`Walk`). The element size is the view's `esize`.
pub fn element(v: View, i: u64) -> Elem {
    if v.problem != PR_NONE || !v.has_len {
        return Elem::No;
    }
    if i >= v.len {
        return Elem::Range { len: v.len };
    }
    match v.kind {
        KIND_VECTOR | KIND_STRING | KIND_STRVIEW | KIND_SPAN => offset_elem(v.ptr, i, v.esize, false),
        KIND_ARRAY => match v.base.checked_add(v.lay.c[0]) {
            Some(b) => offset_elem(b, i, v.esize, v.direct),
            None => Elem::No,
        },
        KIND_DEQUE | KIND_VECBOOL => Elem::Walk,
        _ => Elem::No,
    }
}

/// `start + i * size`.
fn offset_elem(start: u64, i: u64, size: u64, direct: bool) -> Elem {
    match i.checked_mul(size) {
        Some(o) => match start.checked_add(o) {
            Some(a) => Elem::At { addr: a, direct },
            None => Elem::No,
        },
        None => Elem::No,
    }
}

/// What a summarised smart pointer or optional holds (`target`).
#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// The pointee or the contained value is at `addr`, an offset in the
    /// caller's direct bytes if `direct`.
    At { addr: u64, direct: bool },
    /// A null unique_ptr, shared_ptr or weak_ptr.
    Null,
    /// An optional without a value.
    Empty,
    /// Not a smart pointer or optional, or the summary has a problem.
    No,
}

/// The object a unique_ptr, shared_ptr or weak_ptr points to (its stored
/// pointer), or the value an optional holds, for a view that has emitted
/// its summary.
pub fn target(v: View) -> Target {
    if v.problem != PR_NONE {
        return Target::No;
    }
    match v.kind {
        KIND_UNIQUE | KIND_SHARED | KIND_WEAK => pointee_at(v.ptr),
        KIND_OPTIONAL => optional_target(v),
        _ => Target::No,
    }
}

fn pointee_at(p: u64) -> Target {
    if p == 0 {
        return Target::Null;
    }
    Target::At {
        addr: p,
        direct: false,
    }
}

fn optional_target(v: View) -> Target {
    if v.state & ST_ENGAGED == 0 {
        return Target::Empty;
    }
    match v.base.checked_add(v.lay.c[0]) {
        Some(a) => Target::At {
            addr: a,
            direct: v.direct,
        },
        None => Target::No,
    }
}
