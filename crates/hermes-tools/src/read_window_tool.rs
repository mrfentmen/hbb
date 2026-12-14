//! Read which OS window sits directly underneath the Hermes desktop window.
//!
//! PARITY: tools/read_window_tool.py @ a6d60ed (47 LOC, ported 1:1).
//!
//! The window list lives with the OS, so this round-trips through the
//! gateway's blocking-prompt bridge like `read_terminal`:
//! `window.read.request` -> the renderer's main process (native window
//! enumeration) -> `window.read.respond`. This module is just schema + a thin
//! dispatcher over the platform-injected callback.
//!
//! The callback is injected per-thread (mirroring the Python agent runner
//! passing `callback=` in dispatch kwargs), the same seam clarify.rs uses.
//! Without a wired callback the tool reports "desktop app only".
//!
//! PORT SEAMS:
//! - Upstream shares `read_pane` with read_terminal/read_preview with an
//!   empty window tuple; there are no window params to coerce here, so the
//!   `not_integers` arm is unreachable by construction.

use std::cell::RefCell;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, ToolHandler, ToolResult};

/// Platform-injected renderer read callback: `callback()` with no args
/// (upstream `read_pane` gets an empty window tuple for this tool).
pub type ReadWindowBelowCallback = dyn Fn() -> String + Send + Sync;

thread_local! {
    static READ_WINDOW_BELOW_CALLBACK: RefCell<Option<Arc<ReadWindowBelowCallback>>> =
        const { RefCell::new(None) };
}

/// Set the platform read callback for this thread (the desktop gateway
/// injects this before dispatch, matching `kwargs["callback"]`).
pub fn set_read_window_below_callback<F>(cb: F)
where
    F: Fn() -> String + Send + Sync + 'static,
{
    READ_WINDOW_BELOW_CALLBACK.with(|slot| *slot.borrow_mut() = Some(Arc::new(cb)));
}

pub fn clear_read_window_below_callback() {
    READ_WINDOW_BELOW_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

/// Best-effort panic message extraction (`str(exc)`-equivalent for
/// callback failures).
fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown error".to_string()
    }
}

/// Return the window underneath the Hermes window as a JSON string.
///
/// `callback` mirrors the upstream `callback=` kwarg; when `None` the tool
/// reports it is desktop-only.
///
/// PARITY: tools/read_window_tool.py `read_window_below_tool` @ a6d60ed.
pub fn read_window_below_tool(callback: Option<Arc<ReadWindowBelowCallback>>) -> String {
    let Some(callback) = callback else {
        return crate::registry::tool_error(
            "read_window_below is only available in the Hermes desktop app.",
            &[],
        );
    };

    let raw = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback())) {
        Ok(raw) => raw,
        Err(panic) => {
            return crate::registry::tool_error(
                format!("Failed to read the window below: {}", panic_message(panic)),
                &[],
            );
        }
    };

    if raw.is_empty() {
        return crate::registry::tool_error(
            "Could not determine the window underneath (the desktop app did not answer, or window enumeration is unavailable on this system).",
            &[],
        );
    }

    // Desktop answers with a JSON object; pass it through, else wrap the
    // raw text.
    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
        return serde_json::to_string(&parsed).expect("json");
    }
    serde_json::to_string(&json!({"text": raw})).expect("json")
}

pub static READ_WINDOW_BELOW_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "read_window_below",
        "description": "Identify the app window behind the Hermes desktop window (what the user is in). JSON: {window: {app, title, bounds, id}, frontmost, platform}. title may be empty when the OS withholds it (noted in `note`); where windows cannot be enumerated at all, {error, platform} says what would fix it — relay that instead of retrying. Metadata only; never captures pixels.",
        "parameters": {
            "type": "object",
            "properties": {}
        }
    })
});

struct ReadWindowBelowHandler;
impl ToolHandler for ReadWindowBelowHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        let _ = args;
        let callback = READ_WINDOW_BELOW_CALLBACK.with(|slot| slot.borrow().clone());
        ToolResult::Text(read_window_below_tool(callback))
    }
}

/// Register the `read_window_below` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: tools/read_window_tool.py module-level `registry.register`
/// @ a6d60ed.
pub fn register_read_window_below() {
    registry()
        .register(
            "read_window_below",
            "desktop_ui",
            READ_WINDOW_BELOW_SCHEMA.clone(),
            Arc::new(ReadWindowBelowHandler),
            None,
            None,
            vec![],
            None,
            Some("🪟".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register read_window_below");
}
