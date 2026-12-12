//! Parity oracles for the frozen `tools/browser_tool_install` compat stub
//! (`tools/browser_tool_install.py` @ a6d60ed, whole module).

use hermes_tools::browser_tool_install::warm_agent_browser_npx_cache;

#[test]
fn default_timeout_returns_false() {
    // Upstream default is `timeout=60.0`; the result is always False.
    assert!(!warm_agent_browser_npx_cache(60.0));
}

#[test]
fn any_timeout_returns_false() {
    // The timeout is accepted and ignored — nothing is warmed.
    for timeout in [0.0, 1.5, 600.0, f64::INFINITY] {
        assert!(!warm_agent_browser_npx_cache(timeout));
    }
}
