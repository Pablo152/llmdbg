//! The hub's shared state: folded sessions plus a ring of outgoing Server-Sent Events.
//!
//! Every change to the folded state produces messages; each message gets the hub's next
//! sequence number and is stored, already framed as SSE text, in a bounded ring. A browser
//! stream is a cursor into that ring: its connection thread copies the frames after its
//! cursor while holding the lock for a moment, then writes them without the lock. Intake
//! (the daemon subscribers) therefore never waits for a browser. A browser whose cursor
//! falls out of the ring (it read too slowly) is dropped; it reconnects with
//! `Last-Event-ID`, misses nothing if the ring still holds its place, and otherwise gets a
//! `reset` carrying the full state.

use crate::fold::State;
use crate::json::Json;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Frames kept for resuming streams.
pub const RING_FRAMES: usize = 8192;
/// Bytes kept for resuming streams.
pub const RING_BYTES: usize = 48 << 20;
/// Most frames a stream copies out per wake-up (its private buffer).
pub const BATCH_FRAMES: usize = 512;
/// Most bytes a stream copies out per wake-up (at least one frame is always taken).
pub const BATCH_BYTES: usize = 2 << 20;

/// One message for the browsers: an SSE event name and its JSON data.
pub struct Msg {
    pub kind: &'static str,
    pub data: Json,
}

impl Msg {
    pub fn new(kind: &'static str, data: Json) -> Msg {
        Msg { kind, data }
    }
}

struct Frame {
    seq: u64,
    text: Arc<str>,
}

pub struct Inner {
    seq: u64,
    ring: VecDeque<Frame>,
    ring_bytes: usize,
    shutdown: bool,
    pub state: State,
}

pub struct Hub {
    /// Random id of this hub instance (a browser that reconnects to a restarted hub sees a
    /// different one in `hello` and starts over).
    pub instance: String,
    inner: Mutex<Inner>,
    cv: Condvar,
}

/// How a new stream starts.
pub enum Start {
    /// Continue after the client's last id: the ring holds everything since.
    Resume { next: u64 },
    /// Full state first (one `reset` frame with id `next - 1`), then frames from `next`.
    Reset { frame: String, next: u64 },
}

pub enum Wait {
    Frames(Vec<Arc<str>>),
    /// Nothing new within the timeout: time for a keep-alive comment.
    Idle,
    /// The ring no longer holds the client's place: drop the connection.
    Lagged,
    Shutdown,
}

pub fn frame(seq: Option<u64>, kind: &str, data: &str) -> String {
    let mut s = String::with_capacity(data.len() + 40);
    if let Some(seq) = seq {
        s.push_str("id: ");
        s.push_str(&seq.to_string());
        s.push('\n');
    }
    s.push_str("event: ");
    s.push_str(kind);
    s.push_str("\ndata: ");
    // JSON from `Json::to_line` never holds a raw CR or LF; split defensively anyway so a
    // frame can never be broken by its payload.
    let mut first = true;
    for line in data.split(['\n', '\r']) {
        if !first {
            s.push_str("\ndata: ");
        }
        first = false;
        s.push_str(line);
    }
    s.push_str("\n\n");
    s
}

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

impl Hub {
    pub fn new() -> Hub {
        let instance = crate::base::random_bytes(8).map(|b| crate::base::hex(&b)).unwrap_or_else(|_| format!("{:x}", std::process::id()));
        Hub {
            instance,
            inner: Mutex::new(Inner { seq: 0, ring: VecDeque::new(), ring_bytes: 0, shutdown: false, state: State::default() }),
            cv: Condvar::new(),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `f` on the folded state and publishes the messages it returns.
    pub fn apply<R>(&self, f: impl FnOnce(&mut State) -> (R, Vec<Msg>)) -> R {
        let mut g = self.lock();
        let (r, msgs) = f(&mut g.state);
        if !msgs.is_empty() {
            for m in msgs {
                g.push(m);
            }
            self.cv.notify_all();
        }
        r
    }

    /// Reads the folded state.
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&self.lock().state)
    }

    pub fn seq(&self) -> u64 {
        self.lock().seq
    }

    /// Wakes every stream and makes them end.
    pub fn shutdown(&self) {
        self.lock().shutdown = true;
        self.cv.notify_all();
    }

    /// The `hello` frame and how to start a stream whose client last saw `since`.
    pub fn start(&self, since: Option<u64>) -> (String, Start) {
        let g = self.lock();
        let oldest = g.ring.front().map(|f| f.seq).unwrap_or(g.seq + 1);
        let resume = matches!(since, Some(s) if s <= g.seq && s + 1 >= oldest);
        let hello = Json::obj().with("hub", self.instance.as_str()).with("seq", g.seq).with("resume", resume);
        let hello = frame(None, "hello", &hello.to_line());
        if resume {
            let s = since.unwrap_or(0);
            (hello, Start::Resume { next: s + 1 })
        } else {
            let data = g.state.bootstrap(g.seq).to_line();
            (hello, Start::Reset { frame: frame(Some(g.seq), "reset", &data), next: g.seq + 1 })
        }
    }

    /// Waits up to `timeout` for frames from `*next` on, and takes a bounded batch of them.
    pub fn wait(&self, next: &mut u64, timeout: Duration) -> Wait {
        let mut g = self.lock();
        if g.seq < *next && !g.shutdown {
            g = self.cv.wait_timeout_while(g, timeout, |i| i.seq < *next && !i.shutdown).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        if g.shutdown {
            return Wait::Shutdown;
        }
        if g.seq < *next {
            return Wait::Idle;
        }
        let oldest = match g.ring.front() {
            Some(f) => f.seq,
            None => return Wait::Lagged,
        };
        if *next < oldest {
            return Wait::Lagged;
        }
        let start = (*next - oldest) as usize;
        let mut out = Vec::new();
        let mut bytes = 0;
        for f in g.ring.iter().skip(start) {
            if !out.is_empty() && (out.len() >= BATCH_FRAMES || bytes + f.text.len() > BATCH_BYTES) {
                break;
            }
            bytes += f.text.len();
            out.push(f.text.clone());
            *next = f.seq + 1;
        }
        Wait::Frames(out)
    }
}

impl Inner {
    fn push(&mut self, m: Msg) {
        self.seq += 1;
        let text: Arc<str> = frame(Some(self.seq), m.kind, &m.data.to_line()).into();
        self.ring_bytes += text.len();
        self.ring.push_back(Frame { seq: self.seq, text });
        while self.ring.len() > RING_FRAMES || (self.ring_bytes > RING_BYTES && self.ring.len() > 1) {
            if let Some(f) = self.ring.pop_front() {
                self.ring_bytes -= f.text.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn publish(h: &Hub, n: usize) {
        h.apply(|_| ((), (0..n).map(|i| Msg::new("note", Json::obj().with("i", i))).collect()));
    }

    #[test]
    fn frames_are_well_formed() {
        assert_eq!(frame(Some(3), "x", "{\"a\":1}"), "id: 3\nevent: x\ndata: {\"a\":1}\n\n");
        assert_eq!(frame(None, "x", "a\nb\r\nc"), "event: x\ndata: a\ndata: b\ndata: \ndata: c\n\n");
    }

    #[test]
    fn resume_and_reset() {
        let h = Hub::new();
        publish(&h, 5);
        // A client that saw id 3 resumes at 4.
        match h.start(Some(3)) {
            (hello, Start::Resume { next }) => {
                assert!(hello.contains("\"resume\":true"));
                assert_eq!(next, 4);
            }
            _ => panic!("expected resume"),
        }
        let mut next = 4;
        match h.wait(&mut next, Duration::from_millis(10)) {
            Wait::Frames(f) => {
                assert_eq!(f.len(), 2);
                assert!(f[0].starts_with("id: 4\n"));
            }
            _ => panic!("expected frames"),
        }
        assert_eq!(next, 6);
        assert!(matches!(h.wait(&mut next, Duration::from_millis(10)), Wait::Idle));
        // A client from the future (another hub instance) or with no id gets a reset.
        for since in [Some(99), None] {
            match h.start(since) {
                (_, Start::Reset { frame, next }) => {
                    assert!(frame.starts_with("id: 5\nevent: reset\n"));
                    assert_eq!(next, 6);
                }
                _ => panic!("expected reset"),
            }
        }
    }

    #[test]
    fn a_client_that_falls_out_of_the_ring_is_dropped() {
        let h = Hub::new();
        publish(&h, 3);
        let mut next = 1;
        publish(&h, RING_FRAMES);
        assert!(matches!(h.wait(&mut next, Duration::from_millis(10)), Wait::Lagged));
        // And cannot resume from there: it gets a reset.
        assert!(matches!(h.start(Some(2)), (_, Start::Reset { .. })));
        // Batches are bounded.
        let mut next = h.seq() - RING_FRAMES as u64 + 1;
        match h.wait(&mut next, Duration::from_millis(10)) {
            Wait::Frames(f) => assert_eq!(f.len(), BATCH_FRAMES),
            _ => panic!(),
        }
    }

    #[test]
    fn wait_wakes_on_publish_and_shutdown() {
        let h = Arc::new(Hub::new());
        let h2 = h.clone();
        let t = std::thread::spawn(move || {
            let mut next = 1;
            matches!(h2.wait(&mut next, Duration::from_secs(5)), Wait::Frames(_))
        });
        std::thread::sleep(Duration::from_millis(30));
        publish(&h, 1);
        assert!(t.join().unwrap());
        let h3 = h.clone();
        let t = std::thread::spawn(move || {
            let mut next = 2;
            matches!(h3.wait(&mut next, Duration::from_secs(5)), Wait::Shutdown)
        });
        std::thread::sleep(Duration::from_millis(30));
        h.shutdown();
        assert!(t.join().unwrap());
    }
}
