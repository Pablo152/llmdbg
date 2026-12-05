//! The protocol between `ldb` and `ldbd`, over the session's Unix stream socket.
//!
//! One connection per command. Every message is one line of JSON (`\n`-terminated):
//!
//! 1. client -> daemon, the request:
//!    `{"v":1,"argv":["bt","--thread","t2"],"format":"text"|"json","budget":1500,
//!      "cwd":"/home/u/proj","env":[["K","V"],...],"client":4242}`
//!    `argv` is the command line without the global flags; `cwd` and `env` are the
//!    client's (used by `open` to resolve the program and its environment); `client` is
//!    the client's pid (journal).
//! 2. daemon -> client, at once: `{"v":1,"ack":true,"wait_ms":N}`, the longest the command
//!    may take (deadline plus margins), which the client uses as its read timeout.
//! 3. daemon -> client, when done: `{"v":1,"exit":0|1,"body":"..."}`. The client writes
//!    `body` to stdout unchanged and exits with `exit`.
//!
//! A protocol version mismatch or a malformed message gets
//! `{"v":1,"exit":2,"body":"error: ..."}`. Requests are at most 4 MiB.

use crate::json::Json;
use crate::out::Format;

pub const VERSION: u64 = 1;
pub const MAX_MESSAGE: usize = 4 << 20;

/// Exit codes of `ldb`.
pub const EXIT_OK: i32 = 0;
/// The command failed (the debugger's answer is an error).
pub const EXIT_ERROR: i32 = 1;
/// The daemon could not be reached or the protocol failed.
pub const EXIT_PROTOCOL: i32 = 2;

#[derive(Clone, Debug)]
pub struct Request {
    pub argv: Vec<String>,
    pub format: Format,
    pub budget: usize,
    pub cwd: String,
    pub env: Vec<(String, String)>,
    pub client: i64,
}

impl Request {
    pub fn to_json(&self) -> Json {
        Json::obj()
            .with("v", VERSION)
            .with("argv", self.argv.clone())
            .with("format", if self.format == Format::Json { "json" } else { "text" })
            .with("budget", self.budget)
            .with("cwd", self.cwd.as_str())
            .with("env", Json::Arr(self.env.iter().map(|(k, v)| Json::Arr(vec![k.into(), v.into()])).collect()))
            .with("client", self.client)
    }

    pub fn from_json(j: &Json) -> Result<Request, String> {
        if j.get("v").and_then(|v| v.as_u64()) != Some(VERSION) {
            return Err(format!("protocol version mismatch (daemon speaks {VERSION}); restart the session: ldb close"));
        }
        let argv = j
            .get("argv")
            .and_then(|a| a.as_arr())
            .ok_or("missing argv")?
            .iter()
            .map(|x| x.as_str().map(String::from).ok_or("argv must be strings"))
            .collect::<Result<Vec<_>, _>>()?;
        let env = j
            .get("env")
            .and_then(|a| a.as_arr())
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        let p = p.as_arr()?;
                        Some((p.first()?.as_str()?.to_string(), p.get(1)?.as_str()?.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Request {
            argv,
            format: if j.get("format").and_then(|f| f.as_str()) == Some("json") { Format::Json } else { Format::Text },
            budget: j.get("budget").and_then(|b| b.as_u64()).unwrap_or(crate::out::DEFAULT_BUDGET as u64).max(1) as usize,
            cwd: j.get("cwd").and_then(|c| c.as_str()).unwrap_or("/").to_string(),
            env,
            client: j.get("client").and_then(|c| c.as_i64()).unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Response {
    pub exit: i32,
    pub body: String,
    /// The budget cut the answer (for the viewer's `command.end`; not sent to the client).
    pub cut: bool,
}

impl Response {
    pub fn to_json(&self) -> Json {
        Json::obj().with("v", VERSION).with("exit", self.exit).with("body", self.body.as_str())
    }
}

pub fn ack(wait_ms: u64) -> Json {
    Json::obj().with("v", VERSION).with("ack", true).with("wait_ms", wait_ms)
}
