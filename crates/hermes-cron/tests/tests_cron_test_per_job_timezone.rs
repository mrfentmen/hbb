//! Inventory key: `tests.cron.test_per_job_timezone`
//! Upstream case source: `tests/cron/test_per_job_timezone.py` @ a6d60ed.
//!
//! Store and dispatch cases need the later scheduler package. The job-zone
//! next-fire resolution and grace classification those cases pin are tested
//! here against the real scheduling core.

use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Timelike, Utc};
use hermes_cron::grace::{
    catch_up_allowed, classify_dispatch_lateness, compute_grace_seconds, validate_grace_minutes,
    DispatchKind,
};
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::{compute_next_run, parse_schedule, Schedule};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap()
}

fn ts(value: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(value).unwrap()
}

fn zones(job: Option<&str>, profile: Option<&str>) -> ZoneContext {
    ZoneContext {
        job_zone: job.map(|z| z.parse().unwrap()),
        profile_zone: profile.map(|z| z.parse().unwrap()),
    }
}

fn ny() -> chrono_tz::Tz {
    "America/New_York".parse().unwrap()
}

#[test]
fn next_run_lands_on_the_job_wall_clock() {
    let schedule = parse_schedule("0 9 * * 1-5", now(), &Default::default()).unwrap();
    let base = ts("2026-10-22T10:00:00-04:00");
    let instant = base.with_timezone(&Utc);
    let pinned = compute_next_run(
        &schedule,
        Some(base),
        instant,
        zones(Some("America/New_York"), Some("America/Los_Angeles")),
    )
    .unwrap()
    .expect("pinned next fire")
    .0;
    let inherited = compute_next_run(
        &schedule,
        Some(base),
        instant,
        zones(None, Some("America/Los_Angeles")),
    )
    .unwrap()
    .expect("inherited next fire")
    .0;

    let wall = pinned.with_timezone(&ny());
    assert_eq!((wall.hour(), wall.minute()), (9, 0));
    assert_eq!(
        wall.date_naive(),
        NaiveDate::from_ymd_opt(2026, 10, 23).unwrap()
    );
    let la: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
    assert_eq!(inherited.with_timezone(&la).hour(), 9);
    assert_ne!(pinned, inherited);
}

#[test]
fn dst_transitions_hold_the_job_wall_clock() {
    let schedule = parse_schedule("0 9 * * *", now(), &Default::default()).unwrap();
    for base in ["2026-03-07T09:00:00-05:00", "2026-10-31T09:00:00-04:00"] {
        let instant = ts(base);
        let (next, _) = compute_next_run(
            &schedule,
            Some(instant),
            instant.with_timezone(&Utc),
            zones(Some("America/New_York"), None),
        )
        .unwrap()
        .expect("next fire");
        let wall = next.with_timezone(&ny());
        assert_eq!((wall.hour(), wall.minute()), (9, 0), "{base}");
    }
}

#[test]
fn fall_back_second_occurrence_is_strictly_later() {
    let base = ts("2026-11-01T01:15:00-05:00");
    let schedule = Schedule::Cron {
        expr: "30 1 * * *".to_owned(),
    };
    let (next, _) = compute_next_run(
        &schedule,
        Some(base),
        base.with_timezone(&Utc),
        zones(Some("America/New_York"), None),
    )
    .unwrap()
    .expect("next fire");
    assert!(next > base.with_timezone(&Utc), "{next}");
}

#[test]
fn computed_window_classifies_a_45_min_late_hourly_run_as_catch_up() {
    let hourly = Schedule::Cron {
        expr: "0 * * * *".to_owned(),
    };
    let grace = compute_grace_seconds(&hourly, None);
    assert_eq!(grace, 1800);
    assert_eq!(
        classify_dispatch_lateness(45 * 60, grace),
        DispatchKind::CatchUp
    );
}

#[test]
fn override_widens_the_window_so_the_same_run_is_only_late() {
    let hourly = Schedule::Cron {
        expr: "0 * * * *".to_owned(),
    };
    let grace = compute_grace_seconds(&hourly, Some(120));
    assert_eq!(grace, 7200);
    assert_eq!(
        classify_dispatch_lateness(45 * 60, grace),
        DispatchKind::Late
    );
}

#[test]
fn zero_grace_skips_outright_when_catch_up_is_disabled() {
    let hourly = Schedule::Cron {
        expr: "0 * * * *".to_owned(),
    };
    let zero = compute_grace_seconds(&hourly, Some(0));
    assert_eq!(zero, 120);
    assert!(!catch_up_allowed(false, 60 * 60, zero));
    assert!(catch_up_allowed(
        false,
        60 * 60,
        compute_grace_seconds(&hourly, Some(120))
    ));
}

#[test]
fn grace_is_refused_on_a_non_cron_schedule() {
    let interval = Schedule::Interval { minutes: 5 };
    assert!(validate_grace_minutes(&interval, Some(30)).is_err());
}

#[test]
fn stored_grace_round_trips() {
    let weekday = Schedule::Cron {
        expr: "0 9 * * 1-5".to_owned(),
    };
    assert_eq!(compute_grace_seconds(&weekday, Some(0)), 120);
    assert_eq!(compute_grace_seconds(&weekday, Some(45)), 45 * 60);
}

#[test]
fn on_time_tick_is_not_a_miss_with_zero_grace() {
    let daily = Schedule::Cron {
        expr: "0 9 * * *".to_owned(),
    };
    let grace = compute_grace_seconds(&daily, Some(0));
    assert_eq!(classify_dispatch_lateness(20, grace), DispatchKind::OnTime);
    assert!(catch_up_allowed(false, 20, grace));
}
