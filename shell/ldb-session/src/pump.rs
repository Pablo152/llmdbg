//! The inferior's output: its stdout and stderr go to a pseudo-terminal (so the C library
//! line-buffers them, as on a terminal, and lines printed just before a crash are not lost
//! in a buffer), and a thread copies what arrives to `output.log`. `drain` copies whatever
//! is pending at once; stop reports call it before reading the log.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Pump {
    inner: Mutex<(File, File)>,
    done: AtomicBool,
}

impl Pump {
    /// Starts copying from the pty master to `log` (appending).
    pub fn start(master: std::os::fd::OwnedFd, log: &Path) -> std::io::Result<Arc<Pump>> {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
        let p = Arc::new(Pump { inner: Mutex::new((File::from(master), log)), done: AtomicBool::new(false) });
        let q = p.clone();
        std::thread::Builder::new().name("ldb-output".into()).spawn(move || {
            while !q.done.load(Ordering::Relaxed) {
                if q.drain() == 0 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        })?;
        Ok(p)
    }

    /// Copies everything pending; returns the bytes copied. Marks the pump done when the
    /// program's side is closed.
    pub fn drain(&self) -> usize {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (m, log) = &mut *g;
        let mut buf = [0u8; 16384];
        let mut total = 0;
        loop {
            match m.read(&mut buf) {
                Ok(0) => {
                    self.done.store(true, Ordering::Relaxed);
                    return total;
                }
                Ok(n) => {
                    let _ = log.write_all(&buf[..n]);
                    total += n;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return total,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    // EIO: every slave descriptor is closed (the process is gone).
                    self.done.store(true, Ordering::Relaxed);
                    return total;
                }
            }
        }
    }

    /// Drains until nothing more arrives for a few milliseconds (at most `max`): the
    /// kernel hands pty data to the master side asynchronously, so what a just-stopped
    /// program wrote can arrive a moment after the stop.
    pub fn settle(&self, max: Duration) {
        let end = std::time::Instant::now() + max;
        let mut quiet = 0;
        while quiet < 3 && std::time::Instant::now() < end {
            if self.drain() == 0 {
                quiet += 1;
            } else {
                quiet = 0;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn stop(&self) {
        self.drain();
        self.done.store(true, Ordering::Relaxed);
    }
}
