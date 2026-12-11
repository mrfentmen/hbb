//! Point at one desktop GUI element with a one-line tip bubble.
//!
//! PARITY: `tools/tip_tool.py` @ a6d60ed (whole module, 80 LOC, ported 1:1).
//!
//! Chosen module name: `tip_tool` (upstream file `tools/tip_tool.py`, leaf
//! name `tip_tool`; no collision in `crates/hermes-tools/src`). The registered
//! tool name stays `show_tip` in the schema and registration.
//!
//! Lives in the `desktop_ui` toolset (like the other GUI affordances), which
//! the GUI gateway enables only for desktop-sourced sessions. Emits
//! `tip.show` through the shared [`crate::desktop_ui`] bridge; fire-and-forget
//! (a tip is not a question, so no round-trip). Withdrawn when the user turns
//! tips off (`display.in_app_tips`, default on).
//!
//! PORT SEAMS:
//! - Upstream wraps `desktop_ui.emit` in `try`/`except Exception`; the Rust
//!   emitter is an infallible closure, so the only reachable failure is a
//!   panic inside the sink — caught with `catch_unwind` and rendered as
//!   `str(exc)`, like the sibling `focus_pane_tool` does.
//! - Upstream `check_tips_enabled` reads
//!   `hermes_cli.config.load_config_readonly().get("display")` via
//!   `desktop_ui.user_enabled`. The CLI config crate is unported, so this
//!   module exposes the same `CONFIG_OVERRIDE`-style seam as
//!   `tool_backend_helpers`: tests inject a full-config JSON mapping with
//!   [`set_display_config_for_test`]; production (no override) fails open to
//!   the upstream default (`true`), exactly like the upstream
//!   unreadable-config path.
//! - Upstream `registry.register(..., self_checked_args=("text", "selector"))`
//!   has no Rust registry field; omitted (no registry carries it).
//! - Python `str.strip()` vs Rust `str::trim()`: both strip Unicode
//!   whitespace; equivalent for this surface.

use std::cell::RefCell;
use std::sync::{Arc, LazyLock};

use serde_json::{json, Value};

use crate::desktop_ui;
use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};

/// Renderer popover sides, in upstream order.
///
/// PARITY: `SIDES` (upstream line 11).
pub const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// Toolset this tool registers into (GUI gateway gates by toolset).
pub const TIP_TOOLSET: &str = "desktop_ui";

/// Registered tool name (upstream `registry.register(name="show_tip", ...)`).
pub const TIP_TOOL_NAME: &str = "show_tip";

thread_local! {
    /// Full-config override standing in for
    /// `hermes_cli.config.load_config_readonly()` (mirrors the
    /// `tool_backend_helpers::CONFIG_OVERRIDE` seam).
    static DISPLAY_CONFIG_OVERRIDE: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// Test seam: force the full-config mapping read by [`user_enabled`].
/// `None` restores the no-config behaviour (upstream default).
#[doc(hidden)]
pub fn set_display_config_for_test(config: Option<Value>) {
    DISPLAY_CONFIG_OVERRIDE.with(|slot| *slot.borrow_mut() = config);
}

/// Python `bool(value)` over the JSON shapes a YAML config can yield.
fn python_bool(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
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
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Read a desktop Appearance switch from `display.<setting>`.
///
/// PARITY: `tools/desktop_ui.py::user_enabled` (upstream lines 38-51):
/// unreadable config -> `default`; a non-dict `display` or an absent setting
/// -> `default`; otherwise `bool(display.get(setting))`.
pub fn user_enabled(setting: &str, default: bool) -> bool {
    let config = DISPLAY_CONFIG_OVERRIDE.with(|slot| slot.borrow().clone());
    let Some(config) = config else {
        return default;
    };
    let Some(display) = config.get("display") else {
        return default;
    };
    let Some(map) = display.as_object() else {
        return default;
    };
    let Some(value) = map.get(setting) else {
        return default;
    };
    python_bool(value)
}

/// The user's Settings → Appearance switch. On unless they turned it off.
///
/// PARITY: `check_tips_enabled` (upstream lines 71-73).
pub fn check_tips_enabled() -> bool {
    user_enabled("in_app_tips", true)
}

pub struct TipsCheck;

impl CheckFn for TipsCheck {
    fn check(&self) -> bool {
        check_tips_enabled()
    }
}

/// Show one tip bubble anchored to `selector`.
///
/// PARITY: `tip_tool` (upstream lines 14-33). `text`/`selector` are stripped;
/// `title`/`side` ride through as-is and are omitted when empty. A wired
/// emitter answers `{"success": true, "selector": name}`; no emitter reports
/// desktop-only.
pub fn tip_tool(text: &str, selector: &str, title: &str, side: &str) -> String {
    let text = text.trim();
    let selector = selector.trim();
    if text.is_empty() {
        return tool_error("tip needs text — the one line the bubble says.", &[]);
    }
    if selector.is_empty() {
        return tool_error(
            "tip needs a selector to point at. Call tour(action='targets') to see what's on screen and prefer a target reporting stable: true.",
            &[],
        );
    }
    if !side.is_empty() && !SIDES.contains(&side) {
        return tool_error(format!("side must be one of: {}.", SIDES.join(", ")), &[]);
    }
    let mut payload = json!({ "selector": selector, "text": text });
    if !title.is_empty() {
        payload["title"] = Value::String(title.to_string());
    }
    if !side.is_empty() {
        payload["side"] = Value::String(side.to_string());
    }
    let emitted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        desktop_ui::emit("tip.show", payload)
    }));
    match emitted {
        Err(panic) => tool_error(
            format!(
                "Failed to show the tip: {}",
                crate::read_preview_tool::panic_message(panic)
            ),
            &[],
        ),
        Ok(false) => tool_error(
            "tip is only available in the Hermes desktop app.",
            &[],
        ),
        Ok(true) => serde_json::to_string(&json!({ "success": true, "selector": selector }))
            .expect("json"),
    }
}

/// PARITY: `TIP_SCHEMA` (upstream lines 36-68).
pub static TIP_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "show_tip",
        "description": (
            "Point at one desktop UI element with a small arrow bubble (no dimming or tour). "
            "For when a sentence is clearer with a finger on its subject. Get selectors from tour(action='targets'), "
            "prefer stable:true, never guess. One tip at a time (new replaces "
            "last); say the same thing in chat too — the bubble is a pointer, "
            "not the message. Sparingly: a bubble every turn stops being read."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "The one-sentence bubble text.",
                },
                "selector": {
                    "type": "string",
                    "description": "Selector from tour targets.",
                },
                "title": {
                    "type": "string",
                    "description": "Optional heading.",
                },
                "side": {
                    "type": "string",
                    "enum": SIDES,
                    "description": "Omit for 'top'; flips at screen edges.",
                },
            },
            "required": ["text", "selector"],
        },
    })
});

struct ShowTipHandler;

impl ToolHandler for ShowTipHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `tip_tool(**{k: args.get(k, "") for k in (...)})`.
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        let selector = args.get("selector").and_then(Value::as_str).unwrap_or("");
        let title = args.get("title").and_then(Value::as_str).unwrap_or("");
        let side = args.get("side").and_then(Value::as_str).unwrap_or("");
        ToolResult::Text(tip_tool(text, selector, title, side))
    }
}

/// Register the `show_tip` tool into the registry singleton (`desktop_ui`
/// toolset, `check_tips_enabled` gate, emoji 💡).
///
/// PARITY: `tools/tip_tool.py` module-level `registry.register`
/// (upstream lines 76-80).
pub fn register_show_tip() {
    registry()
        .register(
            TIP_TOOL_NAME,
            TIP_TOOLSET,
            TIP_SCHEMA.clone(),
            Arc::new(ShowTipHandler),
            Some(Arc::new(TipsCheck)),
            Some("check_tips_enabled"),
            vec![],
            None,
            Some("💡".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register show_tip");
}
