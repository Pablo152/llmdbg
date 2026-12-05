//! `ldb find <pattern> in <where> | <start> <len>`: searches the stopped process's memory
//! for a value, a string or a byte sequence (gdb's `find`).
//!
//! - A value is matched little-endian, `--size` bytes (default: 4 if it fits in 32 bits,
//!   else 8), at addresses aligned to its size; a string (`'"text"'`, no terminating NUL)
//!   or bytes (`bytes:de ad be ef`) at any address.
//! - The range is always bounded: the mappings of a module (`in libstats.so`, `in prog`),
//!   `in [heap]`, `in [stack]`, a mapping's path, or `<start> <len>`. Only readable
//!   mappings are read, at most 256 MiB per call; a larger range is refused with the
//!   advice to narrow it.
//! - Each match is annotated as stack words and `mem` are (symbol or module+offset,
//!   region, permissions, the thread whose stack holds it); the list is cut by the budget
//!   with a `more` handle.

use crate::cmdline::{self, Args};
use crate::frames::LiveMem;
use crate::inspect::Annotator;
use crate::json::{addr as hex, Json};
use crate::out::{CmdResult, Doc, Failure};
use crate::session::Session;
use ldb_target::{MapEntry, Target};

/// Bytes scanned at most per call.
pub const MAX_SCAN: u64 = 256 << 20;
/// Matches listed at most (the search stops there).
pub const MAX_MATCHES: usize = 10_000;
const CHUNK: u64 = 1 << 20;

/// What to look for.
#[derive(Debug, PartialEq)]
pub struct Pattern {
    pub bytes: Vec<u8>,
    /// Matches only at addresses that are multiples of this.
    pub align: u64,
    pub what: String,
}

fn usage(m: impl Into<String>) -> Failure {
    Failure::new("usage", m).fix("ldb find 42 in [heap] | ldb find 0x4ace20 in prog --size 8 | ldb find '\"needle\"' in [stack] | ldb find bytes:deadbeef 0x404000 4096")
}

fn unescape(s: &str) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    let mut it = s.bytes().peekable();
    while let Some(c) = it.next() {
        if c != b'\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(b'0') => out.push(0),
            Some(b'\\') => out.push(b'\\'),
            Some(b'"') => out.push(b'"'),
            Some(b'x') => {
                let h: String = [it.next(), it.next()].into_iter().flatten().map(|b| b as char).collect();
                out.push(u8::from_str_radix(&h, 16).map_err(|_| usage(format!("bad escape \\x{h} in the string")))?);
            }
            Some(o) => return Err(usage(format!("unknown escape \\{} in the string (known: \\n \\t \\r \\0 \\\\ \\\" \\xNN)", o as char))),
            None => out.push(b'\\'),
        }
    }
    Ok(out)
}

/// Parses the pattern argument. `value` evaluates an address expression (registers,
/// symbols); `size` is `--size`.
pub fn parse_pattern(p: &str, size: Option<u64>, value: &mut dyn FnMut(&str) -> Result<u64, Failure>) -> Result<Pattern, Failure> {
    if let Some(s) = p.strip_prefix('"') {
        let s = s.strip_suffix('"').ok_or_else(|| usage("a string pattern ends with a double quote: '\"text\"'"))?;
        let b = unescape(s)?;
        if b.is_empty() {
            return Err(usage("the string is empty"));
        }
        if size.is_some() {
            return Err(usage("--size is for values, not strings"));
        }
        return Ok(Pattern { what: format!("the string {:?} ({} bytes)", s, b.len()), bytes: b, align: 1 });
    }
    if let Some(h) = p.strip_prefix("bytes:") {
        let hex: String = h.chars().filter(|c| !c.is_whitespace() && *c != ':' && *c != ',').collect();
        let hex = hex.trim_start_matches("0x");
        if hex.is_empty() || !hex.len().is_multiple_of(2) {
            return Err(usage(format!("bytes:{h}: give an even number of hex digits (bytes:de ad be ef)")));
        }
        let b: Result<Vec<u8>, _> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16)).collect();
        let b = b.map_err(|_| usage(format!("bytes:{h}: not hex digits")))?;
        if size.is_some() {
            return Err(usage("--size is for values, not byte sequences"));
        }
        return Ok(Pattern { what: format!("the bytes {}", b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")), bytes: b, align: 1 });
    }
    let (v, neg) = match p.strip_prefix('-').and_then(cmdline::parse_u64) {
        Some(n) => ((n as i64).wrapping_neg() as u64, true),
        None => (value(p)?, false),
    };
    let fits32 = if neg { (v as i64) >= i32::MIN as i64 } else { v <= u32::MAX as u64 };
    let size = match size {
        Some(s) if matches!(s, 1 | 2 | 4 | 8) => s,
        Some(s) => return Err(usage(format!("--size {s}: values are 1, 2, 4 or 8 bytes"))),
        None if fits32 => 4,
        None => 8,
    };
    if size < 8 {
        let bits = size * 8;
        let ok = if neg { (v as i64) >= -(1i64 << (bits - 1)) } else { v < (1u64 << bits) };
        if !ok {
            return Err(usage(format!("{p} does not fit in {size} bytes")));
        }
    }
    let bytes = v.to_le_bytes()[..size as usize].to_vec();
    let shown = if neg { format!("{}", v as i64) } else { format!("{v} ({v:#x})") };
    Ok(Pattern { what: format!("the {size}-byte value {shown}"), bytes, align: size })
}

/// Every position of `pat` in `hay` (located at `base`) whose address is a multiple of
/// `align`.
pub fn scan(hay: &[u8], base: u64, pat: &Pattern, out: &mut Vec<u64>, max: usize) {
    let n = pat.bytes.len();
    if n == 0 || hay.len() < n {
        return;
    }
    let first = pat.bytes[0];
    let mut i = 0usize;
    while i + n <= hay.len() && out.len() < max {
        match hay[i..hay.len() - n + 1].iter().position(|&b| b == first) {
            None => break,
            Some(k) => i += k,
        }
        let a = base + i as u64;
        if a.is_multiple_of(pat.align) && hay[i..i + n] == pat.bytes[..] {
            out.push(a);
        }
        i += 1;
    }
}

/// The readable parts of `ranges` (sorted, merged by mapping).
fn readable(maps: &[MapEntry], lo: u64, hi: u64) -> Vec<(u64, u64)> {
    let mut v: Vec<(u64, u64)> = maps.iter().filter(|m| m.read && m.end > lo && m.start < hi && m.path != "[vvar]" && m.path != "[vvar_vclock]").map(|m| (m.start.max(lo), m.end.min(hi))).collect();
    v.sort();
    v
}

fn base_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// `ldb find <pattern> in <where> | <pattern> <start> <len> [--size N]`.
pub fn cmd_find(s: &mut Session, t: Option<&Target>, a: &Args, _budget: usize) -> CmdResult {
    let t = t.ok_or_else(|| {
        if s.busy.is_some() {
            Failure::new("busy", "the target is running; memory is searched in the stopped process").fix("ldb wait or ldb interrupt")
        } else {
            s.no_process()
        }
    })?;
    s.need_stop()?;
    let thread = a.get("thread").map(String::from);
    let size = a.num("size")?;
    let pat = {
        let mut eval = |x: &str| s.eval_addr(Some(t), x, thread.as_deref());
        parse_pattern(&a.pos[0], size, &mut eval)?
    };
    let maps = t.memory_map().map_err(crate::exec::target_failure)?;
    // The ranges to search.
    let (ranges, where_) = match (a.pos.get(1).map(String::as_str), a.pos.get(2)) {
        (Some("in"), Some(w)) => {
            let w = w.as_str();
            let want = match w {
                "heap" => "[heap]",
                "stack" => "[stack]",
                x => x,
            };
            let sel: Vec<&MapEntry> = maps.iter().filter(|m| !m.path.is_empty() && (m.path == want || base_name(&m.path) == want)).collect();
            if sel.is_empty() {
                let mut names: Vec<String> = maps.iter().filter(|m| !m.path.is_empty() && m.read).map(|m| if m.path.starts_with('[') { m.path.clone() } else { base_name(&m.path).to_string() }).collect();
                names.dedup();
                names.truncate(12);
                return Err(Failure::new("not-found", format!("no mapping named {w:?}; mapped: {}", names.join(", "))).fix("ldb modules (module names) | ldb find <pattern> <start> <len>"));
            }
            let mut v: Vec<(u64, u64)> = Vec::new();
            for m in sel {
                v.extend(readable(&maps, m.start, m.end));
            }
            v.sort();
            v.dedup();
            (v, w.to_string())
        }
        (Some(st), Some(len)) if st != "in" => {
            let start = s.eval_addr(Some(t), st, thread.as_deref())?;
            let len = s.eval_addr(Some(t), len, thread.as_deref())?;
            if len == 0 {
                return Err(usage("the length is 0"));
            }
            let end = start.checked_add(len).ok_or_else(|| usage("the range wraps around"))?;
            if len > MAX_SCAN {
                return Err(Failure::new("usage", format!("{len} bytes is over the limit of {} MiB per call", MAX_SCAN >> 20)).fix("search a smaller range, or one mapping: ldb find <pattern> in <module|[heap]|[stack]> (names: ldb modules)"));
            }
            (readable(&maps, start, end), format!("{start:#x}..{end:#x}"))
        }
        _ => {
            return Err(Failure::new("usage", "find needs a bounded range: `in <module>`, `in [heap]`, `in [stack]`, or `<start> <len>` (it never searches the whole address space)")
                .fix(format!("ldb find {} in [heap] (module names: ldb modules)", a.pos[0])));
        }
    };
    let total: u64 = ranges.iter().map(|(a, b)| b - a).sum();
    if total > MAX_SCAN {
        return Err(Failure::new("usage", format!("{where_} has {} MiB of readable memory; ldb find reads at most {} MiB per call", total >> 20, MAX_SCAN >> 20))
            .fix("give a smaller range: ldb find <pattern> <start> <len> (the mappings: ldb info <address>, ldb modules)"));
    }
    let mut found: Vec<u64> = Vec::new();
    let mut unreadable = 0u64;
    let n = pat.bytes.len() as u64;
    for &(lo, hi) in &ranges {
        let mut a0 = lo;
        while a0 < hi && found.len() < MAX_MATCHES {
            // Overlap by the pattern's length, so a match across chunks is found once.
            let end = (a0 + CHUNK + n - 1).min(hi);
            match t.read_memory(a0, (end - a0) as usize) {
                Ok(m) => {
                    if m.unreadable.is_empty() {
                        scan(&m.data, a0, &pat, &mut found, MAX_MATCHES);
                    } else {
                        let mut at = a0;
                        for &(ulo, uhi) in &m.unreadable {
                            if ulo > at {
                                scan(&m.data[(at - a0) as usize..(ulo - a0) as usize], at, &pat, &mut found, MAX_MATCHES);
                            }
                            unreadable += uhi.min(end) - ulo.max(a0);
                            at = uhi.max(at);
                        }
                        if at < end {
                            scan(&m.data[(at - a0) as usize..], at, &pat, &mut found, MAX_MATCHES);
                        }
                    }
                }
                Err(_) => unreadable += end - a0,
            }
            if end >= hi {
                break;
            }
            a0 = end - (n - 1);
        }
    }
    found.sort();
    found.dedup();
    let capped = found.len() >= MAX_MATCHES;
    let head = format!(
        "find {} in {where_}: {} match{} ({} mapping{}, {} scanned)",
        pat.what,
        found.len(),
        if found.len() == 1 { "" } else { "es" },
        ranges.len(),
        if ranges.len() == 1 { "" } else { "s" },
        size_text(total)
    );
    let mut d = Doc::new(
        "find",
        head,
        Json::obj()
            .with("pattern", pat.bytes.iter().map(|x| format!("{x:02x}")).collect::<String>())
            .with("what", pat.what.as_str())
            .with("align", pat.align)
            .with("where", where_.as_str())
            .with("scanned", total)
            .with("matches", found.len())
            .with("capped", capped),
    )
    .key("matches");
    let mut ann = Annotator::new(s);
    let mut mem = LiveMem::new(t);
    for &x in &found {
        let a = ann.annotate(s, &mut mem, x);
        let mut desc = a.sym.clone().or_else(|| a.map.clone().map(|m| if m.is_empty() { "anonymous mapping".into() } else { m })).unwrap_or_else(|| "?".into());
        if let (Some(r), Some(p)) = (a.region, &a.perms) {
            desc.push_str(&format!(" ({r} {p})"));
        }
        if let Some(th) = &a.thread {
            desc.push_str(&format!(" [{th} stack]"));
        }
        d.push(format!("{x:#x} {desc}"), Json::obj().with("addr", hex(x)).with("ann", a.json()));
    }
    if capped {
        d.note(format!("note: the search stopped at {MAX_MATCHES} matches; narrow the range or the pattern (--size 8, a longer string)"));
    }
    if unreadable > 0 {
        d.note(format!("note: {} could not be read and was skipped", size_text(unreadable)));
    }
    if found.is_empty() {
        d.note(format!("note: no match{}", if pat.align > 1 { format!(" at {}-byte aligned addresses (values are matched aligned; for an unaligned one search its bytes: bytes:{})", pat.align, pat.bytes.iter().map(|x| format!("{x:02x}")).collect::<String>()) } else { String::new() }));
    } else if found.len() <= 4 && pat.align > 1 {
        d.note(format!("next: ldb watch '*({} *){:#x}' (stop when it changes) | ldb info {:#x} | ldb mem {:#x}", c_type(pat.align), found[0], found[0], found[0]));
    }
    Ok(d)
}

fn c_type(size: u64) -> &'static str {
    match size {
        1 => "char",
        2 => "short",
        4 => "int",
        _ => "long",
    }
}

fn size_text(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64)
    } else if b >= 1 << 10 {
        format!("{:.1} KiB", b as f64 / 1024.0)
    } else {
        format!("{b} bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pat(p: &str, size: Option<u64>) -> Result<Pattern, Failure> {
        parse_pattern(p, size, &mut |x| cmdline::parse_u64(x).ok_or_else(|| usage("bad")))
    }

    #[test]
    fn patterns() {
        assert_eq!(pat("42", None).unwrap().bytes, vec![42, 0, 0, 0]);
        assert_eq!(pat("0x4ace20", Some(8)).unwrap().bytes, vec![0x20, 0xce, 0x4a, 0, 0, 0, 0, 0]);
        assert_eq!(pat("0x100000000", None).unwrap().bytes.len(), 8);
        assert_eq!(pat("-1", None).unwrap().bytes, vec![0xff; 4]);
        assert_eq!(pat("-1", Some(2)).unwrap().bytes, vec![0xff; 2]);
        assert!(pat("300", Some(1)).is_err());
        assert_eq!(pat("\"ab\\n\"", None).unwrap().bytes, b"ab\n".to_vec());
        assert_eq!(pat("bytes:de ad:be,ef", None).unwrap().bytes, vec![0xde, 0xad, 0xbe, 0xef]);
        assert!(pat("bytes:abc", None).is_err());
        assert!(pat("\"x\"", Some(4)).is_err());
    }

    #[test]
    fn scanning_respects_alignment() {
        let p = pat("7", None).unwrap();
        let mut hay = vec![0u8; 64];
        hay[8] = 7;
        hay[13] = 7;
        let mut out = Vec::new();
        scan(&hay, 0x1000, &p, &mut out, 100);
        assert_eq!(out, vec![0x1008]);
        let s = pat("\"ab\"", None).unwrap();
        let mut out = Vec::new();
        scan(b"xxabyab", 0x10, &s, &mut out, 100);
        assert_eq!(out, vec![0x12, 0x15]);
        let mut out = Vec::new();
        scan(b"ababab", 0, &s, &mut out, 2);
        assert_eq!(out.len(), 2);
    }
}
