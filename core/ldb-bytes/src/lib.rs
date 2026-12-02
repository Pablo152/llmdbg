//! Byte-level decoding shared by every parser in the core.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3: no unsafe, no dependencies, plain loops.

pub mod leb128;
pub mod read;
