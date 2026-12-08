//! Rust parity tests for `acp_adapter.modes` @ a6d60ed and the effort picker
//! pinned by `tests/acp_adapter/test_gateway_config_options.py`.
//!
//! // PARITY: acp_adapter/modes.py @ a6d60ed
//! // PARITY: acp_adapter/gateway_session_meta.py @ a6d60ed (config_options)
//! // PARITY: tests/acp_adapter/test_gateway_config_options.py @ a6d60ed

use hermes_acp::modes::{
    edit_approval_policy_to_mode, effort_picker, mode_to_edit_approval_policy,
    DEFAULT_EDIT_APPROVAL_POLICY, DEFAULT_MODE, EDIT_APPROVAL_POLICY_CONFIG_ID, MODES,
};

// TIER: contract — upstream's default mode reads back as the ask policy, and
// that policy maps back to the default mode; the mode table is verbatim.
#[test]
fn parity_default_mode_maps_to_ask() {
    assert_eq!(mode_to_edit_approval_policy(DEFAULT_MODE), Some("ask"));
    assert_eq!(DEFAULT_EDIT_APPROVAL_POLICY, "ask");
    assert_eq!(EDIT_APPROVAL_POLICY_CONFIG_ID, "edit_approval_policy");
    assert_eq!(edit_approval_policy_to_mode("ask"), DEFAULT_MODE);
    assert_eq!(edit_approval_policy_to_mode("unknown"), DEFAULT_MODE);
    let (effort, _choices) = effort_picker(Some("high"));
    assert_eq!(effort, "high");
    assert_eq!(
        MODES
            .iter()
            .map(|m| (m.id, m.edit_approval_policy))
            .collect::<Vec<_>>(),
        vec![
            ("default", "ask"),
            ("accept_edits", "workspace_session"),
            ("dont_ask", "session"),
        ]
    );
    assert_eq!(MODES[0].name, "Default");
    assert_eq!(MODES[0].description, "Ask before edits.");
}

// TIER: contract — `test_the_effort_picker_offers_default_only_while_no_level_is_set`.
// A set level must read back as itself and hide the reset; an unset level
// reads as `default` and offers it first.
#[test]
fn parity_effort_picker_offers_default_only_while_no_level_is_set() {
    let (current, choices) = effort_picker(Some("medium"));
    assert_eq!(current, "medium");
    assert!(!choices.contains(&"default"));

    let (current, choices) = effort_picker(Some(""));
    assert_eq!(current, "default");
    assert_eq!(choices[0], "default");
    assert_eq!(
        choices[1..],
        ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",]
    );
}
