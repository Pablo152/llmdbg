//! Evaluation: runs the checked postfix program against a target state.
//! Needs no DWARF: every type fact is in the nodes. Asks the caller for
//! identifiers' locations (once per identifier and run), memory (at most
//! `MAX_READ` bytes per request) and registers.
//!
//! Protocol: `Request::Ident` is answered with `Reply::Var` (the type must
//! be the one given when compiling, else `Kind::Stale`) or
//! `Reply::Function`; `Request::Memory` with `Reply::Memory` (fewer bytes
//! than asked: unreadable from there, `Kind::Memory`) or
//! `Reply::Unavailable`; `Request::Register` with `Reply::Register` or
//! `Reply::Unavailable`. Anything else is `Kind::UnexpectedReply`.
//!
//! Each `step` executes at most one node (or one part of it); jumps only go
//! forward, so a run takes at most a few steps per node. `run` adds a fuel
//! bound.
//!
//! A node on a C++ standard-library object (`Node::cx`) runs an ldb-cxx
//! view over the object, one view step per `step`: its reads become
//! `Request::Memory` (or come from the bytes of a value not in memory); at
//! the summary the container is checked (`Kind::Corrupt`), then
//! `view::element` or `view::target` places the element (checked against
//! the length: `Kind::IndexRange`) or the held value (`Kind::NoValue` if
//! there is none); deque and `vector<bool>` elements come as the view's
//! next child. A view does a bounded amount of work per step and reaches
//! its first child after a bounded number of steps.

use crate::arith::{self, extend, le, mask, put_le};
use crate::check::{arity, decay, pushes};
use crate::consts::*;
use crate::expr::*;
use crate::fp;
use crate::{Error, Kind, Reply, Request, VarLoc};
use ldb_cxx::consts::{
    KIND_ARRAY, KIND_NONE, KIND_SPAN, KIND_STRING, KIND_STRVIEW, KIND_VECTOR, PR_NONE,
    PR_UNREADABLE,
};
use ldb_cxx::view::{self as cview, Elem, Event, Got, Target, View, NO_VIEW};

// Slot locations.
pub const L_MEM: u8 = 1;
pub const L_IMM: u8 = 2;

/// A value on the stack: an object in memory (`addr`, its bytes in
/// `data` once loaded) or bytes held here. Its class is that of node
/// `node`.
#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub node: usize,
    pub loc: u8,
    pub loaded: bool,
    pub addr: u64,
    pub data: [u8; MAX_IMM],
    pub len: usize,
    pub bit_off: u16,
    pub bit_size: u16,
    pub count: u64,
    /// An element of a contiguous C++ container (`ckind` its kind, else
    /// `KIND_NONE`): its index and the container's length, which bound
    /// `x@n`.
    pub ckind: u8,
    pub cidx: u64,
    pub clen: u64,
}

pub const NO_SLOT: Slot = Slot {
    node: 0,
    loc: L_IMM,
    loaded: false,
    addr: 0,
    data: [0; MAX_IMM],
    len: 0,
    bit_off: 0,
    bit_size: 0,
    count: 0,
    ckind: KIND_NONE,
    cidx: 0,
    clen: 0,
};

// Node phases.
const PH_RUN: u8 = 0;
const PH_THIS: u8 = 1;
const PH_REF: u8 = 2;
const PH_NEXT: u8 = 3;
/// Stepping the view of a C++ standard-library object.
const PH_CX: u8 = 4;

// Outstanding requests.
const PE_NONE: u8 = 0;
const PE_IDENT: u8 = 1;
const PE_LOAD: u8 = 2;
const PE_DEREF: u8 = 3;
const PE_REG: u8 = 4;
/// A read of the view.
const PE_CX: u8 = 5;

// The answer to the view's last read (`State::cx_got`).
const CG_NOTHING: u8 = 0;
const CG_VALUE: u8 = 1;
const CG_UNREADABLE: u8 = 2;

/// The state of one evaluation. Fixed size, `Copy`.
#[derive(Debug, Clone, Copy)]
pub struct State {
    pc: usize,
    next: usize,
    phase: u8,
    stack: [Slot; MAX_STACK],
    sp: usize,
    /// Identifiers located in this run.
    icache: [Slot; MAX_IDENTS],
    have: u32,
    reg: u64,
    reg_ok: bool,
    pend: u8,
    pend_id: usize,
    pend_slot: usize,
    pend_addr: u64,
    pend_size: usize,
    steps: u64,
    finished: bool,
    /// The view of the C++ object the current node applies to, the answer
    /// to its last read (`CG_*`, `cx_val`), the index, and whether the
    /// index is negative.
    cx: View,
    cx_got: u8,
    cx_val: u64,
    cx_index: u64,
    cx_neg: bool,
}

/// A new evaluation of `e`.
pub fn start(e: &Expr) -> State {
    let _ = e;
    State {
        pc: 0,
        next: 0,
        phase: PH_RUN,
        stack: [NO_SLOT; MAX_STACK],
        sp: 0,
        icache: [NO_SLOT; MAX_IDENTS],
        have: 0,
        reg: 0,
        reg_ok: false,
        pend: PE_NONE,
        pend_id: 0,
        pend_slot: 0,
        pend_addr: 0,
        pend_size: 0,
        steps: 0,
        finished: false,
        cx: NO_VIEW,
        cx_got: CG_NOTHING,
        cx_val: 0,
        cx_index: 0,
        cx_neg: false,
    }
}

/// The result of an evaluation.
#[derive(Debug, Clone, Copy)]
pub struct Value {
    /// The static type and its class.
    pub ty: Ty,
    pub cls: Cls,
    /// In target memory at `addr` (else the bytes are `data[..len]`).
    pub in_memory: bool,
    pub addr: u64,
    /// The value's bytes: always for values not in memory; for scalars in
    /// memory, as read.
    pub data: [u8; MAX_IMM],
    pub len: usize,
    pub loaded: bool,
    /// `x@n`: n objects of `ty` (0 otherwise).
    pub count: u64,
}

impl Value {
    pub fn bytes(&self) -> &[u8] {
        let n = if self.len <= MAX_IMM {
            self.len
        } else {
            MAX_IMM
        };
        &self.data[..n]
    }

    /// The value as a condition (nonzero, not a null pointer, not 0.0);
    /// false for values that are not scalars or were not read.
    pub fn is_true(&self) -> bool {
        if !(self.loaded || !self.in_memory) {
            return false;
        }
        truth_of(self.cls, self.data, 0, 0)
    }

    /// The low 64 bits of a scalar value, extended by its signedness.
    pub fn as_u64(&self) -> u64 {
        if self.cls.kind == K_FLOAT {
            let d = fp::decode_bits(le(&self.data, 0, 8), le(&self.data, 8, 8), self.cls.fmt);
            return fp::to_int(d);
        }
        extend(le(&self.data, 0, 8), self.cls.size, self.cls.signed)
    }
}

/// The result of one `step`.
#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    Continue,
    Need(Request),
    Done(Value),
}

/// Does one step. See the module documentation.
pub fn step(e: &Expr, st: &mut State, reply: Reply) -> Result<Outcome, Error> {
    if !e.ready || e.n == 0 || e.n > MAX_NODES {
        return Err(crate::err0(Kind::NotCompiled));
    }
    if st.finished {
        return Err(crate::err0(Kind::Finished));
    }
    take_reply(e, st, reply)?;
    if st.steps >= MAX_STEPS {
        return Err(crate::err0(Kind::StepLimit));
    }
    st.steps += 1;
    if st.pc >= e.n {
        return finish(e, st);
    }
    let nd = e.nodes[st.pc];
    match st.phase {
        PH_RUN => run_node(e, st, nd),
        PH_THIS => this_phase(e, st, nd),
        PH_REF => ref_phase(e, st, nd),
        PH_CX => cx_step(e, st, nd),
        _ => advance(st),
    }
}

/// Repeats `step` until a request, the end, or `fuel` steps (then
/// `Outcome::Continue`; with no fuel left, `Kind::OutOfFuel` is the
/// caller's to report).
pub fn run(e: &Expr, st: &mut State, reply: Reply, fuel: u64) -> Result<Outcome, Error> {
    let mut r = reply;
    let mut n: u64 = 0;
    while n < fuel {
        match step(e, st, r)? {
            Outcome::Continue => r = Reply::None,
            other => return Ok(other),
        }
        n += 1;
    }
    Ok(Outcome::Continue)
}

fn node_at(e: &Expr, at: usize) -> Node {
    if at < MAX_NODES {
        e.nodes[at]
    } else {
        NO_NODE
    }
}

fn node_error(e: &Expr, at: usize, kind: Kind) -> Error {
    let nd = if at < MAX_NODES { e.nodes[at] } else { NO_NODE };
    Error {
        kind,
        start: nd.start,
        end: nd.end,
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

fn node_error_aux(e: &Expr, at: usize, kind: Kind, aux: u64) -> Error {
    let mut r = node_error(e, at, kind);
    r.aux = aux;
    r
}

fn cls_of(e: &Expr, s: Slot) -> Cls {
    if s.node < MAX_NODES {
        e.nodes[s.node].cls
    } else {
        NO_CLS
    }
}

// ---------------------------------------------------------------------------
// Replies

fn take_reply(e: &Expr, st: &mut State, reply: Reply) -> Result<(), Error> {
    let pend = st.pend;
    st.pend = PE_NONE;
    match pend {
        PE_NONE => match reply {
            Reply::None => Ok(()),
            _ => Err(crate::err0(Kind::UnexpectedReply)),
        },
        PE_IDENT => ident_reply(e, st, reply),
        PE_CX => cx_reply(st, reply),
        PE_REG => match reply {
            Reply::Register(v) => {
                st.reg = v;
                st.reg_ok = true;
                Ok(())
            }
            Reply::Unavailable => Err(node_error_aux(
                e,
                st.pc,
                Kind::Register,
                node_at(e, st.pc).a,
            )),
            _ => Err(crate::err0(Kind::UnexpectedReply)),
        },
        _ => memory_reply(e, st, pend, reply),
    }
}

fn ident_reply(e: &Expr, st: &mut State, reply: Reply) -> Result<(), Error> {
    let id = st.pend_id;
    if id >= MAX_IDENTS {
        return Err(crate::err0(Kind::BadReply));
    }
    let s = ident_slot(e, st, id, reply)?;
    st.icache[id] = s;
    st.have |= 1u32 << id;
    Ok(())
}

/// The slot the reply for identifier `id` gives.
fn ident_slot(e: &Expr, st: &State, id: usize, reply: Reply) -> Result<Slot, Error> {
    match reply {
        Reply::Var { ty, global: _, loc } => {
            if !(e.ident_kind[id] == IK_VAR) || !(ty == e.ident_ty[id]) {
                return Err(node_error(e, st.pc, Kind::Stale));
            }
            located(e, st, loc)
        }
        Reply::Function { addr } => {
            if !(e.ident_kind[id] == IK_FUNC) {
                return Err(node_error(e, st.pc, Kind::Stale));
            }
            let mut f = NO_SLOT;
            f.loc = L_MEM;
            f.addr = addr;
            Ok(f)
        }
        Reply::NotFound => Err(node_error(e, st.pc, Kind::Stale)),
        Reply::Unavailable => Err(node_error_aux(
            e,
            st.pc,
            Kind::OptimizedOut,
            UA_OTHER as u64,
        )),
        _ => Err(crate::err0(Kind::UnexpectedReply)),
    }
}

/// The slot a variable's location gives.
fn located(e: &Expr, st: &State, loc: VarLoc) -> Result<Slot, Error> {
    let mut s = NO_SLOT;
    match loc {
        VarLoc::Memory(a) => {
            s.loc = L_MEM;
            s.addr = a;
            Ok(s)
        }
        VarLoc::Bytes { data, len } => {
            if len as usize > MAX_IMM {
                return Err(node_error(e, st.pc, Kind::BadReply));
            }
            s.loc = L_IMM;
            s.data = data;
            s.len = len as usize;
            Ok(s)
        }
        VarLoc::Unavailable(why) => Err(node_error_aux(e, st.pc, Kind::OptimizedOut, why as u64)),
    }
}

/// The bytes of a memory reply.
fn memory_bytes(reply: Reply) -> Result<([u8; MAX_READ], usize), Error> {
    match reply {
        Reply::Memory { data, len } => Ok((data, len as usize)),
        Reply::Unavailable => Ok(([0u8; MAX_READ], 0)),
        _ => Err(crate::err0(Kind::UnexpectedReply)),
    }
}

fn memory_reply(e: &Expr, st: &mut State, pend: u8, reply: Reply) -> Result<(), Error> {
    let (data, len) = memory_bytes(reply)?;
    if len > st.pend_size || len > MAX_READ {
        return Err(crate::err0(Kind::BadReply));
    }
    if len < st.pend_size {
        let at = st.pend_addr.wrapping_add(len as u64);
        return Err(node_error_aux(e, st.pc, Kind::Memory, at));
    }
    if st.pend_slot >= MAX_STACK {
        return Err(crate::err0(Kind::BadReply));
    }
    if pend == PE_DEREF {
        return deref_reply(e, st, data);
    }
    let i = st.pend_slot;
    st.stack[i].data = widen(data, len);
    st.stack[i].len = len;
    st.stack[i].loaded = true;
    Ok(())
}

fn widen(d: [u8; MAX_READ], len: usize) -> [u8; MAX_IMM] {
    let mut r = [0u8; MAX_IMM];
    let mut i: usize = 0;
    while i < len && i < MAX_READ {
        r[i] = d[i];
        i += 1;
    }
    r
}

/// A pointer read for `*this` or a reference: the slot becomes the object
/// it points to.
fn deref_reply(e: &Expr, st: &mut State, data: [u8; MAX_READ]) -> Result<(), Error> {
    let p = le(&data, 0, 8);
    let nd = node_at(e, st.pc);
    let i = st.pend_slot;
    if st.phase == PH_THIS {
        st.stack[i] = object_at(st.stack[i].node, p.wrapping_add(nd.k), nd);
        st.phase = PH_REF;
    } else {
        st.stack[i] = object_at(st.stack[i].node, p, NO_NODE);
        st.phase = PH_NEXT;
    }
    Ok(())
}

/// An object in memory at `a` (bit field from `nd`).
fn object_at(node: usize, a: u64, nd: Node) -> Slot {
    let mut s = NO_SLOT;
    s.node = node;
    s.loc = L_MEM;
    s.addr = a;
    s.bit_off = nd.bit_off;
    s.bit_size = nd.bit_size;
    s
}

// ---------------------------------------------------------------------------
// The stack

fn push(e: &Expr, st: &mut State, s: Slot) -> Result<(), Error> {
    if st.sp >= MAX_STACK {
        return Err(node_error(e, st.pc, Kind::TooDeep));
    }
    st.stack[st.sp] = s;
    st.sp += 1;
    Ok(())
}

fn top(st: &State, k: usize) -> Slot {
    if k < st.sp && st.sp <= MAX_STACK {
        st.stack[st.sp - 1 - k]
    } else {
        NO_SLOT
    }
}

/// Replaces the node's operands with its result.
fn replace(e: &Expr, st: &mut State, nd: Node, s: Slot) -> Result<Outcome, Error> {
    let ar = arity(nd.op);
    if ar > st.sp {
        return Err(node_error(e, st.pc, Kind::ExpectedOperand));
    }
    st.sp -= ar;
    if pushes(nd.op) {
        push(e, st, s)?;
    }
    st.phase = PH_THIS;
    this_phase(e, st, nd)
}

/// An immediate value of node `node`'s class.
fn imm(node: usize, lo: u64, hi: u64, size: u64) -> Slot {
    let mut s = NO_SLOT;
    s.node = node;
    s.loc = L_IMM;
    put_le(&mut s.data, 0, 8, lo);
    put_le(&mut s.data, 8, 8, hi);
    s.len = if size > 16 { 16 } else { size as usize };
    s
}

fn advance(st: &mut State) -> Result<Outcome, Error> {
    st.pc = st.next;
    st.phase = PH_RUN;
    st.reg_ok = false;
    Ok(Outcome::Continue)
}

// ---------------------------------------------------------------------------
// Loading operands

/// True if the slot is a scalar in memory not read yet.
fn needs_load(k: Cls, s: Slot) -> bool {
    s.loc == L_MEM && !s.loaded && loadable(k)
}

fn loadable(k: Cls) -> bool {
    k.kind == K_INT || k.kind == K_BOOL || k.kind == K_FLOAT || k.kind == K_PTR || k.kind == K_REF
}

/// Bytes to read for a slot's value.
fn load_size(k: Cls, s: Slot) -> usize {
    if s.bit_size > 0 {
        return ((s.bit_off as usize) + (s.bit_size as usize) + 7) / 8;
    }
    if k.size > MAX_READ as u64 {
        MAX_READ
    } else {
        k.size as usize
    }
}

/// Asks for the value of stack slot `i`.
fn load(st: &mut State, i: usize, addr: u64, size: usize) -> Outcome {
    st.pend = PE_LOAD;
    st.pend_slot = i;
    st.pend_addr = addr;
    st.pend_size = size;
    Outcome::Need(Request::Memory {
        addr,
        size: size as u8,
    })
}

/// Loads the operands the node uses as values (one request at a time).
fn prepare(e: &Expr, st: &mut State, nd: Node) -> Option<Outcome> {
    let ar = arity(nd.op);
    if ar == 0 || ar > st.sp {
        return None;
    }
    if nd.op == N_MEMBER || nd.op == N_ADDR || nd.op == N_SIZEOF_E {
        return None;
    }
    let first = st.sp - ar;
    let skip_left = nd.op == N_AT;
    prepare_loop(e, st, first, skip_left)
}

fn prepare_loop(e: &Expr, st: &mut State, first: usize, skip_left: bool) -> Option<Outcome> {
    let mut i = first;
    while i < st.sp && i < MAX_STACK {
        let s = st.stack[i];
        let k = cls_of(e, s);
        if needs_load(k, s) && !(skip_left && i == first) {
            let n = load_size(k, s);
            return Some(load(st, i, s.addr, n));
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// Scalars

/// A scalar's bits: (low, high). Arrays and functions give their address;
/// bit fields their value, extended.
fn bits(e: &Expr, s: Slot) -> Result<(u64, u64), Error> {
    let k = cls_of(e, s);
    if k.kind == K_ARRAY || k.kind == K_FUNC {
        if s.loc != L_MEM {
            return Err(node_error(e, s.node, Kind::NotInMemory));
        }
        return Ok((s.addr, 0));
    }
    if s.bit_size > 0 {
        let v = arith::bitfield(&s.data, s.bit_off as u64, s.bit_size as u64);
        let x = if k.signed {
            arith::sext_bits(v, s.bit_size as u64)
        } else {
            v
        };
        return Ok((x, 0));
    }
    Ok((le(&s.data, 0, 8), le(&s.data, 8, 8)))
}

/// An integer operand extended to 64 bits.
fn ival(e: &Expr, s: Slot) -> Result<u64, Error> {
    let k = cls_of(e, s);
    let (lo, _hi) = bits(e, s)?;
    if s.bit_size > 0 || k.kind == K_ARRAY || k.kind == K_FUNC || k.kind == K_PTR {
        return Ok(lo);
    }
    Ok(extend(lo, k.size, k.signed))
}

/// The truth of a scalar of class `k` with bytes `d` (`bits_v`, `bit_size`
/// for an extracted bit field).
fn truth_of(k: Cls, d: [u8; MAX_IMM], bit_size: u16, bits_v: u64) -> bool {
    if bit_size > 0 {
        return bits_v != 0;
    }
    match k.kind {
        K_FLOAT => !fp::is_zero(fp::decode_bits(le(&d, 0, 8), le(&d, 8, 8), k.fmt)),
        K_INT | K_BOOL => mask(le(&d, 0, 8), k.size) != 0 || (k.size > 8 && le(&d, 8, 8) != 0),
        _ => le(&d, 0, 8) != 0,
    }
}

fn truth(e: &Expr, s: Slot) -> Result<bool, Error> {
    let k = decay(cls_of(e, s));
    if s.bit_size > 0 || cls_of(e, s).kind == K_ARRAY || cls_of(e, s).kind == K_FUNC {
        let (v, _h) = bits(e, s)?;
        return Ok(v != 0);
    }
    Ok(truth_of(k, s.data, 0, 0))
}

/// Converts a scalar of class `from` to class `to`.
fn convert(e: &Expr, s: Slot, to: Cls) -> Result<(u64, u64), Error> {
    let from = decay(cls_of(e, s));
    if to.kind == K_FLOAT {
        return to_float(e, s, from, to);
    }
    if from.kind == K_FLOAT {
        let (lo, hi) = bits(e, s)?;
        let d = fp::decode_bits(lo, hi, from.fmt);
        if to.kind == K_BOOL {
            return Ok((one_if(fp::is_zero(d)) ^ 1, 0));
        }
        return Ok((mask(fp::to_int(d), to.size), 0));
    }
    let v = ival(e, s)?;
    if to.kind == K_BOOL {
        return Ok((nonzero(v), 0));
    }
    if to.kind == K_PTR {
        return Ok((v, 0));
    }
    Ok((mask(v, to.size), 0))
}

fn to_float(e: &Expr, s: Slot, from: Cls, to: Cls) -> Result<(u64, u64), Error> {
    if from.kind == K_FLOAT {
        let (lo, hi) = bits(e, s)?;
        let d = fp::decode_bits(lo, hi, from.fmt);
        return Ok(fp::convert(d, to.fmt));
    }
    let v = ival(e, s)?;
    Ok(fp::from_int(v, from.signed, to.fmt))
}

fn nonzero(v: u64) -> u64 {
    if v != 0 {
        1
    } else {
        0
    }
}

fn one_if(b: bool) -> u64 {
    if b {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Nodes

fn run_node(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    st.next = st.pc + 1;
    match prepare(e, st, nd) {
        Some(o) => Ok(o),
        None => exec(e, st, nd),
    }
}

fn exec(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    if nd.cx > 0 {
        return cx_start(e, st, nd);
    }
    let at = st.pc;
    match nd.op {
        N_NUM | N_SIZEOF_T => {
            let v = if nd.op == N_NUM { nd.a } else { nd.k };
            replace(e, st, nd, imm(at, v, 0, nd.cls.size))
        }
        N_SIZEOF_E => {
            // Reached by the jump of N_SIZEOF_B: the operand was skipped.
            push(e, st, imm(at, nd.k, 0, nd.cls.size))?;
            st.phase = PH_NEXT;
            advance(st)
        }
        N_FLOAT => replace(e, st, nd, imm(at, nd.a, nd.b, nd.cls.size)),
        N_NULL => replace(e, st, nd, imm(at, 0, 0, 8)),
        N_IDENT => ident(e, st, nd),
        N_REG => register(e, st, nd),
        N_SIZEOF_B => {
            st.next = nd.a as usize;
            replace(e, st, nd, NO_SLOT)
        }
        _ => exec_ops(e, st, nd),
    }
}

fn exec_ops(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    match nd.op {
        N_NEG | N_POS | N_BITNOT => unary(e, st, nd),
        N_NOT | N_LAND_E | N_LOR_E => {
            let t = truth(e, top(st, 0))?;
            let v = if nd.op == N_NOT {
                one_if(!t)
            } else {
                one_if(t)
            };
            replace(e, st, nd, imm(st.pc, v, 0, nd.cls.size))
        }
        N_DEREF => {
            let p = address_of(e, top(st, 0))?;
            replace(e, st, nd, object_at(st.pc, p, NO_NODE))
        }
        N_ADDR => addr(e, st, nd),
        N_CAST => {
            let (lo, hi) = convert(e, top(st, 0), nd.cls)?;
            replace(e, st, nd, imm(st.pc, lo, hi, nd.cls.size))
        }
        N_MEMBER => member(e, st, nd),
        N_ARROW => {
            let (p, _h) = bits(e, top(st, 0))?;
            replace(e, st, nd, object_at(st.pc, p.wrapping_add(nd.k), nd))
        }
        _ => exec_more(e, st, nd),
    }
}

fn exec_more(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    match nd.op {
        N_INDEX => index(e, st, nd),
        N_AT => at(e, st, nd),
        N_LAND_B | N_LOR_B => short_circuit(e, st, nd),
        N_COND => {
            let t = truth(e, top(st, 0))?;
            if !t {
                st.next = nd.a as usize;
            }
            replace(e, st, nd, NO_SLOT)
        }
        N_ELSE => else_node(e, st, nd),
        N_ENDIF => {
            let s = converted(e, top(st, 0), st.pc)?;
            replace(e, st, nd, s)
        }
        _ => binary(e, st, nd),
    }
}

/// The address a pointer (or, as in gdb, an integer) operand holds.
fn address_of(e: &Expr, s: Slot) -> Result<u64, Error> {
    if cls_of(e, s).kind == K_INT {
        return ival(e, s);
    }
    let (p, _h) = bits(e, s)?;
    Ok(p)
}

fn ident(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    if nd.flags & NF_CONST != 0 {
        return replace(e, st, nd, imm(st.pc, nd.b, 0, nd.cls.size));
    }
    let id = if nd.flags & NF_THIS != 0 {
        nd.b as usize
    } else {
        nd.a as usize
    };
    if id >= MAX_IDENTS {
        return Err(node_error(e, st.pc, Kind::BadOperands));
    }
    if (st.have >> id) & 1 == 0 {
        st.pend = PE_IDENT;
        st.pend_id = id;
        return Ok(Outcome::Need(Request::Ident { id: id as u8 }));
    }
    let mut s = st.icache[id];
    s.node = st.pc;
    replace(e, st, nd, s)
}

fn register(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    if !st.reg_ok {
        st.pend = PE_REG;
        return Ok(Outcome::Need(Request::Register { reg: nd.a }));
    }
    let v = mask(st.reg, nd.cls.size);
    replace(e, st, nd, imm(st.pc, v, 0, nd.cls.size))
}

fn unary(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let o = top(st, 0);
    let k = cls_of(e, o);
    if k.kind == K_FLOAT {
        let (lo, hi) = bits(e, o)?;
        let (rl, rh) = float_unary(nd.op, lo, hi, k.fmt);
        return replace(e, st, nd, imm(st.pc, rl, rh, nd.cls.size));
    }
    let v = ival(e, o)?;
    let r = match nd.op {
        N_NEG => arith::neg(v),
        N_BITNOT => !v,
        _ => v,
    };
    replace(e, st, nd, imm(st.pc, mask(r, nd.cls.size), 0, nd.cls.size))
}

fn float_unary(op: u8, lo: u64, hi: u64, fmt: u8) -> (u64, u64) {
    if op == N_NEG {
        fp::negate(lo, hi, fmt)
    } else {
        (lo, hi)
    }
}

fn addr(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let o = top(st, 0);
    if o.loc != L_MEM {
        return Err(node_error(e, st.pc, Kind::NotInMemory));
    }
    replace(e, st, nd, imm(st.pc, o.addr, 0, 8))
}

fn member(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let o = top(st, 0);
    if o.loc == L_MEM {
        return replace(e, st, nd, object_at(st.pc, o.addr.wrapping_add(nd.k), nd));
    }
    let s = sub_bytes(e, st, o, nd.k, nd)?;
    replace(e, st, nd, s)
}

/// The bytes of a member (or element) at offset `off` of a value held in
/// a slot.
fn sub_bytes(e: &Expr, st: &State, o: Slot, off: u64, nd: Node) -> Result<Slot, Error> {
    let size = if nd.bit_size > 0 {
        ((nd.bit_off as u64) + (nd.bit_size as u64) + 7) / 8
    } else {
        nd.cls.size
    };
    let end = match off.checked_add(size) {
        Some(x) => x,
        None => return Err(node_error(e, st.pc, Kind::NotInMemory)),
    };
    if end > o.len as u64 || end > MAX_IMM as u64 {
        return Err(node_error(e, st.pc, Kind::NotInMemory));
    }
    let mut s = NO_SLOT;
    s.node = st.pc;
    s.loc = L_IMM;
    s.data = copy_from(o.data, off as usize, size as usize);
    s.len = size as usize;
    s.bit_off = nd.bit_off;
    s.bit_size = nd.bit_size;
    Ok(s)
}

fn copy_from(d: [u8; MAX_IMM], off: usize, n: usize) -> [u8; MAX_IMM] {
    let mut r = [0u8; MAX_IMM];
    let mut i: usize = 0;
    while i < n && i < MAX_IMM {
        match off.checked_add(i) {
            Some(p) => {
                if p < MAX_IMM {
                    r[i] = d[p];
                }
            }
            None => {}
        }
        i += 1;
    }
    r
}

fn index(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let swap = nd.flags & NF_SWAP != 0;
    let base = if swap { top(st, 0) } else { top(st, 1) };
    let ix = if swap { top(st, 1) } else { top(st, 0) };
    let i = ival(e, ix)?;
    let off = i.wrapping_mul(nd.k);
    let bk = cls_of(e, base);
    if bk.kind == K_ARRAY && base.loc != L_MEM {
        let s = sub_bytes(e, st, base, off, nd)?;
        return replace(e, st, nd, s);
    }
    let (p, _h) = bits(e, base)?;
    replace(e, st, nd, object_at(st.pc, p.wrapping_add(off), NO_NODE))
}

fn at(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let l = top(st, 1);
    let r = top(st, 0);
    if l.loc != L_MEM {
        return Err(node_error(e, st.pc, Kind::NotInMemory));
    }
    let n = ival(e, r)?;
    let rk = cls_of(e, r);
    if n == 0 || (rk.signed && arith::is_neg(n)) {
        return Err(node_error_aux(e, st.pc, Kind::AtCount, n));
    }
    if l.ckind != KIND_NONE && n > room(l) {
        let last = last_index(l.cidx, n);
        return Err(cx_error(e, st.pc, Kind::IndexRange, l.ckind, l.clen, last));
    }
    let mut s = l;
    s.node = st.pc;
    s.count = n;
    replace(e, st, nd, s)
}

/// Elements from a container element to the end of its container.
fn room(s: Slot) -> u64 {
    if s.cidx < s.clen {
        s.clen - s.cidx
    } else {
        0
    }
}

/// The index of the last of `n` elements from index `i`.
fn last_index(i: u64, n: u64) -> u64 {
    if n == 0 {
        return i;
    }
    match i.checked_add(n - 1) {
        Some(x) => x,
        None => u64::MAX,
    }
}

fn short_circuit(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let t = truth(e, top(st, 0))?;
    if !decides(nd.op, t) {
        return replace(e, st, nd, NO_SLOT);
    }
    // Skip the right operand: the end node's result is `t`.
    let end = nd.a as usize;
    if end == 0 || end > e.n {
        return Err(node_error(e, st.pc, Kind::BadOperands));
    }
    let size = e.nodes[end - 1].cls.size;
    if st.sp == 0 {
        return Err(node_error(e, st.pc, Kind::ExpectedOperand));
    }
    st.sp -= 1;
    push(e, st, imm(end - 1, one_if(t), 0, size))?;
    st.next = end;
    st.phase = PH_NEXT;
    advance(st)
}

/// True if the left operand alone decides `&&` (false) or `||` (true).
fn decides(op: u8, t: bool) -> bool {
    if op == N_LAND_B {
        !t
    } else {
        t
    }
}

/// The end of the `then` branch: convert to the result type and jump past
/// the `else` branch.
fn else_node(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let end = nd.a as usize;
    if end == 0 || end > e.n {
        return Err(node_error(e, st.pc, Kind::BadOperands));
    }
    let s = converted(e, top(st, 0), end - 1)?;
    if st.sp == 0 {
        return Err(node_error(e, st.pc, Kind::ExpectedOperand));
    }
    st.stack[st.sp - 1] = s;
    st.next = end;
    st.phase = PH_NEXT;
    advance(st)
}

/// A branch value as the result of the `?:` node `to`.
fn converted(e: &Expr, s: Slot, to: usize) -> Result<Slot, Error> {
    let k = cls_of(e, s);
    let tk = if to < MAX_NODES {
        e.nodes[to].cls
    } else {
        NO_CLS
    };
    if !(loadable(k) || k.kind == K_ARRAY || k.kind == K_FUNC) || !loadable(tk) {
        let mut r = s;
        r.node = to;
        return Ok(r);
    }
    let (lo, hi) = convert(e, s, tk)?;
    Ok(imm(to, lo, hi, tk.size))
}

fn binary(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let l = top(st, 1);
    let r = top(st, 0);
    match nd.opk {
        OK_INT => int_binary(e, st, nd, l, r),
        OK_FLOAT => float_compare(e, st, nd, l, r),
        OK_PTR_INT => ptr_int(e, st, nd, l, r),
        OK_PTR_PTR => {
            let (a, _ah) = bits(e, l)?;
            let (b, _bh) = bits(e, r)?;
            let d = a.wrapping_sub(b);
            let q = match arith::binop(N_DIV, d, nd.k, 8, true) {
                Some(q) => q,
                None => return Err(node_error(e, st.pc, Kind::DivZero)),
            };
            replace(e, st, nd, imm(st.pc, q, 0, 8))
        }
        _ => Err(node_error(e, st.pc, Kind::BadOperands)),
    }
}

fn int_binary(e: &Expr, st: &mut State, nd: Node, l: Slot, r: Slot) -> Result<Outcome, Error> {
    let a = ival(e, l)?;
    let b = ival(e, r)?;
    let size = nd.op_size as u64;
    if nd.op == N_SHL || nd.op == N_SHR {
        let rk = cls_of(e, r);
        let left = is_shl(nd.op);
        let v = arith::shift(left, a, b, negative_int(rk, b), size, nd.op_signed);
        return replace(e, st, nd, imm(st.pc, v, 0, nd.cls.size));
    }
    let v = match arith::binop(nd.op, a, b, size, nd.op_signed) {
        Some(v) => v,
        None => return Err(node_error(e, st.pc, Kind::DivZero)),
    };
    replace(e, st, nd, imm(st.pc, mask(v, nd.cls.size), 0, nd.cls.size))
}

fn is_shl(op: u8) -> bool {
    op == N_SHL
}

fn negative_int(k: Cls, v: u64) -> bool {
    k.signed && arith::is_neg(v)
}

/// An operand of a float comparison, decoded in format `fmt` (integers are
/// converted to it, as in C).
fn float_operand(e: &Expr, s: Slot, fmt: u8) -> Result<ldb_fmt::float::Decoded, Error> {
    let k = cls_of(e, s);
    if k.kind == K_FLOAT {
        let (lo, hi) = bits(e, s)?;
        return Ok(fp::decode_bits(lo, hi, k.fmt));
    }
    let v = ival(e, s)?;
    let (lo, hi) = fp::from_int(v, k.signed, fmt);
    Ok(fp::decode_bits(lo, hi, fmt))
}

fn float_compare(e: &Expr, st: &mut State, nd: Node, l: Slot, r: Slot) -> Result<Outcome, Error> {
    let a = float_operand(e, l, nd.op_size)?;
    let b = float_operand(e, r, nd.op_size)?;
    let c = fp::compare(a, b);
    replace(
        e,
        st,
        nd,
        imm(st.pc, float_result(nd.op, c), 0, nd.cls.size),
    )
}

/// 1 or 0: comparison `op` given `fp::compare`'s answer (unordered: only
/// `!=` holds).
fn float_result(op: u8, c: i8) -> u64 {
    match op {
        N_LT => {
            if c == -1 {
                1
            } else {
                0
            }
        }
        N_GT => {
            if c == 1 {
                1
            } else {
                0
            }
        }
        N_LE => {
            if c == -1 || c == 0 {
                1
            } else {
                0
            }
        }
        N_GE => {
            if c == 1 || c == 0 {
                1
            } else {
                0
            }
        }
        N_EQ => {
            if c == 0 {
                1
            } else {
                0
            }
        }
        _ => {
            if c == 0 {
                0
            } else {
                1
            }
        }
    }
}

fn ptr_int(e: &Expr, st: &mut State, nd: Node, l: Slot, r: Slot) -> Result<Outcome, Error> {
    let swap = nd.flags & NF_SWAP != 0;
    let ps = if swap { r } else { l };
    let is = if swap { l } else { r };
    let (p, _h) = bits(e, ps)?;
    let i = ival(e, is)?;
    let off = i.wrapping_mul(nd.k);
    let v = if nd.op == N_SUB {
        p.wrapping_sub(off)
    } else {
        p.wrapping_add(off)
    };
    replace(e, st, nd, imm(st.pc, v, 0, 8))
}

// ---------------------------------------------------------------------------
// C++ standard-library objects: `v[i]`, `*p`, `p->m`

/// The stack slot (from the top) of the object a node applies to: the left
/// operand of `[]`, the operand of `*` and `->`.
fn holder_depth(op: u8) -> usize {
    if op == N_INDEX {
        1
    } else {
        0
    }
}

/// The view's base: the object's address, or offset 0 of its bytes.
fn holder_base(s: Slot) -> u64 {
    if s.loc == L_MEM {
        s.addr
    } else {
        0
    }
}

fn holder_direct(s: Slot) -> bool {
    s.loc != L_MEM
}

/// The index of `x[i]` (0 for the other nodes).
fn index_value(e: &Expr, st: &State, nd: Node) -> Result<u64, Error> {
    if nd.op != N_INDEX {
        return Ok(0);
    }
    ival(e, top(st, 0))
}

/// True if the index of `x[i]` is negative.
fn index_negative(e: &Expr, st: &State, nd: Node) -> bool {
    if nd.op != N_INDEX {
        return false;
    }
    let s = top(st, 0);
    match ival(e, s) {
        Ok(v) => negative_int(cls_of(e, s), v),
        Err(_) => false,
    }
}

/// The element size the view needs (deque, contiguous kinds).
fn view_esize(nd: Node) -> u64 {
    if nd.op == N_INDEX {
        nd.k
    } else {
        0
    }
}

/// Starts the view over the object of node `nd` (its index is the view's
/// `skip`, so a deque or `vector<bool>` view's next child is the element).
fn cx_start(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let cx = e.cx_of(nd);
    if cx.kind == KIND_NONE {
        return Err(node_error(e, st.pc, Kind::BadOperands));
    }
    let base = top(st, holder_depth(nd.op));
    let i = index_value(e, st, nd)?;
    st.cx_neg = index_negative(e, st, nd);
    st.cx_index = i;
    st.cx_got = CG_NOTHING;
    st.cx = cview::new(
        cx.kind,
        cx.lay,
        holder_base(base),
        holder_direct(base),
        view_esize(nd),
        i,
    );
    st.phase = PH_CX;
    cx_step(e, st, nd)
}

fn view_got(g: u8, v: u64) -> Got {
    match g {
        CG_VALUE => Got::Value(v),
        CG_UNREADABLE => Got::Unreadable,
        _ => Got::Nothing,
    }
}

/// One step of the view.
fn cx_step(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    let got = view_got(st.cx_got, st.cx_val);
    st.cx_got = CG_NOTHING;
    let (w, ev) = cview::step(st.cx, got);
    st.cx = w;
    match ev {
        Event::Read { addr, size, direct } => cx_read(e, st, nd, addr, size, direct),
        Event::Summary => cx_summary(e, st, nd, w),
        Event::Child { addr, direct, bit } => cx_place(e, st, nd, addr, direct, bit, w),
        Event::End => Err(cx_range(e, st, w.kind, w.len)),
        Event::Bad { what, at } => Err(cx_error(e, st.pc, Kind::Corrupt, w.kind, at, what as u64)),
    }
}

/// A read of the view: from the object's bytes, or a memory request.
fn cx_read(
    e: &Expr,
    st: &mut State,
    nd: Node,
    addr: u64,
    size: u8,
    direct: bool,
) -> Result<Outcome, Error> {
    if direct {
        let (g, v) = direct_word(top(st, holder_depth(nd.op)), addr, size);
        st.cx_got = g;
        st.cx_val = v;
        return Ok(Outcome::Continue);
    }
    if size == 0 || size as usize > MAX_READ {
        return Err(node_error(e, st.pc, Kind::BadOperands));
    }
    st.pend = PE_CX;
    st.pend_addr = addr;
    st.pend_size = size as usize;
    Ok(Outcome::Need(Request::Memory { addr, size }))
}

/// `size` bytes at offset `off` of a value held in a slot.
fn direct_word(s: Slot, off: u64, size: u8) -> (u8, u64) {
    match off.checked_add(size as u64) {
        Some(end) => {
            if end <= s.len as u64 && end <= MAX_IMM as u64 && size <= 8 {
                (CG_VALUE, le(&s.data, off as usize, size as usize))
            } else {
                (CG_UNREADABLE, 0)
            }
        }
        None => (CG_UNREADABLE, 0),
    }
}

/// The memory reply to a read of the view: fewer bytes than asked is an
/// unreadable field (the view reports it).
fn cx_reply(st: &mut State, reply: Reply) -> Result<(), Error> {
    let (data, len) = memory_bytes(reply)?;
    if len > st.pend_size || len > MAX_READ {
        return Err(crate::err0(Kind::BadReply));
    }
    if len < st.pend_size {
        st.cx_got = CG_UNREADABLE;
        return Ok(());
    }
    st.cx_got = CG_VALUE;
    st.cx_val = le(&data, 0, len);
    Ok(())
}

/// The summary: the object is checked, then the element or the held value
/// is placed.
fn cx_summary(e: &Expr, st: &mut State, nd: Node, w: View) -> Result<Outcome, Error> {
    if w.problem == PR_UNREADABLE {
        return Err(cx_unreadable(e, st, w));
    }
    if w.problem != PR_NONE {
        return Err(cx_error(
            e,
            st.pc,
            Kind::Corrupt,
            w.kind,
            w.problem_at,
            w.problem as u64,
        ));
    }
    if nd.op == N_INDEX && has_elements(w.kind) {
        return cx_element(e, st, nd, w);
    }
    cx_target(e, st, nd, w)
}

/// A field of the object could not be read.
fn cx_unreadable(e: &Expr, st: &State, w: View) -> Error {
    if w.direct {
        return node_error(e, st.pc, Kind::NotInMemory);
    }
    node_error_aux(e, st.pc, Kind::Memory, w.problem_at)
}

/// The kinds whose `x[i]` is an element of their own (not a pointer's).
fn has_elements(kind: u8) -> bool {
    kind != ldb_cxx::consts::KIND_UNIQUE && kind != ldb_cxx::consts::KIND_SHARED
}

/// True for the kinds whose elements are contiguous (`x[i]@n`).
fn contiguous(kind: u8) -> bool {
    kind == KIND_VECTOR
        || kind == KIND_STRING
        || kind == KIND_STRVIEW
        || kind == KIND_SPAN
        || kind == KIND_ARRAY
}

fn cx_element(e: &Expr, st: &mut State, nd: Node, w: View) -> Result<Outcome, Error> {
    match cview::element(w, st.cx_index) {
        Elem::At { addr, direct } => cx_place(e, st, nd, addr, direct, 0, w),
        Elem::Range { len } => Err(cx_range(e, st, w.kind, len)),
        Elem::Walk => Ok(Outcome::Continue),
        Elem::No => Err(node_error(e, st.pc, Kind::BadOperands)),
    }
}

/// `*p`, `p->m`, `p[i]` on a smart pointer; `*o`, `o->m`.
fn cx_target(e: &Expr, st: &mut State, nd: Node, w: View) -> Result<Outcome, Error> {
    match cview::target(w) {
        Target::At { addr, direct } => {
            let a = pointer_index(nd, st.cx_index, addr);
            cx_place(e, st, nd, a, direct, 0, w)
        }
        Target::Null => Err(cx_error(e, st.pc, Kind::NoValue, w.kind, 0, 0)),
        Target::Empty => Err(cx_error(e, st.pc, Kind::NoValue, w.kind, 0, 0)),
        Target::No => Err(node_error(e, st.pc, Kind::BadOperands)),
    }
}

/// `p[i]` on a smart pointer: as on its pointer.
fn pointer_index(nd: Node, i: u64, addr: u64) -> u64 {
    if nd.op == N_INDEX {
        addr.wrapping_add(i.wrapping_mul(nd.k))
    } else {
        addr
    }
}

/// The member offset of `->` (0 for the other nodes).
fn member_off(nd: Node) -> u64 {
    if nd.op == N_ARROW {
        nd.k
    } else {
        0
    }
}

/// `nd` with the bit of a `vector<bool>` element.
fn with_bit(nd: Node, bit: u8) -> Node {
    let mut r = nd;
    if nd.op == N_INDEX && nd.bit_size > 0 {
        r.bit_off = bit as u16;
    }
    r
}

/// The result: the object at `addr` (plus the member offset of `->`), in
/// memory or in the bytes of the object the node applies to.
fn cx_place(
    e: &Expr,
    st: &mut State,
    nd: Node,
    addr: u64,
    direct: bool,
    bit: u8,
    w: View,
) -> Result<Outcome, Error> {
    let at = addr.wrapping_add(member_off(nd));
    let i = st.cx_index;
    if direct {
        let base = top(st, holder_depth(nd.op));
        let s = sub_bytes(e, st, base, at, nd)?;
        return replace(e, st, nd, with_room(s, nd, w, i));
    }
    let s = object_at(st.pc, at, with_bit(nd, bit));
    replace(e, st, nd, with_room(s, nd, w, i))
}

/// An element of a contiguous container keeps its index and the length,
/// which bound `x@n`.
fn with_room(s: Slot, nd: Node, w: View, i: u64) -> Slot {
    let mut r = s;
    if nd.op == N_INDEX && contiguous(w.kind) && w.has_len && i < w.len {
        r.ckind = w.kind;
        r.cidx = i;
        r.clen = w.len;
    }
    r
}

/// An error about a container of kind `what`.
fn cx_error(e: &Expr, at: usize, kind: Kind, what: u8, aux: u64, aux2: u64) -> Error {
    let mut r = node_error(e, at, kind);
    r.what = what;
    r.aux = aux;
    r.aux2 = aux2;
    r
}

/// The index is at or past the length `len`.
fn cx_range(e: &Expr, st: &State, what: u8, len: u64) -> Error {
    let k = if st.cx_neg {
        Kind::IndexNegative
    } else {
        Kind::IndexRange
    };
    cx_error(e, st.pc, k, what, len, st.cx_index)
}

// ---------------------------------------------------------------------------
// After a node: `*this`, references

fn this_phase(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    if nd.flags & NF_THIS == 0 {
        st.phase = PH_REF;
        return ref_phase(e, st, nd);
    }
    deref_top(e, st)
}

fn ref_phase(e: &Expr, st: &mut State, nd: Node) -> Result<Outcome, Error> {
    if nd.flags & NF_REFDEREF == 0 {
        st.phase = PH_NEXT;
        return advance(st);
    }
    deref_top(e, st)
}

/// The top slot holds a pointer (`this`, or a reference): replace it by
/// the object it points to (plus `nd.k` for a member of `*this`).
fn deref_top(e: &Expr, st: &mut State) -> Result<Outcome, Error> {
    if st.sp == 0 {
        return Err(node_error(e, st.pc, Kind::ExpectedOperand));
    }
    let i = st.sp - 1;
    let s = st.stack[i];
    if s.loc == L_MEM {
        st.pend = PE_DEREF;
        st.pend_slot = i;
        st.pend_addr = s.addr;
        st.pend_size = 8;
        return Ok(Outcome::Need(Request::Memory {
            addr: s.addr,
            size: 8,
        }));
    }
    let mut d = [0u8; MAX_READ];
    put_le(&mut d, 0, 8, le(&s.data, 0, 8));
    st.pend_slot = i;
    deref_reply(e, st, d)?;
    Ok(Outcome::Continue)
}

// ---------------------------------------------------------------------------
// The end

fn finish(e: &Expr, st: &mut State) -> Result<Outcome, Error> {
    if st.sp != 1 {
        return Err(node_error(e, e.n - 1, Kind::ExpectedOperand));
    }
    let s = st.stack[0];
    let k = cls_of(e, s);
    if needs_load(k, s) {
        let n = load_size(k, s);
        return Ok(load(st, 0, s.addr, n));
    }
    st.finished = true;
    Ok(Outcome::Done(value_of(e, s, k)))
}

fn in_mem(s: Slot) -> bool {
    s.loc == L_MEM
}

fn has_bytes(s: Slot) -> bool {
    s.loaded || s.loc == L_IMM
}

fn bits_or_zero(e: &Expr, s: Slot) -> u64 {
    match bits(e, s) {
        Ok(b) => b.0,
        Err(_) => 0,
    }
}

fn value_of(e: &Expr, s: Slot, k: Cls) -> Value {
    let nd = if s.node < MAX_NODES {
        e.nodes[s.node]
    } else {
        NO_NODE
    };
    let mut v = Value {
        ty: nd.ty,
        cls: k,
        in_memory: in_mem(s),
        addr: s.addr,
        data: s.data,
        len: s.len,
        loaded: has_bytes(s),
        count: s.count,
    };
    if s.bit_size > 0 {
        // A bit field: its value, extended to the member's type.
        let x = bits_or_zero(e, s);
        let size = if k.size > 8 { 8 } else { k.size };
        let mut d = [0u8; MAX_IMM];
        put_le(&mut d, 0, 8, x);
        v.data = d;
        v.len = size as usize;
        v.in_memory = false;
    }
    v
}
