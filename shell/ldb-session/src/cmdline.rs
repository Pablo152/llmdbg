//! Command-line syntax: global flags, the command table and per-command argument parsing.

use crate::out::Failure;

/// How a command interacts with other clients (PRD F-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Reads state; runs while another command is running (from snapshots of the last stop
    /// when it needs the live process).
    Read,
    /// Changes the target or the session; one at a time ("busy" otherwise).
    Control,
    /// `interrupt`, `wait`, `close`: special rules.
    Special,
}

pub struct Spec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub class: Class,
    pub usage: &'static str,
    pub help: &'static str,
    /// Flags: (name without `--`, takes a value).
    pub flags: &'static [(&'static str, bool)],
    pub min_pos: usize,
    pub max_pos: usize,
}

const DL: (&str, bool) = ("deadline", true);

pub const COMMANDS: &[Spec] = &[
    Spec { name: "open", aliases: &[], class: Class::Control, usage: "open <binary> [--stdin FILE] [--cwd DIR] [-- args...]", help: "load a program's symbols (does not start it); args after -- are the program's", flags: &[("stdin", true), ("cwd", true)], min_pos: 1, max_pos: 1 },
    Spec { name: "attach", aliases: &[], class: Class::Control, usage: "attach <pid>", help: "attach to a running process and stop it", flags: &[], min_pos: 1, max_pos: 1 },
    Spec { name: "run", aliases: &["r"], class: Class::Control, usage: "run [--deadline S] [--restart]", help: "start the program; returns at the first stop event or when the deadline passes (default 30 s)", flags: &[DL, ("restart", false)], min_pos: 0, max_pos: 0 },
    Spec { name: "continue", aliases: &["c", "cont"], class: Class::Control, usage: "continue [--deadline S] [--signal SIG|none]", help: "resume all threads until the next stop event or the deadline", flags: &[DL, ("signal", true)], min_pos: 0, max_pos: 0 },
    Spec { name: "stepi", aliases: &["si"], class: Class::Control, usage: "stepi [N] [--thread tN] [--deadline S]", help: "execute N instructions (default 1) of one thread; the others stay stopped", flags: &[DL, ("thread", true)], min_pos: 0, max_pos: 1 },
    Spec { name: "finish", aliases: &[], class: Class::Control, usage: "finish [--frame F] [--deadline S]", help: "run until the selected frame (default f0) returns to its caller", flags: &[DL, ("frame", true)], min_pos: 0, max_pos: 0 },
    Spec { name: "until", aliases: &["advance"], class: Class::Control, usage: "until <location> [--deadline S]", help: "run until a location is reached or the current function returns", flags: &[DL], min_pos: 1, max_pos: 1 },
    Spec { name: "kill", aliases: &[], class: Class::Control, usage: "kill", help: "kill the process (breakpoints are kept for the next run)", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "detach", aliases: &[], class: Class::Control, usage: "detach", help: "detach from an attached process, which keeps running", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "close", aliases: &["quit"], class: Class::Special, usage: "close", help: "end the session: kill (or detach) the process and stop the daemon", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "interrupt", aliases: &[], class: Class::Special, usage: "interrupt", help: "stop the run command in progress (run, continue, stepi, finish, until, experiment, call) now (all threads stopped)", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "wait", aliases: &[], class: Class::Special, usage: "wait [--deadline S]", help: "wait for a command started by another client to finish, then report the stop", flags: &[DL], min_pos: 0, max_pos: 0 },
    Spec { name: "status", aliases: &[], class: Class::Read, usage: "status", help: "program, process, current stop, breakpoints, session files", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "break", aliases: &["b"], class: Class::Control, usage: "break <function|file:line|*address> [--temp]", help: "set a breakpoint (all matching locations; pending until a library loads)", flags: &[("temp", false)], min_pos: 1, max_pos: 1 },
    Spec { name: "tbreak", aliases: &[], class: Class::Control, usage: "tbreak <function|file:line|*address>", help: "set a temporary breakpoint (deleted at its first hit)", flags: &[], min_pos: 1, max_pos: 1 },
    Spec { name: "delete", aliases: &["d"], class: Class::Control, usage: "delete <bN|wN...|all>", help: "delete breakpoints (bN) and watchpoints (wN)", flags: &[], min_pos: 1, max_pos: 64 },
    Spec { name: "breaks", aliases: &["breakpoints"], class: Class::Read, usage: "breaks", help: "list breakpoints and watchpoints with locations and hit counts", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "watch", aliases: &[], class: Class::Control, usage: "watch <expr> [--read|--access] [--temp] [--frame F]", help: "stop when the object an lvalue names changes (or is read: --read, --access): p->refs, g_table[3], ((struct node *)0x4ace20)->refs; hardware, 4 registers of 8 bytes", flags: &[("read", false), ("access", false), ("temp", false), ("frame", true), ("thread", true)], min_pos: 1, max_pos: 64 },
    Spec { name: "call", aliases: &[], class: Class::Control, usage: "call '<function>(<args>)' [--frame F] [--thread tN] [--deadline S]", help: "run a function of the program in the stopped thread (others stay stopped) and print its return value and output; runs code in the target: it may change memory; integer and pointer arguments", flags: &[DL, ("frame", true), ("thread", true)], min_pos: 1, max_pos: 64 },
    Spec { name: "set", aliases: &[], class: Class::Control, usage: "set <lvalue> = <expr> [--frame F]", help: "write a value (C conversion rules; narrowing that loses bits needs a cast): a variable, p->field, a[i], *(int *)0x4052a0, or a register of frame 0 ($rax); the session is then marked MODIFIED", flags: &[("frame", true), ("thread", true)], min_pos: 1, max_pos: 64 },
    Spec { name: "find", aliases: &[], class: Class::Read, usage: "find <value|'\"text\"'|bytes:HEX> in <module|[heap]|[stack]|mapping> | find <pattern> <start> <len> [--size 1|2|4|8]", help: "search memory for a value (little-endian, aligned to its size), a string or bytes in a module's mappings, [heap], [stack], or a range; prints the matching addresses with what they are", flags: &[("size", true), ("thread", true)], min_pos: 1, max_pos: 3 },
    Spec { name: "bt", aliases: &["backtrace", "where"], class: Class::Read, usage: "bt [--thread tN] [--full] [--max N] [--no-args]", help: "backtrace with arguments and inlined frames; recursion collapsed", flags: &[("thread", true), ("full", false), ("max", true), ("args", false), ("no-args", false)], min_pos: 0, max_pos: 0 },
    Spec { name: "frame", aliases: &["f"], class: Class::Read, usage: "frame [frame-id] [--thread tN]", help: "one frame in detail, with source lines around it", flags: &[("thread", true)], min_pos: 0, max_pos: 1 },
    Spec { name: "regs", aliases: &["registers"], class: Class::Read, usage: "regs [--frame F] [--thread tN]", help: "registers of a frame (f0: all; callers: those the unwinder recovered)", flags: &[("frame", true), ("thread", true)], min_pos: 0, max_pos: 0 },
    Spec { name: "mem", aliases: &["x"], class: Class::Read, usage: "mem <address-expr> [length]", help: "memory as hex and ASCII (default 64 bytes)", flags: &[("thread", true)], min_pos: 1, max_pos: 2 },
    Spec { name: "threads", aliases: &[], class: Class::Read, usage: "threads", help: "threads with stable ids and where each is", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "info", aliases: &["symbol"], class: Class::Read, usage: "info <address-expr|function>", help: "what an address is: module, function, inlined calls, file:line", flags: &[("thread", true)], min_pos: 1, max_pos: 1 },
    Spec { name: "disas", aliases: &["disassemble"], class: Class::Read, usage: "disas [address-expr|function] [N]", help: "N instructions (default 16) in Intel syntax, with the symbols of branch targets; without an address, around the pc", flags: &[("thread", true)], min_pos: 0, max_pos: 2 },
    Spec { name: "modules", aliases: &["sharedlibrary"], class: Class::Read, usage: "modules", help: "loaded modules, load addresses, symbols available", flags: &[], min_pos: 0, max_pos: 0 },
    Spec { name: "output", aliases: &[], class: Class::Read, usage: "output [--tail N] [--all] [--raw]", help: "the program's stdout and stderr of the last run (as many last lines as the budget allows, or the last N); --all: every run; --raw: the program's text alone, whole, for > FILE", flags: &[("tail", true), ("all", false), ("raw", false)], min_pos: 0, max_pos: 0 },
    Spec { name: "args", aliases: &[], class: Class::Read, usage: "args [--frame F]", help: "arguments of a frame, rendered by type", flags: &[("frame", true), ("thread", true)], min_pos: 0, max_pos: 0 },
    Spec { name: "locals", aliases: &[], class: Class::Read, usage: "locals [--frame F]", help: "local variables of a frame, rendered by type", flags: &[("frame", true), ("thread", true)], min_pos: 0, max_pos: 0 },
    Spec { name: "print", aliases: &["p"], class: Class::Read, usage: "print[/x|/r] <expr> [--frame F] | print --from vN", help: "a C/C++ expression in the frame (p->next->key, a[i], *p@4, (T *)addr), rendered by type; /x hex, /r no container printing; --from vN shows an elided part (#vN)", flags: &[("frame", true), ("thread", true), ("from", true)], min_pos: 0, max_pos: 64 },
    Spec { name: "experiment", aliases: &["exp"], class: Class::Control, usage: "experiment '<spec>' [--deadline S] [--restart] [--max-hits N] | experiment show [xN | xN.H]", help: "run the program while probes record values at locations (one call instead of break/continue/print chains); spec: probe LOC | probe watch EXPR; if EXPR; capture EXPR, EXPR; backtrace N; set LVALUE = EXPR; limit N; stop after N hits [of pK] | stop when EXPR [at pK] | stop at exit; show: the tables again, or one hit", flags: &[DL, ("restart", false), ("max-hits", true)], min_pos: 1, max_pos: 10_000 },
    Spec { name: "more", aliases: &[], class: Class::Read, usage: "more <hN|vN>", help: "the rest of an output cut to fit the budget (hN), or an elided part of a value (#vN)", flags: &[], min_pos: 1, max_pos: 1 },
    Spec { name: "note", aliases: &[], class: Class::Read, usage: "note <text...>", help: "write a note into the journal", flags: &[], min_pos: 1, max_pos: 10_000 },
    Spec { name: "journal", aliases: &[], class: Class::Read, usage: "journal [--prev]", help: "the session's commands, result digests and notes (newest last)", flags: &[("prev", false)], min_pos: 0, max_pos: 0 },
    Spec { name: "help", aliases: &[], class: Class::Read, usage: "help [command|topic] [--full]", help: "the quick reference and the list of topics; a command's syntax and an example (--full: its topic); or one topic of the manual, whole", flags: &[("full", false)], min_pos: 0, max_pos: 1 },
    Spec { name: "batch", aliases: &[], class: Class::Special, usage: "batch [-f FILE] [--keep-going] ['<command>' ...] (or commands on stdin, one per line)", help: "run several ldb commands in one call: each answer after a `>>> ldb <command>` line; stops at the first error unless --keep-going; --budget is shared", flags: &[("file", true), ("keep-going", false)], min_pos: 0, max_pos: 10_000 },
    Spec { name: "viz", aliases: &[], class: Class::Special, usage: "viz [--port N]", help: "start the live viewer (a read-only browser view of all sessions) if needed and print its URL", flags: &[("port", true)], min_pos: 0, max_pos: 0 },
];

pub fn find(name: &str) -> Option<&'static Spec> {
    // `print/x`, `p/r`: gdb's output formats, for `print` only.
    let name = match name.split_once('/') {
        Some((base, _)) if base == "print" || base == "p" => base,
        _ => name,
    };
    COMMANDS.iter().find(|c| c.name == name || c.aliases.contains(&name))
}

/// The format letters of `print/x` (`x`), if the command word has any.
pub fn format_suffix(cmd: &str) -> Option<&str> {
    cmd.split_once('/').map(|(_, f)| f)
}

/// Global flags, accepted anywhere before `--`.
#[derive(Clone, Debug, PartialEq)]
pub struct Globals {
    pub json: bool,
    pub budget: Option<usize>,
    pub session: Option<String>,
}

/// Splits the global flags (`--json`, `--budget N`, `--session NAME`) from the command's
/// arguments. Everything after `--` is left alone.
pub fn split_globals(argv: &[String]) -> Result<(Globals, Vec<String>), String> {
    let mut g = Globals { json: false, budget: None, session: None };
    let mut rest = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if a == "--" {
            rest.extend_from_slice(&argv[i..]);
            break;
        }
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        match name {
            "--json" => g.json = true,
            "--budget" | "--session" => {
                let v = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        argv.get(i).cloned().ok_or_else(|| format!("{name} needs a value"))?
                    }
                };
                if name == "--budget" {
                    let n: usize = v.parse().map_err(|_| format!("--budget takes a number of tokens, not {v:?}"))?;
                    g.budget = Some(n.max(1));
                } else {
                    g.session = Some(v);
                }
            }
            _ => rest.push(a.clone()),
        }
        i += 1;
    }
    Ok((g, rest))
}

#[derive(Clone, Debug, Default)]
pub struct Args {
    pub pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
    /// Arguments after `--`.
    pub rest: Vec<String>,
}

impl Args {
    pub fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == f)
    }

    pub fn get(&self, f: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(k, _)| k == f).and_then(|(_, v)| v.as_deref())
    }

    pub fn num(&self, f: &str) -> Result<Option<u64>, Failure> {
        match self.get(f) {
            None => Ok(None),
            Some(v) => parse_u64(v).map(Some).ok_or_else(|| Failure::new("usage", format!("--{f} takes a number, not {v:?}"))),
        }
    }

    /// `--deadline` in seconds (fractions allowed), default `def`, at most `max`.
    pub fn deadline(&self, def: f64, max: f64) -> Result<std::time::Duration, Failure> {
        let s = match self.get("deadline") {
            None => def,
            Some(v) => {
                let v = v.trim_end_matches('s');
                v.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite() && *x > 0.0)
                    .ok_or_else(|| Failure::new("usage", format!("--deadline takes seconds (e.g. 30 or 0.5), not {v:?}")))?
            }
        };
        if s > max {
            return Err(Failure::new("usage", format!("--deadline {s} is over the maximum of {max} s")).fix(format!("use --deadline {max} and `ldb continue` again")));
        }
        Ok(std::time::Duration::from_secs_f64(s))
    }
}

pub fn parse_u64(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(&h.replace('_', ""), 16).ok()
    } else {
        s.replace('_', "").parse().ok()
    }
}

pub fn usage_failure(spec: &Spec, what: String) -> Failure {
    Failure::new("usage", format!("{what}; usage: ldb {}", spec.usage)).fix(format!("ldb help {}", spec.name))
}

/// Parses a command's arguments against its spec.
pub fn parse(spec: &Spec, argv: &[String]) -> Result<Args, Failure> {
    let mut a = Args::default();
    if spec.name == "note" {
        // A note is free text: keep it whole, including words that look like options.
        if argv.is_empty() {
            return Err(usage_failure(spec, "note needs some text".to_string()));
        }
        a.pos = argv.to_vec();
        return Ok(a);
    }
    let mut i = 0;
    while i < argv.len() {
        let t = &argv[i];
        if t == "--" {
            a.rest = argv[i + 1..].to_vec();
            break;
        }
        if let Some(f) = t.strip_prefix("--") {
            let (name, inline) = match f.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (f, None),
            };
            let Some(&(_, takes)) = spec.flags.iter().find(|(n, _)| *n == name) else {
                let known: Vec<String> = spec.flags.iter().map(|(n, v)| if *v { format!("--{n} X") } else { format!("--{n}") }).collect();
                return Err(usage_failure(
                    spec,
                    format!(
                        "unknown option --{name} for {}{}",
                        spec.name,
                        if known.is_empty() { String::new() } else { format!(" (options: {})", known.join(", ")) }
                    ),
                ));
            };
            let v = if takes {
                match inline {
                    Some(v) => Some(v),
                    None => {
                        i += 1;
                        Some(argv.get(i).cloned().ok_or_else(|| usage_failure(spec, format!("--{name} needs a value")))?)
                    }
                }
            } else {
                if inline.is_some() {
                    return Err(usage_failure(spec, format!("--{name} takes no value")));
                }
                None
            };
            a.flags.push((name.to_string(), v));
        } else {
            a.pos.push(t.clone());
        }
        i += 1;
    }
    if a.pos.len() < spec.min_pos {
        return Err(usage_failure(spec, format!("{} needs {} argument(s)", spec.name, spec.min_pos)));
    }
    if a.pos.len() > spec.max_pos {
        return Err(usage_failure(spec, format!("too many arguments for {}: {:?}", spec.name, &a.pos[spec.max_pos..])));
    }
    if !a.rest.is_empty() && spec.name != "open" {
        return Err(usage_failure(spec, "`--` is only for `open`".to_string()));
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn globals_and_args() {
        let (g, r) = split_globals(&v(&["bt", "--json", "--budget=300", "--thread", "t2", "--session", "x"])).unwrap();
        assert_eq!(g, Globals { json: true, budget: Some(300), session: Some("x".into()) });
        assert_eq!(r, v(&["bt", "--thread", "t2"]));
        let (g, r) = split_globals(&v(&["open", "./p", "--", "--json"])).unwrap();
        assert!(!g.json);
        assert_eq!(r, v(&["open", "./p", "--", "--json"]));
        let a = parse(find("bt").unwrap(), &v(&["--thread", "t2", "--full"])).unwrap();
        assert_eq!(a.get("thread"), Some("t2"));
        assert!(a.has("full"));
        assert!(parse(find("bt").unwrap(), &v(&["--bogus"])).is_err());
        let a = parse(find("open").unwrap(), &v(&["./p", "--", "-x", "--y"])).unwrap();
        assert_eq!(a.rest, v(&["-x", "--y"]));
        let a = parse(find("note").unwrap(), &v(&["check", "--this", "later"])).unwrap();
        assert_eq!(a.pos.join(" "), "check --this later");
        assert_eq!(parse_u64("0x10"), Some(16));
    }
}
