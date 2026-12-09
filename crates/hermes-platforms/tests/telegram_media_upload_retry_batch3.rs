//! Row `tests.gateway.test_telegram_media_upload_retry` (inventory batch 3).
//!
//! Exact cases from `tests/gateway/test_telegram_media_upload_retry.py` @ `a6d60ed`:
//! a connect failure or Telegram's own 5xx JSON repeats the same request with a
//! rewound upload, a lost request is never resent and is reported ambiguous,
//! and a URL send that may have landed suppresses the failure notice.
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::cell::{Cell, RefCell};
use std::time::Duration;

use hermes_platforms::telegram_media_retry::{
    request_may_have_delivered, same_request_backoff, send_media_retrying,
    unconfirmed_media_result, MediaSendError, SendErrorKind, SAME_REQUEST_ATTEMPTS,
};

fn error(kind: SendErrorKind) -> MediaSendError {
    let text = match kind {
        SendErrorKind::Unsent => "httpx.ConnectError: All connection attempts failed",
        SendErrorKind::ServerError => "Bad Gateway",
        SendErrorKind::Lost => "httpx.ReadError: Server disconnected without sending a response.",
        SendErrorKind::Refused => "Bad Request: message can't be edited",
        SendErrorKind::Flood => "Flood control exceeded",
        SendErrorKind::Local => "Permission denied",
    };
    MediaSendError::new(kind, text)
}

#[test]
fn connect_failure_is_repeated_as_the_same_rewound_upload() {
    let attempts = Cell::new(0);
    let rewinds = Cell::new(0);
    let sleeps = RefCell::new(Vec::new());
    let result = send_media_retrying(
        || {
            let n = attempts.get();
            attempts.set(n + 1);
            if n == 0 {
                Err(error(SendErrorKind::Unsent))
            } else {
                Ok(77i64)
            }
        },
        Some(|| rewinds.set(rewinds.get() + 1)),
        "document",
        |d| sleeps.borrow_mut().push(d),
    );
    assert_eq!(result.unwrap(), 77);
    assert_eq!(attempts.get(), 2);
    assert_eq!(rewinds.get(), 1);
    assert_eq!(*sleeps.borrow(), vec![Duration::from_secs(1)]);
}

#[test]
fn telegram_5xx_json_is_repeated_too() {
    let attempts = Cell::new(0);
    let rewinds = Cell::new(0);
    let sleeps = RefCell::new(Vec::new());
    let result = send_media_retrying(
        || {
            let n = attempts.get();
            attempts.set(n + 1);
            if n < 2 {
                Err(error(SendErrorKind::ServerError))
            } else {
                Ok("posted")
            }
        },
        Some(|| rewinds.set(rewinds.get() + 1)),
        "document",
        |d| sleeps.borrow_mut().push(d),
    );
    assert_eq!(result.unwrap(), "posted");
    assert_eq!(attempts.get(), 3);
    assert_eq!(rewinds.get(), 2);
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
}

#[test]
fn a_persistent_5xx_spends_the_budget_and_stays_a_definite_failure() {
    let attempts = Cell::new(0);
    let rewinds = Cell::new(0);
    let sleeps = RefCell::new(Vec::new());
    let result = send_media_retrying::<(), _, _, _>(
        || {
            attempts.set(attempts.get() + 1);
            Err(error(SendErrorKind::ServerError))
        },
        Some(|| rewinds.set(rewinds.get() + 1)),
        "document",
        |d| sleeps.borrow_mut().push(d),
    );
    let err = result.unwrap_err();
    assert_eq!(attempts.get(), SAME_REQUEST_ATTEMPTS);
    assert_eq!(attempts.get(), 3);
    assert_eq!(rewinds.get(), 2);
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
    assert!(err.request_error());
    assert!(!request_may_have_delivered(&err)); // Telegram answered: nothing was posted
    assert!(unconfirmed_media_result(&err, "document", false).is_none());
}

#[test]
fn a_lost_upload_is_never_resent_and_is_reported_ambiguous() {
    let attempts = Cell::new(0);
    let rewinds = Cell::new(0);
    let sleeps = RefCell::new(Vec::new());
    let result = send_media_retrying::<(), _, _, _>(
        || {
            attempts.set(attempts.get() + 1);
            Err(error(SendErrorKind::Lost))
        },
        Some(|| rewinds.set(rewinds.get() + 1)),
        "document",
        |d| sleeps.borrow_mut().push(d),
    );
    let err = result.unwrap_err();
    assert_eq!(attempts.get(), 1);
    assert_eq!(rewinds.get(), 0);
    assert!(sleeps.borrow().is_empty());
    assert!(request_may_have_delivered(&err));
    let result = unconfirmed_media_result(&err, "document", false).unwrap();
    assert!(result.success);
    assert!(!result.retryable);
    assert_eq!(result.raw_response["ambiguous"], serde_json::json!(true));
}

#[test]
fn a_lost_url_send_suppresses_the_failure_notice() {
    let err = send_media_retrying::<(), _, _, _>(
        || Err(error(SendErrorKind::Lost)),
        None::<fn()>,
        "animation",
        |_| {},
    )
    .unwrap_err();
    let result = unconfirmed_media_result(&err, "animation", true).unwrap();
    assert!(!result.success);
    assert!(!result.retryable);
    assert_eq!(
        result.raw_response["delivery_uncertain"],
        serde_json::json!(true)
    );
    assert_eq!(
        result.raw_response["failure_notice_sent"],
        serde_json::json!(true)
    );
}

#[test]
fn refused_flood_and_local_errors_are_not_retried_or_reported_ambiguous() {
    for kind in [
        SendErrorKind::Refused,
        SendErrorKind::Flood,
        SendErrorKind::Local,
    ] {
        let attempts = Cell::new(0);
        let result = send_media_retrying::<(), _, _, _>(
            || {
                attempts.set(attempts.get() + 1);
                Err(error(kind))
            },
            None::<fn()>,
            "document",
            |_| {},
        );
        let err = result.unwrap_err();
        assert_eq!(attempts.get(), 1);
        assert!(!err.kind.retryable_same_request());
        assert!(!request_may_have_delivered(&err));
        assert!(unconfirmed_media_result(&err, "document", false).is_none());
    }
}

#[test]
fn backoff_is_one_then_two_seconds() {
    assert_eq!(same_request_backoff(0), Duration::from_secs(1));
    assert_eq!(same_request_backoff(1), Duration::from_secs(2));
    assert_eq!(SAME_REQUEST_ATTEMPTS, 3);
}
