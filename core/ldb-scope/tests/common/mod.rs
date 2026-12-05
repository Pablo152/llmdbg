//! Shared test code: loading sections of an ELF file, a builder for
//! hand-made DWARF, drivers for the scope cursor and the line queries, and
//! the reference composition of line breakpoints the daemon is expected to
//! do (gdb's filters on top of `line_addresses`).

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::unit::{next_unit_offset, unit_header_at};
use ldb_dwarf::{Abbrevs, Sections, Unit, UnitHeader};
use ldb_elf::Elf;
use ldb_line::LineProgram;
use ldb_scope::lines::{after_prologue, line_addresses, LineAddrs};
use ldb_scope::scope::{self, PathEntry, EMPTY_ENTRY};
use ldb_scope::*;
use ldb_symbols::attrs::{collect as base_collect, name_ref};
use ldb_symbols::{name_bytes, NameSections, SRC_INFO};

// ---------------------------------------------------------------------------
// ELF sections

pub struct Bin {
    pub data: Vec<u8>,
    pub map: HashMap<String, (usize, usize)>,
}

impl Bin {
    pub fn load(path: &std::path::Path) -> Option<Bin> {
        Bin::from_bytes(std::fs::read(path).ok()?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Option<Bin> {
        let mut map = HashMap::new();
        {
            let elf = Elf::parse(&data).ok()?;
            for i in 0..elf.section_count() {
                let sh = elf.section(i).ok()?;
                let Ok(n) = elf.section_name(&sh) else {
                    continue;
                };
                let name = String::from_utf8_lossy(n).into_owned();
                if sh.sh_type == 8 || sh.is_compressed() {
                    continue;
                }
                map.entry(name)
                    .or_insert((sh.sh_offset as usize, sh.sh_size as usize));
            }
        }
        Some(Bin { data, map })
    }

    pub fn sec(&self, name: &str) -> &[u8] {
        match self.map.get(name) {
            Some(&(o, n)) if o.checked_add(n).is_some_and(|e| e <= self.data.len()) => {
                &self.data[o..o + n]
            }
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

    pub fn name_sections(&self) -> NameSections<'_> {
        name_sections(self.sections())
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

pub fn text(secs: Sections<'_>, n: NameRef) -> String {
    match name_bytes(name_sections(secs), n) {
        Ok(b) => String::from_utf8_lossy(b).into_owned(),
        Err(_) => "<bad name>".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Units

/// One unit of `.debug_info`, ready for queries. Owns its abbreviation
/// index.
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

    pub fn resolver<'a>(&'a self, secs: Sections<'a>) -> Option<Resolver<'a>> {
        let abbrevs = Abbrevs::indexed(
            secs.abbrev,
            self.header.abbrev_offset as usize,
            &self.slots,
            self.complete,
        );
        let unit = Unit::new(secs.info, self.header, abbrevs).ok()?;
        let bases = unit.bases(secs.addr).ok()?;
        Some(Resolver {
            unit,
            secs,
            bases,
            src: SRC_INFO,
        })
    }
}

/// Offsets of every unit in `.debug_info`.
pub fn unit_offsets(info: &[u8]) -> Vec<usize> {
    let mut v = Vec::new();
    let mut off = 0usize;
    while off < info.len() {
        v.push(off);
        match next_unit_offset(info, off) {
            Ok(n) if n > off => off = n,
            _ => break,
        }
    }
    v
}

/// Root attributes the line queries need: (stmt_list, comp_dir, name).
pub fn unit_line_info(r: Resolver<'_>) -> Option<(u64, Vec<u8>, String)> {
    let root = r.unit.root().ok()?;
    if root.is_null() {
        return None;
    }
    let (a, _) = base_collect(r.unit, root).ok()?;
    if !a.has_stmt_list {
        return None;
    }
    let cd = name_ref(r, a.has_comp_dir, a.comp_dir).ok()?;
    let comp = name_bytes(name_sections(r.secs), cd).ok()?.to_vec();
    let nm = name_ref(r, a.has_name, a.name).ok()?;
    let name = String::from_utf8_lossy(name_bytes(name_sections(r.secs), nm).ok()?).into_owned();
    Some((a.stmt_list, comp, name))
}

// ---------------------------------------------------------------------------
// Scope driver

/// Upper bound on records of one walk in tests (a hang would exceed it).
pub const ITEM_CAP: usize = 1_000_000;

/// All records of a walk, with a 64-entry path stack; `batch` > 0 uses
/// `fill` with that batch size.
pub fn scope_items(
    r: Resolver<'_>,
    pc: u64,
    func: usize,
    batch: usize,
) -> Result<Vec<Item>, Error> {
    let mut path = [EMPTY_ENTRY; 64];
    scope_items_with(r, pc, func, batch, &mut path)
}

pub fn scope_items_with(
    r: Resolver<'_>,
    pc: u64,
    func: usize,
    batch: usize,
    path: &mut [PathEntry],
) -> Result<Vec<Item>, Error> {
    let mut st = scope::start(pc, func);
    let mut v = Vec::new();
    if batch > 0 {
        let filler = Item::Var(Var {
            kind: 0,
            flags: 0,
            depth: 0,
            scope: 0,
            die: 0,
            name: ldb_symbols::NO_NAME,
            ty: NO_REF,
            decl_file: 0,
            decl_line: 0,
            loc: Loc::OptimizedOut,
            pending: NO_REF,
        });
        let mut buf = vec![filler; batch];
        loop {
            let f = scope::fill(r, st, path, &mut buf)?;
            v.extend_from_slice(&buf[..f.count]);
            assert!(v.len() < ITEM_CAP, "scope walk did not stop");
            st = f.state;
            if f.finished {
                return Ok(v);
            }
        }
    }
    while let Some((item, n)) = scope::next_item(r, st, path)? {
        v.push(item);
        assert!(v.len() < ITEM_CAP, "scope walk did not stop");
        st = n;
    }
    Ok(v)
}

/// A readable form of a walk: one line per record.
pub fn render(secs: Sections<'_>, items: &[Item]) -> Vec<String> {
    let mut out = Vec::new();
    for it in items {
        match it {
            Item::Scope(s) => out.push(format!(
                "scope k{} d{} {} call {}:{} fb {:?}",
                s.kind,
                s.depth,
                text(secs, s.name),
                s.call_file,
                s.call_line,
                s.frame_base
            )),
            Item::Var(v) => out.push(format!(
                "var k{} f{:#x} d{} {} line {} ty {:?} loc {:?}",
                v.kind,
                v.flags,
                v.depth,
                text(secs, v.name),
                v.decl_line,
                v.ty,
                v.loc
            )),
        }
    }
    out
}

/// Records split into inline frames, innermost first: each frame is the
/// scopes up to and including the first function or inlined call, with
/// their variables.
pub struct Frame {
    pub scopes: Vec<Scope>,
    pub vars: Vec<Var>,
}

impl Frame {
    /// The function or inlined call that ends the frame.
    pub fn function(&self) -> Option<Scope> {
        self.scopes.last().copied()
    }
}

pub fn frames(items: &[Item]) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::new();
    let mut cur = Frame {
        scopes: Vec::new(),
        vars: Vec::new(),
    };
    let mut closed = false;
    for it in items {
        match it {
            Item::Scope(s) => {
                if closed {
                    out.push(std::mem::replace(
                        &mut cur,
                        Frame {
                            scopes: Vec::new(),
                            vars: Vec::new(),
                        },
                    ));
                    closed = false;
                }
                cur.scopes.push(*s);
                if s.kind != SCOPE_BLOCK {
                    closed = true;
                }
            }
            Item::Var(v) => cur.vars.push(*v),
        }
    }
    if !cur.scopes.is_empty() {
        out.push(cur);
    }
    out
}

// ---------------------------------------------------------------------------
// Reference composition of line breakpoints (what the daemon does)

/// gdb's breakpoint locations for `file:line` in one unit, composed the
/// way gdb's linespec does it: `line_addresses` with `every_row`; keep the
/// first address per innermost scope (the first `Item::Scope` at it); then,
/// for a non-exact line, drop an address that is the entry of the function
/// or inlined call containing it when that function's line (`decl_line`,
/// or `call_line` for an inlined call) is after the requested one; then
/// move an address at or before its function's post-prologue address there
/// (gdb's `skip_prologue_sal`; `entry_only` keeps the entry, which is what
/// gdb does for GCC units with location lists). Returns the addresses and
/// the raw result.
pub fn gdb_like_breakpoints(
    r: Resolver<'_>,
    p: LineProgram<'_>,
    file: &[u8],
    comp_dir: &[u8],
    want: u64,
    entry_only: bool,
) -> Result<(Vec<u64>, LineAddrs), Error> {
    let mut buf = [0u64; 1024];
    let got = line_addresses(p, file, comp_dir, want, true, &mut buf)?;
    let mut kept: Vec<u64> = Vec::new();
    let mut blocks: Vec<u64> = Vec::new();
    for &a in &buf[..got.count] {
        let items = match scope_items(r, a, 0, 0) {
            Ok(v) => v,
            Err(_) => {
                kept.push(a);
                continue;
            }
        };
        let fr = frames(&items);
        let Some(first) = fr.first() else {
            kept.push(a);
            continue;
        };
        let inner = first.scopes[0];
        if blocks.contains(&inner.die) {
            continue;
        }
        blocks.push(inner.die);
        if !got.exact {
            if let Some(f) = first.function() {
                let fline = if f.kind == SCOPE_INLINED {
                    f.call_line
                } else {
                    f.decl_line
                };
                if f.entry == a && want < fline {
                    continue;
                }
            }
        }
        let outer = fr.last().unwrap().function().unwrap();
        let mut addr = a;
        if !entry_only && outer.kind == SCOPE_FUNCTION {
            if let Ok(pe) =
                after_prologue(p, p.program_offset(), outer.entry, function_end(r, outer))
            {
                if a <= pe.address {
                    addr = pe.address;
                }
            }
        }
        if !kept.contains(&addr) {
            kept.push(addr);
        }
    }
    kept.sort();
    Ok((kept, got))
}

/// The end of the range of the function `f` that holds its entry (for
/// `after_prologue`).
pub fn function_end(r: Resolver<'_>, f: Scope) -> u64 {
    match scope_items(r, f.entry, f.die as usize, 0) {
        Ok(items) => {
            for it in items {
                if let Item::Scope(s) = it {
                    if s.die == f.die {
                        return s.high;
                    }
                }
            }
            f.high
        }
        Err(_) => f.high,
    }
}

// ---------------------------------------------------------------------------
// Byte assembler and hand-built DWARF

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
    pub fn cstr(&mut self, s: &str) -> &mut Asm {
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Asm {
        self.0.extend_from_slice(b);
        self
    }
    pub fn patch32(&mut self, off: usize, v: u32) {
        self.0[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// An attribute value of a hand-built DIE; the form follows from the variant.
#[derive(Clone, Debug)]
pub enum V {
    Addr(u64),
    Data1(u8),
    Data2(u16),
    Data4(u32),
    Data8(u64),
    Data16(u64, u64),
    Udata(u64),
    Sdata(i64),
    Str(&'static str),
    /// `DW_FORM_strp` to a string added to `.debug_str`.
    Strp(&'static str),
    /// `DW_FORM_ref4` to a label (same unit).
    Ref(&'static str),
    /// `DW_FORM_ref_addr` to a label (any unit).
    RefAddr(&'static str),
    /// `DW_FORM_ref4` with a raw unit-relative value.
    RefRaw(u32),
    Sig8(u64),
    Exprloc(Vec<u8>),
    Block1(Vec<u8>),
    SecOffset(u32),
    Flag(bool),
    Present,
    Loclistx(u64),
    Rnglistx(u64),
    Addrx(u64),
}

impl V {
    fn form(&self) -> u64 {
        use ldb_dwarf::consts::*;
        match self {
            V::Addr(_) => DW_FORM_addr,
            V::Data1(_) => DW_FORM_data1,
            V::Data2(_) => DW_FORM_data2,
            V::Data4(_) => DW_FORM_data4,
            V::Data8(_) => DW_FORM_data8,
            V::Data16(_, _) => DW_FORM_data16,
            V::Udata(_) => DW_FORM_udata,
            V::Sdata(_) => DW_FORM_sdata,
            V::Str(_) => DW_FORM_string,
            V::Strp(_) => DW_FORM_strp,
            V::Ref(_) | V::RefRaw(_) => DW_FORM_ref4,
            V::RefAddr(_) => DW_FORM_ref_addr,
            V::Sig8(_) => DW_FORM_ref_sig8,
            V::Exprloc(_) => DW_FORM_exprloc,
            V::Block1(_) => DW_FORM_block1,
            V::SecOffset(_) => DW_FORM_sec_offset,
            V::Flag(_) => DW_FORM_flag,
            V::Present => DW_FORM_flag_present,
            V::Loclistx(_) => DW_FORM_loclistx,
            V::Rnglistx(_) => DW_FORM_rnglistx,
            V::Addrx(_) => DW_FORM_addrx,
        }
    }
}

/// A hand-built DIE.
#[derive(Clone, Debug)]
pub struct D {
    pub tag: u64,
    pub label: Option<&'static str>,
    pub attrs: Vec<(u64, V)>,
    pub children: Vec<D>,
}

pub fn die(tag: u64, attrs: Vec<(u64, V)>, children: Vec<D>) -> D {
    D {
        tag,
        label: None,
        attrs,
        children,
    }
}

pub fn ldie(label: &'static str, tag: u64, attrs: Vec<(u64, V)>, children: Vec<D>) -> D {
    D {
        tag,
        label: Some(label),
        attrs,
        children,
    }
}

/// Sections built by `build`.
#[derive(Default)]
pub struct Built {
    pub info: Vec<u8>,
    pub abbrev: Vec<u8>,
    pub str: Vec<u8>,
    pub loc: Vec<u8>,
    pub loclists: Vec<u8>,
    pub ranges: Vec<u8>,
    pub rnglists: Vec<u8>,
    pub addr: Vec<u8>,
    /// Label -> section offset of the DIE.
    pub labels: HashMap<&'static str, usize>,
    /// Unit offsets in `.debug_info`.
    pub units: Vec<usize>,
}

impl Built {
    pub fn sections(&self) -> Sections<'_> {
        Sections {
            info: &self.info,
            abbrev: &self.abbrev,
            str: &self.str,
            line_str: &[],
            str_offsets: &[],
            addr: &self.addr,
            rnglists: &self.rnglists,
            ranges: &self.ranges,
            loclists: &self.loclists,
            loc: &self.loc,
            sup_str: &[],
        }
    }
    pub fn at(&self, label: &str) -> usize {
        self.labels[label]
    }
}

struct Writer {
    info: Asm,
    abbrev: Asm,
    str: Asm,
    labels: HashMap<&'static str, usize>,
    /// (position, label, is unit-relative, unit offset)
    patches: Vec<(usize, &'static str, bool, usize)>,
    next_code: u64,
}

impl Writer {
    fn die(&mut self, d: &D, unit: usize) {
        let code = self.next_code;
        self.next_code += 1;
        self.abbrev
            .uleb(code)
            .uleb(d.tag)
            .u8(if d.children.is_empty() { 0 } else { 1 });
        for (at, v) in &d.attrs {
            self.abbrev.uleb(*at).uleb(v.form());
        }
        self.abbrev.u8(0).u8(0);
        if let Some(l) = d.label {
            self.labels.insert(l, self.info.len());
        }
        self.info.uleb(code);
        for (_, v) in &d.attrs {
            self.value(v, unit);
        }
        if !d.children.is_empty() {
            for c in &d.children {
                self.die(c, unit);
            }
            self.info.u8(0);
        }
    }

    fn value(&mut self, v: &V, unit: usize) {
        match v {
            V::Addr(a) => {
                self.info.u64(*a);
            }
            V::Data1(x) => {
                self.info.u8(*x);
            }
            V::Data2(x) => {
                self.info.u16(*x);
            }
            V::Data4(x) => {
                self.info.u32(*x);
            }
            V::Data8(x) => {
                self.info.u64(*x);
            }
            V::Data16(lo, hi) => {
                self.info.u64(*lo).u64(*hi);
            }
            V::Udata(x) | V::Loclistx(x) | V::Rnglistx(x) | V::Addrx(x) => {
                self.info.uleb(*x);
            }
            V::Sdata(x) => {
                self.info.sleb(*x);
            }
            V::Str(s) => {
                self.info.cstr(s);
            }
            V::Strp(s) => {
                let off = self.str.len() as u32;
                self.str.cstr(s);
                self.info.u32(off);
            }
            V::Ref(l) => {
                self.patches.push((self.info.len(), l, true, unit));
                self.info.u32(0);
            }
            V::RefAddr(l) => {
                self.patches.push((self.info.len(), l, false, unit));
                self.info.u32(0);
            }
            V::RefRaw(x) => {
                self.info.u32(*x);
            }
            V::Sig8(x) => {
                self.info.u64(*x);
            }
            V::Exprloc(b) => {
                self.info.uleb(b.len() as u64).bytes(b);
            }
            V::Block1(b) => {
                self.info.u8(b.len() as u8).bytes(b);
            }
            V::SecOffset(x) => {
                self.info.u32(*x);
            }
            V::Flag(b) => {
                self.info.u8(*b as u8);
            }
            V::Present => {}
        }
    }
}

/// Builds `.debug_info` (one unit per root, DWARF `version` 4 or 5, 32-bit,
/// 8-byte addresses) and `.debug_abbrev` (one table per unit).
pub fn build(version: u16, roots: &[D]) -> Built {
    let mut w = Writer {
        info: Asm::new(),
        abbrev: Asm::new(),
        str: Asm::new(),
        labels: HashMap::new(),
        patches: Vec::new(),
        next_code: 1,
    };
    let mut units = Vec::new();
    for root in roots {
        let unit = w.info.len();
        units.push(unit);
        let ab = w.abbrev.len() as u32;
        w.next_code = 1;
        w.info.u32(0).u16(version);
        if version >= 5 {
            w.info.u8(ldb_dwarf::consts::DW_UT_compile).u8(8).u32(ab);
        } else {
            w.info.u32(ab).u8(8);
        }
        w.die(root, unit);
        w.abbrev.u8(0);
        let len = (w.info.len() - unit - 4) as u32;
        w.info.patch32(unit, len);
    }
    for (pos, l, rel, unit) in w.patches.clone() {
        let target = *w.labels.get(l).unwrap_or_else(|| panic!("no label {l}"));
        let v = if rel { target - unit } else { target };
        w.info.patch32(pos, v as u32);
    }
    Built {
        info: w.info.0,
        abbrev: w.abbrev.0,
        str: w.str.0,
        labels: w.labels,
        units,
        ..Default::default()
    }
}

/// A resolver for unit `i` of a built set of sections (no abbreviation index).
pub fn built_resolver(b: &Built, i: usize) -> Resolver<'_> {
    let secs = b.sections();
    let header = unit_header_at(secs.info, b.units[i]).unwrap();
    let abbrevs = Abbrevs::unindexed(secs.abbrev, header.abbrev_offset as usize);
    let unit = Unit::new(secs.info, header, abbrevs).unwrap();
    let bases = unit.bases(secs.addr).unwrap();
    Resolver {
        unit,
        secs,
        bases,
        src: SRC_INFO,
    }
}

/// A deterministic pseudo-random generator for tests.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}
