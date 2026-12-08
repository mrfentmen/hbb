//! Parity tests for `tools/browser_tool_install.py` @ a6d60ed.
//!
//! Upstream tests (`tests/browser/test_browser_pm.py` and
//! `tests/hermes_cli/test_old_updater_shims.py`) pin the frozen warmer as
//! inert: no subprocess, no PM work, `false` for both the default timeout
//! and an explicit one. `tests/compat/old_updater_surface.json` must keep the
//! module and symbol; registering either as a tool would add new surface.

use hermes_tools::browser_tool_install::{warm_agent_browser_npx_cache, DEFAULT_TIMEOUT_SECONDS};
use hermes_tools::registry::registry;

#[test]
fn historical_warmer_is_inert_for_default_and_explicit_timeouts() {
    assert_eq!(DEFAULT_TIMEOUT_SECONDS, 60.0);
    assert!(!warm_agent_browser_npx_cache(DEFAULT_TIMEOUT_SECONDS));
    assert!(!warm_agent_browser_npx_cache(0.1));
    assert!(!warm_agent_browser_npx_cache(0.0));
    assert!(!warm_agent_browser_npx_cache(-1.0));
}

#[test]
fn frozen_surface_adds_no_tool_or_schema() {
    let before = registry().get_all_tool_names();
    assert!(!warm_agent_browser_npx_cache(0.1));
    assert_eq!(registry().get_all_tool_names(), before);
    assert!(registry().get_entry("browser_tool_install").is_none());
    assert!(registry().get_entry("warm_agent_browser_npx_cache").is_none());
}
