//! The hub against a temporary base directory with fake daemons publishing on
//! `observe.sock`: discovery, folding, history limits, closed sessions, `events.jsonl`
//! history, reconnecting with `since`, resync, experiments in the explored paths, the
//! browser stream, a browser that never reads, and the HTTP security checks over real
//! sockets.

mod common;

use common::*;
use ldb_viz::json::Json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const T: Duration = Duration::from_secs(10);

fn arr(j: &Json, k: &str) -> Vec<Json> {
    j.get(k).and_then(Json::as_arr).map(|a| a.to_vec()).unwrap_or_default()
}

fn cmd(argv: &[&str], id: &str) -> Json {
    Json::obj()
        .with("id", id)
        .with("client", 1u64)
        .with("argv", Json::Arr(argv.iter().map(|a| Json::from(*a)).collect()))
        .with("budget", 1500u64)
        .with("format", "text")
        .with("class", "read")
}

fn end(id: &str, text: &str) -> Json {
    Json::obj()
        .with("id", id)
        .with("exit", 0u64)
        .with("text", text)
        .with("text_cut", false)
        .with("tokens", (text.len() as u64).div_ceil(3))
        .with("cut", false)
        .with("handles", Json::Arr(vec![]))
        .with("ms", 1.0)
        .with("event", Json::Null)
}

fn publish_command(d: &FakeDaemon, id: &str, text: &str) {
    d.publish("command.start", cmd(&["status"], id));
    d.publish("command.end", end(id, text));
}

#[test]
fn discovers_folds_and_serves_a_session() {
    let base = temp_base("disc");
    let d = FakeDaemon::start(&base, "inventory", "1528-1764932690112", true);
    let n = d.publish_recording(&fixture_path("hand-inventory.events.jsonl"));
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("inventory").is_some_and(|s| s.u64_of("seq") == Some(d.seq()))), "folded all {n} events");
    // The hub folds events.jsonl first, then a subscriber thread sends the subscription
    // line: folding every event does not mean the line has arrived yet (under load it had
    // not, in 1 of 30 runs: the assertion on `subscription_lines` below saw none).
    assert!(wait_until(T, || !d.subscription_lines().is_empty()), "the hub subscribed");
    let s = h.session("inventory").unwrap();
    assert_eq!(s.str_of("status"), Some("live"));
    assert_eq!(s.str_of("id"), Some("inventory~1528-1764932690112"));
    assert_eq!(s.u64_of("commands_total"), Some(14));
    assert_eq!(s.str_of("latest_stop"), Some("e3"));
    assert_eq!(s.get("state").unwrap().str_of("state"), Some("stopped"));

    let st = h.state("inventory~1528-1764932690112");
    assert_eq!(arr(&st, "commands").len(), 14);
    assert_eq!(arr(&st, "stops").iter().map(|s| s.str_of("event").unwrap().to_string()).collect::<Vec<_>>(), ["e1", "e2", "e3"]);
    assert_eq!(arr(&st, "runs").len(), 2);
    assert_eq!(arr(&st, "notes").len(), 2);
    assert_eq!(arr(&st, "snapshots").len(), 3);
    assert_eq!(st.get("breakpoints").map(|b| arr(b, "breakpoints").len()), Some(2));
    // The command that produced e3 and where the next ones were issued.
    let cs = arr(&st, "commands");
    let cont = cs.iter().find(|c| c.get("start").and_then(|s| s.get("argv")).and_then(Json::as_arr).and_then(|a| a[0].as_str()) == Some("continue")).unwrap();
    assert_eq!(cont.str_of("at"), Some("e2"));
    assert_eq!(arr(cont, "stops").len(), 1);
    assert_eq!(arr(&st, "stops")[2].str_of("cmd"), cont.str_of("id"));
    // Exact text as the agent got it.
    assert!(cont.get("end").unwrap().str_of("text").unwrap().starts_with("e3 breakpoint b2 (hit 1) in t2 at 0x7ffff7ea97c0 free (libc.so.6)\n"));
    // The execution tree: runs 1 and 2, e2 and e3 in run 2, e3 produced by `continue`.
    let tree = st.get("tree").unwrap();
    let runs = arr(tree, "runs");
    assert_eq!(runs.len(), 2);
    let r2stops = arr(&runs[1], "stops");
    assert_eq!(r2stops.iter().map(|s| s.str_of("event").unwrap()).collect::<Vec<_>>(), ["e2", "e3"]);
    assert_eq!(r2stops[1].str_of("via"), cont.str_of("id"));
    assert_eq!(arr(&r2stops[1], "commands").len(), 2); // mem $rdi 16, note
    assert_eq!(arr(tree, "before_any_run").len(), 1); // open
    // Explored paths: main at the root (3 stops through it), restock below it with e2.
    let paths = arr(&st, "paths");
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].str_of("fn"), Some("main"));
    assert_eq!(paths[0].u64_of("n"), Some(3));
    let kids = arr(&paths[0], "kids");
    let restock = kids.iter().find(|k| k.str_of("fn") == Some("restock")).unwrap();
    assert_eq!(restock.u64_of("n"), Some(2));
    assert_eq!(arr(restock, "stops").iter().map(|s| s.as_str().unwrap()).collect::<Vec<_>>(), ["e2"]);
    assert_eq!(arr(restock, "lines").len(), 2); // 49 and 56
    // Snapshots by event.
    let snap = h.get_json("/api/v1/sessions/inventory~1528-1764932690112/snapshots/e3");
    assert_eq!(snap.str_of("event"), Some("e3"));
    assert_eq!(h.get("/api/v1/sessions/inventory~1528-1764932690112/snapshots/e9").status, 404);
    // The hub read events.jsonl first, then subscribed after its last seq; it sent nothing
    // but that subscription line to the daemon (F-88).
    assert_eq!(d.subscription_lines(), vec![format!("{{\"v\":1,\"since\":{},\"daemon\":\"1528-1764932690112\"}}", d.seq())]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(d.extra_bytes(), 0);
}

/// A `stop` event names the command that made it (`command`); the hub uses that rather
/// than inferring it, and infers only for events without it (older recordings).
#[test]
fn a_stop_is_attributed_to_the_command_it_names() {
    let base = temp_base("stopcmd");
    let d = FakeDaemon::start(&base, "s1", "30-1", false);
    let control = |argv: &[&str], id: &str| {
        let mut c = cmd(argv, id);
        c.set("class", "control");
        c
    };
    // c1 (`continue`) is the busy command of the latest state, c2 (`stepi`, from another
    // client) started after it: the inference would pick c1 for both stops.
    d.publish("command.start", control(&["continue"], "c1"));
    let busy = Json::obj().with("id", "c1").with("cmd", "continue").with("client", 1u64).with("since", 1.0).with("deadline", Json::Null);
    let state = Json::obj().with("state", "running").with("program", Json::Null).with("pid", 7u64).with("run", 1u64).with("event", Json::Null).with("reason", Json::Null).with("thread", Json::Null).with("threads", 1u64).with("breakpoints", 0u64).with("busy", busy);
    d.publish("state", state);
    d.publish("command.start", control(&["stepi"], "c2"));
    let stop = |e: &str| Json::obj().with("event", e).with("run", 1u64).with("pid", 7u64).with("reason", "step").with("text", format!("{e} stepped")).with("thread", "t1").with("pc", "0x1").with("where", Json::Null).with("threads", 1u64).with("detail", Json::obj()).with("fault", Json::Null);
    let mut e1 = stop("e1");
    e1.set("command", "c2");
    d.publish("stop", e1);
    d.publish("stop", stop("e2"));
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("s1").is_some_and(|s| s.u64_of("seq") == Some(d.seq()))));
    let st = h.state("s1~30-1");
    let stops = arr(&st, "stops");
    assert_eq!(stops.iter().map(|x| x.str_of("cmd").unwrap_or("-").to_string()).collect::<Vec<_>>(), ["c2", "c1"], "{}", st.to_line());
    let c2 = arr(&st, "commands").into_iter().find(|c| c.str_of("id") == Some("c2")).unwrap();
    assert_eq!(arr(&c2, "stops").iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>(), ["e1"]);
}

#[test]
fn sse_stream_resets_streams_live_and_resumes() {
    let base = temp_base("sse");
    let d = FakeDaemon::start(&base, "s1", "10-1", false);
    publish_command(&d, "c1", "first\n");
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("s1").is_some_and(|s| s.u64_of("commands_total") == Some(1))));

    let mut c = SseClient::open(h.port(), &h.tok(), "");
    assert_eq!(c.status, 200);
    assert!(c.head.contains("Content-Type: text/event-stream"));
    assert!(!c.head.to_ascii_lowercase().contains("access-control-"));
    let hello = c.until(|e| e.event == "hello").json();
    assert_eq!(hello.get("resume").and_then(Json::as_bool), Some(false));
    let reset = c.until(|e| e.event == "reset");
    let r = reset.json();
    assert_eq!(arr(&r, "sessions").len(), 1);
    assert_eq!(arr(&arr(&r, "sessions")[0], "commands").len(), 1);
    let reset_id: u64 = reset.id.unwrap().parse().unwrap();

    publish_command(&d, "c2", "second\n");
    let e = c.until(|e| e.event == "command" && e.json().get("command").unwrap().get("end").is_some_and(|x| !x.is_null()));
    let j = e.json();
    assert_eq!(j.get("command").unwrap().str_of("id"), Some("c2"));
    assert_eq!(j.get("command").unwrap().get("end").unwrap().str_of("text"), Some("second\n"));
    let last: u64 = e.id.unwrap().parse().unwrap();
    assert!(last > reset_id);
    drop(c);

    // Resume: only what came after the last id, no reset.
    publish_command(&d, "c3", "third\n");
    assert!(wait_until(T, || h.session("s1").is_some_and(|s| s.u64_of("commands_total") == Some(3))));
    let mut c = SseClient::open(h.port(), &h.tok(), &format!("Last-Event-ID: {last}\r\n"));
    let hello = c.until(|e| e.event == "hello").json();
    assert_eq!(hello.get("resume").and_then(Json::as_bool), Some(true));
    let first = c.next().unwrap();
    assert_ne!(first.event, "reset");
    assert_eq!(first.id.as_deref().map(|i| i.parse::<u64>().unwrap()), Some(last + 1));
    c.until(|e| e.event == "command" && e.data.contains("\"c3\""));
    drop(c);

    // The same with ?since= (what the page uses when it reconnects by itself).
    let mut c = SseClient::open(h.port(), &format!("{}&since={last}", h.tok()), "");
    assert_eq!(c.until(|e| e.event == "hello").json().get("resume").and_then(Json::as_bool), Some(true));
    drop(c);

    // An id this hub never gave (another hub instance): full state again.
    let mut c = SseClient::open(h.port(), &h.tok(), "Last-Event-ID: 99999999\r\n");
    assert_eq!(c.until(|e| e.event == "hello").json().get("resume").and_then(Json::as_bool), Some(false));
    let r = c.until(|e| e.event == "reset").json();
    assert_eq!(arr(&arr(&r, "sessions")[0], "commands").len(), 3);
}

#[test]
fn closed_sessions_stay_listed_and_history_loads_from_events_jsonl() {
    let base = temp_base("closed");
    let d = FakeDaemon::start(&base, "live1", "20-1", true);
    publish_command(&d, "c1", "x\n");
    // A finished session: only events.jsonl is left.
    let old = base.join("deadlock");
    ldb_viz::base::ensure_private_dir(&old).unwrap();
    std::fs::copy(fixture_path("hand-deadlock.events.jsonl"), old.join("events.jsonl")).unwrap();
    // A crashed daemon: the socket file is still there but nobody listens.
    let crashed = FakeDaemon::start(&base, "crashed", "30-1", true);
    publish_command(&crashed, "c1", "y\n");
    crashed.crash();
    std::thread::sleep(Duration::from_millis(100));

    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.sessions().len() == 3));
    let dl = h.session("deadlock").unwrap();
    assert_eq!(dl.str_of("status"), Some("closed"));
    assert_eq!(dl.str_of("source"), Some("history"));
    assert_eq!(dl.u64_of("commands_total"), Some(5));
    let st = h.state(dl.str_of("id").unwrap());
    assert_eq!(arr(&st, "snapshots").len(), 2);
    assert_eq!(arr(&st, "stops").len(), 2);
    // Every thread's backtrace merged: 4 per stop through the two lock waits and main.
    let roots = arr(&st, "paths");
    assert_eq!(roots.iter().map(|r| r.u64_of("n").unwrap()).sum::<u64>(), 6);
    let cr = h.session("crashed").unwrap();
    assert_eq!(cr.str_of("status"), Some("closed"));
    assert_eq!(cr.u64_of("commands_total"), Some(1));
    assert_eq!(h.session("live1").unwrap().str_of("status"), Some("live"));

    // The live daemon exits: closed within a couple of seconds, still listed.
    d.exit();
    assert!(wait_until(T, || h.session("live1").is_some_and(|s| s.str_of("status") == Some("closed"))));
    assert_eq!(h.sessions().len(), 3);

    // A new daemon life of the same session: a new entry, the old one stays closed.
    let d2 = FakeDaemon::start(&base, "live1", "21-2", true);
    publish_command(&d2, "c1", "new life\n");
    assert!(wait_until(T, || h.sessions().iter().filter(|s| s.str_of("name") == Some("live1")).count() == 2));
    let lives: Vec<Json> = h.sessions().into_iter().filter(|s| s.str_of("name") == Some("live1")).collect();
    assert!(lives.iter().any(|s| s.str_of("daemon") == Some("20-1") && s.str_of("status") == Some("closed")));
    assert!(wait_until(T, || h.sessions().iter().any(|s| s.str_of("daemon") == Some("21-2") && s.str_of("status") == Some("live"))));
}

#[test]
fn reconnects_with_since_and_daemon_without_duplicates() {
    let base = temp_base("recon");
    let d = FakeDaemon::start(&base, "r1", "40-1", true);
    for i in 1..=5 {
        publish_command(&d, &format!("c{i}"), "x\n");
    }
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("r1").is_some_and(|s| s.u64_of("seq") == Some(10))));
    assert!(wait_until(T, || d.subscribers() == 1));
    // The daemon drops the hub (as for a subscriber that fell behind).
    d.drop_subscribers();
    for i in 6..=8 {
        publish_command(&d, &format!("c{i}"), "y\n");
    }
    assert!(wait_until(T, || h.session("r1").is_some_and(|s| s.u64_of("seq") == Some(16))));
    let lines = d.subscription_lines();
    // The first subscription came after the hub read events.jsonl (10 events).
    assert_eq!(lines[0], "{\"v\":1,\"since\":10,\"daemon\":\"40-1\"}");
    assert!(lines[1].starts_with("{\"v\":1,\"since\":1"), "{lines:?}");
    assert!(lines[1].contains("\"daemon\":\"40-1\""));
    let s = h.session("r1").unwrap();
    assert_eq!(s.u64_of("commands_total"), Some(8));
    assert_eq!(s.str_of("status"), Some("live"));
    assert_eq!(d.extra_bytes(), 0);
}

#[test]
fn resync_fills_the_gap_from_events_jsonl() {
    let base = temp_base("resync");
    let d = FakeDaemon::start(&base, "rs", "50-1", true);
    publish_command(&d, "c1", "a\n");
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("rs").is_some_and(|s| s.u64_of("seq") == Some(2))));
    assert!(wait_until(T, || d.subscribers() == 1));
    {
        // While the hub is away, the daemon publishes more than its ring keeps.
        let _g = d.gate.lock().unwrap();
        d.drop_subscribers();
        for i in 2..=30 {
            publish_command(&d, &format!("c{i}"), "b\n");
        }
        d.publish("state", Json::obj().with("state", "stopped").with("run", 1u64).with("event", "e1").with("busy", Json::Null));
        d.set_ring_from(55);
    }
    assert!(wait_until(T, || h.session("rs").is_some_and(|s| s.u64_of("seq") == Some(61))));
    let s = h.session("rs").unwrap();
    assert_eq!(s.u64_of("resyncs"), Some(1));
    assert_eq!(s.u64_of("commands_total"), Some(30), "the gap was filled from events.jsonl");
    assert_eq!(s.get("state").unwrap().str_of("state"), Some("stopped"));
    // And the stream continues after resync.newest.
    publish_command(&d, "c31", "c\n");
    assert!(wait_until(T, || h.session("rs").is_some_and(|s| s.u64_of("commands_total") == Some(31))));
}

#[test]
fn history_limits() {
    let base = temp_base("limits");
    let d = FakeDaemon::start(&base, "big", "60-1", false);
    for i in 1..=2100 {
        publish_command(&d, &format!("c{i}"), "z\n");
    }
    for i in 1..=60 {
        let e = format!("e{i}");
        d.publish("stop", Json::obj().with("event", e.as_str()).with("run", 1u64).with("reason", "step").with("text", format!("{e} step")).with("thread", "t1"));
        let frames = Json::obj().with("t1", Json::Arr(vec![Json::obj().with("id", "f0").with("pc", "0x1").with("fn", format!("f{}", i % 3)).with("file", "a.c").with("line", i as u64)]));
        d.publish("snapshot", Json::obj().with("event", e.as_str()).with("focus", "t1").with("frames", frames));
    }
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("big").is_some_and(|s| s.u64_of("seq") == Some(4320))));
    let s = h.session("big").unwrap();
    assert_eq!(s.u64_of("commands_total"), Some(2100));
    let st = h.state(s.str_of("id").unwrap());
    let cs = arr(&st, "commands");
    assert_eq!(cs.len(), 2000);
    assert_eq!(cs[0].str_of("id"), Some("c101"));
    assert_eq!(st.u64_of("commands_dropped"), Some(100));
    let snaps = arr(&st, "snapshots");
    assert_eq!(snaps.len(), 50);
    assert_eq!(snaps[0].as_str(), Some("e11"));
    assert_eq!(arr(&st, "stops").len(), 60);
    let id = s.str_of("id").unwrap().to_string();
    assert_eq!(h.get(&format!("/api/v1/sessions/{id}/snapshots/e10")).status, 404);
    assert_eq!(h.get(&format!("/api/v1/sessions/{id}/snapshots/e11")).status, 200);
    // Every stop still counts in the explored paths, evicted snapshots included.
    assert_eq!(arr(&st, "paths").iter().map(|n| n.u64_of("n").unwrap()).sum::<u64>(), 60);
}

#[test]
fn a_browser_that_never_reads_does_not_hold_up_intake() {
    let base = temp_base("slow");
    let d = FakeDaemon::start(&base, "slow", "70-1", false);
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || d.subscribers() == 1));
    // A client that opens the stream and never reads a byte.
    let mut stuck = TcpStream::connect(("127.0.0.1", h.port())).unwrap();
    write!(stuck, "GET /api/v1/stream?{} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", h.tok(), h.port()).unwrap();
    // And a client that reads everything.
    let mut good = SseClient::open(h.port(), &h.tok(), "");
    let reader = std::thread::spawn(move || {
        let mut n = 0;
        while let Some(e) = good.next() {
            if e.event == "snapshot" {
                n += 1;
                if n == 400 {
                    break;
                }
            }
        }
        n
    });
    std::thread::sleep(Duration::from_millis(200));
    // 400 snapshots of about 200 KB: 80 MB, far more than socket buffers and the ring.
    let pad = "x".repeat(200_000);
    let t0 = Instant::now();
    for i in 1..=400 {
        let e = format!("e{i}");
        d.publish("stop", Json::obj().with("event", e.as_str()).with("run", 1u64).with("reason", "step").with("text", "step"));
        d.publish("snapshot", Json::obj().with("event", e.as_str()).with("focus", "t1").with("pad", pad.as_str()));
    }
    let publish_time = t0.elapsed();
    assert!(wait_until(Duration::from_secs(60), || h.session("slow").is_some_and(|s| s.u64_of("seq") == Some(800))), "the hub ingested everything");
    let ingest_time = t0.elapsed();
    assert_eq!(reader.join().unwrap(), 400, "the reading client got every snapshot");
    // The stuck client is dropped: what it can still read ends long before 80 MB.
    stuck.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut total = 0usize;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match stuck.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) => panic!("the stuck client was not dropped: {e} after {total} bytes"),
        }
    }
    assert!(total < 60_000_000, "stuck client read {total} bytes");
    eprintln!("publish {publish_time:?}, ingest {ingest_time:?}, stuck client got {total} bytes before being dropped");
}

#[test]
fn http_checks_over_the_wire() {
    let base = temp_base("http");
    let mut lim = quick_limits();
    lim.max_conns = 6;
    let h = TestHub::start(&base, vec![], lim);
    let p = h.port();
    let tok = h.tok();
    // Non-GET: 405 with Allow: GET, even with the token.
    for m in ["POST", "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH"] {
        let r = request(p, &format!("{m} /api/v1/sessions?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nContent-Length: 0\r\n\r\n"));
        assert_eq!(r.status, 405, "{m}");
        assert_eq!(r.header("Allow").as_deref(), Some("GET"));
    }
    // A body is refused outright.
    assert_eq!(request(p, &format!("POST /api/v1/sessions?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nContent-Length: 5\r\n\r\nhello")).status, 400);
    // Token and Host.
    assert_eq!(request(p, &format!("GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status, 403);
    assert_eq!(request(p, &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status, 403);
    assert_eq!(request(p, &format!("GET /api/v1/stream HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status, 403);
    assert_eq!(request(p, &format!("GET /api/v1/sessions?{tok} HTTP/1.1\r\nHost: attacker.example:{p}\r\n\r\n")).status, 403);
    assert_eq!(request(p, &format!("GET /api/v1/sessions?{tok} HTTP/1.1\r\n\r\n")).status, 403);
    assert_eq!(request(p, &format!("GET /api/v1/sessions?{tok} HTTP/1.1\r\nHost: localhost:{p}\r\n\r\n")).status, 200);
    assert_eq!(request(p, &format!("GET /nothing?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status, 404);
    // The page: CSP with a nonce, a strict cookie, no CORS.
    let r = request(p, &format!("GET /?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n"));
    assert_eq!(r.status, 200);
    let csp = r.header("Content-Security-Policy").unwrap();
    assert!(csp.starts_with("default-src 'none'; script-src 'nonce-") && csp.contains("connect-src 'self'"), "{csp}");
    let nonce = csp.split("'nonce-").nth(1).unwrap().split('\'').next().unwrap();
    assert!(r.body.contains(&format!("<script nonce=\"{nonce}\">")));
    assert!(!r.body.contains("https://") && !r.body.contains("http://"), "the page loads nothing from the network");
    let cookie = r.header("Set-Cookie").unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    assert!(!r.head.to_ascii_lowercase().contains("access-control-"));
    let kv = cookie.split(';').next().unwrap();
    assert_eq!(request(p, &format!("GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nCookie: {kv}\r\n\r\n")).status, 200);
    // Malformed, oversized, slow.
    assert_eq!(request(p, "GARBAGE\r\n\r\n").status, 400);
    let big = format!("GET /?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nX-Big: {}\r\n\r\n", "a".repeat(20_000));
    assert_eq!(request(p, &big).status, 431);
    let t0 = Instant::now();
    let mut slow = TcpStream::connect(("127.0.0.1", p)).unwrap();
    slow.write_all(b"GET / HTTP/1.1\r\nHost: 127.0").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let _ = slow.write_all(b".0.1");
    slow.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let r = read_response(slow);
    assert_eq!(r.status, 408);
    assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());
    // Connection limit: idle connections take every slot; the next one gets 503 at once,
    // and slots come back once the idle ones time out. The connections above hold their
    // slots a moment after answering (a polite close drains them): under load they were
    // still counted when the idle ones came, some idle ones got the 503 instead, and the
    // probe got a free slot (6 of 20 runs of this suite with 64 busy loops on 32 cores).
    // Start from no connection and probe once the 6 idle ones hold their slots.
    let conns = || h.run.server.conns.load(std::sync::atomic::Ordering::SeqCst);
    assert!(wait_until(T, || conns() == 0), "earlier connections end");
    let idle: Vec<TcpStream> = (0..6).map(|_| TcpStream::connect(("127.0.0.1", p)).unwrap()).collect();
    assert!(wait_until(T, || conns() == 6), "the idle connections hold every slot");
    assert_eq!(request(p, &format!("GET /api/v1/sessions?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status, 503);
    assert!(wait_until(T, || request(p, &format!("GET /api/v1/sessions?{tok} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).status == 200));
    drop(idle);
}

#[test]
fn fixture_mode_replays_privately() {
    let base = temp_base("fix");
    let h = TestHub::start(&base, vec![fixture_path("hand-inventory.events.jsonl")], quick_limits());
    assert_eq!(h.get("/?fixture=hand-inventory").status, 200);
    assert_eq!(h.get("/?fixture=nope").status, 404);
    let mut c = SseClient::open(h.port(), &format!("{}&fixture=hand-inventory&speed=max", h.tok()), "");
    let mut cmds = std::collections::HashSet::new();
    let mut snaps = 0;
    loop {
        let e = c.next().unwrap();
        match e.event.as_str() {
            "command" => {
                cmds.insert(e.json().get("command").unwrap().str_of("id").unwrap().to_string());
            }
            "snapshot" => snaps += 1,
            "replay" => break,
            _ => {}
        }
    }
    assert_eq!(cmds.len(), 14);
    assert_eq!(snaps, 3);
    // The replay is private: the hub's own state has no sessions.
    assert!(h.sessions().is_empty());
}

#[test]
fn binary_handshake_lock_and_clean_exit() {
    let base = temp_base("bin");
    let exe = env!("CARGO_BIN_EXE_ldb-viz");
    let mut child = std::process::Command::new(exe)
        .args(["--port", "0", "--base"])
        .arg(&base)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while out.read(&mut b).unwrap() == 1 && b[0] != b'\n' {
        line.push(b[0]);
    }
    let url = String::from_utf8(line).unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.contains("/?token="), "{url}");
    let hj = base.join("hub.json");
    let j = Json::parse(std::fs::read_to_string(&hj).unwrap().trim()).unwrap();
    assert_eq!(j.u64_of("v"), Some(1));
    assert_eq!(j.u64_of("pid"), Some(u64::from(child.id())));
    assert_eq!(j.str_of("url"), Some(url.as_str()));
    // Started without a terminal (stdin /dev/null, as `ldb viz` starts it): it leads its
    // own session (setsid), out of the starter's process group.
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).unwrap();
    let fields: Vec<&str> = stat[stat.rfind(')').unwrap() + 2..].split(' ').collect();
    assert_eq!(fields[3], child.id().to_string(), "session id of the hub: {stat}");
    assert_eq!(fields[2], child.id().to_string(), "process group of the hub: {stat}");
    let token = j.str_of("token").unwrap();
    assert_eq!(token.len(), 32);
    assert!(token.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert!(j.get("started").and_then(Json::as_f64).is_some());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&hj).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(base.join("hub.lock")).unwrap().permissions().mode() & 0o777, 0o600);
    let port = j.u64_of("port").unwrap() as u16;
    let r = request(port, &format!("GET /api/v1/sessions?token={token} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    assert_eq!(r.status, 200);
    // A second hub for the same base: exit code 3, hub.json untouched.
    let before = std::fs::read(&hj).unwrap();
    let second = std::process::Command::new(exe).args(["--port", "0", "--base"]).arg(&base).stdin(std::process::Stdio::null()).output().unwrap();
    assert_eq!(second.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&second.stdout).trim(), url);
    assert_eq!(std::fs::read(&hj).unwrap(), before);
    // SIGTERM: clean exit, announcement removed.
    ldb_sys::kill(child.id() as i32, ldb_sys::SIGTERM).unwrap();
    let st = child.wait().unwrap();
    assert_eq!(st.code(), Some(0));
    assert!(!hj.exists());
}

#[test]
fn recorded_streams_fold_as_recorded() {
    // The daemon's recordings (docs/examples/viz) when present, else the hand-written ones.
    for path in recorded_or_hand() {
        let evs = lines_of(&path);
        let count = |t: &str| evs.iter().filter(|e| e.str_of("type") == Some(t)).count();
        let base = temp_base("rec");
        let d = FakeDaemon::start(&base, "rec", "80-1", true);
        d.publish_recording(&path);
        let h = TestHub::start(&base, vec![], quick_limits());
        assert!(wait_until(T, || h.session("rec").is_some_and(|s| s.u64_of("seq") == Some(d.seq()))), "{}", path.display());
        let s = h.session("rec").unwrap();
        let st = h.state(s.str_of("id").unwrap());
        assert_eq!(arr(&st, "commands").len(), count("command.start"), "{}", path.display());
        assert!(arr(&st, "commands").iter().all(|c| c.get("end").is_some_and(|e| !e.is_null())));
        assert_eq!(arr(&st, "stops").len(), count("stop"));
        assert_eq!(arr(&st, "snapshots").len(), count("snapshot"));
        assert_eq!(arr(&st, "notes").len(), count("note"));
        assert_eq!(arr(&st, "runs").len(), evs.iter().filter(|e| e.str_of("type") == Some("run") && e.get("data").unwrap().str_of("event") == Some("start")).count());
        // Every stop but those of commands issued with no stop yet hangs off a command.
        assert!(arr(&st, "stops").iter().all(|x| x.str_of("cmd").is_some()), "{}: every stop has the command that produced it", path.display());
        let last_state = evs.iter().rev().find(|e| e.str_of("type") == Some("state")).unwrap().get("data").unwrap().str_of("state").unwrap().to_string();
        assert_eq!(s.get("state").unwrap().str_of("state"), Some(last_state.as_str()));
        if last_state == "closed" {
            assert_eq!(s.str_of("status"), Some("closed"));
        }
        assert!(!arr(&st, "paths").is_empty());
    }
}

#[test]
fn follows_a_session_without_observe_sock_through_its_file() {
    // A daemon whose socket path would be too long runs without observe.sock and still
    // writes events.jsonl: the hub folds the file and the lines it gains.
    let base = temp_base("file");
    let dir = base.join("fileonly");
    ldb_viz::base::ensure_private_dir(&dir).unwrap();
    let line = |seq: u64, ty: &str, data: Json| {
        Json::obj().with("v", 1u64).with("session", "fileonly").with("daemon", "90-1").with("seq", seq).with("ts", 1.0 + seq as f64).with("type", ty).with("data", data).to_line() + "\n"
    };
    let mut f = std::fs::File::create(dir.join("events.jsonl")).unwrap();
    f.write_all(line(1, "command.start", cmd(&["status"], "c1")).as_bytes()).unwrap();
    f.write_all(line(2, "command.end", end("c1", "one\n")).as_bytes()).unwrap();
    let h = TestHub::start(&base, vec![], quick_limits());
    assert!(wait_until(T, || h.session("fileonly").is_some_and(|s| s.u64_of("commands_total") == Some(1))));
    // A partial line is left for later; complete lines are folded within a scan or two.
    let l3 = line(3, "command.start", cmd(&["bt"], "c2"));
    f.write_all(l3[..10].as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    f.write_all(l3[10..].as_bytes()).unwrap();
    f.write_all(line(4, "command.end", end("c2", "two\n")).as_bytes()).unwrap();
    assert!(wait_until(T, || h.session("fileonly").is_some_and(|s| s.u64_of("commands_total") == Some(2) && s.u64_of("seq") == Some(4))));
    let s = h.session("fileonly").unwrap();
    assert_eq!(s.str_of("status"), Some("closed"));
    assert_eq!(h.get_json(&format!("/api/v1/sessions/{}/state", s.str_of("id").unwrap())).get("commands").and_then(Json::as_arr).unwrap().len(), 2);
}

/// An `experiment` event (PRD F-89): its probes' call paths are merged into the explored
/// paths with hit counts, the stop counts stay as they were, the probe that ends each path
/// marks its node, and the experiment is kept in the session's state. Folded once: the
/// same experiment again (a resync copy) changes nothing.
#[test]
fn experiment_hits_feed_the_explored_paths() {
    let frame = |f: &str, file: Option<&str>, line: Option<u64>, inlined: bool, module: &str| {
        Json::obj().with("fn", f).with("file", file.map(Json::from).unwrap_or(Json::Null)).with("line", line.map(Json::from).unwrap_or(Json::Null)).with("inlined", inlined).with("module", module)
    };
    let path = |count: u64, hit: &str, frames: Vec<Json>| Json::obj().with("count", count).with("hit", hit).with("frames", Json::Arr(frames));
    let p1 = Json::obj()
        .with("id", "p1")
        .with("at", "total")
        .with("where", "total (inventory.c:63)")
        .with("hits", 42u64)
        .with("recorded", 42u64)
        .with("depth", 3u64)
        .with(
            "paths",
            Json::Arr(vec![
                // Through the frames of stop e1.
                path(30, "x1.1", vec![
                    frame("main", Some("inventory.c"), Some(86), false, "inventory"),
                    frame("report", Some("/work/inventory.c"), Some(68), true, "inventory"),
                    frame("total", Some("inventory.c"), Some(63), false, "inventory"),
                ]),
                // Through those of e3 (free has no source: keyed by its module).
                path(12, "x1.7", vec![
                    frame("main", Some("inventory.c"), Some(85), false, "inventory"),
                    frame("restock", Some("inventory.c"), Some(56), true, "inventory"),
                    frame("free", None, None, false, "/usr/lib64/libc.so.6"),
                ]),
            ]),
        );
    // A probe without a backtrace digest: its own frame only.
    let mut partial = path(5, "x1.2", vec![frame("total", Some("inventory.c"), Some(63), false, "inventory")]);
    partial.set("partial", true);
    let p2 = Json::obj().with("id", "p2").with("name", "t").with("at", "total").with("where", "total (inventory.c:63)").with("hits", 9u64).with("recorded", 5u64).with("depth", 0u64).with("paths", Json::Arr(vec![partial]));
    let exp = Json::obj()
        .with("id", "x1")
        .with("text", "probe total\nbacktrace 3\nprobe total as t\nif n > 2")
        .with("event", "e4")
        .with("hits", 51u64)
        .with("recorded", 47u64)
        .with("seconds", 0.25)
        .with("reason", "exited")
        .with("ended", "the program exited with code 0")
        .with("probes", Json::Arr(vec![p1, p2]))
        .with("unknown_field", "ignored");
    let progress = Json::obj().with("id", "x1").with("elapsed", 1.0).with("hits", 20u64).with("recorded", 18u64).with("probes", Json::Arr(vec![]));

    let base = temp_base("exp");
    let d = FakeDaemon::start(&base, "inventory", "90-1", true);
    d.publish_recording(&fixture_path("hand-inventory.events.jsonl"));
    let h = TestHub::start(&base, vec![], quick_limits());
    let id = "inventory~90-1";
    assert!(wait_until(T, || h.session("inventory").is_some_and(|s| s.u64_of("seq") == Some(d.seq()))));
    let node = |nodes: &[Json], f: &str| nodes.iter().find(|n| n.str_of("fn") == Some(f)).cloned().unwrap_or_else(|| panic!("no node {f} in {}", Json::Arr(nodes.to_vec()).to_line()));
    let counts = |st: &Json| {
        let main = node(&arr(st, "paths"), "main");
        let report = node(&arr(&main, "kids"), "report");
        let total = node(&arr(&report, "kids"), "total");
        let restock = node(&arr(&main, "kids"), "restock");
        let free = node(&arr(&restock, "kids"), "free");
        [&main, &report, &total, &restock, &free].map(|n| (n.u64_of("n").unwrap(), n.u64_of("hits").unwrap(), arr(n, "probes").iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>()))
    };
    let before = counts(&h.state(id));
    assert_eq!(before.iter().map(|c| c.1).collect::<Vec<_>>(), [0, 0, 0, 0, 0], "no probe hits yet");

    // While it runs: the latest progress in the session header.
    d.publish("experiment.progress", progress.clone());
    assert!(wait_until(T, || h.session("inventory").is_some_and(|s| s.get("experiment_running").and_then(|p| p.str_of("id")) == Some("x1"))));
    d.publish("experiment", exp.clone());
    assert!(wait_until(T, || h.session("inventory").is_some_and(|s| s.u64_of("experiments_total") == Some(1))));
    let s = h.session("inventory").unwrap();
    assert!(s.get("experiment_running").unwrap().is_null(), "the experiment event ends the progress");
    let st = h.state(id);
    let after = counts(&st);
    // Stop counts unchanged; hits along both paths; marks at their innermost nodes.
    for (b, a) in before.iter().zip(&after) {
        assert_eq!(b.0, a.0, "stop counts are unchanged: {}", st.get("paths").unwrap().to_line());
    }
    assert_eq!(after.iter().map(|c| c.1).collect::<Vec<_>>(), [42, 30, 30, 12, 12]);
    assert_eq!(after[2].2, ["x1.p1 ×30"]);
    assert_eq!(after[4].2, ["x1.p1 ×12"]);
    assert!(after[0].2.is_empty() && after[1].2.is_empty() && after[3].2.is_empty());
    // The probe without a digest: a root-level node of its own frame.
    let roots = arr(&st, "paths");
    let lone = roots.iter().find(|n| n.str_of("fn") == Some("total")).expect("a root node for p2");
    assert_eq!((lone.u64_of("n"), lone.u64_of("hits")), (Some(0), Some(5)));
    assert_eq!(arr(lone, "probes")[0].as_str(), Some("x1.p2 ×5"));
    assert_eq!(arr(lone, "lines")[0].as_u64(), Some(63));
    // The experiment is kept, without its frames.
    let exps = arr(&st, "experiments");
    assert_eq!(exps.len(), 1);
    assert_eq!((exps[0].str_of("id"), exps[0].u64_of("hits"), exps[0].str_of("reason")), (Some("x1"), Some(51), Some("exited")));
    let probes = arr(&exps[0], "probes");
    assert_eq!(probes.iter().map(|p| p.u64_of("paths").unwrap()).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(probes[1].str_of("name"), Some("t"));

    // The same experiment again changes nothing.
    d.publish("experiment", exp.clone());
    let seq = d.seq();
    assert!(wait_until(T, || h.session("inventory").is_some_and(|s| s.u64_of("seq") == Some(seq))));
    let st2 = h.state(id);
    assert_eq!(counts(&st2), after);
    assert_eq!(arr(&st2, "experiments").len(), 1);
    assert_eq!(st2.get("paths").unwrap().to_line(), st.get("paths").unwrap().to_line());
}

/// Folding directly: a copy of an `experiment` event folded after a `resync` (whose
/// copies, with older `seq`, are folded) is not counted twice.
#[test]
fn an_experiment_copied_after_a_resync_is_folded_once() {
    use ldb_viz::fold::{Origin, State};
    let ev = |seq: u64, ty: &str, data: Json| Json::obj().with("v", 1u64).with("session", "s").with("daemon", "1-1").with("seq", seq).with("ts", 1.0).with("type", ty).with("data", data);
    let f = |name: &str| Json::obj().with("fn", name).with("file", "a.c").with("line", 3u64).with("inlined", false);
    let probe = Json::obj().with("id", "p1").with("at", "g").with("hits", 7u64).with("recorded", 7u64).with("depth", 2u64).with("paths", Json::Arr(vec![Json::obj().with("count", 7u64).with("hit", "x1.1").with("frames", Json::Arr(vec![f("main"), f("g")]))]));
    let exp = Json::obj().with("id", "x1").with("hits", 7u64).with("recorded", 7u64).with("probes", Json::Arr(vec![probe]));
    let mut st = State::default();
    let o = Origin::live("/tmp/nowhere/s");
    st.ingest(&o, &ev(1, "experiment", exp.clone()));
    st.ingest(&o, &ev(0, "resync", Json::obj().with("asked", 0u64).with("oldest", 1u64).with("newest", 3u64)));
    st.ingest(&o, &ev(1, "experiment", exp));
    let s = st.find("s~1-1").unwrap();
    assert_eq!(s.experiments.len(), 1);
    assert_eq!(s.paths.len(), 1);
    assert_eq!((s.paths[0].hits, s.paths[0].n), (7, 0));
    assert_eq!(s.paths[0].kids[0].probes, ["x1.p1 ×7"]);
}

/// Probe call paths and stop backtraces follow one rule for the frames below `main`: left
/// out (`ldb bt` hides them). A stop at `g` and probe hits on `g` through the same calls
/// are one branch under one root `main`, also for a path that still has the C runtime's
/// frames (a recording from a daemon that sent them).
#[test]
fn probe_paths_and_stop_backtraces_share_the_root_main() {
    use ldb_viz::fold::{Origin, State};
    let ev = |seq: u64, ty: &str, data: Json| Json::obj().with("v", 1u64).with("session", "s").with("daemon", "1-1").with("seq", seq).with("ts", 1.0).with("type", ty).with("data", data);
    let src = |name: &str, line: u64| Json::obj().with("fn", name).with("file", "a.c").with("line", line).with("inlined", false);
    let libc = |name: &str| Json::obj().with("fn", name).with("file", Json::Null).with("line", Json::Null).with("inlined", false).with("module", "libc.so.6");
    let below = |mut f: Json, b: bool| {
        f.set("below_main", b);
        f
    };
    let snap = Json::obj().with("event", "e1").with("focus", "t1").with("threads", Json::Arr(vec![Json::obj().with("id", "t1")])).with(
        "frames",
        Json::obj().with("t1", Json::Arr(vec![below(src("g", 3), false), below(src("main", 9), false), below(libc("__libc_start_call_main"), true), below(libc("__libc_start_main_impl"), true), below(libc("_start"), true)])),
    );
    let path = |count: u64, frames: Vec<Json>| Json::obj().with("count", count).with("hit", "x1.1").with("frames", Json::Arr(frames));
    let probe = Json::obj().with("id", "p1").with("at", "g").with("hits", 5u64).with("recorded", 5u64).with("depth", 4u64).with(
        "paths",
        Json::Arr(vec![path(3, vec![src("main", 9), src("g", 3)]), path(2, vec![libc("__libc_start_main_impl"), libc("__libc_start_call_main"), src("main", 9), src("g", 3)])]),
    );
    let exp = Json::obj().with("id", "x1").with("hits", 5u64).with("recorded", 5u64).with("probes", Json::Arr(vec![probe]));
    let mut st = State::default();
    let o = Origin::live("/tmp/nowhere/s");
    st.ingest(&o, &ev(1, "stop", Json::obj().with("event", "e1").with("reason", "breakpoint").with("thread", "t1")));
    st.ingest(&o, &ev(2, "snapshot", snap));
    st.ingest(&o, &ev(3, "experiment", exp));
    let s = st.find("s~1-1").unwrap();
    let roots: Vec<&str> = s.paths.iter().map(|n| n.func.as_str()).collect();
    assert_eq!(roots, ["main"], "one root");
    let main = &s.paths[0];
    assert_eq!((main.n, main.hits), (1, 5));
    assert_eq!(main.kids.len(), 1);
    let g = &main.kids[0];
    assert_eq!((g.func.as_str(), g.n, g.hits), ("g", 1, 5));
    assert_eq!(g.probes, ["x1.p1 ×3", "x1.p1 ×2"]);
}

/// The recording of a session that `ldb set` and `ldb call` modified and that stopped at
/// watchpoints (tests/fixtures/watch-modified.events.jsonl) folds into a state the page
/// can mark: `state.modified` with its counts, the watchpoints with the breakpoints, and
/// each watchpoint stop's old and new value and writing instruction.
#[test]
fn modified_sessions_and_watchpoints_reach_the_page() {
    use ldb_viz::fold::{Origin, State};
    let mut st = State::default();
    let o = Origin::live("/tmp/nowhere/ledger");
    for ev in lines_of(&fixture_path("watch-modified.events.jsonl")) {
        st.ingest(&o, &ev);
    }
    let s = &st.sessions[0];
    let m = s.state.get("modified").expect("state.modified");
    assert_eq!((m.u64_of("set"), m.u64_of("call")), (Some(1), Some(1)));
    let w = s.breakpoints.get("watchpoints").and_then(Json::as_arr).expect("watchpoints in the breakpoints event");
    assert_eq!((w[0].str_of("id"), w[0].str_of("expr"), w[0].u64_of("hits")), (Some("w1"), Some("balance"), Some(3)));
    let full = s.full();
    let stops = full.get("stops").and_then(Json::as_arr).unwrap();
    let watch: Vec<(String, String, String)> = stops
        .iter()
        .filter_map(|x| x.get("data"))
        .filter(|d| d.str_of("reason") == Some("watchpoint"))
        .map(|d| {
            let x = d.get("detail").unwrap();
            (x.str_of("old").unwrap().to_string(), x.str_of("new").unwrap().to_string(), x.str_of("insn_addr").unwrap().to_string())
        })
        .collect();
    let want = [("100", "90"), ("90", "79"), ("1000", "988")].map(|(a, b)| (a.to_string(), b.to_string(), "0x401155".to_string()));
    assert_eq!(watch, want);
}
