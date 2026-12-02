//! Collecting the attributes of one DIE that the index needs, in one pass
//! over its attribute list, and resolving them (names to `NameRef`s,
//! references to section offsets, `low_pc`/`high_pc` to a range, a
//! location expression to a static address).

use crate::{
    Error, NameRef, NO_NAME, REF_INFO, REF_INVALID, REF_NONE, REF_SIG8, REF_SUP, REF_UNIT, SEC_INFO, SEC_LINE_STR,
    SEC_STR, SEC_SUP_STR, SEC_TYPES, SRC_INFO,
};
use ldb_bytes::read;
use ldb_dwarf::consts::*;
use ldb_dwarf::lists::{ListContext, ListCursor, ListFormat};
use ldb_dwarf::tables::{address, attr_address, list_offset, str_offset};
use ldb_dwarf::{AttrValue, Attribute, Die, Sections, Unit, UnitBases};

/// The raw values of the attributes the index uses. `has_*` says whether
/// the attribute was present; constants are already reduced to `u64`.
/// No `PartialEq`: its derived `eq` nests one `if` per field, and Aeneas's
/// pretty-printer breaks the deeply indented Lean (as for long `else if`
/// chains, see `docs/aeneas-notes.md`).
#[derive(Debug, Clone, Copy)]
pub struct Attrs {
    pub name: AttrValue,
    pub has_name: bool,
    pub linkage: AttrValue,
    pub has_linkage: bool,
    pub low: AttrValue,
    pub has_low: bool,
    pub high: AttrValue,
    pub has_high: bool,
    pub ranges: AttrValue,
    pub has_ranges: bool,
    pub spec: AttrValue,
    pub has_spec: bool,
    pub origin: AttrValue,
    pub has_origin: bool,
    pub signature: AttrValue,
    pub has_signature: bool,
    pub location: AttrValue,
    pub has_location: bool,
    pub comp_dir: AttrValue,
    pub has_comp_dir: bool,
    pub dwo_name: AttrValue,
    pub has_dwo_name: bool,
    pub sibling: AttrValue,
    pub has_sibling: bool,
    pub decl_file: u64,
    pub has_decl_file: bool,
    pub decl_line: u64,
    pub has_decl_line: bool,
    pub call_file: u64,
    pub call_line: u64,
    pub call_column: u64,
    pub byte_size: u64,
    pub has_byte_size: bool,
    pub stmt_list: u64,
    pub has_stmt_list: bool,
    pub language: u64,
    pub has_language: bool,
    pub external: bool,
    pub declaration: bool,
    pub inline: bool,
}

pub const NO_ATTRS: Attrs = Attrs {
    name: AttrValue::Udata(0),
    has_name: false,
    linkage: AttrValue::Udata(0),
    has_linkage: false,
    low: AttrValue::Udata(0),
    has_low: false,
    high: AttrValue::Udata(0),
    has_high: false,
    ranges: AttrValue::Udata(0),
    has_ranges: false,
    spec: AttrValue::Udata(0),
    has_spec: false,
    origin: AttrValue::Udata(0),
    has_origin: false,
    signature: AttrValue::Udata(0),
    has_signature: false,
    location: AttrValue::Udata(0),
    has_location: false,
    comp_dir: AttrValue::Udata(0),
    has_comp_dir: false,
    dwo_name: AttrValue::Udata(0),
    has_dwo_name: false,
    sibling: AttrValue::Udata(0),
    has_sibling: false,
    decl_file: 0,
    has_decl_file: false,
    decl_line: 0,
    has_decl_line: false,
    call_file: 0,
    call_line: 0,
    call_column: 0,
    byte_size: 0,
    has_byte_size: false,
    stmt_list: 0,
    has_stmt_list: false,
    language: 0,
    has_language: false,
    external: false,
    declaration: false,
    inline: false,
};

/// A constant attribute value as `u64`: (present, value). Signed constants
/// are taken as their two's complement.
pub fn constant(v: AttrValue) -> (bool, u64) {
    match v {
        AttrValue::Udata(x) => (true, x),
        AttrValue::Sdata(x) => (true, x as u64),
        AttrValue::SecOffset(x) => (true, x),
        _ => (false, 0),
    }
}

/// A flag attribute value.
pub fn flag(v: AttrValue) -> bool {
    match v {
        AttrValue::Flag(b) => b,
        AttrValue::Udata(x) => x > 0,
        _ => false,
    }
}

/// Records attribute `at` in `a` if the index uses it.
pub fn apply(a: Attrs, at: Attribute) -> Attrs {
    let mut r = a;
    let v = at.value;
    match at.name {
        DW_AT_name => {
            r.name = v;
            r.has_name = true;
        }
        DW_AT_linkage_name | DW_AT_MIPS_linkage_name => {
            r.linkage = v;
            r.has_linkage = true;
        }
        DW_AT_low_pc => {
            r.low = v;
            r.has_low = true;
        }
        DW_AT_high_pc => {
            r.high = v;
            r.has_high = true;
        }
        DW_AT_ranges => {
            r.ranges = v;
            r.has_ranges = true;
        }
        DW_AT_specification => {
            r.spec = v;
            r.has_spec = true;
        }
        DW_AT_abstract_origin => {
            r.origin = v;
            r.has_origin = true;
        }
        DW_AT_signature => {
            r.signature = v;
            r.has_signature = true;
        }
        DW_AT_location => {
            r.location = v;
            r.has_location = true;
        }
        DW_AT_comp_dir => {
            r.comp_dir = v;
            r.has_comp_dir = true;
        }
        DW_AT_dwo_name | DW_AT_GNU_dwo_name => {
            r.dwo_name = v;
            r.has_dwo_name = true;
        }
        DW_AT_sibling => {
            r.sibling = v;
            r.has_sibling = true;
        }
        _ => return apply_constant(r, at),
    }
    r
}

/// The constant- and flag-valued attributes (second half of `apply`).
fn apply_constant(a: Attrs, at: Attribute) -> Attrs {
    let mut r = a;
    let (ok, x) = constant(at.value);
    match at.name {
        DW_AT_decl_file => {
            r.decl_file = x;
            r.has_decl_file = ok;
        }
        DW_AT_decl_line => {
            r.decl_line = x;
            r.has_decl_line = ok;
        }
        DW_AT_call_file => r.call_file = x,
        DW_AT_call_line => r.call_line = x,
        DW_AT_call_column => r.call_column = x,
        DW_AT_byte_size => {
            r.byte_size = x;
            r.has_byte_size = ok;
        }
        DW_AT_stmt_list => {
            r.stmt_list = x;
            r.has_stmt_list = ok;
        }
        DW_AT_language => {
            r.language = x;
            r.has_language = ok;
        }
        DW_AT_external => r.external = flag(at.value),
        DW_AT_declaration => r.declaration = flag(at.value),
        // DW_INL_declared_not_inlined is 2; 1 and 3 are inlined.
        DW_AT_inline => {
            if ok && (x == 1 || x == 3) {
                r.inline = true;
            }
        }
        _ => {}
    }
    r
}

/// Walks the attributes of `die` (not a null entry) once; returns what the
/// index uses and the offset just past the attributes.
pub fn collect(unit: Unit<'_>, die: Die) -> Result<(Attrs, usize), Error> {
    let mut a = NO_ATTRS;
    let mut c = unit.attrs(die);
    // Every specification is at least two bytes of `.debug_abbrev`, so
    // `spec_off` grows every turn (`next_attr` progress).
    while c.spec_off < unit.abbrevs.data.len() {
        match unit.next_attr(c)? {
            None => return Ok((a, c.value_off)),
            Some((at, next)) => {
                a = apply(a, at);
                c = next;
            }
        }
    }
    Err(Error::Dwarf(ldb_dwarf::Error::Truncated))
}

// ---------------------------------------------------------------------------
// Resolution

/// What a scan needs to resolve attribute values of one unit.
#[derive(Debug, Clone, Copy)]
pub struct Resolver<'a> {
    pub unit: Unit<'a>,
    pub secs: Sections<'a>,
    pub bases: UnitBases,
    /// `SRC_INFO` or `SRC_TYPES`: which section `unit.data` is.
    pub src: u8,
}

/// A string reference of `len` bytes at `off` in section `sec`, after
/// checking that a terminated string is there.
fn str_ref(sec: &[u8], code: u8, off: u64) -> Result<NameRef, Error> {
    let s = ldb_dwarf::tables::string_at(sec, off)?;
    let len = s.len();
    if len > 0xffff_ffff {
        return Err(Error::ValueTooLarge);
    }
    Ok(NameRef {
        section: code,
        offset: off,
        len: len as u32,
    })
}

/// The `NameRef` of a string attribute value; `NO_NAME` if absent or not a
/// string form.
pub fn name_ref(r: Resolver<'_>, has: bool, v: AttrValue) -> Result<NameRef, Error> {
    if !has {
        return Ok(NO_NAME);
    }
    match v {
        AttrValue::InlineString(off, len) => inline_ref(r, off, len),
        AttrValue::Strp(o) => str_ref(r.secs.str, SEC_STR, o),
        AttrValue::LineStrp(o) => str_ref(r.secs.line_str, SEC_LINE_STR, o),
        AttrValue::StrpSup(o) => str_ref(r.secs.sup_str, SEC_SUP_STR, o),
        AttrValue::StrIndex(i) => indexed_ref(r, i),
        _ => Ok(NO_NAME),
    }
}

fn inline_ref(r: Resolver<'_>, off: usize, len: usize) -> Result<NameRef, Error> {
    if len > 0xffff_ffff {
        return Err(Error::ValueTooLarge);
    }
    let code = if r.src == SRC_INFO { SEC_INFO } else { SEC_TYPES };
    Ok(NameRef {
        section: code,
        offset: off as u64,
        len: len as u32,
    })
}

fn indexed_ref(r: Resolver<'_>, i: u64) -> Result<NameRef, Error> {
    let o = str_offset(
        r.secs.str_offsets,
        r.unit.header.offset_size,
        r.bases.str_offsets_base,
        i,
    )?;
    str_ref(r.secs.str, SEC_STR, o)
}

/// A DIE reference as (section offset, `REF_*` kind). Never fails: a
/// reference that cannot be resolved is `REF_INVALID`.
pub fn reference(r: Resolver<'_>, has: bool, v: AttrValue) -> (u64, u8) {
    if !has {
        return (0, REF_NONE);
    }
    match v {
        AttrValue::UnitRef(rel) => match r.unit.header.unit_ref_offset(rel) {
            Ok(off) => (off as u64, REF_UNIT),
            Err(_) => (0, REF_INVALID),
        },
        AttrValue::InfoRef(off) => info_ref(r, off),
        AttrValue::Sig8(s) => (s, REF_SIG8),
        AttrValue::SupRef(off) => (off, REF_SUP),
        _ => (0, REF_INVALID),
    }
}

/// A `DW_FORM_ref_addr` value: local if it points inside this unit.
fn info_ref(r: Resolver<'_>, off: u64) -> (u64, u8) {
    let h = r.unit.header;
    if r.src == SRC_INFO && off >= h.entries_off as u64 && off < h.end as u64 {
        return (off, REF_UNIT);
    }
    if r.src == SRC_INFO {
        return (off, REF_INFO);
    }
    (0, REF_INVALID)
}

/// An address attribute value (`DW_FORM_addr`, `addrx`, ...), or `None`.
pub fn address_of(r: Resolver<'_>, v: AttrValue) -> Result<Option<u64>, Error> {
    Ok(attr_address(r.secs.addr, r.unit.encoding(), r.bases.addr_base, v)?)
}

/// The contiguous range of `low_pc`/`high_pc`: (present, low, high). Absent
/// unless both are present, `low_pc` is an address and `low < high`.
pub fn pc_range(r: Resolver<'_>, a: Attrs) -> Result<(bool, u64, u64), Error> {
    if !a.has_low || !a.has_high {
        return Ok((false, 0, 0));
    }
    match address_of(r, a.low)? {
        None => Ok((false, 0, 0)),
        Some(low) => high_pc(r, a.high, low),
    }
}

fn high_pc(r: Resolver<'_>, v: AttrValue, low: u64) -> Result<(bool, u64, u64), Error> {
    let (is_const, n) = constant(v);
    if is_const {
        return match low.checked_add(n) {
            Some(h) => Ok(ordered(low, h)),
            None => Ok((false, 0, 0)),
        };
    }
    match address_of(r, v)? {
        Some(h) => Ok(ordered(low, h)),
        None => Ok((false, 0, 0)),
    }
}

/// (true, low, high) if `low < high`, else absent.
fn ordered(low: u64, high: u64) -> (bool, u64, u64) {
    if low < high {
        (true, low, high)
    } else {
        (false, 0, 0)
    }
}

/// The section and start of the range list named by a `DW_AT_ranges`
/// value: (is DWARF 5 `.debug_rnglists`, cursor). The cursor's base is the
/// unit's base address.
pub fn range_list(r: Resolver<'_>, v: AttrValue) -> Result<(bool, ListCursor), Error> {
    let v5 = r.unit.header.version >= 5;
    let base = r.bases.base_address;
    match v {
        AttrValue::RnglistIndex(i) => {
            let off = list_offset(r.secs.rnglists, r.unit.header.offset_size, r.bases.rnglists_base, i)?;
            list_at(r.secs.rnglists, true, off, base)
        }
        AttrValue::SecOffset(o) | AttrValue::Udata(o) => {
            if v5 {
                list_at(r.secs.rnglists, true, o, base)
            } else {
                list_at(r.secs.ranges, false, o, base)
            }
        }
        _ => Err(Error::Dwarf(ldb_dwarf::Error::BadOffset)),
    }
}

fn list_at(sec: &[u8], v5: bool, off: u64, base: u64) -> Result<(bool, ListCursor), Error> {
    let o = ldb_dwarf::tables::section_offset(sec, off)?;
    Ok((v5, ListCursor { off: o, base }))
}

/// The list context for range lists of this unit.
pub fn list_context(r: Resolver<'_>, v5: bool) -> ListContext<'_> {
    ListContext {
        format: if v5 { ListFormat::V5 } else { ListFormat::V4 },
        address_size: r.unit.header.address_size,
        addr: r.secs.addr,
        addr_base: r.bases.addr_base,
    }
}

/// The range list section for `v5`.
pub fn list_section(r: Resolver<'_>, v5: bool) -> &[u8] {
    if v5 {
        r.secs.rnglists
    } else {
        r.secs.ranges
    }
}

/// Location kinds from `static_location`.
pub const LOC_NONE: u8 = 0;
pub const LOC_ADDRESS: u8 = 1;
pub const LOC_TLS: u8 = 2;

const DW_OP_addr: u8 = 0x03;
const DW_OP_const8u: u8 = 0x0e;
const DW_OP_form_tls_address: u8 = 0x9b;
const DW_OP_addrx: u8 = 0xa1;
const DW_OP_GNU_push_tls_address: u8 = 0xe0;
const DW_OP_GNU_addr_index: u8 = 0xfb;

/// What a variable's `DW_AT_location` says about a fixed address:
/// (`LOC_*`, value). Only whole expressions of one of these shapes count:
/// `DW_OP_addr a`, `DW_OP_addrx i` (and the GNU form) give an address;
/// `DW_OP_addr a` or `DW_OP_const8u a` followed by a TLS operator gives a
/// thread-local offset. Anything else (location lists, register or frame
/// locations, computed addresses) is `LOC_NONE`.
pub fn static_location(r: Resolver<'_>, a: Attrs) -> Result<(u8, u64), Error> {
    if !a.has_location {
        return Ok((LOC_NONE, 0));
    }
    match a.location {
        AttrValue::Exprloc(off, len) | AttrValue::Block(off, len) => {
            let e = match read::sub(r.unit.data, off, len) {
                Ok(e) => e,
                Err(_) => return Err(Error::Dwarf(ldb_dwarf::Error::Truncated)),
            };
            expr_location(r, e)
        }
        _ => Ok((LOC_NONE, 0)),
    }
}

fn expr_location(r: Resolver<'_>, e: &[u8]) -> Result<(u8, u64), Error> {
    if e.len() == 0 {
        return Ok((LOC_NONE, 0));
    }
    let asz = r.unit.header.address_size as usize;
    let op = e[0];
    if op == DW_OP_addr && e.len() == asz + 1 {
        return Ok((LOC_ADDRESS, ldb_dwarf::read_uint(e, 1, asz as u8)?));
    }
    if (op == DW_OP_addr && e.len() == asz + 2) || (op == DW_OP_const8u && e.len() == 10) {
        let last = e[e.len() - 1];
        if last == DW_OP_GNU_push_tls_address || last == DW_OP_form_tls_address {
            let size = if op == DW_OP_addr { asz as u8 } else { 8 };
            return Ok((LOC_TLS, ldb_dwarf::read_uint(e, 1, size)?));
        }
        return Ok((LOC_NONE, 0));
    }
    if op == DW_OP_addrx || op == DW_OP_GNU_addr_index {
        return addrx_location(r, e);
    }
    Ok((LOC_NONE, 0))
}

fn addrx_location(r: Resolver<'_>, e: &[u8]) -> Result<(u8, u64), Error> {
    let (i, p) = ldb_dwarf::uleb(e, 1)?;
    if p < e.len() {
        return Ok((LOC_NONE, 0));
    }
    match address(r.secs.addr, r.unit.header.address_size, r.bases.addr_base, i) {
        Ok(a) => Ok((LOC_ADDRESS, a)),
        Err(_) => Ok((LOC_NONE, 0)),
    }
}

/// The offset of `die`'s next sibling when its children are not walked:
/// `DW_AT_sibling` if it points forward inside the unit, else past the
/// children starting at `children`.
pub fn skip_subtree(unit: Unit<'_>, die: Die, a: Attrs, children: usize) -> Result<usize, Error> {
    if a.has_sibling {
        if let AttrValue::UnitRef(rel) = a.sibling {
            if let Ok(off) = unit.header.unit_ref_offset(rel) {
                if off > die.offset {
                    return Ok(off);
                }
            }
        }
    }
    Ok(unit.skip_children(children)?)
}
