//! ``session.active_list`` on the session authority: the live state of the turns it owns.
//!
//! PARITY: `gateway/session_active_list.py` @ a6d60ed (whole module).
//!
//! Desktop's silent-turn check and its sidebar poll read this verb. The row
//! shape is `server._session_live_item`'s: both `id` and `session_key` are the
//! session id. The authority boundary is not in this crate yet, so the handler
//! consumes the facts `live_entries` would supply as arguments; no refusal or
//! fallback value is invented here.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

/// Bounded refusal codes from `persistence/core/errors.py::AuthorityRefusal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityRefusal {
    InvalidParams,
    PermissionDenied,
}

impl AuthorityRefusal {
    /// The `reason` string the wire contract compares.
    pub fn reason(self) -> &'static str {
        match self {
            Self::InvalidParams => "invalid_params",
            Self::PermissionDenied => "permission_denied",
        }
    }
}

/// The facts one `LiveEntry` contributes, in the shape the upstream handler
/// reads them: its picker row, the closed-and-unviewed verdict, the handle's
/// execution state, `live.controls.snapshot(sid, generation)`,
/// `open_requests(live.event_stream, sid)`, and the masked pending admissions.
pub struct ActiveListEntry {
    pub session_id: String,
    pub row: Map<String, Value>,
    pub closed: bool,
    pub execution_state: String,
    pub control_snapshot: Vec<Value>,
    pub viewer_requests: Vec<Value>,
    pub pending: Vec<Map<String, Value>>,
}

/// Python truthiness of a JSON scalar (and of the empty containers rows may
/// carry). `float(x) or started` and `title or ""` depend on it.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `str()` of the scalar fields the wire contract declares as strings.
fn py_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        _ => value.to_string(),
    }
}

/// Python `float()` of a stored scalar. Numeric strings parse; bools follow
/// `float(True) == 1.0`; unusable values are handled by the caller's `or`.
fn py_float(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Python `int()` of a stored scalar: numeric strings and bools parse, floats
/// truncate toward zero.
fn py_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_f64().map(|n| n as i64),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// PARITY: `_status` (upstream lines 15-24). A question — a shared control or
/// a still-open viewer request — holds a running turn; an admitted turn not
/// yet claimed by the drain reads `starting`.
pub fn session_status(entry: &ActiveListEntry) -> &'static str {
    if entry.execution_state == "running" {
        if entry.control_snapshot.is_empty() && entry.viewer_requests.is_empty() {
            "working"
        } else {
            "waiting"
        }
    } else if entry
        .pending
        .iter()
        .any(|row| row.get("status").and_then(Value::as_str) == Some("queued"))
    {
        "starting"
    } else {
        "idle"
    }
}

/// PARITY: `active_list` (upstream lines 27-48). Parameters are checked before
/// capabilities; hidden chats stay in the feed because a chat open in a pane
/// still needs its turn's liveness. Only internal listing sources and closed
/// rows are omitted.
pub fn active_list(
    params: &Map<String, Value>,
    capabilities: &HashSet<String>,
    entries: &[ActiveListEntry],
) -> Result<Value, AuthorityRefusal> {
    if params
        .keys()
        .any(|key| key.as_str() != "profile" && key.as_str() != "current_session_id")
    {
        return Err(AuthorityRefusal::InvalidParams);
    }
    if !capabilities.contains("session:read") {
        return Err(AuthorityRefusal::PermissionDenied);
    }

    let current = params
        .get("current_session_id")
        .filter(|value| py_truthy(value))
        .map(py_text)
        .unwrap_or_default();
    let mut sessions = Vec::with_capacity(entries.len());
    for entry in entries {
        let source = entry.row.get("source").and_then(Value::as_str);
        if matches!(source, Some("kanban" | "tool" | "oneshot")) || entry.closed {
            continue;
        }
        let started = entry
            .row
            .get("started_at")
            .filter(|value| py_truthy(value))
            .and_then(py_float)
            .unwrap_or(0.0);
        let last_active = entry
            .row
            .get("ended_at")
            .filter(|value| py_truthy(value))
            .and_then(py_float)
            .unwrap_or(started);
        let message_count = entry
            .row
            .get("message_count")
            .filter(|value| py_truthy(value))
            .and_then(py_int)
            .unwrap_or(0);
        let model = entry
            .row
            .get("model")
            .filter(|value| py_truthy(value))
            .map(py_text)
            .unwrap_or_default();
        let title = entry
            .row
            .get("title")
            .filter(|value| py_truthy(value))
            .cloned()
            .unwrap_or_else(|| json!(""));
        let sid = &entry.session_id;
        sessions.push(json!({
            "current": sid.as_str() == current.as_str(),
            "id": sid,
            "session_key": sid,
            "last_active": last_active,
            "started_at": started,
            "message_count": message_count,
            "model": model,
            "preview": "",
            "title": title,
            "source": entry.row.get("source").cloned().unwrap_or(Value::Null),
            "status": session_status(entry),
        }));
    }
    Ok(json!({ "sessions": sessions }))
}
