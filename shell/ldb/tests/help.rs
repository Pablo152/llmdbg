//! The manual end to end: `ldb help`, `ldb help <topic>` and `ldb help <command>`, answered
//! from the binary without a daemon and by a running daemon, in text, JSON and a batch.
//! (The sizes and the agreement of docs/cli.md, docs/cli/ and the embedded texts are unit
//! tests of `ldb_session::help`.)

mod common;

use common::*;

fn doc(path: &str) -> String {
    let p = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

#[test]
fn help_topics_end_to_end() {
    with_timeout(120, || {
        let l = Ldb::new("help");
        // No daemon: the client answers from the manual it carries.
        let o = l.ok(&["help"]);
        assert!(o.text.starts_with("ldb quick reference"), "{}", o.text);
        assert!(o.has("\n  experiments: probes") && o.has("\n  limits: "), "{}", o.text);
        assert!(o.status_line().starts_with("[no daemon"), "{}", o.text);
        // A topic: its essentials (above `## Reference`) and a line counting the rest;
        // --full: all of it.
        let topic = doc("docs/cli/experiments.md");
        let cut = topic.find("\n## Reference\n").expect("experiments has a reference part");
        let o = l.ok(&["help", "experiments"]);
        assert!(o.text.starts_with(&topic[..cut + 1]) && !o.has("\n## Reference\n"), "{}", o.text);
        let left = topic[cut + 1..].lines().count();
        assert!(o.has(&format!("\n({left} more lines of reference: ldb help experiments --full)\n")), "{}", o.text);
        let o = l.ok(&["--budget", "50", "help", "experiments", "--full"]);
        assert!(o.text.starts_with(&topic) && !o.has("more lines of reference"), "{}", o.text);
        // A topic without `## Reference`: whole, whatever the budget.
        let stack = doc("docs/cli/stack.md");
        let o = l.ok(&["--budget", "50", "help", "stack"]);
        assert!(o.text.starts_with(&stack) && !o.has(" more lines not shown"), "{}", o.text);
        // A command: its syntax, an example and its topic; --full prints the topic.
        let o = l.ok(&["help", "until"]);
        assert!(o.has("ldb until <location>") && o.has("example: ldb until prog.c:40") && o.has("details: ldb help running"), "{}", o.text);
        let o = l.ok(&["help", "until", "--full"]);
        assert!(o.text.starts_with(&doc("docs/cli/running.md")), "{}", o.text);
        // Unknown: an error whose fix names the closest topics.
        let e = l.run(&["help", "watchpoints"]);
        assert_eq!(e.code, 1, "{}", e.text);
        assert!(e.has("error: no help topic or command \"watchpoints\"") && e.has("fix: ldb help watch"), "{}", e.text);
        let e = l.run(&["help", "watch", "points"]);
        assert_eq!(e.code, 1, "{}", e.text);
        assert!(e.has("error: ") && e.has("fix: "), "{}", e.text);
        assert!(l.daemon_pid().is_none(), "help started a daemon");

        // A daemon answers the same.
        l.ok(&["breaks"]);
        assert!(l.daemon_pid().is_some());
        // A command with a topic of the same name: the command, or with --full the topic.
        let o = l.ok(&["help", "watch"]);
        assert!(o.text.starts_with("ldb watch <expr>") && o.has("details: ldb help watch --full"), "{}", o.text);
        let o = l.ok(&["help", "watch", "--full"]);
        assert!(o.text.starts_with(&doc("docs/cli/watch.md")), "{}", o.text);
        assert!(!o.status_line().starts_with("[no daemon"), "{}", o.text);
        let (code, j) = l.json(&["help", "call"]);
        assert_eq!(code, 0);
        let head = j.get("head").unwrap();
        assert_eq!(head.get("command").and_then(|t| t.as_str()), Some("call"));
        assert!(head.get("examples").unwrap().as_arr().is_some_and(|e| !e.is_empty()), "{head:?}");
        let (code, j) = l.json(&["help", "call", "--full"]);
        assert_eq!(code, 0);
        let head = j.get("head").unwrap();
        assert_eq!(head.get("topic").and_then(|t| t.as_str()), Some("call"));
        assert_eq!(head.get("file").and_then(|t| t.as_str()), Some("docs/cli/call.md"));
        let lines = j.get("lines").unwrap().as_arr().unwrap();
        assert_eq!(lines.len() + 1, doc("docs/cli/call.md").lines().count());
        let (_, j) = l.json(&["help"]);
        let topics = j.get("head").unwrap().get("topics").unwrap().as_arr().unwrap();
        assert!(topics.iter().any(|t| t.get("topic").and_then(|x| x.as_str()) == Some("find")));
        // In a batch too.
        let o = l.ok(&["batch", "help find --full", "help set"]);
        assert!(o.has(">>> ldb help find --full\n# find: ") && o.has(">>> ldb help set\nldb set <lvalue>"), "{}", o.text);
        l.ok(&["close"]);
    });
}
