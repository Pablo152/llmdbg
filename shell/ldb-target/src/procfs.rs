//! `/proc` introspection. The parsers are pure functions over the file contents (movable to
//! the core); the readers are thin wrappers around `std::fs`.

use std::path::PathBuf;

/// One line of `/proc/<pid>/maps`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapEntry {
    pub start: u64,
    pub end: u64,
    pub read: bool,
    pub write: bool,
    pub exec: bool,
    /// Private (copy-on-write) rather than shared.
    pub private: bool,
    pub offset: u64,
    /// `major:minor`.
    pub dev: String,
    pub inode: u64,
    /// The path or pseudo-name (`[stack]`, `[heap]`, `[vdso]`, ...), empty if anonymous.
    pub path: String,
}

/// A thread as listed by `/proc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    pub tid: i32,
    /// `comm` (at most 15 bytes).
    pub name: String,
    /// The state letter of `/proc/<pid>/task/<tid>/stat`: `R` running, `S` sleeping, `D`
    /// uninterruptible, `t` stopped by the tracer, `T` stopped by job control, `Z` zombie, ...
    pub state: char,
}

/// Parses `/proc/<pid>/maps`. Malformed lines are skipped.
pub fn parse_maps(text: &str) -> Vec<MapEntry> {
    text.lines().filter_map(parse_maps_line).collect()
}

fn parse_maps_line(line: &str) -> Option<MapEntry> {
    let mut it = line.splitn(6, ' ');
    let range = it.next()?;
    let perms = it.next()?.as_bytes();
    let offset = it.next()?;
    let dev = it.next()?;
    let inode = it.next()?;
    let path = it.next().unwrap_or("").trim_start().to_string();
    let (a, b) = range.split_once('-')?;
    if perms.len() < 4 {
        return None;
    }
    Some(MapEntry {
        start: u64::from_str_radix(a, 16).ok()?,
        end: u64::from_str_radix(b, 16).ok()?,
        read: perms[0] == b'r',
        write: perms[1] == b'w',
        exec: perms[2] == b'x',
        private: perms[3] == b'p',
        offset: u64::from_str_radix(offset, 16).ok()?,
        dev: dev.to_string(),
        inode: inode.parse().ok()?,
        path,
    })
}

/// The state letter of a `/proc/.../stat` line (the field after the parenthesised name,
/// which may itself contain spaces and parentheses).
pub fn parse_stat_state(text: &str) -> Option<char> {
    let close = text.rfind(')')?;
    text[close + 1..].trim_start().chars().next()
}

/// Parses `/proc/<pid>/auxv` (pairs of native-endian u64, ending at `AT_NULL`).
pub fn parse_auxv(data: &[u8]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for pair in data.as_chunks::<16>().0 {
        let k = u64::from_ne_bytes(pair[..8].try_into().unwrap_or([0; 8]));
        let v = u64::from_ne_bytes(pair[8..].try_into().unwrap_or([0; 8]));
        if k == 0 {
            break;
        }
        out.push((k, v));
    }
    out
}

/// The `SigPnd` mask (thread-private pending signals) of a `/proc/.../status` file.
pub fn parse_sigpnd(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("SigPnd:"))?;
    u64::from_str_radix(line["SigPnd:".len()..].trim(), 16).ok()
}

/// The `TracerPid` of a `/proc/.../status` file.
pub fn parse_tracer_pid(text: &str) -> Option<i32> {
    let line = text.lines().find(|l| l.starts_with("TracerPid:"))?;
    line["TracerPid:".len()..].trim().parse().ok()
}

// ---------------------------------------------------------------------------------------
// Readers
// ---------------------------------------------------------------------------------------

pub fn read_maps(pid: i32) -> std::io::Result<Vec<MapEntry>> {
    Ok(parse_maps(&std::fs::read_to_string(format!("/proc/{pid}/maps"))?))
}

pub fn read_auxv(pid: i32) -> std::io::Result<Vec<(u64, u64)>> {
    Ok(parse_auxv(&std::fs::read(format!("/proc/{pid}/auxv"))?))
}

pub fn read_exe(pid: i32) -> std::io::Result<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe"))
}

/// Thread ids listed in `/proc/<pid>/task`, sorted.
pub fn list_tids(pid: i32) -> std::io::Result<Vec<i32>> {
    let mut v: Vec<i32> = std::fs::read_dir(format!("/proc/{pid}/task"))?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    v.sort_unstable();
    Ok(v)
}

/// The state letter of a thread, `None` if it no longer exists.
pub fn thread_state(pid: i32, tid: i32) -> Option<char> {
    parse_stat_state(&std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/stat")).ok()?)
}

pub fn thread_info(pid: i32, tid: i32) -> Option<ThreadInfo> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/comm")).ok()?;
    Some(ThreadInfo { tid, name: name.trim_end_matches('\n').to_string(), state: thread_state(pid, tid)? })
}

pub fn thread_sigpnd(pid: i32, tid: i32) -> Option<u64> {
    parse_sigpnd(&std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/status")).ok()?)
}

pub fn tracer_pid(pid: i32, tid: i32) -> Option<i32> {
    parse_tracer_pid(&std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/status")).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_lines() {
        let text = "00400000-00401000 r--p 00000000 08:20 1234                       /tmp/a b\n\
                    7ffd1000-7ffd2000 rw-p 00000000 00:00 0                          [stack]\n\
                    7f0000000000-7f0000001000 ---p 00000000 00:00 0 \n\
                    garbage\n";
        let m = parse_maps(text);
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].start, 0x400000);
        assert_eq!(m[0].end, 0x401000);
        assert!(m[0].read && !m[0].write && !m[0].exec && m[0].private);
        assert_eq!(m[0].dev, "08:20");
        assert_eq!(m[0].inode, 1234);
        assert_eq!(m[0].path, "/tmp/a b");
        assert_eq!(m[1].path, "[stack]");
        assert_eq!(m[2].path, "");
    }

    #[test]
    fn stat_state_with_odd_names() {
        assert_eq!(parse_stat_state("123 (a) b) t 1 2 3"), Some('t'));
        assert_eq!(parse_stat_state("1 (systemd) S 0"), Some('S'));
        assert_eq!(parse_stat_state("garbage"), None);
    }

    #[test]
    fn auxv_pairs() {
        let mut d = Vec::new();
        for (k, v) in [(6u64, 4096u64), (9, 0x401000), (0, 0), (7, 7)] {
            d.extend_from_slice(&k.to_ne_bytes());
            d.extend_from_slice(&v.to_ne_bytes());
        }
        assert_eq!(parse_auxv(&d), vec![(6, 4096), (9, 0x401000)]);
    }

    #[test]
    fn status_fields() {
        let s = "Name:\tx\nTracerPid:\t77\nSigPnd:\t0000000000000010\nShdPnd:\t0000000000000000\n";
        assert_eq!(parse_sigpnd(s), Some(0x10));
        assert_eq!(parse_tracer_pid(s), Some(77));
    }
}
