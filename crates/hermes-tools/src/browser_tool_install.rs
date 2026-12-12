//! Frozen old-updater compatibility stub.
//!
//! PARITY: `tools/browser_tool_install.py` @ a6d60ed (whole module).
//!
//! The extraction-era home of `warm_agent_browser_npx_cache`: a pre-PM
//! `hermes update` still running mid-swap may import it from the new tree.
//! agent-browser is gone; nothing else belongs here. Upstream returns
//! `False` unconditionally because there is no agent-browser cache to warm,
//! and the timeout argument is accepted and ignored.

/// PARITY: `warm_agent_browser_npx_cache(timeout: float = 60.0) -> bool`.
///
/// Nothing is warmed (there is no agent-browser to warm); always `false`.
pub fn warm_agent_browser_npx_cache(_timeout: f64) -> bool {
    false
}
