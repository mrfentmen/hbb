//! Vault page operations on the Hermes Desktop in-app browser (the preview `<webview>`).
//!
//! PARITY: `tools/browser_vault_preview.py` @ a6d60ed (whole module, 116 LOC).
//!
//! The vault code in `tools/browser_vault_tool` owns classification, origin/nonce checks, secret
//! resolution and redaction registration. This module only carries its scripts to ONE page the
//! Desktop window pinned for the operation: an opaque target the renderer minted for the tab
//! (`open`), every `evaluate` bound to it, and `close` at the end. The renderer refuses an
//! evaluate once that tab's document changed, its window lost the session, or the request was
//! cancelled.
//!
//! Two callers share it: the agent's `browser_vault` tool (`target='preview'`), whose transport is
//! the session's `drive_preview_callback` (a `preview.act` server request answered by the window
//! showing the chat); and the user's key button in the Browser bar (`vault.preview.fill`), whose
//! renderer mints the target first and whose transport is the RPC's own socket.
//!
//! It plugs into the vault's `BrowserPageBackend` seam, so core keeps the secret contract
//! (exception text on the secret path is discarded, failures get fixed text). A preview failure
//! never falls back to another browser.
//!
//! PORT SEAMS:
//! - Python's `ContextVar` becomes a thread-local slot (crate convention, as in
//!   `skill_provenance`); the token carries the prior value for exact reset.
//! - `agent/browser_page_backend.py` has no Rust counterpart in this crate, so `PreviewPage`
//!   mirrors its `name` / `has_page` / `evaluate` surface without implementing a foreign trait.
//! - The vault redaction registry (`agent/redact_vault_values.py`) is mirrored here, keyed by
//!   `hermes_constants::get_hermes_home()` so multiplex profiles stay isolated. Bounds and
//!   sentinels are byte-exact: 64 values per profile, walk depth 320, longest-first scrub.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use once_cell::sync::Lazy;
use serde_json::{json, Value};

/// Fixed failure text: exception detail on the secret path is discarded by core.
pub const UNAVAILABLE: &str = "The in-app browser page could not complete the secure vault operation. Keep this chat and its login page open in an updated Hermes Desktop, then retry.";

/// Preview failures report this `error_type`.
pub const PREVIEW_UNAVAILABLE: &str = "preview_unavailable";

/// PARITY: `agent/redact.py` `REDACT_WALK_MAX_DEPTH` (line 53).
pub const REDACT_WALK_MAX_DEPTH: usize = 320;
/// PARITY: `agent/redact.py` `REDACT_WALK_DEPTH_MARKER` (line 54).
pub const REDACT_WALK_DEPTH_MARKER: &str = "[redacted: nesting limit]";
/// PARITY: `agent/redact_vault_values.py` `REDACTED_VAULT_VALUE` (line 21).
pub const REDACTED_VAULT_VALUE: &str = "«redacted-vault-secret»";
/// PARITY: `agent/redact_vault_values.py` `_VAULT_REDACTION_MAX_PER_PROFILE` (line 20).
pub const VAULT_REDACTION_MAX_PER_PROFILE: usize = 64;

/// Renderer round-trip: `callback({"action": "vault", "vault": {...}})` answering either a JSON
/// string or an already-decoded value. Panics are caught by [`request_preview`] (fixed text).
pub type PreviewCallback = dyn Fn(Value) -> Value + Send + Sync;

/// The fixed failure payload: `{"success": false, "error_type": ..., "error": ...}`.
pub fn unavailable_response() -> Value {
    json!({
        "success": false,
        "error_type": PREVIEW_UNAVAILABLE,
        "error": UNAVAILABLE,
    })
}

/// `json.dumps(_unavailable())`.
pub fn unavailable_json() -> String {
    serde_json::to_string(&unavailable_response()).expect("json")
}

fn parse_callback_answer(raw: &Value) -> Option<Value> {
    match raw {
        Value::String(s) => serde_json::from_str::<Value>(s).ok(),
        other => Some(other.clone()),
    }
}

/// PARITY: `_request` — any callback panic, non-JSON string, non-dict answer, or `success != true`
/// collapses to the fixed unavailable payload. Guest exception text never propagates.
pub fn request_preview(callback: &Arc<PreviewCallback>, operation: &str, params: Value) -> Value {
    let mut vault = match params {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    vault.insert(
        "operation".to_string(),
        Value::String(operation.to_string()),
    );
    let payload = json!({"action": "vault", "vault": Value::Object(vault)});
    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(payload))) {
        Ok(raw) => raw,
        Err(_) => return unavailable_response(),
    };
    match parse_callback_answer(&raw) {
        Some(answer)
            if answer.as_object().is_some()
                && answer.get("success").and_then(Value::as_bool) == Some(true) =>
        {
            answer
        }
        _ => unavailable_response(),
    }
}

/// Typed preview failure. The message is always the fixed [`UNAVAILABLE`] text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PreviewUnavailable(pub String);

impl PreviewUnavailable {
    pub fn fixed() -> Self {
        Self(UNAVAILABLE.to_string())
    }
}

/// PARITY: `_PreviewPage` — the pinned preview tab as the vault's page backend for one operation.
#[derive(Clone)]
pub struct PreviewPage {
    callback: Arc<PreviewCallback>,
    target: String,
}

impl PreviewPage {
    pub fn new(callback: Arc<PreviewCallback>, target: impl Into<String>) -> Self {
        Self {
            callback,
            target: target.into(),
        }
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    /// PARITY: `name` — always `"in-app browser"`.
    pub fn name(&self) -> &'static str {
        "in-app browser"
    }

    /// PARITY: `has_page` — always true; the target was just pinned by `open`.
    pub fn has_page(&self, _task_id: &str) -> bool {
        true
    }

    /// PARITY: `evaluate` — one `evaluate` round-trip bound to the pinned target. The `secret`
    /// flag is accepted for backend-seam parity and ignored here; core discards exception text
    /// on that path, so failures surface only as the fixed text.
    pub fn evaluate(
        &self,
        _task_id: &str,
        expression: &str,
        _secret: bool,
    ) -> Result<Value, PreviewUnavailable> {
        let answer = request_preview(
            &self.callback,
            "evaluate",
            json!({"target": self.target, "expression": expression}),
        );
        if answer.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(PreviewUnavailable::fixed());
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    }
}

thread_local! {
    static ACTIVE_PAGE: RefCell<Option<PreviewPage>> = const { RefCell::new(None) };
}

/// Opaque reset token: the prior page at `set` time (mirrors `contextvars.Token`).
#[derive(Clone)]
pub struct PreviewPageToken(Option<PreviewPage>);

/// Bind the preview page for the running vault operation.
pub fn set_active_page(page: PreviewPage) -> PreviewPageToken {
    ACTIVE_PAGE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let prior = slot.clone();
        *slot = Some(page);
        PreviewPageToken(prior)
    })
}

/// Restore the prior preview page binding.
pub fn reset_active_page(token: PreviewPageToken) {
    ACTIVE_PAGE.with(|slot| {
        *slot.borrow_mut() = token.0;
    });
}

/// PARITY: `active_page` — the preview page bound to the running vault operation, or `None`
/// (managed browser / plugin page path).
pub fn active_page() -> Option<PreviewPage> {
    ACTIVE_PAGE.with(|slot| slot.borrow().clone())
}

/// Convenience: the pinned target of the running operation, if any.
pub fn active_target() -> Option<String> {
    active_page().map(|page| page.target)
}

struct CloseGuard {
    callback: Arc<PreviewCallback>,
    target: String,
    token: Option<PreviewPageToken>,
}

impl Drop for CloseGuard {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            reset_active_page(token);
        }
        let _ = request_preview(
            &self.callback,
            "close",
            json!({"target": self.target}),
        );
    }
}

/// PARITY: `run_preview_vault` — run one vault operation against a pinned preview page.
/// `target` given = the renderer already pinned the page (user path); empty = ask the window
/// showing the session to pin its active tab. The `close` round-trip always fires (result
/// ignored), and the page binding resets even when `operation` panics.
pub fn run_preview_vault(
    callback: Option<Arc<PreviewCallback>>,
    operation: impl FnOnce() -> String,
    target: &str,
) -> String {
    let Some(callback) = callback else {
        return unavailable_json();
    };
    let pinned = if target.is_empty() {
        let opened = request_preview(&callback, "open", json!({}));
        let next = opened
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if next.is_empty() {
            return unavailable_json();
        }
        next
    } else {
        target.to_string()
    };
    let token = set_active_page(PreviewPage::new(callback.clone(), pinned.clone()));
    let _guard = CloseGuard {
        callback,
        target: pinned,
        token: Some(token),
    };
    operation()
}

// --- vault-secret redaction registry (mirrors `agent/redact_vault_values.py`) ---

static VAULT_REDACTION_VALUES: Lazy<Mutex<HashMap<String, VecDeque<String>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

fn vault_scope() -> String {
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

/// PARITY: `register_vault_redaction_value` — register the exact value plus its CR/LF-stripped
/// form; re-registering refreshes recency; oldest entries evict past 64 per profile.
pub fn register_vault_redaction_value(value: &str) {
    if value.is_empty() {
        return;
    }
    let normalized = value.replace('\r', "").replace('\n', "");
    let scope = vault_scope();
    let mut all = VAULT_REDACTION_VALUES.lock().unwrap();
    let bucket = all.entry(scope).or_default();
    for v in [value.to_string(), normalized] {
        if v.is_empty() {
            continue;
        }
        bucket.retain(|existing| existing != &v);
        bucket.push_back(v);
    }
    while bucket.len() > VAULT_REDACTION_MAX_PER_PROFILE {
        bucket.pop_front();
    }
}

/// PARITY: `clear_vault_redaction_values` — drop the current profile's registered values.
pub fn clear_vault_redaction_values() {
    let scope = vault_scope();
    VAULT_REDACTION_VALUES.lock().unwrap().remove(&scope);
}

fn vault_values_sorted() -> Vec<String> {
    let scope = vault_scope();
    let all = VAULT_REDACTION_VALUES.lock().unwrap();
    let mut values: Vec<String> = all.get(&scope).cloned().unwrap_or_default().into_iter().collect();
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values
}

/// PARITY: `redact_registered_vault_values` — exact-substring scrub, longest first.
pub fn redact_registered_vault_values(text: &str) -> String {
    if text.is_empty() {
        return text.to_string();
    }
    let mut out = text.to_string();
    for value in vault_values_sorted() {
        if out.contains(&value) {
            out = out.replace(&value, REDACTED_VAULT_VALUE);
        }
    }
    out
}

fn redact_value(value: &Value, registered: &[String], depth: usize) -> Value {
    if depth >= REDACT_WALK_MAX_DEPTH {
        return Value::String(REDACT_WALK_DEPTH_MARKER.to_string());
    }
    match value {
        Value::String(s) => {
            let mut out = s.clone();
            for secret in registered {
                if out.contains(secret) {
                    out = out.replace(secret, REDACTED_VAULT_VALUE);
                }
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| redact_value(item, registered, depth + 1))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (key, val) in map {
                let redacted_key = if depth + 1 >= REDACT_WALK_MAX_DEPTH {
                    REDACT_WALK_DEPTH_MARKER.to_string()
                } else {
                    let mut next = key.clone();
                    for secret in registered {
                        if next.contains(secret) {
                            next = next.replace(secret, REDACTED_VAULT_VALUE);
                        }
                    }
                    next
                };
                out.insert(redacted_key, redact_value(val, registered, depth + 1));
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

/// PARITY: `redact_preview_result` — preview reads and action inventories cross the same
/// vault-secret egress boundary as browser results: a page that echoes a filled password into
/// its text, a label or an error never hands it to the model.
pub fn redact_preview_result(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Err(_) => redact_registered_vault_values(raw),
        Ok(value) => {
            let registered = vault_values_sorted();
            let redacted = redact_value(&value, &registered, 0);
            serde_json::to_string(&redacted).expect("json")
        }
    }
}
