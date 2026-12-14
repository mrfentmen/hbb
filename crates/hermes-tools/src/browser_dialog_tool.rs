//! Agent-facing tool: respond to a native JS dialog captured by the CDP
//! supervisor.
//!
//! PARITY: `tools/browser_dialog_tool.py` @ a6d60ed (whole module, 105 LOC).
//!
//! This tool is response-only — the agent calls `browser_dialog(action=...)`
//! for a dialog the CDP supervisor holds; with several queued, the error
//! names the candidate ids.
//!
//! PORT SEAMS: upstream resolves the live supervisor via
//! `SUPERVISOR_REGISTRY.get(task_id)` from `browser/supervisor.py`
//! (PENDING). The Rust port injects the same lookup as a
//! settable sink returning a `DialogResponder` trait object whose
//! `respond_to_dialog` returns the upstream result dict shape
//! (`{"ok": …, "dialog": …}` / `{"ok": false, "error": …}`). The
//! `_browser_dialog_check` gate delegates to `_browser_cdp_check`
//! (`browser_cdp_tool`, PENDING) — the Rust port injects that probe as a
//! settable check defaulting to fail-closed until the CDP backend lands.
//!
//! O2AP-514/515: dismiss-success echo and bare-failure default are pinned in
//! `tests/parity_browser_dialog.rs` via the injected `DialogResponder` seam
//! (no browser, no network). O2AP-516: no browser-2 decision table exists in
//! this tool or in `browser.rs` (schema-only, no backend) — nothing to
//! snapshot, so none is invented here.

use std::sync::{Arc, Mutex, OnceLock};

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, CheckFn, ToolHandler, ToolResult};

/// PARITY: `BROWSER_DIALOG_SCHEMA` (upstream lines 16-64).
pub static BROWSER_DIALOG_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "browser_dialog",
        "description": (
            "Accept or dismiss a native JS dialog (alert/confirm/prompt) blocking the page.\n\n\
             **Workflow:** when a page is blocked by a native dialog the CDP \
             supervisor captured, call this tool with ``action='accept'`` or \
             ``action='dismiss'``.\n\n\
             **Prompt dialogs:** pass ``prompt_text`` to supply the response \
             string. Ignored for alert/confirm/beforeunload.\n\n\
             **Multiple dialogs:** if more than one dialog is queued (rare — \
             happens when a second dialog fires while the first is still open), \
             pass ``dialog_id`` (the error lists the candidates) to disambiguate.\n\n\
             **Availability:** only present when a CDP endpoint is attached — \
             a local Chromium-family browser via ``/browser connect``, or \
             ``browser.cdp_url`` in config.yaml."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["accept", "dismiss"],
                    "description": (
                        "'accept' clicks OK / returns the prompt text. \
                         'dismiss' clicks Cancel / returns null from prompt(). \
                         For ``beforeunload`` dialogs: 'accept' allows the \
                         navigation, 'dismiss' keeps the page."
                    ),
                },
                "prompt_text": {
                    "type": "string",
                    "description": (
                        "Response string for a ``prompt()`` dialog. Ignored for \
                         other dialog types."
                    ),
                    "default": "",
                },
                "dialog_id": {
                    "type": "string",
                    "description": (
                        "Specific dialog to respond to, from \
                         the candidate ids a previous call listed. Required \
                         only when multiple dialogs are queued."
                    ),
                },
            },
            "required": ["action"],
        },
    })
});

/// The supervisor surface this tool needs: respond to a pending dialog.
/// Implementations return the upstream result dict
/// (`{"ok": true, "dialog": {...}}` / `{"ok": false, "error": "..."}`).
pub trait DialogResponder: Send + Sync {
    fn respond_to_dialog(
        &self,
        action: &str,
        prompt_text: Option<&str>,
        dialog_id: Option<&str>,
    ) -> Value;
}

/// Lookup seam: `SUPERVISOR_REGISTRY.get(task_id)` — `None` when no
/// supervisor is attached to the task.
pub type SupervisorLookup = dyn Fn(&str) -> Option<Arc<dyn DialogResponder>> + Send + Sync;

static SUPERVISOR_LOOKUP: OnceLock<Mutex<Option<Arc<SupervisorLookup>>>> = OnceLock::new();

fn supervisor_slot() -> &'static Mutex<Option<Arc<SupervisorLookup>>> {
    SUPERVISOR_LOOKUP.get_or_init(|| Mutex::new(None))
}

/// Install the supervisor lookup (the desktop gateway wires this once the
/// CDP supervisor registry exists).
pub fn set_supervisor_lookup(lookup: Option<Arc<SupervisorLookup>>) {
    *supervisor_slot().lock().unwrap_or_else(|e| e.into_inner()) = lookup;
}

/// PARITY: Python truthiness of `result.get("ok")` (upstream line 85).
/// The supervisor returns a bool, but the tool layer treats any truthy
/// JSON value as success, matching `if result.get("ok"):`.
fn ok_is_truthy(result: &Value) -> bool {
    match result.get("ok") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                return i != 0;
            }
            if let Some(u) = n.as_u64() {
                return u != 0;
            }
            if let Some(f) = n.as_f64() {
                return f != 0.0;
            }
            false
        }
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
    }
}

/// Availability probe seam for `_browser_dialog_check`.
///
/// PARITY: `_browser_dialog_check` (upstream lines 90-94) delegates to
/// `_browser_cdp_check` (`browser_cdp_tool`, PENDING). Until that backend
/// lands, the probe is injected here and defaults to fail-closed.
pub type CdpCheck = dyn Fn() -> bool + Send + Sync;

static CDP_CHECK: OnceLock<Mutex<Option<Arc<CdpCheck>>>> = OnceLock::new();

fn cdp_check_slot() -> &'static Mutex<Option<Arc<CdpCheck>>> {
    CDP_CHECK.get_or_init(|| Mutex::new(None))
}

/// Install the CDP-reachability probe (the gateway wires the real
/// `_browser_cdp_check` once `browser_cdp_tool` ports). `None` restores
/// the fail-closed default.
pub fn set_cdp_check(check: Option<Arc<CdpCheck>>) {
    *cdp_check_slot().lock().unwrap_or_else(|e| e.into_inner()) = check;
}

/// PARITY: `_browser_dialog_check` (upstream lines 90-94).
pub fn browser_dialog_check() -> bool {
    cdp_check_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|check| check())
        .unwrap_or(false)
}

struct BrowserDialogCheck;

impl CheckFn for BrowserDialogCheck {
    fn check(&self) -> bool {
        browser_dialog_check()
    }
}

/// Respond to a pending dialog on the active task's CDP supervisor.
///
/// PARITY: `browser_dialog` (upstream lines 67-87). `task_id` defaults to
/// "default" (`task_id or "default"`); a missing supervisor returns the
/// "No CDP supervisor is attached" error object; truthy `result.ok` maps to
/// the success object carrying `action` + the returned `dialog`
/// (defaulting to `{}`), else the result's error (defaulting to
/// "unknown error").
pub fn browser_dialog(
    action: &str,
    prompt_text: Option<&str>,
    dialog_id: Option<&str>,
    task_id: Option<&str>,
) -> String {
    let effective_task_id = match task_id {
        Some(task_id) if !task_id.is_empty() => task_id.to_string(),
        _ => "default".to_string(),
    };
    let lookup = supervisor_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let supervisor = lookup
        .as_ref()
        .and_then(|lookup| lookup(&effective_task_id));
    let Some(supervisor) = supervisor else {
        return serde_json::to_string(&json!({
            "success": false,
            "error": (
                "No CDP supervisor is attached to this task: no browser "
                "session has been started yet. Call browser_exec or "
                "/browser connect first."
            )
        }))
        .unwrap_or_default();
    };

    let result = supervisor.respond_to_dialog(action, prompt_text, dialog_id);
    if ok_is_truthy(&result) {
        let dialog = result.get("dialog").cloned().unwrap_or_else(|| json!({}));
        serde_json::to_string(&json!({
            "success": true,
            "action": action,
            "dialog": dialog,
        }))
        .unwrap_or_default()
    } else {
        let error = result
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        serde_json::to_string(&json!({"success": false, "error": error})).unwrap_or_default()
    }
}

struct BrowserDialogHandler;

impl ToolHandler for BrowserDialogHandler {
    fn call(&self, args: Value, task_id: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: action=args.get("action", ""), task_id from kwargs.
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let prompt_text = args.get("prompt_text").and_then(Value::as_str);
        let dialog_id = args.get("dialog_id").and_then(Value::as_str);
        ToolResult::Text(browser_dialog(action, prompt_text, dialog_id, task_id))
    }
}

/// Register the `browser_dialog` tool into the registry singleton
/// (`browser-cdp` toolset, emoji 💬, `_browser_dialog_check` gate).
///
/// PARITY: `registry.register(name="browser_dialog", toolset="browser-cdp",
/// ...)` (upstream lines 97-105).
pub fn register_browser_dialog() {
    registry()
        .register(
            "browser_dialog",
            "browser-cdp",
            BROWSER_DIALOG_SCHEMA.clone(),
            Arc::new(BrowserDialogHandler),
            Some(Arc::new(BrowserDialogCheck)),
            Some("_browser_dialog_check"),
            vec![],
            None,
            Some("💬".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register browser_dialog");
}
