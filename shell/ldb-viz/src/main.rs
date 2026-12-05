//! `ldb-viz [--port N] [--base DIR] [--fixture FILE]...`: the live viewer hub.
//!
//! Started by `ldb viz` (or by hand). One per user and base directory
//! (`docs/viz-protocol.md` section 7): it holds `flock` on `<base>/hub.lock` for its life
//! (if another hub holds it, this one prints that hub's URL and exits with code 3 without
//! touching `hub.json`), writes `<base>/hub.json` (mode 0600, atomically) once it listens,
//! and removes it when it exits on SIGTERM or SIGINT (and on SIGHUP when it runs in a
//! terminal). Started without a terminal, as `ldb viz` starts it (in the client's process
//! group), it first calls `setsid`, as `ldbd` does: it leads a new session without a
//! controlling terminal, so ending the client's terminal or process group does not reach
//! it; it also ignores SIGHUP. With `--fixture` it is a development hub: no lock and no
//! handshake file.

use ldb_viz::{base, bind, json::Json, start, Options};
use std::io::IsTerminal;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: ldb-viz [--port N] [--base DIR] [--fixture FILE]...

Serves the live viewer of every ldb session on 127.0.0.1 and prints its URL with the token.
  --port N        listen on 127.0.0.1:N (default 47070 if free, else any free port)
  --base DIR      session base directory (default: as ldb: $LDB_DIR, else
                  $XDG_RUNTIME_DIR/llmdbg, else /tmp/llmdbg-<uid>)
  --fixture FILE  load a recorded events.jsonl; open /?fixture=NAME&speed=S to replay it
                  (NAME is the file name without .events.jsonl); may be repeated";

pub const HUB_LOCK: &str = "hub.lock";
pub const HUB_JSON: &str = "hub.json";
const ALREADY_RUNNING: &str = "already running";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e == ALREADY_RUNNING => ExitCode::from(3),
        Err(e) => {
            eprintln!("ldb-viz: {e}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let mut port = None;
    let mut base_arg: Option<PathBuf> = None;
    let mut fixtures = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value\n{USAGE}"));
        match a.as_str() {
            "--port" => port = Some(val("--port")?.parse::<u16>().map_err(|_| "--port needs a number from 0 to 65535".to_string())?),
            "--base" => base_arg = Some(PathBuf::from(val("--base")?)),
            "--fixture" => fixtures.push(PathBuf::from(val("--fixture")?)),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => return Err(format!("unknown argument {a:?}\n{USAGE}")),
        }
    }
    let base = match base_arg {
        Some(b) => {
            base::ensure_private_dir(&b)?;
            b
        }
        None => base::base_dir()?,
    };
    let dev = !fixtures.is_empty();

    // Signals are taken synchronously by one thread (below): block them before any other
    // thread starts, so every thread inherits the mask. Then, without a terminal, leave the
    // client's session and process group before anything else (docs/viz-protocol.md
    // section 7): `ldb viz` starts the hub in its own process group, so this succeeds.
    let interactive = std::io::stdin().is_terminal();
    let _ = ldb_sys::block_signals(&[ldb_sys::SIGTERM, ldb_sys::SIGINT, ldb_sys::SIGHUP]);
    if !interactive && !dev {
        let _ = ldb_sys::setsid();
    }

    // One hub per user and base directory: the lock is held until the process exits.
    let _lock = if dev {
        None
    } else {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(base.join(HUB_LOCK))
            .map_err(|e| format!("cannot open {}: {e}", base.join(HUB_LOCK).display()))?;
        if f.try_lock().is_err() {
            let url = std::fs::read_to_string(base.join(HUB_JSON))
                .ok()
                .and_then(|t| Json::parse(t.trim()).ok())
                .and_then(|j| j.str_of("url").map(str::to_string));
            if let Some(u) = url {
                println!("{u}");
            }
            eprintln!("ldb-viz: a hub is already running for {}", base.display());
            return Err(ALREADY_RUNNING.to_string());
        }
        Some(f)
    };

    let listener = bind(port)?;
    let opts = Options { port, base: base.clone(), fixtures, discover: true, limits: Default::default() };
    let hub = start(listener, &opts)?;
    let url = hub.url();
    if !dev {
        let j = Json::obj()
            .with("v", 1u64)
            .with("pid", u64::from(std::process::id()))
            .with("port", u64::from(hub.port))
            .with("token", hub.token.as_str())
            .with("url", url.as_str())
            .with("started", base::now_ts());
        base::write_private_file(&base.join(HUB_JSON), (j.to_line() + "\n").as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", base.join(HUB_JSON).display()))?;
    }
    println!("{url}");
    if dev {
        for f in &opts.fixtures {
            let name = ldb_viz::fixture::Fixture::load(f).map(|x| x.name).unwrap_or_default();
            println!("fixture: {url}&fixture={name}&speed=4");
        }
    }
    // The server and discovery run on their own threads; this one waits for a signal.
    loop {
        match ldb_sys::wait_signal(&[ldb_sys::SIGTERM, ldb_sys::SIGINT, ldb_sys::SIGHUP]) {
            Ok(s) if s == ldb_sys::SIGHUP && !interactive => continue,
            Ok(_) => break,
            Err(_) => loop {
                std::thread::park();
            },
        }
    }
    if !dev {
        // Remove the announcement only if it is still ours.
        let p = base.join(HUB_JSON);
        let ours = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| Json::parse(t.trim()).ok())
            .is_some_and(|j| j.u64_of("pid") == Some(u64::from(std::process::id())));
        if ours {
            let _ = std::fs::remove_file(&p);
        }
    }
    Ok(())
}
