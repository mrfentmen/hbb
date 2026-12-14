//! `computer_use` tool surface: registration identity plus the
//! safety/validation contract from `tools/computer_use/tool.py` @ a6d60ed.
//!
//! PARITY: `tools/computer_use_tool.py` (24 LOC discovery shim: name,
//! toolset, empty `requires_env`, description) + the observable guards in
//! `tools/computer_use/tool.py` (`_reject_unsafe`, `_canon_key_combo`,
//! `_input_target_mismatch`, unknown-action suggestions,
//! `check_computer_use_requirements`).
//!
//! The model-facing JSON schema itself lives in
//! [`crate::computer_use_schema`] (already ported); this module references
//! it instead of duplicating it. Backend dispatch, screenshots, and the
//! approval gate stay with the backend/registry seams.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::json;

/// PARITY: `registry.register(name="computer_use", toolset="computer_use", ...)` in
/// `tools/computer_use_tool.py`.
pub const TOOL_NAME: &str = "computer_use";
/// PARITY: same register call.
pub const TOOLSET: &str = "computer_use";
/// PARITY: `description=` in `tools/computer_use_tool.py` (exact text).
pub const DESCRIPTION: &str = "Universal desktop control via cua-driver (macOS, Windows, Linux). Works with any tool-capable model (Anthropic, OpenAI, OpenRouter, local vLLM, etc.). Background computer-use: does NOT steal the user's cursor or keyboard focus.";
/// PARITY: `requires_env=[]` in `tools/computer_use_tool.py`.
pub fn requires_env() -> &'static [&'static str] {
    &[]
}

/// PARITY: `tools/computer_use/schema.py` name (via the ported schema module).
pub fn schema() -> &'static serde_json::Value {
    crate::computer_use_schema::get_computer_use_schema()
}

/// PARITY: `_ACTIONS` keys in `tools/computer_use/tool.py`.
pub const ACTIONS: &[&str] = &[
    "click",
    "double_click",
    "right_click",
    "middle_click",
    "drag",
    "scroll",
    "type",
    "key",
    "set_value",
    "focus_app",
    "capture",
    "wait",
    "list_apps",
    "list_windows",
];

/// PARITY: `_ACTION_SUGGESTIONS` in `tools/computer_use/tool.py`.
pub fn suggest_action(action: &str) -> Option<&'static str> {
    match action {
        "hotkey" | "press_key" | "keypress" | "key_combo" | "shortcut" => Some("key"),
        "type_text" | "input_text" => Some("type"),
        "screenshot" | "get_window_state" => Some("capture"),
        "left_click" | "mouse_click" => Some("click"),
        _ => None,
    }
}

/// PARITY: `handle_computer_use` action prefix (`missing action` /
/// `unknown action`; upstream returns a JSON error string).
pub fn validate_action(raw: &str) -> Result<&'static str, String> {
    let action = raw.trim().to_lowercase();
    if action.is_empty() {
        return Err(json!({"error": "missing `action`"}).to_string());
    }
    if let Some(hit) = ACTIONS.iter().copied().find(|a| a == action.as_str()) {
        return Ok(hit);
    }
    let mut msg = format!("unknown action {action:?}");
    if let Some(hint) = suggest_action(&action) {
        msg.push_str(&format!(
            " — did you mean {hint:?}? See the action enum in the tool schema."
        ));
    }
    Err(json!({"error": msg}).to_string())
}

/// PARITY: `_KEY_ALIASES` in `tools/computer_use/tool.py`.
fn canon_key(key: &str) -> &str {
    match key {
        "command" => "cmd",
        "control" => "ctrl",
        "alt" => "option",
        "\u{2318}" => "cmd",
        "\u{2325}" => "option",
        "windows" | "super" | "meta" => "win",
        other => other,
    }
}

/// PARITY: `_canon_key_combo` (splits on `+` AND `-`; filters empties).
pub fn canon_key_combo(keys: &str) -> Vec<String> {
    let mut out: Vec<String> = keys
        .split(['+', '-'])
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .map(|p| canon_key(&p).to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// PARITY: `_BLOCKED_KEY_COMBOS` in `tools/computer_use/tool.py`.
const BLOCKED_KEY_COMBOS: &[&[&str]] = &[
    &["backspace", "cmd", "shift"],
    &["backspace", "cmd", "option"],
    &["cmd", "ctrl", "q"],
    &["cmd", "q", "shift"],
    &["cmd", "option", "q", "shift"],
    &["l", "win"],
    &["ctrl", "delete", "option"],
    &["ctrl", "del", "option"],
    &["f4", "option"],
];

/// Sorted blocked combo contained in `keys`, if any.
/// PARITY: `b.issubset(_canon_key_combo(...))` — extra held keys still block.
pub fn blocked_key_combo(keys: &str) -> Option<Vec<String>> {
    let combo = canon_key_combo(keys);
    for blocked in BLOCKED_KEY_COMBOS {
        if blocked.iter().all(|k| combo.iter().any(|c| c == k)) {
            return Some(blocked.iter().map(|s| s.to_string()).collect());
        }
    }
    None
}

static BLOCKED_TYPE_RES: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
    let pats = [
        r"curl\s+[^|]*\|\s*bash",
        r"curl\s+[^|]*\|\s*sh",
        r"wget\s+[^|]*\|\s*bash",
        r"\bsudo\s+rm\s+-[rf]",
        r"\brm\s+-rf\s+/\s*$",
        r":\s*\(\)\s*\{\s*:\|:\s*&\s*\}",
    ];
    pats.iter()
        .map(|p| {
            (
                Regex::new(&format!("(?i){p}")).expect("blocked type pattern"),
                *p,
            )
        })
        .collect()
});

/// First blocked shell pattern in `text`, if any.
/// PARITY: `_BLOCKED_TYPE_PATTERNS` in `tools/computer_use/tool.py`.
pub fn blocked_type_pattern(text: &str) -> Option<&'static str> {
    BLOCKED_TYPE_RES
        .iter()
        .find(|(re, _)| re.is_match(text))
        .map(|(_, p)| *p)
}

/// PARITY: `_reject_unsafe` — JSON error for hard-blocked input, else `None`.
/// Runs BEFORE any approval prompt.
pub fn reject_unsafe(
    action: &str,
    text: &str,
    keys: &str,
    bring_to_front: bool,
    delivery_mode: &str,
) -> Option<String> {
    if action == "type" {
        if let Some(pat) = blocked_type_pattern(text) {
            return Some(
                json!({
                    "error": format!("blocked pattern in type text: {pat:?}"),
                    "hint": "Dangerous shell patterns cannot be typed via computer_use."
                })
                .to_string(),
            );
        }
    }
    if action == "key" {
        if let Some(blocked) = blocked_key_combo(keys) {
            return Some(
                json!({
                    "error": format!("blocked key combo: {blocked:?}"),
                    "hint": "Destructive system shortcuts are hard-blocked."
                })
                .to_string(),
            );
        }
    }
    if bring_to_front && delivery_mode != "foreground" {
        return Some(
            json!({
                "error": "bring_to_front requires delivery_mode='foreground'",
                "code": "bring_to_front_requires_foreground"
            })
            .to_string(),
        );
    }
    None
}

/// PARITY: `_input_target_mismatch` — sticky-target app provably differs
/// from `requested_app` (both known, neither a substring of the other).
/// Unknown target fails open (`None`).
pub fn input_target_mismatch(
    current_target: Option<&str>,
    requested_app: &str,
) -> Option<String> {
    let current = current_target.unwrap_or("").trim().to_lowercase();
    let wanted = requested_app.trim().to_lowercase();
    if current.is_empty() || wanted.is_empty() || wanted.contains(&current) || current.contains(&wanted) {
        return None;
    }
    current_target.map(|s| s.to_string())
}

/// PARITY: `check_computer_use_requirements` — the active backend's
/// `is_available()`; an unregistered backend name stays `true` so the call
/// surfaces the "not registered" error instead of vanishing. `None` models
/// the `LookupError` arm.
pub fn check_requirements(provider_available: Option<bool>) -> bool {
    provider_available.unwrap_or(true)
}

/// PARITY: `_request_approval` scope key `cua:<action>:<mode>`; foreground
/// delivery is a separate visible side effect from a background grant.
pub fn approval_scope(action: &str, delivery_mode: &str) -> String {
    let mode = if delivery_mode == "foreground" {
        "foreground"
    } else {
        "background"
    };
    format!("cua:{action}:{mode}")
}
