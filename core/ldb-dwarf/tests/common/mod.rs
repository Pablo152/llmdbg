//! Shared test helpers: loading DWARF sections from an ELF file, a walker
//! that decodes everything in a set of sections (used by the oracle and the
//! mutation tests), and a small assembler for hand-built sections.

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::consts::*;
use ldb_dwarf::lists::{
    location_entry_at, next_location, next_range, range_entry_at, ListContext, ListCursor,
    ListFormat, LocListEntry, RangeListEntry,
};
use ldb_dwarf::tables::{attr_address, attr_string, list_offset, section_offset};
use ldb_dwarf::unit::{next_unit_offset, type_unit_header_at, unit_header_at};
use ldb_dwarf::{Abbrevs, AttrValue, Attribute, Die, Error, Sections, Unit, UnitBases, UnitHeader};
use ldb_elf::Elf;

/// Upper bound on the turns of any loop in the walker; reaching it means a
/// cursor stopped advancing (a hang in the library would be a bug).
pub const STEP_CAP: usize = 50_000_000;

/// The DWARF sections of one ELF file, by name (`.dwo` suffix removed).
pub struct Sects {
    pub data: Vec<u8>,
    /// Offset and size of each section with the name, in file order (a
    /// `.dwo` file has one `.debug_info.dwo` per type unit comdat group).
    pub map: HashMap<String, Vec<(usize, usize)>>,
    pub is_dwo: bool,
}

const NAMES: [&str; 11] = [
    ".debug_info",
    ".debug_abbrev",
    ".debug_str",
    ".debug_line_str",
    ".debug_str_offsets",
    ".debug_addr",
    ".debug_rnglists",
    ".debug_ranges",
    ".debug_loclists",
    ".debug_loc",
    ".debug_types",
];

impl Sects {
    pub fn load(path: &std::path::Path) -> Option<Sects> {
        let data = std::fs::read(path).ok()?;
        Sects::from_bytes(data)
    }

    pub fn from_bytes(data: Vec<u8>) -> Option<Sects> {
        let mut map: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        let mut is_dwo = false;
        {
            let elf = Elf::parse(&data).ok()?;
            for i in 0..elf.section_count() {
                let sh = elf.section(i).ok()?;
                let name = match elf.section_name(&sh) {
                    Ok(n) => String::from_utf8_lossy(n).into_owned(),
                    Err(_) => continue,
                };
                let base = match name.strip_suffix(".dwo") {
                    Some(b) => {
                        is_dwo = true;
                        b.to_string()
                    }
                    None => name.clone(),
                };
                if NAMES.contains(&base.as_str()) && !sh.is_compressed() {
                    map.entry(base).or_default().push((sh.sh_offset as usize, sh.sh_size as usize));
                }
            }
        }
        Some(Sects { data, map, is_dwo })
    }

    /// The first section called `name`, or an empty slice.
    pub fn get(&self, name: &str) -> &[u8] {
        self.all(name).into_iter().next().unwrap_or(&[])
    }

    /// Every section called `name`.
    pub fn all(&self, name: &str) -> Vec<&[u8]> {
        let mut v = Vec::new();
        for &(o, n) in self.map.get(name).map(|x| x.as_slice()).unwrap_or(&[]) {
            if o.checked_add(n).is_some_and(|e| e <= self.data.len()) {
                v.push(&self.data[o..o + n]);
            }
        }
        v
    }

    pub fn sections(&self) -> Sections<'_> {
        Sections {
            info: self.get(".debug_info"),
            abbrev: self.get(".debug_abbrev"),
            str: self.get(".debug_str"),
            line_str: self.get(".debug_line_str"),
            str_offsets: self.get(".debug_str_offsets"),
            addr: self.get(".debug_addr"),
            rnglists: self.get(".debug_rnglists"),
            ranges: self.get(".debug_ranges"),
            loclists: self.get(".debug_loclists"),
            loc: self.get(".debug_loc"),
            sup_str: &[],
        }
    }
}

/// One list entry as the walker saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListItem {
    /// A resolved range or location: [begin, end).
    Range(u64, u64),
    /// A default location entry.
    Default,
    /// A raw entry: `DW_LLE_*`/`DW_RLE_*` name and operands.
    Raw(&'static str, Vec<u64>),
}

#[derive(Debug, Clone)]
pub struct MyAttr {
    pub attr: Attribute,
    pub string: Option<Result<Vec<u8>, Error>>,
    pub address: Option<Result<u64, Error>>,
    /// Section offset of the entry a unit or info reference points to.
    pub ref_off: Option<u64>,
    /// Offset of the list a range or location attribute names.
    pub list_off: Option<Result<u64, Error>>,
    pub ranges: Option<Result<Vec<ListItem>, Error>>,
    pub locs: Option<Result<Vec<ListItem>, Error>>,
    pub raw_locs: Option<Result<Vec<ListItem>, Error>>,
    /// Ranges as llvm-dwarfdump shows them without the skeleton: address
    /// indices in base address entries read as 0.
    pub unresolved_ranges: Option<Vec<(u64, u64)>>,
    pub block: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct MyDie {
    pub die: Die,
    pub depth: usize,
    pub attrs: Vec<MyAttr>,
    pub sibling: Option<Result<usize, Error>>,
}

#[derive(Debug, Clone)]
pub struct MyUnit {
    pub offset: usize,
    pub header: Result<UnitHeader, Error>,
    pub bases: Option<Result<UnitBases, Error>>,
    pub dies: Vec<MyDie>,
    /// The error that stopped the entry walk, if any.
    pub error: Option<Error>,
}

pub fn is_loc_attr(name: u64) -> bool {
    matches!(
        name,
        DW_AT_location
            | DW_AT_string_length
            | DW_AT_return_addr
            | DW_AT_data_member_location
            | DW_AT_frame_base
            | DW_AT_segment
            | DW_AT_static_link
            | DW_AT_use_location
            | DW_AT_vtable_elem_location
    )
}

pub fn is_range_attr(name: u64) -> bool {
    name == DW_AT_ranges || name == DW_AT_start_scope
}

/// What a `.dwo` file needs from its skeleton file: the skeleton units'
/// bases by DWO id, and the skeleton file's `.debug_addr` and
/// `.debug_ranges`.
pub struct Skeleton {
    pub bases: HashMap<u64, UnitBases>,
    pub addr: Vec<u8>,
    pub ranges: Vec<u8>,
}

impl Skeleton {
    pub fn from_file(s: &Sects) -> Skeleton {
        let mut bases = HashMap::new();
        for u in walk_section(s, ".debug_info", 0, None) {
            if let Some(Ok(b)) = u.bases {
                if b.has_dwo_id {
                    bases.insert(b.dwo_id, b);
                }
            }
        }
        Skeleton {
            bases,
            addr: s.get(".debug_addr").to_vec(),
            ranges: s.get(".debug_ranges").to_vec(),
        }
    }
}

/// Walks every `.debug_info` or `.debug_types` section, recording at most
/// `max_dies` entries per section. For a `.dwo` file, `skel` supplies the
/// skeleton's bases and sections.
pub fn walk_section(s: &Sects, sec: &str, max_dies: usize, skel: Option<&Skeleton>) -> Vec<MyUnit> {
    let mut units = Vec::new();
    for data in s.all(sec) {
        units.extend(walk_one(s, sec, data, max_dies, skel));
    }
    units
}

fn walk_one(s: &Sects, sec: &str, data: &[u8], max_dies: usize, skel: Option<&Skeleton>) -> Vec<MyUnit> {
    let mut secs = s.sections();
    secs.info = data;
    if let Some(sk) = skel {
        secs.addr = &sk.addr;
        secs.ranges = &sk.ranges;
    }
    let types = sec == ".debug_types";
    let mut units = Vec::new();
    let mut off = 0usize;
    let mut steps = 0usize;
    let mut total_dies = 0usize;
    while off < secs.info.len() {
        steps += 1;
        assert!(steps < STEP_CAP, "unit loop did not stop");
        let next = match next_unit_offset(secs.info, off) {
            Ok(n) => n,
            Err(_) => break,
        };
        assert!(next > off, "next_unit_offset did not advance");
        let header = if types {
            type_unit_header_at(secs.info, off)
        } else {
            unit_header_at(secs.info, off)
        };
        let mut u = MyUnit {
            offset: off,
            header,
            bases: None,
            dies: Vec::new(),
            error: None,
        };
        if let Ok(h) = header {
            walk_unit(s, secs, h, &mut u, max_dies.saturating_sub(total_dies), skel);
            total_dies += u.dies.len();
        }
        units.push(u);
        off = next;
    }
    units
}

/// Skeleton bases by DWO id, to resolve split units. Filled by the caller.
pub type SkeletonMap = HashMap<u64, UnitBases>;

fn walk_unit(s: &Sects, secs: Sections<'_>, h: UnitHeader, u: &mut MyUnit, max_dies: usize, skel: Option<&Skeleton>) {
    let start = match usize::try_from(h.abbrev_offset) {
        Ok(x) if x <= secs.abbrev.len() => x,
        _ => {
            u.error = Some(Error::BadOffset);
            return;
        }
    };
    let mut slots: Vec<usize> = Vec::new();
    let mut complete = false;
    if let Ok(info) = scan_table(secs.abbrev, start) {
        let n = (info.max_code.min(1 << 16) as usize) + 1;
        slots = vec![0; n];
        complete = index_table(secs.abbrev, start, &mut slots).unwrap_or(false);
    }
    let abbrevs = Abbrevs::indexed(secs.abbrev, start, &slots, complete);
    let unit = match Unit::new(secs.info, h, abbrevs) {
        Ok(x) => x,
        Err(e) => {
            u.error = Some(e);
            return;
        }
    };
    let bases = unit.bases(secs.addr);
    u.bases = Some(bases);
    let mut b = match bases {
        Ok(b) => b,
        Err(_) => UnitBases::for_unit(h),
    };
    if let Some(sk) = skel {
        if let Some(sb) = sk.bases.get(&b.dwo_id).filter(|_| b.has_dwo_id) {
            match b.with_skeleton(*sb, secs.addr, h.address_size) {
                Ok(x) => b = x,
                Err(e) => u.error = Some(e),
            }
        }
    }
    let enc = h.encoding();
    let mut off = h.entries_off;
    let mut depth = 0usize;
    let mut steps = 0usize;
    while off < h.end && u.dies.len() < max_dies {
        steps += 1;
        assert!(steps < STEP_CAP, "entry loop did not stop");
        let die = match unit.die_at(off) {
            Ok(d) => d,
            Err(e) => {
                u.error = Some(e);
                return;
            }
        };
        let mut rec = MyDie {
            die,
            depth,
            attrs: Vec::new(),
            sibling: None,
        };
        if die.is_null() {
            depth = depth.saturating_sub(1);
            u.dies.push(rec);
            assert!(die.attrs_off > off);
            off = die.attrs_off;
            continue;
        }
        rec.sibling = Some(unit.sibling(die));
        let mut c = unit.attrs(die);
        let mut n = 0usize;
        let mut err = None;
        loop {
            n += 1;
            assert!(n < STEP_CAP, "attribute loop did not stop");
            match unit.next_attr(c) {
                Ok(None) => break,
                Ok(Some((a, next))) => {
                    assert!(next.spec_off > c.spec_off, "attribute cursor did not advance");
                    assert!(next.value_off >= c.value_off);
                    rec.attrs.push(resolve_attr(s, secs, h, b, enc, a));
                    c = next;
                }
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        let end = unit.attrs_end(die);
        if let Some(e) = err {
            assert!(end.is_err(), "attrs_end succeeded where next_attr failed");
            u.dies.push(rec);
            u.error = Some(e);
            return;
        }
        let end = match end {
            Ok(e) => e,
            Err(e) => panic!("attrs_end failed ({e:?}) where next_attr succeeded"),
        };
        assert_eq!(end, c.value_off, "attrs_end disagrees with the cursor");
        assert!(end > off);
        if die.has_children {
            depth += 1;
        }
        // first_child agrees with attrs_end.
        if let Ok(Some(fc)) = unit.first_child(die) {
            assert_eq!(fc, end);
        }
        u.dies.push(rec);
        off = end;
    }
}

fn resolve_attr(
    s: &Sects,
    secs: Sections<'_>,
    h: UnitHeader,
    b: UnitBases,
    enc: ldb_dwarf::Encoding,
    a: Attribute,
) -> MyAttr {
    let mut m = MyAttr {
        attr: a,
        string: None,
        address: None,
        ref_off: None,
        list_off: None,
        ranges: None,
        locs: None,
        raw_locs: None,
        unresolved_ranges: None,
        block: None,
    };
    match attr_string(secs, enc, b.str_offsets_base, a.value) {
        Ok(Some(st)) => m.string = Some(Ok(st.to_vec())),
        Ok(None) => {}
        Err(e) => m.string = Some(Err(e)),
    }
    match attr_address(secs.addr, enc, b.addr_base, a.value) {
        Ok(Some(x)) => m.address = Some(Ok(x)),
        Ok(None) => {}
        Err(e) => m.address = Some(Err(e)),
    }
    match a.value {
        AttrValue::UnitRef(r) => m.ref_off = Some((h.offset as u64).wrapping_add(r)),
        AttrValue::InfoRef(r) => m.ref_off = Some(r),
        AttrValue::Block(o, n) | AttrValue::Exprloc(o, n) => {
            m.block = ldb_bytes::read::sub(secs.info, o, n).ok().map(|x| x.to_vec())
        }
        _ => {}
    }
    let v5 = h.version >= 5;
    let addr_ctx = |format| ListContext {
        format,
        address_size: h.address_size,
        addr: secs.addr,
        addr_base: b.addr_base,
    };
    if is_range_attr(a.name) {
        let (sec, fmt, off) = match a.value {
            AttrValue::RnglistIndex(i) => (
                secs.rnglists,
                ListFormat::V5,
                Some(list_offset(secs.rnglists, h.offset_size, b.rnglists_base, i)),
            ),
            AttrValue::SecOffset(o) if v5 => (secs.rnglists, ListFormat::V5, Some(Ok(o))),
            AttrValue::SecOffset(o) => (
                secs.ranges,
                ListFormat::V4,
                Some(Ok(o.wrapping_add(if s.is_dwo { b.gnu_ranges_base } else { 0 }))),
            ),
            _ => (secs.rnglists, ListFormat::V5, None),
        };
        if let Some(off) = off {
            m.list_off = Some(off);
            m.ranges = Some(off.and_then(|o| collect_ranges(sec, addr_ctx(fmt), o, b.base_address)));
            if let Ok(o) = off {
                m.unresolved_ranges = unresolved_ranges(sec, addr_ctx(fmt), o);
            }
        }
    }
    if is_loc_attr(a.name) {
        let gnu_dwo = s.is_dwo && !v5;
        let (sec, fmt, off) = match a.value {
            AttrValue::LoclistIndex(i) => (
                secs.loclists,
                ListFormat::V5,
                Some(list_offset(secs.loclists, h.offset_size, b.loclists_base, i)),
            ),
            AttrValue::SecOffset(o) if v5 => (secs.loclists, ListFormat::V5, Some(Ok(o))),
            AttrValue::SecOffset(o) if gnu_dwo => (secs.loc, ListFormat::GnuDwo, Some(Ok(o))),
            AttrValue::SecOffset(o) => (secs.loc, ListFormat::V4, Some(Ok(o))),
            _ => (secs.loc, ListFormat::V4, None),
        };
        if let Some(off) = off {
            m.list_off = Some(off);
            m.locs = Some(off.and_then(|o| collect_locs(sec, addr_ctx(fmt), o, b.base_address)));
            m.raw_locs = Some(off.and_then(|o| collect_raw_locs(sec, addr_ctx(fmt), o)));
        }
    }
    m
}

pub fn collect_ranges(sec: &[u8], ctx: ListContext<'_>, off: u64, base: u64) -> Result<Vec<ListItem>, Error> {
    let o = section_offset(sec, off)?;
    let mut c = ListCursor { off: o, base };
    let mut v = Vec::new();
    loop {
        assert!(v.len() < STEP_CAP, "range list did not stop");
        match next_range(sec, ctx, c)? {
            None => return Ok(v),
            Some((r, next)) => {
                assert!(next.off > c.off, "next_range did not advance");
                v.push(ListItem::Range(r.begin, r.end));
                c = next;
            }
        }
    }
}

pub fn collect_locs(sec: &[u8], ctx: ListContext<'_>, off: u64, base: u64) -> Result<Vec<ListItem>, Error> {
    let o = section_offset(sec, off)?;
    let mut c = ListCursor { off: o, base };
    let mut v = Vec::new();
    loop {
        assert!(v.len() < STEP_CAP, "location list did not stop");
        match next_location(sec, ctx, c)? {
            None => return Ok(v),
            Some((l, next)) => {
                assert!(next.off > c.off, "next_location did not advance");
                assert!(ldb_bytes::read::sub(sec, l.expr_off, l.expr_len).is_ok());
                v.push(if l.is_default { ListItem::Default } else { ListItem::Range(l.begin, l.end) });
                c = next;
            }
        }
    }
}

pub fn collect_raw_locs(sec: &[u8], ctx: ListContext<'_>, off: u64) -> Result<Vec<ListItem>, Error> {
    let mut o = section_offset(sec, off)?;
    let mut v = Vec::new();
    loop {
        assert!(v.len() < STEP_CAP, "raw location list did not stop");
        let (e, next) = location_entry_at(sec, o, ctx)?;
        assert!(next > o);
        let item = match e {
            LocListEntry::EndOfList => ListItem::Raw("DW_LLE_end_of_list", vec![]),
            LocListEntry::BaseAddressx(i) => ListItem::Raw("DW_LLE_base_addressx", vec![i]),
            LocListEntry::StartxEndx(a, b, _, _) => ListItem::Raw("DW_LLE_startx_endx", vec![a, b]),
            LocListEntry::StartxLength(a, b, _, _) => ListItem::Raw("DW_LLE_startx_length", vec![a, b]),
            LocListEntry::OffsetPair(a, b, _, _) => ListItem::Raw("DW_LLE_offset_pair", vec![a, b]),
            LocListEntry::DefaultLocation(_, _) => ListItem::Raw("DW_LLE_default_location", vec![]),
            LocListEntry::BaseAddress(a) => ListItem::Raw("DW_LLE_base_address", vec![a]),
            LocListEntry::StartEnd(a, b, _, _) => ListItem::Raw("DW_LLE_start_end", vec![a, b]),
            LocListEntry::StartLength(a, b, _, _) => ListItem::Raw("DW_LLE_start_length", vec![a, b]),
            LocListEntry::ViewPair(a, b) => ListItem::Raw("DW_LLE_GNU_view_pair", vec![a, b]),
        };
        let end = matches!(e, LocListEntry::EndOfList);
        v.push(item);
        if end {
            return Ok(v);
        }
        o = next;
    }
}

/// Ranges with every `base_addressx` index read as the address itself
/// (what llvm-dwarfdump prints for a `.dwo` file, having no `.debug_addr`). `None` if the list has other index entries,
/// or uses the unit's base address (which llvm-dwarfdump cannot know for a
/// split unit and fills with varying values).
pub fn unresolved_ranges(sec: &[u8], ctx: ListContext<'_>, off: u64) -> Option<Vec<(u64, u64)>> {
    let mut o = section_offset(sec, off).ok()?;
    let mut v = Vec::new();
    let mut base = 0u64;
    let mut have_base = false;
    loop {
        assert!(v.len() < STEP_CAP);
        let (e, next) = range_entry_at(sec, o, ctx).ok()?;
        match e {
            RangeListEntry::EndOfList => return Some(v),
            RangeListEntry::BaseAddressx(i) => {
                base = i;
                have_base = true;
            }
            RangeListEntry::BaseAddress(a) => {
                base = a;
                have_base = true;
            }
            RangeListEntry::OffsetPair(a, b) if have_base => {
                v.push((base.wrapping_add(a), base.wrapping_add(b)))
            }
            RangeListEntry::StartEnd(a, b) => v.push((a, b)),
            RangeListEntry::StartLength(a, n) => v.push((a, a.wrapping_add(n))),
            _ => return None,
        }
        o = next;
    }
}

/// Raw range list entries, for completeness of the walk.
pub fn collect_raw_ranges(sec: &[u8], ctx: ListContext<'_>, off: u64) -> Result<usize, Error> {
    let mut o = section_offset(sec, off)?;
    let mut n = 0;
    loop {
        assert!(n < STEP_CAP, "raw range list did not stop");
        let (e, next) = range_entry_at(sec, o, ctx)?;
        assert!(next > o);
        n += 1;
        if e == RangeListEntry::EndOfList {
            return Ok(n);
        }
        o = next;
    }
}

/// Name tables read from `src/consts.rs`: value to name, per prefix.
pub struct Names {
    pub by_name: HashMap<String, u64>,
}

impl Names {
    pub fn load() -> Names {
        let text = include_str!("../../src/consts.rs");
        let mut by_name = HashMap::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("pub const ") else { continue };
            let Some((name, rest)) = rest.split_once(':') else { continue };
            let Some((_, val)) = rest.split_once('=') else { continue };
            let val = val.trim().trim_end_matches(';');
            let v = u64::from_str_radix(val.trim_start_matches("0x"), 16).unwrap();
            by_name.insert(name.trim().to_string(), v);
        }
        Names { by_name }
    }

    pub fn value(&self, name: &str) -> Option<u64> {
        if let Some(&v) = self.by_name.get(name) {
            return Some(v);
        }
        // llvm-dwarfdump prints unknown values as e.g. `DW_AT_0x2139` or
        // `DW_TAG_unknown_4321`.
        let tail = name.rsplit('_').next()?;
        let t = tail.trim_start_matches("0x");
        u64::from_str_radix(t, 16).ok()
    }
}

/// A little-endian byte assembler for hand-built sections.
#[derive(Default, Clone)]
pub struct Asm(pub Vec<u8>);

impl Asm {
    pub fn new() -> Asm {
        Asm(Vec::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn u8(&mut self, v: u8) -> &mut Asm {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u24(&mut self, v: u32) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes()[..3]);
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn uleb(&mut self, v: u64) -> &mut Asm {
        leb128::write_unsigned(v, &mut self.0);
        self
    }
    pub fn sleb(&mut self, v: i64) -> &mut Asm {
        leb128::write_signed(v, &mut self.0);
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Asm {
        self.0.extend_from_slice(b);
        self
    }
    pub fn cstr(&mut self, s: &str) -> &mut Asm {
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
        self
    }
    /// Writes `v` at `off` as a 32-bit value (to patch a length).
    pub fn patch32(&mut self, off: usize, v: u32) {
        self.0[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    pub fn patch64(&mut self, off: usize, v: u64) {
        self.0[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
}
