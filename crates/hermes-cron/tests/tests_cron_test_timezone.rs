//! Inventory key: `tests.cron.test_timezone`
//! Upstream case source: `tests/cron/test_timezone.py` @ a6d60ed.
//!
//! Profile/process timezone caching and the job store are later packages.
//! The schedule parser's timezone-aware one-shot case is tested here.

use chrono::{Duration, TimeZone, Utc};
use hermes_cron::parse::ParseContext;
use hermes_cron::{parse_schedule, Schedule};

#[test]
fn one_shot_duration_stores_an_aware_instant() {
    let now = Utc.with_ymd_and_hms(2026, 3, 11, 6, 30, 0).unwrap();
    let context = ParseContext {
        configured_zone: Some("Asia/Kolkata".parse().unwrap()),
    };
    let schedule = parse_schedule("in 30m", now, &context).unwrap();
    let Schedule::Once { run_at } = schedule else {
        panic!("in 30m must be a one-shot, got {schedule:?}");
    };
    let fire = chrono::DateTime::parse_from_rfc3339(&run_at).expect("tz-aware run_at");
    assert_eq!(fire.with_timezone(&Utc), now + Duration::minutes(30));
}
