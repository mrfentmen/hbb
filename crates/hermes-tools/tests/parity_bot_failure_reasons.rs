//! Parity oracles for `bots/failure_reasons.py` @ a6d60ed (via the
//! `tools/bot_failure_reasons.py` shim).
//! Mirrors `tests/bots/test_bot_failure_reasons.py`: the closed vocabulary,
//! the ordered classifier (incl. auth-beats-quota), the live-turn fixtures,
//! and the auto-retryable set. Adds oracles for `turn_failure_text`,
//! `result_retry_action`, `delivery_failure_reason`, and `retry_action` from
//! the module docstrings and source.

use hermes_tools::bot_failure_reasons::{
    self, AgentTurnResult, AGENT_BLOCKED, ALL_REASONS, AUTO_RETRYABLE, CANCELLED, CONTEXT_OVERFLOW,
    DELIVERY_TIMEOUT, HELD_NOT_SENT, MISSING_CONFIG, MODEL_UNAVAILABLE, PROVIDER_AUTH_OR_ACCESS,
    PROVIDER_QUOTA_LIMIT, PROVIDER_RATE_LIMIT, PROVIDER_SERVER_ERROR, QUEUED_EXPIRED,
    RETRY_COMPRESS_THEN_RESUME, RETRY_NONE, RETRY_RESUME, RUNTIME_OFFLINE, TARGET_BUSY,
    TARGET_SCOPE_UNRESOLVED, UNKNOWN,
};

const FIXTURE_ANTHROPIC_401: &str = "Error code: 401 - {'type': 'error', 'error': {'type': 'authentication_error', 'message': 'Your API key is invalid, blocked or out of funds...'}}";
const FIXTURE_NO_PROVIDER: &str = "agent init failed: No LLM provider configured. Run `hermes model` to select a provider, or run `hermes setup` for first-time configuration.";
const FIXTURE_NO_TOKEN: &str =
    "agent init failed: No access token found for Nous Portal login.";
const FIXTURE_TARGET_SCOPE: &str = "Hermes could not read this profile's API key (an internal profile-scoping bug on the multiplexed gateway, not your configuration). Run `hermes gateway restart`; if it keeps happening, report it with `hermes debug share`.";
const FIXTURE_TARGET_SCOPE_DETAILED: &str = "served_profile_child_env(inherit_credentials=True) called with no target home and no profile secret scope bound while multiplexing is on; the child would inherit the launch profile's credentials. Bind the profile scope (or pass target_home) at the spawn site.";

#[test]
fn closed_vocabulary_has_fourteen_reasons() {
    assert_eq!(ALL_REASONS.len(), 14);
    for reason in [
        RUNTIME_OFFLINE,
        QUEUED_EXPIRED,
        DELIVERY_TIMEOUT,
        AGENT_BLOCKED,
        CANCELLED,
        PROVIDER_AUTH_OR_ACCESS,
        PROVIDER_QUOTA_LIMIT,
        PROVIDER_RATE_LIMIT,
        PROVIDER_SERVER_ERROR,
        CONTEXT_OVERFLOW,
        MISSING_CONFIG,
        MODEL_UNAVAILABLE,
        TARGET_SCOPE_UNRESOLVED,
        UNKNOWN,
    ] {
        assert!(bot_failure_reasons::is_known_reason(reason), "{reason}");
    }
    assert!(!bot_failure_reasons::is_known_reason(HELD_NOT_SENT));
    assert!(!bot_failure_reasons::is_known_reason(TARGET_BUSY));
    assert!(!bot_failure_reasons::is_known_reason(""));
}

#[test]
fn auto_retryable_set_matches_upstream() {
    assert_eq!(
        AUTO_RETRYABLE,
        &[RUNTIME_OFFLINE, DELIVERY_TIMEOUT, PROVIDER_RATE_LIMIT, PROVIDER_SERVER_ERROR]
    );
}

#[test]
fn retry_action_follows_policy() {
    assert_eq!(bot_failure_reasons::retry_action(RUNTIME_OFFLINE), RETRY_RESUME);
    assert_eq!(bot_failure_reasons::retry_action(DELIVERY_TIMEOUT), RETRY_RESUME);
    assert_eq!(
        bot_failure_reasons::retry_action(PROVIDER_RATE_LIMIT),
        RETRY_RESUME
    );
    assert_eq!(
        bot_failure_reasons::retry_action(PROVIDER_SERVER_ERROR),
        RETRY_RESUME
    );
    assert_eq!(
        bot_failure_reasons::retry_action(CONTEXT_OVERFLOW),
        RETRY_COMPRESS_THEN_RESUME
    );
    assert_eq!(
        bot_failure_reasons::retry_action(PROVIDER_AUTH_OR_ACCESS),
        RETRY_NONE
    );
    assert_eq!(
        bot_failure_reasons::retry_action(PROVIDER_QUOTA_LIMIT),
        RETRY_NONE
    );
    assert_eq!(bot_failure_reasons::retry_action(MISSING_CONFIG), RETRY_NONE);
    assert_eq!(bot_failure_reasons::retry_action(UNKNOWN), RETRY_NONE);
}

#[test]
fn classify_agent_error_rules() {
    for (text, code) in [
        ("Error code: 403 - forbidden", PROVIDER_AUTH_OR_ACCESS),
        ("Invalid API key provided", PROVIDER_AUTH_OR_ACCESS),
        ("Error code: 402 - payment required", PROVIDER_QUOTA_LIMIT),
        ("insufficient balance, top up your account", PROVIDER_QUOTA_LIMIT),
        ("You exceeded your current quota", PROVIDER_QUOTA_LIMIT),
        ("Error code: 429 - Too Many Requests", PROVIDER_RATE_LIMIT),
        ("Rate limit reached for gpt-4o", PROVIDER_RATE_LIMIT),
        ("Error code: 500 - internal server error", PROVIDER_SERVER_ERROR),
        (
            "Error code: 529 - overloaded_error: Overloaded",
            PROVIDER_SERVER_ERROR,
        ),
        (
            "This model's maximum context length is 128000 tokens",
            CONTEXT_OVERFLOW,
        ),
        ("context_overflow: prompt too large", CONTEXT_OVERFLOW),
        (
            "missing config: no provider block in config.yaml",
            MISSING_CONFIG,
        ),
        ("model 'gpt-9' not found", MODEL_UNAVAILABLE),
        ("The model `foo-bar` does not exist", MODEL_UNAVAILABLE),
        ("model_not_found", MODEL_UNAVAILABLE),
        ("status: 401 unauthorized", PROVIDER_AUTH_OR_ACCESS),
        ("upstream server error", PROVIDER_SERVER_ERROR),
        (FIXTURE_TARGET_SCOPE, TARGET_SCOPE_UNRESOLVED),
        (FIXTURE_TARGET_SCOPE_DETAILED, TARGET_SCOPE_UNRESOLVED),
        // Bare numbers without a status-code context must not classify.
        ("gate check failed: error at line 502 of module", UNKNOWN),
        ("took 429 ms to fail", UNKNOWN),
        ("something inexplicable happened", UNKNOWN),
        ("", UNKNOWN),
    ] {
        assert_eq!(
            bot_failure_reasons::classify_agent_error(Some(text)),
            code,
            "{text}"
        );
    }
    assert_eq!(bot_failure_reasons::classify_agent_error(None), UNKNOWN);
    assert_eq!(bot_failure_reasons::classify_agent_error(Some("   ")), UNKNOWN);
}

#[test]
fn fixture_anthropic_401_auth_beats_quota() {
    assert!(FIXTURE_ANTHROPIC_401.contains("out of funds"));
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some(FIXTURE_ANTHROPIC_401)),
        PROVIDER_AUTH_OR_ACCESS
    );
}

#[test]
fn precedence_authentication_error_type_alone_beats_quota_words() {
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some(
            "authentication_error: account is out of funds"
        )),
        PROVIDER_AUTH_OR_ACCESS
    );
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some("account is out of funds")),
        PROVIDER_QUOTA_LIMIT
    );
}

#[test]
fn fixture_no_provider_configured_is_missing_config() {
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some(FIXTURE_NO_PROVIDER)),
        MISSING_CONFIG
    );
}

#[test]
fn fixture_no_access_token_is_missing_config() {
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some(FIXTURE_NO_TOKEN)),
        MISSING_CONFIG
    );
}

#[test]
fn unscoped_secret_sentence_maps_to_target_scope() {
    let text = "Hermes could not read this profile's OPENROUTER_API_KEY (an internal profile-scoping bug on the multiplexed gateway, not your configuration). Run `hermes gateway restart`; if it keeps happening, report it with `hermes debug share`.";
    assert_eq!(
        bot_failure_reasons::classify_agent_error(Some(text)),
        TARGET_SCOPE_UNRESOLVED
    );
}

#[test]
fn turn_failure_text_joins_stripped_streams_in_order() {
    assert_eq!(
        bot_failure_reasons::turn_failure_text(Some("provider prose"), Some("session_id: abc")),
        "provider prose\nsession_id: abc"
    );
    assert_eq!(
        bot_failure_reasons::turn_failure_text(Some("  padded  "), Some("   ")),
        "padded"
    );
    assert_eq!(bot_failure_reasons::turn_failure_text(None, None), "");
    assert_eq!(bot_failure_reasons::turn_failure_text(Some(""), Some("")), "");
}

#[test]
fn result_retry_action_never_reruns_success() {
    assert_eq!(bot_failure_reasons::result_retry_action(None), RETRY_NONE);
    let ok_mentioning_429 = AgentTurnResult {
        failed: false,
        error: Some("Error code: 429 - Too Many Requests".to_string()),
        failure_reason: None,
    };
    assert_eq!(
        bot_failure_reasons::result_retry_action(Some(&ok_mentioning_429)),
        RETRY_NONE
    );
    let failed = AgentTurnResult {
        failed: true,
        error: Some("Error code: 429 - Too Many Requests".to_string()),
        failure_reason: None,
    };
    assert_eq!(
        bot_failure_reasons::result_retry_action(Some(&failed)),
        RETRY_RESUME
    );
    let overflow = AgentTurnResult {
        failed: true,
        error: Some("prompt too large for the model's maximum context length".to_string()),
        failure_reason: Some("context_overflow: prompt too large".to_string()),
    };
    assert_eq!(
        bot_failure_reasons::result_retry_action(Some(&overflow)),
        RETRY_COMPRESS_THEN_RESUME
    );
    let auth = AgentTurnResult {
        failed: true,
        error: Some(FIXTURE_ANTHROPIC_401.to_string()),
        failure_reason: None,
    };
    assert_eq!(
        bot_failure_reasons::result_retry_action(Some(&auth)),
        RETRY_NONE
    );
}

#[test]
fn delivery_failure_reason_trusts_only_closed_codes() {
    assert_eq!(
        bot_failure_reasons::delivery_failure_reason(Some(TARGET_BUSY), "boom"),
        TARGET_BUSY
    );
    assert_eq!(
        bot_failure_reasons::delivery_failure_reason(Some(DELIVERY_TIMEOUT), "boom"),
        DELIVERY_TIMEOUT
    );
    // Free-text stdlib `reason` attributes fall through to the classifier.
    assert_eq!(
        bot_failure_reasons::delivery_failure_reason(
            Some("certificate verify failed"),
            "certificate verify failed"
        ),
        UNKNOWN
    );
    assert_eq!(
        bot_failure_reasons::delivery_failure_reason(None, "Error code: 429 - slow down"),
        PROVIDER_RATE_LIMIT
    );
}
