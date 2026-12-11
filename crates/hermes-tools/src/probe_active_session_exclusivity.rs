//! Cross-process falsification of the per-session fence, ported from
//! `scripts/probe_active_session_exclusivity.py` @ a6d60ed (193 LOC).
//!
//! The unit tests share one interpreter, so they cannot see the failure this
//! probe exists to prevent: two SEPARATE gateway processes, each with its own
//! snapshot of a conversation, both writing to it. Run against the fork's own
//! `HERMES_HOME` so nothing here touches a real profile:
//!
//! ```text
//! python scripts/probe_active_session_exclusivity.py
//! ```
//!
//! It drives real `python -m tui_gateway.entry` processes over stdio
//! JSON-RPC. The standalone entry reserves the home's `gateway.lock` before it
//! opens `state.db`, so the second writer is refused at startup (exit 1)
//! before it exists rather than per turn:
//!
//! ```text
//! A  create S, submit          -> claims the session
//! B  start on the same home    -> refused at startup (exit 1), never ready
//! A  exits                     -> its reservation dies with it
//! B  start, resume S, submit   -> succeeds
//! ```
//!
//! No provider is required. The fence is checked BEFORE the agent is built, so
//! a submit that later fails for want of a model still proves who owns the
//! session.
//!
//! This module owns everything verifiable without spawning a process:
//! home/python/argv resolution, the JSON-RPC framing, the `gateway.ready`
//! predicate, the `runtime/active_sessions.json` registry read (UTF-8 BOM
//! tolerant, fail-open to `[]`), the stored-key lease predicate, the
//! second-writer refusal predicate, the resume/submit predicates, and the
//! exact `PASS`/`FAIL` line shape plus the final summary. Live work (process
//! spawn, stdio pumps, sleeps, `shutil.rmtree`) stays with the caller; the
//! timeouts and messages here pin the contract that caller must enforce.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python merges `os.environ` then overrides `HERMES_HOME` and
//!   `PYTHONUNBUFFERED`; here [`gateway_env_overrides`] returns only the two
//!   overrides and the caller merges them over its own environment.
//! - Python `shutil.rmtree(home, ignore_errors=True)` runs before the first
//!   check; the caller clears [`PROBE_HOME_DIR`] itself. This module only
//!   resolves the path ([`probe_home_for_repo`]).
//! - Python blocks on pipes with `time.time()` deadlines; here the predicates
//!   ([`is_ready_event`], [`response_matches_id`]) are pure and the timeout
//!   constants ([`READY_TIMEOUT_SECS`], [`CALL_TIMEOUT_SECS`]) are the values
//!   the caller must enforce.
//! - `parse_gateway_line` mirrors `_read` minus the blocking read: blank
//!   lines and JSON decode failures yield `None`; a closed pipe is the
//!   caller's [`ProbeError::ClosedPipe`], matching the upstream
//!   `RuntimeError` text.
//! - `(stderr or "")[-200:]` is [`stderr_tail`]: the last 200 Unicode scalar
//!   values, char-boundary safe. Python slices code points; byte slicing
//!   would panic in Rust, so over-long non-ASCII tails differ only in that
//!   they never split a character.
//! - `json.dumps(held)[:200]` is [`entries_preview`]: the first 200 Unicode
//!   scalar values of the compact JSON encoding. Key order follows
//!   `serde_json`, not CPython dict order; length checks (the only contract)
//!   are identical.

use std::fmt;
use std::path::{Path, PathBuf};

/// Seconds `Gateway.ready` waits for `gateway.ready` upstream.
pub const READY_TIMEOUT_SECS: f64 = 180.0;
/// Seconds `Gateway.call` waits for the matching `id` upstream.
pub const CALL_TIMEOUT_SECS: f64 = 180.0;
/// Timeout for the refused second-writer `subprocess.run` upstream.
pub const SECOND_WRITER_STARTUP_TIMEOUT_SECS: f64 = 180.0;
/// Seconds `a.proc.wait(30)` allows the killed owner to exit upstream.
pub const KILLED_OWNER_WAIT_SECS: u64 = 30;
/// Seconds `close()` waits after `terminate()` before `kill()` upstream.
pub const CLOSE_WAIT_SECS: u64 = 15;

/// `params.type` value that marks the gateway as ready.
pub const GATEWAY_READY_TYPE: &str = "gateway.ready";
/// Home reservation the standalone entry holds before opening `state.db`.
pub const GATEWAY_LOCK_FILE: &str = "gateway.lock";
/// Fresh profile directory wiped at the start of every probe run.
pub const PROBE_HOME_DIR: &str = ".probe-home";
/// Gateway entry module spawned by the probe.
pub const ENTRY_MODULE: &str = "tui_gateway.entry";
/// JSON-RPC version string in every request frame.
pub const JSONRPC_VERSION: &str = "2.0";
/// `session.create` always passes these columns upstream.
pub const CREATE_COLS: i64 = 80;
/// First-turn text that claims the session for A.
pub const PROBE_TEXT_A: &str = "probe: A takes the session";
/// Second-turn text that proves B may write after A dies.
pub const PROBE_TEXT_B: &str = "probe: B may write now";

/// Upstream check labels, in `main` order.
pub const LABEL_CREATE_CLAIMS_NOTHING: &str = "session.create claims nothing";
/// Upstream check labels, in `main` order.
pub const LABEL_FIRST_TURN_CLAIMS: &str = "A's first turn claims a session";
/// Upstream check labels, in `main` order.
pub const LABEL_LEASE_ON_STORED: &str =
    "the lease is keyed on the STORED session, not the runtime handle";
/// Upstream check labels, in `main` order.
pub const LABEL_SECOND_WRITER_REFUSED: &str = "B cannot start a second writer on A's home";
/// Upstream check labels, in `main` order.
pub const LABEL_RESUME_AFTER_DEATH: &str = "after A dies, B may resume";
/// Upstream check labels, in `main` order.
pub const LABEL_SUBMIT_ACCEPTED: &str = "and B's submit is accepted";

/// Success line printed when every check passes upstream.
pub const SUCCESS_MESSAGE: &str = "All cross-process checks passed.";

/// Live-harness failures. Messages mirror the upstream `RuntimeError` texts.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeError {
    /// `[{name}] gateway closed its pipe` from `_read`.
    ClosedPipe(String),
    /// `[{name}] timed out calling {method}` from `call`.
    CallTimeout {
        name: String,
        method: String,
    },
    /// `[{name}] never announced gateway.ready` from `ready`.
    NeverReady(String),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClosedPipe(name) => write!(f, "[{name}] gateway closed its pipe"),
            Self::CallTimeout { name, method } => {
                write!(f, "[{name}] timed out calling {method}")
            }
            Self::NeverReady(name) => write!(f, "[{name}] never announced gateway.ready"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// `REPO / ".probe-home"`: the fresh profile wiped each run upstream.
pub fn probe_home_for_repo(repo: &Path) -> PathBuf {
    repo.join(PROBE_HOME_DIR)
}

/// `REPO / "runtime" / "active_sessions.json"`, the fence registry file.
pub fn registry_path_for_home(home: &Path) -> PathBuf {
    home.join("runtime").join("active_sessions.json")
}

/// Upstream `PYTHON` resolution: `venv/Scripts/python.exe` when it exists
/// (Windows layout), else `venv/bin/python` (POSIX layout).
pub fn python_candidate_for_repo(repo: &Path) -> PathBuf {
    let windows = repo
        .join("venv")
        .join("Scripts")
        .join("python.exe");
    if windows.exists() {
        windows
    } else {
        repo.join("venv").join("bin").join("python")
    }
}

/// Upstream `Popen` argv: `[PYTHON, "-u", "-m", "tui_gateway.entry"]`.
pub fn gateway_argv(python: &Path) -> Vec<String> {
    vec![
        python.to_string_lossy().into_owned(),
        "-u".to_string(),
        "-m".to_string(),
        ENTRY_MODULE.to_string(),
    ]
}

/// The two environment overrides upstream sets over `os.environ`.
pub fn gateway_env_overrides(home: &Path) -> Vec<(String, String)> {
    vec![
        (
            "HERMES_HOME".to_string(),
            home.to_string_lossy().into_owned(),
        ),
        ("PYTHONUNBUFFERED".to_string(), "1".to_string()),
    ]
}

/// Next JSON-RPC `id`: `str(self._next)` then increment. Starts at `"1"`.
pub fn next_request_id(next: &mut u64) -> String {
    let id = *next;
    *next = next.wrapping_add(1);
    id.to_string()
}

/// One JSON-RPC request frame plus its trailing newline, as written to
/// the gateway's stdin upstream.
pub fn encode_jsonrpc_request(
    id: &str,
    method: &str,
    params: &serde_json::Value,
) -> String {
    let frame = serde_json::json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "method": method,
        "params": params,
    });
    let mut out = serde_json::to_string(&frame).unwrap_or_default();
    out.push('\n');
    out
}

/// Upstream `_read` minus the blocking readline: strip the line; blank or
/// undecodable input yields `None` (skipped by `ready`/`call`).
pub fn parse_gateway_line(line: &str) -> Option<serde_json::Value> {
    let trimmed = line.strip_suffix('\n').unwrap_or(line).trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

/// Upstream `ready` predicate: `method == "event"` and
/// `params.type == "gateway.ready"`.
pub fn is_ready_event(msg: &serde_json::Value) -> bool {
    if msg.get("method").and_then(|v| v.as_str()) != Some("event") {
        return false;
    }
    msg.get("params")
        .and_then(|p| p.get("type"))
        .and_then(|v| v.as_str())
        == Some(GATEWAY_READY_TYPE)
}

/// Upstream `call` match: the frame whose `id` equals the request `id`.
/// The request id is always a string, so a non-string `id` never matches.
pub fn response_matches_id(msg: &serde_json::Value, id: &str) -> bool {
    msg.get("id").and_then(|v| v.as_str()) == Some(id)
}

/// Strip one UTF-8 BOM, mirroring `read_text(encoding="utf-8-sig")`.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Upstream `registry(home)`: parse `runtime/active_sessions.json` and return
/// its `entries` list. Any failure (missing file, bad JSON, missing or
/// non-list `entries`) yields `[]`.
pub fn read_registry_entries(home: &Path) -> Vec<serde_json::Value> {
    let path = registry_path_for_home(home);
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => return Vec::new(),
    };
    let text = strip_bom(&text);
    let parsed: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    match parsed.get("entries") {
        Some(serde_json::Value::Array(entries)) => entries.clone(),
        _ => Vec::new(),
    }
}

/// The stored lease key: `entry["session_id"]` when it is a string.
pub fn stored_session_key(entry: &serde_json::Value) -> Option<String> {
    entry
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Upstream lease check: `bool(key) and key != sid_a`. A missing or empty
/// key never counts; a lease keyed on the live runtime id fences nothing
/// because two processes resuming one conversation have different runtime
/// ids by construction.
pub fn lease_is_stored_key(stored: Option<&str>, runtime_session_id: &str) -> bool {
    match stored {
        Some(key) if !key.is_empty() && key != runtime_session_id => true,
        _ => false,
    }
}

/// Upstream refusal check: `returncode == 1` and `"gateway.ready"` never
/// appeared on stdout.
pub fn is_second_writer_refused(returncode: i32, stdout: &str) -> bool {
    returncode == 1 && !stdout.contains(GATEWAY_READY_TYPE)
}

/// Upstream resume check: `"result" in resumed`.
pub fn resume_accepted(response: &serde_json::Value) -> bool {
    response.get("result").is_some()
}

/// Upstream submit check: `retried.get("error") is None`. Both a missing
/// `error` field and an explicit JSON null count as accepted.
pub fn submit_accepted(response: &serde_json::Value) -> bool {
    matches!(response.get("error"), None | Some(serde_json::Value::Null))
}

/// Upstream `check` line:
/// `"  PASS  {label}"` or `"  FAIL  {label} -- {detail}"`.
pub fn format_check(label: &str, ok: bool, detail: &str) -> String {
    let mut out = String::new();
    out.push_str(if ok { "  PASS  " } else { "  FAIL  " });
    out.push_str(label);
    if !detail.is_empty() {
        out.push_str(" -- ");
        out.push_str(detail);
    }
    out
}

/// Upstream `(stderr or "")[-200:]`: last 200 Unicode scalar values,
/// never splitting a character.
pub fn stderr_tail(stderr: &str) -> &str {
    let count = stderr.chars().count();
    if count <= 200 {
        return stderr;
    }
    let skip = count - 200;
    let byte_start = stderr
        .char_indices()
        .nth(skip)
        .map(|(i, _)| i)
        .unwrap_or(stderr.len());
    &stderr[byte_start..]
}

/// Upstream `json.dumps(held)[:200]`: first 200 Unicode scalar values of the
/// compact JSON encoding of the registry entries.
pub fn entries_preview(entries: &[serde_json::Value]) -> String {
    let full = serde_json::to_string(entries).unwrap_or_default();
    if full.chars().count() <= 200 {
        return full;
    }
    full.chars().take(200).collect()
}

/// Upstream `main` return: `1` with `FAILED: N check(s): a, b` when any check
/// failed, else `0` with `All cross-process checks passed.`.
pub fn final_report(failures: &[String]) -> (String, i32) {
    if failures.is_empty() {
        (SUCCESS_MESSAGE.to_string(), 0)
    } else {
        (
            format!("FAILED: {} check(s): {}", failures.len(), failures.join(", ")),
            1,
        )
    }
}
