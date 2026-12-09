//! Parity for `tests/gateway/test_telegram_media_flood.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a flood-refused upload is never retried as
//! the same request; a deferred upload does not fall back to text when the
//! request may already have delivered; a proven-unsent upload repeats with a
//! rewound file; an oversized media payload is rejected at the real cap.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::cell::Cell;
use std::time::Duration;

use hermes_platforms::adapter::PlatformError;
use hermes_platforms::security::{check_message_size, MAX_OUTBOUND_MESSAGE_BYTES};
use hermes_platforms::telegram_media_retry::{
    request_may_have_delivered, send_media_retrying, unconfirmed_media_result, MediaSendError,
    SendErrorKind, SAME_REQUEST_ATTEMPTS,
};

#[test]
fn flood_refused_upload_is_never_resent() {
    let mut calls = 0;
    let error = send_media_retrying(
        || {
            calls += 1;
            Err::<i64, _>(MediaSendError::new(
                SendErrorKind::Flood,
                "Flood control exceeded: 429",
            ))
        },
        None::<fn()>,
        "native document",
        |_| panic!("flood must not sleep"),
    )
    .unwrap_err();

    assert_eq!(calls, 1);
    assert!(!request_may_have_delivered(&error));
    assert_eq!(
        unconfirmed_media_result(&error, "native document", false),
        None
    );
}

#[test]
fn lost_upload_is_not_resent_and_reports_ambiguous_delivery() {
    let mut calls = 0;
    let error = send_media_retrying(
        || {
            calls += 1;
            Err::<i64, _>(MediaSendError::new(
                SendErrorKind::Lost,
                "httpx.ReadError: Server disconnected without sending a response.",
            ))
        },
        None::<fn()>,
        "photo chart.png",
        |_| panic!("lost request must not sleep"),
    )
    .unwrap_err();

    assert_eq!(calls, 1);
    assert!(request_may_have_delivered(&error));
    let result = unconfirmed_media_result(&error, "photo chart.png", false).unwrap();
    assert!(result.success);
    assert_eq!(result.error, None);
    assert!(!result.retryable);
    assert_eq!(result.raw_response["ambiguous"].as_bool(), Some(true));
}

#[test]
fn proven_unsent_upload_repeats_with_a_rewound_file_and_bounded_backoff() {
    let mut calls = 0;
    let resets = Cell::new(0);
    let sleeps = Cell::new(Vec::new());
    let result = send_media_retrying(
        || {
            calls += 1;
            if calls < SAME_REQUEST_ATTEMPTS {
                Err(MediaSendError::new(
                    SendErrorKind::Unsent,
                    "httpx.ConnectError: all connection attempts failed",
                ))
            } else {
                Ok(101)
            }
        },
        Some(|| resets.set(resets.get() + 1)),
        "native upload",
        |delay| sleeps.set([sleeps.take(), vec![delay]].concat()),
    );
    assert_eq!(result.unwrap(), 101);
    assert_eq!(calls, 3);
    assert_eq!(resets.get(), 2);
    assert_eq!(
        sleeps.take(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
}

#[test]
fn oversized_media_is_rejected_before_upload() {
    let data = vec![0u8; MAX_OUTBOUND_MESSAGE_BYTES + 1];
    assert!(matches!(
        check_message_size(data.len(), "outbound"),
        Err(PlatformError::InvalidInput(_))
    ));
}
