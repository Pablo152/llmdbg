//! C and C++ expressions for the debugger's `print` and for probe
//! conditions and captures (PRD F-30, F-34): parse once, type-check against
//! the DWARF types of the program, then evaluate as often as needed against
//! new target states.
//!
//! Like `ldb-expr` and `ldb-fmt`, everything here is a pure request/reply
//! state machine (PRD 7.1): the crate never reads the target. Compiling
//! asks the caller for identifiers, named types and other units;
//! evaluating asks for identifiers' locations, memory and registers. Every
//! reply is validated: a wrong or hostile reply gives an error, never a
//! panic.
//!
//! # Usage: wiring `ldb print <expr> [--frame F]` in the shell
//!
//! ```text
//! // 1. Compile, in the context of the frame's unit (ldb_fmt::Ctx of the unit
//! //    holding the frame's function: the same context `vars::render` builds).
//! let lang = if cxx { LANG_CXX } else { LANG_C };
//! let mut c = compile::Compiler::new(text.as_bytes(), lang)?;  // syntax errors here
//! let mut ctx = frame_unit_ctx;           // ldb_fmt::Ctx
//! let mut reply = Reply::None;
//! loop {
//!     match compile::run(ctx, &mut c, reply, 10_000)? {
//!         compile::Outcome::Done => break,
//!         compile::Outcome::Continue => reply = Reply::None,
//!         compile::Outcome::Need(Request::Ident { id }) => {
//!             // c.expr.ident(id): `x`, `ns::C::m`, `this`. Look it up as `print <name>`
//!             // does today: ldb-scope's variables of the frame (innermost scope
//!             // first, by name), then a global of that name (symbol index).
//!             // At compile time only the type matters; `loc` may be Unavailable.
//!             reply = match lookup(name) {
//!                 Local(v)  => Reply::Var { ty: type_ref(v.ty), global: false, loc: VarLoc::Unavailable(UA_OTHER) },
//!                 Global(g) => Reply::Var { ty: type_ref(g.ty), global: true,  loc: VarLoc::Unavailable(UA_OTHER) },
//!                 Function(addr) => Reply::Function { addr },
//!                 None => Reply::NotFound,
//!             };
//!         }
//!         compile::Outcome::Need(Request::Type { id }) => {
//!             // let (tag, name) = c.expr.type_name(id): a struct/union/enum/class tag
//!             // (TG_*) and a (qualified) name: the symbol index's types by name.
//!             reply = match index_type(tag, name) { Some(t) => Reply::Type(t), None => Reply::NotFound };
//!         }
//!         compile::Outcome::Need(Request::Complete { decl }) => {
//!             // A structure only declared in this unit: its definition elsewhere
//!             // (same qualified name, not a declaration), or NotFound.
//!         }
//!         compile::Outcome::Need(Request::Unit { .. } | Request::UnitOf { .. } | Request::Signature { .. }) => {
//!             // Exactly ldb-fmt's unit requests (vars::render_root answers them):
//!             // switch `ctx` to that unit and reply Reply::Unit, or Reply::Unavailable.
//!         }
//!         _ => reply = Reply::Unavailable,
//!     }
//! }
//! let expr = c.expr;                       // keep it (probes: evaluate it at every hit)
//!
//! // 2. Evaluate against the stopped frame (no DWARF needed).
//! let mut st = eval::start(&expr);
//! let mut reply = Reply::None;
//! let value = loop {
//!     match eval::run(&expr, &mut st, reply, 10_000)? {
//!         eval::Outcome::Done(v) => break v,
//!         eval::Outcome::Continue => reply = Reply::None,
//!         eval::Outcome::Need(Request::Ident { id }) => {
//!             // Same lookup; now with the location at this pc: ldb-scope's
//!             // `Var::loc`, evaluated with ldb-expr exactly as `Eval::locate`
//!             // does (Located::Memory(a) -> VarLoc::Memory(a); Located::Direct(bytes)
//!             // -> VarLoc::Bytes{..} (at most MAX_IMM bytes); Unavailable(why) ->
//!             // VarLoc::Unavailable(UA_*)). A global: VarLoc::Memory(address + bias).
//!         }
//!         eval::Outcome::Need(Request::Memory { addr, size }) => {
//!             // reply Reply::Memory { data, len } with the bytes read (len < size if
//!             // unreadable from addr + len on), or Reply::Unavailable.
//!         }
//!         eval::Outcome::Need(Request::Register { reg }) => {
//!             // DWARF register number of the selected frame (frames::PhysFrame regs);
//!             // REG_EFLAGS, REG_FS_BASE, REG_GS_BASE, REG_ORIG_RAX from the thread.
//!             // Reply::Register(v) or Reply::Unavailable.
//!         }
//!         _ => reply = Reply::Unavailable,
//!     }
//! };
//!
//! // 3. Display with ldb-fmt (keeps the budget, handles `#vN` and `ldb more`).
//! match show::plan(&expr, &value)? {
//!     show::Show::Fmt(root) => {
//!         // direct bytes for a value not in memory: value.bytes(); then exactly
//!         // vars::render_root(elf, idx, unit, root, direct, config(cxx, Style::Full), budget, mem)
//!         // and register_handles() for the #vN handles.
//!     }
//!     show::Show::Text => { let n = show::text(&expr, &value, &mut buf); /* buf[..n] */ }
//!     show::Show::TextCstr(root) => { /* show::text, a space, then render_root(root) */ }
//! }
//! // Errors (compile or eval): show::message(&expr_text, err, &mut buf) gives
//! // gdb-like text; err.start..err.end is the offending column range.
//! ```
//!
//! # Language
//!
//! C expression syntax with the C++ additions a debugger needs:
//!
//! * primaries: identifiers, qualified names (`ns::Class::member`, `this`),
//!   integer literals (decimal, `0x`, `0b`, octal; `u`/`l`/`ll` suffixes;
//!   typed by the C rules for LP64), character literals (`'a'`, `'\n'`,
//!   `'\x41'`, typed `char` as in gdb), floating literals (`1.5`, `1e-3`,
//!   `2.5f`, `1.5L`), `true`, `false`, `nullptr`, `NULL` (when no variable
//!   has that name), registers `$rax` ... `$r15`, `$eax` ...,
//!   `$rip`/`$pc`, `$rsp`/`$sp`, `$rbp`/`$fp`, `$eflags`, `$fs_base`,
//!   `$gs_base`, `$orig_rax`; string literals parse but are rejected by
//!   the checker (they would need target memory);
//! * postfix `.` and `->` (members of anonymous structures and unions and
//!   of base classes are found), `[]` (also `i[a]`);
//! * on C++ standard-library objects (libstdc++, recognised by ldb-cxx from
//!   the DWARF layout): `v[i]` on `std::vector` (also `vector<bool>`),
//!   `std::array`, `std::span`, `std::deque`, `std::string` and
//!   `std::string_view` (a character), checked against the container's
//!   length; `*p`, `p->m` and `p[i]` on `std::unique_ptr` and
//!   `std::shared_ptr`; `*o` and `o->m` on an engaged `std::optional`. The
//!   result is the element (an lvalue: `v[i].m`, `&v[i]`, `v[i]->m`, and
//!   `v[i]@n` within the container for the contiguous kinds);
//! * prefix `* & - + ! ~`, casts `(type)x` and `static_cast<type>(x)`
//!   (also `reinterpret_cast`, `const_cast`), `sizeof x`, `sizeof(type)`;
//! * binary `* / % + - << >> < > <= >= == != & ^ | && ||` (short-circuit),
//!   `?:`, and gdb's artificial array `x@n` (between shifts and `+ -` in
//!   precedence, as in gdb; only as the outermost operation).
//!
//! Type names in casts and `sizeof`: C base types in any keyword order,
//! `struct`/`union`/`enum`/`class` names, typedef and class names
//! (qualified), each with `*` levels and `const`/`volatile`. `(name)`
//! followed by `* & + -` and `sizeof(name)` are ambiguous in C; the
//! compiler asks whether `name` is a type (`Request::Type`) before parsing.
//!
//! Rejected with a clear error: assignment (`=`, `+=`, ...), `++`, `--`,
//! function and method calls (`v.size()`), the comma operator,
//! `.*`/`->*`, `dynamic_cast`, templates in names beyond what DWARF spells,
//! lookup by key in maps and sets, and indexing the other containers
//! (lists, sets).
//!
//! C++ containers in expressions: the checker recognises the container
//! (`ldb_cxx::recognize`, in the unit of its type) and keeps the layout in
//! the `Expr` (`Expr::cxs`); the evaluator drives an `ldb_cxx::view` over
//! the object (its reads become `Request::Memory`, or reads of the bytes of
//! a value not in memory), checks the summary, and asks
//! `ldb_cxx::view::element` or `target` where the element or the held value
//! is. An index at or past the length (or negative) is
//! `Kind::IndexRange`/`IndexNegative`, a container whose fields are
//! inconsistent `Kind::Corrupt` (with ldb-cxx's problem), a null smart
//! pointer or empty optional `Kind::NoValue`: nothing is read silently.
//!
//! # Types
//!
//! Integers follow C: integer promotions and the usual arithmetic
//! conversions (LP64, as gdb's `binop_promote`), wrapping arithmetic,
//! signed or unsigned division, shifts and comparisons by type. Pointer
//! arithmetic scales by the pointee size (`void *` and function pointers by
//! 1, as gdb); arrays decay to pointers; `p - q` divides by the element
//! size. C++ references are followed wherever they are used as operands.
//! Enumerations are integers of their underlying type. Comparisons and
//! `!`, `&&`, `||` give `int` in C and `bool` in C++; `sizeof` gives
//! `unsigned long` (gdb says `int`). As in gdb: a shift by a negative count
//! or by at least the width gives 0, `*n` of an integer reads an `int` at
//! address `n`, and a decimal literal above `LONG_MAX` is `unsigned long`.
//! Incomplete structures are completed through `Request::Complete`.
//!
//! Identifiers are looked up as gdb does: the caller's answer (locals, then
//! globals); in C++ a member of `*this` before a global; when the caller
//! knows no such name, an enumerator (of an enumeration operand already on
//! the stack, of the frame unit's top-level enumerations, or `E::name`
//! through `Request::Type` for `E`), a member of `*this`, then `NULL`.
//!
//! Floating point (`float`, `double`, `long double` = x87, `_Float128`):
//! literals are rounded correctly to their type; comparisons (also with
//! integers, converted to the float type as in C), `!`, `&&`, `||`, unary
//! `-`, and casts between floats and integers are exact. Float `+ - * /`
//! are not supported (`Kind::FloatArith`).
//!
//! Not supported: integer arithmetic wider than 64 bits (`__int128` values
//! print but do not compute), virtual base classes, static members through
//! an object (use `Class::name`), pointers to members, vector registers,
//! sub-arrays of arrays with three or more dimensions as results.
//!
//! # Compile once, evaluate many
//!
//! `compile::Compiler` parses (after asking about ambiguous names) and
//! checks every node, reading type DIEs through `ldb_fmt::ty` and asking
//! for identifiers' types; the result is an `Expr` holding each node's
//! static type and class (sizes, offsets, scales, signedness). Evaluation
//! (`eval`) needs no DWARF at all: per run it asks for each identifier's
//! location (once per identifier), memory and registers, and every `step`
//! does one bounded piece of work; `eval::run` takes a fuel bound.
//!
//! # Results
//!
//! An evaluation ends in a `eval::Value`: its type, and where it is
//! (target memory, or bytes held in the value). `show::plan` says how to
//! display it: an `ldb_fmt::Root` for ldb-fmt (a DWARF type, in memory or
//! as direct bytes; `x@n` as `Root::count`), or text written by
//! `show::text` for values whose type DWARF does not spell (arithmetic
//! results, `&x`, casts to primitive types), optionally followed by the C
//! string a synthetic `char *` points to (an ldb-fmt `cstr` root).
//!
//! A type reference from ldb-scope maps to `TypeRef` as in `vars::render`
//! (`REF_UNIT`/`REF_INFO` -> `TypeRef::Info`, or `Types` in a type-unit
//! section; `REF_SIG8` -> `Sig`; `REF_SUP` -> `Sup`).
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_match,
    clippy::collapsible_else_if,
    clippy::collapsible_if,
    clippy::needless_bool,
    clippy::len_zero,
    clippy::too_many_arguments,
    clippy::needless_return,
    clippy::match_like_matches_macro,
    clippy::comparison_chain,
    clippy::manual_saturating_arithmetic,
    // Spelled out for Aeneas (`div_ceil` is not known to translate).
    clippy::manual_div_ceil,
    clippy::implicit_saturating_sub,
    clippy::implicit_saturating_add,
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or,
    clippy::manual_map,
    clippy::question_mark,
    clippy::single_match,
    clippy::if_same_then_else,
    clippy::large_enum_variant,
    clippy::needless_range_loop,
    clippy::new_ret_no_self,
    clippy::result_large_err
)]

pub mod arith;
pub mod check;
pub mod compile;
pub mod consts;
pub mod dw;
pub mod eval;
pub mod expr;
pub mod fp;
pub mod lex;
pub mod parse;
pub mod show;
pub mod types;

pub use expr::{Cls, Cx, Expr, Node, Span, TName, Ty};
pub use ldb_fmt::TypeRef;

/// What went wrong. `Error::start..end` is the byte range of the expression
/// text it is about (0..0 if none); `aux` carries an address, a register
/// number or a reason, depending on the kind. For the C++ container kinds
/// (`IndexRange`, `IndexNegative`, `Corrupt`, `NoValue`, `CxxUnsupported`)
/// `what` is the container kind (`ldb_cxx::consts::KIND_*`) and:
/// `IndexRange`/`IndexNegative` `aux` the length and `aux2` the index;
/// `Corrupt` `aux` the address and `aux2` the problem (`PR_*`);
/// `CxxUnsupported` `aux` the operation (`CXOP_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    pub start: u16,
    pub end: u16,
    pub aux: u64,
    pub aux2: u64,
    pub what: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    // Syntax.
    Empty,
    TooLong,
    BadChar,
    BadNumber,
    NumberTooLarge,
    BadEscape,
    Unterminated,
    UnknownRegister,
    ExpectedOperand,
    ExpectedOperator,
    ExpectedMember,
    Unbalanced,
    MissingColon,
    Assignment,
    IncDec,
    Call,
    Comma,
    BadTypeName,
    TypeAsValue,
    MemberPointer,
    DynamicCast,
    TooComplex,
    TooDeep,
    // Types.
    NoSymbol,
    NoType,
    NoMember,
    NotStruct,
    NotPointer,
    NotLvalue,
    NotScalar,
    NotInteger,
    BadOperands,
    VoidValue,
    Incomplete,
    FloatArith,
    Wide,
    BitfieldAddr,
    VirtualBase,
    StaticMember,
    SubArray,
    AtNotLast,
    BadCast,
    StringLiteral,
    Unsupported,
    TypeUnavailable,
    BadDwarf,
    /// A method call (`v.size()`).
    MethodCall,
    /// An operation a recognised C++ container does not have (`m[k]` on a
    /// map, `*v`, `d[i]@n` on a deque).
    CxxUnsupported,
    // Evaluation.
    NotInMemory,
    AtCount,
    DivZero,
    Memory,
    Register,
    OptimizedOut,
    Stale,
    OutOfFuel,
    /// A container index at or past the length.
    IndexRange,
    /// A negative container index.
    IndexNegative,
    /// A container whose fields are inconsistent (ldb-cxx's `PR_*`).
    Corrupt,
    /// A null smart pointer or an optional without a value.
    NoValue,
    // Protocol.
    UnexpectedReply,
    BadReply,
    WrongUnit,
    BadContext,
    StepLimit,
    Finished,
    NotCompiled,
}

/// An error of `kind` about `start..end`.
pub fn err(kind: Kind, start: u16, end: u16) -> Error {
    Error {
        kind,
        start,
        end,
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

/// An error of `kind` about no particular place.
pub fn err0(kind: Kind) -> Error {
    Error {
        kind,
        start: 0,
        end: 0,
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

/// An error at a byte range given as `usize` (clamped).
pub fn err_at(kind: Kind, start: usize, end: usize) -> Error {
    Error {
        kind,
        start: clamp16(start),
        end: clamp16(end),
        aux: 0,
        aux2: 0,
        what: 0,
    }
}

pub fn clamp16(v: usize) -> u16 {
    if v > 0xffff {
        0xffff
    } else {
        v as u16
    }
}

/// Something the compiler or the evaluator needs from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Identifier `id` (`Expr::ident(id)`): its type (compiling), its type
    /// and location (evaluating). Answer `Reply::Var`, `Reply::Function` or
    /// `Reply::NotFound`.
    Ident { id: u8 },
    /// Type name `id` (`Expr::type_name(id)`). Answer `Reply::Type` or
    /// `Reply::NotFound`.
    Type { id: u8 },
    /// The definition of the structure declared (only) at `decl`. Answer
    /// `Reply::Type` or `Reply::NotFound`.
    Complete { decl: TypeRef },
    /// Pass the context of the unit at section offset `offset` of `src`
    /// (as `ldb_fmt::Request::Unit`). Answer `Reply::Unit` or
    /// `Reply::Unavailable`.
    Unit { src: u8, offset: u64 },
    /// Pass the context of the unit of `src` holding the DIE at `die`.
    UnitOf { src: u8, die: u64 },
    /// Pass the context of the type unit with signature `sig`.
    Signature { sig: u64 },
    /// `size` (at most `MAX_READ`) bytes of target memory at `addr`.
    /// Answer `Reply::Memory` or `Reply::Unavailable`.
    Memory { addr: u64, size: u8 },
    /// A register of the selected frame (DWARF number, or `REG_ORIG_RAX`).
    /// Answer `Reply::Register` or `Reply::Unavailable`.
    Register { reg: u64 },
}

/// Where a variable is.
#[derive(Debug, Clone, Copy)]
pub enum VarLoc {
    /// At this address in target memory.
    Memory(u64),
    /// Its bytes (a register, a constant, pieces): `data[..len]`, `len` at
    /// most `MAX_IMM`.
    Bytes {
        data: [u8; consts::MAX_IMM],
        len: u8,
    },
    /// Not available here (`UA_*`).
    Unavailable(u8),
}

/// The answer to the previous request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// No request is outstanding.
    None,
    /// A variable of type `ty`; `global` if it was not found in the
    /// frame's scopes (then, in C++, a member of `*this` of that name wins,
    /// as in gdb). `loc` is ignored while compiling.
    Var {
        ty: TypeRef,
        global: bool,
        loc: VarLoc,
    },
    /// A function at `addr` (ignored while compiling).
    Function { addr: u64 },
    /// A type.
    Type(TypeRef),
    /// The context passed now is the unit asked for.
    Unit,
    /// `data[..len]` are the bytes at the address asked for; `len` below
    /// the size asked means the rest is unreadable.
    Memory {
        data: [u8; consts::MAX_READ],
        len: u8,
    },
    /// A register's value.
    Register(u64),
    /// No such name.
    NotFound,
    /// The caller cannot answer.
    Unavailable,
}

/// Maps an ldb-fmt error (DWARF reading) to this crate's.
pub fn fmt_error(e: ldb_fmt::Error) -> Error {
    match e {
        ldb_fmt::Error::NoType => err0(Kind::TypeUnavailable),
        _ => err0(Kind::BadDwarf),
    }
}

/// Maps an ldb-fmt result.
pub fn fmt<T>(r: Result<T, ldb_fmt::Error>) -> Result<T, Error> {
    match r {
        Ok(x) => Ok(x),
        Err(e) => Err(fmt_error(e)),
    }
}

/// Maps an ldb-cxx result (its only error is malformed DWARF).
pub fn cxx<T>(r: Result<T, ldb_cxx::Error>) -> Result<T, Error> {
    match r {
        Ok(x) => Ok(x),
        Err(_) => Err(err0(Kind::BadDwarf)),
    }
}
