// Tier: unit — mirrors tests/agent/test_turn_retry_state.py.

use hermes_agent::turn_retry_state::{TurnRetryState, TURN_RETRY_STATE_FIELDS};

const EXPECTED_FIELDS: [&str; 26] = [
    "codex_auth_retry_attempted",
    "anthropic_auth_retry_attempted",
    "nous_auth_retry_attempted",
    "nous_paid_entitlement_refresh_attempted",
    "welcome_model_switch_attempted",
    "welcome_route_heal_attempted",
    "provider_auth_refresh_attempted",
    "provider_stale_refresh_attempted",
    "vertex_auth_retry_attempted",
    "thinking_sig_retry_attempted",
    "invalid_encrypted_content_retry_visit",
    "native_compaction_reject_retry_attempted",
    "image_shrink_retry_attempted",
    "multimodal_tool_content_retry_attempted",
    "reasoning_mandatory_retry_visit",
    "oauth_1m_beta_retry_attempted",
    "llama_cpp_grammar_retry_attempted",
    "primary_recovery_attempted",
    "has_retried_429",
    "affordable_402_clamp_attempted",
    "auth_failover_attempted",
    "auto_recovery_cycles_used",
    "restart_with_compressed_messages",
    "restart_with_length_continuation",
    "restart_with_rebuilt_messages",
    "restart_with_redirected_messages",
];

#[test]
fn field_set_matches_contract() {
    let declared: std::collections::BTreeSet<&str> = EXPECTED_FIELDS.iter().copied().collect();
    let actual: std::collections::BTreeSet<&str> =
        TURN_RETRY_STATE_FIELDS.iter().copied().collect();
    assert_eq!(actual, declared);
    assert_eq!(TurnRetryState::field_names().count(), 26);
}

#[test]
fn declaration_order_is_preserved() {
    let names: Vec<&str> = TurnRetryState::field_names().collect();
    assert_eq!(names, EXPECTED_FIELDS.to_vec());
}

#[test]
fn guards_are_independently_mutable() {
    let state = TurnRetryState {
        codex_auth_retry_attempted: true,
        restart_with_compressed_messages: true,
        auto_recovery_cycles_used: 3,
        ..TurnRetryState::default()
    };

    assert!(state.codex_auth_retry_attempted);
    assert!(state.restart_with_compressed_messages);
    assert_eq!(state.auto_recovery_cycles_used, 3);
    // Untouched guards stay at their defaults.
    assert!(!state.has_retried_429);
    assert!(!state.anthropic_auth_retry_attempted);
    assert_eq!(state.invalid_encrypted_content_retry_visit, None);
}

#[test]
fn route_visit_guards_are_optional_visit_numbers() {
    let state = TurnRetryState {
        invalid_encrypted_content_retry_visit: Some(4),
        reasoning_mandatory_retry_visit: Some(2),
        ..TurnRetryState::default()
    };

    assert_eq!(state.invalid_encrypted_content_retry_visit, Some(4));
    assert_eq!(state.reasoning_mandatory_retry_visit, Some(2));
    assert_ne!(state, TurnRetryState::default());
}

#[test]
fn every_rename_of_the_retired_contract_is_absent() {
    // b9aa928 fields removed by a6d60ed.
    assert!(!EXPECTED_FIELDS.contains(&"copilot_auth_retry_attempted"));
    assert!(!EXPECTED_FIELDS.contains(&"copilot_stale_cred_retry_attempted"));
    assert!(!EXPECTED_FIELDS.contains(&"invalid_encrypted_content_retry_attempted"));
}
