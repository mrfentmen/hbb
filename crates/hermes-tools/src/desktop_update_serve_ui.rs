//! Loopback shim for the desktop update hand-off, ported from
//! `scripts/desktop-update/serve-ui.py` @ a6d60ed (81 LOC).
//!
//! Module-name mapping: inventory key `scripts.desktop-update.serve-ui`
//! contains dashes, which are illegal in a Rust identifier, so each `-`
//! becomes `_`: `desktop_update_serve_ui` (`desktop-update` -> `desktop_update`,
//! `serve-ui` -> `serve_ui`). Existing `desktop_ui` (`tools/desktop_ui.py`) is
//! a different module and is untouched.
//!
//! Upstream behavior: two GET routes — `/` serves the `ui.html` bytes read
//! once at startup, `/progress` serves the JSON status file the orchestrator
//! writes (`{"status": "running"|"done"|"error", ...}`) with
//! `elapsed_seconds` stamped per request from `started_at`, never from the
//! file. Anything else is 404. Every 200 carries
//! `Cache-Control: no-store`. The server binds `127.0.0.1:0`, prints the
//! ephemeral port, and serves until killed; when `owner_pid > 0` a 2s ticker
//! exits the process once that PID is gone (POSIX-only helper — Windows has
//! its own listener).
//!
//! Executor seam (Cargo.toml is frozen): this module owns the pure contract
//! — argv parsing, routing, `elapsed_seconds` stamping, status-file
//! fallback, response shaping, owner-liveness predicate, and loopback bind.
//! The accept loop that writes HTTP bytes on the bound socket stays with the
//! caller (a thin binary), which maps [`ServedResponse`] to headers/body.
//! No new dependency is introduced: only `std`, `serde_json`, `thiserror`,
//! and `libc` (already in the crate).

use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// `Content-Type` for `/`: `ui.html` bytes.
pub const HTML_CONTENT_TYPE: &str = "text/html; charset=utf-8";
/// `Content-Type` for `/progress`.
pub const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";
/// Every 200 response carries this `Cache-Control` value.
pub const CACHE_CONTROL: &str = "no-store";

/// Prefix match for the progress route (upstream uses `startswith`).
pub const PROGRESS_PREFIX: &str = "/progress";
/// Exact path of the UI route.
pub const ROOT_PATH: &str = "/";

/// Loopback interface the shim binds (never `0.0.0.0`).
pub const LOOPBACK: &str = "127.0.0.1";

/// Typed argv failures. Paths never appear in messages (secret-adjacent).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ServeUiError {
    /// Fewer than 2 positional args (`html_path`, `status_path`).
    #[error("serve-ui needs html_path and status_path arguments")]
    MissingArgs,
    /// `started_at` is not a float.
    #[error("invalid started_at (expected float seconds)")]
    InvalidStartedAt,
    /// `owner_pid` is not an integer.
    #[error("invalid owner_pid (expected integer)")]
    InvalidOwnerPid,
}

/// Startup config mirroring `sys.argv[1..4]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ServeUiConfig {
    /// `ui.html` file read once at startup.
    pub html_path: PathBuf,
    /// Status JSON the orchestrator rewrites.
    pub status_path: PathBuf,
    /// Epoch seconds the elapsed clock counts from.
    pub started_at_secs: f64,
    /// Hand-off owner; `0` means no watchdog.
    pub owner_pid: i64,
}

/// Parse full `argv` (including `argv[0]`).
/// `argv[1]` html, `argv[2]` status, optional `argv[3]` float `started_at`
/// (defaults to now), optional `argv[4]` int `owner_pid` (defaults to 0).
pub fn parse_argv(argv: &[String]) -> Result<ServeUiConfig, ServeUiError> {
    if argv.len() < 3 {
        return Err(ServeUiError::MissingArgs);
    }
    let started_at_secs = if argv.len() > 3 {
        argv[3].parse::<f64>().map_err(|_| ServeUiError::InvalidStartedAt)?
    } else {
        now_secs()
    };
    let owner_pid = if argv.len() > 4 {
        argv[4].parse::<i64>().map_err(|_| ServeUiError::InvalidOwnerPid)?
    } else {
        0
    };
    Ok(ServeUiConfig {
        html_path: PathBuf::from(&argv[1]),
        status_path: PathBuf::from(&argv[2]),
        started_at_secs,
        owner_pid,
    })
}

/// Read the UI file once at startup (binary, like upstream's `"rb"` open).
pub fn load_html(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Current epoch seconds as `f64`.
pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `max(0, int(now - started))`, with Python `int()` truncation toward zero.
pub fn elapsed_seconds(now_secs: f64, started_at_secs: f64) -> i64 {
    ((now_secs - started_at_secs).trunc() as i64).max(0)
}

/// Route for a request-target, mirroring `Handler.do_GET` exactly:
/// `startswith("/progress")` wins, then exact `"/"`, else 404.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeRoute {
    Progress,
    Root,
    NotFound,
}

pub fn route(path: &str) -> ServeRoute {
    if path.starts_with(PROGRESS_PREFIX) {
        ServeRoute::Progress
    } else if path == ROOT_PATH {
        ServeRoute::Root
    } else {
        ServeRoute::NotFound
    }
}

/// Shaped response: status plus optional `Content-Type`; 200s also carry
/// `Cache-Control: no-store` and `Content-Length = body.len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedResponse {
    pub status: u16,
    pub content_type: Option<&'static str>,
    pub body: Vec<u8>,
}

impl ServedResponse {
    pub fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self { status: 200, content_type: Some(content_type), body }
    }

    pub fn not_found() -> Self {
        Self { status: 404, content_type: None, body: Vec::new() }
    }

    pub fn content_length(&self) -> usize {
        self.body.len()
    }

    /// `Some("no-store")` on 200, `None` otherwise.
    pub fn cache_control(&self) -> Option<&'static str> {
        if self.status == 200 { Some(CACHE_CONTROL) } else { None }
    }
}

/// Build the `/progress` body from raw status-file bytes.
///
/// Mirrors `progress_body()`: unreadable bytes, invalid JSON, or a JSON value
/// that is not an object fall back to `{"status": "running", "message": ""}`;
/// `elapsed_seconds` is then stamped (overwriting any filed value) and the
/// map is re-serialized. `None` is a missing/unreadable file.
pub fn render_progress_body(
    status_bytes: Option<&[u8]>,
    now_secs: f64,
    started_at_secs: f64,
) -> Vec<u8> {
    let mut state: serde_json::Map<String, serde_json::Value> = status_bytes
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_else(|| {
            let mut m = serde_json::Map::new();
            m.insert("status".to_string(), serde_json::Value::from("running"));
            m.insert("message".to_string(), serde_json::Value::from(""));
            m
        });
    state.insert(
        "elapsed_seconds".to_string(),
        serde_json::Value::from(elapsed_seconds(now_secs, started_at_secs)),
    );
    serde_json::to_vec(&serde_json::Value::Object(state)).unwrap_or_else(|_| b"{}".to_vec())
}

/// Read the status file (missing/unreadable -> `None` -> running fallback).
pub fn read_status_bytes(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// Pure dispatch: pick body and content type from `path` without I/O.
pub fn serve_path(
    path: &str,
    html: &[u8],
    status_bytes: Option<&[u8]>,
    now_secs: f64,
    started_at_secs: f64,
) -> ServedResponse {
    match route(path) {
        ServeRoute::Progress => ServedResponse::ok(
            JSON_CONTENT_TYPE,
            render_progress_body(status_bytes, now_secs, started_at_secs),
        ),
        ServeRoute::Root => ServedResponse::ok(HTML_CONTENT_TYPE, html.to_vec()),
        ServeRoute::NotFound => ServedResponse::not_found(),
    }
}

/// True when the owner PID is gone and the shim must exit.
///
/// Mirrors `exit_with_owner`: `kill(pid, 0)` success or permission error
/// means alive; missing PID means gone. `pid <= 0` means no watchdog.
/// POSIX-only per upstream (Windows has its own listener): non-Unix always
/// returns `false`.
pub fn owner_gone(owner_pid: i64) -> bool {
    if owner_pid <= 0 {
        return false;
    }
    #[cfg(unix)]
    {
        if owner_pid > i64::from(i32::MAX) {
            return true;
        }
        // SAFETY: `kill(pid, 0)` performs no action; it only reports liveness.
        let rc = unsafe { libc::kill(owner_pid as libc::pid_t, 0) };
        if rc == 0 {
            return false;
        }
        match io::Error::last_os_error().raw_os_error() {
            Some(code) if code == libc::ESRCH as i32 => true,
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// `true` when the watchdog thread should run (`owner_pid > 0`).
pub fn watchdog_active(owner_pid: i64) -> bool {
    owner_pid > 0
}

/// Bind `127.0.0.1:0` and return the listener plus its ephemeral port.
/// The caller prints the port (upstream `print(..., flush=True)`) and runs
/// its accept loop mapping [`serve_path`] results to HTTP bytes.
pub fn bind_loopback() -> io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind((LOOPBACK, 0))?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}
