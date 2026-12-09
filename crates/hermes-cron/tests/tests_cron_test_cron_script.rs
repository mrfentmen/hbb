//! Inventory key: `tests.cron.test_cron_script`
//! Upstream case source: `tests/cron/test_cron_script.py` @ a6d60ed.
//!
//! Subprocess execution and interpreter selection are dispatch-package
//! concerns. The stale one-shot guard and the script-file path contract are
//! pinned here against the upstream inputs.

use chrono::{DateTime, Duration, TimeZone, Utc};
use hermes_cron::job_args::validate_cron_script_path;
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::{compute_next_run, Schedule};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 18, 4, 30, 0).unwrap()
}

fn utc_zone() -> ZoneContext {
    ZoneContext {
        profile_zone: Some("UTC".parse().unwrap()),
        ..Default::default()
    }
}

#[test]
fn stale_past_one_shot_is_not_scheduled() {
    let stale = now() - Duration::minutes(5);
    let schedule = Schedule::Once {
        run_at: stale.to_rfc3339(),
    };
    assert!(
        compute_next_run(&schedule, None, now(), utc_zone())
            .unwrap()
            .is_none(),
        "a one-shot 5m past its instant must not fire"
    );
}

#[test]
fn recent_one_shot_is_still_scheduled() {
    let recent = now() - Duration::seconds(5);
    let schedule = Schedule::Once {
        run_at: recent.to_rfc3339(),
    };
    assert!(
        compute_next_run(&schedule, None, now(), utc_zone())
            .unwrap()
            .is_some(),
        "within the one-shot grace the instant still fires"
    );
}

#[test]
fn script_relative_path_is_resolved_inside_the_scripts_dir() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("test.py"), "print('hello from script')\n").unwrap();

    assert!(validate_cron_script_path(Some("test.py"), &scripts).is_ok());
}

#[test]
fn missing_script_names_the_profile_scripts_dir() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();

    let error =
        validate_cron_script_path(Some("copied-from-other-profile.py"), &scripts).unwrap_err();
    assert!(error.contains("Script file not found"), "{error}");
    assert!(error.contains(&scripts.display().to_string()), "{error}");
}
