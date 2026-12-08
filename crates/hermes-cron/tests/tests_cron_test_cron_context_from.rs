//! Inventory key: `tests.cron.test_cron_context_from`
//! Upstream case source: `tests/cron/test_cron_context_from.py` @ a6d60ed.
//!
//! Prompt assembly and the job store belong to later packages. The stored
//! `context_from` normalization and the reserved `self` continuity flag are
//! the real helpers those cases drive.

use hermes_cron::job_args::{apply_continuity, clean_str_list, validate_context_from_refs};
use serde_json::json;

#[test]
fn create_job_with_context_from_string() {
    assert_eq!(
        clean_str_list(Some(&json!("a1b2c3d4e5f6"))),
        vec!["a1b2c3d4e5f6".to_owned()]
    );
}

#[test]
fn create_continuity_false_is_noop() {
    assert_eq!(apply_continuity(None, false), None);
}

#[test]
fn create_continuity_combines_with_context_from() {
    assert_eq!(
        apply_continuity(Some(&json!("upstream-id")), true),
        Some(vec!["upstream-id".to_owned(), "self".to_owned()])
    );
}

#[test]
fn update_continuity_true_adds_self() {
    assert_eq!(
        apply_continuity(None, true),
        Some(vec!["self".to_owned()])
    );
}

#[test]
fn update_continuity_false_removes_self_preserves_others() {
    assert_eq!(
        apply_continuity(Some(&json!(["self", "upstream-id"])), false),
        Some(vec!["upstream-id".to_owned()])
    );
}

#[test]
fn update_continuity_true_is_idempotent() {
    assert_eq!(
        apply_continuity(Some(&json!("SELF")), true),
        Some(vec!["SELF".to_owned()])
    );
}

#[test]
fn self_case_insensitive_is_never_a_store_lookup() {
    let refs = vec!["SELF".to_owned()];
    let exists = |id: &str| id == "upstream-id";
    assert_eq!(validate_context_from_refs(&refs, &exists), None);
}

#[test]
fn missing_context_job_is_reported() {
    let refs = vec!["upstream-id".to_owned()];
    let exists = |_id: &str| false;
    let error = validate_context_from_refs(&refs, &exists).expect("missing ref");
    assert!(
        error.contains("context_from job 'upstream-id' not found"),
        "{error}"
    );
}
