//! The loopback HTTP server: routing, the security checks, and Server-Sent Events.
//!
//! Every request passes, in order: a complete head within `http::HEAD_DEADLINE` and
//! `http::MAX_HEAD` bytes (else 408/431/400); a `Host` of `127.0.0.1:<port>` or
//! `localhost:<port>` (else 403, against DNS rebinding); method `GET` (else 405); the
//! token, from `?token=` or from the cookie set when the token was seen in the URL (else
//! 403). Nothing is routed before these checks. No route has an effect outside the hub:
//! there is no command channel anywhere in this crate (F-88).

use crate::fixture::{self, Fixture};
use crate::http::{self, Request, Response};
use crate::hub::{Hub, Start, Wait};
use crate::json::Json;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The page, embedded at build time.
pub const PAGE: &str = include_str!("../ui/index.html");
/// The placeholder in the page replaced by each response's CSP nonce.
pub const NONCE_MARK: &str = "__CSP_NONCE__";

/// Most connections served at once (streams included); more get 503.
pub const MAX_CONNS: usize = 64;
/// A write that cannot make progress for this long drops the connection.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// A stream with nothing to send writes a comment this often.
pub const KEEPALIVE: Duration = Duration::from_secs(15);

/// Timeouts and limits of the server (tests shorten them).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub head_deadline: Duration,
    pub write_timeout: Duration,
    pub keepalive: Duration,
    pub max_conns: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { head_deadline: http::HEAD_DEADLINE, write_timeout: WRITE_TIMEOUT, keepalive: KEEPALIVE, max_conns: MAX_CONNS }
    }
}

pub struct Ctx {
    pub hub: Arc<Hub>,
    pub port: u16,
    pub token: String,
    pub fixtures: Vec<Arc<Fixture>>,
    pub conns: AtomicUsize,
    pub limits: Limits,
}

impl Ctx {
    pub fn new(hub: Arc<Hub>, port: u16, token: String, fixtures: Vec<Arc<Fixture>>) -> Ctx {
        Ctx { hub, port, token, fixtures, conns: AtomicUsize::new(0), limits: Limits::default() }
    }

    pub fn cookie_name(&self) -> String {
        // Cookies are not scoped by port: name it after the port so two hubs (or anything
        // else on localhost) do not overwrite each other's.
        format!("ldbviz_{}", self.port)
    }

    fn fixtures_named(&self, names: &str) -> Option<Vec<Arc<Fixture>>> {
        let mut out = Vec::new();
        for n in names.split(',').filter(|n| !n.is_empty()) {
            out.push(self.fixtures.iter().find(|f| f.name == n)?.clone());
        }
        (!out.is_empty()).then_some(out)
    }
}

/// What to answer.
pub enum Reply {
    Full(Response),
    Stream { since: Option<u64>, fixtures: Option<(Vec<Arc<Fixture>>, f64)>, cookie: Option<String> },
}

pub fn host_ok(host: Option<&str>, port: u16) -> bool {
    let Some(h) = host else { return false };
    let Some((name, p)) = h.rsplit_once(':') else { return false };
    p == port.to_string() && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

fn forbidden(why: &str) -> Reply {
    Reply::Full(Response::text(403, &format!("403 forbidden: {why}")))
}

/// Decides the answer to `req`. Pure apart from reading the hub's state.
pub fn route(req: &Request, ctx: &Ctx) -> Reply {
    if !host_ok(req.header("host"), ctx.port) {
        return forbidden("the Host header must be 127.0.0.1:<port> or localhost:<port>");
    }
    if req.method != "GET" {
        return Reply::Full(Response::text(405, "405 method not allowed: this viewer is read-only (GET only)").with_header("Allow", "GET"));
    }
    let from_url = req.query("token");
    let token_ok = match from_url {
        Some(t) => crate::base::same_secret(t, &ctx.token),
        None => req.cookie(&ctx.cookie_name()).is_some_and(|t| crate::base::same_secret(t, &ctx.token)),
    };
    if !token_ok {
        return forbidden("missing or wrong token; open the URL printed by `ldb viz` (or by ldb-viz)");
    }
    let cookie = from_url.map(|t| format!("{}={t}; Path=/; HttpOnly; SameSite=Strict", ctx.cookie_name()));
    let with_cookie = |r: Response| match &cookie {
        Some(c) => r.with_header("Set-Cookie", c.clone()),
        None => r,
    };
    let segs: Vec<&str> = req.path.split('/').skip(1).collect();
    let r = match segs.as_slice() {
        [""] => {
            if let Some(names) = req.query("fixture") {
                if ctx.fixtures_named(names).is_none() {
                    return Reply::Full(Response::text(404, "404: no such fixture (start ldb-viz with --fixture FILE)"));
                }
            }
            let nonce = crate::base::random_bytes(16).map(|b| crate::base::hex(&b)).unwrap_or_default();
            Response::new(200, "text/html; charset=utf-8", PAGE.replace(NONCE_MARK, &nonce))
                .with_header("Content-Security-Policy", http::csp(Some(&nonce)))
        }
        ["api", "v1", "sessions"] => {
            let seq = ctx.hub.seq();
            Response::json(ctx.hub.read(|s| s.sessions(seq)).to_line())
        }
        ["api", "v1", "sessions", id, "state"] => {
            let seq = ctx.hub.seq();
            match ctx.hub.read(|s| s.session_state(id, seq)) {
                Some(j) => Response::json(j.to_line()),
                None => Response::text(404, "404: no such session"),
            }
        }
        ["api", "v1", "sessions", id, "snapshots", ev] => match ctx.hub.read(|s| s.snapshot(id, ev)) {
            Some(text) => Response::json(text.to_string()),
            None => Response::text(404, "404: no such snapshot (the hub keeps the last 50 per session)"),
        },
        ["api", "v1", "fixtures"] if !ctx.fixtures.is_empty() => {
            let names: Vec<Json> = ctx.fixtures.iter().map(|f| Json::from(f.name.as_str())).collect();
            Response::json(Json::Arr(names).to_line())
        }
        ["api", "v1", "stream"] => {
            let since = req.header("last-event-id").or_else(|| req.query("since")).and_then(|s| s.trim().parse::<u64>().ok());
            let fixtures = match req.query("fixture") {
                Some(names) => match ctx.fixtures_named(names) {
                    Some(f) => Some((f, fixture::parse_speed(req.query("speed")))),
                    None => return Reply::Full(Response::text(404, "404: no such fixture")),
                },
                None => None,
            };
            return Reply::Stream { since, fixtures, cookie };
        }
        _ => Response::text(404, "404: not found"),
    };
    Reply::Full(with_cookie(r))
}

struct ConnGuard<'a>(&'a AtomicUsize);
impl Drop for ConnGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Accepts connections until the listener fails; one thread per connection.
pub fn serve(listener: TcpListener, ctx: Arc<Ctx>) {
    for s in listener.incoming() {
        let Ok(mut s) = s else { continue };
        let n = ctx.conns.fetch_add(1, Ordering::SeqCst);
        if n >= ctx.limits.max_conns {
            ctx.conns.fetch_sub(1, Ordering::SeqCst);
            let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
            let _ = http::write_response(&mut s, &Response::text(503, "503: too many connections"));
            continue;
        }
        let ctx2 = ctx.clone();
        let spawned = std::thread::Builder::new().name("ldb-viz-conn".into()).spawn(move || {
            let _g = ConnGuard(&ctx2.conns);
            handle(s, &ctx2);
        });
        if spawned.is_err() {
            ctx.conns.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Ends a connection politely: half-close, then drain what the client still sends for a
/// moment, so the kernel does not answer unread bytes with a reset that would discard our
/// response.
fn finish(mut s: TcpStream) {
    let _ = s.flush();
    let _ = s.shutdown(Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let mut sink = [0u8; 4096];
    let mut total = 0;
    while total < 256 * 1024 {
        match s.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
}

pub fn handle(mut s: TcpStream, ctx: &Ctx) {
    let _ = s.set_write_timeout(Some(ctx.limits.write_timeout));
    let _ = s.set_nodelay(true);
    let req = match http::read_request(&mut s, ctx.limits.head_deadline) {
        Ok(r) => r,
        Err(e) => {
            if let Some(st) = e.status() {
                let _ = http::write_response(&mut s, &Response::text(st, &format!("{st} {}", http::reason(st))));
                finish(s);
            }
            return;
        }
    };
    match route(&req, ctx) {
        Reply::Full(r) => {
            let _ = http::write_response(&mut s, &r);
            finish(s);
        }
        Reply::Stream { since, fixtures, cookie } => match fixtures {
            None => stream(s, &ctx.hub, since, cookie, ctx.limits.keepalive),
            Some((fx, speed)) => {
                // A private hub that replays the recording for this viewer only; the replay
                // thread stops when the stream ends and drops the hub.
                let private = Arc::new(Hub::new());
                fixture::spawn_replay(Arc::downgrade(&private), fx, speed);
                stream(s, &private, None, cookie, ctx.limits.keepalive);
                private.shutdown();
            }
        },
    }
}

fn stream(mut s: TcpStream, hub: &Hub, since: Option<u64>, cookie: Option<String>, keepalive: Duration) {
    let mut head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\nX-Accel-Buffering: no\r\nContent-Security-Policy: {}\r\n{}",
        http::csp(None),
        http::SECURITY_HEADERS
    );
    if let Some(c) = cookie {
        head.push_str("Set-Cookie: ");
        head.push_str(&c);
        head.push_str("\r\n");
    }
    head.push_str("\r\nretry: 1000\n\n");
    let (hello, start) = hub.start(since);
    head.push_str(&hello);
    let mut next = match start {
        Start::Resume { next } => next,
        Start::Reset { frame, next } => {
            head.push_str(&frame);
            next
        }
    };
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    drop(head);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match hub.wait(&mut next, keepalive) {
            Wait::Frames(fs) => {
                for f in &fs {
                    buf.extend_from_slice(f.as_bytes());
                }
            }
            Wait::Idle => buf.extend_from_slice(b": keep-alive\n\n"),
            Wait::Lagged | Wait::Shutdown => break,
        }
        if s.write_all(&buf).is_err() {
            break;
        }
    }
    let _ = s.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        let fx = Arc::new(Fixture { name: "demo".into(), lines: vec![] });
        Ctx::new(Arc::new(Hub::new()), 47070, "0123456789abcdef0123456789abcdef".into(), vec![fx])
    }

    fn req(method: &str, target: &str, extra: &str) -> Request {
        http::parse_head(format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:47070\r\n{extra}\r\n").as_bytes()).unwrap()
    }

    fn status(r: &Reply) -> u16 {
        match r {
            Reply::Full(r) => r.status,
            Reply::Stream { .. } => 200,
        }
    }

    const TOK: &str = "token=0123456789abcdef0123456789abcdef";

    #[test]
    fn non_get_is_405() {
        let c = ctx();
        for m in ["POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "CONNECT", "TRACE", "BREW"] {
            for path in ["/", "/api/v1/sessions", "/api/v1/stream", "/nope"] {
                let r = route(&req(m, &format!("{path}?{TOK}"), ""), &c);
                assert_eq!(status(&r), 405, "{m} {path}");
                if let Reply::Full(r) = r {
                    assert_eq!(r.header("allow"), Some("GET"));
                }
            }
        }
    }

    #[test]
    fn token_and_host_are_required() {
        let c = ctx();
        for path in ["/", "/api/v1/sessions", "/api/v1/stream", "/api/v1/sessions/x/state", "/nope"] {
            assert_eq!(status(&route(&req("GET", path, ""), &c)), 403, "no token {path}");
            assert_eq!(status(&route(&req("GET", &format!("{path}?token=0123456789abcdef0123456789abcdee"), ""), &c)), 403);
            assert_eq!(status(&route(&req("GET", path, "Cookie: ldbviz_47070=wrong\r\n"), &c)), 403);
            // The right token under another port's cookie name does not count.
            assert_eq!(status(&route(&req("GET", path, "Cookie: ldbviz_1=0123456789abcdef0123456789abcdef\r\n"), &c)), 403);
        }
        for host in ["evil.example:47070", "127.0.0.1:47071", "127.0.0.1", "localhost.evil:47070", "[::1]:47070", "0.0.0.0:47070"] {
            let r = http::parse_head(format!("GET /?{TOK} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).unwrap();
            assert_eq!(status(&route(&r, &c)), 403, "{host}");
        }
        let no_host = http::parse_head(format!("GET /?{TOK} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        assert_eq!(status(&route(&no_host, &c)), 403);
        let lh = http::parse_head(format!("GET /?{TOK} HTTP/1.1\r\nHost: LocalHost:47070\r\n\r\n").as_bytes()).unwrap();
        assert_eq!(status(&route(&lh, &c)), 200);
    }

    #[test]
    fn token_in_url_sets_a_strict_cookie_and_the_cookie_works() {
        let c = ctx();
        let Reply::Full(r) = route(&req("GET", &format!("/?{TOK}"), ""), &c) else { panic!() };
        assert_eq!(r.status, 200);
        let ck = r.header("set-cookie").unwrap();
        assert!(ck.starts_with("ldbviz_47070=0123456789abcdef0123456789abcdef;"));
        assert!(ck.contains("HttpOnly") && ck.contains("SameSite=Strict"));
        let csp = r.header("content-security-policy").unwrap();
        assert!(csp.contains("default-src 'none'") && csp.contains("connect-src 'self'") && csp.contains("'nonce-"));
        let body = String::from_utf8(r.body).unwrap();
        assert!(!body.contains(NONCE_MARK));
        let r = route(&req("GET", "/api/v1/sessions", "Cookie: x=1; ldbviz_47070=0123456789abcdef0123456789abcdef\r\n"), &c);
        assert_eq!(status(&r), 200);
        if let Reply::Full(r) = r {
            assert!(r.header("set-cookie").is_none());
        }
    }

    #[test]
    fn routes_and_404() {
        let c = ctx();
        assert_eq!(status(&route(&req("GET", &format!("/nope?{TOK}"), ""), &c)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/api/v1/sessions/none/state?{TOK}"), ""), &c)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/api/v1/sessions/none/snapshots/e1?{TOK}"), ""), &c)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/api/v2/sessions?{TOK}"), ""), &c)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/?fixture=nope&{TOK}"), ""), &c)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/?fixture=demo&{TOK}"), ""), &c)), 200);
        assert_eq!(status(&route(&req("GET", &format!("/api/v1/sessions?{TOK}"), ""), &c)), 200);
        match route(&req("GET", &format!("/api/v1/stream?{TOK}"), "Last-Event-ID: 42\r\n"), &c) {
            Reply::Stream { since, fixtures, .. } => {
                assert_eq!(since, Some(42));
                assert!(fixtures.is_none());
            }
            _ => panic!(),
        }
        match route(&req("GET", &format!("/api/v1/stream?since=7&fixture=demo&speed=4&{TOK}"), ""), &c) {
            Reply::Stream { since, fixtures, .. } => {
                assert_eq!(since, Some(7));
                assert_eq!(fixtures.unwrap().1, 4.0);
            }
            _ => panic!(),
        }
        // Without --fixture, fixture routes do not exist.
        let bare = Ctx::new(Arc::new(Hub::new()), 47070, "0123456789abcdef0123456789abcdef".into(), vec![]);
        assert_eq!(status(&route(&req("GET", &format!("/?fixture=demo&{TOK}"), ""), &bare)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/api/v1/fixtures?{TOK}"), ""), &bare)), 404);
        assert_eq!(status(&route(&req("GET", &format!("/api/v1/stream?fixture=demo&{TOK}"), ""), &bare)), 404);
    }
}
