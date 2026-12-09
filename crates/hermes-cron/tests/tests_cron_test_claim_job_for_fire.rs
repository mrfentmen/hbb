//! Inventory key: `tests.cron.test_claim_job_for_fire`
//! Upstream case source: `tests/cron/test_claim_job_for_fire.py` @ a6d60ed.
//!
//! The CAS store and the fire fence are dispatch-package concerns. These
//! tests pin the claim freshness rule and the post-claim re-arm that the
//! upstream cases depend on.

use chrono::{DateTime, Duration, TimeZone, Utc};
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::ticker::{fire_claim_is_stale, FIRE_CLAIM_SKEW_SECONDS, FIRE_CLAIM_TTL_SECONDS};
use hermes_cron::{compute_next_run, parse_schedule, Schedule};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 12, 12, 0, 0).unwrap()
}

fn utc_zone() -> ZoneContext {
    ZoneContext {
        profile_zone: Some("UTC".parse().unwrap()),
        ..Default::default()
    }
}

#[test]
fn heartbeat_refreshes_keep_the_claim_fresh() {
    // An owner renewed 30s ago is still the owner (upstream heartbeat case).
    assert!(!fire_claim_is_stale(now() - Duration::seconds(30), now()));
    assert!(!fire_claim_is_stale(now(), now()));
}

#[test]
fn stale_claim_is_reclaimable() {
    assert!(!fire_claim_is_stale(
        now() - Duration::seconds(FIRE_CLAIM_TTL_SECONDS),
        now()
    ));
    assert!(fire_claim_is_stale(
        now() - Duration::seconds(FIRE_CLAIM_TTL_SECONDS + 1),
        now()
    ));
}

#[test]
fn future_dated_claim_beyond_skew_is_stale() {
    assert!(!fire_claim_is_stale(
        now() + Duration::seconds(FIRE_CLAIM_SKEW_SECONDS),
        now()
    ));
    assert!(fire_claim_is_stale(
        now() + Duration::seconds(FIRE_CLAIM_SKEW_SECONDS + 1),
        now()
    ));
}

#[test]
fn firing_a_slot_rearms_the_next_occurrence() {
    // A fire arriving seconds early still owns the armed slot; once consumed,
    // the job's next instant is strictly later than that slot.
    let schedule = parse_schedule("0 19 * * *", now(), &Default::default()).unwrap();
    let Schedule::Cron { .. } = schedule else {
        panic!("expected cron schedule");
    };
    let slot = chrono::DateTime::parse_from_rfc3339("2026-07-12T19:00:00+00:00").unwrap();
    let slot_utc = slot.with_timezone(&Utc);
    let early = (slot - Duration::seconds(2)).with_timezone(&Utc);
    let (claimed, _) = compute_next_run(&schedule, None, early, utc_zone())
        .unwrap()
        .expect("armed slot");
    assert_eq!(claimed.with_timezone(&Utc), slot_utc);

    let (rearmed, _) = compute_next_run(&schedule, Some(slot), slot_utc, utc_zone())
        .unwrap()
        .expect("re-armed slot");
    assert!(rearmed > slot_utc, "{rearmed}");
}
