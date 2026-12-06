//! Deadline-based ticker math and overlap constants (contract §63; the
//! constants pinned by overlap.json). Pure functions only — the loops that
//! would call these are later packages.

use chrono::{DateTime, Duration, Utc};

/// `TICKER_INTERVAL_SECONDS` (`cron/jobs.py:109`).
pub const TICKER_INTERVAL_SECONDS: i64 = 60;
/// `FIRE_CLAIM_TTL_SECONDS` (`cron/constants.py:9`).
pub const FIRE_CLAIM_TTL_SECONDS: i64 = 300;
/// `FIRE_CLAIM_SKEW_SECONDS` (`cron/constants.py:13`).
pub const FIRE_CLAIM_SKEW_SECONDS: i64 = 60;
/// `CLAIM_TTL_INACTIVITY_HEADROOM` (`cron/constants.py:17`).
pub const CLAIM_TTL_INACTIVITY_HEADROOM: i64 = 3;
/// `_INFLIGHT_MIN_ALLOWANCE_MINUTES` (`cron/scheduler.py:637`).
pub const INFLIGHT_MIN_ALLOWANCE_MINUTES: f64 = 30.0;

/// One deadline-ticker step (§63, `cron/scheduler_provider.py:538-587`):
/// the tick keeps `next_tick += wait_for` so tick k lands at
/// `start + k*interval` regardless of tick cost; when a tick overruns the
/// interval, `next_tick` re-baselines to `now + wait_for` instead of
/// firing a burst of zero-length waits (`:583-586`).
///
/// Returns the next deadline and the wait until it.
pub fn advance_tick(
    next_tick: DateTime<Utc>,
    wait_for: Duration,
    now: DateTime<Utc>,
) -> (DateTime<Utc>, Duration) {
    let mut next = next_tick + wait_for;
    if next <= now {
        // Overrun (or host slept): re-anchor to now + interval.
        next = now + wait_for;
    }
    let wait = (next - now).max(Duration::zero());
    (next, wait)
}

/// Stale-claim rule: a fire claim older than its TTL is stale; a claim
/// stamped in the future (clock skew) beyond `FIRE_CLAIM_SKEW_SECONDS` is
/// also stale — not eternally fresh
/// (`cron/jobs.py:2715-2716`; `tests/cron/test_ticker_stall.py`
/// TestFutureDatedClaims).
pub fn fire_claim_is_stale(claimed_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let age = now - claimed_at;
    age > Duration::seconds(FIRE_CLAIM_TTL_SECONDS)
        || age < Duration::seconds(-FIRE_CLAIM_SKEW_SECONDS)
}

/// The in-flight stale-guard allowance (§64, `cron/scheduler.py:1025-1031`,
/// `:637`): `max(2 × cadence, 30m floor)`.
pub fn inflight_allowance_seconds(cadence_seconds: i64) -> f64 {
    (2.0 * cadence_seconds as f64).max(INFLIGHT_MIN_ALLOWANCE_MINUTES * 60.0)
}

/// Wedge recovery predicate: an in-flight claim older than the allowance
/// with no live future is force-released
/// (`tests/cron/test_inflight_stale_guard.py:209-340`).
pub fn inflight_is_stale(
    claimed_at: DateTime<Utc>,
    now: DateTime<Utc>,
    cadence_seconds: i64,
) -> bool {
    now - claimed_at > Duration::seconds(inflight_allowance_seconds(cadence_seconds) as i64)
}
