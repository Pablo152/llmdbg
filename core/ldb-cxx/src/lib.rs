//! C++ standard-library knowledge (a target knowledge layer, PRD F-60 to
//! F-62, kept in the verified core because it is pure logic over DWARF and
//! memory): recognisers for libstdc++'s containers and wrappers, and
//! bounded traversal views over their memory.
//!
//! * `recog::recognize` takes a structure or class entry and tells whether
//!   it is one of the types below, checking the layout against the DWARF
//!   (not the name alone), and returns a `Shape`: the kind, the offsets of
//!   the fields to read, the element types.
//! * `view::new` and `view::step` traverse one object of a recognised type
//!   as a request/reply state machine (PRD 7.1): the view asks for reads
//!   (`Event::Read`), gives a summary (size, capacity, use counts, ...), then
//!   the address of each element in order. It never reads memory itself.
//!   After the summary, `view::element` says where element `i` is (for
//!   `v[i]` in expressions: by address, or as the next child of a view made
//!   with `skip` = `i`) and `view::target` what a smart pointer points to or
//!   an optional holds (`*p`, `o->m`).
//! * Corruption is reported, not hidden: inconsistent fields set
//!   `View::problem`, and a traversal that meets a loop, an implausible
//!   pointer, an unreadable node, a tree deeper than a red-black tree can be,
//!   or a node count that disagrees with the stored size stops with
//!   `Event::Bad`. Every walk is bounded (`consts`).
//!
//! `ldb-fmt` drives both while rendering (it depends on this crate), so the
//! containers render under its budget and elision handles with no work for
//! the caller.
//!
//! Recognised (libstdc++, the C++ library of both GCC and Clang on Linux;
//! the `std::__cxx11` ABI): `vector` (and `vector<bool>`), `basic_string`
//! (`string`, `wstring`, `u16string`, `u32string`, `u8string`),
//! `basic_string_view`, `array`, `span`, `list`, `forward_list`, `deque`,
//! `map`, `multimap`, `set`, `multiset`, `unordered_map`,
//! `unordered_multimap`, `unordered_set`, `unordered_multiset`,
//! `unique_ptr`, `shared_ptr`, `weak_ptr`, `optional`, `tuple`, `variant`,
//! `function`, `atomic`. `pair` needs no view (it is shown as a structure,
//! as gdb does), but is read as the value type of the maps. libc++ is not
//! supported.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_else_if,
    clippy::needless_return,
    clippy::too_many_arguments,
    clippy::manual_map,
    clippy::question_mark,
    clippy::implicit_saturating_add,
    clippy::manual_saturating_arithmetic,
    clippy::manual_is_multiple_of,
    clippy::precedence,
    clippy::len_zero,
    clippy::bool_comparison,
    clippy::nonminimal_bool,
    clippy::collapsible_match,
    clippy::if_same_then_else,
    // Spelled out for Aeneas: `unwrap_or_default`, `Option::map` and `?` on
    // `Option` are not known to translate.
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or,
    // Plain-data state machine results, passed by value.
    clippy::large_enum_variant
)]

pub mod consts;
pub mod dies;
pub mod find;
pub mod recog;
pub mod view;

pub use dies::Dies;
pub use recog::{recognize, Shape};
pub use view::{Elem, Event, Got, Target, View};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Malformed DWARF.
    BadDwarf,
}

impl From<ldb_dwarf::Error> for Error {
    fn from(_e: ldb_dwarf::Error) -> Error {
        Error::BadDwarf
    }
}
