//! Transient-failure policy for one native Telegram media upload (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_media_retry.py`. A media send repeats the SAME
//! request, with the text lane's budget, only when the failure proves nothing was posted
//! (`Unsent`: connect/pool; `ServerError`: Telegram's own 5xx JSON). A `Lost` request may already
//! be in the chat: it is never resent in any shape and is reported as `ambiguous` (or, for URL
//! senders, as an uncertain failure that suppresses the notice).
//!
//! Divergence: upstream is async and reads the classifier, redactor and logger from the adapter.
//! This crate uses blocking reqwest and has no logger, so callers pass the already-classified
//! error with already-redacted text, supply the sleep function (`std::thread::sleep` in
//! production), and own adapter logging; warnings here go to stderr.

use serde_json::{json, Map, Value};
use std::time::Duration;

/// Upstream `SAME_REQUEST_ATTEMPTS`: one original try plus two retries.
pub const SAME_REQUEST_ATTEMPTS: usize = 3;

/// Upstream `telegram_send_errors` classes this policy reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendErrorKind {
    Refused,
    Flood,
    Unsent,
    ServerError,
    Lost,
    Local,
}

impl SendErrorKind {
    /// Only a failure Telegram provably never posted repeats as the same request.
    pub fn retryable_same_request(self) -> bool {
        matches!(self, Self::Unsent | Self::ServerError)
    }
}

/// Seconds before resending the same request after failed try `attempt` (0-based).
pub fn same_request_backoff(attempt: usize) -> Duration {
    let shift = u32::try_from(attempt).ok();
    let secs = shift
        .and_then(|shift| 1u64.checked_shl(shift))
        .unwrap_or(u64::MAX);
    Duration::from_secs(secs)
}

/// A classified media-send failure. `error` is the log-safe text upstream gets from
/// `_redact_telegram_error_text`; callers must redact before constructing this value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSendError {
    pub kind: SendErrorKind,
    pub error: String,
    /// Set on an error the upload request itself raised: only those can mean "it may be in the chat".
    request_error: bool,
}

impl MediaSendError {
    pub fn new(kind: SendErrorKind, error: impl Into<String>) -> Self {
        Self {
            kind,
            error: error.into(),
            request_error: false,
        }
    }

    /// True when this error escaped a media upload request (including an exhausted retry budget).
    pub fn request_error(&self) -> bool {
        self.request_error
    }

    fn mark_request_error(&mut self) {
        self.request_error = true;
    }
}

/// The observable subset of upstream's gateway `SendResult` for unconfirmed delivery.
#[derive(Debug, Clone, PartialEq)]
pub struct SendResult {
    pub success: bool,
    pub error: Option<String>,
    pub retryable: bool,
    pub raw_response: Map<String, Value>,
}

/// `send_once()` repeated up to [`SAME_REQUEST_ATTEMPTS`] times while the failure is one Telegram
/// provably never posted; `reset_media` rewinds the upload before each repeat.
pub fn send_media_retrying<T, F, R, S>(
    mut send_once: F,
    mut reset_media: Option<R>,
    what: &str,
    mut sleep: S,
) -> Result<T, MediaSendError>
where
    F: FnMut() -> Result<T, MediaSendError>,
    R: FnMut(),
    S: FnMut(Duration),
{
    for attempt in 0..SAME_REQUEST_ATTEMPTS {
        match send_once() {
            Ok(value) => return Ok(value),
            Err(mut error) => {
                if attempt == SAME_REQUEST_ATTEMPTS - 1 || !error.kind.retryable_same_request() {
                    error.mark_request_error();
                    return Err(error);
                }
                let delay = same_request_backoff(attempt);
                eprintln!(
                    "[Telegram] {what} not sent (attempt {}/{SAME_REQUEST_ATTEMPTS}), retrying in {}s: {}",
                    attempt + 1,
                    delay.as_secs(),
                    error.error
                );
                sleep(delay);
                if let Some(reset) = reset_media.as_mut() {
                    reset();
                }
            }
        }
    }
    unreachable!("the last attempt returns or raises")
}

/// True when the upload REQUEST raised and may already be in the chat (never resend it): only a
/// `Lost` request. A `ServerError` that spent the budget is Telegram's own answer that nothing
/// was posted, a definite failure that keeps the notice / fallback.
pub fn request_may_have_delivered(error: &MediaSendError) -> bool {
    error.request_error && error.kind == SendErrorKind::Lost
}

/// The ambiguous result for an upload request that may already be in the chat, else `None`.
/// `as_failure` keeps a failed URL send (no consumer resends a URL send): uncertain and
/// notice-suppressed instead of falling back to a re-upload.
pub fn unconfirmed_media_result(
    error: &MediaSendError,
    what: &str,
    as_failure: bool,
) -> Option<SendResult> {
    if !request_may_have_delivered(error) {
        return None;
    }
    eprintln!(
        "[Telegram] {what} unconfirmed (it may already be in the chat, not resending): {}",
        error.error
    );
    if as_failure {
        let mut raw = Map::new();
        raw.insert("delivery_uncertain".into(), json!(true));
        raw.insert("failure_notice_sent".into(), json!(true));
        return Some(SendResult {
            success: false,
            error: Some(error.error.clone()),
            retryable: false,
            raw_response: raw,
        });
    }
    let mut raw = Map::new();
    raw.insert("ambiguous".into(), json!(true));
    raw.insert("error".into(), json!(error.error));
    Some(SendResult {
        success: true,
        error: None,
        retryable: false,
        raw_response: raw,
    })
}
