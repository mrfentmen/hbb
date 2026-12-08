//! Best-effort accessors for the single-writer stream fence.
//!
//! PARITY: `agent/stream_single_writer.py` @ a6d60ed (whole module, lines
//! 1-38). The fence lives on the agent (`_claim_stream_writer` /
//! `_stream_writer_is_current`) but is used from other streaming modules.
//! Calling it directly would turn an *additive* safety net into a fatal
//! AttributeError on a partially-updated checkout, hot-reloaded gateway,
//! duck-typed agent, or test double (a cron job died this way). The fence may
//! only drop a *provably* superseded stream, never the sole writer, so when
//! it is unavailable or raises the degradation is "no fence".
//!
//! Seam: upstream's `getattr(agent, name, None)` + `callable(fn)` probe is
//! [`StreamWriterFence`] as `Option<&dyn …>` — `None` is the missing fence
//! (the fallback, silently, exactly like the non-callable path). Divergences:
//! the Python `int()`/`bool()` casts run inside the try and degrade to the
//! fallback on failure — unrepresentable with typed returns; a fence panic
//! is not caught upstream either (it catches `Exception`, not
//! `BaseException`); the debug log attaches the error text where upstream
//! attaches `exc_info=True`.

/// Sentinel: the claim failed or there is no fence — never fenced. A real
/// fence returns strictly positive, strictly increasing tokens starting at 1.
pub const UNFENCED: i64 = 0;

/// The fence surface `agent/stream_delivery.py` implements on the agent.
pub trait StreamWriterFence: Send + Sync {
    /// `_claim_stream_writer`: claim the delta sink for this stream attempt.
    fn claim_stream_writer(&self) -> Result<i64, StreamWriterFenceError>;
    /// `_stream_writer_is_current`: `true` when `token` is still the active
    /// writer (no newer stream attempt claimed the sink).
    fn stream_writer_is_current(&self, token: i64) -> Result<bool, StreamWriterFenceError>;
}

/// A fence that exists but raised. Upstream catches the exception, logs it
/// with the failure note, and degrades.
#[derive(Debug, PartialEq, Eq)]
pub struct StreamWriterFenceError(pub String);

impl std::fmt::Display for StreamWriterFenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for StreamWriterFenceError {}

/// PARITY: `_fence_call` (upstream lines 30-38): call the named fence when
/// it exists; `fallback` when missing or raising (logged at debug).
fn fence_call(
    fence: Option<&dyn StreamWriterFence>,
    fallback: i64,
    failure_note: &str,
    claim: impl FnOnce(&dyn StreamWriterFence) -> Result<i64, StreamWriterFenceError>,
) -> i64 {
    let Some(fence) = fence else {
        return fallback;
    };
    match claim(fence) {
        Ok(value) => value,
        Err(exc) => {
            log::debug!("stream single-writer: {failure_note} ({exc})");
            fallback
        }
    }
}

/// Claim the delta sink for this stream attempt; [`UNFENCED`] (never fenced)
/// when the agent lacks the fence or the claim raised.
///
/// PARITY: `claim_stream_writer` (upstream lines 18-20), failure note
/// "claim failed; proceeding unfenced".
pub fn claim_stream_writer(fence: Option<&dyn StreamWriterFence>) -> i64 {
    fence_call(
        fence,
        UNFENCED,
        "claim failed; proceeding unfenced",
        |fence| fence.claim_stream_writer(),
    )
}

/// `true` when `token` is still the active writer; a falsy token or a
/// fence-less agent cannot prove supersession, so `true`.
///
/// PARITY: `stream_writer_is_current` (upstream lines 23-27): the falsy-token
/// short-circuit comes first and never touches the agent — Python `not token`
/// covers `0`/`None`/`False`/`""`/empty containers; with a typed `i64` only
/// `0` applies, and `0` is exactly the [`UNFENCED`] sentinel, so an unfenced
/// stream can never be reported stale. Failure note "is_current check failed;
/// treating as current".
pub fn stream_writer_is_current(fence: Option<&dyn StreamWriterFence>, token: i64) -> bool {
    if token == UNFENCED {
        return true;
    }
    let Some(fence) = fence else {
        return true;
    };
    match fence.stream_writer_is_current(token) {
        Ok(current) => current,
        Err(exc) => {
            log::debug!(
                "stream single-writer: is_current check failed; treating as current ({exc})"
            );
            true
        }
    }
}
