//! The operator's manual inside the binary: `ldb help` (the quick reference and the list of
//! topics), `ldb help <topic>` (one topic, whole) and `ldb help <command>` (its syntax and
//! the topic that explains it).
//!
//! One source of truth: the topics are the files `docs/cli/<topic>.md`, embedded at build
//! time, so a binary carries the manual it was built with and a person reads the same text
//! on GitHub. The start page `docs/cli.md` opens with the quick reference (`quickref.txt`,
//! embedded too) and ends with the index of the topics. The tests below keep the files,
//! the embedded texts and the index in agreement, and every part small enough for one tool
//! result.

use crate::cmdline::{self, Args};
use crate::json::Json;
use crate::out::{CmdResult, Doc, Failure};

/// The quick reference: `ldb help`, and the first section of `docs/cli.md`.
pub const QUICK_REFERENCE: &str = include_str!("quickref.txt");

/// Largest topic, and largest start page (`docs/cli.md`), in bytes: each must fit one tool
/// result of an agent harness (about 4,000 tokens by the renderer's bytes/3 estimate).
pub const MAX_TOPIC_BYTES: usize = 12 * 1024;
pub const MAX_START_PAGE_BYTES: usize = 12 * 1024;

/// One topic of the manual: `docs/cli/<name>.md`, whose first line is `# <name>: <summary>`.
pub struct Topic {
    pub name: &'static str,
    pub text: &'static str,
}

impl Topic {
    /// The one-line summary (the first line after `# <name>: `).
    pub fn summary(&self) -> &'static str {
        let first = self.text.lines().next().unwrap_or("");
        first.split_once(": ").map(|(_, s)| s).unwrap_or(first)
    }

    /// Where the topic lives in the repository.
    pub fn file(&self) -> String {
        format!("docs/cli/{}.md", self.name)
    }
}

macro_rules! topics {
    ($($name:literal),* $(,)?) => {
        &[$(Topic { name: $name, text: include_str!(concat!("../../../docs/cli/", $name, ".md")) }),*]
    };
}

/// Every topic, in the order of the index (`ldb help`, `docs/cli.md`).
pub const TOPICS: &[Topic] = topics![
    "session",
    "running",
    "stops",
    "signals",
    "breakpoints",
    "watch",
    "experiments",
    "stack",
    "threads",
    "values",
    "expressions",
    "memory",
    "find",
    "code",
    "set",
    "call",
    "batch",
    "output-budget",
    "identifiers",
    "errors",
    "json",
    "clients",
    "symbols",
    "viewer",
    "limits",
];

/// The topic that explains a command (by its canonical name).
pub fn topic_of(command: &str) -> Option<&'static str> {
    Some(match command {
        "open" | "attach" | "detach" | "close" | "status" | "note" | "journal" | "help" => "session",
        "run" | "continue" | "stepi" | "finish" | "until" | "interrupt" | "wait" | "kill" | "output" => "running",
        "break" | "tbreak" | "delete" | "breaks" => "breakpoints",
        "watch" => "watch",
        "experiment" => "experiments",
        "bt" | "frame" | "regs" => "stack",
        "threads" => "threads",
        "args" | "locals" => "values",
        "print" => "expressions",
        "mem" => "memory",
        "find" => "find",
        "disas" | "info" => "code",
        "set" => "set",
        "call" => "call",
        "batch" => "batch",
        "more" => "output-budget",
        "modules" => "symbols",
        "viz" => "viewer",
        _ => return None,
    })
}

/// The topic named `name` (any case; `docs/cli/<name>.md` and `<name>.md` work too).
pub fn find_topic(name: &str) -> Option<&'static Topic> {
    let n = name.trim().to_ascii_lowercase();
    let n = n.strip_prefix("docs/").unwrap_or(&n);
    let n = n.strip_prefix("cli/").unwrap_or(n);
    let n = n.strip_suffix(".md").unwrap_or(n);
    TOPICS.iter().find(|t| t.name == n)
}

/// Levenshtein distance (short words only).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != b[j])).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Up to three topics or commands close to an unknown name, closest first.
pub fn close_matches(word: &str) -> Vec<&'static str> {
    let w = word.trim().to_ascii_lowercase();
    let mut cands: Vec<(usize, &'static str)> = Vec::new();
    let mut add = |name: &'static str, as_written: &str| {
        let d = distance(&w, as_written);
        let score = if w.len() >= 3 && as_written.starts_with(&w) {
            0
        } else if w.len() >= 3 && as_written.contains(&w) {
            1
        } else if d <= (w.len() / 3).max(1) {
            1 + d
        } else if as_written.len() >= 4 && w.starts_with(as_written) {
            // `watchpoints` -> `watch`
            2
        } else {
            return;
        };
        cands.push((score, name));
    };
    for t in TOPICS {
        add(t.name, t.name);
    }
    for c in cmdline::COMMANDS {
        add(c.name, c.name);
        for a in c.aliases {
            add(c.name, a);
        }
    }
    cands.sort();
    let mut out: Vec<&'static str> = Vec::new();
    for (_, n) in cands {
        if !out.contains(&n) && out.len() < 3 {
            out.push(n);
        }
    }
    out
}

fn topic_json(t: &Topic) -> Json {
    Json::obj().with("topic", t.name).with("summary", t.summary()).with("file", t.file())
}

/// The topic list that follows the quick reference in `ldb help`.
pub fn topic_lines() -> Vec<String> {
    let mut v = vec!["TOPICS  ldb help <topic> prints one (also docs/cli/<topic>.md); ldb help <command>: its syntax".to_string()];
    v.extend(TOPICS.iter().map(|t| format!("  {}: {}", t.name, t.summary())));
    v
}

pub fn cmd_help(a: &Args) -> CmdResult {
    let Some(word) = a.pos.first() else {
        // The quick reference and the topics, one item per line; JSON also lists every
        // command's syntax and every topic.
        let mut lines = QUICK_REFERENCE.lines();
        let head = lines.next().unwrap_or_default();
        let commands: Vec<Json> = cmdline::COMMANDS.iter().map(|c| Json::obj().with("command", c.name).with("usage", c.usage).with("help", c.help)).collect();
        let topics: Vec<Json> = TOPICS.iter().map(topic_json).collect();
        let mut d = Doc::new("help", head, Json::obj().with("commands", commands).with("count", cmdline::COMMANDS.len()).with("topics", topics)).key("lines");
        for l in lines.map(str::to_string).chain(std::iter::once(String::new())).chain(topic_lines()) {
            d.push(l.clone(), Json::Str(l));
        }
        d.whole = true;
        return Ok(d);
    };
    if let Some(t) = find_topic(word) {
        let mut lines = t.text.lines();
        let head = lines.next().unwrap_or_default();
        let mut j = topic_json(t).with("bytes", t.text.len());
        if let Some(spec) = cmdline::find(t.name) {
            j = j.with("usage", spec.usage);
        }
        let mut d = Doc::new("help", head, j).key("lines");
        for l in lines {
            d.push(l, Json::Str(l.to_string()));
        }
        d.whole = true;
        return Ok(d);
    }
    if let Some(spec) = cmdline::find(word) {
        let topic = topic_of(spec.name);
        let mut j = Json::obj().with("command", spec.name).with("usage", spec.usage).with("help", spec.help);
        if let Some(t) = topic {
            j = j.with("topic", t);
        }
        let mut d = Doc::new("help", format!("ldb {}: {}", spec.usage, spec.help), j);
        if !spec.aliases.is_empty() {
            d.note(format!("aliases: {}", spec.aliases.join(", ")));
        }
        d.note("global: --json, --budget N (tokens, default 1500), --session NAME".to_string());
        match topic {
            Some("session") if spec.name == "help" => d.note("details: ldb help session; the start page is docs/cli.md".to_string()),
            Some(t) => d.note(format!("details: ldb help {t} (docs/cli/{t}.md)")),
            None => {}
        }
        return Ok(d);
    }
    let close = close_matches(word);
    let fix = if close.is_empty() {
        "ldb help (lists every topic)".to_string()
    } else {
        let mut f: Vec<String> = close.iter().map(|n| format!("ldb help {n}")).collect();
        f.push("ldb help (every topic)".to_string());
        f.join(" | ")
    };
    Err(Failure::new("not-found", format!("no help topic or command {word:?}")).fix(fix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out;

    fn repo(path: &str) -> String {
        let p = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
    }

    fn render(r: &CmdResult, budget: usize) -> (String, u64) {
        let st = out::Status { text: "[no daemon: session default is not running]".into(), json: Json::obj() };
        let mut h = out::Handles::default();
        let text = out::render(r, &st, out::Format::Text, budget, &mut h);
        (text, h.cuts)
    }

    fn help(word: Option<&str>) -> CmdResult {
        let spec = cmdline::find("help").unwrap();
        let argv: Vec<String> = word.into_iter().map(str::to_string).collect();
        cmd_help(&cmdline::parse(spec, &argv).unwrap())
    }

    /// The topics are exactly the files of docs/cli/, and the embedded texts are those files.
    #[test]
    fn topics_are_the_files_of_docs_cli() {
        let dir = format!("{}/../../docs/cli", env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter_map(|n| n.strip_suffix(".md").map(str::to_string))
            .collect();
        files.sort();
        let mut names: Vec<String> = TOPICS.iter().map(|t| t.name.to_string()).collect();
        names.sort();
        assert_eq!(files, names, "docs/cli/*.md and help::TOPICS differ (add the file to TOPICS, or remove it)");
        names.dedup();
        assert_eq!(names.len(), TOPICS.len(), "a topic is listed twice");
        for t in TOPICS {
            assert_eq!(repo(&t.file()), t.text, "{}: the embedded text differs from the file", t.file());
            let first = t.text.lines().next().unwrap();
            assert!(first.starts_with(&format!("# {}: ", t.name)), "{}: the first line is `# {}: <summary>`, not {first:?}", t.file(), t.name);
            assert!(!t.summary().is_empty() && t.summary().len() <= 50, "{}: summary of {} bytes (at most 50)", t.name, t.summary().len());
            assert!(t.name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{}", t.name);
        }
    }

    /// Each topic fits one tool result, and `ldb help <topic>` prints it whole whatever the
    /// budget.
    #[test]
    fn topics_fit_one_tool_result_and_print_whole() {
        for t in TOPICS {
            assert!(t.text.len() <= MAX_TOPIC_BYTES, "{}: {} bytes (at most {MAX_TOPIC_BYTES})", t.file(), t.text.len());
            for budget in [1, out::DEFAULT_BUDGET] {
                let (text, cuts) = render(&help(Some(t.name)), budget);
                assert_eq!(cuts, 0, "{}: cut at budget {budget}", t.name);
                assert!(text.starts_with(t.text), "{}: not printed verbatim", t.name);
            }
        }
        assert_eq!(find_topic("Experiments").map(|t| t.name), Some("experiments"));
        assert_eq!(find_topic("docs/cli/watch.md").map(|t| t.name), Some("watch"));
    }

    /// The start page: small, opens with the quick reference, has the "how to work" section,
    /// and ends with the index of every topic (same order, same summaries, linked files).
    #[test]
    fn start_page_is_small_and_indexes_every_topic() {
        let doc = repo("docs/cli.md");
        assert!(doc.len() <= MAX_START_PAGE_BYTES, "docs/cli.md: {} bytes (at most {MAX_START_PAGE_BYTES})", doc.len());
        let a = doc.find("## Quick reference").expect("a quick reference section");
        assert!(!doc[..a].contains("\n## "), "the quick reference is the first section");
        assert!(doc[a..].contains(&format!("```text\n{QUICK_REFERENCE}```")), "docs/cli.md and quickref.txt differ");
        let how = doc.find("## How to work").expect("a how-to-work section");
        let idx = doc.find("## Topics").expect("a topic index");
        assert!(a < how && how < idx);
        let mut at = idx;
        for t in TOPICS {
            let row = format!("| [`{}`](cli/{}.md) | {} |", t.name, t.name, t.summary());
            let p = doc[at..].find(&row).unwrap_or_else(|| panic!("docs/cli.md: no index row (in order) {row:?}"));
            at += p + row.len();
        }
        // The how-to-work section names the strategies it is there for.
        let section = &doc[how..idx];
        for w in ["ldb batch", "ldb experiment", "ldb watch", "ldb find", "ldb set", "ldb call", "MODIFIED", "--deadline"] {
            assert!(section.contains(w), "how to work: no {w:?}");
        }
    }

    /// `ldb help`: the quick reference, then every topic, within the default budget; the
    /// quick reference names only real commands.
    #[test]
    fn help_is_the_quick_reference_and_the_topics() {
        let (text, cuts) = render(&help(None), out::DEFAULT_BUDGET);
        assert!(text.starts_with(QUICK_REFERENCE), "{text}");
        assert_eq!(cuts, 0);
        let t = out::tokens(text.len());
        assert!(t <= out::DEFAULT_BUDGET, "ldb help: {t} tokens (bytes/3), more than the default budget");
        for tp in TOPICS {
            assert!(text.contains(&format!("\n  {}: {}\n", tp.name, tp.summary())), "ldb help does not list {}", tp.name);
        }
        for w in QUICK_REFERENCE.split("ldb ").skip(1) {
            let word: String = w.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '_').collect();
            if word.is_empty() || word == "quick" {
                continue;
            }
            assert!(cmdline::find(&word).is_some(), "the quick reference names an unknown command {word:?}");
        }
    }

    /// Every command has a topic that documents it with its aliases, every flag is in the
    /// manual, and every `ldb help <word>` of the manual names a topic or a command.
    #[test]
    fn the_manual_covers_every_command_and_its_cross_references_resolve() {
        let start = repo("docs/cli.md");
        let all: String = std::iter::once(start.as_str()).chain(TOPICS.iter().map(|t| t.text)).collect::<Vec<_>>().join("\n");
        for c in cmdline::COMMANDS {
            let t = topic_of(c.name).unwrap_or_else(|| panic!("command {} has no topic", c.name));
            let text = find_topic(t).unwrap_or_else(|| panic!("topic {t} of {} does not exist", c.name)).text;
            assert!(text.contains(&format!("`{}", c.name)), "topic {t} does not document `{}`", c.name);
            if !c.aliases.is_empty() {
                let list = format!("({})", c.aliases.join(", "));
                assert!(text.contains(&list), "topic {t} does not give the aliases of {}: {list}", c.name);
            }
            for (f, _) in c.flags {
                assert!(all.contains(&format!("--{f}")), "the manual never mentions --{f} (of {})", c.name);
            }
        }
        for (i, w) in all.split("ldb help ").enumerate().skip(1) {
            let word: String = w.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '/').collect();
            if word.is_empty() || w.starts_with('<') {
                continue;
            }
            assert!(find_topic(&word).is_some() || cmdline::find(&word).is_some(), "`ldb help {word}` (reference {i}) names no topic or command");
        }
    }

    /// `ldb help <command>` keeps giving the syntax, and names the topic; an unknown name
    /// is an error whose fix names the closest topics.
    #[test]
    fn help_for_commands_and_unknown_names() {
        let d = help(Some("bt")).unwrap();
        assert!(d.head_text.starts_with("ldb bt [--thread tN]"), "{}", d.head_text);
        assert!(d.notes.iter().any(|n| n == "details: ldb help stack (docs/cli/stack.md)"), "{:?}", d.notes);
        let d = help(Some("print/x")).unwrap();
        assert!(d.head_text.starts_with("ldb print"));
        // A topic that is also a command prints the topic.
        let d = help(Some("watch")).unwrap();
        assert!(d.head_text.starts_with("# watch: "), "{}", d.head_text);
        for (typo, want) in [("experimnts", "experiments"), ("breakpoint", "breakpoints"), ("budget", "output-budget"), ("jsn", "json"), ("expression", "expressions"), ("watchpoints", "watch")] {
            let f = help(Some(typo)).unwrap_err();
            assert_eq!(f.code, "not-found");
            let fix = f.fix.unwrap();
            assert!(fix.starts_with(&format!("ldb help {want}")), "{typo}: {fix}");
            assert!(fix.ends_with("ldb help (every topic)"), "{fix}");
        }
        let f = help(Some("zzzzzzzz")).unwrap_err();
        assert_eq!(f.fix.as_deref(), Some("ldb help (lists every topic)"));
    }
}
