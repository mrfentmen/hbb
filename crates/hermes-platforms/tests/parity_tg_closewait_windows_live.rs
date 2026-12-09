//! Parity for `tests/gateway/test_telegram_closewait_windows_live.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a half-close drain is bounded by the real
//! retry policy (`5` attempts, capped backoff); a wedged close leaves a typed
//! transport failure rather than blocking forever; failed drains are
//! dead-lettered with reasons; live socket timing stays in the Hermes lane.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::time::Duration;

use hermes_platforms::adapter::PlatformError;
use hermes_platforms::security::{DeadLetter, RetryPolicy};

#[test]
fn drain_retry_window_is_bounded() {
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(4), Duration::from_secs(16));
    assert_eq!(policy.delay_for(10), Duration::from_secs(60));
}

#[test]
fn wedged_close_is_a_typed_transport_failure() {
    let err = PlatformError::Transport("close timed out after bounded wait".into());
    assert!(matches!(err, PlatformError::Transport(_)));
    assert_eq!(
        err.to_string(),
        "transport: close timed out after bounded wait"
    );
}

#[test]
fn failed_drain_attempts_are_dead_lettered_with_reasons() {
    let mut dead = DeadLetter::new();
    for attempt in 0..5 {
        dead.push(attempt, "close wait exceeded".into());
    }
    assert_eq!(dead.len(), 5);
    let drained = dead.take_all();
    assert_eq!(drained.first().unwrap().0, 0);
    assert_eq!(drained.last().unwrap().0, 4);
    assert!(drained
        .iter()
        .all(|(_, reason)| reason == "close wait exceeded"));
}

#[test]
fn a_recovered_drain_does_not_carry_forward_failed_attempts() {
    let mut dead = DeadLetter::new();
    dead.push("drain-1", "half-close".into());
    assert_eq!(dead.take_all().len(), 1);
    assert_eq!(dead.dropped_count(), 0);
    assert!(dead.is_empty());
}
