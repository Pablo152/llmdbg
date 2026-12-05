//! `ldb-viz`: one hub per user for the live viewer (PRD section 5.8, F-85 to F-88).
//!
//! - `base`: the base directory shared with `ldb`, tokens, private files.
//! - `json`: JSON values (no external crates, decision D1).
//! - `fold`: daemon events folded into per-session state, history limits, the trees.
//! - `hub`: the folded state plus the ring of Server-Sent Events frames for browsers.
//! - `source`: session discovery, `observe.sock` subscribers, `events.jsonl` history.
//! - `http`: strict request reading and response writing on the standard library.
//! - `server`: the loopback server, the security checks, routes and streams.
//! - `fixture`: replaying recorded event streams for development (`--fixture`).
//!
//! The viewer only watches (F-88): nothing here can send a command to a daemon, ask for a
//! read, or change a target. The only bytes the hub ever writes to a daemon socket are the
//! subscription line.

pub mod base;
pub mod fixture;
pub mod fold;
pub mod http;
pub mod hub;
pub mod json;
pub mod server;
pub mod source;

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub const DEFAULT_PORT: u16 = 47070;

pub struct Options {
    pub port: Option<u16>,
    pub base: PathBuf,
    pub fixtures: Vec<PathBuf>,
    /// Scan the base directory for sessions (tests may drive `Discovery::scan` themselves).
    pub discover: bool,
    pub limits: server::Limits,
}

/// A started hub: the server and discovery run on their own threads.
pub struct Running {
    pub port: u16,
    pub token: String,
    pub hub: Arc<hub::Hub>,
    /// The server's state (its connection count: tests wait on it).
    pub server: Arc<server::Ctx>,
    pub discovery: Arc<source::Discovery>,
    pub stop: Arc<AtomicBool>,
}

impl Running {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/?token={}", self.port, self.token)
    }
}

/// Binds `127.0.0.1:port`; with no port asked for, the default if free, else any free port.
pub fn bind(port: Option<u16>) -> Result<TcpListener, String> {
    match port {
        Some(p) => TcpListener::bind(("127.0.0.1", p)).map_err(|e| format!("cannot listen on 127.0.0.1:{p}: {e}")),
        None => TcpListener::bind(("127.0.0.1", DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
            .map_err(|e| format!("cannot listen on 127.0.0.1: {e}")),
    }
}

/// Starts the hub on `listener`.
pub fn start(listener: TcpListener, opts: &Options) -> Result<Running, String> {
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = base::new_token().map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    let mut fixtures = Vec::new();
    for f in &opts.fixtures {
        fixtures.push(Arc::new(fixture::Fixture::load(f)?));
    }
    let hub = Arc::new(hub::Hub::new());
    let mut ctx = server::Ctx::new(hub.clone(), port, token.clone(), fixtures);
    ctx.limits = opts.limits;
    let ctx = Arc::new(ctx);
    let server = ctx.clone();
    std::thread::Builder::new()
        .name("ldb-viz-accept".into())
        .spawn(move || server::serve(listener, ctx))
        .map_err(|e| e.to_string())?;
    let discovery = source::Discovery::new(opts.base.clone(), hub.clone());
    let stop = Arc::new(AtomicBool::new(false));
    if opts.discover {
        let d = discovery.clone();
        let s = stop.clone();
        std::thread::Builder::new().name("ldb-viz-scan".into()).spawn(move || d.run(s)).map_err(|e| e.to_string())?;
    }
    Ok(Running { port, token, hub, server, discovery, stop })
}
