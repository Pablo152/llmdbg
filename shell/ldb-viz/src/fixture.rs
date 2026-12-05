//! Fixture mode: replaying a recorded event stream (`events.jsonl`) for development and for
//! checking the page by eye. `ldb-viz --fixture FILE` loads recordings; the page opened at
//! `/?fixture=NAME&speed=S` asks for `/api/v1/stream?fixture=NAME&speed=S`, which gets a
//! private hub fed by a replay thread at that speed (so each viewer sees the whole replay
//! from the start, and live sessions are not mixed in).

use crate::hub::{Hub, Msg};
use crate::json::Json;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// Longest pause between two replayed events, however far apart they were recorded.
pub const MAX_GAP: Duration = Duration::from_secs(2);

pub struct Fixture {
    /// File name without `.events.jsonl` / `.jsonl`.
    pub name: String,
    pub lines: Vec<String>,
}

impl Fixture {
    pub fn load(path: &Path) -> Result<Fixture, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("fixture");
        let name = file.strip_suffix(".events.jsonl").or_else(|| file.strip_suffix(".jsonl")).unwrap_or(file).to_string();
        let lines: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
        if lines.is_empty() {
            return Err(format!("{}: no events", path.display()));
        }
        Ok(Fixture { name, lines })
    }
}

/// `speed` from the URL: a factor (default 1), or `max`/`0` for no pauses at all.
pub fn parse_speed(s: Option<&str>) -> f64 {
    match s.map(str::trim) {
        None | Some("") => 1.0,
        Some("max") | Some("inf") | Some("0") => f64::INFINITY,
        Some(x) => match x.trim_end_matches('x').parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => v.clamp(0.01, 1e6),
            Ok(v) if v.is_infinite() => f64::INFINITY,
            _ => 1.0,
        },
    }
}

/// Replays each fixture into `hub` on its own thread, all starting together. Each thread
/// ends when its recording is done or when the hub has been dropped (the viewer left).
pub fn spawn_replay(hub: Weak<Hub>, fixtures: Vec<Arc<Fixture>>, speed: f64) {
    for fx in fixtures {
        let hub = hub.clone();
        let _ = std::thread::Builder::new().name("ldb-viz-replay".into()).spawn(move || replay(&hub, &fx, speed));
    }
}

fn sleep_while_alive(hub: &Weak<Hub>, d: Duration) -> bool {
    let end = std::time::Instant::now() + d;
    loop {
        if hub.strong_count() == 0 {
            return false;
        }
        let now = std::time::Instant::now();
        if now >= end {
            return true;
        }
        std::thread::sleep((end - now).min(Duration::from_millis(50)));
    }
}

pub fn replay(hub: &Weak<Hub>, fx: &Fixture, speed: f64) {
    let origin = crate::fold::Origin::replay(&fx.name);
    let mut prev_ts: Option<f64> = None;
    let mut n = 0usize;
    for line in &fx.lines {
        let Ok(ev) = Json::parse(line) else { continue };
        if speed.is_finite() {
            if let (Some(p), Some(t)) = (prev_ts, ev.get("ts").and_then(Json::as_f64)) {
                let gap = Duration::from_secs_f64(((t - p) / speed).clamp(0.0, MAX_GAP.as_secs_f64()));
                if !sleep_while_alive(hub, gap) {
                    return;
                }
            }
        }
        if let Some(t) = ev.get("ts").and_then(Json::as_f64) {
            prev_ts = Some(t);
        }
        let Some(h) = hub.upgrade() else { return };
        h.apply(|s| ((), s.ingest(&origin, &ev)));
        n += 1;
    }
    if let Some(h) = hub.upgrade() {
        let done = Json::obj().with("fixture", fx.name.as_str()).with("events", n).with("done", true);
        h.apply(|_| ((), vec![Msg::new("replay", done)]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds() {
        assert_eq!(parse_speed(None), 1.0);
        assert_eq!(parse_speed(Some("4")), 4.0);
        assert_eq!(parse_speed(Some("4x")), 4.0);
        assert_eq!(parse_speed(Some("0.5")), 0.5);
        assert!(parse_speed(Some("max")).is_infinite());
        assert!(parse_speed(Some("0")).is_infinite());
        assert_eq!(parse_speed(Some("-3")), 1.0);
        assert_eq!(parse_speed(Some("nan")), 1.0);
        assert_eq!(parse_speed(Some("junk")), 1.0);
    }
}
