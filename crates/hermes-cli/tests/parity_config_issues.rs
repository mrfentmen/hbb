//! Rust parity tests for `hermes_cli.config_issues` @ a6d60ed.
//!
//! // PARITY: hermes_cli/config_issues.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the record shape.

use hermes_cli::{push_issue, ConfigIssue};

// TIER: unit — an issue record carries severity, message and hint verbatim.
#[test]
fn unit_config_issue_record() {
    let issue = ConfigIssue::new("warning", "bad key", "use --force");
    assert_eq!(issue.severity, "warning");
    assert_eq!(issue.message, "bad key");
    assert_eq!(issue.hint, "use --force");
}

// TIER: unit — push_issue appends in call order and does not disturb earlier records.
#[test]
fn unit_push_issue_appends() {
    let mut issues = Vec::new();
    push_issue(&mut issues, "error", "first", "fix one");
    push_issue(&mut issues, "warning", "second", "fix two");
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0], ConfigIssue::new("error", "first", "fix one"));
    assert_eq!(issues[1], ConfigIssue::new("warning", "second", "fix two"));
    assert!(issues[0].severity != issues[1].severity);
}
