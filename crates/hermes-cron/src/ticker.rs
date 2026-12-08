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

// ---------------------------------------------------------------------------
// Task 116 — job timeout and forced termination (pure predicates; the
// threads, interrupts, and process-tree kills are the dispatch package).
// Upstream is inactivity-based, never wall-clock:
// `_cron_inactivity_seconds` (`cron/scheduler.py:1176-1187`), the watchdog
// trip + hard interrupt (`cron/scheduler_liveness.py:32-95`,
// `cron/scheduler.py:1922-1968`), the script tree-kill
// (`cron/scheduler_script.py:515-527`), and the wedged-row release bound
// (`cron/executions.py:194-212`).
// ---------------------------------------------------------------------------

/// `HERMES_CRON_TIMEOUT` default (`cron/scheduler.py:1177-1186`): 600s
/// inactivity; `0` = unlimited; bad input falls back to 600.
pub const INACTIVITY_TIMEOUT_DEFAULT_SECONDS: f64 = 600.0;
/// Pre-run script default (`cron/scheduler.py:1370`,
/// `cron/scheduler_script.py:68-83`): 3600s.
pub const SCRIPT_TIMEOUT_DEFAULT_SECONDS: f64 = 3600.0;
/// Floor for the live-owner stale-claim bound
/// (`cron/executions.py:36`): 7200s.
pub const LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS: f64 = 7200.0;

/// Parse the `HERMES_CRON_TIMEOUT` value (`cron/scheduler.py:1180-1186`):
/// blank or unparseable → default 600; `0` passes through as unlimited
/// (resolved by [`inactivity_limit`]).
pub fn parse_inactivity_timeout(raw: &str) -> f64 {
    raw.trim()
        .parse::<f64>()
        .unwrap_or(INACTIVITY_TIMEOUT_DEFAULT_SECONDS)
}

/// Resolve the watchdog limit (`cron/scheduler.py:1862-1863`): a finite
/// positive timeout arms the watchdog; `0`/negative/non-finite means
/// unlimited (`None`) — never a zero-length trip.
pub fn inactivity_limit(timeout_secs: f64) -> Option<f64> {
    if timeout_secs.is_finite() && timeout_secs > 0.0 {
        Some(timeout_secs)
    } else {
        None
    }
}

/// Watchdog trip (`cron/scheduler_liveness.py:59-66`): `measured >= limit`
/// kills the run (hard interrupt + `TimeoutError`,
/// `cron/scheduler_liveness.py:68-95`).
pub fn inactivity_timed_out(idle_seconds: f64, limit_secs: f64) -> bool {
    idle_seconds >= limit_secs
}

/// Live-owner wedge bound (`cron/executions.py:194-212`):
/// `max(3 × inactivity, script timeout, 7200)`. Returns `None` (never
/// reclaim live owners — fail closed) when the inactivity timeout is
/// unlimited or non-finite: with no bound to derive from there is nothing
/// to measure silence against.
pub fn live_owner_stale_after(inactivity_secs: f64, script_timeout_secs: f64) -> Option<f64> {
    if !inactivity_secs.is_finite() || inactivity_secs <= 0.0 {
        return None;
    }
    Some(
        (inactivity_secs * CLAIM_TTL_INACTIVITY_HEADROOM as f64)
            .max(script_timeout_secs)
            .max(LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS),
    )
}

/// Forced-release gate (`cron/executions.py:535-544`): a live-owned row
/// silent past the bound is terminalized to `unknown` so the job can fire
/// again — the wedged worker process itself is NOT killed there. Silence at
/// exactly the bound still holds (upstream `<= stale_after → continue`).
pub fn wedged_release_due(silence_seconds: f64, bound_secs: Option<f64>) -> bool {
    match bound_secs {
        Some(bound) => silence_seconds > bound,
        None => false,
    }
}
