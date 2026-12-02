//! Reads the entries of an ELF file's DWARF with ldb-dwarf (tests only):
//! every entry with its attributes, the bytes of every exprloc, and every
//! location list resolved to (range, expression bytes).

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::consts::*;
use ldb_dwarf::lists::{next_location, ListContext, ListCursor, ListFormat};
use ldb_dwarf::tables::{attr_address, attr_string, list_offset, section_offset};
use ldb_dwarf::unit::{next_unit_offset, unit_header_at};
use ldb_dwarf::{Abbrevs, AttrValue, Sections, Unit, UnitBases, UnitHeader};
use ldb_elf::Elf;
use ldb_expr::Encoding;

/// The DWARF sections of one file.
pub struct Sects {
    pub data: Vec<u8>,
    pub map: HashMap<String, (usize, usize)>,
}

impl Sects {
    pub fn load(path: &std::path::Path) -> Sects {
        let data = std::fs::read(path).unwrap();
        let mut map = HashMap::new();
        {
            let elf = Elf::parse(&data).unwrap();
            for i in 0..elf.section_count() {
                let sh = elf.section(i).unwrap();
                if let Ok(n) = elf.section_name(&sh) {
                    let name = String::from_utf8_lossy(n).into_owned();
                    if name.starts_with(".debug_") && !sh.is_compressed() {
                        map.insert(name, (sh.sh_offset as usize, sh.sh_size as usize));
                    }
                }
            }
        }
        Sects { data, map }
    }

    pub fn get(&self, name: &str) -> &[u8] {
        match self.map.get(name) {
            Some(&(o, n)) => &self.data[o..o + n],
            None => &[],
        }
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

/// One location list entry: [begin, end), default flag, expression bytes.
#[derive(Debug, Clone)]
pub struct LocEntry {
    pub begin: u64,
    pub end: u64,
    pub is_default: bool,
    pub expr: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct AAttr {
    pub name: u64,
    pub form: u64,
    pub value: AttrValue,
    pub string: Option<String>,
    /// The address of an address-class value (`DW_FORM_addr`, `addrx`).
    pub address: Option<u64>,
    /// Bytes of an exprloc (or block) value.
    pub expr: Option<Vec<u8>>,
    /// A location list, if the attribute names one.
    pub list: Option<Vec<LocEntry>>,
}

#[derive(Debug, Clone)]
pub struct ADie {
    pub offset: usize,
    pub depth: usize,
    pub tag: u64,
    pub attrs: Vec<AAttr>,
    /// Index of the unit in `Dwarf::units`.
    pub unit: usize,
}

impl ADie {
    pub fn attr(&self, name: u64) -> Option<&AAttr> {
        self.attrs.iter().find(|a| a.name == name)
    }
    pub fn name(&self) -> Option<&str> {
        self.attr(DW_AT_name).and_then(|a| a.string.as_deref())
    }
    pub fn udata(&self, name: u64) -> Option<u64> {
        match self.attr(name)?.value {
            AttrValue::Udata(v) | AttrValue::Addr(v) => Some(v),
            AttrValue::Sdata(v) => Some(v as u64),
            _ => None,
        }
    }
}

pub struct AUnit {
    pub header: UnitHeader,
    pub enc: Encoding,
    pub bases: UnitBases,
}

pub struct Dwarf {
    pub units: Vec<AUnit>,
    pub dies: Vec<ADie>,
    /// Index into `dies` by section offset.
    pub by_offset: HashMap<usize, usize>,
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

pub fn load(s: &Sects) -> Dwarf {
    let secs = s.sections();
    let mut units = Vec::new();
    let mut dies = Vec::new();
    let mut off = 0usize;
    while off < secs.info.len() {
        let next = next_unit_offset(secs.info, off).unwrap();
        let h = unit_header_at(secs.info, off).unwrap();
        let start = h.abbrev_offset as usize;
        let info = scan_table(secs.abbrev, start).unwrap();
        let mut slots = vec![0usize; info.max_code as usize + 1];
        let complete = index_table(secs.abbrev, start, &mut slots).unwrap();
        let unit = Unit::new(
            secs.info,
            h,
            Abbrevs::indexed(secs.abbrev, start, &slots, complete),
        )
        .unwrap();
        let b = unit.bases(secs.addr).unwrap();
        let enc = Encoding {
            version: h.version,
            address_size: h.address_size,
            offset_size: h.offset_size,
        };
        let ui = units.len();
        units.push(AUnit {
            header: h,
            enc,
            bases: b,
        });
        let mut p = h.entries_off;
        let mut depth = 0usize;
        while p < h.end {
            let die = unit.die_at(p).unwrap();
            if die.is_null() {
                depth = depth.saturating_sub(1);
                p = die.attrs_off;
                continue;
            }
            let mut attrs = Vec::new();
            let mut c = unit.attrs(die);
            while let Some((a, nc)) = unit.next_attr(c).unwrap() {
                attrs.push(resolve(secs, h, b, a));
                c = nc;
            }
            dies.push(ADie {
                offset: die.offset,
                depth,
                tag: die.tag,
                attrs,
                unit: ui,
            });
            if die.has_children {
                depth += 1;
            }
            p = c.value_off;
        }
        off = next;
    }
    let by_offset = dies
        .iter()
        .enumerate()
        .map(|(i, d)| (d.offset, i))
        .collect();
    Dwarf {
        units,
        dies,
        by_offset,
    }
}

fn resolve(secs: Sections<'_>, h: UnitHeader, b: UnitBases, a: ldb_dwarf::Attribute) -> AAttr {
    let enc = h.encoding();
    let string = match attr_string(secs, enc, b.str_offsets_base, a.value) {
        Ok(Some(st)) => Some(String::from_utf8_lossy(st).into_owned()),
        _ => None,
    };
    let address = match attr_address(secs.addr, enc, b.addr_base, a.value) {
        Ok(Some(x)) => Some(x),
        _ => None,
    };
    let expr = match a.value {
        AttrValue::Exprloc(o, n) | AttrValue::Block(o, n) => Some(secs.info[o..o + n].to_vec()),
        _ => None,
    };
    let mut list = None;
    if is_loc_attr(a.name) {
        let v5 = h.version >= 5;
        let target = match a.value {
            AttrValue::LoclistIndex(i) => Some((
                secs.loclists,
                ListFormat::V5,
                list_offset(secs.loclists, h.offset_size, b.loclists_base, i).unwrap(),
            )),
            AttrValue::SecOffset(o) if v5 => Some((secs.loclists, ListFormat::V5, o)),
            AttrValue::SecOffset(o) => Some((secs.loc, ListFormat::V4, o)),
            _ => None,
        };
        if let Some((sec, format, o)) = target {
            let ctx = ListContext {
                format,
                address_size: h.address_size,
                addr: secs.addr,
                addr_base: b.addr_base,
            };
            let mut cur = ListCursor {
                off: section_offset(sec, o).unwrap(),
                base: b.base_address,
            };
            let mut v = Vec::new();
            while let Some((l, n)) = next_location(sec, ctx, cur).unwrap() {
                v.push(LocEntry {
                    begin: l.begin,
                    end: l.end,
                    is_default: l.is_default,
                    expr: sec[l.expr_off..l.expr_off + l.expr_len].to_vec(),
                });
                cur = n;
            }
            list = Some(v);
        }
    }
    AAttr {
        name: a.name,
        form: a.form,
        value: a.value,
        string,
        address,
        expr,
        list,
    }
}

impl Dwarf {
    pub fn die(&self, off: usize) -> Option<&ADie> {
        self.by_offset.get(&off).map(|&i| &self.dies[i])
    }

    /// Follows a unit or info reference attribute.
    pub fn follow(&self, d: &ADie, name: u64) -> Option<&ADie> {
        let a = d.attr(name)?;
        let off = match a.value {
            AttrValue::UnitRef(r) => self.units[d.unit].header.offset + r as usize,
            AttrValue::InfoRef(r) => r as usize,
            _ => return None,
        };
        self.die(off)
    }

    /// The name, directly or through `DW_AT_abstract_origin` and
    /// `DW_AT_specification`.
    pub fn name_of(&self, d: &ADie) -> Option<String> {
        let mut cur = d;
        for _ in 0..8 {
            if let Some(n) = cur.name() {
                return Some(n.to_string());
            }
            cur = self
                .follow(cur, DW_AT_abstract_origin)
                .or_else(|| self.follow(cur, DW_AT_specification))?;
        }
        None
    }

    /// Index range of the subtree below `dies[i]` (children and deeper).
    pub fn subtree(&self, i: usize) -> std::ops::Range<usize> {
        let d = self.dies[i].depth;
        let mut j = i + 1;
        while j < self.dies.len()
            && self.dies[j].depth > d
            && self.dies[j].unit == self.dies[i].unit
        {
            j += 1;
        }
        i + 1..j
    }

    /// Children of `dies[i]`.
    pub fn children(&self, i: usize) -> Vec<usize> {
        let d = self.dies[i].depth;
        self.subtree(i)
            .filter(|&j| self.dies[j].depth == d + 1)
            .collect()
    }

    /// [low, high) of an entry with `DW_AT_low_pc`/`DW_AT_high_pc`.
    pub fn pc_range(&self, d: &ADie) -> Option<(u64, u64)> {
        let lo = d.attr(DW_AT_low_pc)?.address?;
        let hi = match d.attr(DW_AT_high_pc)?.value {
            AttrValue::Udata(n) => lo + n,
            _ if d.attr(DW_AT_high_pc)?.address.is_some() => d.attr(DW_AT_high_pc)?.address?,
            _ => return None,
        };
        Some((lo, hi))
    }
}
