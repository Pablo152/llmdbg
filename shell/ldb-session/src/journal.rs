//! The journal: one JSON object per line in `journal.jsonl` of the session directory.
//!
//! Each command adds `{"seq", "time", "client", "argv", "ok", "digest", "event"}`; each
//! note `{"seq", "time", "note"}`; the daemon's start `{"seq", "time", "start", "pid"}`.
//! `digest` is the first line of the command's text output (or its error), at most 200
//! characters. A new daemon moves the previous journal to `journal.prev.jsonl`.

use crate::json::Json;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Journal {
    path: PathBuf,
    file: Option<File>,
    pub seq: u64,
}

pub fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// `HH:MM:SSZ` of a Unix time (UTC).
pub fn clock(t: f64) -> String {
    let s = t as u64 % 86_400;
    format!("{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

pub fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut x: String = s.chars().take(n.saturating_sub(3)).collect();
        x.push_str("...");
        x
    }
}

impl Journal {
    /// Starts a fresh journal (the old one becomes `prev`).
    pub fn start(path: &Path, prev: &Path) -> Journal {
        if path.exists() {
            let _ = std::fs::rename(path, prev);
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        let mut j = Journal { path: path.to_path_buf(), file, seq: 0 };
        j.append(Json::obj().with("start", true).with("pid", std::process::id()));
        j
    }

    /// A journal that writes nowhere (in-process tests).
    pub fn none() -> Journal {
        Journal { path: PathBuf::new(), file: None, seq: 0 }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn append(&mut self, mut j: Json) -> u64 {
        self.seq += 1;
        let mut o = Json::obj().with("seq", self.seq).with("time", (now_secs() * 1000.0).round() / 1000.0);
        if let Json::Obj(m) = &mut j {
            for (k, v) in m.drain(..) {
                o.set(&k, v);
            }
        }
        if let Some(f) = &mut self.file {
            let mut line = o.to_string();
            line.push('\n');
            let _ = f.write_all(line.as_bytes());
        }
        self.seq
    }

    pub fn command(&mut self, client: i64, argv: &[String], ok: bool, digest: &str, event: Option<String>) -> u64 {
        self.append(
            Json::obj()
                .with("client", client)
                .with("argv", argv.to_vec())
                .with("ok", ok)
                .with("digest", clip(digest, 200))
                .with_opt("event", event),
        )
    }

    /// The results of an experiment: its id, its text and a few summary lines.
    pub fn experiment(&mut self, id: &str, spec: &str, summary: &[String]) -> u64 {
        self.append(Json::obj().with("experiment", id).with("spec", spec).with("summary", summary.to_vec()))
    }

    pub fn note(&mut self, text: &str) -> u64 {
        self.append(Json::obj().with("note", text))
    }
}

/// Reads a journal file into entries (malformed lines are skipped).
pub fn read(path: &Path) -> Vec<Json> {
    let Ok(s) = std::fs::read_to_string(path) else { return Vec::new() };
    s.lines().filter_map(|l| Json::parse(l).ok()).collect()
}

/// One entry as a text line.
pub fn entry_text(e: &Json) -> String {
    let seq = e.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
    let t = e.get("time").and_then(|v| if let Json::Float(f) = v { Some(*f) } else { v.as_u64().map(|x| x as f64) }).unwrap_or(0.0);
    let head = format!("#{seq} {}", clock(t));
    if let Some(n) = e.get("note").and_then(|v| v.as_str()) {
        return format!("{head} note: {n}");
    }
    if e.get("start").is_some() {
        return format!("{head} daemon started (pid {})", e.get("pid").and_then(|v| v.as_u64()).unwrap_or(0));
    }
    let argv: Vec<String> = e
        .get("argv")
        .and_then(|a| a.as_arr())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let ok = e.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
    let digest = e.get("digest").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(x) = e.get("experiment").and_then(|v| v.as_str()) {
        let lines: Vec<&str> = e.get("summary").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|l| l.as_str()).collect()).unwrap_or_default();
        return format!("{head} experiment {x}: {}", lines.join(" | "));
    }
    // An experiment's text has several lines: one line here.
    format!("{head} ldb {} -> {}{digest}", argv.join(" ").replace('\n', "; "), if ok { "" } else { "error: " })
}
