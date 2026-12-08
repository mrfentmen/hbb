//! Inventory key: `tests.cron.test_cron_empty_payload`
//! Upstream case source: `tests/cron/test_cron_empty_payload.py` @ a6d60ed.
//!
//! create_job/update_job rejection and the run-time guard need the later job
//! store and scheduler packages. The effective-payload normalization those
//! cases feed is pinned here: blank values must normalize to nothing and
//! valid shapes must survive.

use hermes_cron::job_args::{canonical_skills, clean_str_list, normalize_optional_job_value};
use serde_json::json;

#[test]
fn blank_payload_normalizes_to_nothing() {
    assert_eq!(
        clean_str_list(Some(&json!(["   ", "\n\t "]))),
        Vec::<String>::new()
    );
    assert_eq!(
        normalize_optional_job_value(Some(&json!("   ")), false),
        None
    );
    assert_eq!(
        canonical_skills(None, Some(&json!(["", "  "]))),
        Vec::<String>::new()
    );
}

#[test]
fn script_only_job_keeps_its_script() {
    assert_eq!(
        normalize_optional_job_value(Some(&json!("w.sh")), false),
        Some("w.sh".to_owned())
    );
}

#[test]
fn skills_only_job_keeps_its_skill() {
    assert_eq!(
        canonical_skills(None, Some(&json!(["daily-report"]))),
        vec!["daily-report".to_owned()]
    );
}

#[test]
fn legacy_skill_field_is_canonicalized() {
    assert_eq!(
        canonical_skills(Some("daily-report"), None),
        vec!["daily-report".to_owned()]
    );
}

#[test]
fn duplicate_skills_are_deduplicated_first_wins() {
    assert_eq!(
        canonical_skills(
            None,
            Some(&json!(["daily-report", " daily-report ", "other"]))
        ),
        vec!["daily-report".to_owned(), "other".to_owned()]
    );
}
