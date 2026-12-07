//! The issue record config validation emits.
//!
//! PARITY: hermes_cli/config_issues.py @ a6d60ed (`ConfigIssue`, `_issue`).
//! PORT SEAM: Python's dataclass becomes a plain struct; `_issue` appends to
//! a caller-owned `Vec` instead of mutating a `list` in place implicitly.

/// A detected config structure problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigIssue {
    /// `"error"` or `"warning"`.
    pub severity: String,
    pub message: String,
    pub hint: String,
}

impl ConfigIssue {
    pub fn new(severity: &str, message: &str, hint: &str) -> Self {
        Self {
            severity: severity.to_string(),
            message: message.to_string(),
            hint: hint.to_string(),
        }
    }
}

/// Append an issue to the caller's list.
pub fn push_issue(issues: &mut Vec<ConfigIssue>, severity: &str, message: &str, hint: &str) {
    issues.push(ConfigIssue::new(severity, message, hint));
}
