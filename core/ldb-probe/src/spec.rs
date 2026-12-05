//! The text form of an experiment.
//!
//! Statements are separated by newlines or `;`. A statement that starts with
//! `#`, and the rest of a line after ` #`, are comments. Indentation does not
//! matter: `if`, `where`, `capture`, `backtrace` and `limit` belong to the
//! last `probe`; `stop` is global.
//!
//! ```text
//! probe [at] LOCATION [as NAME]    LOCATION: function | file:line | *address-expression
//!                                  (`syscall NAME` and `signal NAME` are reserved)
//! if EXPR | where EXPR             record only hits where EXPR holds
//! capture EXPR[, EXPR...]          values to aggregate (several lines add up)
//! probe [at] watch EXPRESSION      every write to the object EXPRESSION names (default
//!                                  `backtrace 4`: the writers)
//! set LVALUE = EXPR                write a value at each recorded hit (the shell
//!                                  evaluates and writes it; at most MAX_SETS)
//! backtrace [N] | bt [N]           group hits by their N innermost frames (default 8)
//! limit N                          disable the probe after N recorded hits
//! stop PART [or PART...]           PART: after N [hits] [of PROBE]
//!                                        when EXPR [at PROBE]
//!                                        at exit | at crash (keep running after
//!                                        every probe reached its limit)
//! ```
//!
//! `PROBE` is `p1`, `p2`, ... (in the order of the `probe` statements) or a
//! name given with `as`. Expressions are not parsed here, only delimited:
//! a capture list is split at commas outside brackets and quotes, a stop
//! statement at the word `or` outside them. The parse gives byte spans of
//! the text; the shell compiles the expressions they delimit.

use crate::{LOC_ADDR, LOC_FUNC, LOC_LINE, LOC_SIGNAL, LOC_SYSCALL, LOC_WATCH, MAX_CAPS, MAX_DEPTH, MAX_PROBES, MAX_SETS, MAX_SPEC, MAX_WHEN, NO_PROBE, WATCH_DEPTH};

/// A byte range of the experiment text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u16,
    pub end: u16,
}

pub const NO_SPAN: Span = Span { start: 0, end: 0 };

/// The bytes of `t` a span covers (empty if it is out of range).
pub fn bytes(t: &[u8], s: Span) -> &[u8] {
    let a = s.start as usize;
    let b = s.end as usize;
    if a <= b && b <= t.len() {
        &t[a..b]
    } else {
        &[]
    }
}

/// The span is empty (an absent part).
pub fn is_empty(s: Span) -> bool {
    s.end <= s.start
}

fn span(a: usize, b: usize) -> Span {
    Span { start: a as u16, end: b as u16 }
}

/// One `probe` statement and what belongs to it.
#[derive(Clone, Copy, Debug)]
pub struct ProbeSpec {
    /// `LOC_*`.
    pub kind: u8,
    /// The function, the file of `file:line`, the address expression
    /// (without `*`), or the system call or signal name.
    pub loc: Span,
    /// The line of `file:line`.
    pub line: u32,
    /// The name given with `as` (empty: none).
    pub name: Span,
    /// The condition (empty: none).
    pub cond: Span,
    pub caps: [Span; MAX_CAPS],
    pub ncaps: usize,
    /// `set` actions (`lvalue = expr`, delimited only), run at each recorded hit.
    pub sets: [Span; MAX_SETS],
    pub nsets: usize,
    /// Frames of the call-path digest (0: none).
    pub depth: u8,
    /// Recorded hits after which the probe is disabled (0: no limit).
    pub limit: u64,
    /// The whole `probe` statement.
    pub stmt: Span,
}

pub const EMPTY_PROBE: ProbeSpec =
    ProbeSpec { kind: LOC_FUNC, loc: NO_SPAN, line: 0, name: NO_SPAN, cond: NO_SPAN, caps: [NO_SPAN; MAX_CAPS], ncaps: 0, sets: [NO_SPAN; MAX_SETS], nsets: 0, depth: 0, limit: 0, stmt: NO_SPAN };

/// A parsed experiment.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub probes: [ProbeSpec; MAX_PROBES],
    pub n: usize,
    /// Stop after this many recorded hits in all (0: no such condition).
    pub after: u64,
    /// Stop after this many recorded hits of each probe (0: none).
    pub after_of: [u64; MAX_PROBES],
    /// `stop when` expressions.
    pub when: [Span; MAX_WHEN],
    /// The probe each is evaluated at (`NO_PROBE`: at every probe).
    pub when_at: [u8; MAX_WHEN],
    pub nwhen: usize,
    /// `stop at exit` / `stop at crash`: run on after every probe reached its
    /// limit.
    pub run_on: bool,
}

pub const EMPTY_SPEC: Spec = Spec {
    probes: [EMPTY_PROBE; MAX_PROBES],
    n: 0,
    after: 0,
    after_of: [0; MAX_PROBES],
    when: [NO_SPAN; MAX_WHEN],
    when_at: [NO_PROBE; MAX_WHEN],
    nwhen: 0,
    run_on: false,
};

/// A parse error: `E_*` and the span of text it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: u8,
    pub start: u16,
    pub end: u16,
}

/// The text has no probe at all.
pub const E_NO_PROBES: u8 = 1;
/// The text is longer than `MAX_SPEC`.
pub const E_TOO_LONG: u8 = 2;
/// A statement starts with an unknown word.
pub const E_UNKNOWN: u8 = 3;
/// `if`, `capture`, ... before any `probe`.
pub const E_NO_PROBE: u8 = 4;
/// More than `MAX_PROBES` probes.
pub const E_TOO_MANY_PROBES: u8 = 5;
/// More than `MAX_CAPS` captures in one probe.
pub const E_TOO_MANY_CAPS: u8 = 6;
/// More than `MAX_WHEN` `stop when` conditions.
pub const E_TOO_MANY_WHEN: u8 = 7;
/// Not a number, or out of range.
pub const E_NUMBER: u8 = 8;
/// A `probe` without a location.
pub const E_NO_LOCATION: u8 = 9;
/// A statement that needs an expression has none.
pub const E_NO_EXPR: u8 = 10;
/// A probe reference that names no probe.
pub const E_UNKNOWN_PROBE: u8 = 11;
/// A second `if` (or `limit`, `backtrace`) for one probe, or a name used twice.
pub const E_DUPLICATE: u8 = 12;
/// A `stop` part that is none of `after`, `when`, `at exit`, `at crash`.
pub const E_BAD_STOP: u8 = 13;
/// A quote that is not closed on its line.
pub const E_QUOTE: u8 = 14;
/// A probe name that is not an identifier, or looks like `p3`.
pub const E_BAD_NAME: u8 = 15;
/// A backtrace depth of 0 or above `MAX_DEPTH`.
pub const E_DEPTH: u8 = 16;
/// More than `MAX_SETS` `set` actions in one probe.
pub const E_TOO_MANY_SETS: u8 = 17;

fn err(kind: u8, a: usize, b: usize) -> Error {
    Error { kind, start: a as u16, end: b as u16 }
}

/// Parses an experiment text.
pub fn parse(text: &[u8]) -> Result<Spec, Error> {
    if text.len() > MAX_SPEC {
        return Err(err(E_TOO_LONG, 0, 0));
    }
    let mut p = EMPTY_PARSER;
    statements(text, &mut p)?;
    watch_defaults(&mut p);
    resolve_refs(text, &mut p)?;
    resolve_when(text, &mut p)?;
    if p.spec.n == 0 {
        return Err(err(E_NO_PROBES, 0, text.len()));
    }
    Ok(p.spec)
}

/// `stop after N of P` references, resolved once every probe is known.
const MAX_REFS: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Parser {
    spec: Spec,
    /// The last probe (0: none yet; else its index + 1).
    cur: usize,
    refs: [Span; MAX_REFS],
    ref_n: [u64; MAX_REFS],
    nrefs: usize,
    when_refs: [Span; MAX_WHEN],
}

const EMPTY_PARSER: Parser = Parser { spec: EMPTY_SPEC, cur: 0, refs: [NO_SPAN; MAX_REFS], ref_n: [0; MAX_REFS], nrefs: 0, when_refs: [NO_SPAN; MAX_WHEN] };

fn statements(text: &[u8], p: &mut Parser) -> Result<(), Error> {
    let mut pos = 0;
    while pos < text.len() {
        let end = stmt_end(text, pos)?;
        statement(text, p, pos, end)?;
        let next = if end < text.len() && text[end] == b'#' { line_end(text, end) } else { end };
        pos = next + 1;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Characters and words

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r'
}

fn is_word(c: u8) -> bool {
    (c >= b'a' && c <= b'z') || (c >= b'A' && c <= b'Z') || (c >= b'0' && c <= b'9') || c == b'_'
}

fn is_digit(c: u8) -> bool {
    c >= b'0' && c <= b'9'
}

fn same(x: &[u8], y: &[u8]) -> bool {
    x == y
}

/// `text[a..e]` is the keyword `k`.
fn kw(text: &[u8], a: usize, e: usize, k: &[u8]) -> bool {
    if a <= e && e <= text.len() {
        same(&text[a..e], k)
    } else {
        false
    }
}

/// The first non-blank position in `a..b` (or `b`).
fn skip_ws(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = a;
    while i < b && i < text.len() && is_space(text[i]) {
        i += 1;
    }
    i
}

/// The end of `a..b` without trailing blanks.
fn trim_end(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = if b <= text.len() { b } else { text.len() };
    while i > a && is_space(text[i - 1]) {
        i -= 1;
    }
    i
}

/// The end of the word starting at `a` (letters, digits, `_`).
fn word_end(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = a;
    while i < b && i < text.len() && is_word(text[i]) {
        i += 1;
    }
    i
}

/// The start of the word ending at `e`.
fn word_start(text: &[u8], a: usize, e: usize) -> usize {
    let mut i = if e <= text.len() { e } else { text.len() };
    while i > a && is_word(text[i - 1]) {
        i -= 1;
    }
    i
}

/// The first `\n` at or after `a` (or the end).
fn line_end(text: &[u8], a: usize) -> usize {
    let mut i = a;
    while i < text.len() && text[i] != b'\n' {
        i += 1;
    }
    i
}

/// The end of the statement starting at `from`: the first `;`, newline or
/// comment (`#` at the start or after a blank) outside quotes.
fn stmt_end(text: &[u8], from: usize) -> Result<usize, Error> {
    let mut i = from;
    let mut q: u8 = 0;
    let mut esc = false;
    let mut qstart = from;
    while i < text.len() {
        let c = text[i];
        if q != 0 {
            if c == b'\n' {
                return Err(err(E_QUOTE, qstart, i));
            }
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == q {
                q = 0;
            }
        } else if c == b'\'' || c == b'"' {
            q = c;
            qstart = i;
        } else if c == b';' || c == b'\n' {
            return Ok(i);
        } else if c == b'#' && (i == from || is_space(text[i - 1])) {
            return Ok(i);
        }
        i += 1;
    }
    if q != 0 {
        return Err(err(E_QUOTE, qstart, i));
    }
    Ok(i)
}

/// The first `,` in `a..b` outside brackets and quotes (or `b`).
fn next_comma(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = a;
    let mut depth = 0u32;
    let mut q: u8 = 0;
    let mut esc = false;
    while i < b && i < text.len() {
        let c = text[i];
        if q != 0 {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == q {
                q = 0;
            }
        } else if c == b'\'' || c == b'"' {
            q = c;
        } else if c == b'(' || c == b'[' || c == b'{' {
            depth += 1;
        } else if c == b')' || c == b']' || c == b'}' {
            if depth > 0 {
                depth -= 1;
            }
        } else if c == b',' && depth == 0 {
            return i;
        }
        i += 1;
    }
    b
}

/// The word `or` at `i` (blanks or the bounds around it).
fn or_at(text: &[u8], i: usize, a: usize, b: usize) -> bool {
    if i + 2 > b || i + 2 > text.len() || i < a {
        return false;
    }
    if !(text[i] == b'o' && text[i + 1] == b'r') {
        return false;
    }
    if !(i == a || is_space(text[i - 1])) {
        return false;
    }
    i + 2 == b || is_space(text[i + 2])
}

/// The first word `or` in `a..b` outside brackets and quotes (or `b`).
fn next_or(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = a;
    let mut depth = 0u32;
    let mut q: u8 = 0;
    let mut esc = false;
    while i < b && i < text.len() {
        let c = text[i];
        if q != 0 {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == q {
                q = 0;
            }
        } else if c == b'\'' || c == b'"' {
            q = c;
        } else if c == b'(' || c == b'[' || c == b'{' {
            depth += 1;
        } else if c == b')' || c == b']' || c == b'}' {
            if depth > 0 {
                depth -= 1;
            }
        } else if depth == 0 && or_at(text, i, a, b) {
            return i;
        }
        i += 1;
    }
    b
}

/// When `a..b` ends with `<k> <word>`, the position of `k`; else `b`.
fn tail_word(text: &[u8], a: usize, b: usize, k: &[u8]) -> usize {
    let e = trim_end(text, a, b);
    let s = word_start(text, a, e);
    if s >= e || s <= a {
        return b;
    }
    if !is_space(text[s - 1]) {
        return b;
    }
    let t = trim_end(text, a, s);
    let kl = k.len();
    if t < a + kl {
        return b;
    }
    let ks = t - kl;
    if !kw(text, ks, t, k) {
        return b;
    }
    if ks == a || is_space(text[ks - 1]) {
        ks
    } else {
        b
    }
}

/// A decimal number (`_` allowed between digits) filling `a..b`.
fn number(text: &[u8], a: usize, b: usize) -> Result<u64, Error> {
    let mut i = a;
    let mut v: u64 = 0;
    let mut digits = 0u32;
    while i < b && i < text.len() {
        let c = text[i];
        if is_digit(c) {
            let d = (c - b'0') as u64;
            v = match v.checked_mul(10) {
                Some(x) => match x.checked_add(d) {
                    Some(y) => y,
                    None => return Err(err(E_NUMBER, a, b)),
                },
                None => return Err(err(E_NUMBER, a, b)),
            };
            digits += 1;
        } else if c != b'_' {
            return Err(err(E_NUMBER, a, b));
        }
        i += 1;
    }
    if digits == 0 {
        return Err(err(E_NUMBER, a, b));
    }
    Ok(v)
}

/// `a..b` is all digits (and not empty).
fn all_digits(text: &[u8], a: usize, b: usize) -> bool {
    let mut i = a;
    if a >= b {
        return false;
    }
    while i < b && i < text.len() {
        if !is_digit(text[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// The last `:` in `a..b` (or `b`).
fn last_colon(text: &[u8], a: usize, b: usize) -> usize {
    let mut i = if b <= text.len() { b } else { text.len() };
    while i > a {
        if text[i - 1] == b':' {
            return i - 1;
        }
        i -= 1;
    }
    b
}

// ---------------------------------------------------------------------------
// Statements

fn statement(text: &[u8], p: &mut Parser, from: usize, to: usize) -> Result<(), Error> {
    let a = skip_ws(text, from, to);
    let b = trim_end(text, a, to);
    if a >= b {
        return Ok(());
    }
    let w = word_end(text, a, b);
    let rest = skip_ws(text, w, b);
    if kw(text, a, w, b"probe") {
        probe_stmt(text, p, rest, b, a)
    } else if kw(text, a, w, b"if") || kw(text, a, w, b"where") {
        cond_stmt(text, p, rest, b, a)
    } else if kw(text, a, w, b"capture") {
        capture_stmt(text, p, rest, b, a)
    } else if kw(text, a, w, b"backtrace") || kw(text, a, w, b"bt") {
        bt_stmt(text, p, rest, b, a)
    } else if kw(text, a, w, b"limit") {
        limit_stmt(text, p, rest, b, a)
    } else if kw(text, a, w, b"set") {
        set_stmt(p, rest, b, a)
    } else if kw(text, a, w, b"stop") {
        stop_stmt(text, p, rest, b)
    } else {
        Err(err(E_UNKNOWN, a, if w > a { w } else { b }))
    }
}

/// The index of the current probe, or an error about statement `s..b`.
fn current(p: &Parser, s: usize, b: usize) -> Result<usize, Error> {
    if p.cur == 0 || p.cur > MAX_PROBES {
        return Err(err(E_NO_PROBE, s, b));
    }
    Ok(p.cur - 1)
}

/// A name that looks like a probe number (`p3`).
fn looks_numbered(text: &[u8], a: usize, b: usize) -> bool {
    if a < b && b <= text.len() && text[a] == b'p' {
        all_digits(text, a + 1, b)
    } else {
        false
    }
}

/// The index of the probe named `text[a..b]` among the first `n`, or `n`.
fn find_name(text: &[u8], probes: &[ProbeSpec; MAX_PROBES], n: usize, a: usize, b: usize) -> usize {
    let mut i = 0;
    while i < n && i < MAX_PROBES {
        let nm = probes[i].name;
        if !is_empty(nm) && b <= text.len() && a <= b && same(bytes(text, nm), &text[a..b]) {
            return i;
        }
        i += 1;
    }
    n
}

fn probe_stmt(text: &[u8], p: &mut Parser, a0: usize, b: usize, s: usize) -> Result<(), Error> {
    let n = p.spec.n;
    if n >= MAX_PROBES {
        return Err(err(E_TOO_MANY_PROBES, s, b));
    }
    // An optional `at` before the location.
    let w = word_end(text, a0, b);
    let a = if kw(text, a0, w, b"at") && w < b { skip_ws(text, w, b) } else { a0 };
    // An optional `as NAME` after it.
    let x = tail_word(text, a, b, b"as");
    let le = trim_end(text, a, x);
    if le <= a {
        return Err(err(E_NO_LOCATION, s, b));
    }
    let name = probe_name(text, p, x, b)?;
    let mut pr = probe_loc(text, a, le, s, b)?;
    pr.name = name;
    pr.stmt = span(s, b);
    p.spec.probes[n] = pr;
    p.spec.n = n + 1;
    p.cur = n + 1;
    Ok(())
}

/// The name after `as` at `x` (none when `x` is `b`).
fn probe_name(text: &[u8], p: &Parser, x: usize, b: usize) -> Result<Span, Error> {
    if x >= b {
        return Ok(NO_SPAN);
    }
    let n = if p.spec.n <= MAX_PROBES { p.spec.n } else { MAX_PROBES };
    let ns = skip_ws(text, x + 2, b);
    let ne = trim_end(text, ns, b);
    if ns >= ne || word_end(text, ns, ne) < ne || looks_numbered(text, ns, ne) {
        return Err(err(E_BAD_NAME, ns, ne));
    }
    if find_name(text, &p.spec.probes, n, ns, ne) < n {
        return Err(err(E_DUPLICATE, ns, ne));
    }
    Ok(span(ns, ne))
}

/// The location `a..le` (not empty) of the probe statement `s..b`.
fn probe_loc(text: &[u8], a: usize, le: usize, s: usize, b: usize) -> Result<ProbeSpec, Error> {
    let kind_word = word_end(text, a, le);
    if a >= text.len() {
        Err(err(E_NO_LOCATION, s, b))
    } else if text[a] == b'*' {
        addr_loc(text, a, le, s, b)
    } else if kw(text, a, kind_word, b"syscall") && kind_word < le {
        Ok(named_loc(LOC_SYSCALL, skip_ws(text, kind_word, le), le))
    } else if kw(text, a, kind_word, b"signal") && kind_word < le {
        Ok(named_loc(LOC_SIGNAL, skip_ws(text, kind_word, le), le))
    } else if kw(text, a, kind_word, b"watch") && kind_word < le {
        Ok(named_loc(LOC_WATCH, skip_ws(text, kind_word, le), le))
    } else {
        code_loc(text, a, le)
    }
}

fn named_loc(kind: u8, a: usize, b: usize) -> ProbeSpec {
    let mut pr = EMPTY_PROBE;
    pr.kind = kind;
    pr.loc = span(a, b);
    pr
}

/// `*address-expression`.
fn addr_loc(text: &[u8], a: usize, le: usize, s: usize, b: usize) -> Result<ProbeSpec, Error> {
    let la = skip_ws(text, a + 1, le);
    if la >= le {
        return Err(err(E_NO_LOCATION, s, b));
    }
    Ok(named_loc(LOC_ADDR, la, le))
}

/// `file:line`, or a function name.
fn code_loc(text: &[u8], a: usize, le: usize) -> Result<ProbeSpec, Error> {
    let c = last_colon(text, a, le);
    if c > a && c < le && text[c - 1] != b':' && all_digits(text, c + 1, le) {
        line_loc(text, a, c, le)
    } else {
        Ok(named_loc(LOC_FUNC, a, le))
    }
}

fn line_loc(text: &[u8], a: usize, c: usize, le: usize) -> Result<ProbeSpec, Error> {
    let line = number(text, c + 1, le)?;
    if line > u32::MAX as u64 || line == 0 {
        return Err(err(E_NUMBER, c + 1, le));
    }
    let mut pr = named_loc(LOC_LINE, a, c);
    pr.line = line as u32;
    Ok(pr)
}

/// `set LVALUE = EXPR`: kept whole (the shell splits and compiles it).
fn set_stmt(p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let i = current(p, s, b)?;
    if a >= b {
        return Err(err(E_NO_EXPR, s, b));
    }
    let k = p.spec.probes[i].nsets;
    if k >= MAX_SETS {
        return Err(err(E_TOO_MANY_SETS, s, b));
    }
    p.spec.probes[i].sets[k] = span(a, b);
    p.spec.probes[i].nsets = k + 1;
    Ok(())
}

/// A `watch` probe without `backtrace` groups its hits by their writers.
fn watch_defaults(p: &mut Parser) {
    let mut i = 0;
    while i < p.spec.n && i < MAX_PROBES {
        if p.spec.probes[i].kind == LOC_WATCH && p.spec.probes[i].depth == 0 {
            p.spec.probes[i].depth = WATCH_DEPTH;
        }
        i += 1;
    }
}

fn cond_stmt(text: &[u8], p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let i = current(p, s, b)?;
    if a >= b {
        return Err(err(E_NO_EXPR, s, b));
    }
    if !is_empty(p.spec.probes[i].cond) {
        return Err(err(E_DUPLICATE, s, b));
    }
    p.spec.probes[i].cond = span(a, b);
    let _ = text;
    Ok(())
}

fn capture_stmt(text: &[u8], p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let i = current(p, s, b)?;
    if a >= b {
        return Err(err(E_NO_EXPR, s, b));
    }
    capture_list(text, p, i, a, b)
}

fn capture_list(text: &[u8], p: &mut Parser, i: usize, a: usize, b: usize) -> Result<(), Error> {
    let mut at = a;
    while at < b {
        let c = next_comma(text, at, b);
        add_capture(text, p, i, at, c)?;
        at = c + 1;
    }
    Ok(())
}

fn add_capture(text: &[u8], p: &mut Parser, i: usize, a: usize, b: usize) -> Result<(), Error> {
    let s = skip_ws(text, a, b);
    let e = trim_end(text, s, b);
    if s >= e {
        return Err(err(E_NO_EXPR, a, b));
    }
    if i >= MAX_PROBES {
        return Err(err(E_NO_PROBE, a, b));
    }
    let k = p.spec.probes[i].ncaps;
    if k >= MAX_CAPS {
        return Err(err(E_TOO_MANY_CAPS, s, e));
    }
    p.spec.probes[i].caps[k] = span(s, e);
    p.spec.probes[i].ncaps = k + 1;
    Ok(())
}

fn bt_stmt(text: &[u8], p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let i = current(p, s, b)?;
    let d = depth_of(text, a, b)?;
    if d == 0 || d > MAX_DEPTH as u64 {
        return Err(err(E_DEPTH, a, b));
    }
    if p.spec.probes[i].depth > 0 {
        return Err(err(E_DUPLICATE, s, b));
    }
    p.spec.probes[i].depth = d as u8;
    Ok(())
}

/// The number after `backtrace` (8 when there is none).
fn depth_of(text: &[u8], a: usize, b: usize) -> Result<u64, Error> {
    if a < b {
        number(text, a, b)
    } else {
        Ok(8)
    }
}

fn limit_stmt(text: &[u8], p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let i = current(p, s, b)?;
    let n = number(text, a, b)?;
    if n == 0 {
        return Err(err(E_NUMBER, a, b));
    }
    if p.spec.probes[i].limit > 0 {
        return Err(err(E_DUPLICATE, s, b));
    }
    p.spec.probes[i].limit = n;
    Ok(())
}

fn stop_stmt(text: &[u8], p: &mut Parser, a: usize, b: usize) -> Result<(), Error> {
    if a >= b {
        return Err(err(E_BAD_STOP, a, b));
    }
    stop_parts(text, p, a, b)
}

fn stop_parts(text: &[u8], p: &mut Parser, a: usize, b: usize) -> Result<(), Error> {
    let mut at = a;
    while at < b {
        let o = next_or(text, at, b);
        stop_part(text, p, at, o)?;
        at = o + 2;
    }
    Ok(())
}

/// The smaller of two limits, 0 meaning none.
fn min_limit(old: u64, new: u64) -> u64 {
    if old == 0 || new < old {
        new
    } else {
        old
    }
}

fn stop_part(text: &[u8], p: &mut Parser, a0: usize, b0: usize) -> Result<(), Error> {
    let a = skip_ws(text, a0, b0);
    let b = trim_end(text, a, b0);
    if a >= b {
        return Err(err(E_BAD_STOP, a0, b0));
    }
    let w = word_end(text, a, b);
    let rest = skip_ws(text, w, b);
    if kw(text, a, w, b"after") {
        stop_after(text, p, rest, b)
    } else if kw(text, a, w, b"when") {
        stop_when(text, p, rest, b, a)
    } else if kw(text, a, w, b"at") || kw(text, a, w, b"on") {
        let w2 = word_end(text, rest, b);
        if w2 == b && (kw(text, rest, w2, b"exit") || kw(text, rest, w2, b"crash") || kw(text, rest, w2, b"signal") || kw(text, rest, w2, b"end")) {
            p.spec.run_on = true;
            Ok(())
        } else {
            Err(err(E_BAD_STOP, a, b))
        }
    } else if w == b && (kw(text, a, w, b"exit") || kw(text, a, w, b"crash")) {
        p.spec.run_on = true;
        Ok(())
    } else {
        Err(err(E_BAD_STOP, a, b))
    }
}

/// `after N [hits] [of PROBE]`.
fn stop_after(text: &[u8], p: &mut Parser, a: usize, b: usize) -> Result<(), Error> {
    let ne = word_end(text, a, b);
    let n = number(text, a, ne)?;
    if n == 0 {
        return Err(err(E_NUMBER, a, ne));
    }
    let r = skip_ws(text, ne, b);
    let hw = word_end(text, r, b);
    let r2 = if kw(text, r, hw, b"hits") || kw(text, r, hw, b"hit") { skip_ws(text, hw, b) } else { r };
    if r2 >= b {
        p.spec.after = min_limit(p.spec.after, n);
        return Ok(());
    }
    let ow = word_end(text, r2, b);
    if !kw(text, r2, ow, b"of") {
        return Err(err(E_BAD_STOP, r2, b));
    }
    let ps = skip_ws(text, ow, b);
    let pe = word_end(text, ps, b);
    if ps >= pe || pe < b {
        return Err(err(E_UNKNOWN_PROBE, ps, b));
    }
    if p.nrefs >= MAX_REFS {
        return Err(err(E_BAD_STOP, a, b));
    }
    p.refs[p.nrefs] = span(ps, pe);
    p.ref_n[p.nrefs] = n;
    p.nrefs += 1;
    Ok(())
}

/// `when EXPR [at PROBE]`.
fn stop_when(text: &[u8], p: &mut Parser, a: usize, b: usize, s: usize) -> Result<(), Error> {
    let k = p.spec.nwhen;
    if k >= MAX_WHEN {
        return Err(err(E_TOO_MANY_WHEN, s, b));
    }
    let t = tail_word(text, a, b, b"at");
    let e = trim_end(text, a, t);
    if a >= e {
        return Err(err(E_NO_EXPR, s, b));
    }
    p.spec.when[k] = span(a, e);
    p.spec.when_at[k] = NO_PROBE;
    if t < b {
        let ps = skip_ws(text, t + 2, b);
        p.when_refs[k] = span(ps, trim_end(text, ps, b));
    } else {
        p.when_refs[k] = NO_SPAN;
    }
    p.spec.nwhen = k + 1;
    Ok(())
}

/// The probe `text[a..b]` names: `pN` or a name given with `as`.
fn probe_ref(text: &[u8], spec: &Spec, a: usize, b: usize) -> Result<usize, Error> {
    let n = if spec.n <= MAX_PROBES { spec.n } else { MAX_PROBES };
    let i = find_name(text, &spec.probes, n, a, b);
    if i < n {
        return Ok(i);
    }
    if looks_numbered(text, a, b) {
        return numbered_ref(text, n, a, b);
    }
    Err(err(E_UNKNOWN_PROBE, a, b))
}

/// `pN` among `n` probes.
fn numbered_ref(text: &[u8], n: usize, a: usize, b: usize) -> Result<usize, Error> {
    let k = number(text, a + 1, b)?;
    if k >= 1 && k <= n as u64 {
        Ok((k - 1) as usize)
    } else {
        Err(err(E_UNKNOWN_PROBE, a, b))
    }
}

fn resolve_refs(text: &[u8], p: &mut Parser) -> Result<(), Error> {
    let mut i = 0;
    while i < p.nrefs && i < MAX_REFS {
        let r = p.refs[i];
        let k = probe_ref(text, &p.spec, r.start as usize, r.end as usize)?;
        if k < MAX_PROBES {
            p.spec.after_of[k] = min_limit(p.spec.after_of[k], p.ref_n[i]);
        }
        i += 1;
    }
    Ok(())
}

fn resolve_when(text: &[u8], p: &mut Parser) -> Result<(), Error> {
    let mut i = 0;
    while i < p.spec.nwhen && i < MAX_WHEN {
        let r = p.when_refs[i];
        if !is_empty(r) {
            let k = probe_ref(text, &p.spec, r.start as usize, r.end as usize)?;
            p.spec.when_at[i] = k as u8;
        }
        i += 1;
    }
    Ok(())
}
