//! Constants: DWARF base type encodings, the section codes of type
//! references, and the fixed capacities of the renderer's state.
//!
//! Every constant is written as a literal (Aeneas turns a `const` defined by
//! arithmetic into a fallible value).

// Base type encodings (DWARF 5, section 7.8).
pub const DW_ATE_address: u8 = 0x01;
pub const DW_ATE_boolean: u8 = 0x02;
pub const DW_ATE_complex_float: u8 = 0x03;
pub const DW_ATE_float: u8 = 0x04;
pub const DW_ATE_signed: u8 = 0x05;
pub const DW_ATE_signed_char: u8 = 0x06;
pub const DW_ATE_unsigned: u8 = 0x07;
pub const DW_ATE_unsigned_char: u8 = 0x08;
pub const DW_ATE_imaginary_float: u8 = 0x09;
pub const DW_ATE_packed_decimal: u8 = 0x0a;
pub const DW_ATE_numeric_string: u8 = 0x0b;
pub const DW_ATE_edited: u8 = 0x0c;
pub const DW_ATE_signed_fixed: u8 = 0x0d;
pub const DW_ATE_unsigned_fixed: u8 = 0x0e;
pub const DW_ATE_decimal_float: u8 = 0x0f;
pub const DW_ATE_UTF: u8 = 0x10;
pub const DW_ATE_UCS: u8 = 0x11;
pub const DW_ATE_ASCII: u8 = 0x12;

// DWARF expression opcodes accepted in a `DW_AT_data_member_location` block.
pub const DW_OP_plus_uconst: u8 = 0x23;
pub const DW_OP_constu: u8 = 0x10;
pub const DW_OP_plus: u8 = 0x22;

/// Section codes of a DIE reference (`Ctx::src`, handles): `.debug_info`
/// (DWARF 5 type units live here too), DWARF 4 `.debug_types`, and the
/// supplementary (dwz alternate) file's `.debug_info`.
pub const SRC_INFO: u8 = 0;
pub const SRC_TYPES: u8 = 1;
pub const SRC_SUP: u8 = 2;

/// Capacity of the frame stack. Each aggregate level takes one frame; a
/// few helper frames (type resolution, type names, strings) sit on top.
pub const MAX_FRAMES: usize = 14;

/// Maximum aggregate nesting rendered (the `max_depth` of a `Config` is
/// clamped to it), and the length of a handle's resume path.
pub const MAX_PATH: usize = 8;

/// Bytes of target memory requested at a time and cached in the state.
pub const WINDOW: usize = 256;

/// Largest scalar read in one piece (complex long double).
pub const MAX_SCALAR: usize = 32;

/// Modifiers (pointer, array, function, ...) a type name may stack before
/// the rest is shown as `?`.
pub const MAX_MODS: usize = 8;

/// typedef/cv/declaration hops followed before a type is given up as a
/// cycle.
pub const MAX_HOPS: u32 = 64;

/// Room reserved in the budget for the truncation marker: `...cut#` (7),
/// a root handle (`i` + 16 hex digits + `@0x` + 16 + `*` + 20 digits = 57)
/// and a full path (8 positions of up to 20 digits and a separator: 168).
/// With a smaller budget the reserve and the marker are shorter.
pub const MARK_MAX: usize = 232;

/// Capacity of a scratch token (a number, an escape, a handle, a marker).
pub const TOK: usize = 256;

/// `Config::pointer_types`: never print the pointer type, only at the top
/// level (as gdb does), or for every pointer.
pub const PT_NEVER: u8 = 0;
pub const PT_TOP: u8 = 1;
pub const PT_ALWAYS: u8 = 2;
