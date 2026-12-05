//! Reading compiled test programs for the oracle: ELF sections, units,
//! a name index of globals, functions and types (qualified names), the
//! variables in scope at a pc (ldb-scope) and their locations (ldb-expr),
//! answered from a memory and register dump.

#![allow(dead_code, non_upper_case_globals)]

use std::collections::HashMap;

use ldb_cexpr::consts::*;
use ldb_cexpr::{Reply, TypeRef, VarLoc};
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::consts::*;
use ldb_dwarf::tables::attr_string;
use ldb_dwarf::unit::{next_unit_offset, unit_header_at};
use ldb_dwarf::{Abbrevs, AttrValue, Sections, Unit, UnitHeader};
use ldb_elf::Elf;
use ldb_fmt::Ctx;
use ldb_scope::scope::{self, EMPTY_ENTRY};
use ldb_scope::{Item, Loc as SLoc, Resolver, Var};
use ldb_symbols::{name_bytes, NameSections, SRC_INFO};

pub struct Bin {
    pub data: Vec<u8>,
    pub map: HashMap<String, (usize, usize)>,
}

impl Bin {
    pub fn load(path: &std::path::Path) -> Option<Bin> {
        let data = std::fs::read(path).ok()?;
        let mut map = HashMap::new();
        {
            let elf = Elf::parse(&data).ok()?;
            for i in 0..elf.section_count() {
                let sh = elf.section(i).ok()?;
                let Ok(n) = elf.section_name(&sh) else {
                    continue;
                };
                if sh.sh_type == 8 || sh.is_compressed() {
                    continue;
                }
                map.entry(String::from_utf8_lossy(n).into_owned())
                    .or_insert((sh.sh_offset as usize, sh.sh_size as usize));
            }
        }
        Some(Bin { data, map })
    }

    pub fn sec(&self, name: &str) -> &[u8] {
        match self.map.get(name) {
            Some(&(o, n)) if o + n <= self.data.len() => &self.data[o..o + n],
            _ => &[],
        }
    }

    pub fn sections(&self) -> Sections<'_> {
        Sections {
            info: self.sec(".debug_info"),
            abbrev: self.sec(".debug_abbrev"),
            str: self.sec(".debug_str"),
            line_str: self.sec(".debug_line_str"),
            str_offsets: self.sec(".debug_str_offsets"),
            addr: self.sec(".debug_addr"),
            rnglists: self.sec(".debug_rnglists"),
            ranges: self.sec(".debug_ranges"),
            loclists: self.sec(".debug_loclists"),
            loc: self.sec(".debug_loc"),
            sup_str: &[],
        }
    }
}

pub fn name_sections(s: Sections<'_>) -> NameSections<'_> {
    NameSections {
        info: s.info,
        types: &[],
        str: s.str,
        line_str: s.line_str,
        sup_str: s.sup_str,
        strtab: &[],
        dynstr: &[],
    }
}

pub struct UnitCtx {
    pub header: UnitHeader,
    pub slots: Vec<usize>,
    pub complete: bool,
}

impl UnitCtx {
    pub fn new(secs: Sections<'_>, off: usize) -> Option<UnitCtx> {
        let header = unit_header_at(secs.info, off).ok()?;
        let ab = header.abbrev_offset as usize;
        let info = scan_table(secs.abbrev, ab).ok()?;
        let n = (info.max_code as usize).saturating_add(1).min(1 << 16);
        let mut slots = vec![0usize; n];
        let complete = index_table(secs.abbrev, ab, &mut slots).ok()?;
        Some(UnitCtx {
            header,
            slots,
            complete,
        })
    }

    pub fn unit<'a>(&'a self, secs: Sections<'a>) -> Unit<'a> {
        let abbrevs = Abbrevs::indexed(
            secs.abbrev,
            self.header.abbrev_offset as usize,
            &self.slots,
            self.complete,
        );
        Unit::new(secs.info, self.header, abbrevs).unwrap()
    }

    pub fn resolver<'a>(&'a self, secs: Sections<'a>) -> Resolver<'a> {
        let unit = self.unit(secs);
        let bases = unit.bases(secs.addr).unwrap();
        Resolver {
            unit,
            secs,
            bases,
            src: SRC_INFO,
        }
    }
}

/// An entry of the name index.
#[derive(Clone, Debug)]
pub struct Entry {
    pub tag: u64,
    pub die: u64,
    pub unit: usize,
    /// Variables: the static address; functions: the entry.
    pub addr: Option<u64>,
    pub ty: Option<u64>,
    pub decl: bool,
}

pub struct Prog {
    pub bin: Bin,
    pub units: Vec<UnitCtx>,
    /// Qualified name -> entries.
    pub names: HashMap<String, Vec<Entry>>,
    /// DIE offset -> qualified name.
    pub qual: HashMap<u64, String>,
}

impl Prog {
    pub fn load(path: &std::path::Path) -> Prog {
        let bin = Bin::load(path).expect("ELF");
        let mut units = Vec::new();
        {
            let secs = bin.sections();
            let mut off = 0usize;
            while off < secs.info.len() {
                units.push(UnitCtx::new(secs, off).expect("unit"));
                match next_unit_offset(secs.info, off) {
                    Ok(n) if n > off => off = n,
                    _ => break,
                }
            }
        }
        let mut p = Prog {
            bin,
            units,
            names: HashMap::new(),
            qual: HashMap::new(),
        };
        p.index();
        p
    }

    pub fn secs(&self) -> Sections<'_> {
        self.bin.sections()
    }

    pub fn ctx(&self, u: usize) -> Ctx<'_> {
        let r = self.units[u].resolver(self.secs());
        Ctx::new(
            ldb_fmt::consts::SRC_INFO,
            r.unit,
            r.bases.str_offsets_base,
            self.secs(),
            &[],
        )
    }

    pub fn ctx_direct<'a>(&'a self, u: usize, direct: &'a [u8]) -> Ctx<'a> {
        let r = self.units[u].resolver(self.secs());
        Ctx::new(
            ldb_fmt::consts::SRC_INFO,
            r.unit,
            r.bases.str_offsets_base,
            self.secs(),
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

    fn string(&self, u: usize, v: AttrValue) -> Option<String> {
        let r = self.units[u].resolver(self.secs());
        match attr_string(self.secs(), r.unit.encoding(), r.bases.str_offsets_base, v) {
            Ok(Some(s)) => Some(String::from_utf8_lossy(s).into_owned()),
            _ => None,
        }
    }

    /// Walks every DIE, recording qualified names of globals, functions
    /// and types.
    fn index(&mut self) {
        let mut found: Vec<(String, Entry)> = Vec::new();
        let mut specs: Vec<(u64, Entry)> = Vec::new();
        let mut qual: HashMap<u64, String> = HashMap::new();
        let mut tys: HashMap<u64, u64> = HashMap::new();
        for ui in 0..self.units.len() {
            let r = self.units[ui].resolver(self.secs());
            let unit = r.unit;
            let h = self.units[ui].header;
            let mut p = h.entries_off;
            // (qualified prefix, tag) per open DIE with children.
            let mut stack: Vec<(String, u64)> = Vec::new();
            while p < h.end {
                let Ok(die) = unit.die_at(p) else { break };
                if die.is_null() {
                    stack.pop();
                    p = die.attrs_off;
                    continue;
                }
                let mut name = None;
                let mut ty = None;
                let mut loc = None;
                let mut spec = None;
                let mut low = None;
                let mut decl = false;
                let mut c = unit.attrs(die);
                while let Ok(Some((a, nc))) = unit.next_attr(c) {
                    match a.name {
                        DW_AT_name => name = self.string(ui, a.value),
                        DW_AT_type => ty = type_off(&unit, a.value),
                        DW_AT_location => {
                            if let AttrValue::Exprloc(o, n) = a.value {
                                let b = &self.secs().info[o..o + n];
                                if n == 9 && b[0] == 0x03 {
                                    loc = Some(u64::from_le_bytes(b[1..9].try_into().unwrap()));
                                } else if n >= 2 && b[0] == 0xa1 {
                                    // DW_OP_addrx
                                    if let Ok((i, _)) = ldb_dwarf::uleb(b, 1) {
                                        loc = ldb_dwarf::tables::address(
                                            self.secs().addr,
                                            8,
                                            r.bases.addr_base,
                                            i,
                                        )
                                        .ok();
                                    }
                                }
                            }
                        }
                        DW_AT_specification => spec = type_off(&unit, a.value),
                        DW_AT_low_pc => {
                            low = ldb_dwarf::tables::attr_address(
                                self.secs().addr,
                                unit.encoding(),
                                r.bases.addr_base,
                                a.value,
                            )
                            .ok()
                            .flatten();
                        }
                        DW_AT_declaration => decl = true,
                        _ => {}
                    }
                    c = nc;
                }
                let in_func = stack
                    .iter()
                    .any(|(_, t)| *t == DW_TAG_subprogram || *t == DW_TAG_lexical_block);
                let prefix = stack.last().map(|s| s.0.clone()).unwrap_or_default();
                let q = match &name {
                    Some(n) if prefix.is_empty() => n.clone(),
                    Some(n) => format!("{prefix}::{n}"),
                    None => prefix.clone(),
                };
                if name.is_some() {
                    qual.insert(die.offset as u64, q.clone());
                }
                if let Some(t) = ty {
                    tys.insert(die.offset as u64, t);
                }
                let e = Entry {
                    tag: die.tag,
                    die: die.offset as u64,
                    unit: ui,
                    addr: if die.tag == DW_TAG_subprogram {
                        low
                    } else {
                        loc
                    },
                    ty,
                    decl,
                };
                let keep = matches!(
                    die.tag,
                    DW_TAG_variable
                        | DW_TAG_subprogram
                        | DW_TAG_base_type
                        | DW_TAG_structure_type
                        | DW_TAG_class_type
                        | DW_TAG_union_type
                        | DW_TAG_enumeration_type
                        | DW_TAG_typedef
                );
                if keep && !in_func {
                    if let Some(s) = spec {
                        specs.push((s, e));
                    } else if name.is_some() {
                        found.push((q.clone(), e));
                    }
                }
                if die.has_children {
                    let scope_name = match die.tag {
                        DW_TAG_namespace
                        | DW_TAG_structure_type
                        | DW_TAG_class_type
                        | DW_TAG_union_type
                        | DW_TAG_enumeration_type => q.clone(),
                        _ => prefix.clone(),
                    };
                    stack.push((scope_name, die.tag));
                }
                p = c.value_off;
            }
        }
        for (s, mut e) in specs {
            if let Some(q) = qual.get(&s).cloned() {
                // The definition of a declared member or variable: its type
                // is the declaration's if it has none.
                if e.ty.is_none() {
                    e.ty = tys.get(&s).copied();
                }
                found.push((q, e));
            }
        }
        for (q, e) in found {
            self.names.entry(q).or_default().push(e);
        }
        self.qual = qual;
    }

    /// A global variable named `n` with a static address.
    pub fn global(&self, n: &str) -> Option<Entry> {
        self.names
            .get(n)?
            .iter()
            .find(|e| e.tag == DW_TAG_variable && e.addr.is_some() && e.ty.is_some())
            .cloned()
    }

    pub fn function(&self, n: &str) -> Option<Entry> {
        self.names
            .get(n)?
            .iter()
            .find(|e| e.tag == DW_TAG_subprogram && e.addr.is_some())
            .cloned()
    }

    /// A type named `n` (`tag` 0: any), definitions first.
    pub fn type_named(&self, tag: u8, n: &str) -> Option<Entry> {
        let want = |t: u64| match tag {
            TG_STRUCT => t == DW_TAG_structure_type || t == DW_TAG_class_type,
            TG_CLASS => t == DW_TAG_class_type || t == DW_TAG_structure_type,
            TG_UNION => t == DW_TAG_union_type,
            TG_ENUM => t == DW_TAG_enumeration_type,
            _ => matches!(
                t,
                DW_TAG_base_type
                    | DW_TAG_structure_type
                    | DW_TAG_class_type
                    | DW_TAG_union_type
                    | DW_TAG_enumeration_type
                    | DW_TAG_typedef
            ),
        };
        let v = self.names.get(n)?;
        v.iter()
            .find(|e| want(e.tag) && !e.decl)
            .or_else(|| v.iter().find(|e| want(e.tag)))
            .cloned()
    }

    /// The definition of the structure declared at `decl`.
    pub fn complete(&self, decl: u64) -> Option<Entry> {
        let q = self.qual.get(&decl)?;
        self.names
            .get(q)?
            .iter()
            .find(|e| !e.decl && e.tag != DW_TAG_variable && e.tag != DW_TAG_subprogram)
            .cloned()
    }

    /// The unit whose function contains `pc`, and the scope records there.
    pub fn scope_at(&self, pc: u64) -> Option<(usize, Vec<Item>)> {
        for (ui, u) in self.units.iter().enumerate() {
            let r = u.resolver(self.secs());
            let mut path = [EMPTY_ENTRY; 64];
            let mut st = scope::start(pc, 0);
            let mut items = Vec::new();
            while let Ok(Some((it, n))) = scope::next_item(r, st, &mut path) {
                items.push(it);
                st = n;
            }
            if items
                .iter()
                .any(|i| matches!(i, Item::Scope(s) if s.kind == ldb_scope::SCOPE_FUNCTION))
            {
                return Some((ui, items));
            }
        }
        None
    }

    pub fn var_name(&self, v: &Var) -> String {
        match name_bytes(name_sections(self.secs()), v.name) {
            Ok(b) => String::from_utf8_lossy(b).into_owned(),
            Err(_) => String::new(),
        }
    }
}

fn type_off(unit: &Unit<'_>, v: AttrValue) -> Option<u64> {
    match v {
        AttrValue::UnitRef(r) => unit.header.unit_ref_offset(r).ok().map(|o| o as u64),
        AttrValue::InfoRef(o) => Some(o),
        _ => None,
    }
}

/// The target state gdb dumped at the stop.
#[derive(Default, Clone)]
pub struct Dump {
    pub results: Vec<Result<String, String>>,
    pub pc: u64,
    pub cfa: Option<u64>,
    pub regs: HashMap<u64, u64>,
    pub regions: Vec<(u64, Vec<u8>)>,
}

impl Dump {
    pub fn read(&self, addr: u64, n: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..n {
            let a = addr.wrapping_add(i as u64);
            let mut got = None;
            for (base, b) in &self.regions {
                if a >= *base && a - *base < b.len() as u64 {
                    got = Some(b[(a - base) as usize]);
                    break;
                }
            }
            match got {
                Some(x) => v.push(x),
                None => break,
            }
        }
        v
    }
}

/// The frame: the variables of its scopes, innermost first, and the
/// function's frame base.
pub struct Frame {
    pub unit: usize,
    pub vars: Vec<Var>,
    pub frame_base: SLoc,
}

pub fn frame_at(p: &Prog, pc: u64) -> Option<Frame> {
    let (unit, items) = p.scope_at(pc)?;
    let mut vars = Vec::new();
    let mut frame_base = SLoc::OptimizedOut;
    let mut closing = false;
    for it in items {
        match it {
            Item::Scope(s) => {
                if closing {
                    break;
                }
                if s.kind == ldb_scope::SCOPE_FUNCTION || s.kind == ldb_scope::SCOPE_INLINED {
                    closing = true;
                }
                if s.kind == ldb_scope::SCOPE_FUNCTION {
                    frame_base = s.frame_base;
                }
            }
            Item::Var(v) => vars.push(v),
        }
    }
    Some(Frame {
        unit,
        vars,
        frame_base,
    })
}

/// Evaluates a location as the shell does (`vars::Eval::locate`).
pub fn locate(p: &Prog, f: &Frame, d: &Dump, loc: SLoc) -> VarLoc {
    match loc {
        SLoc::OptimizedOut | SLoc::Invalid => VarLoc::Unavailable(UA_OPTIMIZED_OUT),
        SLoc::Address(a) => VarLoc::Memory(a),
        SLoc::Const(v) => bytes(&v.to_le_bytes()),
        SLoc::ConstSigned(v) => bytes(&v.to_le_bytes()),
        SLoc::Expr(e) => {
            let Ok(b) = ldb_scope::expr_bytes(p.secs(), e) else {
                return VarLoc::Unavailable(UA_OTHER);
            };
            match run_expr(p, f, d, b, 0) {
                Ok(v) => v,
                Err(w) => VarLoc::Unavailable(w),
            }
        }
        _ => VarLoc::Unavailable(UA_OTHER),
    }
}

fn bytes(b: &[u8]) -> VarLoc {
    let mut data = [0u8; MAX_IMM];
    let n = b.len().min(MAX_IMM);
    data[..n].copy_from_slice(&b[..n]);
    VarLoc::Bytes { data, len: n as u8 }
}

fn run_expr(p: &Prog, f: &Frame, d: &Dump, expr: &[u8], depth: u32) -> Result<VarLoc, u8> {
    use ldb_expr::{Location as L, Outcome, Reply as R, Request as Q};
    let h = p.units[f.unit].header;
    let enc = ldb_expr::Encoding {
        version: h.version,
        address_size: 8,
        offset_size: h.offset_size,
    };
    let mut st = ldb_expr::State::location(enc, 0).map_err(|_| UA_OTHER)?;
    let mut reply = R::None;
    let mut pieces = Vec::new();
    for _ in 0..100_000 {
        match ldb_expr::step(expr, st, reply).map_err(|_| UA_OTHER)? {
            Outcome::Continue(s) => {
                st = s;
                reply = R::None;
            }
            Outcome::Piece(s, pc) => {
                st = s;
                reply = R::None;
                pieces.push(pc);
            }
            Outcome::Need(s, q) => {
                st = s;
                reply = match q {
                    Q::Register { reg } => match d.regs.get(&reg) {
                        Some(v) => R::Value(*v),
                        None => return Err(UA_REGISTER),
                    },
                    Q::Memory { addr, size } => {
                        let b = d.read(addr, size as usize);
                        if b.len() < size as usize {
                            return Err(UA_OTHER);
                        }
                        let mut v = [0u8; 8];
                        v[..b.len()].copy_from_slice(&b);
                        R::Value(u64::from_le_bytes(v))
                    }
                    Q::Cfa => match d.cfa {
                        Some(c) => R::Value(c),
                        None => return Err(UA_OTHER),
                    },
                    Q::FrameBase => {
                        if depth > 0 {
                            return Err(UA_OTHER);
                        }
                        let SLoc::Expr(e) = f.frame_base else {
                            return Err(UA_OTHER);
                        };
                        let b = ldb_scope::expr_bytes(p.secs(), e).map_err(|_| UA_OTHER)?;
                        match run_expr(p, f, d, b, depth + 1)? {
                            VarLoc::Memory(a) => R::Value(a),
                            VarLoc::Bytes { data, .. } => {
                                R::Value(u64::from_le_bytes(data[..8].try_into().unwrap()))
                            }
                            _ => return Err(UA_OTHER),
                        }
                    }
                    Q::EntryValue { .. } | Q::EntryRegister { .. } | Q::ParameterRef { .. } => {
                        return Err(UA_ENTRY_VALUE)
                    }
                    _ => return Err(UA_OTHER),
                };
            }
            Outcome::Done(fin) => {
                return match fin.location {
                    L::Empty => Err(UA_OPTIMIZED_OUT),
                    L::Memory(a) => Ok(VarLoc::Memory(a)),
                    L::Register(r) => match d.regs.get(&r) {
                        Some(v) => Ok(bytes(&v.to_le_bytes())),
                        None => Err(UA_REGISTER),
                    },
                    L::Value(v) => Ok(bytes(&v.bits.to_le_bytes())),
                    L::Bytes(o, n) => Ok(bytes(&expr[o..o + n])),
                    L::Pieces(_) => {
                        let mut out = Vec::new();
                        for pc in pieces {
                            let n = (pc.size_bits / 8) as usize;
                            let mut part = match pc.location {
                                L::Register(r) => match d.regs.get(&r) {
                                    Some(v) => v.to_le_bytes().to_vec(),
                                    None => return Err(UA_REGISTER),
                                },
                                L::Memory(a) => d.read(a, n),
                                L::Value(v) => v.bits.to_le_bytes().to_vec(),
                                _ => return Err(UA_OPTIMIZED_OUT),
                            };
                            part.resize(n, 0);
                            out.extend(part);
                        }
                        Ok(bytes(&out))
                    }
                    _ => Err(UA_OTHER),
                };
            }
        }
    }
    Err(UA_OTHER)
}

/// The identifier reply for `name` in frame `f` (innermost scope first,
/// then globals, then functions).
pub fn ident(p: &Prog, f: &Frame, d: &Dump, name: &str) -> Reply {
    for v in &f.vars {
        if p.var_name(v) == name {
            if v.ty.kind == ldb_symbols::REF_NONE {
                continue;
            }
            return Reply::Var {
                ty: TypeRef::Info(v.ty.offset),
                global: false,
                loc: locate(p, f, d, v.loc),
            };
        }
    }
    if let Some(g) = p.global(name) {
        return Reply::Var {
            ty: TypeRef::Info(g.ty.unwrap()),
            global: true,
            loc: VarLoc::Memory(g.addr.unwrap()),
        };
    }
    if let Some(func) = p.function(name) {
        return Reply::Function {
            addr: func.addr.unwrap(),
        };
    }
    Reply::NotFound
}
