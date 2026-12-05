//! Pure answers for a debugger's "where am I and what can I see" questions:
//!
//! 1. `scope`: the scopes and variables visible at a pc, innermost scope
//!    first, with each variable's location *at that pc* (an expression, a
//!    constant, a static address, or "optimized out") and the frame base.
//! 2. `lines::line_addresses`: the addresses where a breakpoint for
//!    `file:line` goes, and `lines::row_at`: the line-table row covering an
//!    address.
//! 3. `lines::after_prologue`: the address of a function breakpoint (after
//!    the prologue), with the rule that produced it.
//!
//! Nothing here evaluates expressions (that is `ldb-expr`), reads target
//! memory or formats values. Everything is a pure function of the debug
//! sections; nothing allocates.
//!
//! # Variables in scope (`scope`)
//!
//! A resumable cursor like `ldb_symbols::scan`: `scope::next_item` returns
//! one `Item` per call and the plain `ScopeState` to resume from; the only
//! other memory is the caller's `&mut [PathEntry]` stack, one entry per scope
//! on the path from the function to the innermost scope containing the pc
//! (the nesting depth, typically under 10; a deeper path gives
//! `Error::TooDeep`). `scope::fill` is the batch form.
//!
//! Order: for each scope from the innermost outwards, a `Item::Scope` record,
//! then one `Item::Var` per `DW_TAG_variable`, `DW_TAG_formal_parameter` and
//! `DW_TAG_unspecified_parameters` of that scope, then (for concrete
//! instances of inline functions) the variables of the abstract instance
//! that no concrete DIE refers to, flagged `VF_INHERITED` (gdb shows those
//! too). The last scope is the out-of-line function (`SCOPE_FUNCTION`, depth
//! 0); every `SCOPE_INLINED` scope ends an inline frame (gdb's frame
//! boundaries: frame 0 is the scopes up to the first inlined call or
//! function, frame 1 the next ones, ...); `Scope::frame` names the
//! out-of-line function. Variables declared after the pc in their block
//! are reported (DWARF scope, as gdb). Lexical blocks without address
//! attributes are transparent: their variables belong to the enclosing
//! scope, as in gdb. An inlined call whose code was optimised away but
//! which has an empty range at its entry pc holds that one pc (`low ==
//! high`), as in gdb 16+, unless a sibling scope really contains it. A
//! nested function (GNU C, a GCC C++ lambda) containing the pc is its own
//! frame: the walk ends with it.
//!
//! Names, types, declaration lines and locations are taken from the DIE
//! itself or, when absent, from its `DW_AT_abstract_origin` /
//! `DW_AT_specification` chain within the unit (nearest DIE wins, as gdb's
//! `dwarf2_attr`). A chain that leaves the unit (`DW_FORM_ref_addr` into
//! another unit, a supplementary file, a type signature) stops there and is
//! reported in `pending`; the caller resolves it with `attrs::describe` in
//! the other unit.
//!
//! Locations are chosen for the given pc: an `exprloc` as is, a location
//! list's entry covering the pc (or its default entry), `DW_AT_const_value`
//! when there is no `DW_AT_location`. Pass the pc of the frame: for caller
//! frames that is the return address minus one, as for unwinding.
//!
//! Start the walk at the subprogram DIE the symbol index gives for the pc
//! (`ldb_symbols` code ranges); with 0 it searches the whole unit, which
//! reads every function body up to the one found.
//!
//! # Line breakpoints (`lines`)
//!
//! `line_addresses` matches the file by whole path components against the
//! line program's file table (`foo.c`, `src/foo.c` and `/abs/src/foo.c` all
//! match `/abs/src/foo.c`), then returns the first `is_stmt` address of each
//! contiguous run of rows with that line, over every sequence, sorted. If no
//! row has the line, the next greater line with code is used (as gdb does),
//! reported in `LineAddrs::line` with `exact == false`.
//!
//! `breakpoints::line_breakpoints` gives the addresses gdb uses for `break
//! file:line`: `line_addresses` with `every_row` (every statement row on
//! the line: a run can span two functions written on one line), then, per
//! address in order, the first address per innermost scope, minus a
//! non-exact line's address at the entry of a function or inlined call
//! that starts after the requested line (the line was between functions),
//! moved to the post-prologue address of its function when at or before it
//! (gdb keeps the entry there for GCC units with location lists: pass
//! `entry_only`). Against gdb on the test programs it gives gdb's locations
//! for every line except where gdb drops rows that a row of another file at
//! the same address follows (an artefact of gdb's line-table construction).
//!
//! `after_prologue` takes a function's entry and range end and returns, in
//! order of preference: the first row in the range marked `prologue_end`
//! (`RULE_PROLOGUE_END`; clang); the first statement row after the entry
//! whose line differs from the entry row's (`RULE_SECOND_LINE`; GCC -O0);
//! the first statement row after the entry (`RULE_SECOND_ROW`; functions
//! written on one line); the entry (`RULE_ENTRY`).
//!
//! # Usage
//!
//! ```text
//! // Daemon, after a stop at pc (file address = runtime pc - load bias):
//! let r = Resolver { unit, secs, bases, src: SRC_INFO };   // ldb_symbols::attrs
//! let mut path = [scope::EMPTY_ENTRY; 32];
//! let mut st = scope::start(pc, function_die);   // or 0: search the unit
//! while let Some((item, next)) = scope::next_item(r, st, &mut path)? {
//!     match item {
//!         Item::Scope(s) => { /* s.kind, s.depth, s.name, s.frame_base, s.call_line */ }
//!         Item::Var(v) => {
//!             // v.name: name_bytes(name_sections, v.name); v.ty: type DIE for ldb-fmt
//!             // v.loc: Loc::Expr(e) -> evaluate expr_bytes(secs, e) with ldb-expr
//!             // (frame base: the function's Scope::frame_base)
//!         }
//!     }
//!     st = next;
//! }
//! // break file.c:42, in each unit whose line program has the file
//! // (lines::matching_files(p, b"file.c", comp_dir)?.count > 0)
//! let p = LineProgram::parse(debug_line, stmt_list, line_str, str)?;
//! let (mut addrs, mut seen) = ([0u64; 256], [0u64; 256]);
//! let got = breakpoints::line_breakpoints(r, p, b"file.c", comp_dir, 42, gcc_with_loclists,
//!                                         &mut path, &mut addrs, &mut seen)?;
//! // addrs[..got.count], got.line (the line used), got.exact, got.more
//! // break func: entry and end of the function's range (symbol index)
//! let pe = lines::after_prologue(p, p.program_offset(), entry, end)?;
//! ```
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_match,
    clippy::collapsible_else_if,
    clippy::collapsible_if,
    clippy::len_zero,
    clippy::needless_bool,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::manual_swap,
    clippy::implicit_saturating_sub,
    // Spelled out for Aeneas: `saturating_*` and `unwrap_or_default` are not
    // known to translate.
    clippy::manual_saturating_arithmetic,
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or
)]

pub mod attrs;
pub mod breakpoints;
pub mod lines;
pub mod scope;

pub use ldb_symbols::attrs::Resolver;
pub use ldb_symbols::NameRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// An error from the DWARF decoder.
    Dwarf(ldb_dwarf::Error),
    /// An error from the line-program decoder.
    Line(ldb_line::Error),
    /// An error from the index helpers (name and reference resolution).
    Index(ldb_symbols::Error),
    /// The caller's path stack is smaller than the scope nesting at the pc.
    TooDeep,
    /// A scope state does not fit the path stack it was given.
    BadState,
    /// A cursor did not advance (unreachable for well-formed input).
    NoProgress,
    /// The given function does not contain the pc.
    NotInScope,
    /// The given start DIE is not a `DW_TAG_subprogram`.
    BadStart,
}

/// The one `From` impl (Aeneas names `From<_>` impls by the source type's
/// last path segment; the other crates' errors are also called `Error`).
impl From<ldb_dwarf::Error> for Error {
    fn from(e: ldb_dwarf::Error) -> Error {
        Error::Dwarf(e)
    }
}

/// Maps an `ldb_line` result.
pub(crate) fn line<T>(r: Result<T, ldb_line::Error>) -> Result<T, Error> {
    match r {
        Ok(x) => Ok(x),
        Err(e) => Err(Error::Line(e)),
    }
}

/// Maps an `ldb_symbols` result.
pub(crate) fn index<T>(r: Result<T, ldb_symbols::Error>) -> Result<T, Error> {
    match r {
        Ok(x) => Ok(x),
        Err(e) => Err(Error::Index(e)),
    }
}

// ---------------------------------------------------------------------------
// Records

/// A DIE reference: `kind` is one of `ldb_symbols::REF_*`. `REF_UNIT`: the
/// `.debug_info` section offset of a DIE in the unit the record was read
/// from. `REF_INFO`: a section offset in another unit. `REF_SIG8`: a type
/// signature. `REF_SUP`: an offset in the supplementary file. `REF_NONE`: no
/// reference; `REF_INVALID`: a reference that points nowhere usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DieRef {
    pub kind: u8,
    pub offset: u64,
}

pub const NO_REF: DieRef = DieRef {
    kind: ldb_symbols::REF_NONE,
    offset: 0,
};

/// Where an expression's bytes are (`Expr::sec`).
pub const EXPR_INFO: u8 = 1;
/// `.debug_loc` (DWARF 4 location lists).
pub const EXPR_LOC: u8 = 2;
/// `.debug_loclists` (DWARF 5 location lists).
pub const EXPR_LOCLISTS: u8 = 3;

/// A DWARF expression: `len` bytes at `off` in the section `sec`
/// (`EXPR_*`), valid for pcs in `[begin, end)` (`0, u64::MAX` for an
/// `exprloc`, the list entry's range for a location list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expr {
    pub sec: u8,
    pub off: usize,
    pub len: usize,
    pub begin: u64,
    pub end: u64,
}

/// A location at one pc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loc {
    /// No location here: no `DW_AT_location` and no `DW_AT_const_value`, an
    /// empty expression, or no location list entry covers the pc.
    OptimizedOut,
    /// An expression to evaluate (with `ldb-expr`).
    Expr(Expr),
    /// A fixed address (the expression is exactly `DW_OP_addr a` or
    /// `DW_OP_addrx i`): a file address, before load bias.
    Address(u64),
    /// `DW_AT_const_value` of a `data`/`udata` form (sign from the type).
    Const(u64),
    /// `DW_AT_const_value` of `DW_FORM_sdata` or `implicit_const`.
    ConstSigned(i64),
    /// `DW_AT_const_value` of `DW_FORM_data16`: low and high halves.
    Const16(u64, u64),
    /// `DW_AT_const_value` block: offset and length in `.debug_info`.
    ConstBlock(usize, usize),
    /// `DW_AT_const_value` string.
    ConstString(NameRef),
    /// The attribute has a form this crate does not interpret, or its
    /// location list cannot be read.
    Invalid,
}

/// `Scope::kind`.
pub const SCOPE_FUNCTION: u8 = 1;
pub const SCOPE_INLINED: u8 = 2;
pub const SCOPE_BLOCK: u8 = 3;

/// One scope containing the pc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    /// `SCOPE_*`.
    pub kind: u8,
    /// 0 for the out-of-line function, one more per enclosing scope.
    pub depth: u32,
    /// Section offset of the scope's DIE.
    pub die: u64,
    /// Section offset of the out-of-line function (depth 0) this scope is in.
    pub frame: u64,
    /// `DW_AT_abstract_origin`: for an inlined call, the abstract function.
    pub origin: DieRef,
    /// The function's name (functions and inlined calls), resolved through
    /// the origin/specification chain.
    pub name: NameRef,
    pub linkage: NameRef,
    pub decl_file: u64,
    pub decl_line: u64,
    /// Call site of an inlined call (0 otherwise).
    pub call_file: u64,
    pub call_line: u64,
    pub call_column: u64,
    /// The address range of the scope that contains the pc.
    pub low: u64,
    pub high: u64,
    /// `DW_AT_entry_pc`, else `DW_AT_low_pc`, else the first range's start.
    pub entry: u64,
    /// `DW_AT_frame_base` at the pc (functions only; `OptimizedOut` if absent).
    pub frame_base: Loc,
    /// The first reference of the name chain that leaves the unit.
    pub pending: DieRef,
}

/// `Var::kind`.
pub const VAR_PARAMETER: u8 = 1;
pub const VAR_LOCAL: u8 = 2;
/// A variable with a static (or thread-local) address.
pub const VAR_STATIC: u8 = 3;
/// `DW_TAG_unspecified_parameters` (the `...` of a variadic function).
pub const VAR_UNSPECIFIED: u8 = 4;

/// `Var::flags`.
pub const VF_ARTIFICIAL: u32 = 0x1;
pub const VF_EXTERNAL: u32 = 0x2;
/// `DW_AT_declaration` on the DIE itself (a block-scope `extern`).
pub const VF_DECLARATION: u32 = 0x4;
/// Read from the abstract instance: no concrete DIE of the scope refers to it.
pub const VF_INHERITED: u32 = 0x8;
/// `decl_file` / `decl_line` were found.
pub const VF_HAS_DECL: u32 = 0x10;
/// A thread-local variable (the expression ends in a TLS operator).
pub const VF_TLS: u32 = 0x20;
pub const VF_ALL: u32 = 0x3f;

/// One variable, parameter or `...` marker of a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Var {
    /// `VAR_*`.
    pub kind: u8,
    /// `VF_*`.
    pub flags: u32,
    /// Depth and DIE of the scope it belongs to (as in its `Scope` record).
    pub depth: u32,
    pub scope: u64,
    /// Section offset of the variable's DIE (the abstract one if inherited).
    pub die: u64,
    pub name: NameRef,
    /// `DW_AT_type`, resolved through the chain.
    pub ty: DieRef,
    pub decl_file: u64,
    pub decl_line: u64,
    /// The location at the pc.
    pub loc: Loc,
    /// The first reference of the chain that leaves the unit.
    pub pending: DieRef,
}

/// One output of the scope cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Scope(Scope),
    Var(Var),
}

/// The bytes of an expression.
pub fn expr_bytes<'a>(secs: ldb_dwarf::Sections<'a>, e: Expr) -> Result<&'a [u8], Error> {
    let sec = match e.sec {
        EXPR_INFO => secs.info,
        EXPR_LOC => secs.loc,
        EXPR_LOCLISTS => secs.loclists,
        _ => return Err(Error::Dwarf(ldb_dwarf::Error::BadOffset)),
    };
    match ldb_bytes::read::sub(sec, e.off, e.len) {
        Ok(s) => Ok(s),
        Err(_) => Err(Error::Dwarf(ldb_dwarf::Error::Truncated)),
    }
}
