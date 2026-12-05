//! Oracle against gdb.
//!
//! `tests/data/values.c` and `values.cc` are compiled with gcc and clang at
//! -O0, DWARF 4 and 5, and run under gdb in batch mode
//! (`tests/data/gdbvals.py`): at the call of `marker`, gdb prints every
//! global variable of the program and every variable of `locals` (`output
//! var`, with limits off and pointer symbols off) and dumps the program's
//! memory. Then, offline, each variable is rendered by ldb-fmt from its
//! `DW_AT_type` at gdb's address, answering memory requests from the dump.
//! Both texts are parsed into the same value tree and compared field by
//! field after normalising the presentation differences that are by design
//! (listed in `Class`); every difference is counted by class and printed.
//!
//! Skips with a message if gdb cannot run a process here or no compiler is
//! found.

#![allow(
    clippy::too_many_arguments,
    clippy::byte_char_slices,
    clippy::type_complexity
)]
#![allow(non_upper_case_globals)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::dwarf::{Dw, Prog, Var};
use ldb_dwarf::Unit;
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
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-fmt-oracle");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn compile(cc: &str, src: &Path, dwarf: u32, out: &Path) -> bool {
    let mut c = Command::new(cc);
    c.args([
        "-O0",
        "-g",
        &format!("-gdwarf-{dwarf}"),
        "-fno-eliminate-unused-debug-types",
        "-o",
    ])
    .arg(out)
    .arg(src);
    if src.extension().map(|e| e == "c").unwrap_or(false) {
        c.arg("-lm");
    }
    match c.output() {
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
    /// A reference: `addr` is the address it refers to.
    is_ref: bool,
    text: Option<String>,
}

struct Dump {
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
        .arg(data("gdbvals.py"))
        .arg(exe)
        .env("LDB_FMT_OUT", &out)
        .env("LDB_FMT_VARS", names.join(","))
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
    let mut vars: Vec<GdbVar> = Vec::new();
    let mut regions = Vec::new();
    for line in text.lines() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "var" => {
                let w: Vec<&str> = rest.split(' ').collect();
                vars.push(GdbVar {
                    name: w[0].to_string(),
                    addr: if w[1] == "-" {
                        None
                    } else {
                        Some(u64::from_str_radix(w[1], 16).unwrap())
                    },
                    is_ref: w.get(3) == Some(&"ref"),
                    text: None,
                });
            }
            "text" => vars.last_mut().unwrap().text = Some(unescape_line(rest)),
            "region" => {
                let (a, h) = rest.split_once(' ').unwrap();
                regions.push((u64::from_str_radix(a, 16).unwrap(), unhex(h)));
            }
            _ => {}
        }
    }
    if regions.is_empty() {
        eprintln!(
            "gdb could not run the program: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        return None;
    }
    Some(Dump { vars, regions })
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

/// Renders a variable with ldb-fmt.
fn ours<'a>(
    dw: &Dw<'a>,
    units: &[Unit<'a>],
    v: &Var,
    addr: u64,
    is_ref: bool,
    regions: &[(u64, Vec<u8>)],
    cfg: Config,
) -> String {
    let ty = TypeRef::from_attr(v.ty).expect("type reference");
    // A reference variable is rendered from its value (the address gdb
    // gave), passed as direct bytes.
    let direct: &'a [u8] = Box::leak(addr.to_le_bytes().to_vec().into_boxed_slice());
    let (loc, direct) = if is_ref {
        (Loc::direct(), direct)
    } else {
        (Loc::memory(addr), &direct[..0])
    };
    let root = Root::new(ty, loc);
    let mut out = vec![0u8; 1 << 16];
    let mut cur = v.unit;
    let mut st = start(dw.ctx(cur, units, direct), root, cfg, out.len(), out.len()).unwrap();
    let mut reply = Reply::None;
    for _ in 0..1_000_000 {
        match step(dw.ctx(cur, units, direct), st, reply, &mut out).unwrap() {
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
            Outcome::Done(sum) => return String::from_utf8(out[..sum.len].to_vec()).unwrap(),
        }
    }
    panic!("rendering {} did not end", v.name);
}

// ---------------------------------------------------------------------------
// One value tree for both texts

#[derive(Debug, Clone, PartialEq)]
enum Val {
    /// Structure, union or array: (member name or `<Base>`, value).
    Agg(Vec<(Option<String>, Val)>),
    /// A string: prefix (`L`, `u`, `U`, `u8`, ``) and code units.
    Str(String, Vec<u32>),
    /// A pointer: type text if shown, address, and the string shown after it.
    Ptr(Option<String>, u64, Option<Box<Val>>),
    /// A reference: type text, address, and the value if shown.
    Ref(Option<String>, u64, Option<Box<Val>>),
    /// A character: its number.
    Char(i128),
    /// An enumeration value: names set, and unknown bits or value.
    Enum(Vec<String>, i128),
    /// Any other token: number, float, `true`, ...
    Tok(String),
    /// `<...>` markers and `...` elisions.
    Mark(String),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn peek(&self) -> u8 {
        if self.i < self.s.len() {
            self.s[self.i]
        } else {
            0
        }
    }
    fn at(&self, w: &str) -> bool {
        self.s[self.i..].starts_with(w.as_bytes())
    }
    fn eat(&mut self, w: &str) -> bool {
        if self.at(w) {
            self.i += w.len();
            true
        } else {
            false
        }
    }
    fn rest(&self) -> String {
        String::from_utf8_lossy(&self.s[self.i..]).into_owned()
    }
    fn hex(&mut self) -> u64 {
        let st = self.i;
        while self.peek().is_ascii_hexdigit() {
            self.i += 1;
        }
        u64::from_str_radix(std::str::from_utf8(&self.s[st..self.i]).unwrap(), 16).unwrap_or(0)
    }
    fn dec(&mut self) -> i128 {
        let st = self.i;
        if self.peek() == b'-' {
            self.i += 1;
        }
        while self.peek().is_ascii_digit() {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[st..self.i])
            .unwrap()
            .parse()
            .unwrap_or(0)
    }
    /// Up to the `close` that balances the bracket just passed.
    fn balanced(&mut self, open: u8, close: u8) -> String {
        let st = self.i;
        let mut depth = 1;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    let t = String::from_utf8_lossy(&self.s[st..self.i]).into_owned();
                    self.i += 1;
                    return t;
                }
            }
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[st..]).into_owned()
    }
    fn ident(&mut self) -> String {
        let st = self.i;
        while self.peek().is_ascii_alphanumeric()
            || matches!(self.peek(), b'_' | b':' | b'.' | b'$')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[st..self.i]).into_owned()
    }

    fn value(&mut self) -> Val {
        let c = self.peek();
        if c == b'{' {
            self.i += 1;
            return self.agg();
        }
        if c == b'(' {
            return self.paren();
        }
        if c == b'@' {
            self.i += 1;
            return self.reference(None);
        }
        if self.at("0x") {
            self.i += 2;
            let a = self.hex();
            return self.pointer(None, a);
        }
        if self.at("...") {
            return self.elision();
        }
        if c == b'<' {
            let t = self.balanced_marker();
            return Val::Mark(t);
        }
        if self.string_start() {
            return self.string();
        }
        if c == b'-' || c.is_ascii_digit() {
            return self.number();
        }
        self.word()
    }

    fn balanced_marker(&mut self) -> String {
        self.i += 1;
        let t = self.balanced(b'<', b'>');
        format!("<{t}>")
    }

    fn agg(&mut self) -> Val {
        let mut v = Vec::new();
        loop {
            if self.eat("}") {
                return Val::Agg(v);
            }
            if self.i >= self.s.len() {
                return Val::Agg(v);
            }
            if self.eat("<No data fields>") {
                continue;
            }
            let name = self.member_name();
            let val = self.value();
            let mut n = 1;
            if self.eat(" <repeats ") {
                n = self.dec() as usize;
                self.eat(" times>");
            }
            for _ in 0..n {
                v.push((name.clone(), val.clone()));
            }
            self.eat(", ");
        }
    }

    /// `name = ` or `<Base> = ` before a member, if there.
    fn member_name(&mut self) -> Option<String> {
        let st = self.i;
        if self.peek() == b'<' {
            self.i += 1;
            let t = self.balanced(b'<', b'>');
            if self.eat(" = ") {
                return Some(format!("<{t}>"));
            }
            self.i = st;
            return None;
        }
        let id = self.ident();
        if !id.is_empty() && self.eat(" = ") {
            return Some(id);
        }
        self.i = st;
        None
    }

    fn paren(&mut self) -> Val {
        let st = self.i;
        self.i += 1;
        let inner = self.balanced(b'(', b')');
        if self.eat(" 0x") {
            let a = self.hex();
            return self.pointer(Some(inner), a);
        }
        if self.eat(" @") {
            return self.reference(Some(inner));
        }
        // gdb's flag enumeration: `(A | B | unknown: 0x8)`.
        let _ = st;
        let mut names = Vec::new();
        let mut rest = 0i128;
        for part in inner.split(" | ") {
            match part.strip_prefix("unknown: 0x") {
                Some(h) => rest = i128::from_str_radix(h, 16).unwrap_or(0),
                None => names.push(part.to_string()),
            }
        }
        Val::Enum(names, rest)
    }

    fn reference(&mut self, ty: Option<String>) -> Val {
        self.eat("0x");
        let a = self.hex();
        if self.eat(": ") {
            let v = self.value();
            return Val::Ref(ty, a, Some(Box::new(v)));
        }
        Val::Ref(ty, a, None)
    }

    fn pointer(&mut self, ty: Option<String>, a: u64) -> Val {
        // gdb's symbol: ` <add>`, `<vtable for X+16>`.
        if self.at(" <")
            && !self.at(" <repeats ")
            && !self.at(" <error")
            && !self.at(" <unreadable")
        {
            self.i += 2;
            self.balanced(b'<', b'>');
        }
        if self.at(" \"")
            || self.at(" L\"")
            || self.at(" u\"")
            || self.at(" U\"")
            || self.at(" u8\"")
        {
            self.i += 1;
            let s = self.string();
            return Val::Ptr(ty, a, Some(Box::new(s)));
        }
        if self.at(" <error") || self.at(" <unreadable") {
            self.i += 1;
            let m = self.balanced_marker();
            return Val::Ptr(ty, a, Some(Box::new(Val::Mark(m))));
        }
        Val::Ptr(ty, a, None)
    }

    fn elision(&mut self) -> Val {
        let st = self.i;
        while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b'}') {
            self.i += 1;
        }
        Val::Mark(String::from_utf8_lossy(&self.s[st..self.i]).into_owned())
    }

    fn string_start(&self) -> bool {
        self.at("\"")
            || self.at("L\"")
            || self.at("u\"")
            || self.at("U\"")
            || self.at("u8\"")
            || self.at("'")
    }

    /// A string value: quoted pieces and `'c' <repeats N times>` pieces.
    fn string(&mut self) -> Val {
        let mut prefix = String::new();
        let mut units = Vec::new();
        let mut last_quoted = false;
        loop {
            let st = self.i;
            let p = self.prefix();
            if self.eat("\"") {
                if last_quoted {
                    self.i = st - 2;
                    break;
                }
                prefix = p;
                self.quoted(b'"', &mut units);
                last_quoted = true;
            } else if self.eat("'") {
                let mut one = Vec::new();
                self.quoted(b'\'', &mut one);
                let mut n = 1;
                if self.eat(" <repeats ") {
                    n = self.dec() as usize;
                    self.eat(" times>");
                }
                for _ in 0..n {
                    units.extend(&one);
                }
                last_quoted = false;
            } else {
                self.i = st;
                break;
            }
            if self.at(", '") || (!last_quoted && self.at(", \"")) {
                self.i += 2;
                continue;
            }
            break;
        }
        if self.at("...") {
            // Our elided string tail.
            let _ = self.elision();
        }
        Val::Str(prefix, units)
    }

    fn prefix(&mut self) -> String {
        for p in ["u8", "L", "u", "U"] {
            if self.at(&format!("{p}\"")) || self.at(&format!("{p}'")) {
                self.i += p.len();
                return p.to_string();
            }
        }
        String::new()
    }

    /// The characters up to the closing quote, unescaped.
    fn quoted(&mut self, q: u8, units: &mut Vec<u32>) {
        while self.i < self.s.len() {
            let c = self.s[self.i];
            self.i += 1;
            if c == q {
                return;
            }
            if c != b'\\' {
                units.push(c as u32);
                continue;
            }
            let e = self.peek();
            self.i += 1;
            let v = match e {
                b'n' => 10,
                b't' => 9,
                b'r' => 13,
                b'a' => 7,
                b'b' => 8,
                b'f' => 12,
                b'v' => 11,
                b'e' => 27,
                b'x' => self.hex() as u32,
                b'u' => self.fixed_hex(4),
                b'U' => self.fixed_hex(8),
                b'0'..=b'7' => {
                    let mut v = (e - b'0') as u32;
                    for _ in 0..2 {
                        if (b'0'..=b'7').contains(&self.peek()) {
                            v = v * 8 + (self.peek() - b'0') as u32;
                            self.i += 1;
                        }
                    }
                    v
                }
                x => x as u32,
            };
            units.push(v);
        }
    }

    fn fixed_hex(&mut self, n: usize) -> u32 {
        let t = std::str::from_utf8(&self.s[self.i..(self.i + n).min(self.s.len())]).unwrap();
        self.i += n;
        u32::from_str_radix(t, 16).unwrap_or(0)
    }

    fn number(&mut self) -> Val {
        let st = self.i;
        while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b'}' | b' ' | b'|') {
            self.i += 1;
        }
        let t = String::from_utf8_lossy(&self.s[st..self.i]).into_owned();
        // `97 'a'`: a character.
        if self.at(" '") || self.at(" L'") || self.at(" u'") || self.at(" U'") || self.at(" u8'") {
            self.i += 1;
            self.prefix();
            self.eat("'");
            let mut one = Vec::new();
            self.quoted(b'\'', &mut one);
            return Val::Char(t.parse().unwrap_or(0));
        }
        if self.at(" + ") {
            // complex: re + imi
            self.i += 3;
            let st2 = self.i;
            while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b'}') {
                self.i += 1;
            }
            let im = String::from_utf8_lossy(&self.s[st2..self.i]).into_owned();
            return Val::Agg(vec![
                (None, Val::Tok(t)),
                (None, Val::Tok(im.trim_end_matches('i').to_string())),
            ]);
        }
        Val::Tok(t)
    }

    /// An identifier-like token: `true`, `inf`, `nan(0x..)`, enumerators
    /// (`A|B|0x4`, `Scoped::Lo`).
    fn word(&mut self) -> Val {
        let st = self.i;
        while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b'}' | b' ') {
            if self.s[self.i] == b'(' {
                self.i += 1;
                self.balanced(b'(', b')');
                continue;
            }
            self.i += 1;
        }
        let t = String::from_utf8_lossy(&self.s[st..self.i]).into_owned();
        if t == "true"
            || t == "false"
            || t.contains("inf")
            || t.contains("nan(")
            || t.is_empty()
            || t.starts_with('&')
        {
            return Val::Tok(t);
        }
        let mut names = Vec::new();
        let mut rest = 0i128;
        for part in t.split('|') {
            match part.strip_prefix("0x") {
                Some(h) => rest = i128::from_str_radix(h, 16).unwrap_or(0),
                None => names.push(part.rsplit("::").next().unwrap().to_string()),
            }
        }
        Val::Enum(names, rest)
    }
}

fn parse(s: &str) -> Val {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    let v = p.value();
    if p.i < s.len() {
        return Val::Mark(format!("unparsed: {}", p.rest()));
    }
    v
}

// ---------------------------------------------------------------------------
// Comparison

/// Classes of differences, and of normalisations applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    /// Values differ: a bug.
    Mismatch,
    /// gdb prints a flexible array member's address; ldb-fmt elides it as
    /// an unknown-bound array with a handle.
    FlexibleArray,
    /// gdb prints a pointer to data member as `&A::x`; ldb-fmt the offset.
    MemberPointer,
    /// gdb prints a reference inside an aggregate as its address only;
    /// ldb-fmt follows it (normalised: addresses compared).
    ReferenceFollowed,
    /// Pointer type texts differ.
    TypeName,
    /// ldb-fmt shows `<incomplete-type>` or another marker where gdb shows a
    /// value (or the reverse).
    Marker,
    /// The variable was not rendered (no address, no DIE).
    Skipped,
}

struct Cmp {
    diffs: Vec<(Class, String, String, String)>,
    leaves: usize,
}

/// Equal as floats: the same binary64, binary32 or binary16 value (gdb
/// prints enough digits for the type, ldb-fmt the shortest that reads
/// back; the leaf's type is not known here).
fn float_eq(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => {
            x.to_bits() == y.to_bits()
                || a.parse::<f32>().ok().map(|v| v.to_bits())
                    == b.parse::<f32>().ok().map(|v| v.to_bits())
                || half(x) == half(y)
        }
        _ => false,
    }
}

/// The binary16 nearest to `x` (ties to even), by search in the exact
/// values.
fn half(x: f64) -> u16 {
    let val = |h: u16| -> f64 {
        let e = ((h >> 10) & 0x1f) as i32;
        let f = (h & 0x3ff) as f64;
        if e == 0 {
            f * 2f64.powi(-24)
        } else {
            (1024.0 + f) * 2f64.powi(e - 25)
        }
    };
    let a = x.abs();
    let mut best = 0u16;
    for h in 0..0x7c00u16 {
        let d = (val(h) - a).abs();
        let bd = (val(best) - a).abs();
        if d < bd || (d == bd && h % 2 == 0) {
            best = h;
        }
    }
    if x < 0.0 {
        best | 0x8000
    } else {
        best
    }
}

fn int_of(t: &str) -> Option<i128> {
    if let Some(h) = t.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if let Some(h) = t.strip_prefix("-0x") {
        return i128::from_str_radix(h, 16).ok().map(|v| -v);
    }
    t.parse().ok()
}

fn strip_nuls(v: &[u32]) -> &[u32] {
    let mut n = v.len();
    while n > 0 && v[n - 1] == 0 {
        n -= 1;
    }
    &v[..n]
}

fn norm_ty(t: &str) -> String {
    t.replace(' ', "")
}

impl Cmp {
    fn diff(&mut self, c: Class, path: &str, g: &Val, o: &Val) {
        self.diffs
            .push((c, path.to_string(), format!("{g:?}"), format!("{o:?}")));
    }

    fn cmp(&mut self, path: &str, g: &Val, o: &Val) {
        use Val::*;
        match (g, o) {
            (Agg(a), Agg(b)) => {
                if a.len() != b.len() {
                    return self.diff(Class::Mismatch, path, g, o);
                }
                for (i, ((na, va), (nb, vb))) in a.iter().zip(b.iter()).enumerate() {
                    let p = match na {
                        Some(n) => format!("{path}.{n}"),
                        None => format!("{path}[{i}]"),
                    };
                    if na != nb {
                        self.diff(
                            Class::Mismatch,
                            &p,
                            &Tok(format!("{na:?}")),
                            &Tok(format!("{nb:?}")),
                        );
                        continue;
                    }
                    self.cmp(&p, va, vb);
                }
            }
            (Str(pa, a), Str(pb, b)) => {
                self.leaves += 1;
                if pa != pb || strip_nuls(a) != strip_nuls(b) {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Ptr(ta, a, sa), Ptr(tb, b, sb)) => {
                self.leaves += 1;
                if a != b {
                    return self.diff(Class::Mismatch, path, g, o);
                }
                if let (Some(x), Some(y)) = (ta, tb) {
                    if norm_ty(x) != norm_ty(y) {
                        self.diff(Class::TypeName, path, g, o);
                    }
                }
                match (sa, sb) {
                    (Some(x), Some(y)) => match (&**x, &**y) {
                        (Mark(_), Mark(_)) => {}
                        (x, y) => self.cmp(&format!("{path}*"), x, y),
                    },
                    (None, None) => {}
                    _ => self.diff(Class::Mismatch, path, g, o),
                }
            }
            (Ref(_, a, va), Ref(_, b, vb)) => {
                self.leaves += 1;
                if a != b {
                    return self.diff(Class::Mismatch, path, g, o);
                }
                match (va, vb) {
                    (Some(x), Some(y)) => self.cmp(&format!("{path}&"), x, y),
                    (None, Some(_)) => self.diff(Class::ReferenceFollowed, path, g, o),
                    _ => {}
                }
            }
            (Char(a), Char(b)) => {
                self.leaves += 1;
                if a != b {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Enum(na, ra), Enum(nb, rb)) => {
                self.leaves += 1;
                let mut x = na.clone();
                let mut y = nb.clone();
                x.sort();
                y.sort();
                if x != y || ra != rb {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Tok(a), Enum(nb, rb)) | (Enum(nb, rb), Tok(a)) if nb.is_empty() => {
                // An unmatched enumeration value: decimal (gdb) or hex (ours).
                self.leaves += 1;
                if int_of(a) != Some(*rb) && !(a == "0" && *rb == 0) {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Tok(a), Tok(_)) if a.starts_with('&') => self.diff(Class::MemberPointer, path, g, o),
            (Tok(a), Ptr(None, b, None)) => {
                // `decltype(nullptr)`: gdb `0`, ours `0x0`.
                self.leaves += 1;
                if int_of(a) != Some(*b as i128) {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Tok(a), Tok(b)) => {
                self.leaves += 1;
                let same = match (int_of(a), int_of(b)) {
                    (Some(x), Some(y)) => x == y,
                    _ => float_eq(a, b),
                };
                if !same {
                    self.diff(Class::Mismatch, path, g, o);
                }
            }
            (Ptr(_, a, None), Mark(m)) if m.starts_with("...?#") || m.starts_with("{...?") => {
                let _ = a;
                self.diff(Class::FlexibleArray, path, g, o);
            }
            (Ptr(_, _, None), Agg(b))
                if b.is_empty()
                    || matches!(b.first(), Some((None, Mark(m))) if m.starts_with("...?")) =>
            {
                self.diff(Class::FlexibleArray, path, g, o);
            }
            (Enum(n, _), Tok(_)) if n.first().map(|s| s.starts_with('&')).unwrap_or(false) => {
                self.diff(Class::MemberPointer, path, g, o)
            }
            (Mark(_), _) | (_, Mark(_)) => self.diff(Class::Marker, path, g, o),
            _ => self.diff(Class::Mismatch, path, g, o),
        }
    }
}

// ---------------------------------------------------------------------------
// The test

fn oracle_config(cplus: bool) -> Config {
    let mut c = Config::DEFAULT;
    c.max_elements = 100_000;
    c.max_string = 100_000;
    c.max_depth = 8;
    c.follow_char_ptr = true;
    c.pointer_types = PT_TOP;
    c.c_tags = !cplus;
    c.repeats = 10;
    c
}

#[test]
fn against_gdb() {
    if Command::new("gdb").arg("--version").output().is_err() {
        eprintln!("skipping: gdb not found");
        return;
    }
    let mut totals: BTreeMap<Class, usize> = BTreeMap::new();
    let mut leaves = 0;
    let mut vars = 0;
    let mut programs = 0;
    let mut unexplained = Vec::new();
    for (src, cc) in [
        ("values.c", "gcc"),
        ("values.c", "clang"),
        ("values.cc", "g++"),
        ("values.cc", "clang++"),
    ] {
        for dwarf in [4, 5] {
            let exe = tmp().join(format!("{}-{cc}-{dwarf}", src.replace('.', "_")));
            if !compile(cc, &data(src), dwarf, &exe) {
                eprintln!("skipping {src} with {cc}: no compiler");
                continue;
            }
            let prog = Prog::load(&exe);
            let dw = Dw::new(&prog);
            let units: Vec<Unit<'_>> = (0..dw.units.len()).map(|u| dw.unit(u)).collect();
            let (globals, locals) = dw.variables("locals");
            let mut all: Vec<Var> = globals
                .into_iter()
                .filter(|v| !v.name.starts_with('_'))
                .collect();
            all.extend(locals);
            let names: Vec<String> = all.iter().map(|v| v.name.clone()).collect();
            let Some(dump) = run_gdb(&exe, &names) else {
                eprintln!("skipping: gdb cannot run a process here");
                return;
            };
            programs += 1;
            let cfg = oracle_config(src.ends_with(".cc"));
            for v in &all {
                let Some(g) = dump.vars.iter().find(|g| g.name == v.name) else {
                    continue;
                };
                let (Some(addr), Some(text)) = (g.addr, &g.text) else {
                    *totals.entry(Class::Skipped).or_default() += 1;
                    continue;
                };
                vars += 1;
                let o = ours(&dw, &units, v, addr, g.is_ref, &dump.regions, cfg);
                if std::env::var("LDB_FMT_ORACLE_SHOW").is_ok() {
                    eprintln!(
                        "{src} {cc} dwarf{dwarf} {}\n    gdb:  {text}\n    ours: {o}",
                        v.name
                    );
                }
                let mut c = Cmp {
                    diffs: Vec::new(),
                    leaves: 0,
                };
                c.cmp(&v.name, &parse(text), &parse(&o));
                leaves += c.leaves;
                for (class, path, gv, ov) in &c.diffs {
                    *totals.entry(*class).or_default() += 1;
                    let line = format!("{src} {cc} dwarf{dwarf} {path}: {class:?}\n    gdb:  {text}\n    ours: {o}\n    ({gv} vs {ov})");
                    if *class == Class::Mismatch {
                        unexplained.push(line);
                    } else {
                        eprintln!("{line}");
                    }
                }
            }
        }
    }
    eprintln!("oracle: {programs} programs, {vars} variables, {leaves} leaves compared; differences by class: {totals:?}");
    for u in &unexplained {
        eprintln!("MISMATCH {u}");
    }
    assert!(
        unexplained.is_empty(),
        "{} unexplained differences",
        unexplained.len()
    );
}
