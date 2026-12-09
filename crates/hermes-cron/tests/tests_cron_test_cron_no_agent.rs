//! Inventory key: `tests.cron.test_cron_no_agent`
//! Upstream case source: `tests/cron/test_cron_no_agent.py` @ a6d60ed.
//!
//! Script execution and secret-scope cases need the later dispatch package.
//! The create-time script-file contract is ported here and exercised against
//! a real temp scripts directory.

use hermes_cron::job_args::{normalize_optional_job_value, validate_cron_script_path};
use serde_json::json;

#[test]
fn script_must_be_a_file_under_scripts_dir_not_a_shell_command() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();

    let error = validate_cron_script_path(Some("echo CRON_PAYLOAD"), &scripts).unwrap_err();
    assert!(error.contains("Script file not found"), "{error}");
    assert!(error.contains(&scripts.display().to_string()), "{error}");
}

#[test]
fn real_script_file_with_a_space_in_its_name_is_accepted() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("my watchdog.sh"), "echo hi\n").unwrap();

    assert!(validate_cron_script_path(Some("my watchdog.sh"), &scripts).is_ok());
}

#[test]
fn absolute_and_home_relative_scripts_are_refused() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    for raw in ["/etc/passwd", "~/bin/watch.sh"] {
        let error = validate_cron_script_path(Some(raw), &scripts).unwrap_err();
        assert!(error.contains("absolute or home-relative path"), "{error}");
    }
}

#[test]
fn traversal_out_of_scripts_dir_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(home.path().join("evil.sh"), "echo pwned\n").unwrap();

    let error = validate_cron_script_path(Some("../evil.sh"), &scripts).unwrap_err();
    assert!(error.contains("escapes the scripts directory"), "{error}");
}

#[test]
fn blank_script_normalizes_to_no_script() {
    assert_eq!(
        normalize_optional_job_value(Some(&json!("   ")), false),
        None
    );
    assert_eq!(
        normalize_optional_job_value(Some(&json!("w.sh")), false),
        Some("w.sh".to_owned())
    );
}
