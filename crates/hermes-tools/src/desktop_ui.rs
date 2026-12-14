//! Bridge desktop-only tools to Hermes-desktop renderer events.
//!
//! PARITY: tools/desktop_ui.py @ a6d60ed (84 LOC, ported 1:1). The preview
//! pane / pane-focus tools live in the desktop renderer, so desktop-gated
//! tools reach them through an emitter the desktop `tui_gateway` installs at
//! session start via [`set_emitter`]; everywhere else it stays `None` and the
//! tools report "desktop only".
//!
//! Window-level events (`pane.reveal`, `preview.open`) route by
//! `HERMES_UI_SESSION_ID` — the window/socket that owns the turn.
//! Session-scoped events (`message.reaction`) route by `HERMES_SESSION_ID`
//! so the renderer's gateway-event stream, keyed on the chat session,
//! receives the frame on the correct transcript transport (#80678).
//!
//! The upstream `get_session_env` (gateway.session_context) reads a
//! per-session env chain; the Rust seams are per-thread sid providers the
//! gateway layer installs (mirroring the callback-injection pattern used by
//! clarify.rs). Until then they return "" exactly like upstream's default.
//!
//! The upstream `load_config_readonly` (hermes_cli.config) read is a
//! deferred seam: the config crate wires [`set_display_config_loader`]
//! when it lands; until then [`user_enabled`] returns `default`, exactly
//! like upstream's unreadable-config path.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use once_cell::sync::Lazy;
use serde_json::Value;

/// Renderer-event sink signature: (session_sid, event, payload).
pub type Emitter = Box<dyn Fn(String, String, Value) + Send + Sync>;

/// Full-config reader hook, wired by the config crate when it lands.
///
/// Mirrors the upstream `from hermes_cli.config import load_config_readonly`
/// call site: returns the whole config mapping, or `None` when unavailable
/// (missing file, parse error, reader raising — all upstream paths that land
/// on `default`).
pub type DisplayConfigLoader = fn() -> Option<Value>;

// The upstream `_emit` slot is process-global. Store an Arc clone so the
// mutex is not held while the gateway callback writes to stdout or re-enters
// this module.
static EMITTER: Lazy<Mutex<Option<Arc<Emitter>>>> = Lazy::new(|| Mutex::new(None));

static DISPLAY_CONFIG_LOADER: Lazy<Mutex<Option<DisplayConfigLoader>>> =
    Lazy::new(|| Mutex::new(None));

// Session lookups remain thread-local because the tool executes on the
// session's worker thread; these are the Rust seams for gateway.session_context.
thread_local! {
    static SID_PROVIDER: Cell<Option<fn() -> String>> = const { Cell::new(None) };
    static SESSION_SID_PROVIDER: Cell<Option<fn() -> String>> = const { Cell::new(None) };
}

/// Install (or clear) the renderer-event sink. Called by the desktop gateway.
pub fn set_emitter(fn_: Option<Emitter>) {
    *EMITTER.lock().unwrap() = fn_.map(Arc::from);
}

/// Gateway seam: installs the session-side `HERMES_UI_SESSION_ID` reader.
pub fn set_sid_provider(fn_: Option<fn() -> String>) {
    SID_PROVIDER.with(|slot| slot.set(fn_));
}

/// Gateway seam: installs the `HERMES_SESSION_ID` reader for session-scoped
/// events (`message.reaction`, #80678).
pub fn set_session_sid_provider(fn_: Option<fn() -> String>) {
    SESSION_SID_PROVIDER.with(|slot| slot.set(fn_));
}

/// Wire the display-config reader (owned by the config crate when it lands).
pub fn set_display_config_loader(loader: DisplayConfigLoader) {
    *DISPLAY_CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the injected display-config reader (restores unreadable-config behaviour).
pub fn clear_display_config_loader() {
    *DISPLAY_CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// True when running under the desktop app (an emitter is wired).
pub fn available() -> bool {
    EMITTER.lock().unwrap().is_some()
}

/// Events that target a chat session rather than a window/socket.
///
/// PARITY: `_SESSION_SCOPED_EVENTS` (upstream line 29).
pub const SESSION_SCOPED_EVENTS: [&str; 1] = ["message.reaction"];

/// True for session-scoped events (routed by `HERMES_SESSION_ID`).
pub fn is_session_scoped(event: &str) -> bool {
    SESSION_SCOPED_EVENTS.contains(&event)
}

fn ui_sid() -> String {
    SID_PROVIDER.with(|sp| sp.get().map(|g| g()).unwrap_or_default())
}

fn chat_session_sid() -> String {
    SESSION_SID_PROVIDER.with(|sp| sp.get().map(|g| g()).unwrap_or_default())
}

/// Route `event` to the window that owns the current turn.
///
/// Session-scoped events fall back to the window id when no chat-session id
/// is set, so legacy sessions without one still work.
///
/// Returns `false` when no emitter is wired (i.e. not the desktop app).
pub fn emit(event: &str, payload: Value) -> bool {
    let Some(emitter) = EMITTER.lock().unwrap().clone() else {
        return false;
    };
    let sid = if is_session_scoped(event) {
        let sid = chat_session_sid();
        if sid.is_empty() {
            ui_sid()
        } else {
            sid
        }
    } else {
        ui_sid()
    };
    emitter(sid, event.to_string(), payload);
    true
}

/// Read a desktop Appearance switch from `display.<setting>`.
///
/// PARITY: `user_enabled` (upstream lines 38-51). Unreadable config,
/// non-dict `display`, or a missing key answers `default` so a shipped-on
/// feature never vanishes on a transient read error.
pub fn user_enabled(setting: &str, default: bool) -> bool {
    let config = match DISPLAY_CONFIG_LOADER.lock() {
        Ok(guard) => match *guard {
            Some(loader) => {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader)) {
                    Ok(config) => config,
                    Err(_) => return default,
                }
            }
            None => return default,
        },
        Err(poisoned) => match *poisoned.into_inner() {
            Some(loader) => {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader)) {
                    Ok(config) => config,
                    Err(_) => return default,
                }
            }
            None => return default,
        },
    };
    let Some(config) = config else {
        return default;
    };
    let Value::Object(ref map) = config else {
        return default;
    };
    let Some(display) = map.get("display") else {
        return default;
    };
    let Value::Object(ref display) = display else {
        return default;
    };
    let Some(value) = display.get(setting) else {
        return default;
    };
    python_truthy(value)
}

/// Python `bool(value)` truthiness over the JSON shapes a YAML config yields.
fn python_truthy(value: &Value) -> bool {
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
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Emit `event`; `tool_error` text on failure (`fail_prefix` + panic, or
/// `desktop_only` when no emitter), else `result` as JSON.
///
/// PARITY: `emit_or_error` (upstream lines 68-76). The upstream `try` wraps
/// the `emit` call so a raising sink reports `fail_prefix` + exception; the
/// Rust emitter is infallible, so the same path is reproduced for panics via
/// `catch_unwind`, matching the sibling pane/preview tools.
pub fn emit_or_error(
    event: &str,
    payload: Value,
    fail_prefix: &str,
    desktop_only: &str,
    result: Value,
) -> String {
    let outcome =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| emit(event, payload)));
    match outcome {
        Err(panic) => {
            crate::registry::tool_error(format!("{fail_prefix}{}", panic_message(panic)), &[])
        }
        Ok(true) => serde_json::to_string(&result).expect("json"),
        Ok(false) => crate::registry::tool_error(desktop_only, &[]),
    }
}

/// Desktop answers with a JSON object; pass it through, else wrap raw text.
///
/// PARITY: `passthrough_json` (upstream lines 79-84).
pub fn passthrough_json(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(parsed) => serde_json::to_string(&parsed).expect("json"),
        Err(_) => serde_json::to_string(&serde_json::json!({ "text": raw })).expect("json"),
    }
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
