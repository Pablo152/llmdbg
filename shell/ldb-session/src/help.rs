//! The operator's manual inside the binary: `ldb help` (the quick reference and the list of
//! topics), `ldb help <command>` (its syntax and an example, about 100 tokens; `--full`: the
//! topic that explains it) and `ldb help <topic>` (the topic's essentials, the part above its
//! `## Reference` heading; `--full`: the whole topic).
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

    /// The essentials: the text above the `## Reference` heading (the whole text when there
    /// is none), and the number of lines of reference left out.
    pub fn essentials(&self) -> (&'static str, usize) {
        match self.text.find(REFERENCE_MARK) {
            Some(i) => (&self.text[..i + 1], self.text[i + 1..].lines().count()),
            None => (self.text, 0),
        }
    }
}

/// The heading that ends a topic's essentials: `ldb help <topic>` stops there.
pub const REFERENCE_MARK: &str = "\n## Reference\n";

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

/// Examples for `ldb help <command>`: what an operator would type, one or two per command
/// (commands without arguments or options need none). A test parses each one.
pub const EXAMPLES: &[(&str, &[&str])] = &[
    ("open", &["ldb open ./prog -- arg1 arg2"]),
    ("attach", &["ldb attach 4242"]),
    ("run", &["ldb run --deadline 20", "ldb run --restart"]),
    ("continue", &["ldb continue --deadline 10", "ldb continue --signal none"]),
    ("stepi", &["ldb stepi 3 --thread t2"]),
    ("finish", &["ldb finish --frame f1"]),
    ("until", &["ldb until prog.c:40"]),
    ("wait", &["ldb wait --deadline 60"]),
    ("break", &["ldb break prog.c:29", "ldb break '*0x401136'"]),
    ("tbreak", &["ldb tbreak main"]),
    ("delete", &["ldb delete b1 w1"]),
    ("watch", &["ldb watch 'p->refs'", "ldb watch '*(int *)0x403130' --access"]),
    ("call", &["ldb call 'check(tbl, 3)'"]),
    ("set", &["ldb set 'depth = 5'", "ldb set 'p->len = 0' --frame f1"]),
    ("find", &["ldb find 0x5eed1234 in libstats.so", "ldb find '\"order 17\"' in [heap]"]),
    ("bt", &["ldb bt --thread t2"]),
    ("frame", &["ldb frame f1", "ldb frame t2.f3"]),
    ("regs", &["ldb regs --frame f1"]),
    ("mem", &["ldb mem '$rsp' 64"]),
    ("info", &["ldb info '$pc'", "ldb info 0x401136"]),
    ("disas", &["ldb disas", "ldb disas walk 40"]),
    ("output", &["ldb output --tail 20"]),
    ("args", &["ldb args --frame f1"]),
    ("locals", &["ldb locals --frame f1"]),
    ("print", &["ldb print 'items[i]->next->key' --frame f1", "ldb print/x flags"]),
    ("experiment", &["ldb experiment 'probe parse; if len > 64; capture buf, len; backtrace 4; stop after 1 hits'", "ldb experiment show x1.23"]),
    ("more", &["ldb more h3"]),
    ("note", &["ldb note \"walk() gets it=0x18 from main: the list head is never set\""]),
    ("journal", &["ldb journal --prev"]),
    ("help", &["ldb help experiment", "ldb help watch --full"]),
    ("batch", &["ldb batch 'tbreak main' 'run --deadline 20' 'print argc'"]),
    ("viz", &["ldb viz --port 7319"]),
];

/// The examples of a command (by its canonical name).
pub fn examples_of(command: &str) -> &'static [&'static str] {
    EXAMPLES.iter().find(|(c, _)| *c == command).map(|(_, e)| *e).unwrap_or(&[])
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
    let mut v = vec!["TOPICS  ldb help <topic>: essentials (--full: all; docs/cli/<topic>.md); ldb help <command>: syntax".to_string()];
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
    // A command's own name gives the command (`watch`, `print/x`), even where a topic has
    // that name; `--full` gives its topic instead. A topic name gives the topic, also where
    // it is a command's alias (`breakpoints`).
    let topic = find_topic(word);
    let spec = cmdline::find(word).filter(|c| topic.is_none() || word.split('/').next() == Some(c.name));
    let full = a.has("full");
    if let Some(spec) = spec.filter(|_| !full) {
        let topic = topic_of(spec.name);
        let examples = examples_of(spec.name);
        let mut j = Json::obj().with("command", spec.name).with("usage", spec.usage).with("help", spec.help);
        j = j.with("examples", examples.to_vec());
        if let Some(t) = topic {
            j = j.with("topic", t);
        }
        let mut d = Doc::new("help", format!("ldb {}: {}", spec.usage, spec.help), j);
        for e in examples {
            d.note(format!("example: {e}"));
        }
        if !spec.aliases.is_empty() {
            d.note(format!("aliases: {}", spec.aliases.join(", ")));
        }
        d.note("global: --json, --budget N (tokens, default 1500), --session NAME".to_string());
        match topic {
            Some("session") if spec.name == "help" => d.note("details: ldb help session; the start page is docs/cli.md".to_string()),
            Some(t) if find_topic(spec.name).is_some() => d.note(format!("details: ldb help {} --full (docs/cli/{t}.md)", spec.name)),
            Some(t) => d.note(format!("details: ldb help {t} (docs/cli/{t}.md)")),
            None => {}
        }
        return Ok(d);
    }
    if let Some(t) = topic.or_else(|| spec.and_then(|c| topic_of(c.name)).and_then(find_topic)) {
        // The essentials, then one line naming what was left out; --full: the whole topic.
        let (text, left) = if full { (t.text, 0) } else { t.essentials() };
        let mut lines = text.lines();
        let head = lines.next().unwrap_or_default();
        let mut j = topic_json(t).with("bytes", t.text.len()).with("full", left == 0).with("reference_lines", left);
        if let Some(spec) = cmdline::find(t.name) {
            j = j.with("usage", spec.usage);
        }
        let mut d = Doc::new("help", head, j).key("lines");
        for l in lines {
            d.push(l, Json::Str(l.to_string()));
        }
        if left > 0 {
            let l = format!("({left} more lines of reference: ldb help {} --full)", t.name);
            d.push(l.clone(), Json::Str(l));
        }
        d.whole = true;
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
        help_argv(word.as_slice())
    }

    fn help_argv(argv: &[&str]) -> CmdResult {
        let spec = cmdline::find("help").unwrap();
        let argv: Vec<String> = argv.iter().map(|w| w.to_string()).collect();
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

    /// Each topic fits one tool result. `ldb help <topic> --full` prints it whole whatever
    /// the budget; `ldb help <topic>` prints its essentials (the part above `## Reference`,
    /// or all of a topic without one) verbatim, then one line naming the reference left out
    /// (unless a command has the topic's name: then it is the command's help).
    #[test]
    fn topics_fit_one_tool_result_and_print_whole() {
        for t in TOPICS {
            assert!(t.text.len() <= MAX_TOPIC_BYTES, "{}: {} bytes (at most {MAX_TOPIC_BYTES})", t.file(), t.text.len());
            assert!(t.text.matches(REFERENCE_MARK).count() <= 1, "{}: more than one `## Reference`", t.file());
            let (ess, left) = t.essentials();
            let command = cmdline::COMMANDS.iter().any(|c| c.name == t.name);
            for budget in [1, out::DEFAULT_BUDGET] {
                let (text, cuts) = render(&help_argv(&[t.name, "--full"]), budget);
                assert_eq!(cuts, 0, "{}: cut at budget {budget}", t.name);
                assert!(text.starts_with(t.text), "{}: --full does not print it verbatim", t.name);
                assert!(!text[t.text.len()..].contains("more lines of reference"), "{}", t.name);
                let (text, cuts) = render(&help(Some(t.name)), budget);
                assert_eq!(cuts, 0, "{}: cut at budget {budget}", t.name);
                if command {
                    assert!(text.starts_with(&format!("ldb {} ", t.name)) || text.starts_with(&format!("ldb {}:", t.name)), "{}: {text}", t.name);
                    continue;
                }
                assert!(text.starts_with(ess), "{}: essentials not printed verbatim", t.name);
                let line = format!("\n({left} more lines of reference: ldb help {} --full)\n", t.name);
                assert_eq!(text.contains(&line), left > 0, "{}: {line:?}\n{text}", t.name);
                if left == 0 {
                    assert!(text.starts_with(t.text), "{}: a topic without `## Reference` prints whole", t.name);
                }
            }
        }
        // The split topics' essentials are well under a topic.
        let exp = find_topic("experiments").unwrap();
        let (ess, left) = exp.essentials();
        assert!(left > 0 && out::tokens(ess.len()) <= 1500, "experiments essentials: {} tokens", out::tokens(ess.len()));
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

    /// Every command that takes arguments or options has an example; each example is that
    /// command, parses, and `ldb help <command>` stays a short answer (about 100 tokens).
    #[test]
    fn every_command_has_a_valid_example_and_a_short_help() {
        for (name, _) in EXAMPLES {
            assert!(cmdline::COMMANDS.iter().any(|c| c.name == *name), "help::EXAMPLES names an unknown command {name:?}");
        }
        for c in cmdline::COMMANDS {
            let ex = examples_of(c.name);
            if (c.max_pos > 0 || !c.flags.is_empty()) && ex.is_empty() {
                panic!("command {} has no example: add (\"{}\", &[\"ldb {} ...\"]) to help::EXAMPLES", c.name, c.name, c.name);
            }
            for e in ex {
                let lines = crate::batch::split(e).unwrap_or_else(|m| panic!("{e}: {m}"));
                assert_eq!(lines.len(), 1, "{e}: one command");
                let argv = &lines[0].argv;
                assert!(e.starts_with("ldb "), "{e}");
                let spec = cmdline::find(&argv[0]).unwrap_or_else(|| panic!("{e}: unknown command"));
                assert_eq!(spec.name, c.name, "{e}: an example of {}", c.name);
                if let Err(f) = cmdline::parse(spec, &argv[1..]) {
                    panic!("{e}: {}", f.message);
                }
            }
            let (text, cuts) = render(&help(Some(c.name)), out::DEFAULT_BUDGET);
            assert_eq!(cuts, 0);
            let t = out::tokens(text.len());
            assert!(t <= 250, "ldb help {}: {t} tokens\n{text}", c.name);
        }
    }

    /// `ldb help <command>` gives the syntax and an example, and names the topic (`--full`
    /// prints it); an unknown name is an error whose fix names the closest topics.
    #[test]
    fn help_for_commands_and_unknown_names() {
        let d = help(Some("bt")).unwrap();
        assert!(d.head_text.starts_with("ldb bt [--thread tN]"), "{}", d.head_text);
        assert!(d.notes.iter().any(|n| n == "example: ldb bt --thread t2"), "{:?}", d.notes);
        assert!(d.notes.iter().any(|n| n == "details: ldb help stack (docs/cli/stack.md)"), "{:?}", d.notes);
        let d = help(Some("print/x")).unwrap();
        assert!(d.head_text.starts_with("ldb print"));
        let d = help_argv(&["bt", "--full"]).unwrap();
        assert!(d.head_text.starts_with("# stack: "), "{}", d.head_text);
        // A command's own name gives the command even where a topic has that name; --full
        // gives the topic.
        let d = help(Some("watch")).unwrap();
        assert!(d.head_text.starts_with("ldb watch <expr>"), "{}", d.head_text);
        assert!(d.notes.iter().any(|n| n == "details: ldb help watch --full (docs/cli/watch.md)"), "{:?}", d.notes);
        let d = help_argv(&["watch", "--full"]).unwrap();
        assert!(d.head_text.starts_with("# watch: "), "{}", d.head_text);
        let d = help_argv(&["--full", "threads"]).unwrap();
        assert!(d.head_text.starts_with("# threads: "), "{}", d.head_text);
        // A topic that is a command's alias (`breaks`) prints the topic.
        let d = help(Some("breakpoints")).unwrap();
        assert!(d.head_text.starts_with("# breakpoints: "), "{}", d.head_text);
        let d = help_argv(&["experiments", "--full"]).unwrap();
        assert!(d.head_text.starts_with("# experiments: "), "{}", d.head_text);
        assert!(d.items.len() + 1 == find_topic("experiments").unwrap().text.lines().count(), "--full: every line");
        let d = help(Some("Experiments")).unwrap();
        let last = &d.items.last().unwrap().text;
        assert!(last.ends_with("more lines of reference: ldb help experiments --full)"), "{last}");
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
