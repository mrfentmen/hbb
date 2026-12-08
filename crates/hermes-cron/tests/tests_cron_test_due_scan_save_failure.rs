//! Inventory key: `tests.cron.test_due_scan_save_failure`
//! Upstream case source: `tests/cron/test_due_scan_save_failure.py` @ a6d60ed.
//!
//! Store-health degradation and recovery need the later store package. The
//! one-shot grace that decides whether the skipped fire is still due is
//! pinned here with the upstream clock.

use chrono::{DateTime, Duration, TimeZone, Utc};
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::{compute_next_run, Schedule, ONESHOT_GRACE_SECONDS};

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 18, 4, 22, 3).unwrap()
}

fn zone() -> ZoneContext {
    ZoneContext::default()
}

#[test]
fn skipped_oneshot_is_still_due_inside_its_grace() {
    let schedule = Schedule::Once {
        run_at: fixed_now().to_rfc3339(),
    };
    assert!(
        compute_next_run(&schedule, None, fixed_now(), zone())
            .unwrap()
            .is_some()
    );
    let shortly_after = fixed_now() + Duration::seconds(ONESHOT_GRACE_SECONDS - 1);
    assert!(
        compute_next_run(&schedule, None, shortly_after, zone())
            .unwrap()
            .is_some()
    );
}

#[test]
fn oneshot_missed_while_writable_is_retired() {
    let schedule = Schedule::Once {
        run_at: fixed_now().to_rfc3339(),
    };
    let after_outage = fixed_now() + Duration::minutes(10);
    assert!(
        compute_next_run(&schedule, None, after_outage, zone())
            .unwrap()
            .is_none(),
        "a one-shot 10m past its instant is no longer due"
    );
}
