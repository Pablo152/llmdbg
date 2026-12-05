//! The debug session behind `ldbd`, and the `ldb` client: everything except the two
//! `main` functions, so that it can be tested in-process.
//!
//! - `json`: JSON values, serializer and parser (no external crates).
//! - `out`: the response model, text and JSON rendering, the token budget, handles.
//! - `paths`: the session directory and its files.
//! - `elffile`, `index`, `modules`: ELF files, the symbol index of each, and the modules
//!   mapped in the process; `build` writes an index file, `cache` is its format and the
//!   on-disk cache keyed by build ID, `dwo` finds split DWARF (`.dwo`, `.dwp`).
//! - `frames`: unwinding (ldb-unwind driven against the live process) and inline frames.
//! - `observe`, `snapshot`, `inspect`, `viz`: the live viewer's event bus and snapshots,
//!   value annotation shared with the CLI, and `ldb viz` (docs/viz-protocol.md).
//! - `watch`, `call`, `find`, `batch`: watchpoints, calling functions in the target,
//!   searching memory, and running several commands in one client call.
//! - `help`: the operator's manual in the binary (`ldb help`, `docs/cli.md`, `docs/cli/`).

pub mod build;
pub mod cache;
pub mod dwo;
pub mod elffile;
pub mod frames;
pub mod index;
pub mod json;
pub mod modules;
pub mod out;
pub mod paths;
pub mod cmdline;
pub mod commands;
pub mod exec;
pub mod journal;
pub mod proto;
pub mod pump;
pub mod session;
pub mod vars;
pub mod pexpr;
pub mod client;
pub mod daemon;
pub mod inspect;
pub mod observe;
pub mod snapshot;
pub mod viz;
pub mod experiment;
pub mod reentry;
pub mod plt;
pub mod watch;
pub mod call;
pub mod find;
pub mod batch;
pub mod help;
