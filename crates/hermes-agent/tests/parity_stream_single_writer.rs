//! Rust parity test for `agent/stream_single_writer.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_stream_single_writer_guard.py`: the fence's
//! contract — it may drop a provably superseded stream, but it must never
//! fence (or crash) the sole legitimate writer, and a raising fence degrades
//! instead of propagating. The streaming-loop regression tests
//! (`test_stream_single_writer.py`) need the real consume loops; they stay
//! with the loop lane. The upstream coverage gap (no `is_current` call on a
//! raising fence) is tested here too.

use hermes_agent::stream_single_writer::{
    claim_stream_writer, stream_writer_is_current, StreamWriterFence, StreamWriterFenceError,
    UNFENCED,
};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

/// The upstream `_RaisingFenceAgent`: both fence methods raise RuntimeError.
struct RaisingFence;

impl StreamWriterFence for RaisingFence {
    fn claim_stream_writer(&self) -> Result<i64, StreamWriterFenceError> {
        Err(StreamWriterFenceError("boom".into()))
    }
    fn stream_writer_is_current(&self, _token: i64) -> Result<bool, StreamWriterFenceError> {
        Err(StreamWriterFenceError("boom".into()))
    }
}

/// The upstream real-agent fence: strictly increasing tokens from 1; current
/// means "no newer claim since this token".
#[derive(Default)]
struct MemoryFence {
    token: AtomicI64,
    handoff: Mutex<()>,
}

impl StreamWriterFence for MemoryFence {
    fn claim_stream_writer(&self) -> Result<i64, StreamWriterFenceError> {
        let _hold = self
            .handoff
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(self.token.fetch_add(1, Ordering::SeqCst) + 1)
    }
    fn stream_writer_is_current(&self, token: i64) -> Result<bool, StreamWriterFenceError> {
        Ok(self.token.load(Ordering::SeqCst) == token)
    }
}

// TIER: unit — mirrors test_claim_swallows_fence_exceptions: a fence that
// exists but raises degrades to 0 ("unfenced"), never propagates.
// PARITY: tests/agent/test_stream_single_writer_guard.py lines 42-43
#[test]
fn claim_swallows_fence_exceptions() {
    assert_eq!(claim_stream_writer(Some(&RaisingFence)), UNFENCED);
}

// TIER: unit — the upstream coverage gap, closed here: an is_current check on
// a raising fence also degrades (to true — the sole writer is never fenced).
// PARITY: agent/stream_single_writer.py lines 25-27 (failure note)
#[test]
fn is_current_degrades_to_current_when_the_fence_raises() {
    assert!(stream_writer_is_current(Some(&RaisingFence), 1));
}

// TIER: unit — mirrors test_real_agent_fence_still_supersedes_and_preserves_
// sole_writer: tokens strictly positive and increasing; a newer claim
// supersedes only the older token.
// PARITY: tests/agent/test_stream_single_writer_guard.py lines 48-61
#[test]
fn real_fence_supersedes_and_preserves_sole_writer() {
    let agent = MemoryFence::default();
    let first = claim_stream_writer(Some(&agent));
    assert!(first > UNFENCED);
    assert!(stream_writer_is_current(Some(&agent), first));

    let second = claim_stream_writer(Some(&agent));
    assert!(second > first);
    assert!(!stream_writer_is_current(Some(&agent), first));
    assert!(stream_writer_is_current(Some(&agent), second));
}

// TIER: unit — the falsy-token short-circuit fires before the agent is
// touched: an unfenced (0) token can never be reported stale, even against a
// fence that would raise.
// PARITY: agent/stream_single_writer.py lines 25-26
#[test]
fn unfenced_token_is_never_stale_and_never_touches_the_fence() {
    assert!(stream_writer_is_current(Some(&RaisingFence), UNFENCED));
    assert!(stream_writer_is_current(None, UNFENCED));
}

// TIER: unit — a fence-less agent (the missing-attribute path: getattr →
// None → silently the fallback, no log): claims stay unfenced and nothing
// can be proven superseded.
// PARITY: agent/stream_single_writer.py lines 32-38 (non-callable arm)
#[test]
fn fenceless_agent_degrades_to_no_fence() {
    assert_eq!(claim_stream_writer(None), UNFENCED);
    assert!(stream_writer_is_current(None, 7));
}
