//! Reading the DWARF of compiled test programs (oracle tests): sections,
//! units with abbreviation indexes, contexts for the renderer, and the
//! variables of the program.

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::consts::*;
use ldb_dwarf::tables::attr_string;
use ldb_dwarf::unit::{next_unit_offset, unit_header_at};
use ldb_dwarf::{Abbrevs, AttrValue, Sections, Unit, UnitBases, UnitHeader};
use ldb_elf::Elf;
use ldb_fmt::consts::SRC_INFO;
use ldb_fmt::Ctx;

/// An ELF file's bytes and its uncompressed `.debug_*` sections.
pub struct Prog {
    pub data: Vec<u8>,
    pub map: HashMap<String, (usize, usize)>,
}

impl Prog {
    pub fn load(path: &std::path::Path) -> Prog {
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
        Prog { data, map }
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

pub struct UnitData {
    pub header: UnitHeader,
    pub slots: Vec<usize>,
    pub complete: bool,
    pub bases: UnitBases,
}

/// A variable: its name, unit and `DW_AT_type`.
#[derive(Debug, Clone)]
pub struct Var {
    pub name: String,
    pub unit: usize,
    pub ty: AttrValue,
}

pub struct Dw<'a> {
    pub secs: Sections<'a>,
    pub units: Vec<UnitData>,
}

impl<'a> Dw<'a> {
    pub fn new(p: &'a Prog) -> Dw<'a> {
        let secs = p.sections();
        let mut units = Vec::new();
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
            let bases = unit.bases(secs.addr).unwrap();
            units.push(UnitData {
                header: h,
                slots,
                complete,
                bases,
            });
            off = next;
        }
        Dw { secs, units }
    }

    pub fn unit(&self, u: usize) -> Unit<'a> {
        let d = &self.units[u];
        // The slots live as long as `self`; the unit borrows them for `'a`
        // through a leaked copy (tests only).
        let slots: &'a [usize] = Box::leak(d.slots.clone().into_boxed_slice());
        Unit::new(
            self.secs.info,
            d.header,
            Abbrevs::indexed(
                self.secs.abbrev,
                d.header.abbrev_offset as usize,
                slots,
                d.complete,
            ),
        )
        .unwrap()
    }

    pub fn ctx(&self, u: usize, units: &[Unit<'a>], direct: &'a [u8]) -> Ctx<'a> {
        Ctx::new(
            SRC_INFO,
            units[u],
            self.units[u].bases.str_offsets_base,
            self.secs,
            direct,
        )
    }

    pub fn unit_at(&self, off: u64) -> Option<usize> {
        self.units
            .iter()
            .position(|u| u.header.offset as u64 == off)
    }

    pub fn unit_of(&self, die: u64) -> Option<usize> {
        self.units
            .iter()
            .position(|u| (u.header.entries_off as u64) <= die && die < u.header.end as u64)
    }

    pub fn type_unit(&self, sig: u64) -> Option<usize> {
        self.units
            .iter()
            .position(|u| u.header.is_type_unit() && u.header.type_signature == sig)
    }

    fn name(&self, u: &UnitData, v: AttrValue) -> Option<String> {
        let enc = u.header.encoding();
        match attr_string(self.secs, enc, u.bases.str_offsets_base, v) {
            Ok(Some(s)) => Some(String::from_utf8_lossy(s).into_owned()),
            _ => None,
        }
    }

    /// Global variables defined at unit level (with a location), and the
    /// variables and parameters of the function `func`.
    pub fn variables(&self, func: &str) -> (Vec<Var>, Vec<Var>) {
        let mut globals = Vec::new();
        let mut locals = Vec::new();
        for (ui, ud) in self.units.iter().enumerate() {
            let unit = self.unit(ui);
            let mut p = ud.header.entries_off;
            let mut depth = 0usize;
            let mut in_func: Option<usize> = None;
            while p < ud.header.end {
                let die = unit.die_at(p).unwrap();
                if die.is_null() {
                    depth = depth.saturating_sub(1);
                    if in_func == Some(depth) {
                        in_func = None;
                    }
                    p = die.attrs_off;
                    continue;
                }
                let mut name = None;
                let mut ty = None;
                let mut has_loc = false;
                let mut has_spec = false;
                let mut c = unit.attrs(die);
                while let Some((a, nc)) = unit.next_attr(c).unwrap() {
                    match a.name {
                        DW_AT_name => name = self.name(ud, a.value),
                        DW_AT_type => ty = Some(a.value),
                        DW_AT_location => has_loc = true,
                        DW_AT_specification => has_spec = true,
                        _ => {}
                    }
                    c = nc;
                }
                if die.tag == DW_TAG_subprogram
                    && depth == 1
                    && name.as_deref() == Some(func)
                    && die.has_children
                {
                    in_func = Some(depth);
                }
                let is_var = die.tag == DW_TAG_variable || die.tag == DW_TAG_formal_parameter;
                if let (true, Some(n), Some(t)) = (is_var, name.clone(), ty) {
                    let v = Var {
                        name: n,
                        unit: ui,
                        ty: t,
                    };
                    if depth == 1 && die.tag == DW_TAG_variable && has_loc && !has_spec {
                        globals.push(v);
                    } else if in_func.is_some() && depth > 1 {
                        locals.push(v);
                    }
                }
                if die.has_children {
                    depth += 1;
                }
                p = c.value_off;
            }
        }
        (globals, locals)
    }
}
