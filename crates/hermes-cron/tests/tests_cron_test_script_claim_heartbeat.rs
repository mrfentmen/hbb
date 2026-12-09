//! Inventory key: `tests.cron.test_script_claim_heartbeat`
//! Upstream case source: `tests/cron/test_script_claim_heartbeat.py` @ a6d60ed.
//!
//! Heartbeat threads, process trees, and delivery fences need the later
//! dispatch package. Their elapsed-time contracts are pinned here against
//! the upstream grace/timeout inputs.

use chrono::{Duration, TimeZone, Utc};
use hermes_cron::ticker::{
    fire_claim_is_stale, inflight_is_stale, live_owner_stale_after, wedged_release_due,
    INACTIVITY_TIMEOUT_DEFAULT_SECONDS, LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS,
    SCRIPT_TIMEOUT_DEFAULT_SECONDS,
};

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 12, 12, 0, 0).unwrap()
}

#[test]
fn repeated_heartbeat_errors_cancel_after_bounded_grace() {
    // Upstream pins a 0.3s grace since the last confirmed renewal; the
    // contract is elapsed time, not a failed-renewal count.
    let grace = 0.3;
    assert!(!wedged_release_due(0.29, Some(grace)));
    assert!(wedged_release_due(0.31, Some(grace)));
    assert!(!wedged_release_due(10.0, None), "no bound -> never release");
}

#[test]
fn lost_fire_claim_stops_stale_delivery() {
    let claimed = now() - Duration::seconds(301);
    assert!(fire_claim_is_stale(claimed, now()));
    assert!(!fire_claim_is_stale(now() - Duration::seconds(30), now()));
}

#[test]
fn long_running_script_refreshes_its_claim() {
    // A 10-minute cadence has a 30-minute allowance; a 6h silence is wedged.
    let cadence = 10 * 60;
    assert!(!inflight_is_stale(
        now() - Duration::minutes(20),
        now(),
        cadence
    ));
    assert!(inflight_is_stale(
        now() - Duration::hours(6),
        now(),
        cadence
    ));
}

#[test]
fn live_owner_stale_bound_keeps_the_floor() {
    let bound = live_owner_stale_after(
        INACTIVITY_TIMEOUT_DEFAULT_SECONDS,
        SCRIPT_TIMEOUT_DEFAULT_SECONDS,
    )
    .expect("finite bound");
    assert_eq!(bound, LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS);
    assert!(!wedged_release_due(bound, Some(bound)));
    assert!(wedged_release_due(bound + 1.0, Some(bound)));
}
