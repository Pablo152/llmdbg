//! Finding sessions and reading their events: one subscriber thread per live daemon
//! (`observe.sock`), and `events.jsonl` for sessions whose daemon is gone.
//!
//! The discovery loop looks at `<base>/*/` once a second. For a directory with an
//! `observe.sock` it connects (unless a subscriber is already running), sends the one
//! subscription line with `since` = the last daemon seq it folded from that directory, and
//! hands the stream to a subscriber thread. When the stream ends the thread tries once to
//! reconnect at once (a daemon drops a subscriber that fell behind); if the socket no longer
//! accepts, the session is marked closed. For a directory without a live daemon the hub
//! folds `events.jsonl` as history: all of it the first time, then the lines it gains (a
//! daemon whose socket path would be too long runs without `observe.sock` and is followed
//! through its file this way, shown as closed).
//!
//! The hub never writes anything to `observe.sock` but the subscription line.

use crate::fold::Origin;
use crate::hub::Hub;
use crate::json::Json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const OBSERVE_SOCK: &str = "observe.sock";
pub const EVENTS_FILE: &str = "events.jsonl";
/// How often the base directory is scanned.
pub const SCAN_INTERVAL: Duration = Duration::from_secs(1);
/// Longest event line accepted from a daemon or a file (the protocol promises at most
/// 1 MiB and asks readers to accept 2 MiB); a longer one ends the stream.
pub const MAX_LINE: usize = 4 << 20;
/// Largest `events.jsonl` read (the daemon caps it at 64 MB).
pub const MAX_HISTORY: u64 = 80 << 20;

/// The subscription line: what the hub asks of a daemon, and all it ever sends. With the
/// daemon id the hub last folded from that directory, so that a restarted daemon (a new
/// life, whose `seq` starts again) replays everything instead of skipping `since` events.
pub fn subscribe_line(since: u64, daemon: Option<&str>) -> String {
    let mut j = Json::obj().with("v", 1u64).with("since", since);
    if let Some(d) = daemon {
        j.set("daemon", d);
    }
    j.to_line() + "\n"
}

#[derive(Default)]
struct DirState {
    /// A subscriber thread is running for this directory.
    running: Arc<AtomicBool>,
    /// `events.jsonl` as far as it was folded: (inode, bytes of complete lines read).
    history: Option<(u64, u64)>,
}

pub struct Discovery {
    pub base: PathBuf,
    pub hub: Arc<Hub>,
    dirs: Mutex<HashMap<String, DirState>>,
}

impl Discovery {
    pub fn new(base: PathBuf, hub: Arc<Hub>) -> Arc<Discovery> {
        Arc::new(Discovery { base, hub, dirs: Mutex::new(HashMap::new()) })
    }

    /// Scans forever, once a second.
    pub fn run(self: Arc<Self>, stop: Arc<AtomicBool>) {
        while !stop.load(Ordering::Relaxed) {
            self.scan();
            std::thread::sleep(SCAN_INTERVAL);
        }
    }

    /// One pass over the base directory.
    pub fn scan(self: &Arc<Self>) {
        let Ok(rd) = std::fs::read_dir(&self.base) else { return };
        for e in rd.flatten() {
            let Ok(name) = e.file_name().into_string() else { continue };
            if !crate::base::valid_session_name(&name) || !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            self.scan_dir(&name, &e.path());
        }
    }

    fn scan_dir(self: &Arc<Self>, name: &str, dir: &Path) {
        let running = {
            let mut dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());
            let st = dirs.entry(name.to_string()).or_default();
            if st.running.load(Ordering::SeqCst) {
                return;
            }
            st.running.clone()
        };
        let sock = dir.join(OBSERVE_SOCK);
        let origin = Origin::live(name);
        if sock.exists() {
            if let Ok(conn) = UnixStream::connect(&sock) {
                // First fold what the daemon wrote before we came (once per directory), so the
                // activity from before the hub started is there too; the subscription then
                // continues after the last seq read.
                if !self.hub.read(|s| s.knows(&origin)) {
                    self.load_events_file(name, dir, &origin);
                }
                running.store(true, Ordering::SeqCst);
                let me = self.clone();
                let n = name.to_string();
                let r2 = running.clone();
                let spawned = std::thread::Builder::new().name(format!("ldb-viz-sub-{name}")).spawn(move || {
                    me.subscriber(&n, &origin, conn);
                    r2.store(false, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    running.store(false, Ordering::SeqCst);
                }
                return;
            }
        }
        // No live daemon: the session is closed. Fold what its events.jsonl holds that we
        // do not have yet (all of it the first time; new lines only after that).
        self.load_events_file(name, dir, &Origin::history(name));
        if self.hub.read(|s| s.knows(&origin)) {
            self.hub.apply(|s| ((), s.disconnected(&origin, false)));
        }
    }

    /// Folds what `<dir>/events.jsonl` gained since the last call (all of it the first
    /// time, or when the file was replaced by a new daemon life) into `origin`. Called once
    /// a second for directories without a live `observe.sock`, so a daemon that runs
    /// without one (its socket path would be too long) is followed through its file.
    fn load_events_file(&self, name: &str, dir: &Path, origin: &Origin) {
        let path = dir.join(EVENTS_FILE);
        let Ok(mut f) = std::fs::File::open(&path) else { return };
        let Ok(meta) = f.metadata() else { return };
        let ino = meta.ino();
        let mut from = {
            let dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());
            match dirs.get(name).and_then(|st| st.history) {
                Some((i, off)) if i == ino && off <= meta.len() => off,
                _ => 0,
            }
        };
        if from == meta.len() && from > 0 {
            return;
        }
        if from > 0 && f.seek(SeekFrom::Start(from)).is_err() {
            from = 0;
        }
        let mut r = BufReader::new(f.take(MAX_HISTORY.saturating_sub(from)));
        let mut line = Vec::new();
        let mut batch: Vec<Json> = Vec::new();
        let mut done = from;
        loop {
            line.clear();
            match read_line_limited(&mut r, &mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
            if line.last() != Some(&b'\n') {
                break; // a line still being written: next time
            }
            done += line.len() as u64;
            if let Ok(t) = std::str::from_utf8(&line) {
                if let Ok(ev) = Json::parse(t.trim_end()) {
                    batch.push(ev);
                }
            }
            if batch.len() >= 256 {
                let b = std::mem::take(&mut batch);
                self.hub.apply(|s| ((), b.iter().flat_map(|ev| s.ingest(origin, ev)).collect()));
            }
        }
        if !batch.is_empty() {
            self.hub.apply(|s| ((), batch.iter().flat_map(|ev| s.ingest(origin, ev)).collect()));
        }
        let mut dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());
        dirs.entry(name.to_string()).or_default().history = Some((ino, done));
    }

    /// Folds the events of daemon life `daemon` from `<dir>/events.jsonl` that are newer
    /// than what the hub holds (older ones are skipped by `seq`).
    fn fill_from_file(&self, name: &str, origin: &Origin, daemon: &str) {
        let path = self.base.join(name).join(EVENTS_FILE);
        let Ok(f) = std::fs::File::open(&path) else { return };
        let mut r = BufReader::new(f.take(MAX_HISTORY));
        let mut line = Vec::new();
        let mut batch: Vec<Json> = Vec::new();
        loop {
            line.clear();
            match read_line_limited(&mut r, &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Some(ev) = std::str::from_utf8(&line).ok().and_then(|t| Json::parse(t.trim_end()).ok()) else { continue };
            if ev.str_of("daemon") == Some(daemon) && ev.u64_of("seq").unwrap_or(0) > 0 {
                batch.push(ev);
            }
            if batch.len() >= 256 {
                let b = std::mem::take(&mut batch);
                self.hub.apply(|s| ((), b.iter().flat_map(|ev| s.ingest(origin, ev)).collect()));
            }
        }
        if !batch.is_empty() {
            self.hub.apply(|s| ((), batch.iter().flat_map(|ev| s.ingest(origin, ev)).collect()));
        }
    }

    fn subscriber(&self, name: &str, origin: &Origin, first: UnixStream) {
        let mut conn = Some(first);
        let mut retried = false;
        loop {
            let Some(c) = conn.take() else { break };
            let resume = self.hub.read(|s| s.resume_point(origin));
            let got_any = self.follow(name, origin, c, resume);
            if got_any {
                retried = false;
            }
            // The stream ended. Reconnect at once if the daemon still accepts (it may have
            // dropped us for falling behind); otherwise the session is closed.
            self.hub.apply(|s| ((), s.disconnected(origin, true)));
            let sock = self.base.join(name).join(OBSERVE_SOCK);
            match UnixStream::connect(&sock) {
                Ok(c) if !retried || got_any => {
                    retried = true;
                    conn = Some(c);
                }
                _ => {
                    self.hub.apply(|s| ((), s.disconnected(origin, false)));
                    break;
                }
            }
        }
    }

    /// Subscribes on `c` and folds its events until it ends. Returns whether any event came.
    fn follow(&self, name: &str, origin: &Origin, mut c: UnixStream, resume: Option<(String, u64)>) -> bool {
        let _ = c.set_write_timeout(Some(Duration::from_secs(2)));
        let line = match &resume {
            Some((d, q)) => subscribe_line(*q, Some(d)),
            None => subscribe_line(0, None),
        };
        if c.write_all(line.as_bytes()).is_err() {
            return false;
        }
        let mut r = BufReader::with_capacity(256 * 1024, c);
        let mut line = Vec::new();
        let mut any = false;
        loop {
            line.clear();
            match read_line_limited(&mut r, &mut line) {
                Ok(0) | Err(_) => return any,
                Ok(_) => {}
            }
            let Ok(t) = std::str::from_utf8(&line) else { continue };
            let t = t.trim_end();
            if t.is_empty() {
                continue;
            }
            // Parse outside the lock; fold under it.
            match Json::parse(t) {
                Ok(ev) => {
                    if !any {
                        any = true;
                        self.hub.apply(|s| ((), s.connected(origin)));
                    }
                    if ev.str_of("type") == Some("resync") {
                        // The daemon's ring no longer holds what we missed, but its
                        // events.jsonl does (unless capped): fold the gap from there first.
                        if let Some(d) = ev.str_of("daemon") {
                            self.fill_from_file(name, origin, d);
                        }
                    }
                    self.hub.apply(|s| ((), s.ingest(origin, &ev)));
                }
                Err(_) => self.hub.apply(|s| {
                    s.rejected += 1;
                    ((), Vec::new())
                }),
            }
        }
    }
}

/// Reads one line (through `\n`) of at most `MAX_LINE` bytes; a longer line is an error.
fn read_line_limited(r: &mut impl BufRead, out: &mut Vec<u8>) -> std::io::Result<usize> {
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok(out.len());
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        out.extend_from_slice(&buf[..take]);
        r.consume(take);
        if out.len() > MAX_LINE {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "line too long"));
        }
        if done {
            return Ok(out.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_reader_limits() {
        let mut r = BufReader::new(&b"ab\ncd"[..]);
        let mut l = Vec::new();
        assert_eq!(read_line_limited(&mut r, &mut l).unwrap(), 3);
        assert_eq!(l, b"ab\n");
        l.clear();
        assert_eq!(read_line_limited(&mut r, &mut l).unwrap(), 2);
        l.clear();
        assert_eq!(read_line_limited(&mut r, &mut l).unwrap(), 0);
        assert_eq!(subscribe_line(118, None), "{\"v\":1,\"since\":118}\n");
        assert_eq!(subscribe_line(3, Some("1528-1764932690112")), "{\"v\":1,\"since\":3,\"daemon\":\"1528-1764932690112\"}\n");
    }
}
