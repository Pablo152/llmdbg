//! `ldbd`: one process per debug session.
//!
//! Started by the first `ldb` command that needs it (`ldbd --session NAME`), with its
//! standard streams on `daemon.log`. It leaves the client's session (`setsid`), takes the
//! session lock (`flock` on `<dir>/lock`, held until it exits, so a crashed daemon's lock
//! is released by the kernel), writes `<dir>/pid`, starts a fresh journal and listens on
//! `<dir>/sock`. Each connection carries one command (see `proto`) and gets its own thread.
//!
//! It exits on `ldb close`, on SIGTERM/SIGINT/SIGHUP, or when no process is being debugged
//! and no command came for `LDB_IDLE_TIMEOUT` seconds (default 1800). On the way out it
//! interrupts a run in progress, kills a launched inferior or detaches from an attached
//! one, and removes the socket and pid file.

use crate::commands;
use crate::journal::Journal;
use crate::observe::Obs;
use crate::json::Json;
use crate::paths::SessionPaths;
use crate::proto::{self, Request, Response};
use crate::session::{Session, Shared};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_IDLE_SECS: u64 = 1800;

fn log(msg: &str) {
    eprintln!("[ldbd {} {}] {msg}", std::process::id(), crate::journal::clock(crate::journal::now_secs()));
}

/// Reads one `\n`-terminated line of at most `max` bytes.
pub fn read_line(r: &mut impl BufRead, max: usize) -> std::io::Result<String> {
    let mut buf = Vec::new();
    let n = r.by_ref().take(max as u64 + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "connection closed"));
    }
    if buf.len() > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "message too long"));
    }
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn handle(shared: &Shared, stream: UnixStream, obs: &Obs) {
    // First of all: a snapshot being built gives up the session for this command.
    obs.arrival();
    let arrived = Instant::now();
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut w = match stream.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let mut r = BufReader::new(stream);
    let line = match read_line(&mut r, proto::MAX_MESSAGE) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(w, "{}", Response { exit: proto::EXIT_PROTOCOL, body: format!("error: bad request: {e}\n"), cut: false }.to_json());
            return;
        }
    };
    let req = match Json::parse(&line).map_err(|e| e.to_string()).and_then(|j| Request::from_json(&j)) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(w, "{}", Response { exit: proto::EXIT_PROTOCOL, body: format!("error: bad request: {e}\n"), cut: false }.to_json());
            return;
        }
    };
    let id = obs.command_start(&req);
    let _ = writeln!(w, "{}", proto::ack(commands::expected_ms(&req.argv)));
    let _ = w.flush();
    let resp = commands::execute(shared, &req);
    let _ = writeln!(w, "{}", resp.to_json());
    let _ = w.flush();
    drop(w);
    obs.command_end(id, &resp, arrived);
    // After the answer: the viewer's snapshot of a new stop, if anyone watches.
    obs.after_answer();
}

/// Ends the session: stops a run, kills or detaches the process. Idempotent.
fn teardown(shared: &Shared) {
    {
        let s = shared.lock();
        s.interrupt.store(true, Ordering::Relaxed);
    }
    let mut tg = shared.lock_target();
    let launched = shared.lock().proc.as_ref().map(|p| p.launched);
    if let Some(t) = tg.take() {
        match launched {
            Some(false) => {
                let _ = t.detach();
            }
            _ => {
                let _ = t.kill();
            }
        }
    }
    shared.lock().proc = None;
}

/// Wakes the accept loop so that it sees the shutdown flag.
fn wake(paths: &SessionPaths) {
    let _ = UnixStream::connect(&paths.sock);
}

pub fn main(args: Vec<String>) -> i32 {
    let mut name = "default".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--session" => {
                i += 1;
                name = args.get(i).cloned().unwrap_or_default();
            }
            "--version" => {
                println!("ldbd {}", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            _ => {}
        }
        i += 1;
    }
    // Before any thread exists, so that every thread inherits the mask and the signal
    // thread below receives these signals synchronously.
    let sigs = [ldb_sys::SIGTERM, ldb_sys::SIGINT, ldb_sys::SIGHUP];
    if let Err(e) = ldb_sys::block_signals(&sigs) {
        log(&format!("cannot block signals: {e}"));
    }
    let _ = ldb_sys::setsid();
    let paths = match SessionPaths::new(&name) {
        Ok(p) => p,
        Err(e) => {
            log(&e);
            return 2;
        }
    };
    let lock = match std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&paths.lock) {
        Ok(f) => f,
        Err(e) => {
            log(&format!("cannot open {}: {e}", paths.lock.display()));
            return 2;
        }
    };
    // A client checking for a stale socket holds the lock for an instant: retry briefly.
    let mut locked = false;
    for _ in 0..40 {
        if lock.try_lock().is_ok() {
            locked = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !locked {
        log(&format!("session {name} already has a daemon"));
        return 3;
    }
    let _ = std::fs::write(&paths.pid, format!("{}\n", std::process::id()));
    let _ = std::fs::remove_file(&paths.sock);
    let listener = match UnixListener::bind(&paths.sock) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("cannot listen on {}: {e}", paths.sock.display()));
            return 2;
        }
    };
    let _ = std::fs::set_permissions(&paths.sock, std::fs::Permissions::from_mode(0o600));
    let journal = Journal::start(&paths.journal, &paths.journal_prev);
    if paths.output.exists() {
        let _ = std::fs::rename(&paths.output, &paths.output_prev);
    }
    let obs = Obs::start(&paths);
    let shared = Arc::new(Shared::new(Session::new(paths.clone(), journal)));
    shared.lock().obs = obs.clone();
    if let Err(e) = obs.listen(&shared) {
        log(&e);
    }
    crate::observe::sync(&shared.lock());
    log(&format!("session {name} listening on {}", paths.sock.display()));

    {
        let shared = shared.clone();
        let paths = paths.clone();
        std::thread::spawn(move || {
            if let Ok(sig) = ldb_sys::wait_signal(&sigs) {
                log(&format!("signal {sig}: shutting down"));
                shared.shutdown.store(true, Ordering::SeqCst);
                wake(&paths);
            }
        });
    }
    let idle = Duration::from_secs(std::env::var("LDB_IDLE_TIMEOUT").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_IDLE_SECS));
    {
        let shared = shared.clone();
        let paths = paths.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500).min(idle));
            let quiet = {
                let s = shared.lock();
                s.proc.is_none() && s.busy.is_none() && s.last_activity.elapsed() >= idle
            };
            if quiet {
                log("idle timeout: shutting down");
                shared.shutdown.store(true, Ordering::SeqCst);
                wake(&paths);
                return;
            }
        });
    }
    let started = Instant::now();
    for conn in listener.incoming() {
        if shared.shutdown.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = conn else { continue };
        let shared = shared.clone();
        let paths = paths.clone();
        let obs = obs.clone();
        std::thread::spawn(move || {
            handle(&shared, stream, &obs);
            if shared.lock().closing {
                shared.shutdown.store(true, Ordering::SeqCst);
                wake(&paths);
            }
        });
    }
    teardown(&shared);
    obs.shutdown();
    let _ = std::fs::remove_file(&paths.sock);
    let _ = std::fs::remove_file(&paths.pid);
    log(&format!("exiting after {:.0}s", started.elapsed().as_secs_f64()));
    drop(lock);
    0
}
