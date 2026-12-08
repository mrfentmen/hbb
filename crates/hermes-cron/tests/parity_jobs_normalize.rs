//! Parity tests for `cron/jobs_normalize.py` @ a6d60ed.
//!
//! Upstream has no dedicated unit file for these helpers; cases are derived
//! from the module contract and its callers in `cron/jobs.py` and the pinned
//! `tests/cron/test_cron_context_from.py` /
//! `tests/cron/test_cron_failure_deliver.py` grammar cases.
//! All cases are `unit` tier: pure text/id normalization, no clock or I/O.

use hermes_cron::jobs_normalize::{
    normalize_base_url, normalize_context_from, normalize_failure_deliver,
    normalize_job_optional_text, normalize_str_list,
};
use serde_json::{json, Value};

fn text(value: &Value, strip_trailing_slash: bool) -> Option<String> {
    normalize_job_optional_text(Some(value), strip_trailing_slash)
}

fn from(value: &Value) -> Option<Vec<String>> {
    normalize_context_from(Some(value))
}

fn failure(value: &Value) -> Option<String> {
    normalize_failure_deliver(Some(value))
}

// PARITY: `_normalize_job_optional_text` @ a6d60ed (unit).
#[test]
fn optional_text_strips_and_drops_non_strings() {
    assert_eq!(text(&json!("  gpt-4 \t"), false).as_deref(), Some("gpt-4"));
    assert_eq!(text(&json!("   "), false), None);
    assert_eq!(text(&json!(42), false), None);
    assert_eq!(text(&json!(true), false), None);
    assert_eq!(normalize_job_optional_text(None, false), None);
    // Python str.strip() treats C0 information separators as whitespace.
    assert_eq!(
        text(&json!("\u{001c} x \u{001f}"), false).as_deref(),
        Some("x")
    );
}

// PARITY: `_normalize_base_url` @ a6d60ed (unit).
#[test]
fn base_url_drops_every_trailing_slash_after_stripping() {
    assert_eq!(
        normalize_base_url(Some(&json!("  https://host///  "))).as_deref(),
        Some("https://host")
    );
    assert_eq!(
        normalize_base_url(Some(&json!(" https://host/a/ "))).as_deref(),
        Some("https://host/a")
    );
    assert_eq!(normalize_base_url(Some(&json!("  /  "))), None);
    assert_eq!(normalize_base_url(Some(&json!(7))), None);
}

// PARITY: `_normalize_str_list` @ a6d60ed (unit).
#[test]
fn str_list_drops_blanks_and_stringifies_scalars() {
    let items = json!(["  a ", "", "  ", 7, true, null]);
    assert_eq!(
        normalize_str_list(&items),
        Some(vec!["a".into(), "7".into(), "True".into(), "None".into()])
    );
    assert_eq!(normalize_str_list(&json!(["", "   "])), None);
    assert_eq!(normalize_str_list(&json!([])), None);
    assert_eq!(normalize_str_list(&json!(12)), None);
    // Python iterates a bare string character by character.
    assert_eq!(
        normalize_str_list(&json!("ab")),
        Some(vec!["a".into(), "b".into()])
    );
}

// PARITY: `_normalize_context_from` @ a6d60ed (unit); the string case is
// pinned in tests/cron/test_cron_context_from.py (create with context_from id).
#[test]
fn context_from_accepts_one_id_or_a_list_only() {
    assert_eq!(from(&json!(" job-a ")), Some(vec!["job-a".into()]));
    assert_eq!(
        from(&json!([" a ", "", 12])),
        Some(vec!["a".into(), "12".into()])
    );
    assert_eq!(from(&json!([])), None);
    assert_eq!(from(&json!(12)), None);
    assert_eq!(from(&json!({"id": "a"})), None);
}

// PARITY: `_normalize_failure_deliver` @ a6d60ed (unit); list flattening is
// pinned in tests/cron/test_cron_failure_deliver.py (legacy list value).
#[test]
fn failure_deliver_flattens_lists_and_trims_text() {
    let list = json!([" slack:A ", "", "telegram:1"]);
    assert_eq!(failure(&list).as_deref(), Some("slack:A,telegram:1"));
    assert_eq!(failure(&json!("  local  ")).as_deref(), Some("local"));
    assert_eq!(failure(&json!(["", "  "])), None);
    assert_eq!(failure(&json!(42)), None);
}
