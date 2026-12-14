//! Read the in-app browser / preview pane in the Hermes desktop GUI.
//!
//! PARITY: tools/read_preview_tool.py @ b9aa928 (94 LOC, ported 1:1).
//!
//! The preview's content lives in the desktop renderer (a sandboxed
//! `<webview>` for URL tabs), so this tool round-trips through the
//! gateway's blocking-prompt bridge.  This module is just schema + a thin
//! dispatcher over the platform-injected callback.
//!
//! The callback is injected per-thread (mirroring the Python agent runner
//! passing `callback=` in dispatch kwargs), the same seam clarify.rs uses.
//! Without a wired callback the tool reports "desktop app only".
//!
//! PORT SEAMS:
//! - The Python signature coerces `start`/`count` with `int()` at call
//!   time; the Rust public function keeps `Option<serde_json::Value>`
//!   parameters so the same error paths are reachable from dispatch.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use once_cell::sync::Lazy;
use serde_json::{json, Map, Value};

use crate::registry::{registry, ToolHandler, ToolResult};

/// Platform-injected renderer read callback: `callback(**window)` where
/// window is `{"start": ..., "count": ...}` (only present keys).
pub type ReadPreviewCallback = dyn Fn(&HashMap<String, i64>) -> String + Send + Sync;

thread_local! {
    static READ_PREVIEW_CALLBACK: RefCell<Option<Arc<ReadPreviewCallback>>> =
        const { RefCell::new(None) };
}

/// Set the platform read callback for this thread (the desktop gateway
/// injects this before dispatch, matching `kwargs["callback"]`).
pub fn set_read_preview_callback<F>(cb: F)
where
    F: Fn(&HashMap<String, i64>) -> String + Send + Sync + 'static,
{
    READ_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_read_preview_callback() {
    READ_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Exact value redacted everywhere a vault secret could echo back.
pub const REDACTED_VAULT_VALUE: &str = "«redacted-vault-secret»";
/// Browser/CDP trees stop here so a nested payload cannot recurse to the model.
pub const REDACT_WALK_MAX_DEPTH: usize = 320;
/// Remainder marker once the walk depth cap is reached.
pub const REDACT_WALK_DEPTH_MARKER: &str = "[redacted: nesting limit]";
/// Per-process vault values pending redaction (bounded, oldest evicted first).
const VAULT_REDACTION_MAX_PER_PROFILE: usize = 64;

static VAULT_VALUES: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// Register one exact vault secret value for model-facing redaction.
/// Mirrors `agent/redact_vault_values.py::register_vault_redaction_value`:
/// the raw value and its CR/LF-stripped form are both registered.
pub fn register_vault_redaction_value(value: &str) {
    if value.is_empty() {
        return;
    }
    let normalized = value.replace('\r', "").replace('\n', "");
    let mut bucket = VAULT_VALUES.lock().unwrap();
    for v in [value.to_string(), normalized] {
        if v.is_empty() {
            continue;
        }
        bucket.retain(|e| e != &v);
        bucket.push(v);
    }
    while bucket.len() > VAULT_REDACTION_MAX_PER_PROFILE {
        bucket.remove(0);
    }
}

pub fn clear_vault_redaction_values() {
    VAULT_VALUES.lock().unwrap().clear();
}

fn vault_values_longest_first() -> Vec<String> {
    let mut values = VAULT_VALUES.lock().unwrap().clone();
    values.sort_by(|a, b| b.len().cmp(&a.len()));
    values
}

/// Exact-substring scrub of every registered vault value.
pub fn redact_registered_vault_values(text: &str) -> String {
    let mut out = text.to_string();
    for value in vault_values_longest_first() {
        if out.contains(&value) {
            out = out.replace(&value, REDACTED_VAULT_VALUE);
        }
    }
    out
}

fn redact_value(value: Value, depth: usize) -> Value {
    if depth >= REDACT_WALK_MAX_DEPTH {
        return Value::String(REDACT_WALK_DEPTH_MARKER.to_string());
    }
    match value {
        Value::String(s) => Value::String(redact_registered_vault_values(&s)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| redact_value(v, depth + 1)).collect())
        }
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                let key = redact_registered_vault_values(&k);
                out.insert(key, redact_value(v, depth + 1));
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// Preview reads cross the vault-secret egress boundary: a page that echoes a
/// filled password into its text, a label, or an error never hands it to the
/// model. PARITY: `tools/browser_vault_preview.py::redact_preview_result`.
pub fn redact_preview_result(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) => serde_json::to_string(&redact_value(value, 0)).expect("json"),
        Err(_) => redact_registered_vault_values(raw),
    }
}

/// Python `int()`-style coercion for window parameters: bools map to
/// 1/0 (Python `bool` subclasses `int`), numbers pass through (floats
/// truncate toward zero), numeric strings parse (sign, underscores between
/// digits accepted, like CPython); anything else — or an out-of-range
/// value — is an error.
fn coerce_int(value: &Value) -> Result<i64, ()> {
    match value {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Ok(i);
            }
            if let Some(f) = n.as_f64() {
                if f.is_finite() && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
                    return Ok(f.trunc() as i64);
                }
            }
            Err(())
        }
        Value::String(s) => python_int(s).ok_or(()),
        _ => Err(()),
    }
}

fn python_int(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let bytes: Vec<char> = t.chars().collect();
    let (sign, rest) = match bytes[0] {
        '+' => (1i64, &bytes[1..]),
        '-' => (-1i64, &bytes[1..]),
        _ => (1i64, &bytes[..]),
    };
    if rest.is_empty() {
        return None;
    }
    let mut digits = String::with_capacity(rest.len());
    let n = rest.len();
    for (i, ch) in rest.iter().enumerate() {
        if *ch == '_' {
            // Python allows underscores only between digits.
            if i == 0
                || i == n - 1
                || !rest[i - 1].is_ascii_digit()
                || !rest[i + 1].is_ascii_digit()
            {
                return None;
            }
        } else if !ch.is_ascii_digit() {
            return None;
        } else {
            digits.push(*ch);
        }
    }
    digits.parse::<i64>().ok().map(|d| d * sign)
}

/// Build the callback window dict with the upstream floor semantics
/// (`start >= 0`, `count >= 1`).
fn build_window(start: Option<&Value>, count: Option<&Value>) -> Result<HashMap<String, i64>, ()> {
    let mut window = HashMap::new();
    if let Some(start) = start {
        window.insert("start".to_string(), (0i64).max(coerce_int(start)?));
    }
    if let Some(count) = count {
        window.insert("count".to_string(), (1i64).max(coerce_int(count)?));
    }
    Ok(window)
}

/// Best-effort panic message extraction (`str(exc)`-equivalent for
/// callback failures).
pub(crate) fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown error".to_string()
    }
}

/// Return the active preview tab's contents (+ metadata) as a JSON string.
///
/// `callback` mirrors the upstream `callback=` kwarg; when `None` the tool
/// reports it is desktop-only.
///
/// PARITY: tools/read_preview_tool.py `read_preview_tool` @ b9aa928.
pub fn read_preview_tool(
    start: Option<Value>,
    count: Option<Value>,
    callback: Option<Arc<ReadPreviewCallback>>,
) -> String {
    let Some(callback) = callback else {
        return crate::registry::tool_error(
            "read_preview is only available in the Hermes desktop app.",
            &[],
        );
    };

    let window = match build_window(start.as_ref(), count.as_ref()) {
        Ok(window) => window,
        Err(()) => {
            return crate::registry::tool_error("start and count must be integers.", &[]);
        }
    };

    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(&window))) {
        Ok(raw) => raw,
        Err(panic) => {
            return crate::registry::tool_error(
                format!("Failed to read the preview pane: {}", panic_message(panic)),
                &[],
            );
        }
    };

    if raw.is_empty() {
        return crate::registry::tool_error(
            "No preview tab answered: no page is loaded (call open_preview first), \
             or the bridge timed out. If the pane IS open, the desktop app may be older \
             than this backend — update it and retry.",
            &[],
        );
    }

    // Desktop answers with a JSON object; pass it through, else wrap the
    // raw text. Both paths cross the vault-secret egress boundary.
    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
        return serde_json::to_string(&redact_value(parsed, 0)).expect("json");
    }
    serde_json::to_string(&json!({"text": redact_registered_vault_values(&raw)})).expect("json")
}

pub static READ_PREVIEW_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "read_preview",
        "description": "Read what's currently shown in the in-app browser / preview pane of the Hermes desktop GUI (the pane open_preview opens beside this chat). Call with no arguments for the first window of the active tab's content. Returns JSON {kind, url, title, text, start, end, total_chars, note?}: a URL (Browser) tab's text is the rendered page's visible text — page through longer pages with `start`/`count` (character offsets, capped per read); a file tab answers identity only (read the file with read_file); an artifact tab points back at the conversation. Use after open_preview, or whenever the user refers to what's on screen in the browser ('what does this page say?').",
        "parameters": {
            "type": "object",
            "properties": {
                "start": {
                    "type": "integer",
                    "description": "0-indexed character offset into the page text. Omit for the start."
                },
                "count": {
                    "type": "integer",
                    "description": "Characters to return from start. Defaults to (and is capped at) the per-read maximum."
                }
            }
        }
    })
});

struct ReadPreviewHandler;
impl ToolHandler for ReadPreviewHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        let callback = READ_PREVIEW_CALLBACK.with(|slot| slot.borrow().clone());
        ToolResult::Text(read_preview_tool(
            args.get("start").cloned(),
            args.get("count").cloned(),
            callback,
        ))
    }
}

/// Register the `read_preview` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: tools/read_preview_tool.py module-level `registry.register`
/// @ b9aa928.
pub fn register_read_preview() {
    registry()
        .register(
            "read_preview",
            "desktop_ui",
            READ_PREVIEW_SCHEMA.clone(),
            Arc::new(ReadPreviewHandler),
            None,
            None,
            vec![],
            None,
            Some("🔍".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register read_preview");
}
