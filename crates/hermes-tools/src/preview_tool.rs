//! The `desktop_preview` tool — the preview pane beside the chat, as ONE tool.
//!
//! PARITY: `tools/preview_tool.py` @ a6d60ed (whole module, 78 LOC).
//!
//! open/close/read used to be three tools that each re-taught "the preview pane"
//! world; one action enum states it once. Lives in the `desktop_ui` toolset —
//! desktop-app sessions only. action=read keeps its agent-level callback
//! dispatch upstream (agent.read_preview_callback); here it fail-fasts with the
//! desktop-session error since there is no GUI callback in this crate.
//!
//! PORT SEAMS:
//! - Upstream `preview_close` goes through `desktop_ui.emit_or_error`; the Rust
//!   emitter is infallible, so only a panic inside the sink is caught (via
//!   `catch_unwind`, rendered as `str(exc)`) plus the no-emitter
//!   ("not the desktop app") arm — same shape as `open_preview_tool` and
//!   `focus_pane_tool`.
//! - Target normalization reuses `crate::open_preview_tool::normalize_target`
//!   (upstream imports `_normalize_target` from `tools.open_preview_tool`).
//! - The open arm delegates to `crate::open_preview_tool::open_preview_tool`,
//!   so it inherits that module's behavior including its gaps.
//! - Upstream `(args.get("action") or "").strip()` assumes a string; a
//!   non-string action is treated as missing here (fail-closed with the same
//!   "action must be one of" error) instead of raising `AttributeError`.

use std::sync::{Arc, LazyLock};

use serde_json::{json, Value};

use crate::desktop_ui;
use crate::open_preview_tool::{normalize_target, open_preview_tool};
use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Toolset gating this tool (GUI gateway enables it only for desktop sessions).
pub const PREVIEW_TOOLSET: &str = "desktop_ui";

/// Registered tool name.
pub const PREVIEW_TOOL_NAME: &str = "desktop_preview";

/// Close one preview tab (`url`) or the whole pane (empty `url`).
///
/// PARITY: `preview_close` (upstream lines 15-23).
pub fn preview_close(url: &str) -> String {
    let target = normalize_target(url);
    let emitted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        desktop_ui::emit("preview.close", json!({ "url": target }))
    }));
    match emitted {
        Err(panic) => tool_error(
            format!(
                "Failed to close the preview: {}",
                crate::read_preview_tool::panic_message(panic)
            ),
            &[],
        ),
        Ok(false) => tool_error(
            "The preview pane is only available in the Hermes desktop app.",
            &[],
        ),
        Ok(true) => {
            let closed = if target.is_empty() { "all" } else { &target };
            serde_json::to_string(&json!({ "success": true, "closed": closed })).expect("json")
        }
    }
}

/// Dispatch `desktop_preview` actions: open and close run here, read
/// fail-fasts (it needs the GUI callback, dispatched at the agent level).
///
/// PARITY: `_handle_preview` + `_ACTIONS` (upstream lines 26-40). The action
/// name is trimmed; anything but open/close/read is the upstream error.
pub fn handle_preview(args: Value) -> String {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match action {
        "open" => {
            let url = args.get("url").and_then(Value::as_str).unwrap_or("");
            let label = args.get("label").and_then(Value::as_str).unwrap_or("");
            open_preview_tool(url, label)
        }
        "close" => {
            let url = args.get("url").and_then(Value::as_str).unwrap_or("");
            preview_close(url)
        }
        "read" => tool_error(
            "preview read must run inside a desktop session (no GUI callback here).",
            &[],
        ),
        _ => tool_error("action must be one of: open, close, read.", &[]),
    }
}

/// PARITY: `PREVIEW_SCHEMA` (upstream lines 44-69).
pub static PREVIEW_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "desktop_preview",
        "description": (
            "Open, close, or read the preview pane beside the chat. open: show "
            "a web URL (bare domains fine), a localhost dev server, or a file path "
            "(HTML renders live) — opens for the current window only. close: dismiss "
            "the whole pane, or one tab via url. read: what the pane currently shows "
            "— returns {kind, url, title, text, start, end, total_chars}; a Browser "
            "tab's text is the rendered page's visible text, paged with start/count "
            "(char offsets); a file tab answers identity only (read the file with "
            "read_file)."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["open", "close", "read"] },
                "url": {
                    "type": "string",
                    "description": "open: the target. close: one tab (omit for the whole pane).",
                },
                "label": {
                    "type": "string",
                    "description": "open: optional tab label.",
                },
                "start": {
                    "type": "integer",
                    "description": "read: 0-indexed char offset.",
                },
                "count": {
                    "type": "integer",
                    "description": "read: chars to return (capped per read).",
                },
            },
            "required": ["action"],
        },
    })
});

struct PreviewHandler;

impl ToolHandler for PreviewHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `fn(args, **kw)` with `args.get("action")`.
        ToolResult::Text(handle_preview(args))
    }
}

/// Register the `desktop_preview` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: `tools/preview_tool.py` module-level `registry.register`
/// (upstream lines 72-78).
pub fn register_preview_tool() {
    registry()
        .register(
            PREVIEW_TOOL_NAME,
            PREVIEW_TOOLSET,
            PREVIEW_SCHEMA.clone(),
            Arc::new(PreviewHandler),
            None,
            None,
            vec![],
            None,
            Some("🖼️".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register desktop_preview");
}
