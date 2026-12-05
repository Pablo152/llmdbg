//! `ldb`: the stateless client. Splits the global flags, finds (or starts) the session's
//! daemon, sends one request, prints the answer and exits with its code.
//!
//! Exit codes: 0 success, 1 the debugger answered with an error, 2 the daemon could not be
//! reached or the protocol failed.

use crate::cmdline;
use crate::json::Json;
use crate::out::{self, Doc, Failure, Format, Status};
use crate::paths::SessionPaths;
use crate::proto::{self, Request, EXIT_PROTOCOL};
use std::io::{BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long to wait for a freshly started daemon to listen.
const START_TIMEOUT: Duration = Duration::from_secs(20);

fn daemon_path() -> PathBuf {
    if let Some(p) = std::env::var_os("LDB_DAEMON").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Ok(me) = std::env::current_exe() {
        let p = me.with_file_name("ldbd");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("ldbd")
}

/// A protocol-level failure rendered in the requested format (exit code 2).
pub fn fail_text(fmt: Format, session: &str, f: Failure) -> String {
    let st = Status {
        text: format!("[no daemon for session {session}]"),
        json: Json::obj().with("state", "no-daemon").with("session", session),
    };
    let mut h = out::Handles::default();
    out::render(&Err(f), &st, fmt, out::DEFAULT_BUDGET, &mut h)
}

/// Prints a protocol-level failure in the requested format; returns exit code 2.
fn fail(fmt: Format, session: &str, f: Failure) -> i32 {
    print!("{}", fail_text(fmt, session, f));
    let _ = std::io::stdout().flush();
    EXIT_PROTOCOL
}

/// True if a live daemon holds the session lock.
fn daemon_alive(p: &SessionPaths) -> bool {
    match std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&p.lock) {
        Ok(f) => match f.try_lock() {
            Ok(()) => {
                let _ = f.unlock();
                false
            }
            Err(_) => true,
        },
        Err(_) => false,
    }
}

/// Removes a socket left by a dead daemon (under the lock, so a starting daemon cannot be
/// bound to it meanwhile). Returns true if one was removed.
fn clean_stale(p: &SessionPaths) -> bool {
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&p.lock) else { return false };
    if f.try_lock().is_err() {
        return false;
    }
    let mut removed = false;
    if p.sock.exists() {
        removed = std::fs::remove_file(&p.sock).is_ok();
        let _ = std::fs::remove_file(&p.pid);
    }
    let _ = f.unlock();
    removed
}

fn start_daemon(p: &SessionPaths) -> Result<(), String> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(&p.log).map_err(|e| format!("cannot open {}: {e}", p.log.display()))?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    let exe = daemon_path();
    Command::new(&exe)
        .arg("--session")
        .arg(&p.name)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2))
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    Ok(())
}

/// Connects to the session's daemon, starting it if needed. `start`: allowed to start one.
pub fn connect(p: &SessionPaths, start: bool) -> Result<Option<(UnixStream, Vec<String>)>, String> {
    let mut notes = Vec::new();
    if let Ok(s) = UnixStream::connect(&p.sock) {
        return Ok(Some((s, notes)));
    }
    if !daemon_alive(p) {
        if clean_stale(p) {
            notes.push(format!("note: removed a stale socket of session {} (its daemon had died)", p.name));
        }
        if !start {
            return Ok(None);
        }
        start_daemon(p)?;
    }
    let t0 = Instant::now();
    let mut delay = Duration::from_millis(2);
    loop {
        match UnixStream::connect(&p.sock) {
            Ok(s) => return Ok(Some((s, notes))),
            Err(e) => {
                if t0.elapsed() > START_TIMEOUT {
                    return Err(format!("the daemon did not start listening on {} within {:?}: {e} (see {})", p.sock.display(), START_TIMEOUT, p.log.display()));
                }
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(100));
            }
        }
    }
}

/// Commands answered without a daemon when none is running.
fn offline(p: &SessionPaths, req: &Request) -> Option<(i32, String)> {
    let cmd = req.argv.first().map(|s| s.as_str()).unwrap_or("help");
    let spec = cmdline::find(cmd)?;
    let st = Status {
        text: format!("[no daemon: session {} is not running]", p.name),
        json: Json::obj().with("state", "no-daemon").with("session", p.name.as_str()),
    };
    let r: out::CmdResult = match spec.name {
        "help" => cmdline::parse(spec, &req.argv[1..]).and_then(|a| crate::commands::cmd_help(&a)),
        "journal" => {
            let a = cmdline::parse(spec, &req.argv[1..]).ok()?;
            let path = if a.has("prev") { p.journal_prev.clone() } else { p.journal.clone() };
            let entries = crate::journal::read(&path);
            let mut d = Doc::new(
                "journal",
                format!("journal {} (daemon not running): {} entries, oldest first", path.display(), entries.len()),
                Json::obj().with("file", path.display().to_string()).with("entries", entries.len()),
            )
            .key("entries");
            d.keep_tail = true;
            for e in entries {
                d.push(crate::journal::entry_text(&e), e);
            }
            Ok(d)
        }
        "status" => Ok(Doc::new("status", format!("session {} has no daemon; any other command starts one", p.name), Json::obj().with("daemon", false))),
        "close" => Ok(Doc::new("close", format!("session {} is not running", p.name), Json::obj().with("closed", p.name.as_str()))),
        _ => return None,
    };
    let mut h = out::Handles::offline(&format!("read {} directly, or raise --budget", p.journal.display()));
    let code = if r.is_ok() { 0 } else { 1 };
    Some((code, out::render(&r, &st, req.format, req.budget, &mut h)))
}

pub fn main(args: Vec<String>) -> i32 {
    let (g, argv) = match cmdline::split_globals(&args) {
        Ok(x) => x,
        Err(e) => return fail(Format::Text, "?", Failure::new("usage", e).fix("ldb help")),
    };
    let fmt = if g.json { Format::Json } else { Format::Text };
    let session = g.session.or_else(|| std::env::var("LDB_SESSION").ok().filter(|s| !s.is_empty())).unwrap_or_else(|| "default".into());
    let paths = match SessionPaths::new(&session) {
        Ok(p) => p,
        Err(e) => return fail(fmt, &session, Failure::new("usage", e)),
    };
    let req = Request {
        argv,
        format: fmt,
        budget: g.budget.unwrap_or(out::DEFAULT_BUDGET),
        cwd: std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_else(|_| "/".into()),
        env: std::env::vars().collect(),
        client: std::process::id() as i64,
    };
    let cmd = req.argv.first().map(|s| s.as_str()).unwrap_or("help");
    // The viewer is not a session command: the client starts the hub itself.
    if cmdline::find(cmd).is_some_and(|s| s.name == "viz") {
        return crate::viz::main(&req);
    }
    if cmdline::find(cmd).is_some_and(|s| s.name == "batch") {
        return crate::batch::main(&paths, &session, fmt, g.budget, &req);
    }
    let (code, body) = send(&paths, &session, &req);
    print!("{body}");
    let _ = std::io::stdout().flush();
    code
}

/// Sends one request to the session's daemon (starting it if the command may) and returns
/// the exit code and the text to print.
pub fn send(paths: &SessionPaths, session: &str, req: &Request) -> (i32, String) {
    let fmt = req.format;
    let cmd = req.argv.first().map(|s| s.as_str()).unwrap_or("help");
    let may_start = !matches!(cmdline::find(cmd).map(|s| s.name), Some("help") | Some("journal") | Some("status") | Some("close") | Some("wait") | Some("interrupt"));
    // A daemon that just died can still accept a connection while its threads are torn
    // down; nothing was executed before the acknowledgement, so connecting again is safe.
    let mut attempt = 0;
    loop {
        attempt += 1;
        let (stream, notes) = match connect(paths, may_start) {
            Ok(Some(x)) => x,
            Ok(None) => {
                if let Some((code, body)) = offline(paths, req) {
                    return (code, body);
                }
                return (EXIT_PROTOCOL, fail_text(fmt, session, Failure::new("no-daemon", format!("session {session} is not running")).fix("ldb status, or start one with ldb open <binary>")));
            }
            Err(e) => return (EXIT_PROTOCOL, fail_text(fmt, session, Failure::new("daemon", e).fix(format!("check {}", paths.log.display())))),
        };
        let mut pre = String::new();
        if fmt == Format::Text {
            for n in &notes {
                pre.push_str(n);
                pre.push('\n');
            }
        }
        match exchange(stream, req) {
            Ok((code, body)) => return (code, pre + &body),
            Err(Exchange::BeforeAck(_)) if attempt < 4 => {
                std::thread::sleep(Duration::from_millis(100 * attempt));
                continue;
            }
            Err(Exchange::BeforeAck(e)) | Err(Exchange::AfterAck(e)) => {
                return (EXIT_PROTOCOL, fail_text(fmt, session, Failure::new("protocol", e).fix(format!("ldb status (the daemon log is {})", paths.log.display()))));
            }
        }
    }
}

/// Where an exchange failed: before the daemon acknowledged the request (nothing ran), or
/// after (the command may have run).
#[derive(Debug)]
pub enum Exchange {
    BeforeAck(String),
    AfterAck(String),
}

/// Sends the request and reads the ack and the answer.
pub fn exchange(stream: UnixStream, req: &Request) -> Result<(i32, String), Exchange> {
    let before = Exchange::BeforeAck;
    let after = Exchange::AfterAck;
    let mut w = stream.try_clone().map_err(|e| before(e.to_string()))?;
    let mut line = req.to_json().to_string();
    line.push('\n');
    w.write_all(line.as_bytes()).map_err(|e| before(format!("cannot send the request: {e}")))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut r = BufReader::new(stream);
    let ack = crate::daemon::read_line(&mut r, proto::MAX_MESSAGE).map_err(|e| before(format!("no answer from the daemon: {e}")))?;
    let ack = Json::parse(&ack).map_err(|e| after(format!("bad answer from the daemon: {e}")))?;
    if let Some(code) = ack.get("exit").and_then(|c| c.as_i64()) {
        return Ok((code as i32, ack.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string()));
    }
    let wait = ack.get("wait_ms").and_then(|w| w.as_u64()).unwrap_or(600_000);
    r.get_ref().set_read_timeout(Some(Duration::from_millis(wait.max(1000)))).map_err(|e| after(e.to_string()))?;
    let resp = crate::daemon::read_line(&mut r, 1 << 30).map_err(|e| after(format!("the daemon did not answer within {wait} ms: {e}")))?;
    let resp = Json::parse(&resp).map_err(|e| after(format!("bad answer from the daemon: {e}")))?;
    let code = resp.get("exit").and_then(|c| c.as_i64()).ok_or_else(|| after("answer without exit code".into()))? as i32;
    Ok((code, resp.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string()))
}
