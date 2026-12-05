//! The base directory shared with `ldb`, random tokens, and small file helpers.
//!
//! The rule is the one in `ldb-session/src/paths.rs` (kept in step by hand, because this
//! crate does not depend on the session crate): `$LDB_DIR`, else
//! `$XDG_RUNTIME_DIR/llmdbg`, else `/tmp/llmdbg-<uid>`; mode 0700, owned by us.

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn my_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Creates `dir` (mode 0700) if needed and checks that it is ours and private.
pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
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

/// The base directory of all sessions (created if needed), as `ldb` computes it.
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

/// Session names `ldb` accepts (1 to 64 of `A-Za-z0-9_.-`, not starting with `.`).
pub fn valid_session_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

/// `n` random bytes from the kernel.
pub fn random_bytes(n: usize) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open("/dev/urandom")?;
    let mut b = vec![0u8; n];
    f.read_exact(&mut b)?;
    Ok(b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A fresh 128-bit token, as 32 lower-case hex digits.
pub fn new_token() -> std::io::Result<String> {
    random_bytes(16).map(|b| hex(&b))
}

/// Compares two strings in time that depends only on their lengths.
pub fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Writes `data` to `path` atomically (to `<path>.tmp`, mode 0600, then rename).
pub fn write_private_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// Seconds since the Unix epoch.
pub fn now_ts() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_128_bit_and_distinct() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert!(same_secret(&a, &a.clone()));
        assert!(!same_secret(&a, &b));
        assert!(!same_secret(&a, &a[..31]));
    }

    #[test]
    fn session_names() {
        assert!(valid_session_name("inventory"));
        assert!(valid_session_name("a.b-c_1"));
        assert!(!valid_session_name(".hidden"));
        assert!(!valid_session_name("a/b"));
        assert!(!valid_session_name(""));
    }
}
