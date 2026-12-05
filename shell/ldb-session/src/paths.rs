//! Where a session lives on disk.
//!
//! Base directory, in order: `$LDB_DIR` (tests and explicit setups), then
//! `$XDG_RUNTIME_DIR/llmdbg`, then `/tmp/llmdbg-<uid>`. The base directory is created with
//! mode 0700 and must be owned by the current user. Each session `NAME` has its own
//! directory `<base>/<NAME>/` holding:
//!
//! | File | Contents |
//! | --- | --- |
//! | `sock` | the daemon's Unix socket |
//! | `lock` | held (`flock`) by the live daemon for its whole life |
//! | `pid` | the daemon's process id |
//! | `journal.jsonl` | the journal (one JSON object per line) |
//! | `journal.prev.jsonl` | the journal of the previous daemon of this session |
//! | `output.log` | the inferior's stdout and stderr, with a separator line per run |
//! | `output.prev.log` | the output of the previous daemon of this session |
//! | `daemon.log` | the daemon's own diagnostics |

use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Unix socket paths are limited to 107 bytes plus the terminator.
pub const MAX_SOCKET_PATH: usize = 107;

pub fn valid_session_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn my_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Creates `dir` (mode 0700) if needed and checks that it is ours and private.
fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let m = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !m.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    if let Some(uid) = my_uid() {
        if m.uid() != uid {
            return Err(format!("{} is owned by uid {}, not by us ({uid})", dir.display(), m.uid()));
        }
    }
    if m.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot make {} private: {e}", dir.display()))?;
    }
    Ok(())
}

/// The base directory for all sessions (created if needed).
pub fn base_dir() -> Result<PathBuf, String> {
    if let Some(d) = std::env::var_os("LDB_DIR").filter(|d| !d.is_empty()) {
        let d = PathBuf::from(d);
        ensure_private_dir(&d)?;
        return Ok(d);
    }
    if let Some(x) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        let x = PathBuf::from(x);
        if x.is_dir() {
            let d = x.join("llmdbg");
            if ensure_private_dir(&d).is_ok() {
                return Ok(d);
            }
        }
    }
    let d = PathBuf::from(format!("/tmp/llmdbg-{}", my_uid().unwrap_or(0)));
    ensure_private_dir(&d)?;
    Ok(d)
}

/// The files of one session.
#[derive(Clone, Debug)]
pub struct SessionPaths {
    pub name: String,
    pub dir: PathBuf,
    pub sock: PathBuf,
    pub lock: PathBuf,
    pub pid: PathBuf,
    pub journal: PathBuf,
    pub journal_prev: PathBuf,
    pub output: PathBuf,
    pub output_prev: PathBuf,
    pub log: PathBuf,
}

impl SessionPaths {
    pub fn new(name: &str) -> Result<SessionPaths, String> {
        if !valid_session_name(name) {
            return Err(format!(
                "invalid session name {name:?}: use 1 to 64 letters, digits, '_', '-' or '.', not starting with '.'"
            ));
        }
        let dir = base_dir()?.join(name);
        ensure_private_dir(&dir)?;
        let p = SessionPaths {
            name: name.to_string(),
            sock: dir.join("sock"),
            lock: dir.join("lock"),
            pid: dir.join("pid"),
            journal: dir.join("journal.jsonl"),
            journal_prev: dir.join("journal.prev.jsonl"),
            output: dir.join("output.log"),
            output_prev: dir.join("output.prev.log"),
            log: dir.join("daemon.log"),
            dir,
        };
        if p.sock.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(format!(
                "socket path {} is longer than {MAX_SOCKET_PATH} bytes; set LDB_DIR to a shorter directory",
                p.sock.display()
            ));
        }
        Ok(p)
    }
}
