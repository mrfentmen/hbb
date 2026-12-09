//! Rust parity for `tests/cron/test_jobs_time.py` @ a6d60ed: per-job
//! `timezone` / `grace_minutes` knobs. Executable checks deferred to CI
//! (agent execution disabled per RULES §0.1).

use chrono::{TimeZone, Utc};
use chrono_tz::Tz;
use hermes_cron::{
    grace_seconds_override, normalize_grace_minutes, normalize_timezone, oneshot_instant,
    prune_inherited_knobs, reset_warning_state, zone_for_job, MAX_GRACE_MINUTES,
};
use serde_json::{json, Map, Value};

fn ny() -> Tz {
    "America/New_York".parse().unwrap()
}

fn invalid_job(err: &hermes_cron::CronError) -> &str {
    match err {
        hermes_cron::CronError::InvalidJob(msg) => msg,
        other => panic!("expected InvalidJob, got {other}"),
    }
}

// `TestNormalizeTimezone`

#[test]
fn iana_key_is_stored_canonical() {
    assert_eq!(
        normalize_timezone(&json!("America/New_York")).unwrap(),
        Some("America/New_York".to_owned())
    );
}

#[test]
fn surrounding_whitespace_is_trimmed() {
    assert_eq!(
        normalize_timezone(&json!("  Asia/Hong_Kong  ")).unwrap(),
        Some("Asia/Hong_Kong".to_owned())
    );
}

#[test]
fn empty_means_inherit_the_profile() {
    for value in [Value::Null, json!(""), json!("   ")] {
        assert_eq!(normalize_timezone(&value).unwrap(), None, "{value}");
    }
}

#[test]
fn unknown_zone_is_rejected_before_storage() {
    for value in [
        json!("Mars/Olympus_Mons"),
        json!("not a zone"),
        json!("/etc/passwd"),
    ] {
        let err = normalize_timezone(&value).unwrap_err();
        assert!(invalid_job(&err).contains("Unknown timezone"), "{value}");
    }
}

#[test]
fn non_string_is_rejected() {
    let err = normalize_timezone(&json!(9)).unwrap_err();
    assert!(invalid_job(&err).contains("IANA name"));
}

// `TestGraceMinutesNormalization` — the `0 == False` trap.

#[test]
fn empty_means_use_the_computed_window() {
    for value in [Value::Null, json!(""), json!("  ")] {
        assert_eq!(normalize_grace_minutes(&value).unwrap(), None, "{value}");
    }
}

#[test]
fn zero_is_a_real_value_not_unset() {
    assert_eq!(normalize_grace_minutes(&json!(0)).unwrap(), Some(0));
    assert_eq!(normalize_grace_minutes(&json!("0")).unwrap(), Some(0));
    assert!(normalize_grace_minutes(&json!(0)).unwrap().is_some());
}

#[test]
fn upper_bound_is_one_day() {
    assert_eq!(
        normalize_grace_minutes(&json!(MAX_GRACE_MINUTES)).unwrap(),
        Some(MAX_GRACE_MINUTES)
    );
    let err = normalize_grace_minutes(&json!(MAX_GRACE_MINUTES + 1)).unwrap_err();
    assert!(invalid_job(&err).contains("between"));
}

#[test]
fn negative_is_rejected() {
    let err = normalize_grace_minutes(&json!(-1)).unwrap_err();
    assert!(invalid_job(&err).contains("between"));
}

#[test]
fn booleans_are_rejected() {
    for value in [json!(true), json!(false)] {
        let err = normalize_grace_minutes(&value).unwrap_err();
        assert!(invalid_job(&err).contains("boolean"), "{value}");
    }
}

#[test]
fn non_numeric_is_rejected() {
    for value in [json!("soon"), json!("1.5"), json!([30])] {
        let err = normalize_grace_minutes(&value).unwrap_err();
        assert!(invalid_job(&err).contains("grace_minutes"), "{value}");
    }
}

#[test]
fn fractional_float_is_rejected() {
    let err = normalize_grace_minutes(&json!(1.5)).unwrap_err();
    assert!(invalid_job(&err).contains("whole number"));
}

// `TestZoneForJob`

#[test]
fn absent_or_null_inherits_the_profile() {
    reset_warning_state();
    assert_eq!(zone_for_job(&json!({})), None);
    assert_eq!(zone_for_job(&json!({"timezone": null})), None);
    assert_eq!(zone_for_job(&json!({"timezone": ""})), None);
}

#[test]
fn pinned_zone_is_returned() {
    reset_warning_state();
    assert_eq!(
        zone_for_job(&json!({"timezone": "America/New_York"})),
        Some(ny())
    );
}

#[test]
fn accepts_a_bare_zone_name() {
    reset_warning_state();
    assert_eq!(zone_for_job(&json!("America/New_York")), Some(ny()));
}

#[test]
fn corrupt_value_degrades_instead_of_raising() {
    // One bad record must never abort the tick it is scanned in: a second
    // scan of the same value still degrades to the profile zone.
    reset_warning_state();
    let job = json!({"timezone": "Mars/Olympus_Mons"});
    assert_eq!(zone_for_job(&job), None);
    assert_eq!(zone_for_job(&job), None);
    assert_eq!(zone_for_job(&json!("Mars/Olympus_Mons")), None);
}

// `TestGraceSecondsOverride`

#[test]
fn absent_override_defers_to_the_cadence_window() {
    reset_warning_state();
    assert_eq!(grace_seconds_override(&Value::Null), None);
}

#[test]
fn minutes_become_seconds() {
    reset_warning_state();
    assert_eq!(grace_seconds_override(&json!(30)), Some(1800));
}

#[test]
fn zero_override_means_never_catch_up() {
    reset_warning_state();
    assert_eq!(grace_seconds_override(&json!(0)), Some(0));
}

#[test]
fn corrupt_override_is_ignored() {
    reset_warning_state();
    assert_eq!(grace_seconds_override(&json!("tomorrow")), None);
    assert_eq!(grace_seconds_override(&json!("tomorrow")), None);
}

// `TestPruneInheritedKnobs`

#[test]
fn cleared_zone_drops_the_key() {
    let mut record = Map::new();
    record.insert("id".to_owned(), json!("a"));
    record.insert("timezone".to_owned(), json!(""));
    record.insert("grace_minutes".to_owned(), json!(0));
    prune_inherited_knobs(&mut record);
    assert!(!record.contains_key("timezone"));
    // Grace 0 is a value, not an unset key.
    assert_eq!(record.get("grace_minutes"), Some(&json!(0)));
}

#[test]
fn pinned_zone_is_kept() {
    let mut record = Map::new();
    record.insert("timezone".to_owned(), json!("Asia/Hong_Kong"));
    prune_inherited_knobs(&mut record);
    assert_eq!(record.get("timezone"), Some(&json!("Asia/Hong_Kong")));
}

#[test]
fn null_grace_drops_the_key() {
    let mut record = Map::new();
    record.insert("grace_minutes".to_owned(), Value::Null);
    prune_inherited_knobs(&mut record);
    assert!(!record.contains_key("grace_minutes"));
}

// `TestOneshotInstant`

#[test]
fn offsetless_run_at_is_the_jobs_wall_clock() {
    // `09:00` for a New-York job is 09:00 in New York (EDT, UTC-4 in June),
    // not on the host.
    let instant = oneshot_instant(&json!("2026-06-01T09:00:00"), Some(ny())).unwrap();
    assert_eq!(instant, Utc.with_ymd_and_hms(2026, 6, 1, 13, 0, 0).unwrap());
}

#[test]
fn offset_bearing_run_at_is_already_an_instant() {
    let instant = oneshot_instant(&json!("2026-06-01T09:00:00+00:00"), Some(ny())).unwrap();
    assert_eq!(instant, Utc.with_ymd_and_hms(2026, 6, 1, 9, 0, 0).unwrap());
}

#[test]
fn garbage_is_none() {
    reset_warning_state();
    assert_eq!(oneshot_instant(&json!("not-a-time"), Some(ny())), None);
    assert_eq!(oneshot_instant(&Value::Null, Some(ny())), None);
}
