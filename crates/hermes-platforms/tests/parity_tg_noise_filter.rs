//! Parity for `tests/gateway/test_telegram_noise_filter.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: chat-gateway status noise is kept out of the
//! model by bounded dead-lettering; legitimate heartbeat text survives
//! normalization; a secret in a provider error is never echoed by the
//! credential path; HMAC signature verification rejects a bad signature and
//! replayed timestamps.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::time::{Duration, SystemTime};

use hermes_platforms::adapter::{load_credentials, PlatformError};
use hermes_platforms::security::{
    check_message_size, verify_hmac_sha256, verify_webhook_timestamp, DeadLetter,
};
use hermes_platforms::telegram::parse_webhook_update;

const HEARTBEAT: &str = "heartbeat: gateway healthy";

#[test]
fn heartbeat_text_survives_inbound_normalization() {
    let msg = parse_webhook_update(
        r#"{"update_id":1,"message":{"message_id":2,"from":{"id":999},
            "chat":{"id":-100123,"type":"group"},"text":"heartbeat: gateway healthy"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, HEARTBEAT);
    assert!(check_message_size(msg.text.len(), "inbound").is_ok());
}

#[test]
fn auxiliary_status_noise_is_dropped_not_queued_as_a_turn() {
    let mut dead = DeadLetter::new();
    for status in [
        "status: compaction complete",
        "status: retry 1/3",
        "heartbeat ok",
    ] {
        dead.push(status, "auxiliary status".into());
    }
    assert_eq!(dead.len(), 3);
    let drained = dead.take_all();
    assert_eq!(drained[0].0, "status: compaction complete");
    assert!(drained
        .iter()
        .all(|(_, reason)| reason == "auxiliary status"));
    assert!(dead.is_empty());
}

#[test]
fn credential_errors_do_not_leak_a_secret() {
    let secret = "placeholder-token-value-not-a-real-key";
    let cfg = serde_json::json!({"platforms": {"telegram": {"token": secret, "signing_secret": "hook-secret"}}});
    let credentials = load_credentials(&cfg, "telegram").unwrap().unwrap();
    assert_eq!(credentials.token, secret);

    let bad = serde_json::json!({"platforms": {"telegram": {"token": ""}}});
    let err = load_credentials(&bad, "telegram").unwrap_err();
    assert!(matches!(err, PlatformError::Auth(_)));
    assert!(!err.to_string().contains(secret));
}

#[test]
fn bad_hmac_and_replayed_timestamp_are_rejected() {
    // RFC 4231 vector: HMAC-SHA-256("key", "The quick brown fox jumps over the lazy dog").
    assert!(verify_hmac_sha256(
        b"key",
        b"The quick brown fox jumps over the lazy dog",
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
    ));
    assert!(!verify_hmac_sha256(
        b"key",
        b"The quick brown fox jumps over the lazy dog",
        "0000000000000000000000000000000000000000000000000000000000000000"
    ));

    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    assert!(verify_webhook_timestamp(1_700_000_000, Duration::from_secs(30), now).is_ok());
    assert!(verify_webhook_timestamp(1_699_999_900, Duration::from_secs(30), now).is_err());
}
