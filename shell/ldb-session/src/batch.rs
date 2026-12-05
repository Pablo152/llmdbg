//! `ldb batch`: several ldb commands in one client call, so that an operator pays one
//! tool call (and one re-sent context) for a sequence it already knows: `break`, `run`,
//! `bt`, `print`, ... (gdb's `-batch -ex ... -ex ...`).
//!
//! - The commands come from stdin (a heredoc), from `-f FILE`, or as arguments (one
//!   command each). The text is split as a shell would: words, '...' and "..." quotes
//!   (which may span lines), `\` escapes, `#` comments; commands end at a newline, `;`
//!   or `&&` outside quotes; a leading `ldb` is dropped. Every command is checked (name,
//!   options, argument count) before the first one runs: a mistake runs nothing.
//! - The client sends each command to the daemon as its own request, so each is
//!   journalled and published to the viewer as if typed alone, and each runs against
//!   the state the previous ones left (a `continue` that stops at a breakpoint is
//!   reported, and the next command sees that stop).
//! - Each answer follows a `>>> ldb <command>` line. Status lines are printed when the
//!   state changed and once at the end (the last line is always the status).
//! - It stops at the first error (exit code 1) unless `--keep-going`; a daemon or
//!   protocol failure always stops it (exit code 2).
//! - One `--budget` for the whole batch (default 1,500 tokens per command, at most
//!   6,000 in all), shared out as the commands run: each gets an equal part of what is
//!   left, so a huge answer is cut (with its `ldb more` handle) instead of starving the
//!   commands after it. A command may set its own `--budget N` (it counts against the
//!   total).

use crate::client;
use crate::cmdline;
use crate::json::Json;
use crate::out::{self, Failure, Format};
use crate::paths::SessionPaths;
use crate::proto::{Request, EXIT_ERROR, EXIT_OK, EXIT_PROTOCOL};
use std::io::{IsTerminal, Read, Write};

/// Default budget of a batch: per command, and at most in all.
pub const PER_COMMAND: usize = out::DEFAULT_BUDGET;
pub const MAX_DEFAULT: usize = 6000;
/// The least a command is given, whatever is left.
pub const MIN_SHARE: usize = 100;
/// Commands in one batch, at most.
pub const MAX_COMMANDS: usize = 200;

/// One command of a batch.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Line number in the script (1-based) where it starts.
    pub line: usize,
    pub argv: Vec<String>,
    /// As written (one line, clipped), for the `>>>` header.
    pub text: String,
}

/// Splits a script into commands (see the module documentation).
pub fn split(script: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut line = 1usize;
    let mut start_line = 1usize;
    let mut start_byte = 0usize;
    // Where a comment started on the current command's last line (not part of its text).
    let mut cmt: Option<usize> = None;
    let chars: Vec<(usize, char)> = script.char_indices().collect();
    let mut i = 0;
    let finish = |words: &mut Vec<String>, out: &mut Vec<Line>, start_line: usize, text: &str| {
        let mut w = std::mem::take(words);
        if w.first().map(String::as_str) == Some("ldb") {
            w.remove(0);
        }
        if !w.is_empty() {
            let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let t = t.strip_prefix("ldb ").unwrap_or(&t).to_string();
            let t = if t.chars().count() > 160 { format!("{}...", t.chars().take(160).collect::<String>()) } else { t };
            out.push(Line { line: start_line, argv: w, text: t });
        }
    };
    while i < chars.len() {
        let (pos, c) = chars[i];
        match c {
            '\'' => {
                let open = line;
                in_word = true;
                i += 1;
                loop {
                    let Some(&(_, d)) = chars.get(i) else { return Err(format!("line {open}: a single quote is not closed")) };
                    i += 1;
                    if d == '\'' {
                        break;
                    }
                    if d == '\n' {
                        line += 1;
                    }
                    cur.push(d);
                }
                continue;
            }
            '"' => {
                let open = line;
                in_word = true;
                i += 1;
                loop {
                    let Some(&(_, d)) = chars.get(i) else { return Err(format!("line {open}: a double quote is not closed")) };
                    i += 1;
                    match d {
                        '"' => break,
                        '\\' => match chars.get(i).map(|x| x.1) {
                            Some(e @ ('"' | '\\' | '$' | '`')) => {
                                cur.push(e);
                                i += 1;
                            }
                            Some('\n') => {
                                line += 1;
                                i += 1;
                            }
                            _ => cur.push('\\'),
                        },
                        '\n' => {
                            line += 1;
                            cur.push('\n');
                        }
                        d => cur.push(d),
                    }
                }
                continue;
            }
            '\\' => {
                match chars.get(i + 1).map(|x| x.1) {
                    Some('\n') => line += 1,
                    Some(e) => {
                        cur.push(e);
                        in_word = true;
                    }
                    None => {}
                }
                i += 2;
                continue;
            }
            '#' if !in_word => {
                cmt.get_or_insert(pos);
                while i < chars.len() && chars[i].1 != '\n' {
                    i += 1;
                }
                continue;
            }
            ' ' | '\t' | '\r' => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            '\n' | ';' => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
                finish(&mut words, &mut out, start_line, &script[start_byte..cmt.take().unwrap_or(pos).max(start_byte)]);
                if c == '\n' {
                    line += 1;
                }
                start_line = line;
                start_byte = pos + 1;
            }
            '&' if chars.get(i + 1).map(|x| x.1) == Some('&') => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
                finish(&mut words, &mut out, start_line, &script[start_byte..pos]);
                cmt = None;
                start_line = line;
                start_byte = pos + 2;
                i += 2;
                continue;
            }
            c => {
                cur.push(c);
                in_word = true;
            }
        }
        i += 1;
    }
    if in_word {
        words.push(cur);
    }
    let end = cmt.unwrap_or(script.len()).max(start_byte.min(script.len()));
    finish(&mut words, &mut out, start_line, &script[start_byte.min(script.len())..end]);
    Ok(out)
}

/// The budget of the next command: an equal part of what is left, at least `MIN_SHARE`.
pub fn share(total: usize, used: usize, left: usize) -> usize {
    (total.saturating_sub(used) / left.max(1)).max(MIN_SHARE)
}

/// The status line of an answer (its last line), and the answer without it.
fn split_status(body: &str) -> (&str, &str) {
    let t = body.trim_end_matches('\n');
    match t.rfind('\n') {
        Some(i) if t[i + 1..].starts_with('[') => (&body[..i + 1], &t[i + 1..]),
        None if t.starts_with('[') => ("", t),
        _ => (body, ""),
    }
}

struct Opts {
    file: Option<String>,
    keep_going: bool,
    cmds: Vec<String>,
}

fn options(argv: &[String]) -> Result<Opts, String> {
    let mut o = Opts { file: None, keep_going: false, cmds: Vec::new() };
    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "-f" | "--file" => {
                i += 1;
                o.file = Some(argv.get(i).cloned().ok_or("-f needs a file name")?);
            }
            x if x.starts_with("--file=") => o.file = Some(x["--file=".len()..].to_string()),
            "-k" | "--keep-going" => o.keep_going = true,
            x if x.starts_with("--") && x.len() > 2 => return Err(format!("unknown option {x} for batch (options: -f FILE, --keep-going; global: --budget N, --json, --session NAME)")),
            x => o.cmds.push(x.to_string()),
        }
        i += 1;
    }
    Ok(o)
}

/// Checks every command before any runs.
fn check(lines: &[Line]) -> Result<(), String> {
    if lines.is_empty() {
        return Err("the batch has no commands".into());
    }
    if lines.len() > MAX_COMMANDS {
        return Err(format!("{} commands: a batch takes at most {MAX_COMMANDS}", lines.len()));
    }
    for l in lines {
        let (g, rest) = cmdline::split_globals(&l.argv).map_err(|e| format!("line {} ({}): {e}", l.line, l.text))?;
        if g.json || g.session.is_some() {
            return Err(format!("line {} ({}): --json and --session apply to the whole batch: put them on `ldb batch`", l.line, l.text));
        }
        let Some(name) = rest.first() else { return Err(format!("line {}: no command", l.line)) };
        let spec = cmdline::find(name).ok_or_else(|| format!("line {} ({}): unknown command {name:?}", l.line, l.text))?;
        if matches!(spec.name, "batch" | "viz") {
            return Err(format!("line {} ({}): `{}` cannot run inside a batch", l.line, l.text, spec.name));
        }
        cmdline::parse(spec, &rest[1..]).map_err(|f| format!("line {} ({}): {}", l.line, l.text, f.message))?;
    }
    Ok(())
}

/// `ldb batch`: runs the commands; returns the exit code.
pub fn main(paths: &SessionPaths, session: &str, fmt: Format, budget: Option<usize>, req: &Request) -> i32 {
    let _ = session;
    let fail = |m: String| -> i32 {
        let st = out::Status { text: "[batch: nothing was run]".into(), json: Json::obj().with("state", "batch-not-run") };
        let f = Failure::new("usage", m).fix("one command per line on stdin (ldb batch <<'EOF' ... EOF), or one per argument: ldb batch 'break walk' 'run' 'bt'");
        print!("{}", out::render(&Err(f), &st, fmt, out::DEFAULT_BUDGET, &mut out::Handles::default()));
        EXIT_ERROR
    };
    let o = match options(&req.argv) {
        Ok(o) => o,
        Err(e) => return fail(e),
    };
    let script = if let Some(f) = &o.file {
        let p = std::path::Path::new(&req.cwd).join(f);
        match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) => return fail(format!("cannot read {}: {e}", p.display())),
        }
    } else if !o.cmds.is_empty() {
        o.cmds.join("\n")
    } else if std::io::stdin().is_terminal() {
        return fail("batch reads commands from stdin (a heredoc), from -f FILE, or from its arguments".into());
    } else {
        let mut t = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut t) {
            return fail(format!("cannot read stdin: {e}"));
        }
        t
    };
    let lines = match split(&script).and_then(|l| check(&l).map(|_| l)) {
        Ok(l) => l,
        Err(e) => return fail(format!("{e}; nothing was run")),
    };
    let n = lines.len();
    let total = budget.unwrap_or((PER_COMMAND * n).min(MAX_DEFAULT));
    let mut used = 0usize;
    let mut code = EXIT_OK;
    let mut results: Vec<Json> = Vec::new();
    let mut last_status = String::new();
    let mut last_status_json = Json::Null;
    let mut printed_status_last = false;
    let mut stopped_at: Option<usize> = None;
    let stdout = std::io::stdout();
    for (i, l) in lines.iter().enumerate() {
        let Ok((g, rest)) = cmdline::split_globals(&l.argv) else { continue };
        let b = g.budget.unwrap_or_else(|| share(total, used, n - i));
        let r = Request { argv: rest, format: fmt, budget: b, cwd: req.cwd.clone(), env: req.env.clone(), client: req.client };
        let (c, body) = client::send(paths, session, &r);
        used += out::tokens(body.len());
        if fmt == Format::Json {
            let answer = Json::parse(body.trim()).unwrap_or(Json::Str(body.clone()));
            if let Some(st) = answer.get("status") {
                last_status_json = st.clone();
            }
            results.push(Json::obj().with("command", l.text.as_str()).with("line", l.line).with("exit", c).with("budget", b).with("answer", answer));
        } else {
            let (main, status) = split_status(&body);
            let mut w = stdout.lock();
            let _ = writeln!(w, ">>> ldb {}", l.text);
            let _ = w.write_all(main.as_bytes());
            printed_status_last = false;
            if !status.is_empty() && status != last_status {
                let _ = writeln!(w, "{status}");
                printed_status_last = true;
            }
            if !status.is_empty() {
                last_status = status.to_string();
            }
            let _ = w.flush();
        }
        if c == EXIT_PROTOCOL {
            code = EXIT_PROTOCOL;
            stopped_at = Some(i);
            break;
        }
        if c != EXIT_OK {
            code = EXIT_ERROR;
            if !o.keep_going {
                stopped_at = Some(i);
                break;
            }
        }
    }
    let ran = stopped_at.map(|k| k + 1).unwrap_or(n);
    if fmt == Format::Json {
        let mut head = Json::obj().with("commands", n).with("ran", ran).with("budget", total).with("tokens", used);
        head.set("stopped_at", Json::from(stopped_at.map(|k| (k + 1) as u64)));
        let j = Json::obj().with("ok", code == EXIT_OK).with("cmd", "batch").with("head", head).with("results", results).with("status", last_status_json);
        println!("{j}");
        return code;
    }
    let mut w = stdout.lock();
    if let Some(k) = stopped_at.filter(|k| k + 1 < n) {
        let rest: Vec<String> = lines[k + 1..].iter().take(6).map(|l| format!("ldb {}", l.text)).collect();
        let more = if n - k - 1 > 6 { format!(" and {} more", n - k - 7) } else { String::new() };
        let why = if code == EXIT_PROTOCOL { "the daemon could not be reached" } else { "error above; --keep-going runs the rest" };
        let _ = writeln!(w, ">>> batch stopped at command {} of {n} ({why}); not run: {}{more}", k + 1, rest.join("; "));
        printed_status_last = false;
    }
    if !printed_status_last && !last_status.is_empty() {
        let _ = writeln!(w, "{last_status}");
    }
    let _ = w.flush();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argvs(s: &str) -> Vec<Vec<String>> {
        split(s).unwrap().into_iter().map(|l| l.argv).collect()
    }

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn scripts_split_like_a_shell() {
        assert_eq!(argvs("break walk\nrun --deadline 5\n\n# a comment\nldb print 'it->key'\n"), vec![v(&["break", "walk"]), v(&["run", "--deadline", "5"]), v(&["print", "it->key"])]);
        assert_eq!(argvs("bt; regs && print \"a b\""), vec![v(&["bt"]), v(&["regs"]), v(&["print", "a b"])]);
        assert_eq!(argvs("experiment 'probe walk\ncapture n; stop after 3 hits'\nbt"), vec![v(&["experiment", "probe walk\ncapture n; stop after 3 hits"]), v(&["bt"])]);
        assert_eq!(argvs("print a\\ b \"x\\\"y\" $rsp"), vec![v(&["print", "a b", "x\"y", "$rsp"])]);
        assert_eq!(argvs("mem '$rsp' \\\n 64"), vec![v(&["mem", "$rsp", "64"])]);
        assert_eq!(argvs("note bug #3 # comment"), vec![v(&["note", "bug"])]);
        assert_eq!(argvs("print ''"), vec![v(&["print", ""])]);
        let l = split("bt\n\nprint x\n").unwrap();
        assert_eq!((l[0].line, l[1].line), (1, 3));
        assert_eq!(l[1].text, "print x");
        assert_eq!(split("print x  # why\nbt # end").unwrap().iter().map(|l| l.text.clone()).collect::<Vec<_>>(), ["print x", "bt"]);
        assert!(split("print 'oops").unwrap_err().contains("line 1"));
        assert!(split("bt\nprint \"oops").unwrap_err().contains("line 2"));
    }

    #[test]
    fn checks_run_before_anything() {
        assert!(check(&split("bt\nfrobnicate").unwrap()).unwrap_err().contains("line 2"));
        assert!(check(&split("bt --bogus").unwrap()).unwrap_err().contains("unknown option"));
        assert!(check(&split("batch bt").unwrap()).is_err());
        assert!(check(&split("bt --json").unwrap()).is_err());
        assert!(check(&split("print x --budget 300\nbt").unwrap()).is_ok());
        assert!(check(&[]).is_err());
    }

    #[test]
    fn budget_shares() {
        assert_eq!(share(6000, 0, 4), 1500);
        assert_eq!(share(6000, 100, 3), 1966);
        assert_eq!(share(600, 600, 2), MIN_SHARE);
        assert_eq!(split_status("a\nb\n[stopped e1]\n"), ("a\nb\n", "[stopped e1]"));
        assert_eq!(split_status("[stopped e1]\n"), ("", "[stopped e1]"));
        assert_eq!(split_status("no status\n"), ("no status\n", ""));
    }
}
