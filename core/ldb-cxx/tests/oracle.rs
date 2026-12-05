//! Oracle against gdb's libstdc++ pretty printers.
#![allow(non_upper_case_globals)]
//!
//! `tests/data/containers.cc` is compiled with g++ and clang++ at -O0 and
//! -O2, DWARF 4 and 5 (8 programs), and run under gdb in batch mode
//! (`tests/data/gdbcxx.py`): at the call of `marker`, gdb prints every
//! `g_*` global and every `l_*` local of `locals` with its pretty printers
//! (`output var`, limits off) and dumps the program's memory. Offline, each
//! variable is rendered by ldb-fmt (which drives ldb-cxx) from its
//! `DW_AT_type` at gdb's address, answering memory requests from the dump.
//! Both texts are parsed into one value tree and compared structurally:
//! summaries (`std::vector of length 3, capacity 4`, `std::map with 2
//! elements`, use counts), sizes, and every element. The presentation
//! differences that are by design are normalised and counted by class
//! (`Class`); any other difference fails the test.
//!
//! Skips with a message if gdb cannot run a process here, its libstdc++
//! printers do not load, or no compiler is found. `LDB_CXX_ORACLE_SHOW=1`
//! prints every pair of texts.

#![allow(clippy::too_many_arguments, clippy::type_complexity)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::dwarf::{Dw, Prog, Var};
use ldb_cxx::consts::*;
use ldb_cxx::{recognize, Dies};
use ldb_dwarf::consts::*;
use ldb_dwarf::{Abbrevs, Unit};
use ldb_fmt::consts::*;
use ldb_fmt::{start, step, Config, Loc, Outcome, Reply, Request, Root, TypeRef};

// ---------------------------------------------------------------------------
// Building and running

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-cxx-oracle");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn newer(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => match (x.modified(), y.modified()) {
            (Ok(p), Ok(q)) => p > q,
            _ => false,
        },
        _ => false,
    }
}

fn compile(cc: &str, src: &Path, opt: &str, dwarf: u32, out: &Path) -> bool {
    if newer(out, src) {
        return true;
    }
    let r = Command::new(cc)
        .args([opt, "-g", &format!("-gdwarf-{dwarf}"), "-std=c++20", "-o"])
        .arg(out)
        .arg(src)
        .output();
    match r {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            eprintln!("{cc} failed: {}", String::from_utf8_lossy(&o.stderr));
            false
        }
        Err(_) => false,
    }
}

struct GdbVar {
    name: String,
    addr: Option<u64>,
    text: Option<String>,
}

struct Dump {
    printers: bool,
    vars: Vec<GdbVar>,
    regions: Vec<(u64, Vec<u8>)>,
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn unescape_line(s: &str) -> String {
    let mut r = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => r.push('\n'),
                Some(x) => r.push(x),
                None => {}
            }
        } else {
            r.push(c);
        }
    }
    r
}

fn run_gdb(exe: &Path, names: &[String]) -> Option<Dump> {
    let out = tmp().join(format!(
        "{}.dump",
        exe.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&out);
    let r = Command::new("gdb")
        .args(["-batch", "-nx", "-x"])
        .arg(data("gdbcxx.py"))
        .arg(exe)
        .env("LDB_CXX_OUT", &out)
        .env("LDB_CXX_VARS", names.join(","))
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .output()
        .ok()?;
    let text = match std::fs::read_to_string(&out) {
        Ok(t) => t,
        Err(_) => {
            eprintln!(
                "gdb produced no dump: {}",
                String::from_utf8_lossy(&r.stderr)
            );
            return None;
        }
    };
    let mut d = Dump {
        printers: false,
        vars: Vec::new(),
        regions: Vec::new(),
    };
    for line in text.lines() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "printers" => d.printers = rest == "True",
            "var" => {
                let w: Vec<&str> = rest.split(' ').collect();
                d.vars.push(GdbVar {
                    name: w[0].to_string(),
                    addr: if w[1] == "-" {
                        None
                    } else {
                        Some(u64::from_str_radix(w[1], 16).unwrap())
                    },
                    text: None,
                });
            }
            "text" => d.vars.last_mut().unwrap().text = Some(unescape_line(rest)),
            "region" => {
                let (a, h) = rest.split_once(' ').unwrap();
                d.regions.push((u64::from_str_radix(a, 16).unwrap(), unhex(h)));
            }
            _ => {}
        }
    }
    if d.regions.is_empty() {
        eprintln!(
            "gdb could not run the program: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        return None;
    }
    Some(d)
}

fn reply_mem(regions: &[(u64, Vec<u8>)], addr: u64, size: u32) -> Reply {
    for (base, b) in regions {
        if addr >= *base && addr - base < b.len() as u64 {
            let off = (addr - base) as usize;
            let n = (b.len() - off).min(size as usize).min(WINDOW);
            let mut data = [0u8; WINDOW];
            data[..n].copy_from_slice(&b[off..off + n]);
            return Reply::Memory {
                data,
                len: n as u32,
            };
        }
    }
    Reply::Unavailable
}

/// Renders a variable with ldb-fmt (and so ldb-cxx).
fn ours<'a>(
    dw: &Dw<'a>,
    units: &[Unit<'a>],
    v: &Var,
    addr: u64,
    regions: &[(u64, Vec<u8>)],
    cfg: Config,
) -> String {
    let ty = TypeRef::from_attr(v.ty).expect("type reference");
    let root = Root::new(ty, Loc::memory(addr));
    ours_root(dw, units, v, root, regions, cfg)
}

/// Renders `root` starting in the unit of `v`.
fn ours_root<'a>(
    dw: &Dw<'a>,
    units: &[Unit<'a>],
    v: &Var,
    root: Root,
    regions: &[(u64, Vec<u8>)],
    cfg: Config,
) -> String {
    let mut out = vec![0u8; 1 << 20];
    let mut cur = v.unit;
    let mut st = start(dw.ctx(cur, units, &[]), root, cfg, out.len(), out.len()).unwrap();
    let mut reply = Reply::None;
    for _ in 0..10_000_000 {
        match step(dw.ctx(cur, units, &[]), st, reply, &mut out).unwrap() {
            Outcome::Continue(s) => {
                st = s;
                reply = Reply::None;
            }
            Outcome::Need(s, r) => {
                st = s;
                let to = match r {
                    Request::Memory { addr, size } => {
                        reply = reply_mem(regions, addr, size);
                        continue;
                    }
                    Request::Unit { offset, .. } => dw.unit_at(offset),
                    Request::UnitOf { die, .. } => dw.unit_of(die),
                    Request::Signature { sig } => dw.type_unit(sig),
                };
                reply = match to {
                    Some(u) => {
                        cur = u;
                        Reply::Unit
                    }
                    None => Reply::Unavailable,
                };
            }
            Outcome::Done(sum) => {
                assert!(!sum.truncated, "{} was cut", v.name);
                return String::from_utf8(out[..sum.len].to_vec()).unwrap();
            }
        }
    }
    panic!("rendering {} did not end", v.name);
}

fn oracle_config() -> Config {
    let mut c = Config::DEFAULT;
    c.max_elements = 100_000;
    c.max_string = 100_000;
    c.max_depth = 8;
    c.follow_char_ptr = true;
    c.pointer_types = PT_TOP;
    c.c_tags = false;
    // gdb shows no repeats inside pretty-printed containers.
    c.repeats = 0;
    c
}

// ---------------------------------------------------------------------------
// One value tree for both texts

#[derive(Debug, Clone, PartialEq)]
enum Label {
    Name(String),
    Key(Box<Val>),
    Base(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Val {
    /// A number, pointer, character, enumerator, `true`...
    Tok(String),
    /// A string literal, as written (prefix and quotes included).
    Str(String),
    Agg(Vec<(Option<Label>, Val)>),
    /// A pretty-printer summary and the value after ` = `, if any; `true`
    /// if gdb wrote `X containing Y` (Y is then the only child).
    Pretty(String, Option<Box<Val>>, bool),
    /// `<...>`.
    Mark(String),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn at(&self, w: &str) -> bool {
        self.s[self.i..].starts_with(w.as_bytes())
    }
    fn peek(&self) -> u8 {
        if self.i < self.s.len() {
            self.s[self.i]
        } else {
            0
        }
    }
    fn text(&self, a: usize, b: usize) -> String {
        String::from_utf8_lossy(&self.s[a..b]).into_owned()
    }
    fn skip_ws(&mut self) {
        while self.peek() == b' ' {
            self.i += 1;
        }
    }

    /// Past a balanced `open`..`close` run starting at `i` (quotes inside
    /// respected).
    fn balanced(&mut self, open: u8, close: u8) {
        let mut depth = 0;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == b'\'' || c == b'"' {
                self.quoted(c);
                continue;
            }
            self.i += 1;
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }

    fn quoted(&mut self, q: u8) {
        self.i += 1;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            self.i += 1;
            if c == b'\\' {
                self.i += 1;
            } else if c == q {
                return;
            }
        }
    }

    fn value(&mut self) -> Val {
        self.skip_ws();
        if self.at("std::") || self.at("empty std::") {
            return self.pretty();
        }
        match self.peek() {
            b'{' => self.agg(),
            b'"' => {
                let a = self.i;
                self.quoted(b'"');
                Val::Str(self.text(a, self.i))
            }
            b'<' => {
                let a = self.i;
                self.balanced(b'<', b'>');
                Val::Mark(self.text(a, self.i))
            }
            b'L' | b'u' | b'U' if self.string_prefix() => {
                let a = self.i;
                while self.peek() != b'"' {
                    self.i += 1;
                }
                self.quoted(b'"');
                Val::Str(self.text(a, self.i))
            }
            _ => self.atom(),
        }
    }

    fn string_prefix(&self) -> bool {
        self.at("L\"") || self.at("u\"") || self.at("U\"") || self.at("u8\"")
    }

    fn atom(&mut self) -> Val {
        let a = self.i;
        let mut depth = 0;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == b'\'' {
                self.quoted(c);
                continue;
            }
            if depth == 0 && (c == b',' || c == b'}' || c == b']') {
                break;
            }
            if c == b'(' {
                depth += 1;
            } else if c == b')' {
                depth -= 1;
            }
            self.i += 1;
        }
        Val::Tok(self.text(a, self.i).trim().to_string())
    }

    fn agg(&mut self) -> Val {
        self.i += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == b'}' || self.i >= self.s.len() {
                self.i += 1;
                return Val::Agg(items);
            }
            let label = self.label();
            let v = self.value();
            items.push((label, v));
            self.skip_ws();
            if self.peek() == b',' {
                self.i += 1;
            }
        }
    }

    fn label(&mut self) -> Option<Label> {
        let save = self.i;
        match self.peek() {
            b'[' => {
                self.i += 1;
                let k = self.value();
                if self.peek() == b']' && self.s[self.i + 1..].starts_with(b" = ") {
                    self.i += 4;
                    return Some(Label::Key(Box::new(k)));
                }
                self.i = save;
                None
            }
            b'<' => {
                self.balanced(b'<', b'>');
                if self.at(" = ") {
                    let n = self.text(save + 1, self.i - 1);
                    self.i += 3;
                    return Some(Label::Base(n));
                }
                self.i = save;
                None
            }
            _ => {
                while self.i < self.s.len() {
                    let c = self.s[self.i];
                    if c.is_ascii_alphanumeric() || c == b'_' || c == b':' || c == b'$' {
                        self.i += 1;
                    } else if c == b'(' && self.at("()") {
                        self.i += 2;
                    } else {
                        break;
                    }
                }
                if self.i > save && self.at(" = ") {
                    let n = self.text(save, self.i);
                    self.i += 3;
                    return Some(Label::Name(n));
                }
                self.i = save;
                None
            }
        }
    }

    /// `std::name<..>` and the summary suffixes gdb and ldb-cxx write.
    fn pretty(&mut self) -> Val {
        let a = self.i;
        if self.at("empty ") {
            self.i += 6;
        }
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == b'<' {
                self.balanced(b'<', b'>');
            } else if c.is_ascii_alphanumeric() || c == b'_' || c == b':' {
                self.i += 1;
            } else {
                break;
            }
        }
        loop {
            if self.at(" of length ") {
                self.i += 11;
                self.digits();
                if self.at(", capacity ") {
                    self.i += 11;
                    self.digits();
                }
            } else if self.at(" with ") {
                self.i += 6;
                self.digits();
                if self.at(" elements") {
                    self.i += 9;
                } else if self.at(" element") {
                    self.i += 8;
                }
            } else if self.at(" (") {
                self.i += 1;
                self.balanced(b'(', b')');
            } else if self.at(" [") {
                self.i += 1;
                self.balanced(b'[', b']');
            } else if self.at(" <corrupt:") {
                self.i += 1;
                self.balanced(b'<', b'>');
            } else if self.at(" containing std::") || self.at(" containing empty std::") {
                let summary = self.text(a, self.i);
                self.i += 12;
                let inner = self.pretty();
                return Val::Pretty(summary, Some(Box::new(inner)), true);
            } else if self.at(" containing") {
                self.i += 11;
            } else {
                break;
            }
        }
        let summary = self.text(a, self.i);
        if self.at(" = ") {
            self.i += 3;
            let v = self.value();
            return Val::Pretty(summary, Some(Box::new(v)), false);
        }
        Val::Pretty(summary, None, false)
    }

    fn digits(&mut self) {
        while self.peek().is_ascii_digit() {
            self.i += 1;
        }
    }
}

fn parse(s: &str) -> Val {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    p.value()
}

// ---------------------------------------------------------------------------
// Comparison

/// What a difference is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    /// gdb labels list and set elements `[0] = `; ldb-cxx does not (as the
    /// task's `std::set with 2 elements = {"design", "lobby"}`).
    IndexLabels,
    /// gdb has no size for `std::__cxx11::list` (`empty std::__cxx11::list`);
    /// ldb-cxx writes `std::list with N elements` from `_M_size` (checked
    /// against the elements here).
    ListSummary,
    /// gdb has no printer for std::array (`{_M_elems = {..}}`); ldb-cxx
    /// writes `std::array of length N = {..}`.
    ArrayRaw,
    /// gdb has no printer for std::function (its members); ldb-cxx writes
    /// `std::function = {target = 0x..}` or `std::function [empty]`,
    /// compared with `_M_functor._M_unused._M_object` and `_M_manager`.
    FunctionRaw,
    /// gdb writes `std::optional containing std::map ...` and
    /// `std::variant [index 1] containing std::vector ...` for a contained
    /// pretty-printed value; ldb-cxx `... = {[contained value] = std::map
    /// ...}`, `... = {std::vector ...}`.
    Containing,
    /// The template argument in a summary is spelled by gdb with its
    /// namespaces and C names (`std::unique_ptr<std::__cxx11::basic_string<..>>`,
    /// `std::atomic<long>`), by ldb-fmt from the DWARF names
    /// (`std::unique_ptr<basic_string<..>>`, `std::atomic<long int>`).
    TypeName,
    /// gdb qualifies scoped enumerators (`Color::Red`); ldb-fmt writes the
    /// enumerator's DWARF name (`Red`).
    EnumQualified,
    /// ldb-fmt writes `u8"..."` for `char8_t` strings; gdb's string printer
    /// writes `"..."`.
    CharPrefix,
    /// Not shown by gdb (optimised out, no address).
    Skipped,
    Mismatch,
}

struct Cmp {
    diffs: Vec<(Class, String, String, String)>,
    leaves: usize,
}

fn float_eq(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// The kind and numbers of a summary: `std::vector of length 3, capacity
/// 4` -> (`std::vector`, [3, 4]).
fn split_summary(s: &str) -> (String, Vec<u64>) {
    let mut name = String::new();
    let mut nums = Vec::new();
    let mut cur = String::new();
    let mut in_name = true;
    let mut depth = 0;
    for c in s.chars() {
        if c == '<' {
            depth += 1;
        } else if c == '>' {
            depth -= 1;
        }
        if in_name && c == ' ' && depth == 0 && !name.is_empty() && name != "empty" {
            in_name = false;
        }
        if in_name {
            name.push(c);
            continue;
        }
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            nums.push(cur.parse().unwrap());
            cur.clear();
        }
    }
    if !cur.is_empty() {
        nums.push(cur.parse().unwrap());
    }
    (name, nums)
}

fn children(v: &Option<Box<Val>>) -> Vec<(Option<Label>, Val)> {
    match v.as_deref() {
        Some(Val::Agg(items)) => items.clone(),
        Some(other) => vec![(None, other.clone())],
        None => Vec::new(),
    }
}

/// gdb's `[0] = a, [1] = b` without the labels, if they are exactly the
/// indices.
fn strip_index_labels(items: &[(Option<Label>, Val)]) -> Option<Vec<(Option<Label>, Val)>> {
    let mut r = Vec::new();
    for (i, (l, v)) in items.iter().enumerate() {
        match l {
            Some(Label::Key(k)) if **k == Val::Tok(i.to_string()) => r.push((None, v.clone())),
            _ => return None,
        }
    }
    Some(r)
}

/// The member `name` of an aggregate (looking through base classes).
fn member<'v>(v: &'v Val, name: &str) -> Option<&'v Val> {
    if let Val::Agg(items) = v {
        for (l, x) in items {
            match l {
                Some(Label::Name(n)) if n == name => return Some(x),
                Some(Label::Base(_)) => {
                    if let Some(r) = member(x, name) {
                        return Some(r);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

impl Cmp {
    fn diff(&mut self, c: Class, path: &str, g: &Val, o: &Val) {
        self.diffs
            .push((c, path.to_string(), format!("{g:?}"), format!("{o:?}")));
    }

    fn cmp(&mut self, path: &str, g: &Val, o: &Val) {
        match (g, o) {
            (Val::Tok(a), Val::Tok(b)) => {
                self.leaves += 1;
                if a == b || float_eq(a, b) {
                } else if a.ends_with(&format!("::{b}")) {
                    self.diff(Class::EnumQualified, path, g, o);
                } else {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Val::Str(a), Val::Str(b)) => {
                self.leaves += 1;
                if a == b {
                } else if *b == format!("u8{a}") {
                    self.diff(Class::CharPrefix, path, g, o);
                } else {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Val::Mark(a), Val::Mark(b)) if a == b => {}
            (Val::Agg(a), Val::Agg(b)) => self.items(path, a, b),
            (Val::Pretty(gs, gc, gcont), Val::Pretty(os, oc, _)) => {
                self.pretty(path, gs, gc, *gcont, os, oc)
            }
            (Val::Agg(_), Val::Pretty(os, oc, _)) if os.starts_with("std::array of length") => {
                self.array(path, g, os, oc)
            }
            (Val::Agg(_), Val::Pretty(os, oc, _)) if os.starts_with("std::function") => {
                self.function(path, g, os, oc)
            }
            _ => self.diff(Class::Mismatch, path, g, o),
        }
    }

    fn items(&mut self, path: &str, a: &[(Option<Label>, Val)], b: &[(Option<Label>, Val)]) {
        let a2;
        let a = if a.len() == b.len()
            && b.iter().all(|(l, _)| l.is_none())
            && a.iter().any(|(l, _)| l.is_some())
        {
            match strip_index_labels(a) {
                Some(x) => {
                    self.diff(
                        Class::IndexLabels,
                        path,
                        &Val::Agg(a.to_vec()),
                        &Val::Agg(b.to_vec()),
                    );
                    a2 = x;
                    &a2[..]
                }
                None => a,
            }
        } else {
            a
        };
        if a.len() != b.len() {
            self.diff(
                Class::Mismatch,
                &format!("{path} (count {} vs {})", a.len(), b.len()),
                &Val::Agg(a.to_vec()),
                &Val::Agg(b.to_vec()),
            );
            return;
        }
        for (i, ((la, va), (lb, vb))) in a.iter().zip(b.iter()).enumerate() {
            let p = match la {
                Some(Label::Name(n)) => format!("{path}.{n}"),
                Some(Label::Base(n)) => format!("{path}.<{n}>"),
                _ => format!("{path}[{i}]"),
            };
            match (la, lb) {
                (None, None) => {}
                (Some(Label::Name(x)), Some(Label::Name(y))) if x == y => {}
                (Some(Label::Base(x)), Some(Label::Base(y))) if x.ends_with(y.as_str()) => {}
                (Some(Label::Key(x)), Some(Label::Key(y))) => self.cmp(&format!("{p}.key"), x, y),
                _ => {
                    self.diff(Class::Mismatch, &format!("{p} (label)"), va, vb);
                    continue;
                }
            }
            self.cmp(&p, va, vb);
        }
    }

    fn pretty(
        &mut self,
        path: &str,
        gs: &str,
        gc: &Option<Box<Val>>,
        gcont: bool,
        os: &str,
        oc: &Option<Box<Val>>,
    ) {
        let (gn, gnums) = split_summary(gs);
        let (on, onums) = split_summary(os);
        let gkids = children(gc);
        let okids = children(oc);
        // Lists: gdb has no size; ours must match the elements.
        if gn == "std::__cxx11::list" || gs.starts_with("empty std::__cxx11::list") {
            if on != "std::list" || onums.first().copied() != Some(okids.len() as u64) {
                self.diff(Class::Mismatch, &format!("{path} (list size)"), &Val::Tok(gs.into()), &Val::Tok(os.into()));
            } else {
                self.diff(Class::ListSummary, path, &Val::Tok(gs.into()), &Val::Tok(os.into()));
            }
            self.items(path, &gkids, &okids);
            return;
        }
        if gcont {
            // `X containing Y`: Y is the contained value.
            self.diff(Class::Containing, path, &Val::Tok(gs.into()), &Val::Tok(os.into()));
            let inner = gc.as_deref().unwrap().clone();
            let label = if gs.starts_with("std::optional") {
                Some(Label::Key(Box::new(Val::Tok("contained value".into()))))
            } else {
                None
            };
            let g2 = vec![(label, inner)];
            if gs.trim() != os.trim() {
                self.diff(Class::Mismatch, &format!("{path} (summary)"), &Val::Tok(gs.into()), &Val::Tok(os.into()));
            }
            self.items(path, &g2, &okids);
            return;
        }
        if gs != os {
            if gn != on && same_type_name(&gn, &on) && gnums == onums {
                self.diff(Class::TypeName, path, &Val::Tok(gs.into()), &Val::Tok(os.into()));
            } else {
                self.diff(Class::Mismatch, &format!("{path} (summary)"), &Val::Tok(gs.into()), &Val::Tok(os.into()));
                return;
            }
        }
        self.items(path, &gkids, &okids);
    }

    fn array(&mut self, path: &str, g: &Val, os: &str, oc: &Option<Box<Val>>) {
        let (_, nums) = split_summary(os);
        let n = nums.first().copied().unwrap_or(0);
        self.diff(Class::ArrayRaw, path, g, &Val::Tok(os.into()));
        let Some(elems) = member(g, "_M_elems") else {
            self.diff(Class::Mismatch, path, g, &Val::Tok(os.into()));
            return;
        };
        if n == 0 {
            if oc.is_some() || !matches!(elems, Val::Agg(x) if x.iter().all(|(_, v)| matches!(v, Val::Mark(_)))) {
                self.diff(Class::Mismatch, path, g, &Val::Tok(os.into()));
            }
            return;
        }
        match oc.as_deref() {
            Some(o) => {
                if let (Val::Agg(x), Val::Agg(_)) = (elems, o) {
                    if x.len() as u64 != n {
                        self.diff(Class::Mismatch, &format!("{path} (length)"), elems, o);
                    }
                }
                self.cmp(path, elems, o)
            }
            None => self.diff(Class::Mismatch, path, g, &Val::Tok(os.into())),
        }
    }

    fn function(&mut self, path: &str, g: &Val, os: &str, oc: &Option<Box<Val>>) {
        self.diff(Class::FunctionRaw, path, g, &Val::Tok(os.into()));
        let manager = member(g, "_M_manager");
        let object = member(g, "_M_functor")
            .and_then(|f| member(f, "_M_unused"))
            .and_then(|u| member(u, "_M_object"));
        match (manager, object) {
            (Some(Val::Tok(m)), Some(Val::Tok(obj))) => {
                if m == "0x0" {
                    if os != "std::function [empty]" {
                        self.diff(Class::Mismatch, path, g, &Val::Tok(os.into()));
                    }
                    return;
                }
                let want = Val::Agg(vec![(Some(Label::Name("target".into())), Val::Tok(obj.clone()))]);
                match oc.as_deref() {
                    Some(o) => self.cmp(path, &want, o),
                    None => self.diff(Class::Mismatch, path, g, &Val::Tok(os.into())),
                }
            }
            _ => self.diff(Class::Mismatch, path, g, &Val::Tok(os.into())),
        }
    }
}

/// True if two summaries differ only in the spelling of a template
/// argument: namespaces, and gdb's C names of the base types.
fn same_type_name(a: &str, b: &str) -> bool {
    norm_type(a) == norm_type(b)
}

fn norm_type(s: &str) -> String {
    let mut t = s.replace("std::__cxx11::", "").replace("std::", "").replace("__cxx11::", "");
    for (from, to) in [
        ("long long unsigned int", "unsigned long long"),
        ("long unsigned int", "unsigned long"),
        ("short unsigned int", "unsigned short"),
        ("long long int", "long long"),
        ("long int", "long"),
        ("short int", "short"),
    ] {
        t = t.replace(from, to);
    }
    t.replace(' ', "")
}

// ---------------------------------------------------------------------------
// Elision handles

/// The leaves of a value in order (elision placeholders left out).
fn leaves(v: &Val, out: &mut Vec<String>) {
    match v {
        Val::Tok(t) => {
            if !t.starts_with("...") {
                out.push(t.clone())
            }
        }
        Val::Str(t) => out.push(t.clone()),
        Val::Agg(items) => {
            for (l, x) in items {
                if let Some(Label::Key(k)) = l {
                    leaves(k, out);
                }
                leaves(x, out);
            }
        }
        Val::Pretty(_, Some(c), _) => leaves(c, out),
        _ => {}
    }
}

fn leaves_of(text: &str) -> Vec<String> {
    let mut l = Vec::new();
    leaves(&parse(text), &mut l);
    l
}

/// Renders `v` with small element limits; the first element-limit handle
/// must resume where the cut was: its leaves, after at most a few shown
/// again for context (a map key), are the full rendering's from the cut on.
/// Returns the number of handles checked.
fn check_resume<'a>(
    dw: &Dw<'a>,
    units: &[Unit<'a>],
    v: &Var,
    addr: u64,
    regions: &[(u64, Vec<u8>)],
    full: &str,
) -> Result<usize, String> {
    let f = leaves_of(full);
    let mut n = 0;
    for lim in [1u32, 2, 5] {
        let mut c = oracle_config();
        c.max_elements = lim;
        let cut = ours(dw, units, v, addr, regions, c);
        let m = match (cut.find("...+"), cut.find("...#")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => continue,
        };
        let hash = m + cut[m..].find('#').unwrap();
        let h: String = cut[hash + 1..]
            .chars()
            .take_while(|ch| !matches!(ch, '}' | ',' | ' '))
            .collect();
        let before = leaves_of(&cut[..m]);
        if f[..before.len().min(f.len())] != before[..] {
            return Err(format!("leaves before the cut ({lim}) are not the full ones: {cut}"));
        }
        let root = ldb_fmt::handle::parse(h.as_bytes()).map_err(|e| format!("handle {h}: {e:?}"))?;
        let resumed = ours_root(dw, units, v, root, regions, oracle_config());
        let r = leaves_of(&resumed);
        let rest = &f[before.len()..];
        let ok = (0..=r.len().min(8)).any(|j| {
            !r[j..].is_empty() && rest.len() >= r.len() - j && rest[..r.len() - j] == r[j..] && r[..j].iter().all(|x| before.contains(x))
        });
        if !ok {
            return Err(format!("handle {h} (limit {lim}) resumes elsewhere:\n    cut:     {cut}\n    resumed: {resumed}\n    full:    {full}"));
        }
        n += 1;
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// The test

#[test]
fn against_gdb() {
    if Command::new("gdb").arg("--version").output().is_err() {
        eprintln!("skipping: gdb not found");
        return;
    }
    let show = std::env::var("LDB_CXX_ORACLE_SHOW").is_ok();
    let mut totals: BTreeMap<Class, usize> = BTreeMap::new();
    let mut leaves = 0;
    let mut vars = 0;
    let mut programs = 0;
    let mut handles = 0;
    let mut unexplained = Vec::new();
    // The 8 builds are independent (each its own executable and gdb): all at once, the
    // results merged in the order of the loops.
    enum Outcome {
        NoCompiler,
        /// gdb cannot run the program, or its printers do not load: the test is skipped.
        Skip(&'static str),
        Done {
            totals: BTreeMap<Class, usize>,
            leaves: usize,
            vars: usize,
            handles: usize,
            unexplained: Vec<String>,
        },
    }
    let mut jobs = Vec::new();
    for cc in ["g++", "clang++"] {
        for opt in ["-O0", "-O2"] {
            for dwarf in [4, 5] {
                jobs.push((cc, opt, dwarf));
            }
        }
    }
    let one = |&(cc, opt, dwarf): &(&str, &str, u32)| -> Outcome {
        let exe = tmp().join(format!("containers-{cc}{opt}-dwarf{dwarf}"));
        if !compile(cc, &data("containers.cc"), opt, dwarf, &exe) {
            return Outcome::NoCompiler;
        }
        let prog = Prog::load(&exe);
        let dw = Dw::new(&prog);
        let units: Vec<Unit<'_>> = (0..dw.units.len()).map(|u| dw.unit(u)).collect();
        let (globals, locals) = dw.variables("locals");
        let mut all: Vec<Var> = globals
            .into_iter()
            .filter(|v| v.name.starts_with("g_"))
            .collect();
        all.extend(locals.into_iter().filter(|v| v.name.starts_with("l_")));
        let names: Vec<String> = all.iter().map(|v| v.name.clone()).collect();
        let Some(dump) = run_gdb(&exe, &names) else {
            return Outcome::Skip("skipping: gdb cannot run a process here");
        };
        if !dump.printers {
            return Outcome::Skip("skipping: gdb's libstdc++ pretty printers do not load");
        }
        let (mut totals, mut leaves, mut vars, mut handles, mut unexplained) = (BTreeMap::new(), 0, 0, 0, Vec::new());
        let tag = format!("{cc} {opt} dwarf{dwarf}");
        for v in &all {
            let Some(g) = dump.vars.iter().find(|g| g.name == v.name) else {
                continue;
            };
            let (Some(addr), Some(text)) = (g.addr, &g.text) else {
                *totals.entry(Class::Skipped).or_default() += 1;
                continue;
            };
            vars += 1;
            let o = ours(&dw, &units, v, addr, &dump.regions, oracle_config());
            if show {
                eprintln!("{tag} {}\n    gdb:  {text}\n    ours: {o}", v.name);
            }
            let mut c = Cmp {
                diffs: Vec::new(),
                leaves: 0,
            };
            c.cmp(&v.name, &parse(text), &parse(&o));
            leaves += c.leaves;
            for (class, path, gv, ov) in &c.diffs {
                *totals.entry(*class).or_default() += 1;
                if *class == Class::Mismatch {
                    unexplained.push(format!(
                        "{tag} {path}\n    gdb:  {text}\n    ours: {o}\n    ({gv} vs {ov})"
                    ));
                }
            }
            match check_resume(&dw, &units, v, addr, &dump.regions, &o) {
                Ok(n) => handles += n,
                Err(e) => unexplained.push(format!("{tag} {}: {e}", v.name)),
            }
        }
        Outcome::Done { totals, leaves, vars, handles, unexplained }
    };
    let outcomes: Vec<((&str, &str, u32), Outcome)> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs.iter().map(|j| (*j, sc.spawn(move || one(j)))).collect();
        hs.into_iter().map(|(j, h)| (j, h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))).collect()
    });
    for ((cc, _, _), o) in outcomes {
        match o {
            Outcome::NoCompiler => eprintln!("skipping {cc}: no compiler"),
            Outcome::Skip(why) => {
                eprintln!("{why}");
                return;
            }
            Outcome::Done { totals: t, leaves: l, vars: v, handles: h, unexplained: u } => {
                programs += 1;
                for (c, n) in t {
                    *totals.entry(c).or_default() += n;
                }
                leaves += l;
                vars += v;
                handles += h;
                unexplained.extend(u);
            }
        }
    }
    eprintln!("oracle: {programs} programs, {vars} variables, {leaves} leaves compared; normalised differences by class: {totals:?}; {handles} elision handles resumed");
    for u in unexplained.iter().take(40) {
        eprintln!("MISMATCH {u}");
    }
    assert!(
        unexplained.is_empty(),
        "{} unexplained differences",
        unexplained.len()
    );
}

// ---------------------------------------------------------------------------
// Recognition over the compiled programs

/// The section offsets of every structure and class entry of unit `u`.
fn records(unit: Unit<'_>) -> Vec<usize> {
    let mut r = Vec::new();
    let mut p = unit.header.entries_off;
    while p < unit.header.end {
        let Ok(die) = unit.die_at(p) else { break };
        if die.tag == DW_TAG_structure_type || die.tag == DW_TAG_class_type {
            r.push(p);
        }
        match unit.attrs_end(die) {
            Ok(next) if next > p => p = next,
            _ => break,
        }
    }
    r
}

fn dies_for<'a: 'b, 'b>(dw: &Dw<'a>, unit: Unit<'b>, u: usize) -> Dies<'b> {
    Dies {
        unit,
        str: dw.secs.str,
        line_str: dw.secs.line_str,
        str_offsets: dw.secs.str_offsets,
        sup_str: &[],
        str_offsets_base: dw.units[u].bases.str_offsets_base,
        addr_refs_local: true,
    }
}

/// Every kind is recognised in every build of the test program (and
/// nothing fails on any structure entry), and recognition survives
/// corrupted `.debug_info`.
#[test]
fn recognise_compiled() {
    let mut builds = 0;
    for cc in ["g++", "clang++"] {
        for opt in ["-O0", "-O2"] {
            for dwarf in [4, 5] {
                let exe = tmp().join(format!("containers-{cc}{opt}-dwarf{dwarf}"));
                if !compile(cc, &data("containers.cc"), opt, dwarf, &exe) {
                    continue;
                }
                builds += 1;
                let prog = Prog::load(&exe);
                let dw = Dw::new(&prog);
                let mut kinds = std::collections::BTreeSet::new();
                let mut all = Vec::new();
                for u in 0..dw.units.len() {
                    let unit = dw.unit(u);
                    for off in records(unit) {
                        let s = recognize(dies_for(&dw, unit, u), off).expect("recognition reads valid DWARF");
                        kinds.insert(s.kind);
                        all.push((u, off));
                    }
                }
                let missing: Vec<u8> = (KIND_VECTOR..=KIND_PAIR).filter(|k| !kinds.contains(k)).collect();
                assert!(missing.is_empty(), "{cc} {opt} dwarf{dwarf}: kinds not recognised: {missing:?}");
                // Corrupted copies of the unit's entries.
                let mut seed = 0x5151_u64 + builds;
                let mut rnd = || {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed
                };
                for _ in 0..20 {
                    let mut info = dw.secs.info.to_vec();
                    for _ in 0..50 {
                        let i = (rnd() % info.len() as u64) as usize;
                        info[i] = rnd() as u8;
                    }
                    let info: &[u8] = &info;
                    for (k, (u, off)) in all.iter().enumerate() {
                        if k % 7 != 0 {
                            continue;
                        }
                        let ud = &dw.units[*u];
                        let abbrevs = Abbrevs::indexed(
                            dw.secs.abbrev,
                            ud.header.abbrev_offset as usize,
                            &ud.slots,
                            ud.complete,
                        );
                        if let Ok(unit) = Unit::new(info, ud.header, abbrevs) {
                            let _ = recognize(dies_for(&dw, unit, *u), *off);
                        }
                    }
                }
            }
        }
    }
    eprintln!("recognition: {builds} builds, every kind found in each");
}
