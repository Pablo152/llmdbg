//! Evaluating a DWARF expression as a request/reply state machine.
//!
//! # Protocol
//!
//! ```text
//! let mut st = State::location(enc, load_bias)?;      // or State::value(..)
//! let mut reply = Reply::None;
//! loop {
//!     match step(expr_at(st.depth()), st, reply)? {
//!         Outcome::Continue(s) => { st = s; reply = Reply::None; }
//!         Outcome::Need(s, req) => { st = s; reply = answer(req); }
//!         Outcome::Piece(s, p) => { st = s; reply = Reply::None; collect(p); }
//!         Outcome::Done(f) => break f,
//!     }
//! }
//! ```
//!
//! * `step` executes exactly one operation, or consumes exactly one reply,
//!   or (at the end of a called expression) returns to the caller. It never
//!   loops, so it always terminates; `run` repeats it under explicit fuel.
//! * A request is answered by passing the reply to the *next* `step`, with
//!   the same expression bytes. Every request is answered with
//!   `Reply::Value` (a number, see `Request`), except `BaseType` (answered
//!   with `Reply::BaseType`) and `CallUnit`/`CallRef` (`Reply::CallBody` or
//!   `Reply::CallEmpty`). Any request may be answered with
//!   `Reply::Unavailable`, which ends the evaluation with
//!   `Error::Unavailable`. A wrong kind of reply, a reply when nothing was
//!   asked, or no reply when something was asked is `Error::UnexpectedReply`.
//! * `DW_OP_call2/call4/call_ref`: after `Reply::CallBody` the caller passes
//!   the called DIE's location expression for as long as `st.depth()` is one
//!   higher; when that expression ends, a `step` returns to the calling
//!   expression (depth one lower) and the caller passes its bytes again. So
//!   the caller keeps one expression per depth, at most `CALL_DEPTH + 1`.
//! * Offsets in requests and results (`EntryValue`, `Location::Bytes`) are
//!   positions in the expression active at `st.depth()` when they were
//!   produced; a final `Done` is always at depth 0.
//! * Composite locations are streamed: each `DW_OP_piece`/`DW_OP_bit_piece`
//!   yields `Outcome::Piece`, and the final result is
//!   `Location::Pieces(count)`. Nothing is allocated, and the number of
//!   pieces is not bounded by the state.
//!
//! # Values
//!
//! Stack entries are `Value`s: 64 bits and a `Type`. The generic type (DIE
//! offset 0) is an integer of the address size with no fixed signedness;
//! like GDB, `div`, `abs`, `shra` and comparisons treat it as signed, `mod`
//! and `convert` as unsigned. Base types (DWARF 5 typed stack, and the GNU
//! forms in DWARF 4) are obtained with `Request::BaseType`; integral ones of
//! at most 8 bytes are fully supported, floating-point ones can be pushed,
//! moved and returned as bits but not computed with (`Error::Unsupported`).
//! Values are always kept masked to their type's size.
//!
//! Shifts by at least the type's width give 0 (`shl`, `shr`) or the sign
//! fill (`shra`): DWARF leaves this undefined, and this is what GDB does.

use crate::consts::*;
use crate::op::{op_at, Op};
use crate::{le_bytes, read, Encoding, Error};

/// Capacity of the value stack. Compiler-generated expressions use fewer
/// than ten entries (the deepest seen in the oracle tests is recorded
/// there); 64 leaves ample room for hand-written ones while keeping `State`
/// about 1.7 KB, cheap to pass by value at every step. A push beyond it is
/// `Error::StackOverflow`.
pub const STACK_SIZE: usize = 64;

/// Maximum nesting of `DW_OP_call*`. Compilers do not emit these at all;
/// 8 is far beyond any sensible use and bounds the state.
pub const CALL_DEPTH: usize = 8;

/// The type of a stack value: the unit offset of a base type DIE (0 for the
/// generic type), its byte size and its `DW_ATE_*` encoding (0 for the
/// generic type).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Type {
    pub die: u64,
    pub size: u8,
    pub encoding: u8,
}

/// A stack value: the bits, masked to the type's size, and the type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub bits: u64,
    pub ty: Type,
}

/// What the expression is evaluated for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A location description (`DW_AT_location`, `DW_AT_frame_base`, ...):
    /// the result is a `Location`.
    Location,
    /// A DWARF expression whose result is the value on top of the stack
    /// (CFA and register rules, `DW_AT_data_member_location`, bounds). Always
    /// ends with `Location::Value`; location operations are errors.
    Value,
}

/// Something the evaluator needs from the target or the debug information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// `size` (1 to 8) bytes of memory at `addr`, as a little-endian number.
    Memory { addr: u64, size: u8 },
    /// `size` bytes at `addr` in address space `space` (`DW_OP_xderef*`).
    XMemory { space: u64, addr: u64, size: u8 },
    /// The value of DWARF register `reg` in the frame (its low 64 bits).
    Register { reg: u64 },
    /// The frame base: the value of the subprogram's `DW_AT_frame_base`
    /// (an address; if that location is a register, the register's value).
    FrameBase,
    /// The canonical frame address of the frame.
    Cfa,
    /// The address of the thread-local variable at `offset` in the module's
    /// TLS block, for the current thread.
    Tls { offset: u64 },
    /// Entry `index` of `.debug_addr` from the unit's address base, raw (the
    /// evaluator adds the load bias for `DW_OP_addrx`, not for
    /// `DW_OP_constx`).
    DebugAddr { index: u64 },
    /// The address of the object being described (`DW_OP_push_object_address`).
    ObjectAddress,
    /// The value register `reg` had on entry to the current subprogram
    /// (`DW_OP_entry_value` whose block is a single register operation).
    EntryRegister { reg: u64 },
    /// The value of the sub-expression at `off`, `len` bytes, evaluated as
    /// on entry to the current subprogram (any other `DW_OP_entry_value`).
    EntryValue { off: usize, len: usize },
    /// The value of the formal parameter DIE at unit offset `die` at the
    /// call site (`DW_OP_GNU_parameter_ref`).
    ParameterRef { die: u64 },
    /// The value of the variable DIE at `.debug_info` offset `die`
    /// (`DW_OP_GNU_variable_value`).
    VariableValue { die: u64 },
    /// Execute the location expression of the DIE at unit offset `die`
    /// (`DW_OP_call2`, `DW_OP_call4`). Answer `CallBody` and pass that
    /// expression next, or `CallEmpty` if the DIE has no location.
    CallUnit { die: u64 },
    /// As `CallUnit`, for the DIE at `.debug_info` offset `die`
    /// (`DW_OP_call_ref`).
    CallRef { die: u64 },
    /// Size and encoding of the base type DIE at unit offset `die`.
    BaseType { die: u64 },
}

/// The answer to the previous request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// No request is outstanding.
    None,
    /// A number: memory contents, register value, address, ...
    Value(u64),
    /// `DW_AT_byte_size` and `DW_AT_encoding` of a base type.
    BaseType { size: u8, encoding: u8 },
    /// The called DIE has a location expression; it is passed next.
    CallBody,
    /// The called DIE has no location: `DW_OP_call*` does nothing.
    CallEmpty,
    /// The caller cannot answer (register not saved, memory unreadable).
    Unavailable,
}

/// Where an object (or a piece of it) is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// Optimised out: an empty location description.
    Empty,
    /// In memory at this address.
    Memory(u64),
    /// In this DWARF register.
    Register(u64),
    /// Nowhere; this is its value (`DW_OP_stack_value`, or the result of a
    /// value expression).
    Value(Value),
    /// Nowhere; its value is these bytes of the expression
    /// (`DW_OP_implicit_value`: offset, length).
    Bytes(usize, usize),
    /// A pointer that was optimised away, to the object described by the DIE
    /// at this `.debug_info` offset, plus a byte offset.
    ImplicitPointer(u64, i64),
    /// A composite: this many pieces were returned as `Outcome::Piece`.
    Pieces(u64),
}

/// One piece of a composite location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// Never `Pieces`.
    pub location: Location,
    pub size_bits: u64,
    /// `DW_OP_bit_piece` offset into the location; 0 for `DW_OP_piece`.
    pub offset_bits: u64,
}

/// The end result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub location: Location,
    /// `DW_OP_GNU_uninit` was seen: the value is not initialised yet.
    pub uninit: bool,
}

/// The result of one `step`.
#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    /// Call `step` again with `Reply::None`.
    Continue(State),
    /// Answer the request in the next `step`.
    Need(State, Request),
    /// A piece of a composite location; call `step` again with `Reply::None`.
    Piece(State, Piece),
    Done(Finished),
}

/// The current location kind while a location expression runs (between
/// pieces).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocKind {
    /// The default: the top of the stack is an address (or the stack is
    /// empty: optimised out).
    Memory,
    Register(u64),
    StackValue,
    Bytes(usize, usize),
    ImplicitPointer(u64, i64),
}

/// What the outstanding request is for.
#[derive(Debug, Clone, Copy)]
enum Pending {
    Nothing,
    /// Push the reply plus this addend as a generic value.
    Push(u64),
    /// Push memory contents of this size as a generic value.
    Load(u8),
    /// Push memory contents of this size with this type.
    LoadTyped(u8, Type),
    /// `const_type`: waiting for the type `die`; constant at (offset, size).
    ConstType(u64, usize, u8),
    /// `regval_type`: waiting for the type `die` of register `reg`.
    RegvalType(u64, u64),
    /// `regval_type`: waiting for the register value.
    RegvalValue(Type),
    /// `deref_type`/`xderef_type`: waiting for the type `die`; then read
    /// `size` bytes at `addr` (in `space` if `x`).
    DerefType(u64, u8, u64, u64, bool),
    /// `convert`: waiting for the type `die`.
    Convert(u64),
    /// `reinterpret`: waiting for the type `die`.
    Reinterpret(u64),
    /// `call*`: waiting for `CallBody`/`CallEmpty`.
    Call,
}

const GENERIC_PLACEHOLDER: Value = Value {
    bits: 0,
    ty: Type {
        die: 0,
        size: 8,
        encoding: 0,
    },
};

/// Evaluation state. Fixed size, `Copy`; fields are private so a caller
/// cannot make it inconsistent.
#[derive(Debug, Clone, Copy)]
pub struct State {
    enc: Encoding,
    mode: Mode,
    load_bias: u64,
    stack: [Value; STACK_SIZE],
    len: usize,
    pc: usize,
    calls: [usize; CALL_DEPTH],
    depth: usize,
    loc: LocKind,
    pieces: u64,
    piece_len: usize,
    pending: Pending,
    /// Opcode of the operation being executed (for `Unsupported`).
    op: u8,
    steps: u64,
    uninit: bool,
}

impl State {
    fn new(enc: Encoding, mode: Mode, load_bias: u64) -> Result<State, Error> {
        if !enc.is_valid() {
            return Err(Error::BadEncoding);
        }
        Ok(State {
            enc,
            mode,
            load_bias,
            stack: [GENERIC_PLACEHOLDER; STACK_SIZE],
            len: 0,
            pc: 0,
            calls: [0; CALL_DEPTH],
            depth: 0,
            loc: LocKind::Memory,
            pieces: 0,
            piece_len: 0,
            pending: Pending::Nothing,
            op: 0,
            steps: 0,
            uninit: false,
        })
    }

    /// A state for evaluating a location description. `load_bias` is added
    /// to `DW_OP_addr` and `DW_OP_addrx` addresses.
    pub fn location(enc: Encoding, load_bias: u64) -> Result<State, Error> {
        State::new(enc, Mode::Location, load_bias)
    }

    /// A state for evaluating a value expression (CFA rule, register rule,
    /// member offset, ...).
    pub fn value(enc: Encoding, load_bias: u64) -> Result<State, Error> {
        State::new(enc, Mode::Value, load_bias)
    }

    /// Pushes an initial generic value: the CFA for a `DW_CFA_expression` or
    /// `DW_CFA_val_expression` rule, the object address for
    /// `DW_AT_data_member_location`.
    pub fn with_value(self, v: u64) -> Result<State, Error> {
        push_generic(self, v)
    }

    pub fn mode(self) -> Mode {
        self.mode
    }

    pub fn encoding(self) -> Encoding {
        self.enc
    }

    /// Offset of the next operation in the active expression.
    pub fn pc(self) -> usize {
        self.pc
    }

    /// Nesting of `DW_OP_call*`: 0 for the outermost expression.
    pub fn depth(self) -> usize {
        self.depth
    }

    /// Number of `step` calls so far.
    pub fn steps(self) -> u64 {
        self.steps
    }

    /// Number of values on the stack.
    pub fn stack_len(self) -> usize {
        self.len
    }

    /// The stack value `i` entries below the top (0 is the top).
    pub fn stack_value(self, i: usize) -> Option<Value> {
        match peek(self, i) {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    }

    /// True if a request is outstanding.
    pub fn waiting(self) -> bool {
        !matches!(self.pending, Pending::Nothing)
    }
}

// ---------------------------------------------------------------------------
// Integer helpers

/// The low `size` bytes of `bits` (all of them for `size >= 8`).
pub fn mask(bits: u64, size: u8) -> u64 {
    if size >= 8 {
        bits
    } else {
        let n = (size as u32) * 8;
        bits & ((1u64 << n) - 1)
    }
}

/// Sign-extends the low `size` bytes of `bits` to 64 bits.
pub fn sext(bits: u64, size: u8) -> u64 {
    if size >= 8 || size == 0 {
        bits
    } else {
        let m = mask(u64::MAX, size);
        let sign = 1u64 << ((size as u32) * 8 - 1);
        let b = bits & m;
        if b & sign != 0 {
            b | !m
        } else {
            b
        }
    }
}

fn is_negative(x: u64) -> bool {
    x >> 63 != 0
}

fn negate(x: u64) -> u64 {
    0u64.wrapping_sub(x)
}

/// Signed division of two 64-bit two's-complement numbers; `b != 0`.
/// `i64::MIN / -1` wraps to `i64::MIN`.
fn sdiv(a: u64, b: u64) -> Result<u64, Error> {
    if b == 0 {
        return Err(Error::DivisionByZero);
    }
    let an = is_negative(a);
    let bn = is_negative(b);
    let ma = if an { negate(a) } else { a };
    let mb = if bn { negate(b) } else { b };
    let q = ma / mb;
    // Not `an != bn`: `PartialEq::ne` on `bool` is an axiom in Aeneas.
    let negative = if an { !bn } else { bn };
    if negative {
        Ok(negate(q))
    } else {
        Ok(q)
    }
}

/// Signed remainder (sign of the dividend, as in C); `b != 0`.
fn srem(a: u64, b: u64) -> Result<u64, Error> {
    if b == 0 {
        return Err(Error::DivisionByZero);
    }
    let an = is_negative(a);
    let ma = if an { negate(a) } else { a };
    let mb = if is_negative(b) { negate(b) } else { b };
    let r = ma % mb;
    if an {
        Ok(negate(r))
    } else {
        Ok(r)
    }
}

/// How a type takes part in integer arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Generic,
    Signed,
    Unsigned,
    /// Floating point and anything else: bits only.
    Other,
}

fn class(ty: Type) -> Class {
    let e = ty.encoding;
    if e == 0 {
        Class::Generic
    } else if e == DW_ATE_signed || e == DW_ATE_signed_char {
        Class::Signed
    } else if e == DW_ATE_unsigned
        || e == DW_ATE_unsigned_char
        || e == DW_ATE_boolean
        || e == DW_ATE_address
        || e == DW_ATE_UTF
        || e == DW_ATE_UCS
        || e == DW_ATE_ASCII
    {
        Class::Unsigned
    } else {
        Class::Other
    }
}

/// Whether arithmetic on `ty` is signed, with `generic_signed` for the
/// generic type; `Unsupported(code)` for non-integral types.
fn signed_for(ty: Type, generic_signed: bool, code: u8) -> Result<bool, Error> {
    match class(ty) {
        Class::Generic => Ok(generic_signed),
        Class::Signed => Ok(true),
        Class::Unsigned => Ok(false),
        Class::Other => Err(Error::Unsupported(code)),
    }
}

/// The bits of an integral value used as an address or count.
fn integral(v: Value) -> Result<u64, Error> {
    match class(v.ty) {
        Class::Other => Err(Error::BadType),
        _ => Ok(v.bits),
    }
}

/// The value interpreted per signedness, as 64-bit two's complement.
fn widen(v: Value, signed: bool) -> u64 {
    if signed {
        sext(v.bits, v.ty.size)
    } else {
        v.bits
    }
}

/// Field-wise type equality. Not `a != b`: `PartialEq::ne` on a derived
/// type, merged with another crate's use of `bool`'s `PartialEq`, makes the
/// translation declare `bool`'s `ne` as an axiom.
fn same_type(a: Type, b: Type) -> bool {
    a.die == b.die && a.size == b.size && a.encoding == b.encoding
}

fn generic_type(st: State) -> Type {
    Type {
        die: 0,
        size: st.enc.address_size,
        encoding: 0,
    }
}

// ---------------------------------------------------------------------------
// Stack

fn push(st: State, v: Value) -> Result<State, Error> {
    let mut s = st;
    if s.len >= STACK_SIZE {
        return Err(Error::StackOverflow);
    }
    s.stack[s.len] = v;
    s.len += 1;
    Ok(s)
}

fn push_generic(st: State, bits: u64) -> Result<State, Error> {
    let ty = generic_type(st);
    push(
        st,
        Value {
            bits: mask(bits, ty.size),
            ty,
        },
    )
}

/// The value `i` entries below the top.
fn peek(st: State, i: usize) -> Result<Value, Error> {
    if i >= st.len || st.len > STACK_SIZE {
        return Err(Error::StackUnderflow);
    }
    let k = st.len - 1 - i;
    Ok(st.stack[k])
}

fn pop(st: State) -> Result<(State, Value), Error> {
    let v = peek(st, 0)?;
    let mut s = st;
    s.len -= 1;
    Ok((s, v))
}

/// Replaces the value `i` entries below the top.
fn poke(st: State, i: usize, v: Value) -> Result<State, Error> {
    if i >= st.len || st.len > STACK_SIZE {
        return Err(Error::StackUnderflow);
    }
    let mut s = st;
    let k = s.len - 1 - i;
    s.stack[k] = v;
    Ok(s)
}

// ---------------------------------------------------------------------------
// Operations

/// `Continue(st)`. Not named `cont`: Aeneas's loop translation uses
/// `cont` for `ControlFlow.cont`, and the Lean would not typecheck.
fn proceed(st: State) -> Result<Outcome, Error> {
    Ok(Outcome::Continue(st))
}

fn need(st: State, p: Pending, r: Request) -> Result<Outcome, Error> {
    let mut s = st;
    s.pending = p;
    Ok(Outcome::Need(s, r))
}

/// Executes one decoded operation; `st.pc` already points after it.
fn exec(expr: &[u8], st: State, code: u8, op: Op) -> Result<Outcome, Error> {
    match op {
        Op::Addr(a) => proceed(push_generic(st, a.wrapping_add(st.load_bias))?),
        Op::Const(c) => proceed(push_generic(st, c)?),
        Op::Nop => proceed(st),
        Op::LlvmUser(_) => proceed(st),
        Op::Uninit => {
            let mut s = st;
            s.uninit = true;
            proceed(s)
        }
        Op::Dup => {
            let v = peek(st, 0)?;
            proceed(push(st, v)?)
        }
        Op::Drop => {
            let (s, _v) = pop(st)?;
            proceed(s)
        }
        Op::Over => {
            let v = peek(st, 1)?;
            proceed(push(st, v)?)
        }
        Op::Pick(i) => {
            let v = peek(st, i as usize)?;
            proceed(push(st, v)?)
        }
        Op::Swap => {
            let a = peek(st, 0)?;
            let b = peek(st, 1)?;
            let s = poke(st, 0, b)?;
            proceed(poke(s, 1, a)?)
        }
        Op::Rot => {
            // [.., c, b, a] -> [.., a, c, b]
            let a = peek(st, 0)?;
            let b = peek(st, 1)?;
            let c = peek(st, 2)?;
            let s = poke(st, 0, b)?;
            let s = poke(s, 1, c)?;
            proceed(poke(s, 2, a)?)
        }
        Op::Abs => proceed(unary(st, code, Un::Abs)?),
        Op::Neg => proceed(unary(st, code, Un::Neg)?),
        Op::Not => proceed(unary(st, code, Un::Not)?),
        Op::PlusUconst(c) => proceed(unary(st, code, Un::PlusUconst(c))?),
        Op::And => proceed(binary(st, code, Bin::And)?),
        Op::Or => proceed(binary(st, code, Bin::Or)?),
        Op::Xor => proceed(binary(st, code, Bin::Xor)?),
        Op::Plus => proceed(binary(st, code, Bin::Plus)?),
        Op::Minus => proceed(binary(st, code, Bin::Minus)?),
        Op::Mul => proceed(binary(st, code, Bin::Mul)?),
        Op::Div => proceed(binary(st, code, Bin::Div)?),
        Op::Mod => proceed(binary(st, code, Bin::Mod)?),
        Op::Shl => proceed(binary(st, code, Bin::Shl)?),
        Op::Shr => proceed(binary(st, code, Bin::Shr)?),
        Op::Shra => proceed(binary(st, code, Bin::Shra)?),
        Op::Eq => proceed(comparison(st, code, Cmp::Eq)?),
        Op::Ge => proceed(comparison(st, code, Cmp::Ge)?),
        Op::Gt => proceed(comparison(st, code, Cmp::Gt)?),
        Op::Le => proceed(comparison(st, code, Cmp::Le)?),
        Op::Lt => proceed(comparison(st, code, Cmp::Lt)?),
        Op::Ne => proceed(comparison(st, code, Cmp::Ne)?),
        Op::Skip(o) => proceed(jump(expr, st, o)?),
        Op::Bra(o) => {
            let (s, v) = pop(st)?;
            if v.bits != 0 {
                proceed(jump(expr, s, o)?)
            } else {
                proceed(s)
            }
        }
        _ => exec_target(expr, st, code, op),
    }
}

/// Branches by `o` bytes from the current pc; the target must be inside
/// the expression or exactly at its end.
fn jump(expr: &[u8], st: State, o: i16) -> Result<State, Error> {
    let target = if o >= 0 {
        match st.pc.checked_add(o as u16 as usize) {
            Some(t) => t,
            None => return Err(Error::BadBranch),
        }
    } else {
        let back = (0i32 - (o as i32)) as u32 as usize;
        if back > st.pc {
            return Err(Error::BadBranch);
        }
        st.pc - back
    };
    if target > expr.len() {
        return Err(Error::BadBranch);
    }
    let mut s = st;
    s.pc = target;
    Ok(s)
}

/// The unary arithmetic operations (a small enum so that `unary` does not
/// match on all of `Op`, which made its Lean translation and proofs large).
#[derive(Clone, Copy)]
enum Un {
    Abs,
    Neg,
    Not,
    PlusUconst(u64),
}

fn unary(st: State, code: u8, op: Un) -> Result<State, Error> {
    let (s, v) = pop(st)?;
    let size = v.ty.size;
    let r = match op {
        Un::Abs => {
            let signed = signed_for(v.ty, true, code)?;
            let x = widen(v, signed);
            if signed && is_negative(x) {
                negate(x)
            } else {
                x
            }
        }
        Un::Neg => {
            let _ = signed_for(v.ty, true, code)?;
            negate(v.bits)
        }
        Un::Not => {
            let _ = signed_for(v.ty, true, code)?;
            !v.bits
        }
        Un::PlusUconst(c) => {
            let _ = signed_for(v.ty, false, code)?;
            v.bits.wrapping_add(c)
        }
    };
    push(
        s,
        Value {
            bits: mask(r, size),
            ty: v.ty,
        },
    )
}

fn shift_left(x: u64, n: u64, width: u64) -> u64 {
    if n >= width || n >= 64 {
        0
    } else {
        x << (n as u32)
    }
}

fn shift_right(x: u64, n: u64, width: u64) -> u64 {
    if n >= width || n >= 64 {
        0
    } else {
        x >> (n as u32)
    }
}

/// Arithmetic shift of the sign-extended `x`.
fn shift_right_arith(x: u64, n: u64, width: u64) -> u64 {
    let neg = is_negative(x);
    if n >= width || n >= 64 {
        if neg {
            u64::MAX
        } else {
            0
        }
    } else {
        let k = n as u32;
        let r = x >> k;
        if neg {
            r | !(u64::MAX >> k)
        } else {
            r
        }
    }
}

/// The binary arithmetic operations.
#[derive(Clone, Copy)]
enum Bin {
    And,
    Or,
    Xor,
    Plus,
    Minus,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    Shra,
}

/// The comparison operations.
#[derive(Clone, Copy)]
enum Cmp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

/// Pops the two operands of a binary operation (`b` on top, then `a`) and
/// checks that their types agree. Returns the state without them, `a`, `b`.
fn operands(st: State) -> Result<(State, Value, Value), Error> {
    let (s1, b) = pop(st)?;
    let (s2, a) = pop(s1)?;
    if !same_type(a.ty, b.ty) {
        return Err(Error::TypeMismatch);
    }
    Ok((s2, a, b))
}

fn binary(st: State, code: u8, op: Bin) -> Result<State, Error> {
    let (s2, a, b) = operands(st)?;
    let ty = a.ty;
    let r = arith(code, op, a, b)?;
    push(
        s2,
        Value {
            bits: mask(r, ty.size),
            ty,
        },
    )
}

/// The unmasked result of a binary arithmetic operation on `a` and `b`
/// (of the same type).
fn arith(code: u8, op: Bin, a: Value, b: Value) -> Result<u64, Error> {
    let ty = a.ty;
    let width = (ty.size as u64) * 8;
    match op {
        Bin::And => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits & b.bits)
        }
        Bin::Or => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits | b.bits)
        }
        Bin::Xor => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits ^ b.bits)
        }
        Bin::Plus => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits.wrapping_add(b.bits))
        }
        Bin::Minus => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits.wrapping_sub(b.bits))
        }
        Bin::Mul => {
            let _ = signed_for(ty, false, code)?;
            Ok(a.bits.wrapping_mul(b.bits))
        }
        Bin::Div => {
            let signed = signed_for(ty, true, code)?;
            if b.bits == 0 {
                return Err(Error::DivisionByZero);
            }
            if signed {
                sdiv(widen(a, true), widen(b, true))
            } else {
                Ok(a.bits / b.bits)
            }
        }
        Bin::Mod => {
            let signed = signed_for(ty, false, code)?;
            if b.bits == 0 {
                return Err(Error::DivisionByZero);
            }
            if signed {
                srem(widen(a, true), widen(b, true))
            } else {
                Ok(a.bits % b.bits)
            }
        }
        Bin::Shl => {
            let _ = signed_for(ty, false, code)?;
            Ok(shift_left(a.bits, b.bits, width))
        }
        Bin::Shr => {
            let _ = signed_for(ty, false, code)?;
            Ok(shift_right(a.bits, b.bits, width))
        }
        Bin::Shra => {
            let _ = signed_for(ty, true, code)?;
            Ok(shift_right_arith(widen(a, true), b.bits, width))
        }
    }
}

/// The comparison operations: push generic 1 or 0.
fn comparison(st: State, code: u8, op: Cmp) -> Result<State, Error> {
    let (s2, a, b) = operands(st)?;
    let signed = signed_for(a.ty, true, code)?;
    let x = widen(a, signed);
    let y = widen(b, signed);
    let r = if signed {
        compare_signed(op, x as i64, y as i64)
    } else {
        compare_unsigned(op, x, y)
    };
    push_generic(s2, if r { 1 } else { 0 })
}

// Each comparison is written out: a `bool` bound to a variable and then
// negated (`!lt`) fails to typecheck in Lean (`Decidable ¬lt`).
fn compare_signed(op: Cmp, p: i64, q: i64) -> bool {
    match op {
        Cmp::Eq => p == q,
        Cmp::Ne => p != q,
        Cmp::Lt => p < q,
        Cmp::Gt => p > q,
        Cmp::Le => p <= q,
        Cmp::Ge => p >= q,
    }
}

fn compare_unsigned(op: Cmp, x: u64, y: u64) -> bool {
    match op {
        Cmp::Eq => x == y,
        Cmp::Ne => x != y,
        Cmp::Lt => x < y,
        Cmp::Gt => x > y,
        Cmp::Le => x <= y,
        Cmp::Ge => x >= y,
    }
}

/// Operations that need the target or produce locations.
fn exec_target(expr: &[u8], st: State, code: u8, op: Op) -> Result<Outcome, Error> {
    let asize = st.enc.address_size;
    match op {
        Op::Deref => {
            let (s, a) = pop(st)?;
            let addr = integral(a)?;
            need(
                s,
                Pending::Load(asize),
                Request::Memory { addr, size: asize },
            )
        }
        Op::DerefSize(n) => {
            if n == 0 || n > asize {
                return Err(Error::BadSize);
            }
            let (s, a) = pop(st)?;
            let addr = integral(a)?;
            need(s, Pending::Load(n), Request::Memory { addr, size: n })
        }
        Op::XDeref => xderef(st, asize),
        Op::XDerefSize(n) => {
            if n == 0 || n > asize {
                return Err(Error::BadSize);
            }
            xderef(st, n)
        }
        Op::Breg(r, o) => need(st, Pending::Push(o as u64), Request::Register { reg: r }),
        Op::Fbreg(o) => need(st, Pending::Push(o as u64), Request::FrameBase),
        Op::CallFrameCfa => need(st, Pending::Push(0), Request::Cfa),
        Op::PushObjectAddress => need(st, Pending::Push(0), Request::ObjectAddress),
        Op::FormTlsAddress => {
            let (s, v) = pop(st)?;
            let offset = integral(v)?;
            need(s, Pending::Push(0), Request::Tls { offset })
        }
        Op::Addrx(i) => need(
            st,
            Pending::Push(st.load_bias),
            Request::DebugAddr { index: i },
        ),
        Op::Constx(i) => need(st, Pending::Push(0), Request::DebugAddr { index: i }),
        Op::EntryValue(o, n) => entry_value(expr, st, o, n),
        Op::ParameterRef(d) => need(st, Pending::Push(0), Request::ParameterRef { die: d }),
        Op::VariableValue(d) => need(st, Pending::Push(0), Request::VariableValue { die: d }),
        Op::CallUnit(d) => call(st, Request::CallUnit { die: d }),
        Op::CallRef(d) => call(st, Request::CallRef { die: d }),
        Op::EncodedAddr(e, a) => {
            if e == DW_EH_PE_absptr {
                proceed(push_generic(st, a.wrapping_add(st.load_bias))?)
            } else {
                Err(Error::Unsupported(code))
            }
        }
        _ => exec_typed(expr, st, code, op),
    }
}

fn xderef(st: State, size: u8) -> Result<Outcome, Error> {
    let (s1, a) = pop(st)?;
    let (s2, sp) = pop(s1)?;
    let addr = integral(a)?;
    let space = integral(sp)?;
    need(
        s2,
        Pending::Load(size),
        Request::XMemory { space, addr, size },
    )
}

fn entry_value(expr: &[u8], st: State, off: usize, len: usize) -> Result<Outcome, Error> {
    if len == 0 {
        return Err(Error::BadSize);
    }
    let end = read::range_end(expr, off, len)?;
    let single = match op_at(expr, off, st.enc) {
        Ok((op, next)) => {
            if next == end {
                register_of(op)
            } else {
                None
            }
        }
        Err(_) => None,
    };
    match single {
        Some(reg) => need(st, Pending::Push(0), Request::EntryRegister { reg }),
        None => need(st, Pending::Push(0), Request::EntryValue { off, len }),
    }
}

/// The register of a `DW_OP_reg*` operation.
fn register_of(op: Op) -> Option<u64> {
    match op {
        Op::Reg(r) => Some(r),
        _ => None,
    }
}

fn call(st: State, r: Request) -> Result<Outcome, Error> {
    if st.depth >= CALL_DEPTH {
        return Err(Error::CallDepth);
    }
    need(st, Pending::Call, r)
}

/// Typed-stack operations, location operations and pieces.
fn exec_typed(expr: &[u8], st: State, code: u8, op: Op) -> Result<Outcome, Error> {
    let asize = st.enc.address_size;
    match op {
        Op::ConstType(t, off, n) => {
            if n > 8 {
                return Err(Error::Unsupported(code));
            }
            if t == 0 {
                if n != asize {
                    return Err(Error::BadSize);
                }
                let v = le_bytes(expr, off, n)?;
                return proceed(push_generic(st, v)?);
            }
            need(
                st,
                Pending::ConstType(t, off, n),
                Request::BaseType { die: t },
            )
        }
        Op::RegvalType(r, t) => {
            if t == 0 {
                return need(st, Pending::Push(0), Request::Register { reg: r });
            }
            need(st, Pending::RegvalType(r, t), Request::BaseType { die: t })
        }
        Op::DerefType(n, t) => {
            let (s, a) = pop(st)?;
            let addr = integral(a)?;
            deref_type(s, code, n, t, addr, 0, false)
        }
        Op::XDerefType(n, t) => {
            let (s1, a) = pop(st)?;
            let (s2, sp) = pop(s1)?;
            let addr = integral(a)?;
            let space = integral(sp)?;
            deref_type(s2, code, n, t, addr, space, true)
        }
        Op::Convert(t) => {
            let v = peek(st, 0)?;
            if t == 0 {
                let (s, _v) = pop(st)?;
                let g = generic_type(s);
                return proceed(push(s, convert(v, g, code)?)?);
            }
            need(st, Pending::Convert(t), Request::BaseType { die: t })
        }
        Op::Reinterpret(t) => {
            let v = peek(st, 0)?;
            if t == 0 {
                let (s, _v) = pop(st)?;
                let g = generic_type(s);
                return proceed(push(s, reinterpret(v, g)?)?);
            }
            need(st, Pending::Reinterpret(t), Request::BaseType { die: t })
        }
        Op::Reg(r) => set_loc(st, LocKind::Register(r)),
        Op::StackValue => set_loc(st, LocKind::StackValue),
        Op::ImplicitValue(o, n) => set_loc(st, LocKind::Bytes(o, n)),
        Op::ImplicitPointer(d, o) => set_loc(st, LocKind::ImplicitPointer(d, o)),
        Op::Piece(n) => match n.checked_mul(8) {
            Some(bits) => piece(st, bits, 0),
            None => Err(Error::BadSize),
        },
        Op::BitPiece(n, o) => piece(st, n, o),
        _ => Err(Error::Unsupported(code)),
    }
}

fn deref_type(
    st: State,
    code: u8,
    n: u8,
    t: u64,
    addr: u64,
    space: u64,
    x: bool,
) -> Result<Outcome, Error> {
    if n == 0 {
        return Err(Error::BadSize);
    }
    if n > 8 {
        return Err(Error::Unsupported(code));
    }
    if t == 0 {
        if n > st.enc.address_size {
            return Err(Error::BadSize);
        }
        return load(st, Pending::Load(n), addr, space, n, x);
    }
    need(
        st,
        Pending::DerefType(t, n, addr, space, x),
        Request::BaseType { die: t },
    )
}

fn load(st: State, p: Pending, addr: u64, space: u64, size: u8, x: bool) -> Result<Outcome, Error> {
    if x {
        need(st, p, Request::XMemory { space, addr, size })
    } else {
        need(st, p, Request::Memory { addr, size })
    }
}

/// Integer conversion to `to`: extend per the source's signedness
/// (generic: unsigned), then truncate.
fn convert(v: Value, to: Type, code: u8) -> Result<Value, Error> {
    let from_signed = signed_for(v.ty, false, code)?;
    let _ = signed_for(to, false, code)?;
    Ok(Value {
        bits: mask(widen(v, from_signed), to.size),
        ty: to,
    })
}

/// Same bits, new type of the same size.
fn reinterpret(v: Value, to: Type) -> Result<Value, Error> {
    if v.ty.size != to.size {
        return Err(Error::BadSize);
    }
    Ok(Value {
        bits: v.bits,
        ty: to,
    })
}

fn set_loc(st: State, k: LocKind) -> Result<Outcome, Error> {
    if matches!(st.mode, Mode::Value) {
        return Err(Error::BadLocation);
    }
    let mut s = st;
    s.loc = k;
    proceed(s)
}

/// Ends a piece of `bits` bits at bit offset `offset` of the current
/// location.
fn piece(st: State, bits: u64, offset: u64) -> Result<Outcome, Error> {
    if matches!(st.mode, Mode::Value) {
        return Err(Error::BadLocation);
    }
    let (s, location) = match st.loc {
        LocKind::Memory => {
            if st.len == 0 {
                (st, Location::Empty)
            } else {
                let (s, v) = pop(st)?;
                (s, Location::Memory(integral(v)?))
            }
        }
        LocKind::StackValue => {
            let (s, v) = pop(st)?;
            (s, Location::Value(v))
        }
        LocKind::Register(r) => (st, Location::Register(r)),
        LocKind::Bytes(o, n) => (st, Location::Bytes(o, n)),
        LocKind::ImplicitPointer(d, o) => (st, Location::ImplicitPointer(d, o)),
    };
    let count = match s.pieces.checked_add(1) {
        Some(c) => c,
        None => return Err(Error::StepLimit),
    };
    let mut t = s;
    t.pieces = count;
    t.loc = LocKind::Memory;
    t.piece_len = t.len;
    Ok(Outcome::Piece(
        t,
        Piece {
            location,
            size_bits: bits,
            offset_bits: offset,
        },
    ))
}

// ---------------------------------------------------------------------------
// Replies

/// Checks a base type reply.
fn base_type(st: State, die: u64, reply: Reply) -> Result<Type, Error> {
    match reply {
        Reply::BaseType { size, encoding } => {
            if size == 0 || encoding == 0 {
                return Err(Error::BadReply);
            }
            if size > 8 {
                return Err(Error::Unsupported(st.op));
            }
            Ok(Type {
                die,
                size,
                encoding,
            })
        }
        Reply::Unavailable => Err(Error::Unavailable),
        _ => Err(Error::UnexpectedReply),
    }
}

/// Checks a number reply.
fn number(reply: Reply) -> Result<u64, Error> {
    match reply {
        Reply::Value(v) => Ok(v),
        Reply::Unavailable => Err(Error::Unavailable),
        _ => Err(Error::UnexpectedReply),
    }
}

/// Checks that memory contents fit in the `size` bytes requested.
fn memory(reply: Reply, size: u8) -> Result<u64, Error> {
    let v = number(reply)?;
    if mask(v, size) != v {
        return Err(Error::BadReply);
    }
    Ok(v)
}

/// Completes the operation waiting for `reply`.
fn answer(expr: &[u8], st: State, reply: Reply) -> Result<Outcome, Error> {
    let p = st.pending;
    let mut s = st;
    s.pending = Pending::Nothing;
    match p {
        Pending::Nothing => Err(Error::UnexpectedReply),
        Pending::Push(add) => {
            let v = number(reply)?;
            proceed(push_generic(s, v.wrapping_add(add))?)
        }
        Pending::Load(n) => {
            let v = memory(reply, n)?;
            proceed(push_generic(s, v)?)
        }
        Pending::LoadTyped(n, ty) => {
            let v = memory(reply, n)?;
            proceed(push(
                s,
                Value {
                    bits: mask(v, ty.size),
                    ty,
                },
            )?)
        }
        Pending::ConstType(t, off, n) => {
            let ty = base_type(s, t, reply)?;
            if ty.size != n {
                return Err(Error::BadSize);
            }
            let v = le_bytes(expr, off, n)?;
            proceed(push(s, Value { bits: v, ty })?)
        }
        Pending::RegvalType(r, t) => {
            let ty = base_type(s, t, reply)?;
            need(s, Pending::RegvalValue(ty), Request::Register { reg: r })
        }
        Pending::RegvalValue(ty) => {
            let v = number(reply)?;
            proceed(push(
                s,
                Value {
                    bits: mask(v, ty.size),
                    ty,
                },
            )?)
        }
        Pending::DerefType(t, n, addr, space, x) => {
            let ty = base_type(s, t, reply)?;
            if n > ty.size {
                return Err(Error::BadSize);
            }
            load(s, Pending::LoadTyped(n, ty), addr, space, n, x)
        }
        Pending::Convert(t) => {
            let ty = base_type(s, t, reply)?;
            let (s2, v) = pop(s)?;
            proceed(push(s2, convert(v, ty, s2.op)?)?)
        }
        Pending::Reinterpret(t) => {
            let ty = base_type(s, t, reply)?;
            let (s2, v) = pop(s)?;
            proceed(push(s2, reinterpret(v, ty)?)?)
        }
        Pending::Call => answer_call(s, reply),
    }
}

fn answer_call(st: State, reply: Reply) -> Result<Outcome, Error> {
    match reply {
        Reply::CallBody => {
            if st.depth >= CALL_DEPTH {
                return Err(Error::CallDepth);
            }
            let mut s = st;
            s.calls[s.depth] = s.pc;
            s.depth += 1;
            s.pc = 0;
            proceed(s)
        }
        Reply::CallEmpty => proceed(st),
        Reply::Unavailable => Err(Error::Unavailable),
        _ => Err(Error::UnexpectedReply),
    }
}

// ---------------------------------------------------------------------------
// The end of an expression

/// The active expression has ended.
fn finish(st: State) -> Result<Outcome, Error> {
    if st.depth > 0 {
        // Return from a DW_OP_call*.
        if !matches!(st.loc, LocKind::Memory) {
            return Err(Error::BadLocation);
        }
        if st.depth > CALL_DEPTH {
            return Err(Error::CallDepth);
        }
        let mut s = st;
        s.depth -= 1;
        s.pc = s.calls[s.depth];
        return proceed(s);
    }
    let location = match st.mode {
        Mode::Value => Location::Value(peek(st, 0)?),
        Mode::Location => final_location(st)?,
    };
    Ok(Outcome::Done(Finished {
        location,
        uninit: st.uninit,
    }))
}

fn final_location(st: State) -> Result<Location, Error> {
    if st.pieces > 0 {
        if matches!(st.loc, LocKind::Memory) && st.len == st.piece_len {
            return Ok(Location::Pieces(st.pieces));
        }
        return Err(Error::BadLocation);
    }
    match st.loc {
        LocKind::Memory => {
            if st.len == 0 {
                Ok(Location::Empty)
            } else {
                Ok(Location::Memory(integral(peek(st, 0)?)?))
            }
        }
        LocKind::StackValue => Ok(Location::Value(peek(st, 0)?)),
        LocKind::Register(r) => Ok(Location::Register(r)),
        LocKind::Bytes(o, n) => Ok(Location::Bytes(o, n)),
        LocKind::ImplicitPointer(d, o) => Ok(Location::ImplicitPointer(d, o)),
    }
}

// ---------------------------------------------------------------------------
// Driver

/// The operations allowed after a location operation: pieces (and
/// `DW_OP_GNU_uninit`).
fn may_follow_location(op: Op) -> bool {
    matches!(op, Op::Piece(_) | Op::BitPiece(_, _) | Op::Uninit)
}

/// Executes one operation of `expr` (the expression active at
/// `st.depth()`), or consumes `reply` to the outstanding request. See the
/// module documentation for the protocol.
pub fn step(expr: &[u8], st: State, reply: Reply) -> Result<Outcome, Error> {
    let steps = match st.steps.checked_add(1) {
        Some(n) => n,
        None => return Err(Error::StepLimit),
    };
    let mut s = st;
    s.steps = steps;
    if s.waiting() {
        return answer(expr, s, reply);
    }
    match reply {
        Reply::None => {}
        _ => return Err(Error::UnexpectedReply),
    }
    if s.pc == expr.len() {
        return finish(s);
    }
    let code = read::u8_at(expr, s.pc)?;
    let (op, next) = op_at(expr, s.pc, s.enc)?;
    if !matches!(s.loc, LocKind::Memory) && !may_follow_location(op) {
        // A location operation must be followed by a piece or the end.
        return Err(Error::BadLocation);
    }
    s.pc = next;
    s.op = code;
    exec(expr, s, code, op)
}

/// Calls `step` until it returns anything but `Continue`, at most `fuel`
/// times; passes `reply` to the first call and `Reply::None` after that.
/// Returns `Error::OutOfFuel` when the fuel is used up (an expression may
/// loop forever with a backward `DW_OP_skip`).
pub fn run(expr: &[u8], st: State, reply: Reply, fuel: u64) -> Result<Outcome, Error> {
    let mut s = st;
    let mut r = reply;
    let mut left = fuel;
    while left > 0 {
        match step(expr, s, r)? {
            Outcome::Continue(n) => {
                s = n;
                r = Reply::None;
                left -= 1;
            }
            other => return Ok(other),
        }
    }
    Err(Error::OutOfFuel)
}
