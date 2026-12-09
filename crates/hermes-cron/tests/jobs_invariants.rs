//! Parity tests for `cron/jobs_invariants.py` @ a6d60ed.
//!
//! Upstream: module body plus call sites `cron/jobs.py:1842-1843,2101-2111`;
//! no dedicated upstream test file. Executable check deferred to CI (RULES §0.1).

use hermes_cron::jobs_invariants::{
    normalize_grace_minutes_value, normalize_timezone_value, script_is_command_line,
    validate_job_mode_invariants, validate_schedule_knobs, NO_AGENT_WITHOUT_SCRIPT_ERROR,
};
use serde_json::json;

fn resolver(dir: &std::path::Path) -> impl Fn(&str) -> bool + '_ {
    move |s: &str| {
        let p = std::path::Path::new(s);
        if p.is_absolute() {
            p.is_file()
        } else {
            dir.join(s).is_file()
        }
    }
}

#[test]
fn both_monitors_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let e = validate_job_mode_invariants(
        Some("m.sh"),
        Some("https://x"),
        false,
        Some("s.sh"),
        "/h/scripts",
        resolver(dir.path()),
    )
    .unwrap_err();
    assert!(e.to_string().contains("mutually exclusive"), "{e}");
}

#[test]
fn monitor_with_no_agent_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let e = validate_job_mode_invariants(
        Some("m.sh"),
        None,
        true,
        Some("s.sh"),
        "/h/scripts",
        resolver(dir.path()),
    )
    .unwrap_err();
    assert!(e.to_string().contains("cannot be combined"), "{e}");
}

#[test]
fn no_agent_needs_script() {
    let dir = tempfile::tempdir().unwrap();
    let e =
        validate_job_mode_invariants(None, None, true, None, "/h/scripts", resolver(dir.path()))
            .unwrap_err();
    assert_eq!(e.to_string(), NO_AGENT_WITHOUT_SCRIPT_ERROR);
    assert!(validate_job_mode_invariants(
        None,
        None,
        true,
        Some("s.sh"),
        "/h/scripts",
        resolver(dir.path())
    )
    .is_ok());
}

#[test]
fn command_line_script_rejected_names_scripts_dir() {
    let dir = tempfile::tempdir().unwrap();
    let e = validate_job_mode_invariants(
        None,
        None,
        false,
        Some("echo hi"),
        "/h/scripts",
        resolver(dir.path()),
    )
    .unwrap_err();
    let msg = e.to_string();
    assert!(msg.contains("not a shell command line"), "{msg}");
    assert!(msg.contains("/h/scripts"), "{msg}");
}

#[test]
fn plain_missing_filename_stays_creatable() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!script_is_command_line("missing.sh", resolver(dir.path())));
    assert!(validate_job_mode_invariants(
        None,
        None,
        false,
        Some("missing.sh"),
        "/h/scripts",
        resolver(dir.path())
    )
    .is_ok());
}

#[test]
fn whitespace_script_with_real_file_passes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("echo hi"), "x\n").unwrap();
    assert!(!script_is_command_line("echo hi", resolver(dir.path())));
}

#[test]
fn timezone_normalize() {
    assert_eq!(normalize_timezone_value(&json!(null)).unwrap(), None);
    assert_eq!(normalize_timezone_value(&json!("")).unwrap(), None);
    assert_eq!(
        normalize_timezone_value(&json!("Asia/Hong_Kong")).unwrap(),
        Some("Asia/Hong_Kong".to_owned())
    );
    let e = normalize_timezone_value(&json!("Nope/Zone")).unwrap_err();
    assert!(e.to_string().contains("Unknown timezone"), "{e}");
    let e = normalize_timezone_value(&json!(42)).unwrap_err();
    assert!(e.to_string().contains("IANA"), "{e}");
}

#[test]
fn grace_normalize() {
    assert_eq!(normalize_grace_minutes_value(&json!(null)).unwrap(), None);
    assert_eq!(normalize_grace_minutes_value(&json!("  ")).unwrap(), None);
    assert_eq!(
        normalize_grace_minutes_value(&json!("30")).unwrap(),
        Some(30)
    );
    assert_eq!(normalize_grace_minutes_value(&json!(0)).unwrap(), Some(0));
    assert_eq!(
        normalize_grace_minutes_value(&json!(30.0)).unwrap(),
        Some(30)
    );
    assert!(normalize_grace_minutes_value(&json!(true)).is_err());
    assert!(normalize_grace_minutes_value(&json!("abc")).is_err());
    assert!(normalize_grace_minutes_value(&json!(30.5)).is_err());
    let e = normalize_grace_minutes_value(&json!(2000)).unwrap_err();
    assert!(e.to_string().contains("between 0 and 1440"), "{e}");
}

#[test]
fn grace_refused_on_non_cron() {
    let e = validate_schedule_knobs("interval", &json!(null), &json!(30)).unwrap_err();
    assert!(e.to_string().contains("'interval'"), "{e}");
    assert!(validate_schedule_knobs("cron", &json!(null), &json!(30)).is_ok());
    assert!(validate_schedule_knobs("once", &json!(null), &json!(null)).is_ok());
}
