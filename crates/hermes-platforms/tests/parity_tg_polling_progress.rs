//! Parity for `tests/gateway/test_telegram_polling_progress.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: one successful poll generation records
//! progress with a stable delivery key; duplicate updates use the same
//! idempotency key; failed polls enter a bounded dead-letter queue with the
//! reason attached; webhook timestamp freshness accepts boundary skew and
//! rejects replays.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::time::{Duration, SystemTime};

use hermes_platforms::adapter::PlatformError;
use hermes_platforms::security::{
    idempotency_key, verify_webhook_timestamp, DeadLetter, RetryPolicy,
};

#[test]
fn one_poll_generation_records_stable_progress_keys() {
    let key = idempotency_key("telegram", "-100123", 0x0000_0000_0000_2710);
    assert_eq!(key, "telegram:-100123:0000000000002710");
    assert_eq!(key, idempotency_key("telegram", "-100123", 10000));
    assert_ne!(key, idempotency_key("telegram", "-100124", 10000));
}

#[test]
fn failed_polls_are_dead_lettered_with_their_reason() {
    let mut dead = DeadLetter::new();
    dead.push("getUpdates timeout".to_string(), "network error".into());
    dead.push("getUpdates 409".to_string(), "conflict".into());
    assert_eq!(dead.len(), 2);
    let drained = dead.take_all();
    assert_eq!(
        drained,
        vec![
            (
                "getUpdates timeout".to_string(),
                "network error".to_string()
            ),
            ("getUpdates 409".to_string(), "conflict".to_string()),
        ]
    );
    assert!(dead.is_empty());
    assert_eq!(dead.dropped_count(), 0);
}

#[test]
fn dead_letter_bound_is_enforced_with_drop_accounting() {
    let mut dead = DeadLetter::new();
    for i in 0..1001 {
        dead.push(i, "timed out".into());
    }
    assert_eq!(dead.len(), 1000);
    assert_eq!(dead.dropped_count(), 1);
    let drained = dead.take_all();
    assert_eq!(drained[0].0, 1);
    assert_eq!(drained[999].0, 1000);
}

#[test]
fn webhook_timestamp_accepts_boundary_skew_and_rejects_replays() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let tolerance = Duration::from_secs(30);
    assert!(verify_webhook_timestamp(1_700_000_000, tolerance, now).is_ok());
    assert!(verify_webhook_timestamp(1_700_000_030, tolerance, now).is_ok());
    assert!(verify_webhook_timestamp(1_699_999_970, tolerance, now).is_ok());
    assert!(matches!(
        verify_webhook_timestamp(1_699_999_969, tolerance, now),
        Err(PlatformError::InvalidInput(_))
    ));
}

#[test]
fn poll_retry_delay_is_bounded() {
    let policy = RetryPolicy::default();
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(20), Duration::from_secs(60));
}
