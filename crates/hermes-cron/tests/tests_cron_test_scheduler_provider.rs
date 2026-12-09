//! Inventory key: `tests.cron.test_scheduler_provider`
//! Upstream case source: `tests/cron/test_scheduler_provider.py` @ a6d60ed.
//!
//! Provider discovery and ticker threads are later packages. The ticker's
//! deadline arithmetic and the liveness-age threshold those cases use are
//! pinned here.

use chrono::{Duration, TimeZone, Utc};
use hermes_cron::ticker::{
    advance_tick, inactivity_timed_out, parse_inactivity_timeout,
    INACTIVITY_TIMEOUT_DEFAULT_SECONDS, TICKER_INTERVAL_SECONDS,
};

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 5, 12, 0, 0).unwrap()
}

#[test]
fn ticker_deadline_advances_by_fixed_intervals() {
    let wait = Duration::seconds(TICKER_INTERVAL_SECONDS);
    let (next, delay) = advance_tick(now(), wait, now());
    assert_eq!(next, now() + wait);
    assert_eq!(delay, wait);

    // A fast tick lands at start + k*interval, not now + interval.
    let tick_took = Duration::seconds(5);
    let (next2, delay2) = advance_tick(next, wait, now() + tick_took);
    assert_eq!(
        next2,
        now() + Duration::seconds(2 * TICKER_INTERVAL_SECONDS)
    );
    // The wait is measured from the tick's completion, so it spans the
    // remaining part of the current interval plus the whole next one.
    assert_eq!(
        delay2,
        Duration::seconds(2 * TICKER_INTERVAL_SECONDS) - tick_took
    );
}

#[test]
fn overrunning_tick_rebaselines_instead_of_bursting() {
    let wait = Duration::seconds(TICKER_INTERVAL_SECONDS);
    let late = now() + Duration::seconds(TICKER_INTERVAL_SECONDS + 30);
    let (next, delay) = advance_tick(now(), wait, late);
    assert_eq!(next, late + wait);
    assert_eq!(delay, wait);
}

#[test]
fn heartbeat_age_below_the_limit_is_not_a_timeout() {
    // Upstream heartbeat case: a fresh age is small and positive, not dead.
    assert!(!inactivity_timed_out(
        4.9,
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS
    ));
    assert!(inactivity_timed_out(
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS,
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS
    ));
}

#[test]
fn timeout_environment_value_parse_matches_the_upstream_default() {
    assert_eq!(
        parse_inactivity_timeout(""),
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS
    );
    assert_eq!(
        parse_inactivity_timeout("garbage"),
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS
    );
    assert_eq!(parse_inactivity_timeout("0"), 0.0);
}
