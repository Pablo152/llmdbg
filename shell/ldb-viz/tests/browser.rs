//! The page in headless Chromium, in fixture mode: load it, wait for the replay to finish,
//! and check the DOM against the recording (session list, current stop, a register value, a
//! stack word, the agent's commands), then take a screenshot per fixture.
//!
//! Gated: runs only with `LDB_VIZ_BROWSER=1` (Chromium is a test-only tool, decision D3):
//!
//! ```text
//! LDB_VIZ_BROWSER=1 [LDB_VIZ_CHROMIUM=/usr/sbin/chromium-browser] [LDB_VIZ_SHOTS=dir] \
//!     cargo test -p ldb-viz --test browser -- --nocapture
//! ```
//!
//! The recordings are `docs/examples/viz/*.events.jsonl` when they exist, else the
//! hand-written fixtures in `tests/fixtures`. Chromium is driven over the DevTools protocol
//! on a pipe (`--remote-debugging-pipe`: commands on fd 3, replies on fd 4, NUL-terminated
//! JSON), which `/bin/sh` wires to the child's stdin and stdout, so the test needs nothing
//! but the standard library.

mod common;

use common::*;
use ldb_viz::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Cdp {
    child: Child,
    w: ChildStdin,
    rx: mpsc::Receiver<Json>,
    id: u64,
    session: Option<String>,
    exceptions: Vec<String>,
}

impl Cdp {
    fn launch(chrome: &str, profile: &Path) -> Cdp {
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg("exec \"$0\" --headless=new --no-sandbox --disable-gpu --no-first-run --hide-scrollbars --remote-debugging-pipe --user-data-dir=\"$1\" --window-size=1500,1300 about:blank 3<&0 4>&1 0</dev/null 1>/dev/null 2>/dev/null")
            .arg(chrome)
            .arg(profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("cannot start chromium");
        let w = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(out);
            loop {
                let mut buf = Vec::new();
                match r.read_until(0, &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                buf.pop();
                if let Ok(j) = Json::parse(&String::from_utf8_lossy(&buf)) {
                    if tx.send(j).is_err() {
                        break;
                    }
                }
            }
        });
        Cdp { child, w, rx, id: 0, session: None, exceptions: Vec::new() }
    }

    fn call(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        let mut m = Json::obj().with("id", self.id).with("method", method).with("params", params);
        if let Some(s) = &self.session {
            m.set("sessionId", s.as_str());
        }
        self.w.write_all(m.to_line().as_bytes()).unwrap();
        self.w.write_all(b"\0").unwrap();
        self.w.flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let j = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("no answer to {method}"));
            if j.u64_of("id") == Some(self.id) {
                if let Some(e) = j.get("error") {
                    panic!("{method}: {}", e.to_line());
                }
                return j.get("result").cloned().unwrap_or(Json::Null);
            }
            if j.str_of("method") == Some("Runtime.exceptionThrown") {
                self.exceptions.push(j.get("params").map(Json::to_line).unwrap_or_default());
            }
        }
    }

    fn eval(&mut self, js: &str) -> Json {
        let r = self.call("Runtime.evaluate", Json::obj().with("expression", js).with("returnByValue", true));
        r.get("result").and_then(|r| r.get("value")).cloned().unwrap_or(Json::Null)
    }

    fn wait_for(&mut self, js: &str, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if self.eval(js).as_bool() == Some(true) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

impl Drop for Cdp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn b64decode(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let b: Vec<u8> = s.bytes().filter(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/').collect();
    let mut out = Vec::with_capacity(b.len() * 3 / 4);
    for ch in b.chunks(4) {
        let v: Vec<u32> = ch.iter().map(|&c| u32::from(val(c))).collect();
        let n = v.iter().enumerate().fold(0u32, |a, (i, x)| a | (x << (18 - 6 * i)));
        out.push((n >> 16) as u8);
        if ch.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if ch.len() > 3 {
            out.push(n as u8);
        }
    }
    out
}

/// What the page must show after replaying `path`: taken from the recording itself.
struct Expect {
    name: String,
    sessions: Vec<String>,
    last_stop: String,
    reg: (String, String),
    stack_word: Option<String>,
    commands: usize,
    last_argv0: String,
    first_stop: String,
}

fn expectations(path: &Path) -> Expect {
    let evs = lines_of(path);
    let file = path.file_name().unwrap().to_str().unwrap();
    let name = file.strip_suffix(".events.jsonl").unwrap_or(file).to_string();
    let mut sessions: Vec<String> = Vec::new();
    for e in &evs {
        let s = e.str_of("session").unwrap().to_string();
        if !sessions.contains(&s) {
            sessions.push(s);
        }
    }
    let first = sessions[0].clone();
    let mine = |e: &&Json| e.str_of("session") == Some(first.as_str());
    let stops: Vec<&Json> = evs.iter().filter(mine).filter(|e| e.str_of("type") == Some("stop")).collect();
    let last_stop = stops.last().unwrap().get("data").unwrap().str_of("event").unwrap().to_string();
    let first_stop = stops.first().unwrap().get("data").unwrap().str_of("event").unwrap().to_string();
    let snap = evs.iter().filter(mine).filter(|e| e.str_of("type") == Some("snapshot")).filter_map(|e| e.get("data")).rfind(|d| d.str_of("event") == Some(last_stop.as_str())).expect("a snapshot of the last stop").clone();
    let focus = snap.str_of("focus").unwrap().to_string();
    let regs = snap.get("regs").unwrap().get(&format!("{focus}.f0")).unwrap().as_arr().unwrap();
    let r = regs.iter().find(|r| !r.as_arr().unwrap()[1].is_null()).unwrap().as_arr().unwrap();
    let reg = (r[0].as_str().unwrap().to_string(), r[1].as_str().unwrap().to_string());
    let stack_word = snap.get("stack").and_then(|s| s.get(&focus)).and_then(|s| s.get("words")).and_then(Json::as_arr).and_then(|w| w.first()).and_then(|w| w.as_arr()).and_then(|w| w[1].as_str()).map(str::to_string);
    let starts: Vec<&Json> = evs.iter().filter(mine).filter(|e| e.str_of("type") == Some("command.start")).collect();
    let last_argv0 = starts.last().unwrap().get("data").unwrap().get("argv").unwrap().as_arr().unwrap()[0].as_str().unwrap().to_string();
    Expect { name, sessions, last_stop, reg, stack_word, commands: starts.len(), last_argv0, first_stop }
}

const DOM: &str = r#"JSON.stringify({
  rail: [...document.querySelectorAll('#rail .sess .nm')].map(e => e.firstChild.textContent.trim()),
  stop: (document.querySelector('#stopline .ev') || {}).textContent || null,
  live: (document.querySelector('#hist [data-live]') || {}).textContent || null,
  regs: [...document.querySelectorAll('#p-regs .reg')].map(r => [r.children[0].textContent, r.children[1].textContent]),
  stack: [...document.querySelectorAll('#p-stk .stk')].map(r => r.children[3].textContent),
  code: document.querySelectorAll('#p-dis .dis').length,
  frames: document.querySelectorAll('#p-bt .frm').length,
  acts: [...document.querySelectorAll('#tabbody .act .c')].map(e => e.textContent),
  pres: document.querySelectorAll('#tabbody .act pre').length,
  conn: document.getElementById('conn').textContent,
  banner: document.getElementById('banner').textContent
})"#;

fn shots_dir() -> PathBuf {
    std::env::var_os("LDB_VIZ_SHOTS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("viz-shots"))
}

#[test]
fn page_renders_recordings_in_headless_chromium() {
    if std::env::var_os("LDB_VIZ_BROWSER").is_none() {
        eprintln!("skipped: set LDB_VIZ_BROWSER=1 to run the page in headless Chromium");
        return;
    }
    let chrome = std::env::var("LDB_VIZ_CHROMIUM").unwrap_or_else(|_| "/usr/sbin/chromium-browser".into());
    let fixtures = recorded_or_hand();
    let base = temp_base("browser");
    let h = TestHub::start(&base, fixtures.clone(), ldb_viz::server::Limits::default());
    let shots = shots_dir();
    std::fs::create_dir_all(&shots).unwrap();
    let mut b = Cdp::launch(&chrome, &base.join("chrome-profile"));
    let t = b.call("Target.createTarget", Json::obj().with("url", "about:blank"));
    let target = t.str_of("targetId").unwrap().to_string();
    let a = b.call("Target.attachToTarget", Json::obj().with("targetId", target.as_str()).with("flatten", true));
    b.session = a.str_of("sessionId").map(str::to_string);
    b.call("Runtime.enable", Json::obj());
    b.call("Page.enable", Json::obj());
    b.call("Emulation.setDeviceMetricsOverride", Json::obj().with("width", 1500u64).with("height", 1300u64).with("deviceScaleFactor", 1u64).with("mobile", false));

    for fx in &fixtures {
        let ex = expectations(fx);
        let url = format!("http://127.0.0.1:{}/?{}&fixture={}&speed=max", h.port(), h.tok(), ex.name);
        b.call("Page.navigate", Json::obj().with("url", url.as_str()));
        assert!(
            b.wait_for("!!document.getElementById('replay-state') && document.getElementById('replay-state').textContent === 'replay finished'", Duration::from_secs(30)),
            "{}: the replay did not finish",
            ex.name
        );
        // The panes render on the next animation frame.
        assert!(b.wait_for(&format!("(document.querySelector('#stopline .ev') || {{}}).textContent === '{}'", ex.last_stop), Duration::from_secs(5)), "{}: stop line", ex.name);
        let d = Json::parse(b.eval(DOM).as_str().unwrap()).unwrap();
        eprintln!("{}: {}", ex.name, d.to_line().chars().take(600).collect::<String>());
        let strs = |k: &str| d.get(k).and_then(Json::as_arr).unwrap().iter().map(|x| x.as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        let rail = strs("rail");
        for s in &ex.sessions {
            assert!(rail.contains(s), "{}: session {s} in the rail {rail:?}", ex.name);
        }
        assert_eq!(d.str_of("stop"), Some(ex.last_stop.as_str()), "{}: current stop", ex.name);
        assert!(d.str_of("live").unwrap().contains("following live"));
        let regs: Vec<(String, String)> = d.get("regs").and_then(Json::as_arr).unwrap().iter().map(|r| {
            let a = r.as_arr().unwrap();
            (a[0].as_str().unwrap().to_string(), a[1].as_str().unwrap().to_string())
        }).collect();
        assert!(regs.contains(&ex.reg), "{}: register {:?} in {regs:?}", ex.name, ex.reg);
        if let Some(w) = &ex.stack_word {
            assert!(strs("stack").contains(w), "{}: stack word {w}", ex.name);
        }
        assert!(d.u64_of("code").unwrap() > 0 && d.u64_of("frames").unwrap() > 0, "{}: code and backtrace", ex.name);
        let acts = strs("acts");
        assert_eq!(acts.len(), ex.commands.min(200), "{}: one activity entry per command", ex.name);
        assert!(acts.last().unwrap().starts_with(&format!("$ ldb {}", ex.last_argv0)), "{}: last command {:?}", ex.name, acts.last());
        assert!(d.u64_of("pres").unwrap() > 0, "{}: exact texts shown", ex.name);
        let shot = b.call("Page.captureScreenshot", Json::obj().with("format", "png").with("captureBeyondViewport", true));
        let png = b64decode(shot.str_of("data").unwrap());
        assert!(png.starts_with(b"\x89PNG"));
        let p = shots.join(format!("{}.png", ex.name));
        std::fs::write(&p, png).unwrap();
        eprintln!("screenshot: {}", p.display());

        // History: the first stop, then back to live.
        b.eval(&format!("document.querySelector('#hist [data-stop=\"{}\"]').click()", ex.first_stop));
        assert!(b.wait_for(&format!("(document.querySelector('#stopline .ev') || {{}}).textContent === '{}'", ex.first_stop), Duration::from_secs(5)));
        if ex.first_stop != ex.last_stop {
            let banner = b.eval("document.getElementById('banner').textContent");
            assert!(banner.as_str().unwrap().contains("from history"), "{banner:?}");
            assert!(b.eval("document.querySelector('#hist [data-live]').textContent").as_str().unwrap().contains("return to live"));
        }
        b.eval("document.querySelector('#hist [data-live]').click()");
        assert!(b.wait_for(&format!("(document.querySelector('#stopline .ev') || {{}}).textContent === '{}'", ex.last_stop), Duration::from_secs(5)));
        // The other tabs render.
        for (tab, sel) in [("tree", ".tree .stopn"), ("paths", ".tree .node"), ("bps", "#tabbody"), ("out", "#tabbody")] {
            b.eval(&format!("document.querySelector('[data-tab={tab}]').click()"));
            assert!(b.wait_for(&format!("document.querySelectorAll('#tabbody {sel}, {sel}').length > 0"), Duration::from_secs(5)), "{}: tab {tab}", ex.name);
        }
        let tree_stops = b.eval("[...document.querySelectorAll('[data-tab=tree]')].length && (document.querySelector('[data-tab=tree]').click(), document.querySelectorAll('.tree .stopn').length)");
        assert!(tree_stops.as_u64().unwrap_or(0) >= 1);
        // The execution tree names commands on one line: an experiment's spec written on
        // several lines has its statements joined with "; ", is cut to 72 characters, and
        // keeps its full text, newlines included, as the hover title.
        let spec = r#"(() => { const c = {id: "c9", start: {argv: ["experiment", "--deadline", "5", "probe walk\n  if n > 3\n  capture it->key, n;\n  bt 4\n\nstop after 50 hits"]}};
          const d = document.createElement("div"); d.innerHTML = treeCmd(c);
          return JSON.stringify({text: d.textContent, title: d.firstElementChild ? d.firstElementChild.title : ""}); })()"#;
        let one = Json::parse(b.eval(spec).as_str().unwrap()).unwrap();
        let text = one.str_of("text").unwrap();
        assert!(!text.contains('\n') && text.chars().count() == 72 && text.ends_with('…'), "{text:?}");
        assert_eq!(text, "experiment --deadline 5 'probe walk; if n > 3; capture it->key, n; bt 4…");
        let title = one.str_of("title").unwrap();
        assert!(title.contains("capture it->key, n;\n  bt 4") && title.ends_with("stop after 50 hits'"), "{title:?}");
        let short = b.eval(r#"treeCmd({id: "c8", start: {argv: ["bt", "--thread", "t2"]}})"#);
        assert_eq!(short.as_str(), Some("bt --thread t2"), "a short command is plain text");
        b.eval("document.querySelector('[data-tab=activity]').click()");
    }
    assert!(b.exceptions.is_empty(), "JavaScript exceptions: {:?}", b.exceptions);
}

/// A session the debugger modified and that stopped at watchpoints (the recording
/// `tests/fixtures/watch-modified.events.jsonl`: `ldb watch balance`, two changes, `ldb set
/// balance = 1000`, `ldb call audit(500)`, a third change): the rail and the session head
/// carry a MODIFIED pill with the counts and, on hover, the commands; the stop line and the
/// execution tree show each watchpoint stop's old → new value and the writing instruction;
/// the breakpoints tab lists the watchpoint after the breakpoint.
#[test]
fn page_marks_modified_sessions_and_shows_watchpoints() {
    if std::env::var_os("LDB_VIZ_BROWSER").is_none() {
        eprintln!("skipped: set LDB_VIZ_BROWSER=1 to run the page in headless Chromium");
        return;
    }
    let chrome = std::env::var("LDB_VIZ_CHROMIUM").unwrap_or_else(|_| "/usr/sbin/chromium-browser".into());
    let fx = fixture_path("watch-modified.events.jsonl");
    let base = temp_base("browser-watch");
    let h = TestHub::start(&base, vec![fx.clone()], ldb_viz::server::Limits::default());
    let mut b = Cdp::launch(&chrome, &base.join("chrome-profile"));
    let t = b.call("Target.createTarget", Json::obj().with("url", "about:blank"));
    let target = t.str_of("targetId").unwrap().to_string();
    let a = b.call("Target.attachToTarget", Json::obj().with("targetId", target.as_str()).with("flatten", true));
    b.session = a.str_of("sessionId").map(str::to_string);
    b.call("Runtime.enable", Json::obj());
    b.call("Page.enable", Json::obj());
    let url = format!("http://127.0.0.1:{}/?{}&fixture=watch-modified&speed=max", h.port(), h.tok());
    b.call("Page.navigate", Json::obj().with("url", url.as_str()));
    assert!(b.wait_for("!!document.getElementById('replay-state') && document.getElementById('replay-state').textContent === 'replay finished'", Duration::from_secs(30)));
    assert!(b.wait_for("(document.querySelector('#stopline .ev') || {}).textContent === 'e4'", Duration::from_secs(5)), "the last stop");
    let get = |b: &mut Cdp, js: &str| -> String { b.eval(js).as_str().unwrap_or("").to_string() };
    // MODIFIED, in the rail and the head, with the commands on hover.
    assert_eq!(get(&mut b, "(document.querySelector('#rail .pill.mod') || {}).textContent || ''"), "MODIFIED");
    assert_eq!(get(&mut b, "(document.querySelector('#shead .pill.mod') || {}).textContent || ''"), "MODIFIED · 1 set, 1 call");
    assert!(get(&mut b, "(document.querySelector('#rail .pill.mod') || {}).title || ''").contains("ldb call 'audit(500)'"));
    let title = get(&mut b, "(document.querySelector('#shead .pill.mod') || {}).title || ''");
    assert!(title.contains("modified by the debugger") && title.contains("\nldb set 'balance = 1000'\nldb call 'audit(500)'"), "{title:?}");
    // The stop line: the change and the instruction that made it.
    let line = get(&mut b, "document.getElementById('stopline').textContent");
    assert!(line.contains("watchpoint w1") && line.contains("balance 1000 → 988") && line.contains("written by 0x401155 mov DWORD PTR [rip+0x1eb1],eax # 0x40300c <balance> (ledger.c:9)"), "{line:?}");
    assert!(!line.contains("changed 1000 -> 988"), "the change is shown once: {line:?}");
    // The execution tree: every watchpoint stop with its change.
    b.eval("document.querySelector('[data-tab=tree]').click()");
    assert!(b.wait_for("document.querySelectorAll('.tree .stopn').length >= 4", Duration::from_secs(5)));
    let tree = get(&mut b, "document.querySelector('#tabbody .tree').textContent");
    for (ev, change) in [("e2", "balance 100 → 90"), ("e3", "balance 90 → 79"), ("e4", "balance 1000 → 988")] {
        let l = tree.lines().find(|l| l.contains(&format!("{ev} watchpoint w1"))).unwrap_or_else(|| panic!("no {ev} in the tree:\n{tree}"));
        assert!(l.contains(change) && l.contains("written by 0x401155"), "{ev}: {l:?}");
    }
    // The breakpoints tab: b1, then w1.
    b.eval("document.querySelector('[data-tab=bps]').click()");
    assert!(b.wait_for("document.querySelectorAll('#tabbody .bpt').length === 2", Duration::from_secs(5)));
    let rows: Vec<String> = Json::parse(&get(&mut b, "JSON.stringify([...document.querySelectorAll('#tabbody .bpt')].map(r => r.textContent))")).unwrap().as_arr().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
    assert!(rows[0].starts_with("b1main"), "{rows:?}");
    assert!(rows[1].starts_with("w1watch balance0x40300cwrite · 4 bytes · 1 debug register · kept across runs") && rows[1].ends_with("hits 3"), "{rows:?}");
    assert_eq!(get(&mut b, "document.querySelector('[data-tab=bps] .cnt').textContent"), "2");
    let shots = shots_dir();
    std::fs::create_dir_all(&shots).unwrap();
    let shot = b.call("Page.captureScreenshot", Json::obj().with("format", "png").with("captureBeyondViewport", true));
    std::fs::write(shots.join("watch-modified.png"), b64decode(shot.str_of("data").unwrap())).unwrap();
    assert!(b.exceptions.is_empty(), "JavaScript exceptions: {:?}", b.exceptions);
}
