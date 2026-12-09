//! Parity for `plugins/platforms/telegram/telegram_media_retry.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_media_upload_retry.py`: an upload that provably never
//! left repeats the SAME request with a rewound file, an upload whose receipt was lost is never
//! resent and is reported uncertain, and the retry budget is bounded to three tries.

use std::cell::{Cell, RefCell};
use std::time::Duration;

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
        let index = self.calls;
        self.calls += 1;
        self.outcomes
            .get(index)
            .cloned()
            .unwrap_or_else(|| panic!("send called more than {} times", self.calls))
    }
}

#[test]
fn provably_unsent_upload_is_repeated_with_a_rewound_file() {
    for (kind, reason) in [
        (
            SendErrorKind::Unsent,
            "httpx.ConnectError: all connection attempts failed",
        ),
        (SendErrorKind::ServerError, "Bad Gateway"),
    ] {
        let mut script = Script::new(vec![Err(MediaSendError::new(kind, reason)), Ok(77)]);
        let sleeps = RefCell::new(Vec::new());
        let resets = Cell::new(0);
        let reset = || resets.set(resets.get() + 1);
        let sleep = |delay| sleeps.borrow_mut().push(delay);

        let result = send_media_retrying(|| script.next(), Some(reset), "media upload", sleep);

        assert_eq!(result.unwrap(), 77, "{kind:?}");
        assert_eq!(script.calls, 2, "{kind:?}");
        assert_eq!(resets.get(), 1, "{kind:?}");
        assert_eq!(*sleeps.borrow(), vec![Duration::from_secs(1)], "{kind:?}");
    }
}

#[test]
fn retries_are_bounded_and_a_server_error_stays_a_definite_failure() {
    let mut script = Script::new(vec![
        Err(MediaSendError::new(
            SendErrorKind::ServerError,
            "Bad Gateway"
        ));
        SAME_REQUEST_ATTEMPTS
    ]);
    let sleeps = RefCell::new(Vec::new());
    let resets = Cell::new(0);
    let reset = || resets.set(resets.get() + 1);
    let sleep = |delay| sleeps.borrow_mut().push(delay);

    let error = send_media_retrying(|| script.next(), Some(reset), "media upload", sleep)
        .expect_err("the budget runs out");

    assert_eq!(script.calls, SAME_REQUEST_ATTEMPTS);
    assert_eq!(resets.get(), SAME_REQUEST_ATTEMPTS - 1);
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
    assert!(error.request_error());
    assert!(!request_may_have_delivered(&error));
    assert_eq!(
        unconfirmed_media_result(&error, "media upload", false),
        None
    );
}

#[test]
fn lost_upload_request_is_never_resent_and_is_ambiguous() {
    let reason = "httpx.ReadError: Server disconnected without sending a response.";
    let mut script = Script::new(vec![Err(MediaSendError::new(SendErrorKind::Lost, reason))]);
    let sleeps = RefCell::new(Vec::new());
    let resets = Cell::new(0);
    let reset = || resets.set(resets.get() + 1);
    let sleep = |delay| sleeps.borrow_mut().push(delay);

    let error = send_media_retrying(|| script.next(), Some(reset), "photo chart.png", sleep)
        .expect_err("a lost request stays failed at the transport boundary");

    assert_eq!(script.calls, 1);
    assert_eq!(resets.get(), 0);
    assert!(sleeps.borrow().is_empty());
    assert!(request_may_have_delivered(&error));

    let result = unconfirmed_media_result(&error, "photo chart.png", false).unwrap();
    assert!(result.success);
    assert_eq!(result.error, None);
    assert!(!result.retryable);
    assert_eq!(result.raw_response["ambiguous"].as_bool(), Some(true));
    assert_eq!(result.raw_response["error"].as_str(), Some(reason));
}

#[test]
fn lost_url_media_suppresses_the_notice_and_the_fallback() {
    let mut script = Script::new(vec![Err(MediaSendError::new(
        SendErrorKind::Lost,
        "httpx.ReadError: reset after write",
    ))]);
    let sleeps = RefCell::new(Vec::new());
    let sleep = |delay| sleeps.borrow_mut().push(delay);
    let error = send_media_retrying(|| script.next(), None::<fn()>, "animation.gif", sleep)
        .expect_err("a lost URL send stays failed at the transport boundary");

    assert_eq!(script.calls, 1);
    assert!(sleeps.borrow().is_empty());
    let result = unconfirmed_media_result(&error, "animation.gif", true).unwrap();

    assert!(!result.success);
    assert_eq!(
        result.error.as_deref(),
        Some("httpx.ReadError: reset after write")
    );
    assert!(!result.retryable);
    assert_eq!(
        result.raw_response["delivery_uncertain"].as_bool(),
        Some(true)
    );
    assert_eq!(
        result.raw_response["failure_notice_sent"].as_bool(),
        Some(true)
    );
    assert!(result.raw_response.get("ambiguous").is_none());
}

#[test]
fn local_and_answered_errors_are_not_retried_or_marked_as_delivered() {
    for kind in [
        SendErrorKind::Refused,
        SendErrorKind::Flood,
        SendErrorKind::Local,
    ] {
        let mut script = Script::new(vec![Err(MediaSendError::new(kind, "not retryable"))]);
        let sleeps = RefCell::new(Vec::new());
        let sleep = |delay| sleeps.borrow_mut().push(delay);

        let error = send_media_retrying(|| script.next(), None::<fn()>, "media upload", sleep)
            .expect_err("only unsent and server errors repeat");

        assert_eq!(script.calls, 1, "{kind:?}");
        assert!(sleeps.borrow().is_empty(), "{kind:?}");
        assert!(error.request_error(), "{kind:?}");
        assert!(!request_may_have_delivered(&error), "{kind:?}");
        assert_eq!(
            unconfirmed_media_result(&error, "media upload", false),
            None
        );
    }
}

#[test]
fn a_delivered_first_try_uses_no_retry_or_rewind() {
    let mut script = Script::new(vec![Ok(9)]);
    let sleeps = RefCell::new(Vec::new());
    let resets = Cell::new(0);
    let reset = || resets.set(resets.get() + 1);
    let sleep = |delay| sleeps.borrow_mut().push(delay);

    let result = send_media_retrying(|| script.next(), Some(reset), "media upload", sleep);

    assert_eq!(result.unwrap(), 9);
    assert_eq!(script.calls, 1);
    assert_eq!(resets.get(), 0);
    assert!(sleeps.borrow().is_empty());
}

#[test]
fn backoff_and_budget_match_the_text_lane() {
    assert_eq!(SAME_REQUEST_ATTEMPTS, 3);
    assert_eq!(same_request_backoff(0), Duration::from_secs(1));
    assert_eq!(same_request_backoff(1), Duration::from_secs(2));
    assert_eq!(same_request_backoff(2), Duration::from_secs(4));
}

// Parity for tests/gateway/test_telegram_media_upload_retry.py @ a6d60ed
// (inventory key tests.gateway.test_telegram_media_upload_retry).

#[test]
fn gateway_test_telegram_media_upload_retry_rewinds_an_unsent_upload() {
    for (kind, reason) in [
        (
            SendErrorKind::Unsent,
            "httpx.ConnectError: All connection attempts failed",
        ),
        (SendErrorKind::ServerError, "Bad Gateway"),
    ] {
        let mut script = Script::new(vec![Err(MediaSendError::new(kind, reason)), Ok(77)]);
        let sleeps = RefCell::new(Vec::new());
        let resets = Cell::new(0);
        let reset = || resets.set(resets.get() + 1);
        let sleep = |delay| sleeps.borrow_mut().push(delay);

        let result = send_media_retrying(|| script.next(), Some(reset), "media upload", sleep);

        assert_eq!(result.unwrap(), 77, "{kind:?}");
        assert_eq!(script.calls, 2, "{kind:?}");
        assert_eq!(resets.get(), 1, "{kind:?}");
        assert_eq!(*sleeps.borrow(), vec![Duration::from_secs(1)], "{kind:?}");
    }
}

#[test]
fn gateway_test_telegram_media_upload_retry_budget_is_three_and_not_ambiguous() {
    let reason = "httpx.ConnectError: All connection attempts failed";
    let mut script = Script::new(vec![
        Err(MediaSendError::new(SendErrorKind::Unsent, reason));
        5
    ]);
    let sleeps = RefCell::new(Vec::new());
    let sleep = |delay| sleeps.borrow_mut().push(delay);

    let error = send_media_retrying(|| script.next(), None::<fn()>, "document", sleep)
        .expect_err("every try failed before the request left");

    assert_eq!(script.calls, SAME_REQUEST_ATTEMPTS);
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
    assert_eq!(error.error, reason);
    assert!(!request_may_have_delivered(&error));
    assert_eq!(unconfirmed_media_result(&error, "document", false), None);
}

#[test]
fn gateway_test_telegram_media_upload_retry_lost_request_is_never_resent() {
    let reason = "httpx.ReadError: Server disconnected without sending a response.";
    let mut script = Script::new(vec![Err(MediaSendError::new(SendErrorKind::Lost, reason))]);
    let sleeps = RefCell::new(Vec::new());
    let resets = Cell::new(0);
    let reset = || resets.set(resets.get() + 1);
    let sleep = |delay| sleeps.borrow_mut().push(delay);

    let error = send_media_retrying(|| script.next(), Some(reset), "photo", sleep)
        .expect_err("a lost request stays failed at the transport boundary");

    assert_eq!(script.calls, 1);
    assert_eq!(resets.get(), 0);
    assert!(sleeps.borrow().is_empty());

    let ambiguous = unconfirmed_media_result(&error, "photo", false).unwrap();
    assert!(ambiguous.success);
    assert_eq!(ambiguous.raw_response["ambiguous"].as_bool(), Some(true));
    assert_eq!(ambiguous.raw_response["error"].as_str(), Some(reason));

    let suppressed = unconfirmed_media_result(&error, "animation.gif", true).unwrap();
    assert!(!suppressed.success);
    assert_eq!(
        suppressed.raw_response["delivery_uncertain"].as_bool(),
        Some(true)
    );
    assert_eq!(
        suppressed.raw_response["failure_notice_sent"].as_bool(),
        Some(true)
    );
    assert!(suppressed.raw_response.get("ambiguous").is_none());
}
