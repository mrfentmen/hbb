//! Browser tool surface (O27 task 73) — schema constructor only.
//!
//! Why hidden (tasks 73, 76, 80): there is NO browser backend in this repo
//! (no driver, no CDP, no managed browser). Per RULES.md no-mock rule, a
//! tool without a real backend must not execute, so:
//!
//! - [`browser_schema`] exists purely as data for future wiring; no code path
//!   registers it into any registry (task 75).
//! - [`Browser::execute`] always returns [`BrowserError::Unavailable`]
//!   (task 79): a typed failure, never a fake success.
//! - The browser row of the permission matrix lives in
//!   [`crate::web::LATER_TOOL_PERMISSIONS`]: network tool, unavailable.
//!
//! Enablement condition (when this stops being hidden): a real browser
//! backend lands, a `register_browser` path is added, and this doc is
//! updated to say so. Until then the tool stays out of every registry.

use serde_json::{json, Value};

/// Browser failures. The only producible variant today is [`Self::Unavailable`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BrowserError {
    /// No browser backend exists; carries the reason, never page content.
    #[error("browser unavailable: {0}")]
    Unavailable(String),
}

/// Browser tool handle. Data-free: every call fails typed until a real
/// backend exists (task 73: do not fake a browser).
pub struct Browser;

impl Browser {
    /// Attempt a browser action. Always [`BrowserError::Unavailable`];
    /// `_action` is accepted only so the future call shape is visible.
    pub fn execute(_action: &str) -> Result<String, BrowserError> {
        Err(BrowserError::Unavailable(
            "no browser backend exists; refusing to fake one".to_string(),
        ))
    }
}

/// OpenAI function-calling schema for `browser` (task 73).
///
/// Constructor only: no code path registers this into any registry
/// (task 75).
pub fn browser_schema() -> Value {
    json!({
        "name": "browser",
        "description": "Drive a real browser (no backend exists yet; never registered).",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "description": "Browser action to perform once a backend exists."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }
    })
}
