//! Test helpers: an assembler for `.debug_info`/`.debug_abbrev` from DIE
//! trees (copied from ldb-fmt's tests), a mock target and symbol table, and
//! drivers that compile, evaluate and display an expression, answering
//! every request.

#![allow(dead_code)]

pub mod dwarf;
/// ldb-cxx's hand-built libstdc++ types (GCC 16's layouts), shared so that
/// the containers indexed here are the ones ldb-cxx recognises in its own
/// tests.
#[path = "../../../ldb-cxx/tests/common/stdlib.rs"]
pub mod stdlib;
/// The base type encodings ldb-cxx's fixtures use.
#[allow(unused_imports)]
use ldb_fmt::consts::{
    DW_ATE_boolean, DW_ATE_float, DW_ATE_signed, DW_ATE_signed_char, DW_ATE_unsigned,
    DW_ATE_unsigned_char,
};

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_cexpr::consts::*;
use ldb_cexpr::eval::{self, Value};
use ldb_cexpr::{compile, show, Error, Expr, Reply, Request, TypeRef, VarLoc};
use ldb_dwarf::consts::*;
use ldb_dwarf::unit::unit_header_at;
use ldb_dwarf::{Abbrevs, Unit, UnitHeader};
use ldb_fmt::consts::{SRC_INFO, WINDOW};
use ldb_fmt::{Config, Ctx};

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
        let mut m = Mem::default();
        m.add(addr, b);
        m
    }

    pub fn add(&mut self, addr: u64, b: &[u8]) {
        self.regions.push((addr, b.to_vec()));
    }

    pub fn byte(&self, a: u64) -> Option<u8> {
        for (base, b) in &self.regions {
            if a >= *base && a - *base < b.len() as u64 {
                return Some(b[(a - base) as usize]);
            }
        }
        None
    }

    /// The readable prefix of `size` bytes at `addr`.
    pub fn read(&self, addr: u64, size: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..size {
            match self.byte(addr.wrapping_add(i as u64)) {
                Some(b) => v.push(b),
                None => break,
            }
        }
        v
    }

    pub fn cexpr_reply(&self, addr: u64, size: u8) -> Reply {
        let b = self.read(addr, size as usize);
        if b.is_empty() {
            return Reply::Unavailable;
        }
        let mut data = [0u8; MAX_READ];
        data[..b.len()].copy_from_slice(&b);
        Reply::Memory {
            data,
            len: b.len() as u8,
        }
    }

    pub fn fmt_reply(&self, addr: u64, size: u32) -> ldb_fmt::Reply {
        let b = self.read(addr, (size as usize).min(WINDOW));
        if b.is_empty() {
            return ldb_fmt::Reply::Unavailable;
        }
        let mut data = [0u8; WINDOW];
        data[..b.len()].copy_from_slice(&b);
        ldb_fmt::Reply::Memory {
            data,
            len: b.len() as u32,
        }
    }
}

/// Where a test variable is.
#[derive(Clone, Debug)]
pub enum At {
    Mem(u64),
    Bytes(Vec<u8>),
    Gone(u8),
    Func(u64),
}

/// A symbol table and target state over assembled DWARF.
pub struct World {
    pub b: Built,
    pub mem: Mem,
    /// name -> (type label, location, global)
    pub vars: HashMap<String, (&'static str, At, bool)>,
    /// (tag, name) -> type label; tag TG_NONE matches any.
    pub types: HashMap<String, &'static str>,
    /// declaration label -> definition label
    pub complete: HashMap<u64, &'static str>,
    pub regs: HashMap<u64, u64>,
    pub lang: u8,
    /// The unit the frame is in.
    pub unit: usize,
}

impl World {
    pub fn new(b: Built) -> World {
        World {
            b,
            mem: Mem::default(),
            vars: HashMap::new(),
            types: HashMap::new(),
            complete: HashMap::new(),
            regs: HashMap::new(),
            lang: LANG_C,
            unit: 0,
        }
    }

    pub fn var(&mut self, name: &str, ty: &'static str, at: At) -> &mut World {
        self.vars.insert(name.to_string(), (ty, at, false));
        self
    }

    pub fn global(&mut self, name: &str, ty: &'static str, at: At) -> &mut World {
        self.vars.insert(name.to_string(), (ty, at, true));
        self
    }

    pub fn ty(&mut self, name: &str, label: &'static str) -> &mut World {
        self.types.insert(name.to_string(), label);
        self
    }

    pub fn tref(&self, label: &str) -> TypeRef {
        TypeRef::Info(self.b.off(label))
    }

    pub fn ident_reply(&self, name: &str) -> Reply {
        match self.vars.get(name) {
            None => Reply::NotFound,
            Some((ty, at, global)) => {
                let loc = match at {
                    At::Mem(a) => VarLoc::Memory(*a),
                    At::Bytes(b) => {
                        let mut data = [0u8; MAX_IMM];
                        data[..b.len()].copy_from_slice(b);
                        VarLoc::Bytes {
                            data,
                            len: b.len() as u8,
                        }
                    }
                    At::Gone(w) => VarLoc::Unavailable(*w),
                    At::Func(a) => return Reply::Function { addr: *a },
                };
                Reply::Var {
                    ty: self.tref(ty),
                    global: *global,
                    loc,
                }
            }
        }
    }

    fn type_reply(&self, tag: u8, name: &str) -> Reply {
        let key = match tag {
            TG_STRUCT => format!("struct {name}"),
            TG_UNION => format!("union {name}"),
            TG_ENUM => format!("enum {name}"),
            _ => name.to_string(),
        };
        match self.types.get(&key).or_else(|| self.types.get(name)) {
            Some(l) => Reply::Type(self.tref(l)),
            None => Reply::NotFound,
        }
    }

    /// Compiles `text`; returns the expression and the requests made.
    pub fn compile(&self, text: &str) -> Result<(Expr, Vec<Request>), Error> {
        let mut c = compile::Compiler::new(text.as_bytes(), self.lang)?;
        let mut cur = self.unit;
        let mut reply = Reply::None;
        let mut reqs = Vec::new();
        for _ in 0..100_000 {
            let ctx = self.b.ctx(cur, &[]);
            match compile::step(ctx, &mut c, reply)? {
                compile::Outcome::Done => return Ok((c.expr, reqs)),
                compile::Outcome::Continue => reply = Reply::None,
                compile::Outcome::Need(r) => {
                    reqs.push(r);
                    reply = match r {
                        Request::Ident { id } => {
                            let n = String::from_utf8_lossy(c.expr.ident(id as usize)).into_owned();
                            self.ident_reply(&n)
                        }
                        Request::Type { id } => {
                            let (tag, n) = c.expr.type_name(id as usize);
                            let n = String::from_utf8_lossy(n).into_owned();
                            self.type_reply(tag, &n)
                        }
                        Request::Complete { decl } => {
                            let off = match decl {
                                TypeRef::Info(o) => o,
                                _ => u64::MAX,
                            };
                            match self.complete.get(&off) {
                                Some(l) => Reply::Type(self.tref(l)),
                                None => Reply::NotFound,
                            }
                        }
                        Request::Unit { offset, .. } => switch(&mut cur, self.b.unit_at(offset)),
                        Request::UnitOf { die, .. } => switch(&mut cur, self.b.unit_of(die)),
                        Request::Signature { sig } => switch(&mut cur, self.b.type_unit(sig)),
                        _ => panic!("compile asked {r:?}"),
                    };
                }
            }
        }
        panic!(
            "compile of {text:?} did not finish: last requests {:?}",
            &reqs[reqs.len().saturating_sub(6)..]
        )
    }

    /// Evaluates a compiled expression.
    pub fn eval(&self, e: &Expr) -> Result<Value, Error> {
        let mut st = eval::start(e);
        let mut reply = Reply::None;
        for _ in 0..100_000 {
            match eval::step(e, &mut st, reply)? {
                eval::Outcome::Done(v) => return Ok(v),
                eval::Outcome::Continue => reply = Reply::None,
                eval::Outcome::Need(r) => {
                    reply = match r {
                        Request::Ident { id } => {
                            let n = String::from_utf8_lossy(e.ident(id as usize)).into_owned();
                            self.ident_reply(&n)
                        }
                        Request::Memory { addr, size } => self.mem.cexpr_reply(addr, size),
                        Request::Register { reg } => match self.regs.get(&reg) {
                            Some(v) => Reply::Register(*v),
                            None => Reply::Unavailable,
                        },
                        _ => panic!("eval asked {r:?}"),
                    };
                }
            }
        }
        panic!("eval did not finish")
    }

    /// Renders a value as `print` would.
    pub fn show(&self, e: &Expr, v: &Value) -> Result<String, Error> {
        match show::plan(e, v)? {
            show::Show::Fmt(root) => Ok(self.render(root, v.bytes())),
            show::Show::Text => {
                let mut buf = [0u8; 512];
                let n = show::text(e, v, &mut buf);
                Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
            }
            show::Show::TextCstr(root) => {
                let mut buf = [0u8; 512];
                let n = show::text(e, v, &mut buf);
                let t = String::from_utf8_lossy(&buf[..n]).into_owned();
                Ok(format!("{t} {}", self.render(root, &[])))
            }
        }
    }

    pub fn render(&self, root: ldb_fmt::Root, direct: &[u8]) -> String {
        let mut cfg = Config::DEFAULT;
        cfg.pointer_types = ldb_fmt::consts::PT_TOP;
        cfg.follow_char_ptr = true;
        cfg.c_tags = self.lang == LANG_C;
        let mut out = vec![0u8; 4096];
        let mut cur = self.unit;
        let mut st = ldb_fmt::start(self.b.ctx(cur, direct), root, cfg, 4000, out.len()).unwrap();
        let mut reply = ldb_fmt::Reply::None;
        for _ in 0..1_000_000 {
            let ctx = self.b.ctx(cur, direct);
            match ldb_fmt::step(ctx, st, reply, &mut out).unwrap() {
                ldb_fmt::Outcome::Continue(s) => {
                    st = s;
                    reply = ldb_fmt::Reply::None;
                }
                ldb_fmt::Outcome::Need(s, r) => {
                    st = s;
                    reply = match r {
                        ldb_fmt::Request::Memory { addr, size } => self.mem.fmt_reply(addr, size),
                        ldb_fmt::Request::Unit { offset, .. } => {
                            fswitch(&mut cur, self.b.unit_at(offset))
                        }
                        ldb_fmt::Request::UnitOf { die, .. } => {
                            fswitch(&mut cur, self.b.unit_of(die))
                        }
                        ldb_fmt::Request::Signature { sig } => {
                            fswitch(&mut cur, self.b.type_unit(sig))
                        }
                    };
                }
                ldb_fmt::Outcome::Done(s) => {
                    return String::from_utf8(out[..s.len].to_vec()).unwrap()
                }
            }
        }
        panic!("render did not finish")
    }

    /// Compile, evaluate and show; errors as `error: <message>`.
    pub fn p(&self, text: &str) -> String {
        let r = self.compile(text).and_then(|(e, _)| {
            let v = self.eval(&e)?;
            self.show(&e, &v)
        });
        match r {
            Ok(s) => s,
            Err(err) => {
                let mut buf = [0u8; 512];
                let n = show::message(text.as_bytes(), err, &mut buf);
                format!("error: {}", String::from_utf8_lossy(&buf[..n]))
            }
        }
    }

    /// The error kind of `text`, if any.
    pub fn kind(&self, text: &str) -> Option<ldb_cexpr::Kind> {
        let r = self.compile(text).and_then(|(e, _)| {
            let v = self.eval(&e)?;
            self.show(&e, &v)
        });
        r.err().map(|e| e.kind)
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

fn fswitch(cur: &mut usize, to: Option<usize>) -> ldb_fmt::Reply {
    match to {
        Some(u) => {
            *cur = u;
            ldb_fmt::Reply::Unit
        }
        None => ldb_fmt::Reply::Unavailable,
    }
}

pub fn le(v: &[u64], size: usize) -> Vec<u8> {
    let mut b = Vec::new();
    for x in v {
        b.extend(&x.to_le_bytes()[..size]);
    }
    b
}
