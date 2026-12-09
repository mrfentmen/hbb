//! Inventory key: `tests.cron.test_delivery_queue`
//! Upstream case source: `tests/cron/test_delivery_queue.py` @ a6d60ed.
//!
//! Queue storage, claiming and retention need the later delivery package.
//! The DST ordering those cases pin is tested here against the real zone
//! resolution helper.

use chrono::{Duration, NaiveDate};
use hermes_cron::tz::Zone;

#[test]
fn pending_deliveries_are_ordered_instant_order_across_dst_fall_back() {
    // 01:10-05:00 is 20 minutes after 01:50-04:00 but sorts first as text.
    let zone: chrono_tz::Tz = "America/New_York".parse().unwrap();
    let z = Zone::Iana(zone);
    let first_wall = NaiveDate::from_ymd_opt(2026, 11, 1)
        .unwrap()
        .and_hms_opt(1, 50, 0)
        .unwrap();
    let second_wall = NaiveDate::from_ymd_opt(2026, 11, 1)
        .unwrap()
        .and_hms_opt(1, 10, 0)
        .unwrap();
    let earlier = z.candidates(first_wall)[0]
        .as_ref()
        .expect("fold=0 exists")
        .instant;
    let later = z.candidates(second_wall)[1]
        .as_ref()
        .expect("fold=1 exists")
        .instant;
    assert!(later > earlier, "second pass must be the later instant");
    assert_eq!(later - earlier, Duration::minutes(20));
}
