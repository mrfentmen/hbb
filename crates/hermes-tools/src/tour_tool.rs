//! Guided tour (highlight + narrate UI elements) in the Hermes desktop GUI.
//!
//! PARITY: `tools/tour_tool.py` @ a6d60ed (160 LOC, ported 1:1).
//!
//! `start` with no steps runs the app's own built-in tour (`preset` quick or
//! full, default full); a custom tour discovers targets first
//! (`action="targets"`), then highlights one step at a time (`show`) or hands
//! over a step list the user pages (`start` + `steps`). Round-trips through
//! the gateway blocking-prompt bridge (`tour.request`/`tour.respond`) so the
//! agent learns whether the selector matched. Registered in `desktop_ui` and
//! hidden from the model when tours are off.
//!
//! PORT SEAMS:
//! - Upstream receives the bridge as `callback=kw.get("callback")`; Rust has
//!   no kwargs on `ToolHandler::call`, so the platform installs the same
//!   callback per-thread via [`set_tour_callback`] (the `clarify.rs` seam).
//! - Upstream `check_tours_enabled` reads `display.in_app_tours` (default
//!   true); the Rust check returns the same default until the config surface
//!   lands, so a shipped-on feature does not vanish on a transient read.
//! - Upstream `desktop_ui.passthrough_json` lives in `desktop_ui.py`; the
//!   Rust `desktop_ui.rs` has no such helper yet, so the identical
//!   parse-or-wrap (`{"text": raw}`) is inlined here like `read_preview_tool`
//!   does rather than reaching into another lane.

use std::cell::RefCell;
use std::str::FromStr;
use std::sync::{Arc, LazyLock};

use serde_json::{json, Value};

use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};
use crate::tour_presets::{TourPreset, TOUR_PRESETS};

/// Valid `action` verbs, in upstream order (`ACTIONS`, upstream line 13).
pub const ACTIONS: [&str; 6] = ["targets", "show", "start", "next", "prev", "stop"];
/// Valid `surface` values, in upstream order (`SURFACES`, upstream line 14).
pub const SURFACES: [&str; 2] = ["app", "preview"];
/// Valid popover `side` values, in upstream order (`SIDES`, upstream line 15).
pub const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// Toolset this tool registers into (GUI gateway gates by toolset).
pub const TOUR_TOOLSET: &str = "desktop_ui";
/// Registered tool name (`registry.register(name="gui_tour", ...)`).
pub const TOUR_TOOL_NAME: &str = "gui_tour";

/// Platform-injected blocking-prompt bridge: `callback(payload) -> raw`.
/// Payload carries `action` + `surface` plus only the `Some` fields.
pub type TourCallback = dyn Fn(Value) -> String + Send + Sync;

thread_local! {
    static TOUR_CALLBACK: RefCell<Option<Arc<TourCallback>>> = const { RefCell::new(None) };
}

/// Install the platform bridge callback for this thread (the desktop gateway
/// injects this before dispatch, matching `kwargs["callback"]`).
pub fn set_tour_callback<F>(cb: F)
where
    F: Fn(Value) -> String + Send + Sync + 'static,
{
    TOUR_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_tour_callback() {
    TOUR_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Best-effort panic message extraction (`str(exc)`-equivalent).
fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown error".to_string()
    }
}

/// `desktop_ui.passthrough_json`: desktop answers with a JSON object; pass it
/// through, else wrap the raw text.
fn passthrough_json(raw: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
        return serde_json::to_string(&parsed).expect("json");
    }
    serde_json::to_string(&json!({"text": raw})).expect("json")
}

/// Python truthiness for JSON values (`step.get(...) or ...`).
fn value_is_truthy(value: &Value) -> bool {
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

/// Dispatch one tour action to the desktop renderer and return its outcome.
///
/// PARITY: `tour_tool` (upstream lines 19-62). Validation order matches
/// upstream: desktop-only, action, surface, side, preset, preset+steps,
/// show-target, built-in-surface, steps shape.
#[allow(clippy::too_many_arguments)]
pub fn tour_tool(
    action: &str,
    surface: Option<&str>,
    selector: Option<&str>,
    title: Option<&str>,
    text: Option<&str>,
    side: Option<&str>,
    steps: Option<&Value>,
    step_index: Option<&Value>,
    preset: Option<&str>,
    callback: Option<Arc<TourCallback>>,
) -> String {
    let Some(callback) = callback else {
        return tool_error("tour is only available in the Hermes desktop app.", &[]);
    };
    let verb = action.trim().to_lowercase();
    if !ACTIONS.contains(&verb.as_str()) {
        return tool_error(
            format!("action must be one of: {}.", ACTIONS.join(", ")),
            &[],
        );
    }
    let raw_surface = surface.filter(|s| !s.is_empty()).unwrap_or("app");
    let surface_norm = raw_surface.trim().to_lowercase();
    if !SURFACES.contains(&surface_norm.as_str()) {
        return tool_error(
            format!("surface must be one of: {}.", SURFACES.join(", ")),
            &[],
        );
    }
    if let Some(side) = side {
        if !SIDES.contains(&side) {
            return tool_error(
                format!("side must be one of: {}.", SIDES.join(", ")),
                &[],
            );
        }
    }
    if let Some(preset) = preset {
        if !TOUR_PRESETS
            .iter()
            .any(|p| p.as_str() == preset)
        {
            let names: Vec<&str> = TOUR_PRESETS.iter().map(TourPreset::as_str).collect();
            return tool_error(
                format!("preset must be one of: {}.", names.join(", ")),
                &[],
            );
        }
        // Keep the FromStr contract pinned: exact wire names only.
        debug_assert!(TourPreset::from_str(preset).is_ok());
    }
    if preset.is_some() && steps.is_some() {
        return tool_error(
            "preset picks a built-in tour; pass steps or preset, not both.",
            &[],
        );
    }
    let has_target = [selector, title, text]
        .iter()
        .any(|v| matches!(v, Some(s) if !s.is_empty()));
    if verb == "show" && !has_target {
        return tool_error(
            "show needs a selector (and/or title/text for the popover).",
            &[],
        );
    }
    if verb == "start" && steps.is_none() && surface_norm != "app" {
        return tool_error(
            "The built-in tour runs on surface='app'; pass steps for a preview tour.",
            &[],
        );
    }
    if verb == "start" {
        if let Some(steps) = steps {
            let Some(items) = steps.as_array() else {
                return tool_error(
                    "start needs a non-empty steps array, or no steps for the built-in tour.",
                    &[],
                );
            };
            if items.is_empty() {
                return tool_error(
                    "start needs a non-empty steps array, or no steps for the built-in tour.",
                    &[],
                );
            }
            for (i, step) in items.iter().enumerate() {
                let Some(step) = step.as_object() else {
                    return tool_error(format!("steps[{i}] must be an object."), &[]);
                };
                let has_point = ["selector", "title", "text"].iter().any(|key| {
                    step.get(*key)
                        .is_some_and(value_is_truthy)
                });
                if !has_point {
                    return tool_error(
                        format!("steps[{i}] needs a selector and/or title/text."),
                        &[],
                    );
                }
            }
        }
    }
    let mut fields = serde_json::Map::new();
    fields.insert("action".to_string(), json!(verb));
    fields.insert("surface".to_string(), json!(surface_norm));
    if let Some(selector) = selector {
        fields.insert("selector".to_string(), json!(selector));
    }
    if let Some(title) = title {
        fields.insert("title".to_string(), json!(title));
    }
    if let Some(text) = text {
        fields.insert("text".to_string(), json!(text));
    }
    if let Some(side) = side {
        fields.insert("side".to_string(), json!(side));
    }
    if let Some(steps) = steps {
        fields.insert("steps".to_string(), steps.clone());
    }
    if let Some(step_index) = step_index {
        fields.insert("step_index".to_string(), step_index.clone());
    }
    if let Some(preset) = preset {
        fields.insert("preset".to_string(), json!(preset));
    }
    let payload = Value::Object(fields);
    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(payload))) {
        Ok(raw) => raw,
        Err(panic) => {
            return tool_error(
                format!("Tour action failed: {}", panic_message(panic)),
                &[],
            );
        }
    };
    if raw.is_empty() {
        return tool_error(
            "The tour request timed out, or no GUI window answered. For surface='preview' open a page in the preview pane first.",
            &[],
        );
    }
    passthrough_json(&raw)
}

/// Default for the tours gate: on unless the user turned it off.
pub const CHECK_TOURS_ENABLED_DEFAULT: bool = true;

/// The user's Settings → Appearance switch. On unless they turned it off.
///
/// PARITY: `check_tours_enabled` (upstream lines 122-124). Upstream reads
/// `display.in_app_tours` defaulting to true; unreadable config returns the
/// default so a shipped-on feature does not vanish on a transient read error.
/// The Rust port returns the same default until the config surface lands.
pub fn check_tours_enabled() -> bool {
    CHECK_TOURS_ENABLED_DEFAULT
}

pub struct ToursCheck;
impl CheckFn for ToursCheck {
    fn check(&self) -> bool {
        check_tours_enabled()
    }
}

/// PARITY: `TOUR_SCHEMA` (upstream lines 89-119).
pub static TOUR_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "gui_tour",
        "description": (
            "Run a guided desktop GUI tour: dim the screen, highlight elements, add popovers. Surfaces: 'app' (Hermes itself) "
            "or 'preview' (the page in the preview pane). A general look around "
            "the app is ONE call: action='start' with no steps runs the app's "
            "built-in tour (preset 'quick' or 'full', default full). For a "
            "custom tour, call action='targets' first — prefer targets marked "
            "stable:true (their selectors survive re-renders); re-scan if one "
            "stops matching. Then narrate with action='show' (one highlight per "
            "call, replaces the last — pair each with a chat message) or hand "
            "over with action='start' + steps (user gets Next/Prev; "
            "'next'/'prev' also page it). 'stop' clears. Use for "
            "how-does-X-work / where-is-Y walkthroughs."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ACTIONS,
                    "description": "start alone runs the built-in tour; targets first for custom steps.",
                },
                "surface": {
                    "type": "string",
                    "enum": SURFACES,
                    "description": "'app' or 'preview'.",
                    "default": "app",
                },
                "selector": {
                    "type": "string",
                    "description": "show: selector from targets (prefer stable). Omit = centered narration.",
                },
                "title": {"type": "string", "description": "show: popover title."},
                "text": {"type": "string", "description": "show: popover body."},
                "side": {
                    "type": "string",
                    "enum": SIDES,
                    "description": "show: popover side; omit to auto-place.",
                },
                "steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "selector": {
                                "type": "string",
                                "description": "Element to highlight; omit = centered narration.",
                            },
                            "title": {"type": "string", "description": "Popover title."},
                            "text": {"type": "string", "description": "Popover body."},
                            "side": {
                                "type": "string",
                                "enum": SIDES,
                                "description": "Popover side; omit to auto-place.",
                            },
                        },
                    },
                    "description": "start: ordered steps; omit for the built-in tour.",
                },
                "preset": {
                    "type": "string",
                    "enum": ["quick", "full"],
                    "description": "start without steps: 'quick' (four essentials) or 'full'.",
                },
                "step_index": {
                    "type": "integer",
                    "description": "start: 0-indexed first step.",
                },
            },
            "required": ["action"],
        },
    })
});

struct TourHandler;
impl ToolHandler for TourHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `action=args.get("action", "")`, `callback=kw.get("callback")`,
        // plus each of surface/selector/title/text/side/steps/step_index/preset.
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let surface = args.get("surface").and_then(Value::as_str);
        let selector = args.get("selector").and_then(Value::as_str);
        let title = args.get("title").and_then(Value::as_str);
        let text = args.get("text").and_then(Value::as_str);
        let side = args.get("side").and_then(Value::as_str);
        let steps = args.get("steps");
        let step_index = args.get("step_index");
        let preset = args.get("preset").and_then(Value::as_str);
        let callback = TOUR_CALLBACK.with(|slot| slot.borrow().clone());
        ToolResult::Text(tour_tool(
            action, surface, selector, title, text, side, steps, step_index, preset,
            callback,
        ))
    }
}

/// Register the `gui_tour` tool into the registry singleton (`desktop_ui`
/// toolset, `check_tours_enabled` gate).
///
/// PARITY: `tools/tour_tool.py` module-level `registry.register`
/// (upstream lines 127-133).
pub fn register_gui_tour() {
    registry()
        .register(
            TOUR_TOOL_NAME,
            TOUR_TOOLSET,
            TOUR_SCHEMA.clone(),
            Arc::new(TourHandler),
            Some(Arc::new(ToursCheck)),
            Some("check_tours_enabled"),
            vec![],
            None,
            Some("🧭".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register gui_tour");
}
