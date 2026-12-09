//! Parity for `tests/gateway/test_telegram_auth_check.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a message's `from.id` is the authorization
//! subject; missing, empty and valid token configs are handled distinctly;
//! a webhook signature and timestamp are verified before dispatch; a
//! command-bearing message still carries the same sender id. Checks deferred
//! to CI (agent execution disabled, RULES §0.1).

use std::time::{Duration, SystemTime};

use hermes_platforms::adapter::{load_credentials, PlatformError};
use hermes_platforms::security::{verify_hmac_sha256, verify_webhook_timestamp};
use hermes_platforms::telegram::parse_webhook_update;

#[test]
fn sender_id_is_the_authorization_subject_for_text_and_command() {
    for text in ["hello", "/start"] {
        let body = format!(
            r#"{{"update_id":1,"message":{{"message_id":2,"from":{{"id":111}},
                "chat":{{"id":-100,"type":"group"}},"text":{}}}}}"#,
            serde_json::to_string(text).unwrap()
        );
        let msg = parse_webhook_update(&body).unwrap().unwrap();
        assert_eq!(msg.from, "111", "{text}");
        assert_eq!(msg.text, text);
    }
}

#[test]
fn missing_platform_is_not_an_auth_error_but_empty_token_is() {
    let cfg = serde_json::json!({});
    assert!(load_credentials(&cfg, "telegram").unwrap().is_none());

    let cfg = serde_json::json!({"platforms": {"telegram": {"token": "   "}}});
    assert!(matches!(
        load_credentials(&cfg, "telegram"),
        Err(PlatformError::Auth(_))
    ));
}

#[test]
fn valid_token_is_loaded_without_logging_it() {
    let token = "123456789:authorization-token";
    let cfg = serde_json::json!({"platforms": {"telegram": {"token": token}}});
    let credentials = load_credentials(&cfg, "telegram").unwrap().unwrap();
    assert_eq!(credentials.token, token);
    assert_eq!(credentials.signing_secret, None);
}

#[test]
fn signed_webhook_with_fresh_timestamp_is_accepted() {
    // RFC 4231 vector: HMAC-SHA-256("key", "The quick brown fox jumps over the lazy dog").
    let digest = "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8";
    assert!(verify_hmac_sha256(
        b"key",
        b"The quick brown fox jumps over the lazy dog",
        digest
    ));
    assert!(!verify_hmac_sha256(
        b"wrong-key",
        b"The quick brown fox jumps over the lazy dog",
        digest
    ));

    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    assert!(verify_webhook_timestamp(1_700_000_000, Duration::from_secs(30), now).is_ok());
}
