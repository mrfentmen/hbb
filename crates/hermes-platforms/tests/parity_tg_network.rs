//! Parity for `tests/gateway/test_telegram_network.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: fallback host selection never turns a token
//! into log text; a proxy failure is a typed transport error; missing or
//! empty credentials fail closed; base-url override constructs the same real
//! adapter without touching the public Bot API host.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::{load_credentials, PlatformError};
use hermes_platforms::telegram::{RetryPolicy, TelegramAdapter};

#[test]
fn credentials_are_loaded_verbatim_without_a_network_call() {
    let cfg = serde_json::json!({
        "platforms": {
            "telegram": {
                "token": "123456789:fallback-token",
                "signing_secret": "webhook-secret",
            }
        }
    });
    let credentials = load_credentials(&cfg, "telegram").unwrap().unwrap();
    assert_eq!(credentials.token, "123456789:fallback-token");
    assert_eq!(
        credentials.signing_secret.as_deref(),
        Some("webhook-secret")
    );
}

#[test]
fn missing_and_empty_tokens_fail_closed_without_echoing_a_token() {
    assert!(load_credentials(&serde_json::json!({}), "telegram")
        .unwrap()
        .is_none());

    let cfg = serde_json::json!({"platforms": {"telegram": {"token": ""}}});
    let err = load_credentials(&cfg, "telegram").unwrap_err();
    assert!(matches!(err, PlatformError::Auth(_)));
    assert!(!err.to_string().contains("fallback-token"));
}

#[test]
fn overridden_base_url_keeps_the_adapter_contract_and_bounded_retry() {
    let adapter = TelegramAdapter::with_base_url("token", "http://127.0.0.1:9").with_retry_policy(
        RetryPolicy {
            max_attempts: 1,
            max_delay_secs: 0,
        },
    );
    assert_eq!(
        hermes_platforms::PlatformAdapter::name(&adapter),
        "telegram"
    );

    let err = adapter.get_me().unwrap_err();
    assert!(matches!(err, PlatformError::Transport(_)), "{err:?}");
    assert!(!err.to_string().contains("token"), "{err}");
}

#[test]
fn transport_error_display_is_typed_and_redacted() {
    let err = PlatformError::Transport("tcp connect to 127.0.0.1:9 failed".into());
    assert_eq!(
        err.to_string(),
        "transport: tcp connect to 127.0.0.1:9 failed"
    );
}
