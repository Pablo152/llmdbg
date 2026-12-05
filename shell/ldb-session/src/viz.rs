//! `ldb viz`: starts the live viewer's hub (`ldb-viz`, PRD F-85 to F-87) if it is not
//! running and prints its URL with the access token. Runs in the client: no session daemon
//! is involved. The handshake is in `docs/viz-protocol.md`, section 7: the hub holds
//! `flock` on `<base>/hub.lock` for its life and announces itself in `<base>/hub.json`
//! (`pid`, `port`, `token`, `url`), written atomically with mode 0600.

use crate::json::Json;
use crate::out::{self, Doc, Failure, Format, Status};
use crate::proto::Request;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long `ldb viz` waits for a hub it started to announce itself.
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// A running hub, as announced in `hub.json`.
#[derive(Clone, Debug)]
pub struct Hub {
    pub pid: i32,
    pub port: u16,
    pub url: String,
    pub started_now: bool,
}

fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => !matches!(s.rfind(')').and_then(|i| s.get(i + 2..i + 3)), Some("Z") | Some("X")),
        Err(_) => false,
    }
}

/// The hub's lock is held (a hub runs).
fn locked(base: &Path) -> bool {
    match std::fs::OpenOptions::new().read(true).write(true).open(base.join("hub.lock")) {
        Ok(f) => match f.try_lock() {
            Ok(()) => {
                let _ = f.unlock();
                false
            }
            Err(_) => true,
        },
        Err(_) => false,
    }
}

/// `hub.json`, if it names a live, listening hub.
pub fn running_hub(base: &Path) -> Option<Hub> {
    let text = std::fs::read_to_string(base.join("hub.json")).ok()?;
    let j = Json::parse(text.trim()).ok()?;
    if j.get("v").and_then(|v| v.as_u64()) != Some(1) {
        return None;
    }
    let pid = j.get("pid")?.as_i64()? as i32;
    let port = u16::try_from(j.get("port")?.as_u64()?).ok()?;
    let url = j.get("url")?.as_str()?.to_string();
    if !alive(pid) || !locked(base) {
        return None;
    }
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1)).ok()?;
    Some(Hub { pid, port, url, started_now: false })
}

/// The `ldb-viz` binary: `$LDB_VIZ`, next to this executable, or on `PATH`.
pub fn hub_binary() -> Result<PathBuf, Failure> {
    if let Some(p) = std::env::var_os("LDB_VIZ").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return if p.is_file() { Ok(p) } else { Err(Failure::new("not-found", format!("LDB_VIZ names {}, which does not exist", p.display())).fix("unset LDB_VIZ, or point it at the ldb-viz binary")) };
    }
    let mut looked = Vec::new();
    if let Ok(me) = std::env::current_exe() {
        let p = me.with_file_name("ldb-viz");
        if p.is_file() {
            return Ok(p);
        }
        looked.push(p.parent().map(|d| d.display().to_string()).unwrap_or_default());
    }
    for d in std::env::var("PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()) {
        let p = Path::new(d).join("ldb-viz");
        if p.is_file() {
            return Ok(p);
        }
    }
    looked.push("PATH".into());
    Err(Failure::new("not-found", format!("the viewer hub ldb-viz is not installed (looked in {})", looked.join(" and ")))
        .fix("cargo build --release -p ldb-viz (it is built next to ldb), or set LDB_VIZ=/path/to/ldb-viz"))
}

fn log_tail(path: &Path) -> String {
    let t = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = t.lines().collect();
    lines[lines.len().saturating_sub(5)..].join(" | ")
}

/// The running hub, started if needed.
pub fn ensure_hub(base: &Path, port: Option<u16>) -> Result<Hub, Failure> {
    if let Some(h) = running_hub(base) {
        return Ok(h);
    }
    let exe = hub_binary()?;
    // The hub prints its URL (with the access token) to this log: private to the user.
    let log_path = base.join("hub.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&log_path)
        .and_then(|f| {
            // A log created before (by an older ldb) keeps its mode: make it private too.
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            Ok(f)
        })
        .map_err(|e| Failure::new("io", format!("cannot open {}: {e}", log_path.display())))?;
    let log2 = log.try_clone().map_err(|e| Failure::new("io", e.to_string()))?;
    let mut cmd = Command::new(&exe);
    if let Some(p) = port {
        cmd.arg("--port").arg(p.to_string());
    }
    let mut child = cmd
        .env("LDB_DIR", base)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2))
        // In the client's process group: the hub calls setsid() first thing (as ldbd
        // does), which a process group leader could not (docs/viz-protocol.md section 7).
        .spawn()
        .map_err(|e| Failure::new("viz", format!("cannot start {}: {e}", exe.display())))?;
    let t0 = Instant::now();
    let mut child_done = false;
    loop {
        if let Some(mut h) = running_hub(base) {
            h.started_now = h.pid == child.id() as i32;
            return Ok(h);
        }
        if !child_done {
            if let Ok(Some(st)) = child.try_wait() {
                child_done = true;
                // 3: another hub holds the lock (a race); wait for its announcement.
                if st.code() != Some(3) {
                    return Err(Failure::new("viz", format!("ldb-viz exited ({st}) before announcing itself; {}: {}", log_path.display(), log_tail(&log_path))).fix(format!("check {}", log_path.display())));
                }
            }
        }
        if t0.elapsed() > START_TIMEOUT {
            return Err(Failure::new("viz", format!("ldb-viz did not announce itself in {} within {:?}", base.join("hub.json").display(), START_TIMEOUT)).fix(format!("check {}", log_path.display())));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `ldb viz [--port N]`: prints the result and returns the exit code.
pub fn main(req: &Request) -> i32 {
    let spec = crate::cmdline::find("viz").expect("viz command");
    let r: Result<(Doc, Hub), Failure> = (|| {
        let a = crate::cmdline::parse(spec, &req.argv[1..])?;
        let port = match a.get("port") {
            Some(p) => Some(p.parse::<u16>().map_err(|_| Failure::new("usage", format!("--port takes a TCP port number, not {p:?}")))?),
            None => None,
        };
        let base = crate::paths::base_dir().map_err(|e| Failure::new("io", e))?;
        let h = ensure_hub(&base, port)?;
        let mut d = Doc::new(
            "viz",
            format!("viewer: {}", h.url),
            Json::obj()
                .with("url", h.url.as_str())
                .with("port", h.port as u64)
                .with("hub_pid", h.pid)
                .with("started", h.started_now)
                .with("base", base.display().to_string()),
        );
        d.note(format!(
            "hub pid {} {} (log {}); it shows every session under {}",
            h.pid,
            if h.started_now { "started now" } else { "was already running" },
            base.join("hub.log").display(),
            base.display()
        ));
        d.note("read-only: the viewer shows what each session publishes and cannot send commands; the URL holds the access token, keep it private");
        Ok((d, h))
    })();
    let (res, st) = match r {
        Ok((d, h)) => (
            Ok(d),
            Status { text: format!("[viz | hub pid {} | 127.0.0.1:{}]", h.pid, h.port), json: Json::obj().with("state", "viz").with("hub_pid", h.pid).with("port", h.port as u64) },
        ),
        Err(f) => (Err(f), Status { text: "[viz | no hub]".into(), json: Json::obj().with("state", "viz").with("hub_pid", Json::Null) }),
    };
    let code = if res.is_ok() { crate::proto::EXIT_OK } else { crate::proto::EXIT_ERROR };
    let mut h = out::Handles::offline("raise --budget");
    let fmt = if req.format == Format::Json { Format::Json } else { Format::Text };
    print!("{}", out::render(&res, &st, fmt, req.budget, &mut h));
    let _ = std::io::stdout().flush();
    code
}
