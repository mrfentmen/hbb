//! Browser CDP supervisor sync contract, ported from the shim target.
//!
//! PARITY: `tools/browser_supervisor.py` @ a6d60ed is a 34-line shim that
//! forwards to `browser/supervisor.py` @ a6d60ed (plus
//! `browser/supervisor_dialogs.py` and `browser/supervisor_frames.py`).
//! This module ports the transport-free contract: dialog-policy constants,
//! `{"ok": …}` fail shapes, respond/evaluate/insert guards, snapshot shape,
//! frame-tree caps, ring trim, evaluate-result parsing, bridge-URL gate,
//! reconnect budget, CDP-URL redaction, and the registry replace/stop rules.
//!
//! DOCUMENTED DIVERGENCES:
//! - No WebSocket, thread, loop, or CDP I/O lives here. `start`/`stop`,
//!   `_run`, `_read_loop`, `_attach_initial_page`, and every `_cdp` call need
//!   a live browser endpoint and stay with the future backend.
//! - Dialog `to_dict` keeps page text verbatim. Upstream redacts
//!   `message`/`default_prompt` via `agent.redact.redact_sensitive_text`,
//!   which has no ported crate yet; redaction is the caller's job.
//! - `redact_cdp_error_text` is a subset: userinfo, query values, and 32+
//!   char path segments are masked and `/devtools/<kind>/<uuid|32hex>` is
//!   kept. The `redact_sensitive_text` pre-pass has no port; text without a
//!   URL passes through unchanged. Never logs the raw URL.
//! - Python `repr` quoting is mirrored with single quotes for the simple
//!   policy/id cases; values containing quotes may render differently.

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{json, Value};

/// Upstream `MAX_POST_ATTACH_RECONNECT_FAILURES` (supervisor.py line 41).
pub const MAX_POST_ATTACH_RECONNECT_FAILURES: u32 = 5;

/// Upstream dialog policies (supervisor_dialogs.py lines 46-52).
pub const DIALOG_POLICY_MUST_RESPOND: &str = "must_respond";
pub const DIALOG_POLICY_AUTO_DISMISS: &str = "auto_dismiss";
pub const DIALOG_POLICY_AUTO_ACCEPT: &str = "auto_accept";
/// Upstream `DEFAULT_DIALOG_POLICY`.
pub const DEFAULT_DIALOG_POLICY: &str = DIALOG_POLICY_MUST_RESPOND;
/// Upstream `DEFAULT_DIALOG_TIMEOUT_S`.
pub const DEFAULT_DIALOG_TIMEOUT_S: f64 = 300.0;
/// Upstream `RECENT_DIALOGS_MAX`.
pub const RECENT_DIALOGS_MAX: usize = 20;

/// Upstream `DIALOG_BRIDGE_HOST` / `DIALOG_BRIDGE_URL_PATTERN`.
pub const DIALOG_BRIDGE_HOST: &str = "hermes-dialog-bridge.invalid";
pub const DIALOG_BRIDGE_URL_PATTERN: &str = "http://hermes-dialog-bridge.invalid/*";

/// Upstream frame-tree caps (supervisor_frames.py lines 20-21).
pub const FRAME_TREE_MAX_ENTRIES: usize = 30;
pub const FRAME_TREE_MAX_OOPIF_DEPTH: u32 = 2;

/// Upstream `_SESSION_CHANGED`.
pub const SESSION_CHANGED_ERROR: &str = "the page session changed since it was validated";

/// Upstream redaction fallback sentinel (`_redact_cdp_error_text`).
pub const REDACT_FALLBACK: &str = "<error redacted>";

/// Typed `{"ok": false, "error", "code"?}` failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorFail {
    pub error: String,
    pub code: Option<String>,
}

impl SupervisorFail {
    pub fn new(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            code: None,
        }
    }

    pub fn with_code(error: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            code: Some(code.into()),
        }
    }

    /// Upstream `_fail` shape.
    pub fn to_value(&self) -> Value {
        match &self.code {
            Some(code) => json!({"ok": false, "error": self.error, "code": code}),
            None => json!({"ok": false, "error": self.error}),
        }
    }
}

/// Upstream `_fail(error)` shape.
pub fn fail(error: &str) -> Value {
    SupervisorFail::new(error).to_value()
}

/// Upstream `_fail(error, code=…)` shape.
pub fn fail_code(error: &str, code: &str) -> Value {
    SupervisorFail::with_code(error, code).to_value()
}

/// Upstream `_err(exc)` shape: `{type}: {display}`.
pub fn err_from(type_name: &str, display: &str) -> Value {
    fail(&format!("{type_name}: {display}"))
}

/// Python `repr` of a string list with single quotes, e.g. `['d-1', 'd-2']`.
fn py_str_list(ids: &[String]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        out.push_str(&id.replace('\'', "\\'"));
        out.push('\'');
    }
    out.push(']');
    out
}

/// Upstream `CDPSupervisor.__init__` policy check.
pub fn validate_dialog_policy(policy: &str) -> Result<(), String> {
    match policy {
        DIALOG_POLICY_MUST_RESPOND | DIALOG_POLICY_AUTO_DISMISS | DIALOG_POLICY_AUTO_ACCEPT => {
            Ok(())
        }
        _ => Err(format!(
            "Invalid dialog_policy '{policy}'; must be one of ['auto_accept', 'auto_dismiss', 'must_respond']"
        )),
    }
}

pub fn is_valid_dialog_policy(policy: &str) -> bool {
    validate_dialog_policy(policy).is_ok()
}

/// Upstream `respond_to_dialog` action check. `Ok(true)` = accept.
pub fn validate_dialog_action(action: &str) -> Result<bool, SupervisorFail> {
    match action {
        "accept" => Ok(true),
        "dismiss" => Ok(false),
        _ => Err(SupervisorFail::new(format!(
            "action must be 'accept' or 'dismiss', got '{action}'"
        ))),
    }
}

/// Pure half of `respond_to_dialog`: pick the pending dialog id or explain why not.
///
/// Mirrors the upstream order: inactive, none open, unknown id, ambiguous.
pub fn select_pending_dialog(
    active: bool,
    pending_ids: &[String],
    dialog_id: Option<&str>,
) -> Result<String, SupervisorFail> {
    if !active {
        return Err(SupervisorFail::new("supervisor is not active"));
    }
    if pending_ids.is_empty() {
        return Err(SupervisorFail::new("no dialog is currently open"));
    }
    if let Some(wanted) = dialog_id {
        if pending_ids.iter().any(|id| id == wanted) {
            return Ok(wanted.to_string());
        }
        let mut known = pending_ids.to_vec();
        known.sort();
        return Err(SupervisorFail::new(format!(
            "dialog_id '{wanted}' not found (known: {})",
            py_str_list(&known)
        )));
    }
    if pending_ids.len() > 1 {
        return Err(SupervisorFail::new(format!(
            "{} pending dialogs; specify dialog_id. Candidates: {}",
            pending_ids.len(),
            py_str_list(pending_ids)
        )));
    }
    Ok(pending_ids[0].clone())
}

/// Pure guards of `evaluate_runtime` minus the CDP round trip.
///
/// Returns the session the call would run on.
pub fn check_evaluate(
    loop_running: bool,
    active: bool,
    current: Option<&str>,
    requested: Option<&str>,
) -> Result<String, SupervisorFail> {
    if !loop_running {
        return Err(SupervisorFail::new("supervisor loop is not running"));
    }
    if !active {
        return Err(SupervisorFail::new("supervisor is not active"));
    }
    let current = match current {
        Some(session) if !session.is_empty() => session,
        _ => return Err(SupervisorFail::new("supervisor has no attached page session")),
    };
    if let Some(wanted) = requested {
        if wanted != current {
            return Err(SupervisorFail::with_code(
                SESSION_CHANGED_ERROR,
                "session_changed",
            ));
        }
    }
    Ok(current.to_string())
}

/// Pure session half of `insert_text` (document freshness is [`check_document`]).
pub fn check_insert_session(
    loop_running: bool,
    active: bool,
    current: Option<&str>,
    requested: &str,
) -> Result<String, SupervisorFail> {
    if !loop_running {
        return Err(SupervisorFail::new("supervisor loop is not running"));
    }
    if !active {
        return Err(SupervisorFail::new("supervisor is not active"));
    }
    match current {
        Some(session) if !session.is_empty() && session == requested => {
            Ok(session.to_string())
        }
        _ => Err(SupervisorFail::with_code(
            SESSION_CHANGED_ERROR,
            "session_changed",
        )),
    }
}

/// Pure document half of `insert_text`.
pub fn check_document(document_current: u64, document_checked: u64) -> Result<(), SupervisorFail> {
    if document_current != document_checked {
        return Err(SupervisorFail::with_code(
            "the page navigated or moved since it was checked",
            "document_changed",
        ));
    }
    Ok(())
}

/// Upstream `_trim_ring`: cap at `keep` once the buffer overflows to `2 * keep`.
pub fn trim_ring<T: Clone>(events: Vec<T>, keep: usize) -> Vec<T> {
    if events.len() > keep.saturating_mul(2) {
        events[events.len() - keep.min(events.len())..].to_vec()
    } else {
        events
    }
}

/// `task_id or "default"`, as `browser_dialog` resolves it.
pub fn effective_task_id(task_id: Option<&str>) -> String {
    match task_id {
        Some(task_id) if !task_id.is_empty() => task_id.to_string(),
        _ => "default".to_string(),
    }
}

/// Bridge XHR gate from `_on_fetch_paused`: only the magic host becomes a dialog.
pub fn is_bridge_url(url: &str) -> bool {
    url.contains(DIALOG_BRIDGE_HOST)
}

/// Upstream `PendingDialog` (supervisor_dialogs.py), minus redaction (see module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingDialog {
    pub id: String,
    pub dialog_type: String,
    pub message: String,
    pub default_prompt: String,
    pub opened_at: f64,
    pub cdp_session_id: String,
    pub frame_id: Option<String>,
    pub bridge_request_id: Option<String>,
}

impl PendingDialog {
    pub fn to_dict(&self) -> Value {
        let mut out = json!({
            "id": self.id,
            "type": self.dialog_type,
            "message": self.message,
            "default_prompt": self.default_prompt,
            "opened_at": self.opened_at,
        });
        if let Some(frame_id) = &self.frame_id {
            out["frame_id"] = Value::String(frame_id.clone());
        }
        out
    }
}

/// Upstream `DialogRecord` (supervisor_dialogs.py), minus redaction (see module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct DialogRecord {
    pub id: String,
    pub dialog_type: String,
    pub message: String,
    pub opened_at: f64,
    pub closed_at: f64,
    pub closed_by: String,
    pub frame_id: Option<String>,
}

impl DialogRecord {
    pub fn to_dict(&self) -> Value {
        let mut out = json!({
            "id": self.id,
            "type": self.dialog_type,
            "message": self.message,
            "opened_at": self.opened_at,
            "closed_at": self.closed_at,
            "closed_by": self.closed_by,
        });
        if let Some(frame_id) = &self.frame_id {
            out["frame_id"] = Value::String(frame_id.clone());
        }
        out
    }
}

/// Upstream `FrameInfo` (supervisor_frames.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInfo {
    pub frame_id: String,
    pub url: String,
    pub origin: String,
    pub parent_frame_id: Option<String>,
    pub is_oopif: bool,
    pub cdp_session_id: Option<String>,
    pub name: String,
}

impl FrameInfo {
    pub fn to_dict(&self) -> Value {
        let mut out = json!({
            "frame_id": self.frame_id,
            "url": self.url,
            "origin": self.origin,
            "is_oopif": self.is_oopif,
        });
        if let Some(session_id) = &self.cdp_session_id {
            if !session_id.is_empty() {
                out["session_id"] = Value::String(session_id.clone());
            }
        }
        if let Some(parent) = &self.parent_frame_id {
            if !parent.is_empty() {
                out["parent_frame_id"] = Value::String(parent.clone());
            }
        }
        if !self.name.is_empty() {
            out["name"] = Value::String(self.name.clone());
        }
        out
    }
}

/// Pure port of `FrameTrackingMixin._build_frame_tree_locked`.
///
/// `frames` order stands in for upstream dict insertion order.
pub fn build_frame_tree(frames: &[FrameInfo]) -> Value {
    let tops: Vec<&FrameInfo> = frames
        .iter()
        .filter(|f| f.parent_frame_id.as_deref().unwrap_or("").is_empty())
        .collect();
    let top = tops
        .iter()
        .find(|f| !f.is_oopif)
        .or_else(|| tops.first())
        .copied();
    let Some(top) = top else {
        return json!({"top": null, "children": [], "truncated": false});
    };

    let mut children: Vec<Value> = Vec::new();
    let mut truncated = false;
    let mut queue: VecDeque<(&FrameInfo, u32)> = frames
        .iter()
        .filter(|f| f.parent_frame_id.as_deref() == Some(top.frame_id.as_str()))
        .map(|f| (f, 1))
        .collect();
    let mut visited: HashSet<&str> = HashSet::from([top.frame_id.as_str()]);
    while !queue.is_empty() && children.len() < FRAME_TREE_MAX_ENTRIES {
        let (frame, depth) = queue.pop_front().expect("queue checked non-empty");
        if !visited.insert(frame.frame_id.as_str()) {
            continue;
        }
        if frame.is_oopif && depth > FRAME_TREE_MAX_OOPIF_DEPTH {
            truncated = true;
            continue;
        }
        children.push(frame.to_dict());
        for next in frames.iter().filter(|f| {
            f.parent_frame_id.as_deref() == Some(frame.frame_id.as_str())
                && !visited.contains(f.frame_id.as_str())
        }) {
            queue.push_back((next, depth + 1));
        }
    }
    let queue_left = !queue.is_empty();
    json!({
        "top": top.to_dict(),
        "children": children,
        "truncated": truncated || queue_left,
    })
}

/// Read-only snapshot of supervisor state (`SupervisorSnapshot`).
#[derive(Debug, Clone, PartialEq)]
pub struct SupervisorSnapshot {
    pub pending_dialogs: Vec<PendingDialog>,
    pub recent_dialogs: Vec<DialogRecord>,
    pub frame_tree: Value,
    pub active: bool,
    pub cdp_url: String,
    pub task_id: String,
}

impl SupervisorSnapshot {
    /// Upstream `to_dict`: `recent_dialogs` is omitted when empty.
    pub fn to_dict(&self) -> Value {
        let mut out = json!({
            "pending_dialogs": self.pending_dialogs.iter().map(|d| d.to_dict()).collect::<Vec<_>>(),
            "frame_tree": self.frame_tree,
        });
        if !self.recent_dialogs.is_empty() {
            out["recent_dialogs"] = Value::Array(
                self.recent_dialogs.iter().map(|d| d.to_dict()).collect(),
            );
        }
        out
    }
}

/// Pure port of `evaluate_runtime` response parsing (supervisor.py lines 273-289).
///
/// `response` is the CDP reply (`{"result": {"result": …, "exceptionDetails"?}}`);
/// `document` is the document count the script was sent under.
pub fn parse_evaluate_result(response: &Value, document: u64) -> Value {
    let result_payload = response
        .get("result")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(details) = result_payload.get("exceptionDetails").and_then(Value::as_object) {
        let text = details
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("JavaScript exception");
        let description = details
            .get("exception")
            .and_then(Value::as_object)
            .and_then(|e| e.get("description"))
            .and_then(Value::as_str);
        let error = match description {
            Some(description) if !description.is_empty() => format!("{text}: {description}"),
            _ => text.to_string(),
        };
        return fail(&error);
    }
    let result_obj = result_payload
        .get("result")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let result_type = result_obj
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("undefined");
    let value = if let Some(value) = result_obj.get("value") {
        value.clone()
    } else if result_type == "undefined" {
        Value::Null
    } else {
        result_obj
            .get("description")
            .or_else(|| result_obj.get("unserializableValue"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    json!({"ok": true, "result": value, "result_type": result_type, "document": document})
}

fn is_hex32(segment: &str) -> bool {
    segment.len() == 32 && segment.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_uuid(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, b) in bytes.iter().enumerate() {
        match i {
            8 | 13 | 18 | 23 => {
                if *b != b'-' {
                    return false;
                }
            }
            _ => {
                if !b.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}

fn mask_userinfo(text: &str) -> String {
    let mut out = text.to_string();
    let mut search_from = 0;
    while let Some(scheme_pos) = out[search_from..].find("://") {
        let rest_start = search_from + scheme_pos + 3;
        let rest = &out[rest_start..];
        let end = rest
            .find(|c| c == '/' || c == '?' || c == '#' || c == ' ' || c == '"' || c == '\'')
            .map(|i| rest_start + i)
            .unwrap_or(out.len());
        if let Some(at) = out[rest_start..end].rfind('@') {
            let at = rest_start + at;
            let userinfo = &out[rest_start..at];
            let masked = match userinfo.rfind(':') {
                Some(colon) => format!("{}:***@", &userinfo[..colon]),
                None => "***@".to_string(),
            };
            out.replace_range(rest_start..at + 1, &masked);
            search_from = rest_start + masked.len();
        } else {
            search_from = end;
        }
        if search_from >= out.len() {
            break;
        }
    }
    out
}

fn mask_query_values(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(q) = rest.find('?') {
        out.push_str(&rest[..=q]);
        rest = &rest[q + 1..];
        let end = rest
            .find(|c| c == '#' || c == ' ' || c == '"' || c == '\'' || c == '<' || c == '>')
            .unwrap_or(rest.len());
        let (query, tail) = rest.split_at(end);
        let mut first = true;
        for param in query.split('&') {
            if !first {
                out.push('&');
            }
            first = false;
            match param.find('=') {
                Some(eq) => {
                    out.push_str(&param[..=eq]);
                    out.push_str("***");
                }
                None => out.push_str("***"),
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn mask_long_path_segments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text.as_bytes()[i] == b'/' {
            let mut j = i + 1;
            while j < text.len() {
                let bj = text.as_bytes()[j];
                if matches!(bj, b'/' | b' ' | b'?' | b'#' | b'\'' | b'"' | b'<' | b'>') {
                    break;
                }
                let ch_len = text[j..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                j += ch_len;
            }
            let segment = &text[i + 1..j];
            if segment.len() >= 32 && !segment.contains('@') {
                let before = &text[..i];
                let keep_devtools = before.ends_with("/devtools/page")
                    || before.ends_with("/devtools/browser")
                    || before.ends_with("/devtools/target");
                if (is_hex32(segment) || is_uuid(segment)) && keep_devtools {
                    out.push_str(&text[i..j]);
                } else {
                    out.push_str("/***");
                }
            } else {
                out.push_str(&text[i..j]);
            }
            i = j;
        } else {
            let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            out.push_str(&text[i..i + ch_len]);
            i += ch_len;
        }
    }
    out
}

/// Upstream `_redact_cdp_error_text` subset (never fails; see module docs).
pub fn redact_cdp_error_text(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    mask_long_path_segments(&mask_query_values(&mask_userinfo(value)))
}

/// In-memory mirror of `_SupervisorRegistry.get_or_start` replacement rules.
///
/// Health (`thread alive and loop running`) is passed in because this crate
/// owns no threads; the predicate matches upstream: reuse only when the URL
/// matches and the entry is healthy, otherwise stop-and-replace.
#[derive(Debug, Default)]
pub struct SupervisorRegistry {
    by_task: HashMap<String, String>,
    home_by_task: HashMap<String, String>,
}

impl SupervisorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, task_id: &str) -> Option<&str> {
        self.by_task.get(task_id).map(String::as_str)
    }

    /// True when `get_or_start` would stop and replace the entry.
    pub fn should_replace(
        existing_url: Option<&str>,
        healthy: bool,
        new_url: &str,
    ) -> bool {
        match existing_url {
            Some(url) => url != new_url || !healthy,
            None => true,
        }
    }

    /// Record a started supervisor (mirrors the post-`start()` insert).
    pub fn insert(&mut self, task_id: &str, cdp_url: &str, home: &str) {
        self.by_task.insert(task_id.to_string(), cdp_url.to_string());
        self.home_by_task.insert(task_id.to_string(), home.to_string());
    }

    pub fn pop(&mut self, task_id: &str) -> Option<String> {
        self.home_by_task.remove(task_id);
        self.by_task.remove(task_id)
    }

    /// Mirror of `stop_home`: tasks started by one profile home.
    pub fn stop_home(&mut self, home_key: &str) -> Vec<String> {
        let tasks: Vec<String> = self
            .home_by_task
            .iter()
            .filter(|(_, home)| home.as_str() == home_key)
            .map(|(task, _)| task.clone())
            .collect();
        for task in &tasks {
            self.pop(task);
        }
        tasks
    }

    pub fn stop_all(&mut self) {
        self.by_task.clear();
        self.home_by_task.clear();
    }

    /// Mirror of `_reconnect_budget_spent`: true once `failures` reaches budget.
    pub fn reconnect_budget_spent(failures: u32) -> bool {
        failures >= MAX_POST_ATTACH_RECONNECT_FAILURES
    }
}
