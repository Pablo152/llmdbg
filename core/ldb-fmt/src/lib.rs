//! Type-aware rendering of target values as text, under a hard output
//! budget (PRD F-25, principle 3: every response has a budget).
//!
//! The renderer is a pure request/reply state machine (PRD 7.1), like
//! `ldb-expr`: it never reads the target or a file. It reads type DIEs from
//! the unit the caller passes in a `Ctx`, and asks the caller for the rest:
//! another unit (`Request::Unit`, `Request::UnitOf`, `Request::Signature`)
//! and target memory (`Request::Memory`).
//!
//! # Usage
//!
//! ```text
//! // `ctx` describes the unit of the variable's DIE (its `Unit` with the
//! // caller-owned abbreviation index, the string sections, and for a value
//! // that is not in memory, its bytes in `ctx.direct`).
//! let root = Root::new(TypeRef::Unit(type_attr_offset), Loc::memory(addr));
//! let mut st = start(ctx, root, Config::DEFAULT, budget, out.len())?;
//! let mut reply = Reply::None;
//! loop {
//!     match step(ctx, st, reply, &mut out)? {
//!         Outcome::Continue(s) => { st = s; reply = Reply::None; }
//!         Outcome::Need(s, Request::Memory { addr, size }) => {
//!             st = s;
//!             reply = read_target(addr, size);       // Reply::Memory or Unavailable
//!         }
//!         Outcome::Need(s, unit_request) => {
//!             st = s;
//!             ctx = context_for(unit_request);       // and from now on pass it
//!             reply = Reply::Unit;                   // or Reply::Unavailable
//!         }
//!         Outcome::Done(sum) => break &out[..sum.len],
//!     }
//! }
//! ```
//!
//! `run` repeats `step` under a fuel bound and returns at the first request.
//!
//! A type reference from `ldb-scope` (`DieRef { kind, offset }`) maps to
//! `TypeRef::Info(offset)` for `REF_UNIT` and `REF_INFO` (`TypeRef::Types`
//! for a unit in DWARF 4 `.debug_types`), `TypeRef::Sig` for `REF_SIG8` and
//! `TypeRef::Sup` for `REF_SUP`; `start` finds out whether the DIE is in the
//! context's unit. `ldb more <handle>`: `handle::parse` gives the `Root`
//! (for a handle at `r`, pass the same direct bytes again).
//!
//! # Protocol
//!
//! * Pass the context of the unit last asked for (or the starting one) to
//!   every `step`. When a step returns `Request::Unit`/`UnitOf`/`Signature`,
//!   answer by passing the context of that unit with `Reply::Unit` (the
//!   state checks it is the right one: `Error::WrongUnit`), or
//!   `Reply::Unavailable` (the value is shown as `<type-unavailable>`).
//! * `Request::Memory { addr, size }` is answered with `Reply::Memory` whose
//!   first `len` bytes are the target bytes at `addr` (`len <= size`; fewer
//!   if the rest is unreadable), or `Reply::Unavailable` (nothing readable).
//! * Any other reply to a request, a reply with none outstanding, or no
//!   reply to one is `Error::UnexpectedReply`. Errors returned by `step` are
//!   protocol errors only: bad DWARF, missing types and unreadable memory are
//!   rendered in place (`<bad-dwarf>`, `<type-unavailable>`,
//!   `<unreadable@0x..>`) and rendering goes on.
//! * Each `step` does a bounded amount of work; the whole rendering takes a
//!   number of steps bounded by the budget, the size of the type DIEs and the
//!   limits in `Config`.
//!
//! # Budget
//!
//! The text is written to the caller's buffer, never more than
//! `min(budget, buffer length)` bytes (fixed by `start`), and is printable
//! ASCII plus newlines, so valid UTF-8. The result is `out[..summary.len]`
//! (bytes after it are scratch). If the text did not fit,
//! `summary.truncated` is set and the text ends with a truncation marker:
//! `...cut#<handle>` if it fits, else `...cut`, else `...` (a budget below 3
//! bytes gives an empty text). Room for the marker is reserved from the
//! start (`out::reserve_for`). Each `step` writes all of its text or none.
//!
//! # Text
//!
//! gdb-like, one line (`Config::structured` puts one member per line):
//! `{a = 1, b = {x = 2.5, s = "hi"}, p = (struct node *) 0x4052a0, e = RED|BLUE}`.
//! Integers in decimal, pointers and unmatched enum values in hex, floats in
//! the shortest text that reads back exactly (`float`), chars as `97 'a'`
//! (`u'..'`, `U'..'`, `L'..'` for the wide kinds), character arrays as
//! strings (trailing NULs dropped), runs of equal scalars as
//! `0 <repeats 40 times>`, flag enumerations as `A|B|0x8`, base classes as
//! `<Base> = {...}`, references as `@0xaddr: value` (followed: one level
//! deeper), pointers as `(type) 0xaddr` (type per `Config::pointer_types`)
//! and, if `Config::follow_char_ptr`, `(char *) 0xaddr "string"`.
//! Elisions (all start with `...`):
//!
//! * `...+N#H`: the remaining N members, elements or characters of this
//!   aggregate or string (`Config::max_elements`, `max_string`);
//! * `{...#H}`: a nested aggregate below `Config::max_depth`;
//! * `...#H`: the rest of a C string not ended within `max_string`;
//! * `{...?#H}`: an array of unknown bound (`H` renders one element; add a
//!   count, `H*N`, for N).
//!
//! C++ standard-library types that ldb-cxx recognises
//! (`Config::containers`, on by default) are shown as gdb's libstdc++
//! pretty printers show them: `std::vector of length 3, capacity 4 = {1, 2,
//! 3}`, `"text"`, `std::map with 2 elements = {[1] = "a", [2] = "b"}`,
//! `std::set with 2 elements = {"design", "lobby"}`, `std::unique_ptr<int> =
//! {get() = 0x..}`, `std::shared_ptr<int> (use count 2, weak count 1) =
//! {get() = 0x..}`, under the same budget, limits and handles (a container's
//! handle resumes at an element; a map element takes two path positions,
//! key and value). The views read memory through `Request::Memory` like
//! everything else. A container whose fields are inconsistent is shown as
//! `std::vector <corrupt:order> = ` and its members; a traversal that meets
//! corruption ends its elements with `<corrupt:what>` (`cycle@0x..`,
//! `link@0x..`, `size`, `depth`, `limit`, ...).
//!
//! `<...>` marks a value that could not be shown: `<unreadable@0xaddr>`,
//! `<bad-dwarf>`, `<type-unavailable>`, `<incomplete-type>`, `<void>`,
//! `<type-loop>`, `<unspecified>`, `<unsupported:what>` (`type`, `size`,
//! `vla`, `array`, `element`, `location`, `bit-field`).
//!
//! The handle of an elided part names the nearest enclosing aggregate that
//! is in memory (its type DIE and address) and the path from it; for a value
//! given as direct bytes, the root and the path from it. The handle after
//! `...cut#` always starts at the root.
//!
//! # Handles
//!
//! A handle names a value to render later, as text (see `handle`):
//! `T@L[*N][/p.p...]` where `T` is a type (`i<hex>`: DIE at that
//! `.debug_info` offset, `t<hex>`: `.debug_types`, `a<hex>`: supplementary
//! file, `g<hex>`: type signature), `L` a location (`0x<hex>` memory, `r`
//! the bytes the caller supplied for the root), `*N` an array of N objects of
//! type `T`, and `/p.p...` a resume path: positions (member ordinals, array
//! indices, character indices) of the first element to show at each nesting
//! level, earlier ones being shown as `...`. `str@0x<hex>` is a C string.
//! `handle::parse` turns one back into a `Root` for `start`.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_match,
    clippy::collapsible_else_if,
    clippy::needless_bool,
    clippy::len_zero,
    clippy::too_many_arguments,
    clippy::needless_return,
    clippy::match_like_matches_macro,
    clippy::comparison_chain,
    clippy::manual_saturating_arithmetic,
    // Spelled out for Aeneas: `div_ceil`, `saturating_*`, `unwrap_or_default`,
    // `Option::map` and `?` on `Option` are not known to translate.
    clippy::manual_div_ceil,
    clippy::implicit_saturating_sub,
    clippy::implicit_saturating_add,
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or,
    clippy::manual_map,
    clippy::question_mark,
    clippy::single_match,
    clippy::if_same_then_else,
    // `Reply::Memory` carries the window by value, as `ldb-unwind`'s
    // `Reply::Code` does: no borrow in the reply.
    clippy::large_enum_variant
)]

pub mod consts;
mod cxx;
pub mod float;
pub mod handle;
pub mod name;
pub mod num;
pub mod out;
pub mod render;
pub mod scalar;
pub mod ty;

use consts::*;
use ldb_dwarf::{Sections, Unit};

pub use render::{run, start, step, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The reply does not match the outstanding request, or a request is
    /// outstanding and no reply was given, or a reply came unasked.
    UnexpectedReply,
    /// After `Reply::Unit`, the context is still not the unit asked for.
    WrongUnit,
    /// A reply has an impossible value (more memory than asked).
    BadReply,
    /// `Ctx::src` is not `SRC_INFO`, `SRC_TYPES` or `SRC_SUP`.
    BadContext,
    /// The root's type reference does not point into the context's unit.
    BadRoot,
    /// A handle does not parse.
    BadHandle,
    /// `step` after `Outcome::Done`.
    Finished,
    /// The step counter would overflow.
    StepLimit,
    // Internal, never returned by `step`:
    /// The text does not fit in the budget.
    Full,
    /// Malformed DWARF.
    BadDwarf,
    /// The caller could not supply a unit.
    NoType,
    /// A bignum outgrew its limbs (unreachable for the formats decoded).
    NumOverflow,
}

impl From<ldb_dwarf::Error> for Error {
    fn from(_e: ldb_dwarf::Error) -> Error {
        Error::BadDwarf
    }
}

/// Rendering limits and layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Aggregates (structures, unions, arrays, strings) nested this deep are
    /// shown as `{...#H}`; clamped to `MAX_PATH`. 0 elides even the root.
    pub max_depth: u8,
    /// Members or elements shown per aggregate (at least 1 is used).
    pub max_elements: u32,
    /// Characters shown per string (at least 1 is used).
    pub max_string: u32,
    /// Show the C string a `char *` (or `char8_t`, `char16_t`, `char32_t`,
    /// `wchar_t` pointer) points to. Off by default: pointers are not
    /// followed.
    pub follow_char_ptr: bool,
    /// One member per line, indented; arrays of scalars stay on one line.
    pub structured: bool,
    /// Spaces per nesting level in structured mode (at most 8).
    pub indent: u8,
    /// When to print a pointer's type: `PT_NEVER`, `PT_TOP` (the root only,
    /// as gdb does) or `PT_ALWAYS`.
    pub pointer_types: u8,
    /// C spelling of type names (`struct node *`); C++ spelling (`node *`)
    /// when false.
    pub c_tags: bool,
    /// Runs of at least this many equal scalar array elements are shown
    /// once with `<repeats N times>` (counting as this many towards
    /// `max_elements`, as in gdb); 0 or 1 turns this off.
    pub repeats: u32,
    /// Show the C++ standard-library types ldb-cxx recognises (containers,
    /// strings, smart pointers, optional, variant, tuple, atomic, function)
    /// as their contents, as gdb's libstdc++ pretty printers do; false
    /// shows their members (gdb's `print/r`).
    pub containers: bool,
}

impl Config {
    pub const DEFAULT: Config = Config {
        max_depth: 6,
        max_elements: 100,
        max_string: 200,
        follow_char_ptr: false,
        structured: false,
        indent: 2,
        pointer_types: PT_ALWAYS,
        c_tags: true,
        repeats: 10,
        containers: true,
    };
}

/// The unit the renderer reads DIEs from, and what it needs to resolve
/// names, plus the bytes of a root value that is not in memory.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    /// The section `unit` is in: `SRC_INFO`, `SRC_TYPES` or `SRC_SUP`.
    pub src: u8,
    /// The unit, with the caller's abbreviation index.
    pub unit: Unit<'a>,
    /// `DW_AT_str_offsets_base` of the unit (`UnitBases`).
    pub str_offsets_base: u64,
    pub str: &'a [u8],
    pub line_str: &'a [u8],
    pub str_offsets: &'a [u8],
    pub sup_str: &'a [u8],
    /// The bytes of the root value when it is not in memory (a register, an
    /// implicit or composite value): `Loc::direct` offsets index this.
    pub direct: &'a [u8],
}

impl<'a> Ctx<'a> {
    /// A context for `unit` of section `src`, taking the string sections
    /// from `secs`.
    pub fn new(
        src: u8,
        unit: Unit<'a>,
        str_offsets_base: u64,
        secs: Sections<'a>,
        direct: &'a [u8],
    ) -> Ctx<'a> {
        Ctx {
            src,
            unit,
            str_offsets_base,
            str: secs.str,
            line_str: secs.line_str,
            str_offsets: secs.str_offsets,
            sup_str: secs.sup_str,
            direct,
        }
    }
}

/// A type reference, as the DIE of a variable gives it (`DW_AT_type`) or a
/// handle names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeRef {
    /// Offset from the start of the context's unit (`DW_FORM_ref*`).
    Unit(u64),
    /// `.debug_info` section offset (`DW_FORM_ref_addr`), any unit.
    Info(u64),
    /// DWARF 4 `.debug_types` section offset.
    Types(u64),
    /// Supplementary (dwz) file `.debug_info` offset (`DW_FORM_ref_sup*`,
    /// `DW_FORM_GNU_ref_alt`).
    Sup(u64),
    /// A type signature (`DW_FORM_ref_sig8`).
    Sig(u64),
}

impl TypeRef {
    /// The reference a `DW_AT_type` value makes, `None` for other forms.
    pub fn from_attr(v: ldb_dwarf::AttrValue) -> Option<TypeRef> {
        match v {
            ldb_dwarf::AttrValue::UnitRef(r) => Some(TypeRef::Unit(r)),
            ldb_dwarf::AttrValue::InfoRef(r) => Some(TypeRef::Info(r)),
            ldb_dwarf::AttrValue::SupRef(r) => Some(TypeRef::Sup(r)),
            ldb_dwarf::AttrValue::Sig8(s) => Some(TypeRef::Sig(s)),
            _ => None,
        }
    }
}

/// Where a value is: at `addr` in target memory, or at offset `addr` of
/// `Ctx::direct`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loc {
    pub direct: bool,
    pub addr: u64,
}

impl Loc {
    pub fn memory(addr: u64) -> Loc {
        Loc {
            direct: false,
            addr,
        }
    }

    /// The caller-supplied bytes (`Ctx::direct`), from offset 0.
    pub fn direct() -> Loc {
        Loc {
            direct: true,
            addr: 0,
        }
    }
}

/// What to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Root {
    pub ty: TypeRef,
    pub loc: Loc,
    /// 0: one object of type `ty`; N: an array of N of them (gdb's `p@N`).
    pub count: u64,
    /// A C string of `char` at `loc` (`ty` is ignored).
    pub cstr: bool,
    /// Resume path: the first position to show at each nesting level.
    pub path: [u64; MAX_PATH],
    pub path_len: usize,
}

impl Root {
    pub fn new(ty: TypeRef, loc: Loc) -> Root {
        Root {
            ty,
            loc,
            count: 0,
            cstr: false,
            path: [0; MAX_PATH],
            path_len: 0,
        }
    }
}

/// Something the renderer needs from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Pass the context of the unit at section offset `offset` of `src`.
    Unit { src: u8, offset: u64 },
    /// Pass the context of the unit of `src` holding the DIE at section
    /// offset `die`.
    UnitOf { src: u8, die: u64 },
    /// Pass the context of the type unit with signature `sig`.
    Signature { sig: u64 },
    /// Up to `size` bytes of target memory at `addr`.
    Memory { addr: u64, size: u32 },
}

/// The answer to the previous request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// No request is outstanding.
    None,
    /// The context now passed is the unit asked for.
    Unit,
    /// The first `len` bytes of `data` are the memory asked for (`len` at
    /// most the size asked).
    Memory { data: [u8; WINDOW], len: u32 },
    /// The caller cannot answer.
    Unavailable,
}

/// The result of one `step`.
#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    /// Call `step` again with `Reply::None`.
    Continue(State),
    /// Answer the request in the next `step`.
    Need(State, Request),
    Done(Summary),
}

/// How rendering ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Length of the text: it is `out[..len]`.
    pub len: usize,
    /// The budget ran out; the text ends with the truncation marker.
    pub truncated: bool,
    /// Elision markers written (depth, element and string limits).
    pub elided: u32,
    /// Values shown as `<...>` (unreadable, bad DWARF, unsupported, ...).
    pub problems: u32,
}
