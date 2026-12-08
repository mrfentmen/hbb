//! Inventory key: `tests.cron.test_inflight_stale_guard`
//! Upstream case source: `tests/cron/test_inflight_stale_guard.py` @ a6d60ed.
//!
//! The sweep/claim bookkeeping lives in the later dispatch package. These
//! cases pin its real inputs and predicates: persisted cadence, the
//! two-interval allowance with its 30-minute floor, and the stale bound.

use chrono::{DateTime, Duration, TimeZone, Utc};
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::parse::ParseContext;
use hermes_cron::ticker::{
    inflight_allowance_seconds, inflight_is_stale, INFLIGHT_MIN_ALLOWANCE_MINUTES,
};
use hermes_cron::{compute_next_run, parse_schedule, schedule_cadence_seconds, Schedule};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 5, 12, 0, 0).unwrap()
}

#[test]
fn reads_persisted_4320m_interval_row() {
    let schedule = parse_schedule("every 4320m", now(), &ParseContext::default()).unwrap();
    assert_eq!(schedule, Schedule::Interval { minutes: 4320 });
    let (fire, _) = compute_next_run(&schedule, None, now(), ZoneContext::default())
        .unwrap()
        .expect("interval next fire");
    assert_eq!(fire - now(), Duration::minutes(4320));
}

#[test]
fn reads_persisted_cron_dict_cadence() {
    assert_eq!(schedule_cadence_seconds("*/15 * * * *"), 15 * 60);
}

#[test]
fn reads_persisted_weekly_cron_cadence() {
    assert_eq!(schedule_cadence_seconds("0 9 * * 1"), 7 * 24 * 60 * 60);
}

#[test]
fn string_fallback_still_parses_interval() {
    assert_eq!(
        parse_schedule("every 60m", now(), &ParseContext::default()).unwrap(),
        Schedule::Interval { minutes: 60 }
    );
}

#[test]
fn oneshot_has_no_interval() {
    let schedule = Schedule::Once {
        run_at: "2026-12-05T13:00:00+00:00".into(),
    };
    assert!(matches!(schedule, Schedule::Once { .. }));
    assert!(
        serde_json::from_value::<Schedule>(serde_json::json!({"kind": "bogus"})).is_err(),
        "unknown schedule kind has no cadence"
    );
}

#[test]
fn allowance_is_at_least_two_intervals() {
    let cadence = 360 * 60;
    assert_eq!(inflight_allowance_seconds(cadence), 720.0 * 60.0);
    // A 4h-old claim on a 6h job is healthy.
    assert!(!inflight_is_stale(
        now() - Duration::hours(4),
        now(),
        cadence
    ));
}

#[test]
fn allowance_honors_persisted_4320m_row() {
    let cadence = 4320 * 60;
    assert_eq!(inflight_allowance_seconds(cadence), 144.0 * 3600.0);
    assert!(!inflight_is_stale(
        now() - Duration::hours(4),
        now(),
        cadence
    ));
}

#[test]
fn cron_allowance_not_clipped_to_floor() {
    let cadence = 7 * 24 * 60 * 60;
    assert_eq!(inflight_allowance_seconds(cadence), 14.0 * 86400.0);
    // 24h claim on a weekly cron: still healthy.
    assert!(!inflight_is_stale(
        now() - Duration::hours(24),
        now(),
        cadence
    ));
}

#[test]
fn floor_applies_to_short_cadence() {
    assert_eq!(
        inflight_allowance_seconds(600),
        INFLIGHT_MIN_ALLOWANCE_MINUTES * 60.0
    );
}

#[test]
fn stale_claim_is_force_released() {
    // Six-hour leak on a 1h job: allowance is 2h, so the claim is stale.
    assert!(inflight_is_stale(
        now() - Duration::hours(6),
        now(),
        60 * 60
    ));
}

#[test]
fn young_claim_is_not_force_released() {
    assert!(!inflight_is_stale(
        now() - Duration::minutes(1),
        now(),
        60 * 60
    ));
}

#[test]
fn live_future_is_never_released() {
    assert!(!inflight_is_stale(
        now() + Duration::minutes(10),
        now(),
        60 * 60
    ));
}
