//! Deliver the `/restart` acknowledgement before gateway teardown (#65057).
//!
//! PARITY: `gateway/restart_ack.py` @ a6d60ed (whole module).
//!
//! Upstream `send_restart_ack` wraps three decisions around one async adapter
//! send: skip LOCAL, mark ordinary reply metadata as notify-worthy, and count a
//! possibly-landed timeout as delivered so the reply path does not post a
//! second copy. The send itself (10s `wait_for`, exception fallback, chat id
//! and reply anchor) remains in the async gateway runtime, which this
//! dependency-free crate does not own. These are the exact decision rules that
//! runtime calls; no adapter is faked here.

use serde_json::{Map, Value};

/// Timeout upstream gives the adapter send (`asyncio.wait_for(..., timeout=10)`).
pub const RESTART_ACK_SEND_TIMEOUT_SECS: u64 = 10;

/// Fields of upstream `SendResult` that decide delivery.
#[derive(Debug, Clone)]
pub struct RestartAckSendResult {
    pub success: bool,
    pub error: Option<String>,
    pub retryable: bool,
}

/// Transient *connection* failures worth retrying. Plain/read/write timeouts
/// are excluded: the send may have reached the server.
/// PARITY: `BasePlatformAdapter._RETRYABLE_ERROR_PATTERNS`.
const RETRYABLE_ERROR_PATTERNS: &[&str] = &[
    "connecterror",
    "connectionerror",
    "connectionreset",
    "connectionrefused",
    "connecttimeout",
    "network",
    "broken pipe",
    "remotedisconnected",
    "eoferror",
];

/// Read/write timeouts: not retryable, and not a plain-text fallback trigger.
/// PARITY: `BasePlatformAdapter._is_timeout_error`.
const TIMEOUT_ERROR_PATTERNS: &[&str] = &["timed out", "readtimeout", "writetimeout"];

fn error_matches(error: Option<&str>, patterns: &[&str]) -> bool {
    let lowered = error.unwrap_or("").to_ascii_lowercase();
    patterns.iter().any(|pat| lowered.contains(*pat))
}

/// False for no adapter or a LOCAL adapter: a LOCAL send is a no-op and the
/// viewer reads the returned reply instead.
///
/// PARITY: `send_restart_ack` lines 18-19.
pub fn should_attempt_restart_ack(adapter_platform: Option<&str>) -> bool {
    adapter_platform.is_some_and(|platform| !platform.eq_ignore_ascii_case("local"))
}

/// Clone the ordinary command reply metadata and mark it notify-worthy.
///
/// PARITY: `_mark_notify_metadata` (`gateway/platforms/base.py` lines 156-160),
/// called on `runner._reply_metadata(event)` at `send_restart_ack` line 20.
pub fn mark_restart_ack_notify(metadata: Option<&Map<String, Value>>) -> Map<String, Value> {
    let mut marked = metadata.cloned().unwrap_or_default();
    marked.insert("notify".into(), Value::Bool(true));
    marked
}

/// True when the ack was delivered and the reply path must NOT send a copy.
/// `None` is an adapter exception or a `wait_for` expiry before an answer.
///
/// PARITY: `send_restart_ack` lines 21-32. A successful send short-circuits;
/// otherwise a timeout counts as delivered unless the adapter flagged it as
/// never sent (`retryable` flag or a connect-timeout error).
pub fn restart_ack_delivered(result: Option<&RestartAckSendResult>) -> bool {
    let Some(result) = result else {
        return false;
    };
    if result.success {
        return true;
    }
    let never_sent =
        result.retryable || error_matches(result.error.as_deref(), RETRYABLE_ERROR_PATTERNS);
    !never_sent && error_matches(result.error.as_deref(), TIMEOUT_ERROR_PATTERNS)
}
