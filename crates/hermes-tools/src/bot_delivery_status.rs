//! Read-only view of one bot's unsettled `message_agent` deliveries.
//!
//! PARITY: `bots/delivery_status.py` @ a6d60ed (192 LOC), reached through the
//! `tools/bot_delivery_status.py` shim (34 LOC, status missing).
//!
//! The receipts already exist: every local delivery the sender's
//! `message_agent` admits lands in the TARGET profile's
//! `runtime/bot_live_delivery/<id>.json`, stamped `author.id == "bot:<sender>"`.
//! This module only reads them: queued / working / waiting-on-you / failed.
//! Nothing here writes, claims, cancels, or resends a delivery.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Roster discovery (`bots.roster_probe._roster` / `_handle` source) is not
//!   reimplemented here; the caller passes the explicit `profiles` roster
//!   (upstream's `profiles` override). [`handle_for_name`] ports `_handle`
//!   1:1 so handles stay identical.
//! - The persistence join (`stored_admission_status` / `stored_live_state`,
//!   which need `persistence_assembly`) is a caller-injected [`LiveState`]
//!   closure. [`no_live_state`] returns `(None, None)` — the durable-only
//!   view — until the authority crate lands.
//! - The stat-identity receipt cache (`_RECEIPT_CACHE`) is omitted: every
//!   poll re-reads what changed. Same observable rows, no stale snapshot to
//!   share across threads; the only cost is re-parsing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// How long a failed delivery stays listed after its last receipt write.
/// Upstream `FAILED_VISIBLE_SECONDS = 24 * 3600`.
pub const FAILED_VISIBLE_SECONDS: f64 = 24.0 * 3600.0;

/// Preview cap in characters. Upstream `PREVIEW_CHARS = 140`.
pub const PREVIEW_CHARS: usize = 140;

/// Pending receipt statuses: still on the strip. Upstream `_PENDING_RECEIPTS`.
fn is_pending_receipt(status: &str) -> bool {
    matches!(status, "queued" | "claimed" | "canonical")
}

/// Failed receipt statuses: shown with a reason, then expire. Upstream
/// `_FAILED_RECEIPTS`.
fn is_failed_receipt(status: &str) -> bool {
    matches!(status, "failed" | "cancelled" | "ambiguous")
}

/// The strip state of one receipt, or `None` when it is settled and drops off
/// the strip. Upstream `delivery_state`.
pub fn delivery_state(
    receipt_status: &str,
    admission_status: Option<&str>,
    waiting_on: Option<&str>,
) -> Option<&'static str> {
    if is_failed_receipt(receipt_status) {
        return Some("failed");
    }
    if !is_pending_receipt(receipt_status) {
        return None;
    }
    if admission_status == Some("unknown") {
        return Some("failed");
    }
    if waiting_on.is_some() && admission_status == Some("started") {
        return Some("waiting_on_you");
    }
    match admission_status {
        Some("queued") => Some("queued"),
        Some("started") => Some("working"),
        Some("terminal") => Some("claimed"),
        _ => {
            if receipt_status == "claimed" {
                Some("claimed")
            } else {
                Some("queued")
            }
        }
    }
}

/// Typed reason for a failed row. Upstream `_failure_reason`.
pub fn failure_reason(
    status: &str,
    reason: Option<&str>,
    admission_status: Option<&str>,
) -> String {
    if status == "ambiguous" || admission_status == Some("unknown") {
        return "unknown_outcome".to_string();
    }
    let kept = match reason {
        Some(r) if !r.is_empty() => r,
        _ => {
            if status == "cancelled" {
                "cancelled"
            } else {
                "unknown"
            }
        }
    };
    kept.to_string()
}

/// The body the sender wrote, without the `Message from ... (@x): ` signature.
/// Upstream `_preview`.
pub fn preview(message: Option<&str>) -> String {
    let mut text = message.unwrap_or("").to_string();
    if let Some(idx) = text.find("): ") {
        let (head, body) = text.split_at(idx);
        if head.starts_with("Message from ") {
            text = body[3..].to_string();
        }
    }
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= PREVIEW_CHARS {
        collapsed
    } else {
        let head: String = collapsed.chars().take(PREVIEW_CHARS - 1).collect();
        format!("{head}…")
    }
}

/// The @handle a local profile answers to. Upstream
/// `bots.roster_probe._handle`: the default profile is `hermes` only while no
/// real profile holds that name.
pub fn handle_for_name(name: &str, names: &[String]) -> String {
    if name == "default" && !names.iter().any(|n| n == "hermes") {
        "hermes".to_string()
    } else {
        name.to_string()
    }
}

/// `(admission_status | None, waiting_on | None)` for one pending receipt.
/// Upstream `LiveState`: `waiting_on` is the kind of the target's open prompt
/// (`"clarify"` / `"approval"`).
pub type LiveState = dyn Fn(&str, &Path, &Value) -> (Option<String>, Option<String>);

/// Default join when the target's authority is not in this process: durable
/// state only (an open prompt lives in the owner's memory, so it cannot be
/// seen from here). Mirrors `stored_live_state` returning `(None, None)`
/// without the persistence read.
pub fn no_live_state(_name: &str, _home: &Path, _record: &Value) -> (Option<String>, Option<String>) {
    (None, None)
}

/// Parse receipt text: `Some` for a JSON object, `None` for malformed,
/// foreign (non-object), or BOM-only input. Upstream `_read_receipt` without
/// the file read.
pub fn parse_receipt_text(text: &str) -> Option<Value> {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    match serde_json::from_str::<Value>(stripped) {
        Ok(Value::Object(map)) => Some(Value::Object(map)),
        _ => None,
    }
}

/// One receipt file, or `None` for a file that is gone or is not a receipt
/// (malformed, foreign). Any other read failure is returned so the poll
/// fails instead of answering a shorter list. Upstream `_read_receipt`.
pub fn read_receipt(path: &Path) -> std::io::Result<Option<Value>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    Ok(parse_receipt_text(&text))
}

fn mtime_secs(path: &Path) -> std::io::Result<f64> {
    let modified = fs::metadata(path)?.modified()?;
    Ok(modified
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0))
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// `(path, record, mtime)` for every readable receipt under `home`.
/// Vanished files and malformed/foreign bodies are skipped; any other read
/// failure propagates so the caller fails the poll. Upstream `_receipts`
/// without the stat-identity cache (every poll re-reads).
pub fn receipts(home: &Path) -> std::io::Result<Vec<(PathBuf, Value, f64)>> {
    let root = home.join("runtime").join("bot_live_delivery");
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let dir = match fs::read_dir(&root) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in dir {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let since = match mtime_secs(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let record = match read_receipt(&path)? {
            Some(r) => r,
            None => continue,
        };
        out.push((path, record, since));
    }
    Ok(out)
}

/// One unsettled delivery row. Upstream `list_sender_deliveries` dict shape.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryRow {
    /// Receipt file stem (`<id>` of `<id>.json`).
    pub delivery_id: String,
    /// Target profile folder id.
    pub target: String,
    /// `@handle` from [`handle_for_name`].
    pub target_handle: String,
    /// Strip state: `queued` / `working` / `waiting_on_you` / `claimed` /
    /// `failed`.
    pub state: String,
    /// Receipt mtime, seconds since the Unix epoch.
    pub since: f64,
    /// Body preview from [`preview`].
    pub preview: String,
    /// Open-prompt kind, present only when `state == "waiting_on_you"`.
    pub waiting_on: Option<String>,
    /// Typed failure reason, present only when `state == "failed"`.
    pub reason: Option<String>,
    /// Truncated `error` field (500 chars), present only on some failures.
    pub error: Option<String>,
}

/// Current time in seconds since the Unix epoch (upstream `time.time()`).
pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Every unsettled local delivery `sender` made, newest first. `profiles` is
/// the explicit roster (`(folder id, home)`); the sender's own entry is
/// skipped. Settled replies drop off; failed ones stay for
/// [`FAILED_VISIBLE_SECONDS`]. Upstream `list_sender_deliveries` with the
/// `profiles` override (roster discovery lives with the roster-probe port).
pub fn list_sender_deliveries(
    sender: &str,
    profiles: &[(String, PathBuf)],
    live_state: &LiveState,
    now: f64,
) -> std::io::Result<Vec<DeliveryRow>> {
    let author_id = format!("bot:{sender}");
    let names: Vec<String> = profiles.iter().map(|(n, _)| n.clone()).collect();
    let mut rows: Vec<DeliveryRow> = Vec::new();
    for (name, home) in profiles {
        if name == sender {
            continue;
        }
        for (path, record, since) in receipts(home)? {
            let status = record
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !is_pending_receipt(status) && !is_failed_receipt(status) {
                continue;
            }
            let author_ok = record
                .get("author")
                .and_then(Value::as_object)
                .and_then(|a| a.get("id"))
                .and_then(Value::as_str)
                == Some(author_id.as_str());
            if !author_ok {
                continue;
            }
            let (admission, waiting_on) = if is_failed_receipt(status) {
                if now - since > FAILED_VISIBLE_SECONDS {
                    continue;
                }
                (None, None)
            } else {
                live_state(name, home, &record)
            };
            let Some(state) = delivery_state(
                status,
                admission.as_deref(),
                waiting_on.as_deref(),
            ) else {
                continue;
            };
            let delivery_id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let row_preview = preview(record.get("message").and_then(Value::as_str));
            let mut row = DeliveryRow {
                delivery_id,
                target: name.clone(),
                target_handle: handle_for_name(name, &names),
                state: state.to_string(),
                since,
                preview: row_preview,
                waiting_on: None,
                reason: None,
                error: None,
            };
            if state == "waiting_on_you" {
                row.waiting_on = waiting_on;
            }
            if state == "failed" {
                let reason_str = record.get("reason").and_then(Value::as_str);
                row.reason = Some(failure_reason(
                    status,
                    reason_str,
                    admission.as_deref(),
                ));
                if let Some(Value::String(err)) = record.get("error") {
                    if !err.is_empty() {
                        row.error = Some(truncate_chars(err, 500));
                    }
                }
            }
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| b.since.total_cmp(&a.since));
    Ok(rows)
}
