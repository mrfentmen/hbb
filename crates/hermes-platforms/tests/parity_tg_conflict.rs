//! Parity for `tests/gateway/test_telegram_conflict.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a 409-style conflict is a definite failure,
//! not a resend; flood failures are never repeated as the same request; the
//! retry ladder is bounded to one original plus two retries with `1s`/`2s`
//! backoff; a proven-unsent failure is the only class that repeats.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::cell::Cell;
use std::time::Duration;

use hermes_platforms::telegram::telegram_dm_topic_send::{dead_topic_may_reroute, topic_gone};
use hermes_platforms::telegram_media_retry::{
    request_may_have_delivered, same_request_backoff, send_media_retrying,
    unconfirmed_media_result, MediaSendError, SendErrorKind, SAME_REQUEST_ATTEMPTS,
};

#[derive(Debug)]
struct Script {
    outcomes: Vec<Result<i64, MediaSendError>>,
    calls: usize,
}

impl Script {
    fn new(outcomes: Vec<Result<i64, MediaSendError>>) -> Self {
        Self { outcomes, calls: 0 }
    }

    fn next(&mut self) -> Result<i64, MediaSendError> {
        let outcome = self.outcomes.get(self.calls).cloned().unwrap_or_else(|| {
            panic!("send called more than {} times", self.calls + 1);
        });
        self.calls += 1;
        outcome
    }
}

#[test]
fn conflict_failure_is_never_resent() {
    let mut script = Script::new(vec![Err(MediaSendError::new(
        SendErrorKind::Flood,
        "Conflict: terminated by other getUpdates request",
    ))]);
    let error = send_media_retrying(|| script.next(), None::<fn()>, "poll", |_| {}).unwrap_err();
    assert_eq!(script.calls, 1);
    assert_eq!(error.kind, SendErrorKind::Flood);
    assert!(!request_may_have_delivered(&error));
    assert_eq!(unconfirmed_media_result(&error, "poll", false), None);
}

#[test]
fn topic_conflict_error_is_not_a_dead_topic_signal() {
    assert!(topic_gone("123", "thread not found"));
    assert!(!topic_gone(
        "123",
        "Conflict: terminated by other getUpdates request"
    ));
    assert!(!dead_topic_may_reroute(
        "123",
        Some(&serde_json::json!({"telegram_dm_topic_created_for_send": true}))
    ));
}

#[test]
fn bounded_retry_ladder_repeats_only_proven_unsent_requests() {
    let mut script = Script::new(vec![
        Err(MediaSendError::new(
            SendErrorKind::Unsent,
            "httpx.ConnectError: all connection attempts failed",
        )),
        Err(MediaSendError::new(
            SendErrorKind::ServerError,
            "Bad Gateway",
        )),
        Ok(783),
    ]);
    let resets = Cell::new(0);
    let error_or_message = send_media_retrying(
        || script.next(),
        Some(|| resets.set(resets.get() + 1)),
        "native upload",
        |_| {},
    );
    assert_eq!(error_or_message.unwrap(), 783);
    assert_eq!(script.calls, SAME_REQUEST_ATTEMPTS);
    assert_eq!(resets.get(), 2);
    assert_eq!(same_request_backoff(0), Duration::from_secs(1));
    assert_eq!(same_request_backoff(1), Duration::from_secs(2));
    assert_eq!(SAME_REQUEST_ATTEMPTS, 3);
}
