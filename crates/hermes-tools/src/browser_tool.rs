//! Frozen old-updater compatibility stub.
//!
//! PARITY: `tools/browser_tool.py` @ a6d60ed (whole module).
//!
//! Sibling of `browser_tool_install`: the built-in browser_* tools and
//! agent-browser are gone. A pre-PM `hermes update` still running mid-swap
//! imports this module and `warm_agent_browser_npx_cache` from the new tree.
//! Upstream returns `False` unconditionally and accepts and ignores the
//! timeout.

/// PARITY: `warm_agent_browser_npx_cache(timeout: float = 60.0) -> bool`.
///
/// Nothing is warmed (there is no agent-browser to warm); always `false`.
pub fn warm_agent_browser_npx_cache(_timeout: f64) -> bool {
    false
}
