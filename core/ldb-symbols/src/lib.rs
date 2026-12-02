//! Symbol index records for one binary: what the debugger needs to answer
//! name -> function/variable/type, address -> function (with inlined
//! frames) and compile unit, address -> line-table sequence, and
//! function -> address ranges.
//!
//! The work is split the way PRD section 7 describes. This crate is the pure
//! half: it turns one compile unit (or one ELF symbol table, one line
//! program, the `.debug_aranges` section) into fixed-size records, encodes
//! and decodes them as bytes, and searches *sorted* tables of encoded
//! records. The unverified shell runs the per-unit scans in parallel,
//! sorts the records, writes the tables to a cache file and memory-maps it.
//!
//! Emission. `scan::Scanner::next` yields one record per call and keeps its
//! position in a plain `scan::ScanState`; the only other state is the
//! caller's `&mut [scan::Frame]` stack (one frame per open DIE with children
//! that is walked into). `scan::Scanner::fill` is the batch form: it writes
//! records into a caller-supplied `&mut [Record]` and returns the state to
//! resume from when the buffer is full. Nothing here allocates, so a
//! multi-million-DIE unit is scanned in memory bounded by the stack depth
//! and the batch size the caller chooses. Names are `NameRef`s, references
//! into the sections, never copies.
//!
//! Lookups (`lookup`) work directly on encoded tables (`&[u8]` holding
//! records of one kind back to back), so a memory-mapped cache file is
//! searched in place. Every record a lookup touches is validated; a corrupt
//! table gives `Error::BadRecord`, never a wrong answer from bytes that do
//! not decode. `lookup::is_sorted_*` checks the order a table must have.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules
//! in `docs/PRD.md` section 7.3 and the checklist in `docs/aeneas-notes.md`.

#![allow(non_upper_case_globals)]
#![allow(
    clippy::manual_range_contains,
    clippy::collapsible_match,
    clippy::collapsible_else_if,
    clippy::len_zero,
    clippy::needless_bool,
    // Spelled out for Aeneas: `saturating_*`, `is_multiple_of` and byte-string
    // array constants are not known to translate.
    clippy::manual_saturating_arithmetic,
    clippy::manual_is_multiple_of,
    clippy::byte_char_slices
)]

pub mod aranges;
pub mod attrs;
pub mod codec;
pub mod elfsym;
pub mod hash;
pub mod lines;
pub mod lookup;
pub mod scan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// An error from the DWARF decoder.
    Dwarf(ldb_dwarf::Error),
    /// An error from the line-program decoder.
    Line(ldb_line::Error),
    /// An error from the ELF parser.
    Elf(ldb_elf::Error),
    /// Bytes ended before a structure did.
    Truncated,
    /// The caller's frame stack is too small for the unit's nesting.
    TooDeep,
    /// Encoded bytes are not a valid record of the expected kind.
    BadRecord,
    /// The output buffer is smaller than the record.
    BufferTooSmall,
    /// A table's length is not a whole number of records.
    BadTable,
    /// A cursor did not advance (unreachable for well-formed state).
    NoProgress,
    /// A `.debug_aranges` set has an unsupported version or segment size.
    BadAranges,
    /// An address computation overflowed.
    ValueTooLarge,
    /// A scan state does not fit the scanner (depth beyond the stack).
    BadState,
}

/// The one `From` impl (Aeneas names `From<_ as Error>` impls by the last
/// path segment, so the other crates' errors are mapped by functions).
impl From<ldb_dwarf::Error> for Error {
    fn from(e: ldb_dwarf::Error) -> Error {
        Error::Dwarf(e)
    }
}

/// Maps an `ldb_line` error.
pub fn line_err(e: ldb_line::Error) -> Error {
    Error::Line(e)
}

/// Maps an `ldb_elf` error.
pub fn elf_err(e: ldb_elf::Error) -> Error {
    Error::Elf(e)
}

// ---------------------------------------------------------------------------
// Constants shared by records

/// Version byte stored in every encoded record (byte 1).
pub const FORMAT_VERSION: u8 = 1;

/// Record kinds (byte 0 of every encoded record).
pub const KIND_UNIT: u8 = 1;
pub const KIND_UNIT_RANGE: u8 = 2;
pub const KIND_ENTITY: u8 = 3;
pub const KIND_INLINE: u8 = 4;
pub const KIND_CODE_RANGE: u8 = 5;
pub const KIND_TYPE_SIG: u8 = 6;
pub const KIND_ELF_SYMBOL: u8 = 7;
pub const KIND_LINE_SEQ: u8 = 8;
pub const KIND_NAME: u8 = 9;

/// Which section a DIE offset is in.
pub const SRC_INFO: u8 = 0;
pub const SRC_TYPES: u8 = 1;

/// Sections a `NameRef` can point into.
pub const SEC_NONE: u8 = 0;
pub const SEC_INFO: u8 = 1;
pub const SEC_TYPES: u8 = 2;
pub const SEC_STR: u8 = 3;
pub const SEC_LINE_STR: u8 = 4;
pub const SEC_SUP_STR: u8 = 5;
pub const SEC_STRTAB: u8 = 6;
pub const SEC_DYNSTR: u8 = 7;

/// Kinds of DIE reference (`spec_kind`, `origin_kind`).
/// No reference.
pub const REF_NONE: u8 = 0;
/// A DIE in the same unit; the value is its section offset.
pub const REF_UNIT: u8 = 1;
/// A DIE in another unit of `.debug_info` (`DW_FORM_ref_addr`); section offset.
pub const REF_INFO: u8 = 2;
/// A type signature (`DW_FORM_ref_sig8`); resolve through `TypeSig` records.
pub const REF_SIG8: u8 = 3;
/// An offset in the supplementary file's `.debug_info`.
pub const REF_SUP: u8 = 4;
/// A reference that does not point inside its unit or has an unusable form.
pub const REF_INVALID: u8 = 5;

/// `Entity::class`.
pub const CLASS_FUNCTION: u8 = 1;
pub const CLASS_VARIABLE: u8 = 2;
pub const CLASS_TYPE: u8 = 3;
pub const CLASS_NAMESPACE: u8 = 4;

/// `Entity::flags`.
pub const EF_EXTERNAL: u32 = 0x1;
pub const EF_DECLARATION: u32 = 0x2;
/// `low`/`high` hold a contiguous code range.
pub const EF_HAS_PC: u32 = 0x4;
/// The entity has a `DW_AT_ranges` list (its ranges are `CodeRange` records).
pub const EF_HAS_RANGES: u32 = 0x8;
/// `DW_AT_inline` says declared or actually inlined (an abstract instance).
pub const EF_INLINE: u32 = 0x10;
/// `address` holds a static address (variables).
pub const EF_HAS_ADDRESS: u32 = 0x20;
/// `address` holds a thread-local offset (variables).
pub const EF_TLS: u32 = 0x40;
/// `byte_size` is set (types, variables).
pub const EF_HAS_BYTE_SIZE: u32 = 0x80;
/// `decl_file`/`decl_line` are set.
pub const EF_HAS_DECL: u32 = 0x100;
/// The DIE is inside a function (a function-local static, type or nested function).
pub const EF_IN_FUNCTION: u32 = 0x200;
pub const EF_ALL: u32 = 0x3ff;

/// `Inline::flags`.
pub const IF_HAS_PC: u32 = 0x1;
pub const IF_HAS_RANGES: u32 = 0x2;
/// The inlined call is not inside a concrete function (`func` is 0).
pub const IF_NO_FUNC: u32 = 0x4;
pub const IF_ALL: u32 = 0x7;

/// `CodeRange::owner`.
pub const OWNER_FUNCTION: u8 = 1;
pub const OWNER_INLINE: u8 = 2;

/// `UnitRange::source`.
pub const URS_UNIT: u8 = 1;
pub const URS_ARANGES: u8 = 2;

/// `UnitInfo::flags`.
/// A skeleton unit: its DIEs are in a `.dwo` file (`dwo_id`, `dwo_name`).
pub const UF_NEEDS_DWO: u32 = 0x1;
pub const UF_HAS_STMT_LIST: u32 = 0x2;
pub const UF_HAS_DWO_ID: u32 = 0x4;
pub const UF_HAS_LOW_PC: u32 = 0x8;
pub const UF_TYPE_UNIT: u32 = 0x10;
pub const UF_HAS_LANGUAGE: u32 = 0x20;
/// The root DIE is a null entry (an empty unit).
pub const UF_EMPTY: u32 = 0x40;
pub const UF_ALL: u32 = 0x7f;

/// `ElfSymbol::flags`.
pub const SF_DYNAMIC: u8 = 0x1;
pub const SF_ALL: u8 = 0x1;

/// `NameEntry::flags`: what the hash is of.
/// The full qualified name (`ns::Class::f`).
pub const NF_FULL: u8 = 0x1;
/// The last component (`f`).
pub const NF_LAST: u8 = 0x2;
/// A linkage (mangled) name or an ELF symbol name.
pub const NF_LINKAGE: u8 = 0x4;
pub const NF_ALL: u8 = 0x7;

/// `NameEntry::target_kind`: the table `target` indexes.
pub const TARGET_ENTITY: u8 = 1;
pub const TARGET_ELF_SYMBOL: u8 = 2;

// ---------------------------------------------------------------------------
// Records

/// A string in one of the sections: `len` bytes at `offset` (no terminator).
/// `section` is `SEC_NONE` (with offset and len 0) for an absent name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameRef {
    pub section: u8,
    pub offset: u64,
    pub len: u32,
}

pub const NO_NAME: NameRef = NameRef {
    section: SEC_NONE,
    offset: 0,
    len: 0,
};

impl NameRef {
    pub fn is_none(self) -> bool {
        self.section == SEC_NONE
    }
}

/// One compile, partial, type or skeleton unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitInfo {
    pub src: u8,
    /// `DW_UT_*` (1 for units before DWARF 5, 2 for v4 type units).
    pub unit_type: u8,
    pub version: u16,
    pub address_size: u8,
    /// Section offset of the unit header.
    pub offset: u64,
    /// Section offset just past the unit.
    pub end: u64,
    /// `DW_AT_stmt_list`: offset of the unit's line program.
    pub stmt_list: u64,
    pub dwo_id: u64,
    /// `DW_AT_language`.
    pub language: u64,
    /// The base address (`DW_AT_low_pc` of the root, resolved).
    pub low_pc: u64,
    pub name: NameRef,
    pub comp_dir: NameRef,
    /// `DW_AT_dwo_name` or `DW_AT_GNU_dwo_name`.
    pub dwo_name: NameRef,
    pub flags: u32,
}

/// Addresses `[low, high)` belong to the unit at `unit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitRange {
    pub source: u8,
    pub src: u8,
    pub low: u64,
    pub high: u64,
    pub unit: u64,
}

/// A named program entity: function, variable, type or namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entity {
    pub class: u8,
    pub src: u8,
    /// `DW_TAG_*` (only tags below 0x10000 are emitted).
    pub tag: u16,
    pub flags: u32,
    /// Section offset of the DIE.
    pub die: u64,
    /// Section offset of its unit.
    pub unit: u64,
    /// The enclosing namespace, type or function DIE (0 for unit scope).
    pub scope: u64,
    /// `DW_AT_specification` (or `DW_AT_signature` for type declarations).
    pub spec: u64,
    pub spec_kind: u8,
    /// `DW_AT_abstract_origin`.
    pub origin: u64,
    pub origin_kind: u8,
    pub decl_file: u64,
    pub decl_line: u64,
    /// The contiguous code range (`EF_HAS_PC`).
    pub low: u64,
    pub high: u64,
    /// Static address or TLS offset of a variable (`EF_HAS_ADDRESS`/`EF_TLS`).
    pub address: u64,
    pub byte_size: u64,
    pub name: NameRef,
    /// `DW_AT_linkage_name` or `DW_AT_MIPS_linkage_name`, raw.
    pub linkage: NameRef,
}

/// One inlined call (`DW_TAG_inlined_subroutine`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inline {
    pub src: u8,
    pub origin_kind: u8,
    /// 1 for a call inlined directly into the function, 2 inside that, ...
    pub depth: u32,
    pub flags: u32,
    pub die: u64,
    pub unit: u64,
    /// The concrete function (subprogram DIE) the call was inlined into.
    pub func: u64,
    /// The abstract instance of the inlined function.
    pub origin: u64,
    pub call_file: u64,
    pub call_line: u64,
    pub call_column: u64,
    pub low: u64,
    pub high: u64,
}

/// `[low, high)` is code of the function or inlined call `die`; `low < high`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeRange {
    pub owner: u8,
    pub src: u8,
    /// 0 for a function's own range, the inline depth for an inlined call.
    pub depth: u32,
    pub low: u64,
    pub high: u64,
    pub die: u64,
    /// The concrete function the range belongs to (`die` itself at depth 0).
    pub func: u64,
    pub unit: u64,
}

/// A type unit: the type with `signature` is the DIE at `type_die`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeSig {
    pub src: u8,
    pub signature: u64,
    pub unit: u64,
    pub type_die: u64,
}

/// A function or object from `.symtab` or `.dynsym`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElfSymbol {
    /// `STT_*`.
    pub sym_type: u8,
    /// `STB_*`.
    pub bind: u8,
    pub other: u8,
    pub flags: u8,
    pub shndx: u16,
    pub address: u64,
    pub size: u64,
    pub name: NameRef,
    /// Index of the symbol in its table.
    pub index: u64,
}

/// One sequence of a line program: rows covering `[low, high)`, starting at
/// `start` (offset in the program's unit) with the initial registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSeq {
    pub low: u64,
    pub high: u64,
    /// Section offset of the line program (a unit's `DW_AT_stmt_list`).
    pub program: u64,
    pub start: u64,
}

/// One name table entry: `hash` of a name of the record `target` in the
/// table selected by `target_kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameEntry {
    pub flags: u8,
    pub target_kind: u8,
    pub hash: u64,
    pub target: u64,
}

/// Any record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    Unit(UnitInfo),
    UnitRange(UnitRange),
    Entity(Entity),
    Inline(Inline),
    CodeRange(CodeRange),
    TypeSig(TypeSig),
    ElfSymbol(ElfSymbol),
    LineSeq(LineSeq),
    Name(NameEntry),
}

/// A filler value for batch buffers.
pub const EMPTY_RECORD: Record = Record::Name(NameEntry {
    flags: 0,
    target_kind: 0,
    hash: 0,
    target: 0,
});

/// The section contents a `NameRef` can point into (empty slices for absent
/// sections).
#[derive(Debug, Clone, Copy)]
pub struct NameSections<'a> {
    pub info: &'a [u8],
    pub types: &'a [u8],
    pub str: &'a [u8],
    pub line_str: &'a [u8],
    pub sup_str: &'a [u8],
    pub strtab: &'a [u8],
    pub dynstr: &'a [u8],
}

/// The bytes of a name. Empty for `SEC_NONE`.
pub fn name_bytes(secs: NameSections<'_>, n: NameRef) -> Result<&[u8], Error> {
    let sec = match n.section {
        SEC_INFO => secs.info,
        SEC_TYPES => secs.types,
        SEC_STR => secs.str,
        SEC_LINE_STR => secs.line_str,
        SEC_SUP_STR => secs.sup_str,
        SEC_STRTAB => secs.strtab,
        SEC_DYNSTR => secs.dynstr,
        _ => return Ok(&[]),
    };
    match ldb_bytes::read::sub_u64(sec, n.offset, n.len as u64) {
        Ok(s) => Ok(s),
        Err(_) => Err(Error::Truncated),
    }
}
