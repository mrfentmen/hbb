//! Inline unit tests for the scheduling core. Fixture-driven integration
//! tests live in `tests/fixtures.rs`, named after each fixture case.

use chrono::{Duration, Utc};

use crate::grace::{classify_dispatch_lateness, compute_grace_seconds, DispatchKind};
use crate::schedule::Schedule;
use crate::ticker::advance_tick;
use crate::{natural_to_cron, parse_clock, parse_duration, parse_schedule};

fn ts(s: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&Utc)
}

#[test]
fn parse_duration_forms() {
    assert_eq!(parse_duration("30m"), Some(30.0));
    assert_eq!(parse_duration("2h"), Some(120.0));
    assert_eq!(parse_duration("1d"), Some(1440.0));
    assert_eq!(parse_duration("7"), None); // no unit — not a duration
    assert_eq!(parse_duration("2w"), None);
}

#[test]
fn parse_clock_forms() {
    assert_eq!(parse_clock("9am").unwrap().hour, 9);
    assert_eq!(
        parse_clock("9:30pm").unwrap(),
        crate::ClockTime {
            hour: 21,
            minute: 30
        }
    );
    assert_eq!(parse_clock("14:00").unwrap().hour, 14);
    assert_eq!(parse_clock("noon").unwrap().hour, 12);
    assert_eq!(parse_clock("midnight").unwrap().hour, 0);
    assert_eq!(parse_clock("12am").unwrap().hour, 0);
    assert_eq!(parse_clock("13pm"), None);
}

#[test]
fn natural_language_to_cron() {
    assert_eq!(natural_to_cron("every monday 9am").unwrap(), "0 9 * * 1");
    assert_eq!(natural_to_cron("weekdays at 9am").unwrap(), "0 9 * * 1-5");
    assert_eq!(
        natural_to_cron("monday, wed at 9am").unwrap(),
        "0 9 * * 1,3"
    );
    assert_eq!(natural_to_cron("every sunday").unwrap(), "0 9 * * 0");
    assert!(natural_to_cron("every fcarsday").is_none());
}

#[test]
fn parse_schedule_all_kinds() {
    let now = ts("2026-12-05T12:00:00Z");
    let ctx = crate::parse::ParseContext::default();
    assert_eq!(
        parse_schedule("30m", now, &ctx).unwrap(),
        Schedule::Interval { minutes: 30 }
    );
    assert_eq!(
        parse_schedule("every 2h", now, &ctx).unwrap(),
        Schedule::Interval { minutes: 120 }
    );
    assert_eq!(
        parse_schedule("0 9 * * *", now, &ctx).unwrap(),
        Schedule::Cron {
            expr: "0 9 * * *".into()
        }
    );
    match parse_schedule("in 30m", now, &ctx).unwrap() {
        Schedule::Once { run_at } => assert_eq!(run_at, "2026-12-05T12:30:00Z"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        parse_schedule("garbage !!!", now, &ctx),
        Err(crate::CronError::InvalidSchedule(_))
    ));
}

#[test]
fn cron_expr_matches_and_bounds() {
    let e = crate::cron_expr::parse_cron_expr("0 9 * * *").unwrap();
    let next = e
        .next_after(ts("2026-12-05T09:00:00Z").naive_utc())
        .unwrap();
    assert_eq!(next, ts("2026-12-06T09:00:00Z").naive_utc());
    let dow = crate::cron_expr::parse_cron_expr("0 9 * * 1-5").unwrap();
    // 2026-12-05 is a Saturday; next is Monday 2026-12-07.
    assert_eq!(
        dow.next_after(ts("2026-12-05T09:00:00Z").naive_utc())
            .unwrap(),
        ts("2026-12-07T09:00:00Z").naive_utc()
    );
    let named = crate::cron_expr::parse_cron_expr("0 9 * jan-mar mon").unwrap();
    assert!(named
        .next_after(ts("2026-12-05T00:00:00Z").naive_utc())
        .is_some());
    assert!(crate::cron_expr::parse_cron_expr("0 9 * * * * *").is_err());
    assert!(crate::cron_expr::parse_cron_expr("61 9 * * *").is_err());
    assert!(crate::cron_expr::parse_cron_expr("@daily").is_err());
}

#[test]
fn grace_compute_and_classify() {
    let cron = Schedule::Cron {
        expr: "0 * * * *".into(),
    };
    // Hourly: period 3600 → min(1800, 7200) → 1800.
    assert_eq!(compute_grace_seconds(&cron, None), 1800);
    // Override floors at 120.
    assert_eq!(compute_grace_seconds(&cron, Some(0)), 120);
    assert_eq!(compute_grace_seconds(&cron, Some(45)), 2700);
    assert_eq!(compute_grace_seconds(&cron, Some(120)), 7200);
    // Classification on |late|.
    assert_eq!(classify_dispatch_lateness(300, 1800), DispatchKind::OnTime);
    assert_eq!(classify_dispatch_lateness(301, 1800), DispatchKind::Late);
    assert_eq!(classify_dispatch_lateness(1800, 1800), DispatchKind::Late);
    assert_eq!(
        classify_dispatch_lateness(1801, 1800),
        DispatchKind::CatchUp
    );
    assert_eq!(classify_dispatch_lateness(-500, 1800), DispatchKind::Late);
}

#[test]
fn ticker_deadline_math() {
    let start = ts("2026-12-05T12:00:00Z");
    let wait = Duration::seconds(60);
    // On-time tick: k*interval cadence preserved.
    let (n1, w1) = advance_tick(start, wait, ts("2026-12-05T12:00:00.25Z"));
    assert_eq!(n1, start + wait);
    assert_eq!(w1, Duration::milliseconds(59_750));
    // Overrun: re-baseline to now + interval, never zero-length burst.
    let (n2, w2) = advance_tick(start + wait, wait, ts("2026-12-05T12:02:10Z"));
    assert_eq!(n2, ts("2026-12-05T12:03:10Z"));
    assert_eq!(w2, wait);
}

#[test]
fn interval_adds_elapsed_minutes() {
    let last = ts("2026-12-05T12:00:00Z");
    let next = last + Duration::minutes(120);
    assert_eq!(next, ts("2026-12-05T14:00:00Z"));
}
