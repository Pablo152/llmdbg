//! Responses: one document model rendered as text or JSON, and the single place where
//! the token budget is enforced.
//!
//! A response is a `Doc` (a header, a list of items, notes) or an error, followed by the
//! status line. Every item carries both its text line and its JSON object, built by the
//! same code from the same values, so the two formats carry the same content.
//!
//! Budget. Tokens are estimated as `ceil(bytes / 3)` of the rendered output (text or
//! JSON, whichever was asked for). Three bytes per token is conservative for English and
//! code; hex-dense output (memory dumps, register files) can tokenize at about 2.5 bytes
//! per token, so real usage there may exceed the estimate by about 20%. The header, the
//! notes, the truncation line and the status line are always included; items are added in
//! order while they fit, and at least one item is always shown so that `more` makes
//! progress. The items that do not fit are stored under a handle (`h1`, `h2`, ...) and the
//! output says how many were left out and the exact command to continue (`ldb more h3`).

use crate::json::Json;
use std::collections::BTreeMap;

/// Default budget in tokens (PRD F-3, N-6).
pub const DEFAULT_BUDGET: usize = 1500;
/// Bytes per estimated token.
pub const BYTES_PER_TOKEN: usize = 3;
/// Handles kept per session (older ones are dropped).
pub const MAX_HANDLES: usize = 256;

/// Bytes of output a budget of `tokens` allows (the inverse of `tokens`).
pub fn bytes_for(tokens: usize) -> usize {
    tokens.saturating_mul(BYTES_PER_TOKEN)
}

/// Estimated tokens of `bytes` bytes of output.
pub fn tokens(bytes: usize) -> usize {
    bytes.div_ceil(BYTES_PER_TOKEN)
}

#[derive(Clone, Debug)]
pub struct Item {
    pub text: String,
    pub json: Json,
}

impl Item {
    pub fn new(text: impl Into<String>, json: Json) -> Item {
        Item { text: text.into(), json }
    }
}

/// A successful response.
#[derive(Clone, Debug)]
pub struct Doc {
    /// The command (`bt`, `regs`, ...), the `cmd` field of the JSON.
    pub kind: String,
    /// Header lines (text), always shown.
    pub head_text: String,
    /// Header fields (JSON object), always shown.
    pub head: Json,
    /// JSON key of the item list (`frames`, `threads`, ...).
    pub item_key: String,
    pub items: Vec<Item>,
    /// Lines after the items (hints, warnings), always shown.
    pub notes: Vec<String>,
    /// When the budget cuts, keep the last items instead of the first (the journal).
    pub keep_tail: bool,
    /// Never cut, whatever the budget: a part of the manual (`ldb help`), small by
    /// construction (tests bound each one).
    pub whole: bool,
    /// Text: the items' lines alone, whole (no header, notes or status line): text the
    /// operator asked for verbatim (`ldb output --raw > FILE`).
    pub raw: bool,
}

impl Doc {
    pub fn new(kind: &str, head_text: impl Into<String>, head: Json) -> Doc {
        Doc {
            kind: kind.to_string(),
            head_text: head_text.into(),
            head,
            item_key: "items".to_string(),
            items: Vec::new(),
            notes: Vec::new(),
            keep_tail: false,
            whole: false,
            raw: false,
        }
    }

    pub fn key(mut self, k: &str) -> Doc {
        self.item_key = k.to_string();
        self
    }

    pub fn push(&mut self, text: impl Into<String>, json: Json) {
        self.items.push(Item::new(text, json));
    }

    pub fn note(&mut self, n: impl Into<String>) {
        self.notes.push(n.into());
    }
}

/// A failed command: what failed, and the command that would fix it.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// A short machine-readable class: `usage`, `no-target`, `no-process`, `busy`,
    /// `not-found`, `target`, `symbols`, `unavailable`, `internal`, ...
    pub code: String,
    pub message: String,
    pub fix: Option<String>,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Failure {
        Failure { code: code.to_string(), message: message.into(), fix: None }
    }

    pub fn fix(mut self, f: impl Into<String>) -> Failure {
        self.fix = Some(f.into());
        self
    }
}

pub type CmdResult = Result<Doc, Failure>;

/// The status line in both forms.
#[derive(Clone, Debug)]
pub struct Status {
    pub text: String,
    pub json: Json,
}

/// Items left out of a response, kept for `ldb more`.
#[derive(Clone, Debug)]
pub struct Elided {
    pub kind: String,
    pub title: String,
    pub item_key: String,
    pub items: Vec<Item>,
    /// Index of the first stored item in the original list, and the original length.
    pub first: usize,
    pub total: usize,
}

#[derive(Default, Debug)]
pub struct Handles {
    next: u32,
    map: BTreeMap<u32, Elided>,
    /// No daemon keeps handles (the client answering alone): say where the rest is.
    offline: Option<String>,
    /// Answers cut by the budget so far (the viewer reports whether an answer was cut).
    pub cuts: u64,
}

impl Handles {
    /// Handles that cannot be kept: cut output points to `where_` instead.
    pub fn offline(where_: &str) -> Handles {
        Handles { offline: Some(where_.to_string()), ..Default::default() }
    }

    pub fn store(&mut self, e: Elided) -> String {
        self.next += 1;
        self.map.insert(self.next, e);
        while self.map.len() > MAX_HANDLES {
            let k = *self.map.keys().next().unwrap();
            self.map.remove(&k);
        }
        format!("h{}", self.next)
    }

    pub fn get(&self, h: &str) -> Option<&Elided> {
        let n: u32 = h.strip_prefix('h')?.parse().ok()?;
        self.map.get(&n)
    }

    /// A handle that was issued but dropped (too old).
    pub fn was_issued(&self, h: &str) -> bool {
        h.strip_prefix('h').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 1 && n <= self.next)
    }
}

/// The continuation of an elided list as a document (for `ldb more`).
pub fn continuation(h: &str, e: &Elided) -> Doc {
    let last = e.first + e.items.len();
    let mut d = Doc::new(
        &e.kind,
        format!("{} (continued from {h}: {} {} {}..{} of {})", e.title, e.items.len(), e.item_key, e.first + 1, last, e.total),
        Json::obj()
            .with("continues", h)
            .with("title", e.title.as_str())
            .with("from", e.first + 1)
            .with("to", last)
            .with("total", e.total),
    )
    .key(&e.item_key);
    d.items = e.items.clone();
    d
}

/// Output format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

/// Renders a result with its status line under `budget` tokens. Items that do not fit
/// are stored in `handles`. This is the only place output size is decided.
pub fn render(res: &CmdResult, status: &Status, fmt: Format, budget: usize, handles: &mut Handles) -> String {
    let limit = match res {
        Ok(d) if d.whole || d.raw => usize::MAX,
        _ => bytes_for(budget),
    };
    match res {
        Err(f) => render_error(f, status, fmt),
        Ok(doc) => match fmt {
            Format::Text => render_text(doc, status, limit, handles),
            Format::Json => render_json(doc, status, limit, handles),
        },
    }
}

fn render_error(f: &Failure, status: &Status, fmt: Format) -> String {
    match fmt {
        Format::Text => {
            let mut s = format!("error: {}\n", f.message);
            if let Some(fix) = &f.fix {
                s.push_str(&format!("fix: {fix}\n"));
            }
            s.push_str(&status.text);
            s.push('\n');
            s
        }
        Format::Json => {
            let j = Json::obj()
                .with("ok", false)
                .with(
                    "error",
                    Json::obj().with("code", f.code.as_str()).with("message", f.message.as_str()).with_opt("fix", f.fix.clone()),
                )
                .with("status", status.json.clone());
            let mut s = j.to_string();
            s.push('\n');
            s
        }
    }
}

/// How many items fit: picks from the front (or the back with `keep_tail`), at least one.
fn fit(sizes: &[usize], room: usize, keep_tail: bool) -> usize {
    let mut used = 0usize;
    let mut n = 0usize;
    let order: Box<dyn Iterator<Item = &usize>> =
        if keep_tail { Box::new(sizes.iter().rev()) } else { Box::new(sizes.iter()) };
    for s in order {
        if n > 0 && used + s > room {
            break;
        }
        used += s;
        n += 1;
    }
    n
}

/// Splits the items into shown and elided, storing the elided ones.
fn cut(doc: &Doc, shown: usize, handles: &mut Handles) -> (Vec<Item>, Option<(String, usize, usize)>) {
    let total = doc.items.len();
    if shown >= total {
        return (doc.items.clone(), None);
    }
    let (show, rest, first) = if doc.keep_tail {
        let k = total - shown;
        (doc.items[k..].to_vec(), doc.items[..k].to_vec(), 0)
    } else {
        (doc.items[..shown].to_vec(), doc.items[shown..].to_vec(), shown)
    };
    let rest_bytes: usize = rest.iter().map(|i| i.text.len() + 1).sum();
    let n = rest.len();
    let title = doc.head_text.lines().next().unwrap_or("").to_string();
    handles.cuts += 1;
    if let Some(w) = &handles.offline {
        return (show, Some((format!("(no daemon: {w})"), n, tokens(rest_bytes))));
    }
    let h = handles.store(Elided {
        kind: doc.kind.clone(),
        title,
        item_key: doc.item_key.clone(),
        items: rest,
        first,
        total,
    });
    (show, Some((h, n, tokens(rest_bytes))))
}

/// Reserve for the truncation line.
const MORE_RESERVE: usize = 160;

/// A budget (tokens) under which an answer of `bytes` bytes fits whole: the estimate with
/// a 10% margin, rounded up to a multiple of 100.
fn budget_for_all(bytes: usize) -> usize {
    let t = tokens(bytes) + tokens(bytes) / 10 + 50;
    t.div_ceil(100) * 100
}

fn render_text(doc: &Doc, status: &Status, limit: usize, handles: &mut Handles) -> String {
    if doc.raw {
        let mut s = String::new();
        for i in &doc.items {
            s.push_str(&i.text);
            s.push('\n');
        }
        return s;
    }
    let mut fixed = doc.head_text.len() + 1 + status.text.len() + 1;
    for n in &doc.notes {
        fixed += n.len() + 1;
    }
    let sizes: Vec<usize> = doc.items.iter().map(|i| i.text.len() + 1).collect();
    let all: usize = sizes.iter().sum();
    let shown = if fixed + all <= limit {
        doc.items.len()
    } else {
        fit(&sizes, limit.saturating_sub(fixed + MORE_RESERVE), doc.keep_tail)
    };
    let (items, more) = cut(doc, shown, handles);
    let mut s = String::new();
    if !doc.head_text.is_empty() {
        s.push_str(&doc.head_text);
        s.push('\n');
    }
    let whole = budget_for_all(fixed + all);
    let more_line = more.as_ref().map(|(h, n, t)| {
        let how = if h.starts_with('(') { h.clone() } else { format!("ldb more {h} (or all at once: --budget {whole})") };
        if doc.keep_tail {
            format!("... {n} earlier {} not shown (~{t} tokens): {how}", doc.item_key)
        } else {
            format!("... {n} more {} not shown (~{t} tokens): {how}", doc.item_key)
        }
    });
    if doc.keep_tail {
        if let Some(l) = &more_line {
            s.push_str(l);
            s.push('\n');
        }
    }
    for i in &items {
        s.push_str(&i.text);
        s.push('\n');
    }
    for n in &doc.notes {
        s.push_str(n);
        s.push('\n');
    }
    // Last before the status line, where it is read: how to get the rest.
    if !doc.keep_tail {
        if let Some(l) = &more_line {
            s.push_str(l);
            s.push('\n');
        }
    }
    s.push_str(&status.text);
    s.push('\n');
    s
}

fn render_json(doc: &Doc, status: &Status, limit: usize, handles: &mut Handles) -> String {
    let base = |items: Vec<Json>, more: Option<Json>| {
        let mut j = Json::obj().with("ok", true).with("cmd", doc.kind.as_str()).with("head", doc.head.clone());
        j.set(&doc.item_key, Json::Arr(items));
        if let Some(m) = more {
            j.set("more", m);
        }
        if !doc.notes.is_empty() {
            j.set("notes", doc.notes.clone());
        }
        j.set("status", status.json.clone());
        j
    };
    let fixed = base(Vec::new(), None).to_string().len() + 1;
    let sizes: Vec<usize> = doc.items.iter().map(|i| i.json.to_string().len() + 1).collect();
    let all: usize = sizes.iter().sum();
    let shown = if fixed + all <= limit {
        doc.items.len()
    } else {
        fit(&sizes, limit.saturating_sub(fixed + MORE_RESERVE), doc.keep_tail)
    };
    let (items, more) = cut(doc, shown, handles);
    let whole = budget_for_all(fixed + all);
    let more = more.map(|(h, n, t)| {
        if h.starts_with('(') {
            return Json::obj().with("remaining", n).with("tokens", t).with("which", if doc.keep_tail { "earlier" } else { "later" }).with("where", h.as_str());
        }
        Json::obj()
            .with("handle", h.as_str())
            .with("remaining", n)
            .with("tokens", t)
            .with("which", if doc.keep_tail { "earlier" } else { "later" })
            .with("next", format!("ldb more {h}"))
            .with("budget_all", whole)
    });
    let mut s = base(items.into_iter().map(|i| i.json).collect(), more).to_string();
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> Status {
        Status { text: "[no target]".into(), json: Json::obj().with("state", "none") }
    }

    #[test]
    fn budget_cuts_and_more_continues() {
        let mut d = Doc::new("bt", "bt t1 at e1: 100 frames", Json::obj()).key("frames");
        for i in 0..100 {
            d.push(format!("f{i} 0x{:x} function_number_{i} (file.c:{i})", 0x401000 + i), Json::obj().with("id", format!("f{i}")));
        }
        let mut h = Handles::default();
        let out = render(&Ok(d.clone()), &st(), Format::Text, 200, &mut h);
        assert!(tokens(out.len()) <= 200, "{}", out.len());
        assert!(out.contains("ldb more h1"), "{out}");
        assert!(out.ends_with("[no target]\n"));
        let e = h.get("h1").unwrap().clone();
        assert_eq!(e.first + e.items.len(), 100);
        let c = continuation("h1", &e);
        let out2 = render(&Ok(c), &st(), Format::Text, 100_000, &mut h);
        assert!(out2.contains("f99 "));
        // JSON follows the same rule and parses.
        let j = render(&Ok(d), &st(), Format::Json, 200, &mut h);
        assert!(tokens(j.len()) <= 200);
        let v = Json::parse(&j).unwrap();
        assert_eq!(v.get("more").unwrap().get("handle").unwrap().as_str(), Some("h2"));
    }

    #[test]
    fn keep_tail_and_minimum_one_item() {
        let mut d = Doc::new("journal", "journal", Json::obj()).key("entries");
        d.keep_tail = true;
        for i in 0..50 {
            d.push(format!("entry {i} {}", "x".repeat(40)), Json::obj());
        }
        let mut h = Handles::default();
        let out = render(&Ok(d.clone()), &st(), Format::Text, 100, &mut h);
        assert!(out.contains("entry 49"));
        assert!(!out.contains("entry 0 "));
        assert!(out.contains("earlier entries not shown"));
        let tiny = render(&Ok(d), &st(), Format::Text, 1, &mut h);
        assert!(tiny.contains("entry 49"), "one item always shown");
    }
}
