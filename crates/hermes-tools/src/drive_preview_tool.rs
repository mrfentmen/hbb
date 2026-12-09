//! Interact with the in-app browser / preview pane in the Hermes desktop GUI.
//!
//! PARITY: tools/drive_preview_tool.py @ a6d60ed (154 LOC, ported 1:1 for
//! observable behavior).
//!
//! Elements are addressed by legible refs from `action="elements"`
//! (`btn-sign-in`); a ref survives re-renders and only a navigation retires
//! it. Round-trips through the gateway's blocking-prompt bridge; this module
//! is schema + a thin dispatcher over the platform-injected callback.
//! `desktop_ui` toolset: desktop-sourced sessions only.
//!
//! PORT SEAMS:
//! - The Python handler receives `callback` via dispatch `**kw`; the Rust
//!   handler pulls it from a thread-local slot (same seam as
//!   `read_preview_tool`), injected by the desktop gateway per turn.
//! - Python `int(amount)` / `int(limit)` coercion is reproduced for JSON
//!   values (bools, numbers with float truncation, numeric strings with
//!   sign/underscores); anything else is the typed "integers" error.
//! - `passthrough_json` is reproduced exactly (JSON passes through, raw text
//!   wraps as `{"text": ...}`).
//! - INTENTIONAL DIVERGENCE: `redact_preview_result` (vault-secret egress
//!   redaction, `tools/browser_vault_preview.py` + `agent/redact.py`) has no
//!   port in this crate — the vault store and redaction registry live outside
//!   `hermes-tools` (same omission as the `read_preview_tool` port). This
//!   module returns the passthrough result unwrapped; vault redaction applies
//!   at the agent layer when that seam lands.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, ToolHandler, ToolResult};

/// Valid actions, in upstream order.
///
/// PARITY: `ACTIONS` (upstream line 17).
pub const ACTIONS: [&str; 10] = [
    "elements", "click", "hover", "type", "scroll", "press", "strobe", "back", "forward",
    "reload",
];

/// Valid `scroll.to` destinations.
///
/// PARITY: `SCROLL_TO` (upstream line 18).
pub const SCROLL_TO: [&str; 2] = ["top", "bottom"];

/// Verbs that need something to act on — a ref or a CSS selector.
/// `scroll` is deliberately absent: bare, it scrolls the page.
///
/// PARITY: `NEEDS_TARGET` (upstream line 22).
pub const NEEDS_TARGET: [&str; 4] = ["click", "hover", "type", "press"];

/// Platform-injected renderer callback: `callback(payload-dict) -> raw string`.
pub type DrivePreviewCallback = dyn Fn(&HashMap<String, Value>) -> String + Send + Sync;

thread_local! {
    static DRIVE_PREVIEW_CALLBACK: RefCell<Option<Arc<DrivePreviewCallback>>> =
        const { RefCell::new(None) };
}

/// Set the platform callback for this thread (desktop gateway injects it
/// before dispatch, mirroring `kwargs["callback"]`).
pub fn set_drive_preview_callback<F>(cb: F)
where
    F: Fn(&HashMap<String, Value>) -> String + Send + Sync + 'static,
{
    DRIVE_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_drive_preview_callback() {
    DRIVE_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Python truthiness for the `needs a target` / `press needs a key` gates.
/// `None`/null, `""`, `false`, zero numbers and empty containers are absent.
fn is_present(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Python `int()`-style coercion: bools (True=1), numbers (floats truncate
/// toward zero), numeric strings (sign + underscores between digits).
fn coerce_int(value: &Value) -> Result<i64, ()> {
    match value {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Ok(i);
            }
            if let Some(u) = n.as_u64() {
                return i64::try_from(u).map_err(|_| ());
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
            if i == 0 || i == n - 1 || !rest[i - 1].is_ascii_digit() || !rest[i + 1].is_ascii_digit()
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

fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown error".to_string()
    }
}

/// Desktop answers with a JSON object; pass it through, else wrap raw text.
///
/// PARITY: `tools/desktop_ui.py::passthrough_json` (upstream lines 79-84).
pub fn passthrough_json(raw: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
        return serde_json::to_string(&parsed).expect("json");
    }
    serde_json::to_string(&json!({"text": raw})).expect("json")
}

/// Vault-secret egress redaction for preview results.
///
/// INTENTIONAL DIVERGENCE: upstream `redact_preview_result`
/// (`tools/browser_vault_preview.py`) replaces registered vault values with
/// `redacted-vault-secret` via `agent/redact.py`, which lives outside this
/// crate. This seam returns the input unchanged until that registry lands.
pub fn redact_preview_result(raw: String) -> String {
    raw
}

/// Dispatch one interaction to the desktop renderer and return its outcome.
///
/// PARITY: `drive_preview_tool` (upstream lines 25-62). `limit` maps to the
/// `max` payload key; `amount`/`limit` go through `int()` coercion.
#[allow(clippy::too_many_arguments)]
pub fn drive_preview_tool(
    action: &str,
    ref_: Option<Value>,
    selector: Option<Value>,
    text: Option<Value>,
    key: Option<Value>,
    submit: Option<Value>,
    amount: Option<Value>,
    to: Option<Value>,
    limit: Option<Value>,
    full: Option<Value>,
    allow_shortcut: Option<Value>,
    callback: Option<Arc<DrivePreviewCallback>>,
) -> String {
    let Some(callback) = callback else {
        return crate::registry::tool_error(
            "drive_preview is only available in the Hermes desktop app.",
            &[],
        );
    };

    let verb = action.trim().to_lowercase();
    if !ACTIONS.contains(&verb.as_str()) {
        return crate::registry::tool_error(
            format!("action must be one of: {}.", ACTIONS.join(", ")),
            &[],
        );
    }
    if NEEDS_TARGET.contains(&verb.as_str()) && !is_present(ref_.as_ref()) && !is_present(selector.as_ref()) {
        return crate::registry::tool_error(
            format!(
                "{verb} needs a ref from action='elements' (e.g. 'btn-sign-in') or a CSS selector."
            ),
            &[],
        );
    }
    if verb == "type" && matches!(text.as_ref(), None | Some(Value::Null)) {
        return crate::registry::tool_error("type needs the text to enter.", &[]);
    }
    if verb == "press" && !is_present(key.as_ref()) {
        return crate::registry::tool_error("press needs a key, e.g. 'Enter' or 'Escape'.", &[]);
    }
    if let Some(to) = to.as_ref() {
        if to.is_null() {
            // JSON null is Python None: absent, no validation.
        } else if let Some(s) = to.as_str() {
            if !SCROLL_TO.contains(&s) {
                return crate::registry::tool_error(
                    format!("to must be one of: {}.", SCROLL_TO.join(", ")),
                    &[],
                );
            }
        } else {
            return crate::registry::tool_error(
                format!("to must be one of: {}.", SCROLL_TO.join(", ")),
                &[],
            );
        }
    }

    let amount_int = match amount.as_ref() {
        None => None,
        Some(v) if v.is_null() => None,
        Some(v) => match coerce_int(v) {
            Ok(i) => Some(i),
            Err(()) => {
                return crate::registry::tool_error("amount and max must be integers.", &[]);
            }
        },
    };
    let max_int = match limit.as_ref() {
        None => None,
        Some(v) if v.is_null() => None,
        Some(v) => match coerce_int(v) {
            Ok(i) => Some(i),
            Err(()) => {
                return crate::registry::tool_error("amount and max must be integers.", &[]);
            }
        },
    };

    let mut fields: HashMap<String, Value> = HashMap::new();
    fields.insert("action".to_string(), json!(verb));
    if let Some(v) = ref_.as_ref().filter(|v| !v.is_null()) {
        fields.insert("ref".to_string(), v.clone());
    }
    if let Some(v) = selector.as_ref().filter(|v| !v.is_null()) {
        fields.insert("selector".to_string(), v.clone());
    }
    if let Some(v) = text.as_ref().filter(|v| !v.is_null()) {
        fields.insert("text".to_string(), v.clone());
    }
    if let Some(v) = key.as_ref().filter(|v| !v.is_null()) {
        fields.insert("key".to_string(), v.clone());
    }
    if let Some(v) = submit.as_ref().filter(|v| !v.is_null()) {
        fields.insert("submit".to_string(), v.clone());
    }
    if let Some(v) = full.as_ref().filter(|v| !v.is_null()) {
        fields.insert("full".to_string(), v.clone());
    }
    if let Some(v) = to.as_ref().filter(|v| !v.is_null()) {
        fields.insert("to".to_string(), v.clone());
    }
    if let Some(v) = allow_shortcut.as_ref().filter(|v| !v.is_null()) {
        fields.insert("allow_shortcut".to_string(), v.clone());
    }
    if let Some(i) = amount_int {
        fields.insert("amount".to_string(), json!(i));
    }
    if let Some(i) = max_int {
        fields.insert("max".to_string(), json!(i));
    }

    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(&fields))) {
        Ok(raw) => raw,
        Err(panic) => {
            return redact_preview_result(crate::registry::tool_error(
                format!("Failed to act on the in-app browser: {}", panic_message(panic)),
                &[],
            ));
        }
    };

    if raw.is_empty() {
        return crate::registry::tool_error(
            "No GUI window answered with a page: no preview tab is open. Open a page with open_preview first. If the pane IS open, the desktop app may be older than this backend \u{2014} its bridge-unavailable error names that case.",
            &[],
        );
    }
    redact_preview_result(passthrough_json(&raw))
}

/// Missing/JSON-null args become `None` (Python `args.get(k)` returning
/// `None` for both cases); anything else is forwarded verbatim.
fn opt_arg(args: &Value, key: &str) -> Option<Value> {
    match args.get(key) {
        None => None,
        Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    }
}

/// PARITY: `ACT_PREVIEW_SCHEMA` (upstream lines 65-142).
pub static DRIVE_PREVIEW_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "drive_preview",
        "description": "Use the desktop preview-pane page: log in, fill forms, click through flows. It is the page `desktop_preview` opens. ALWAYS start with action='elements' \u{2014} it inventories clickable/typable things as refs ('btn-sign-in') with role/label/value; act by ref, not guessed selectors. Refs survive re-renders and only die on navigation (you'll be told they're stale \u{2014} call elements again). After the first full inventory, actions answer with a DELTA: 'added' in full, 'changed' as ref + moved fields, 'removed'/'rebound' as ref lists ('rebound' needs nothing from you \u{2014} the ref already follows the rebuilt element). Anything unmentioned is unchanged; do not re-read to check. Input is real (pointer travels, hover menus open). Actions: elements, click, hover (park the pointer \u{2014} opens dropdowns before clicking in), type (submit=true also presses Enter), scroll, press, strobe (visual flourish only \u{2014} one call runs a multi-second burst; never loop it), back/forward/reload. Moves draw live and fade; annotate_preview leaves a lasting mark. A printable press on body/html is refused unless allow_shortcut is true. Page text only: desktop_preview action=read. Separate automated browser: browser_* tools.",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ACTIONS,
                    "description": "Start with 'elements'.",
                },
                "ref": {
                    "type": "string",
                    "description": "Element ref from an earlier elements call.",
                },
                "selector": {
                    "type": "string",
                    "description": "CSS selector fallback. Prefer ref.",
                },
                "text": {"type": "string", "description": "type: the text."},
                "submit": {
                    "type": "boolean",
                    "description": "type: press Enter + submit the form after.",
                },
                "key": {
                    "type": "string",
                    "description": "press: key name ('Enter', 'Escape', 'ArrowDown').",
                },
                "allow_shortcut": {
                    "type": "boolean",
                    "description": "press: allow a printable key on body/html.",
                    "default": false,
                },
                "amount": {
                    "type": "integer",
                    "description": "scroll: pixels (negative = up; default ~one screen).",
                },
                "to": {
                    "type": "string",
                    "enum": SCROLL_TO,
                    "description": "scroll: jump to top/bottom instead.",
                },
                "max": {
                    "type": "integer",
                    "description": "elements: cap the inventory.",
                },
                "full": {
                    "type": "boolean",
                    "description": "elements: full re-read instead of a delta. Rarely needed.",
                },
            },
            "required": ["action"],
        },
    })
});

struct DrivePreviewHandler;
impl ToolHandler for DrivePreviewHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        let callback = DRIVE_PREVIEW_CALLBACK.with(|slot| slot.borrow().clone());
        // Upstream: action=args.get("action", ""), limit=args.get("max").
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        ToolResult::Text(drive_preview_tool(
            action,
            opt_arg(&args, "ref"),
            opt_arg(&args, "selector"),
            opt_arg(&args, "text"),
            opt_arg(&args, "key"),
            opt_arg(&args, "submit"),
            opt_arg(&args, "amount"),
            opt_arg(&args, "to"),
            opt_arg(&args, "max"),
            opt_arg(&args, "full"),
            opt_arg(&args, "allow_shortcut"),
            callback,
        ))
    }
}

/// Register the `drive_preview` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: `tools/drive_preview_tool.py` module-level `registry.register`
/// (upstream lines 145-154).
pub fn register_drive_preview() {
    registry()
        .register(
            "drive_preview",
            "desktop_ui",
            DRIVE_PREVIEW_SCHEMA.clone(),
            Arc::new(DrivePreviewHandler),
            None,
            None,
            vec![],
            None,
            Some("\u{1f5b1}\u{fe0f}".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register drive_preview");
}
