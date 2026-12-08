//! Set the Hermes desktop app's accent, mode, or layout, or show a picker card.
//!
//! PARITY: `tools/set_theme_tool.py` @ a6d60ed (whole module, 97 LOC).
//!
//! The renderer applies the values and answers with what it applied, so the
//! model reports what the user sees: an unknown layout preset, a session
//! that is not on screen and an absent desktop window all come back as
//! errors. Swatch and preset ids are validated again in the renderer, which
//! also knows the user's own saved layouts.
//!
//! PORT SEAMS (mirrors `read_preview_tool.rs`):
//! - Upstream receives the renderer bridge as a `callback=` dispatch kwarg;
//!   Rust injects it per-thread via [`set_set_theme_callback`] before
//!   dispatch. Without a wired callback the tool reports desktop-only.
//! - The callback answers with a JSON object; this module serializes it
//!   with `serde_json` (UTF-8 output matches `ensure_ascii=False`).

use std::cell::RefCell;
use std::sync::{Arc, LazyLock};

use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Accent swatch ids (upstream `ACCENT_SWATCHES`).
pub const ACCENT_SWATCHES: [&str; 8] = [
    "mono", "green", "cyan", "nous", "violet", "pink", "red", "orange",
];
/// The theme's own accent; the renderer stores it as "no accent pick".
pub const THEME_ACCENT: &str = "theme";
/// Light/dark/system modes (upstream `MODES`).
pub const MODES: [&str; 3] = ["light", "dark", "system"];
/// Picker cards the tool can show (upstream `PICKERS`).
pub const PICKERS: [&str; 2] = ["accent", "layout"];
/// Bundled presets for Simple mode (upstream `SIMPLE_LAYOUTS`).
pub const SIMPLE_LAYOUTS: [&str; 2] = ["sidebar-left", "sidebar-right"];
/// Bundled presets for Advanced mode (upstream `ADVANCED_LAYOUTS`).
pub const ADVANCED_LAYOUTS: [&str; 5] =
    ["default", "basic", "focus", "terminal-deck", "quad"];
/// Toolset this tool registers into (GUI gateway enables it for desktop sessions).
pub const SET_THEME_TOOLSET: &str = "desktop_ui";

/// Platform-injected renderer callback: `callback(payload)` where payload
/// is `{"accent"..} | {"mode"..} | {"layout"..}` or `{"picker": ..}`,
/// answering with a JSON object describing what was applied or picked.
pub type SetThemeCallback = dyn Fn(&Value) -> Value + Send + Sync;

thread_local! {
    static SET_THEME_CALLBACK: RefCell<Option<Arc<SetThemeCallback>>> =
        const { RefCell::new(None) };
}

/// Set the platform renderer callback for this thread (the desktop gateway
/// injects this before dispatch, matching `kwargs["callback"]`).
pub fn set_set_theme_callback<F>(cb: F)
where
    F: Fn(&Value) -> Value + Send + Sync + 'static,
{
    SET_THEME_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_set_theme_callback() {
    SET_THEME_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Python `repr()` for short ids: single-quoted unless the value holds a
/// single quote (then double-quoted). Inputs here never hold backslashes;
/// quote-bearing accents only arise in adversarial tests.
fn python_repr(value: &str) -> String {
    if value.contains('\'') && !value.contains('"') {
        format!("\"{value}\"")
    } else {
        format!("'{value}'")
    }
}

fn is_hex_accent(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return false;
    }
    bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

/// Upstream `_accent_error`: `None` when the accent is usable, else the
/// JSON error naming the available ids (renderer never reached).
pub fn accent_error(accent: &str) -> Option<String> {
    if accent == THEME_ACCENT || ACCENT_SWATCHES.contains(&accent) || is_hex_accent(accent) {
        return None;
    }
    let mut available: Vec<Value> = ACCENT_SWATCHES.iter().map(|s| json!(s)).collect();
    available.push(json!(THEME_ACCENT));
    Some(
        serde_json::to_string(&json!({
            "success": false,
            "error": format!(
                "Unknown accent {}: use a swatch id, 'theme' or #rrggbb.",
                python_repr(accent)
            ),
            "available": available,
        }))
        .expect("json"),
    )
}

fn trimmed_string(value: Option<Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        _ => None,
    }
}

/// Apply appearance values now, or show one picker card and wait for the pick.
///
/// PARITY: `set_theme_tool` (upstream lines 35-55). Non-string values are
/// ignored (upstream `isinstance(value, str)`); blank strings are dropped.
/// `picker`, when present (any non-null), is validated first and must stand
/// alone. Mode and accent are validated before the renderer runs; layout
/// ids are the renderer's to judge (it knows saved layouts).
pub fn set_theme_tool(
    accent: Option<Value>,
    mode: Option<Value>,
    layout: Option<Value>,
    picker: Option<Value>,
    callback: Option<Arc<SetThemeCallback>>,
) -> String {
    let Some(callback) = callback else {
        return tool_error(
            "set_theme is only available in the Hermes desktop app.",
            &[],
        );
    };

    let mut values = serde_json::Map::new();
    if let Some(v) = trimmed_string(accent) {
        values.insert("accent".to_string(), json!(v));
    }
    if let Some(v) = trimmed_string(mode) {
        values.insert("mode".to_string(), json!(v));
    }
    if let Some(v) = trimmed_string(layout) {
        values.insert("layout".to_string(), json!(v));
    }

    let picker_present = !matches!(&picker, None | Some(Value::Null));
    if picker_present {
        let picker_str = match &picker {
            Some(Value::String(s)) => Some(s.as_str()),
            _ => None,
        };
        match picker_str {
            Some(p) if PICKERS.contains(&p) => {}
            _ => {
                return tool_error(
                    format!("picker must be one of: {}.", PICKERS.join(", ")),
                    &[],
                );
            }
        }
        if !values.is_empty() {
            return tool_error(
                "picker shows a card for the user to choose; pass picker alone, without values.",
                &[],
            );
        }
        let payload = json!({"picker": picker_str.expect("checked")});
        let answer = callback(&payload);
        return serde_json::to_string(&answer).expect("json");
    }

    if values.is_empty() {
        return tool_error(
            "Pass at least one of accent, mode or layout, or picker to let the user choose.",
            &[],
        );
    }
    if let Some(Value::String(m)) = values.get("mode") {
        if !MODES.contains(&m.as_str()) {
            return serde_json::to_string(&json!({
                "success": false,
                "error": format!("Unknown mode {}.", python_repr(m)),
                "available": MODES,
            }))
            .expect("json");
        }
    }
    if let Some(Value::String(a)) = values.get("accent") {
        if let Some(err) = accent_error(a) {
            return err;
        }
    }
    let answer = callback(&Value::Object(values));
    serde_json::to_string(&answer).expect("json")
}

/// PARITY: `SET_THEME_SCHEMA` (upstream lines 58-87).
pub static SET_THEME_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "set_theme",
        "description": (
            "Change how the Hermes desktop app looks: accent colour, light/dark mode, layout. Pass the values to apply them now; the result says what was applied. Pass picker instead to show the user an accent or layout picker card in the chat and wait for their pick. To reveal ONE pane, use focus_pane instead."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "accent": {
                    "type": "string",
                    "description": (
                        "A swatch id (mono, green, cyan, nous, violet, pink, red, orange), 'theme' for the theme's own accent, or a hex colour '#rrggbb'."
                    ),
                },
                "mode": {"type": "string", "enum": MODES},
                "layout": {
                    "type": "string",
                    "description": (
                        "Layout preset id. Simple mode: sidebar-left, sidebar-right. Advanced mode: default, basic, focus, terminal-deck, quad. The user's saved layouts by id."
                    ),
                },
                "picker": {
                    "type": "string",
                    "enum": PICKERS,
                    "description": "Show that picker card and wait for the user (up to 5 minutes). Pass it alone.",
                },
            },
        },
    })
});

struct SetThemeHandler;

impl ToolHandler for SetThemeHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        let callback = SET_THEME_CALLBACK.with(|slot| slot.borrow().clone());
        ToolResult::Text(set_theme_tool(
            args.get("accent").cloned(),
            args.get("mode").cloned(),
            args.get("layout").cloned(),
            args.get("picker").cloned(),
            callback,
        ))
    }
}

/// Register the `set_theme` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: module-level `registry.register` (upstream lines 90-97).
pub fn register_set_theme() {
    registry()
        .register(
            "set_theme",
            SET_THEME_TOOLSET,
            SET_THEME_SCHEMA.clone(),
            Arc::new(SetThemeHandler),
            None,
            None,
            vec![],
            None,
            Some("🎨".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register set_theme");
}
