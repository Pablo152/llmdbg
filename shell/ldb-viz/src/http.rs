//! A strict HTTP/1.1 request reader and response writer on the standard library.
//!
//! The hub answers one request per connection (`Connection: close`), so there is no
//! pipelining or body handling to get wrong: a request is a head of at most
//! `MAX_HEAD` bytes that must arrive completely within `HEAD_DEADLINE`, and a request that
//! announces a body is refused.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Largest request head accepted (request line and headers).
pub const MAX_HEAD: usize = 8 * 1024;
/// Most header lines accepted.
pub const MAX_HEADERS: usize = 64;
/// Time a client has to send its complete request head (slowloris defence).
pub const HEAD_DEADLINE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: String,
    /// The raw request target, e.g. `/api/v1/stream?since=4`.
    pub target: String,
    /// Percent-decoded path.
    pub path: String,
    /// Percent-decoded query pairs, in order.
    pub query: Vec<(String, String)>,
    /// Header names lower-cased, values trimmed.
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// The value of cookie `name`, if sent.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k == "cookie")
            .flat_map(|(_, v)| v.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .find(|(k, _)| k.trim() == name)
            .map(|(_, v)| v.trim())
    }
}

/// Why a request could not be read. Each maps to a status (or to silently closing).
#[derive(Debug, PartialEq)]
pub enum ReadError {
    /// The peer closed before sending anything: close silently.
    Closed,
    /// The head did not arrive within the deadline: 408.
    Timeout,
    /// The head is larger than `MAX_HEAD`: 431.
    TooLarge,
    /// The head is malformed: 400.
    Bad(&'static str),
    /// Some other I/O error: close silently.
    Io(io::ErrorKind),
}

impl ReadError {
    pub fn status(&self) -> Option<u16> {
        match self {
            ReadError::Timeout => Some(408),
            ReadError::TooLarge => Some(431),
            ReadError::Bad(_) => Some(400),
            ReadError::Closed | ReadError::Io(_) => None,
        }
    }
}

/// Reads one request head from `s`, which must arrive completely before `deadline`
/// (each read waits at most until then), and parses it. Bytes after the head are ignored.
pub fn read_request(s: &mut TcpStream, deadline: Duration) -> Result<Request, ReadError> {
    let end = Instant::now() + deadline;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(n) = head_end(&buf) {
            return parse_head(&buf[..n]);
        }
        if buf.len() >= MAX_HEAD {
            return Err(ReadError::TooLarge);
        }
        let now = Instant::now();
        if now >= end {
            return Err(ReadError::Timeout);
        }
        // A zero timeout would mean "block forever"; `end > now` here.
        s.set_read_timeout(Some(end - now)).map_err(|e| ReadError::Io(e.kind()))?;
        let want = chunk.len().min(MAX_HEAD + 4 - buf.len());
        match s.read(&mut chunk[..want]) {
            Ok(0) => {
                return Err(if buf.is_empty() { ReadError::Closed } else { ReadError::Bad("connection closed mid-request") })
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut => {
                return Err(ReadError::Timeout)
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ReadError::Io(e.kind())),
        }
    }
}

/// Length of the head including its terminating blank line, once complete.
pub fn head_end(buf: &[u8]) -> Option<usize> {
    let lim = buf.len().min(MAX_HEAD + 4);
    let b = &buf[..lim];
    b.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4).or_else(|| b.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
}

fn is_tchar(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

/// Parses a complete request head (up to and including the blank line).
pub fn parse_head(head: &[u8]) -> Result<Request, ReadError> {
    if head.len() > MAX_HEAD {
        return Err(ReadError::TooLarge);
    }
    let text = std::str::from_utf8(head).map_err(|_| ReadError::Bad("request head is not UTF-8"))?;
    if !text.ends_with("\r\n\r\n") && !text.ends_with("\n\n") {
        return Err(ReadError::Bad("request head not terminated"));
    }
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let first = lines.next().ok_or(ReadError::Bad("empty request"))?;
    let mut parts = first.split(' ');
    let (method, target, version) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(t), Some(v), None) => (m, t, v),
        _ => return Err(ReadError::Bad("malformed request line")),
    };
    if method.is_empty() || !method.bytes().all(is_tchar) {
        return Err(ReadError::Bad("malformed method"));
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(ReadError::Bad("unsupported HTTP version"));
    }
    // Origin form only: no absolute URLs (we are not a proxy) and no `*`.
    if !target.starts_with('/') || target.bytes().any(|c| c <= b' ' || c == 0x7f || c == b'#') {
        return Err(ReadError::Bad("malformed request target"));
    }
    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let path = percent_decode(raw_path, false).ok_or(ReadError::Bad("malformed path"))?;
    let mut query = Vec::new();
    if let Some(q) = raw_query {
        for kv in q.split('&').filter(|kv| !kv.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let k = percent_decode(k, true).ok_or(ReadError::Bad("malformed query"))?;
            let v = percent_decode(v, true).ok_or(ReadError::Bad("malformed query"))?;
            query.push((k, v));
        }
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut ended = false;
    for line in lines {
        if line.is_empty() {
            ended = true;
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(ReadError::Bad("folded header lines are not accepted"));
        }
        let (k, v) = line.split_once(':').ok_or(ReadError::Bad("malformed header line"))?;
        if k.is_empty() || !k.bytes().all(is_tchar) {
            return Err(ReadError::Bad("malformed header name"));
        }
        if v.bytes().any(|c| (c < b' ' && c != b'\t') || c == 0x7f) {
            return Err(ReadError::Bad("control character in header value"));
        }
        if headers.len() >= MAX_HEADERS {
            return Err(ReadError::TooLarge);
        }
        headers.push((k.to_ascii_lowercase(), v.trim_matches([' ', '\t']).to_string()));
    }
    if !ended {
        return Err(ReadError::Bad("request head not terminated"));
    }
    let count = |n: &str| headers.iter().filter(|(k, _)| k == n).count();
    if count("host") > 1 {
        return Err(ReadError::Bad("more than one Host header"));
    }
    // Requests with a body are refused: the hub serves GET only and never reads bodies.
    if count("transfer-encoding") > 0 {
        return Err(ReadError::Bad("request bodies are not accepted"));
    }
    for (k, v) in &headers {
        if k == "content-length" && v.trim() != "0" {
            return Err(ReadError::Bad("request bodies are not accepted"));
        }
    }
    Ok(Request { method: method.to_string(), target: target.to_string(), path, query, headers })
}

/// Decodes `%XX` escapes (and `+` as a space in queries). `None` for a bad escape, an
/// encoded NUL or a result that is not UTF-8.
pub fn percent_decode(s: &str, plus_is_space: bool) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = b.get(i + 1..i + 3)?;
                let v = u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
                if v == 0 {
                    return None;
                }
                out.push(v);
                i += 3;
            }
            b'+' if plus_is_space => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// A complete (non-streaming) response.
#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Response {
        Response { status, content_type, headers: Vec::new(), body: body.into() }
    }

    pub fn text(status: u16, body: &str) -> Response {
        Response::new(status, "text/plain; charset=utf-8", format!("{body}\n"))
    }

    pub fn json(body: String) -> Response {
        Response::new(200, "application/json", body)
    }

    pub fn with_header(mut self, k: &'static str, v: impl Into<String>) -> Response {
        self.headers.push((k, v.into()));
        self
    }

    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
}

/// Headers sent with every response, streaming or not. No CORS headers on purpose.
pub const SECURITY_HEADERS: &str = "X-Content-Type-Options: nosniff\r\n\
Referrer-Policy: no-referrer\r\n\
X-Frame-Options: DENY\r\n\
Cross-Origin-Resource-Policy: same-origin\r\n\
Cross-Origin-Opener-Policy: same-origin\r\n\
Cache-Control: no-store\r\n";

/// The Content-Security-Policy: nothing but same-origin connections, and inline script and
/// style only with this response's nonce.
pub fn csp(nonce: Option<&str>) -> String {
    match nonce {
        Some(n) => format!(
            "default-src 'none'; script-src 'nonce-{n}'; style-src 'nonce-{n}'; connect-src 'self'; img-src 'self' data:; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        ),
        None => "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'".to_string(),
    }
}

/// Serializes the status line and headers of `r` (without the body). Every response gets
/// the security headers, and the strict default CSP unless it carries its own.
pub fn head_bytes(r: &Response) -> Vec<u8> {
    let mut h = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n{}",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len(),
        SECURITY_HEADERS
    );
    if r.header("content-security-policy").is_none() {
        h.push_str("Content-Security-Policy: ");
        h.push_str(&csp(None));
        h.push_str("\r\n");
    }
    for (k, v) in &r.headers {
        // Values are produced by the hub; strip line breaks anyway.
        let v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        h.push_str(k);
        h.push_str(": ");
        h.push_str(&v);
        h.push_str("\r\n");
    }
    h.push_str("\r\n");
    h.into_bytes()
}

pub fn write_response(s: &mut impl Write, r: &Response) -> io::Result<()> {
    let mut out = head_bytes(r);
    out.extend_from_slice(&r.body);
    s.write_all(&out)?;
    s.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn p(s: &str) -> Result<Request, ReadError> {
        parse_head(s.as_bytes())
    }

    #[test]
    fn parses_a_get() {
        let r = p("GET /api/v1/stream?since=4&x=a%20b+c HTTP/1.1\r\nHost: 127.0.0.1:47070\r\nCookie: a=1; ldbviz_47070=abc\r\nLast-Event-ID: 9\r\n\r\n").unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.path, "/api/v1/stream");
        assert_eq!(r.query("since"), Some("4"));
        assert_eq!(r.query("x"), Some("a b c"));
        assert_eq!(r.header("host"), Some("127.0.0.1:47070"));
        assert_eq!(r.header("last-event-id"), Some("9"));
        assert_eq!(r.cookie("ldbviz_47070"), Some("abc"));
        assert_eq!(r.cookie("b"), None);
        // Bare LF line ends are tolerated.
        assert!(p("GET / HTTP/1.0\nHost: x\n\n").is_ok());
    }

    #[test]
    fn rejects_malformed_requests() {
        let bad = [
            "GET / HTTP/1.1 extra\r\n\r\n",
            "GET  / HTTP/1.1\r\n\r\n",
            "GET / HTTP/2\r\n\r\n",
            "GET http://evil/ HTTP/1.1\r\n\r\n",
            "GET * HTTP/1.1\r\n\r\n",
            "G(T / HTTP/1.1\r\n\r\n",
            "GET /%zz HTTP/1.1\r\n\r\n",
            "GET /%00 HTTP/1.1\r\n\r\n",
            "GET /%ff HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nNoColon\r\n\r\n",
            "GET / HTTP/1.1\r\nBad Name: x\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\r\n folded\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
            "GET / HTTP/1.1\r\nContent-Length: 5\r\n\r\n",
            "GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "GET / HTTP/1.1\r\nX: a\u{1}b\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\r\n",
        ];
        for b in bad {
            assert!(matches!(p(b), Err(ReadError::Bad(_))), "{b:?} should be refused, got {:?}", p(b));
        }
        let mut many = String::from("GET / HTTP/1.1\r\n");
        for i in 0..=MAX_HEADERS {
            many.push_str(&format!("X-{i}: y\r\n"));
        }
        many.push_str("\r\n");
        assert_eq!(p(&many), Err(ReadError::TooLarge));
        assert!(p("GET / HTTP/1.1\r\nContent-Length: 0\r\n\r\n").is_ok());
    }

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        (c, s)
    }

    #[test]
    fn reads_a_request_split_over_writes() {
        let (mut c, mut s) = pair();
        let t = std::thread::spawn(move || {
            for part in ["GET /a", " HTTP/1.1\r\nHo", "st: x\r\n", "\r\n"] {
                c.write_all(part.as_bytes()).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
            c
        });
        let r = read_request(&mut s, Duration::from_secs(2)).unwrap();
        assert_eq!(r.path, "/a");
        drop(t.join());
    }

    #[test]
    fn oversized_head_is_refused() {
        let (mut c, mut s) = pair();
        let t = std::thread::spawn(move || {
            let big = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
            let _ = c.write_all(big.as_bytes());
            c
        });
        assert_eq!(read_request(&mut s, Duration::from_secs(2)), Err(ReadError::TooLarge));
        drop(t.join());
    }

    #[test]
    fn slowloris_times_out_at_the_deadline() {
        // The client keeps sending a byte every 50 ms and never finishes: each read
        // succeeds, but the head deadline still ends it.
        let (mut c, mut s) = pair();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop2 = stop.clone();
        let t = std::thread::spawn(move || {
            let _ = c.write_all(b"GET / HTTP/1.1\r\n");
            while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
                if c.write_all(b"X").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let t0 = Instant::now();
        assert_eq!(read_request(&mut s, Duration::from_millis(400)), Err(ReadError::Timeout));
        let took = t0.elapsed();
        assert!(took >= Duration::from_millis(400) && took < Duration::from_secs(2), "took {took:?}");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        t.join().unwrap();
    }

    #[test]
    fn silent_client_times_out_and_closed_client_is_quiet() {
        let (c, mut s) = pair();
        assert_eq!(read_request(&mut s, Duration::from_millis(150)), Err(ReadError::Timeout));
        drop(c);
        let (c, mut s) = pair();
        drop(c);
        assert_eq!(read_request(&mut s, Duration::from_millis(500)), Err(ReadError::Closed));
    }

    #[test]
    fn response_head() {
        let r = Response::text(404, "no").with_header("X-Test", "a\r\nInjected: 1");
        let h = String::from_utf8(head_bytes(&r)).unwrap();
        assert!(h.starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(h.contains("Content-Length: 3\r\n"));
        assert!(h.contains("X-Test: aInjected: 1\r\n"));
        assert!(!h.to_ascii_lowercase().contains("access-control"));
        assert!(h.contains("Content-Security-Policy: default-src 'none'"));
    }
}
