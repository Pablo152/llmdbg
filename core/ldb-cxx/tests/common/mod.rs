#![allow(non_upper_case_globals)]
//! Test helpers: an assembler for `.debug_info`/`.debug_abbrev` from DIE
//! trees, a mock target, and a driver that runs the renderer to the end,
//! answering every request.

#![allow(dead_code)]

pub mod dwarf;
pub mod stdlib;

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_dwarf::consts::*;
use ldb_dwarf::unit::unit_header_at;
use ldb_dwarf::{Abbrevs, Unit, UnitHeader};
use ldb_fmt::consts::*;
use ldb_fmt::{
    start, step, Config, Ctx, Error, Loc, Outcome, Reply, Request, Root, Summary, TypeRef,
};

/// An attribute value to assemble.
#[derive(Clone, Debug)]
pub enum V {
    /// `DW_FORM_udata`.
    U(u64),
    /// `DW_FORM_data1`, `data2`, `data4`, `data8` by size.
    D(u64, u8),
    /// `DW_FORM_sdata`.
    S(i64),
    /// `DW_FORM_string`.
    Str(&'static str),
    /// `DW_FORM_strp` into `.debug_str`.
    Strp(&'static str),
    /// `DW_FORM_ref4` to a labelled DIE of the same unit.
    Ref(&'static str),
    /// `DW_FORM_ref_addr` to a labelled DIE of any unit.
    RefAddr(&'static str),
    /// `DW_FORM_ref_sig8`.
    Sig(u64),
    /// `DW_FORM_flag_present`.
    Flag,
    /// `DW_FORM_block1`.
    Block(Vec<u8>),
    /// `DW_FORM_exprloc`.
    Expr(Vec<u8>),
    /// A raw form and its bytes, for hostile input.
    Raw(u64, Vec<u8>),
}

/// A DIE to assemble.
#[derive(Clone, Debug)]
pub struct D {
    pub tag: u64,
    pub label: Option<&'static str>,
    pub attrs: Vec<(u64, V)>,
    pub kids: Vec<D>,
}

pub fn d(tag: u64) -> D {
    D {
        tag,
        label: None,
        attrs: Vec::new(),
        kids: Vec::new(),
    }
}

impl D {
    pub fn l(mut self, label: &'static str) -> D {
        self.label = Some(label);
        self
    }
    pub fn a(mut self, at: u64, v: V) -> D {
        self.attrs.push((at, v));
        self
    }
    pub fn name(self, n: &'static str) -> D {
        self.a(DW_AT_name, V::Str(n))
    }
    pub fn ty(self, label: &'static str) -> D {
        self.a(DW_AT_type, V::Ref(label))
    }
    pub fn size(self, n: u64) -> D {
        self.a(DW_AT_byte_size, V::U(n))
    }
    pub fn k(mut self, kid: D) -> D {
        self.kids.push(kid);
        self
    }
}

// Common DIEs.

pub fn base(label: &'static str, name: &'static str, size: u64, enc: u8) -> D {
    d(DW_TAG_base_type)
        .l(label)
        .name(name)
        .size(size)
        .a(DW_AT_encoding, V::U(enc as u64))
}

pub fn member(name: &'static str, ty: &'static str, off: u64) -> D {
    d(DW_TAG_member)
        .name(name)
        .ty(ty)
        .a(DW_AT_data_member_location, V::U(off))
}

pub fn subrange(count: u64) -> D {
    d(DW_TAG_subrange_type).a(DW_AT_count, V::U(count))
}

pub fn array(label: &'static str, elem: &'static str, counts: &[u64]) -> D {
    let mut a = d(DW_TAG_array_type).l(label).ty(elem);
    for c in counts {
        a = a.k(subrange(*c));
    }
    a
}

pub fn ptr(label: &'static str, to: Option<&'static str>) -> D {
    let p = d(DW_TAG_pointer_type).l(label).size(8);
    match to {
        Some(t) => p.ty(t),
        None => p,
    }
}

pub fn enumr(name: &'static str, v: i64) -> D {
    let val = if v < 0 { V::S(v) } else { V::U(v as u64) };
    d(DW_TAG_enumerator).name(name).a(DW_AT_const_value, val)
}

/// A unit to assemble.
#[derive(Clone, Debug)]
pub struct UnitSpec {
    pub version: u16,
    /// `Some((signature, label of the type DIE))` for a DWARF 5 type unit.
    pub type_unit: Option<(u64, &'static str)>,
    pub dies: Vec<D>,
}

pub fn cu(dies: Vec<D>) -> UnitSpec {
    UnitSpec {
        version: 5,
        type_unit: None,
        dies,
    }
}

/// Assembled sections.
pub struct Built {
    pub info: Vec<u8>,
    pub abbrev: Vec<u8>,
    pub str: Vec<u8>,
    pub headers: Vec<UnitHeader>,
    pub labels: HashMap<&'static str, usize>,
}

fn form_of(v: &V) -> u64 {
    match v {
        V::U(_) => DW_FORM_udata,
        V::D(_, 1) => DW_FORM_data1,
        V::D(_, 2) => DW_FORM_data2,
        V::D(_, 4) => DW_FORM_data4,
        V::D(_, _) => DW_FORM_data8,
        V::S(_) => DW_FORM_sdata,
        V::Str(_) => DW_FORM_string,
        V::Strp(_) => DW_FORM_strp,
        V::Ref(_) => DW_FORM_ref4,
        V::RefAddr(_) => DW_FORM_ref_addr,
        V::Sig(_) => DW_FORM_ref_sig8,
        V::Flag => DW_FORM_flag_present,
        V::Block(_) => DW_FORM_block1,
        V::Expr(_) => DW_FORM_exprloc,
        V::Raw(f, _) => *f,
    }
}

fn uleb(v: u64) -> Vec<u8> {
    let mut b = Vec::new();
    leb128::write_unsigned(v, &mut b);
    b
}

fn sleb(v: i64) -> Vec<u8> {
    let mut b = Vec::new();
    leb128::write_signed(v, &mut b);
    b
}

struct Asm<'a> {
    info: Vec<u8>,
    abbrev: Vec<u8>,
    str: Vec<u8>,
    code: u64,
    labels: &'a HashMap<&'static str, usize>,
    unit_off: usize,
    /// (position in info, label, absolute?) to patch.
    fixups: Vec<(usize, &'static str, bool)>,
    found: HashMap<&'static str, usize>,
}

impl<'a> Asm<'a> {
    fn die(&mut self, x: &D) {
        self.code += 1;
        let code = self.code;
        self.abbrev.extend(uleb(code));
        self.abbrev.extend(uleb(x.tag));
        self.abbrev.push(if x.kids.is_empty() { 0 } else { 1 });
        for (at, v) in &x.attrs {
            self.abbrev.extend(uleb(*at));
            self.abbrev.extend(uleb(form_of(v)));
        }
        self.abbrev.extend([0, 0]);
        if let Some(l) = x.label {
            self.found.insert(l, self.info.len());
        }
        self.info.extend(uleb(code));
        for (_, v) in &x.attrs {
            self.value(v);
        }
        if !x.kids.is_empty() {
            for k in &x.kids {
                self.die(k);
            }
            self.info.push(0);
        }
    }

    fn value(&mut self, v: &V) {
        match v {
            V::U(x) => self.info.extend(uleb(*x)),
            V::D(x, n) => self.info.extend(&x.to_le_bytes()[..*n as usize]),
            V::S(x) => self.info.extend(sleb(*x)),
            V::Str(s) => {
                self.info.extend(s.as_bytes());
                self.info.push(0);
            }
            V::Strp(s) => {
                let off = self.str.len() as u32;
                self.str.extend(s.as_bytes());
                self.str.push(0);
                self.info.extend(off.to_le_bytes());
            }
            V::Ref(l) => {
                self.fixups.push((self.info.len(), l, false));
                self.info.extend([0; 4]);
            }
            V::RefAddr(l) => {
                self.fixups.push((self.info.len(), l, true));
                self.info.extend([0; 4]);
            }
            V::Sig(s) => self.info.extend(s.to_le_bytes()),
            V::Flag => {}
            V::Block(b) => {
                self.info.push(b.len() as u8);
                self.info.extend(b);
            }
            V::Expr(b) => {
                self.info.extend(uleb(b.len() as u64));
                self.info.extend(b);
            }
            V::Raw(_, b) => self.info.extend(b),
        }
    }
}

/// Assembles the units; DIE labels must be unique across units.
pub fn build(units: &[UnitSpec]) -> Built {
    // Two passes: the first finds every label's offset, the second patches.
    let empty = HashMap::new();
    let first = build_pass(units, &empty);
    build_pass(units, &first.labels)
}

fn build_pass(units: &[UnitSpec], labels: &HashMap<&'static str, usize>) -> Built {
    let mut a = Asm {
        info: Vec::new(),
        abbrev: Vec::new(),
        str: Vec::new(),
        code: 0,
        labels,
        unit_off: 0,
        fixups: Vec::new(),
        found: HashMap::new(),
    };
    let mut headers = Vec::new();
    for u in units {
        let unit_off = a.info.len();
        a.unit_off = unit_off;
        let abbrev_off = a.abbrev.len() as u32;
        a.code = 0;
        a.fixups.clear();
        a.info.extend([0; 4]); // length, patched below
        a.info.extend(u.version.to_le_bytes());
        let mut type_off_pos = None;
        if u.version >= 5 {
            a.info.push(if u.type_unit.is_some() {
                DW_UT_type
            } else {
                DW_UT_compile
            });
            a.info.push(8);
            a.info.extend(abbrev_off.to_le_bytes());
            if let Some((sig, _)) = u.type_unit {
                a.info.extend(sig.to_le_bytes());
                type_off_pos = Some(a.info.len());
                a.info.extend([0; 4]);
            }
        } else {
            a.info.extend(abbrev_off.to_le_bytes());
            a.info.push(8);
        }
        // A compile unit root holding the DIEs.
        let root = D {
            tag: if u.type_unit.is_some() {
                DW_TAG_type_unit
            } else {
                DW_TAG_compile_unit
            },
            label: None,
            attrs: vec![(DW_AT_language, V::U(0x0c))],
            kids: u.dies.clone(),
        };
        a.die(&root);
        a.abbrev.push(0);
        let len = (a.info.len() - unit_off - 4) as u32;
        a.info[unit_off..unit_off + 4].copy_from_slice(&len.to_le_bytes());
        if let (Some(p), Some((_, l))) = (type_off_pos, u.type_unit) {
            let off = labels.get(l).copied().unwrap_or(0).wrapping_sub(unit_off) as u32;
            a.info[p..p + 4].copy_from_slice(&off.to_le_bytes());
        }
        for (pos, l, abs) in a.fixups.clone() {
            let target = labels.get(l).copied().unwrap_or(0);
            let v = if abs {
                target as u32
            } else {
                target.wrapping_sub(unit_off) as u32
            };
            a.info[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
        }
        headers.push(
            unit_header_at(&a.info, unit_off)
                .ok()
                .unwrap_or_else(|| panic!("bad unit at {unit_off}")),
        );
    }
    let _ = a.labels;
    Built {
        info: a.info,
        abbrev: a.abbrev,
        str: a.str,
        headers,
        labels: a.found,
    }
}

impl Built {
    /// The unit-relative offset of a labelled DIE in unit `u`.
    pub fn rel(&self, u: usize, label: &str) -> u64 {
        (self.labels[label] - self.headers[u].offset) as u64
    }

    pub fn off(&self, label: &str) -> u64 {
        self.labels[label] as u64
    }

    pub fn ctx<'a>(&'a self, u: usize, direct: &'a [u8]) -> Ctx<'a> {
        let h = self.headers[u];
        let unit = Unit::new(
            &self.info,
            h,
            Abbrevs::unindexed(&self.abbrev, h.abbrev_offset as usize),
        )
        .unwrap();
        Ctx {
            src: SRC_INFO,
            unit,
            str_offsets_base: 0,
            str: &self.str,
            line_str: &[],
            str_offsets: &[],
            sup_str: &[],
            direct,
        }
    }

    pub fn unit_at(&self, off: u64) -> Option<usize> {
        self.headers.iter().position(|h| h.offset as u64 == off)
    }

    pub fn unit_of(&self, die: u64) -> Option<usize> {
        self.headers
            .iter()
            .position(|h| (h.entries_off as u64) <= die && die < h.end as u64)
    }

    pub fn type_unit(&self, sig: u64) -> Option<usize> {
        self.headers
            .iter()
            .position(|h| h.is_type_unit() && h.type_signature == sig)
    }
}

/// Target memory: readable regions.
#[derive(Default, Clone)]
pub struct Mem {
    pub regions: Vec<(u64, Vec<u8>)>,
}

impl Mem {
    pub fn with(addr: u64, b: &[u8]) -> Mem {
        Mem {
            regions: vec![(addr, b.to_vec())],
        }
    }

    pub fn add(&mut self, addr: u64, b: &[u8]) {
        self.regions.push((addr, b.to_vec()));
    }

    /// The reply to a memory request: the readable prefix.
    pub fn reply(&self, addr: u64, size: u32) -> Reply {
        let mut data = [0u8; WINDOW];
        let mut n = 0usize;
        while n < size as usize && n < WINDOW {
            match self.byte(addr.wrapping_add(n as u64)) {
                Some(b) => data[n] = b,
                None => break,
            }
            n += 1;
        }
        if n == 0 {
            Reply::Unavailable
        } else {
            Reply::Memory {
                data,
                len: n as u32,
            }
        }
    }

    fn byte(&self, a: u64) -> Option<u8> {
        for (base, b) in &self.regions {
            if a >= *base && a - *base < b.len() as u64 {
                return Some(b[(a - base) as usize]);
            }
        }
        None
    }
}

/// The result of a whole rendering.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub text: String,
    pub summary: Summary,
    pub requests: Vec<Request>,
    pub steps: u64,
}

pub const STEP_CAP: u64 = 1_000_000;

/// Renders `root` (relative to unit `u`) from `mem`/`direct`.
pub fn render_with(
    b: &Built,
    u: usize,
    root: Root,
    cfg: Config,
    budget: usize,
    direct: &[u8],
    mem: &Mem,
) -> Result<Rendered, Error> {
    let mut out = vec![0u8; budget + 64];
    let mut cur = u;
    let ctx0 = b.ctx(cur, direct);
    let mut st = start(ctx0, root, cfg, budget, out.len())?;
    let mut reply = Reply::None;
    let mut requests = Vec::new();
    let mut n = 0;
    loop {
        n += 1;
        assert!(n < STEP_CAP, "no end after {STEP_CAP} steps");
        let ctx = b.ctx(cur, direct);
        match step(ctx, st, reply, &mut out)? {
            Outcome::Continue(s) => {
                st = s;
                reply = Reply::None;
            }
            Outcome::Need(s, r) => {
                requests.push(r);
                st = s;
                reply = match r {
                    Request::Memory { addr, size } => mem.reply(addr, size),
                    Request::Unit { offset, .. } => switch(&mut cur, b.unit_at(offset)),
                    Request::UnitOf { die, .. } => switch(&mut cur, b.unit_of(die)),
                    Request::Signature { sig } => switch(&mut cur, b.type_unit(sig)),
                };
            }
            Outcome::Done(sum) => {
                let text = String::from_utf8(out[..sum.len].to_vec()).expect("output is UTF-8");
                assert!(sum.len <= budget);
                return Ok(Rendered {
                    text,
                    summary: sum,
                    requests,
                    steps: n,
                });
            }
        }
    }
}

fn switch(cur: &mut usize, to: Option<usize>) -> Reply {
    match to {
        Some(u) => {
            *cur = u;
            Reply::Unit
        }
        None => Reply::Unavailable,
    }
}

/// Renders the type labelled `ty` (in unit 0) at address `addr` of `mem`.
pub fn render(b: &Built, ty: &str, addr: u64, mem: &Mem, cfg: Config) -> String {
    let root = Root::new(TypeRef::Unit(b.rel(0, ty)), Loc::memory(addr));
    render_with(b, 0, root, cfg, 10_000, &[], mem).unwrap().text
}

/// Renders from direct bytes.
pub fn render_direct(b: &Built, ty: &str, bytes: &[u8], cfg: Config) -> String {
    let root = Root::new(TypeRef::Unit(b.rel(0, ty)), Loc::direct());
    render_with(b, 0, root, cfg, 10_000, bytes, &Mem::default())
        .unwrap()
        .text
}

pub fn le(v: &[u64], size: usize) -> Vec<u8> {
    let mut b = Vec::new();
    for x in v {
        b.extend(&x.to_le_bytes()[..size]);
    }
    b
}
