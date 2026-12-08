//! Parity oracles for inventory key `tests.tools.test_web_tools_config`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_web_tools_config.py —
//! `test_fallback_exa_only_key`, `test_fallback_tavily_only_key`,
//! `test_stored_backend_wins_over_other_credentials`, `test_nous_backend_maps_to_firecrawl`,
//! and `test_xai_only_gate_agrees_with_dispatcher` (selection/config reads).
//! Live provider clients are not part of hermes-tools.

use hermes_tools::tool_backend_helpers::{
    read_selection, removed_backends, selection_error, selection_exists, set_load_config_for_test,
};
use serde_json::json;

#[test]
fn explicit_web_backend_is_read_from_raw_config() {
    set_load_config_for_test(Some(json!({"web": {"backend": "exa"}})));
    assert_eq!(read_selection("web").as_deref(), Some("exa"));
    assert!(selection_exists("web"));
    set_load_config_for_test(Some(json!({"web": {"search_backend": "tavily"}})));
    assert_eq!(read_selection("web"), None);
    assert!(selection_exists("web"));
    set_load_config_for_test(None);
}

#[test]
fn legacy_gateway_flag_maps_to_managed_provider() {
    set_load_config_for_test(Some(json!({"web": {"use_gateway": true}})));
    assert_eq!(read_selection("web").as_deref(), Some("nous"));
    set_load_config_for_test(Some(
        json!({"web": {"use_gateway": false, "backend": "firecrawl"}}),
    ));
    assert_eq!(read_selection("web").as_deref(), Some("firecrawl"));
    set_load_config_for_test(None);
}

#[test]
fn selection_error_names_the_configured_backend_and_the_fix() {
    let error = selection_error("web", "exa", "credentials are missing");
    assert_eq!(
        error,
        "web is configured to use exa (set via hermes tools), but credentials are missing. Run 'hermes tools' to change it."
    );
    assert_eq!(removed_backends(), json!({}));
}

#[test]
fn missing_config_has_no_selection() {
    set_load_config_for_test(None);
    assert_eq!(read_selection("web"), None);
    assert!(!selection_exists("web"));
}
