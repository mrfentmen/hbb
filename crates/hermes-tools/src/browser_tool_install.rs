//! Frozen old-updater compatibility surface, ported from
//! `tools/browser_tool_install.py` @ a6d60ed.
//!
//! A pre-PM `hermes update` mid-swap imports this name from the new tree.
//! `agent-browser` is gone, so there is nothing to warm: the call does no work
//! and always reports `false`. This is not a tool and registers no schema.

/// Historical default timeout in seconds (upstream `timeout=60.0`).
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 60.0;

/// Frozen old-updater surface: nothing is warmed; always `false`.
///
/// Rust has no default arguments; pass [`DEFAULT_TIMEOUT_SECONDS`] to mirror
/// `warm_agent_browser_npx_cache()` upstream. `timeout` is accepted for
/// call-site compatibility and intentionally unused: no browser exists to warm.
pub fn warm_agent_browser_npx_cache(_timeout: f64) -> bool {
    false
}
