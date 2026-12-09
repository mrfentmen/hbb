//! Parity tests for `cron/dispatch_hold.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_oneshot_due_during_drain_hold.py` — a one-shot
//! due during a gateway-drain hold fires once when dispatch resumes; a hold
//! whose gateway never came back, or a reminder due hours into an endless
//! external drain, still retires. Executable check deferred to CI (RULES §0.1).

use std::fs;

use hermes_cron::dispatch_hold::{
    grace_starts_at, note_dispatching, note_held, note_held_profiles, read, DispatchHold,
    FILE_NAME, MAX_EXTENSION_SECONDS, TICK_SLACK_SECONDS,
};
use serde_json::json;

fn fresh_store() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let cron_dir = tmp.path().join("cron");
    fs::create_dir_all(&cron_dir).unwrap();
    note_dispatching(&cron_dir);
    (tmp, cron_dir)
}

fn stamp(cron_dir: &std::path::Path, since: f64, last: f64) {
    fs::write(
        cron_dir.join(FILE_NAME),
        serde_json::to_string(&json!({"since": since, "last": last})).unwrap(),
    )
    .unwrap();
}

#[test]
fn read_tolerates_bom_and_extra_keys_but_not_bad_values() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(FILE_NAME);
    fs::write(
        &path,
        "\u{feff}{\"since\": 1000, \"last\": 2000.5, \"extra\": true}",
    )
    .unwrap();
    assert_eq!(
        read(tmp.path()),
        Some(DispatchHold {
            since: 1000.0,
            last: 2000.5
        })
    );
    assert_eq!(
        serde_json::to_value(read(tmp.path()).unwrap()).unwrap(),
        json!({"since": 1000.0, "last": 2000.5})
    );

    fs::write(&path, "{\"since\": \"oops\", \"last\": 1}").unwrap();
    assert_eq!(read(tmp.path()), None);
    fs::write(&path, "{\"since\": 1}").unwrap();
    assert_eq!(read(tmp.path()), None);
    fs::write(&path, "not json").unwrap();
    assert_eq!(read(tmp.path()), None);
    fs::remove_file(&path).unwrap();
    assert_eq!(read(tmp.path()), None);
}

#[test]
fn note_held_keeps_first_stamp_and_refreshes_last() {
    let (_tmp, cron_dir) = fresh_store();
    note_held(&cron_dir, 1000.0);
    assert_eq!(
        read(&cron_dir),
        Some(DispatchHold {
            since: 1000.0,
            last: 1000.0
        })
    );
    note_held(&cron_dir, 1060.0);
    assert_eq!(
        read(&cron_dir),
        Some(DispatchHold {
            since: 1000.0,
            last: 1060.0
        })
    );
}

#[test]
fn a_failed_mid_drain_write_cannot_reset_since() {
    let (_tmp, cron_dir) = fresh_store();
    note_held(&cron_dir, 1000.0);
    // The store disappears mid-drain: the tick's write fails silently.
    fs::remove_dir_all(&cron_dir).unwrap();
    note_held(&cron_dir, 1060.0);
    assert!(!cron_dir.join(FILE_NAME).exists());
    // A later tick succeeds; `since` still comes from this process's memory,
    // not from the lost sidecar.
    fs::create_dir_all(&cron_dir).unwrap();
    note_held(&cron_dir, 1120.0);
    assert_eq!(
        read(&cron_dir),
        Some(DispatchHold {
            since: 1000.0,
            last: 1120.0
        })
    );
}

#[test]
fn a_new_process_continues_a_recent_hold_and_starts_a_stale_one() {
    let (_tmp, cron_dir) = fresh_store();
    stamp(&cron_dir, 1000.0, 1900.0);
    note_held(&cron_dir, 1960.0);
    assert_eq!(
        read(&cron_dir),
        Some(DispatchHold {
            since: 1000.0,
            last: 1960.0
        })
    );

    note_dispatching(&cron_dir);
    note_held(&cron_dir, 4000.0);
    assert_eq!(
        read(&cron_dir),
        Some(DispatchHold {
            since: 4000.0,
            last: 4000.0
        })
    );
}

#[test]
fn note_held_profiles_stamps_each_profile_store() {
    let tmp = tempfile::tempdir().unwrap();
    let homes = vec![tmp.path().join("one"), tmp.path().join("two")];
    for home in &homes {
        fs::create_dir_all(home.join("cron")).unwrap();
        note_dispatching(&home.join("cron"));
    }
    note_held_profiles(homes.clone(), 1234.0);
    for home in &homes {
        assert_eq!(
            read(&home.join("cron")),
            Some(DispatchHold {
                since: 1234.0,
                last: 1234.0
            })
        );
    }
}

#[test]
fn oneshot_due_during_a_drain_fires_after_the_hold_end() {
    let (_tmp, cron_dir) = fresh_store();
    let t0 = 1_000_000.0;
    note_held(&cron_dir, t0 - 100.0); // the drain began holding dispatch 100s ago
    note_held(&cron_dir, t0); // the ticker is still holding it now
    let due = t0 - 90.0;

    let grace_start = grace_starts_at(&cron_dir, due, 120.0);
    assert_eq!(grace_start, t0 + TICK_SLACK_SECONDS);
    // The next gateway's first tick lands 190s after the due time, past the
    // raw 120s grace, but still inside the grace counted from the hold end.
    assert!(t0 + 100.0 - grace_start <= 120.0);
}

#[test]
fn stale_oneshot_is_retired_when_the_gateway_never_returned() {
    let (_tmp, cron_dir) = fresh_store();
    let t0 = 1_000_000.0;
    note_held(&cron_dir, t0 - (3.0 * 3600.0 + 60.0));
    note_held(&cron_dir, t0 - 3.0 * 3600.0);
    let due = t0 - (3.0 * 3600.0 + 30.0);

    let grace_start = grace_starts_at(&cron_dir, due, 120.0);
    assert_eq!(grace_start, t0 - 3.0 * 3600.0 + TICK_SLACK_SECONDS);
    assert!(t0 - grace_start > 120.0, "reminder must retire");
}

#[test]
fn stale_oneshot_is_retired_during_an_hours_long_live_hold() {
    let (_tmp, cron_dir) = fresh_store();
    let t0 = 1_000_000.0;
    let due = t0 - 5.0 * 3600.0;
    let mut ago = 5.0 * 3600.0;
    while ago >= 60.0 {
        note_held(&cron_dir, t0 - ago);
        ago -= 60.0;
    }

    assert_eq!(grace_starts_at(&cron_dir, due, 120.0), due);
    assert!(t0 - grace_starts_at(&cron_dir, due, 120.0) > 120.0);
}

#[test]
fn grace_extension_bounds_are_inclusive() {
    let tmp = tempfile::tempdir().unwrap();
    let since = 1000.0;
    // At exactly max-extension-minus-grace the hold-start and max-extension
    // lower bounds meet, so both inclusive edges can be asserted at once.
    let last = since + MAX_EXTENSION_SECONDS - 120.0;
    stamp(tmp.path(), since, last);
    let lower = since - 120.0;
    let upper = last + TICK_SLACK_SECONDS;
    for due in [lower, upper] {
        assert_eq!(grace_starts_at(tmp.path(), due, 120.0), upper);
    }
    for due in [lower - 0.1, upper + 0.1] {
        assert_eq!(grace_starts_at(tmp.path(), due, 120.0), due);
    }

    // A longer hold makes the max-extension bound dominate the hold-start
    // bound: a one-shot due hours into an external drain stays stale.
    let late_last = since + MAX_EXTENSION_SECONDS + 120.0;
    stamp(tmp.path(), since, late_last);
    let extension_floor = late_last - MAX_EXTENSION_SECONDS;
    let late_upper = late_last + TICK_SLACK_SECONDS;
    assert_eq!(
        grace_starts_at(tmp.path(), extension_floor - 0.1, 120.0),
        extension_floor - 0.1
    );
    assert_eq!(
        grace_starts_at(tmp.path(), extension_floor, 120.0),
        late_upper
    );

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(grace_starts_at(empty.path(), 2500.0, 120.0), 2500.0);
}
