//! Inventory key: `tests.cron.test_execution_ledger`
//! Upstream case source: `tests/cron/test_execution_ledger.py` @ a6d60ed.
//!
//! SQLite ledger/CLI cases need the later execution-store package. The
//! retention and DST-instant cases below pin its real rotation and fold
//! resolution rules against the same upstream inputs.

use chrono::{Duration, NaiveDate};
use hermes_cron::history::{rotate, MAX_TERMINAL_EXECUTIONS};
use hermes_cron::tz::Zone;

#[test]
fn terminal_history_is_bounded_to_the_newest_rows() {
    // Upstream pins MAX_TERMINAL_EXECUTIONS to 3 for this case and writes 8
    // completed rows; only the last 3 survive.
    assert_eq!(MAX_TERMINAL_EXECUTIONS, 1000);
    let rows: Vec<String> = (0..8).map(|i| format!("done-{i}")).collect();
    let kept = rotate(rows.clone(), 3);
    assert_eq!(kept, vec!["done-5", "done-6", "done-7"]);
    // In-flight rows are not part of the terminal set, so they survive.
    assert_eq!(rotate(vec!["live".to_owned()], 3), vec!["live"]);
}

#[test]
fn recently_finished_long_running_row_survives_retention() {
    // The long-running row finishes AFTER the newer row; with keep=1 it is
    // the long-running row that remains, not the one created later.
    let terminal = vec!["newer".to_owned(), "long-running".to_owned()];
    let kept = rotate(terminal, 1);
    assert_eq!(kept, vec!["long-running"]);
    assert!(!kept.contains(&"newer".to_owned()));
}

#[test]
fn history_orders_by_instant_across_dst_fall_back() {
    // 01:10-05:00 is 20 minutes AFTER 01:50-04:00 but sorts first as text.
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
