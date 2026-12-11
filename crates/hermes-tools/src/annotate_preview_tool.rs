//! Persistent element annotations in the Hermes desktop GUI's in-app browser.
//!
//! PARITY: `tools/annotate_preview_tool.py` @ a6d60ed (whole module).
//!
//! Unlike `drive_preview`'s self-retiring marks, an annotation outlines an
//! element (or, with `hold`, the whole visible field) until removed.
//! Annotations bind to elements, not coordinates: they ride scrolls and
//! vanish with their element, so navigation clears them. Same
//! `preview.act` bridge as `drive_preview` (the renderer resolves refs and
//! owns the overlay). `desktop_ui` toolset only.

use std::cell::RefCell;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Verbs the model may use, in upstream order.
///
/// PARITY: `ACTIONS` (upstream line 15).
pub const ACTIONS: [&str; 4] = ["add", "hold", "remove", "clear"];

/// The toolset this tool registers into (the GUI gateway enables it only
/// for desktop-sourced sessions).
pub const ANNOTATE_PREVIEW_TOOLSET: &str = "desktop_ui";

/// Renderer verbs keyed by ours; `clear` is `unpin` with no target.
///
/// PARITY: `WIRE` (upstream line 18).
pub fn wire_verb(verb: &str) -> Option<&'static str> {
    match verb {
        "add" => Some("pin"),
        "hold" => Some("hold"),
        "remove" => Some("unpin"),
        "clear" => Some("unpin"),
        _ => None,
    }
}

/// Platform-injected renderer bridge: `callback(payload)` where payload is
/// `{"action": ..., "ref"?: ..., "selector"?: ..., "text"?: ...}` (only
/// present keys). Returns the renderer's raw answer.
pub type AnnotatePreviewCallback = dyn Fn(&Value) -> String + Send + Sync;

thread_local! {
    static ANNOTATE_PREVIEW_CALLBACK: RefCell<Option<Arc<AnnotatePreviewCallback>>> =
        const { RefCell::new(None) };
}

/// Set the platform bridge callback for this thread (the desktop gateway
/// injects this before dispatch, matching `kwargs["callback"]`).
pub fn set_annotate_preview_callback<F>(cb: F)
where
    F: Fn(&Value) -> String + Send + Sync + 'static,
{
    ANNOTATE_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_annotate_preview_callback() {
    ANNOTATE_PREVIEW_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Put one annotation up, take one down, or clear them all.
///
/// PARITY: `annotate_preview_tool` (upstream lines 21-46). `action` follows
/// `(action or "add").strip().lower()`: an empty string defaults to `add`
/// while whitespace-only stays invalid. `ref`/`selector` keep Python
/// truthiness (only `""` counts as missing); `label` keeps `is not None`
/// semantics (an empty caption is still sent as `"text": ""`).
pub fn annotate_preview_tool(
    action: &str,
    ref_: Option<&str>,
    selector: Option<&str>,
    label: Option<&str>,
    callback: Option<Arc<AnnotatePreviewCallback>>,
) -> String {
    let Some(callback) = callback else {
        return tool_error(
            "annotate_preview is only available in the Hermes desktop app.",
            &[],
        );
    };

    let verb = if action.is_empty() {
        "add".to_string()
    } else {
        action.trim().to_lowercase()
    };
    let Some(wire) = wire_verb(&verb) else {
        return tool_error(format!("action must be one of: {}.", ACTIONS.join(", ")), &[]);
    };
    let ref_hit = ref_.map(|s| !s.is_empty()).unwrap_or(false);
    let sel_hit = selector.map(|s| !s.is_empty()).unwrap_or(false);
    let has_target = ref_hit || sel_hit;
    if (verb == "add" || verb == "remove") && !has_target {
        return tool_error(
            format!(
                "{verb} needs a ref from drive_preview action='elements' \
                 (e.g. 'btn-sign-in') or a CSS selector."
            ),
            &[],
        );
    }

    let targeted = verb != "clear" && verb != "hold";
    let mut payload = serde_json::Map::with_capacity(4);
    payload.insert("action".to_string(), json!(wire));
    if targeted {
        if let Some(r) = ref_ {
            payload.insert("ref".to_string(), json!(r));
        }
        if let Some(s) = selector {
            payload.insert("selector".to_string(), json!(s));
        }
    }
    if let Some(text) = label {
        payload.insert("text".to_string(), json!(text));
    }
    let payload = Value::Object(payload);

    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(&payload))) {
        Ok(raw) => raw,
        Err(panic) => {
            return tool_error(
                format!(
                    "Failed to annotate the in-app browser: {}",
                    crate::read_preview_tool::panic_message(panic)
                ),
                &[],
            );
        }
    };

    if raw.is_empty() {
        return tool_error(
            "No GUI window answered with a page: no preview tab is open. \
             Open a page with open_preview first. If the pane IS open, the desktop app \
             may be older than this backend \u{2014} its bridge-unavailable error names that case.",
            &[],
        );
    }

    // Desktop answers with a JSON object; pass it through, else wrap the
    // raw text (upstream `passthrough_json`).
    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
        return serde_json::to_string(&parsed).expect("json");
    }
    serde_json::to_string(&json!({"text": raw})).expect("json")
}

/// PARITY: `ANNOTATE_PREVIEW_SCHEMA` (upstream lines 49-83).
pub static ANNOTATE_PREVIEW_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "annotate_preview",
        "description": (
            "Highlight preview-pane elements with lasting marks (drive_preview's fade). \
             Point at findings, flag what you're about to change, keep your place. Use the refs \
             from drive_preview action='elements'. add: outline one element \
             (optional short label \u{2014} a word or two, drawn on the page). hold: \
             freeze the whole visible field, every element outlined and named. \
             remove/clear: take one/all down. Marks follow their element on \
             scroll; navigation clears them."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ACTIONS,
                    "default": "add",
                },
                "ref": {
                    "type": "string",
                    "description": "Ref from drive_preview elements.",
                },
                "selector": {
                    "type": "string",
                    "description": "CSS selector fallback. Prefer ref.",
                },
                "label": {
                    "type": "string",
                    "description": "Optional caption, e.g. 'cheapest'.",
                },
            },
            "required": [],
        },
    })
});

struct AnnotatePreviewHandler;

impl ToolHandler for AnnotatePreviewHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `action=args.get("action", "add")` plus `or "add"` for
        // falsy values. A present-but-non-string action can never satisfy
        // the verb grammar, so route it through the invalid-verb error.
        let action_str: String = match args.get("action") {
            None | Some(Value::Null) => "add".to_string(),
            Some(Value::String(s)) => s.clone(),
            Some(_) => "\u{0}".to_string(),
        };
        let callback = ANNOTATE_PREVIEW_CALLBACK.with(|slot| slot.borrow().clone());
        ToolResult::Text(annotate_preview_tool(
            &action_str,
            args.get("ref").and_then(Value::as_str),
            args.get("selector").and_then(Value::as_str),
            args.get("label").and_then(Value::as_str),
            callback,
        ))
    }
}

/// Register the `annotate_preview` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: `tools/annotate_preview_tool.py` module-level
/// `registry.register` (upstream lines 86-98).
pub fn register_annotate_preview() {
    registry()
        .register(
            "annotate_preview",
            ANNOTATE_PREVIEW_TOOLSET,
            ANNOTATE_PREVIEW_SCHEMA.clone(),
            Arc::new(AnnotatePreviewHandler),
            None,
            None,
            vec![],
            None,
            Some("\u{1f516}".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register annotate_preview");
}
