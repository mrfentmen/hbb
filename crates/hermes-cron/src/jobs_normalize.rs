//! Normalizers for `create_job` / `update_job` text and id-list fields.
//!
//! PARITY: `cron/jobs_normalize.py` @ a6d60ed (moved from `cron/jobs.py`
//! unchanged). Inputs are JSON values, the Rust form of upstream's `Any`.

use serde_json::Value;

/// Python's `str.strip()` also treats the C0 information separators as space.
fn py_strip(value: &str) -> &str {
    value.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{001c}' | '\u{001d}' | '\u{001e}' | '\u{001f}')
    })
}

/// Python's `str()` on a JSON scalar, as used by the list normalizers.
/// Job ids and delivery targets are scalars; nested JSON is compact-serialized.
fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

fn normalize_items(items: impl IntoIterator<Item = String>) -> Option<Vec<String>> {
    let kept: Vec<String> = items
        .into_iter()
        .map(|item| py_strip(&item).to_string())
        .filter(|item| !item.is_empty())
        .collect();
    (!kept.is_empty()).then_some(kept)
}

/// `_normalize_job_optional_text` (`cron/jobs_normalize.py:5-10`).
/// Non-strings become `None`; blanks become `None` after stripping.
pub fn normalize_job_optional_text(
    value: Option<&Value>,
    strip_trailing_slash: bool,
) -> Option<String> {
    let text = py_strip(str_value(value?)?);
    let text = if strip_trailing_slash {
        text.trim_end_matches('/')
    } else {
        text
    };
    (!text.is_empty()).then_some(text.to_string())
}

fn str_value(value: &Value) -> Option<&str> {
    match value {
        Value::String(s) => Some(s),
        _ => None,
    }
}

/// `_normalize_base_url` (`cron/jobs_normalize.py:13-15`).
pub fn normalize_base_url(value: Option<&Value>) -> Option<String> {
    normalize_job_optional_text(value, true)
}

/// `_normalize_str_list` (`cron/jobs_normalize.py:17-20`).
/// A bare string is iterated one character at a time, as in Python.
pub fn normalize_str_list(items: &Value) -> Option<Vec<String>> {
    match items {
        Value::Array(values) => normalize_items(values.iter().map(py_str)),
        Value::String(s) => normalize_items(s.chars().map(|c| c.to_string())),
        _ => None,
    }
}

/// `_normalize_context_from` (`cron/jobs_normalize.py:22-26`).
/// One id or a list of ids; anything else is `None`.
pub fn normalize_context_from(value: Option<&Value>) -> Option<Vec<String>> {
    match value? {
        Value::String(s) => normalize_items(std::iter::once(s.to_string())),
        Value::Array(values) => normalize_items(values.iter().map(py_str)),
        _ => None,
    }
}

/// `_normalize_failure_deliver` (`cron/jobs_normalize.py:29-35`).
/// Lists are flattened with commas like the tool layer's `deliver` grammar;
/// validation stays at resolution time.
pub fn normalize_failure_deliver(value: Option<&Value>) -> Option<String> {
    let value = value?;
    if matches!(value, Value::Array(_)) {
        normalize_str_list(value).map(|parts| parts.join(","))
    } else {
        normalize_job_optional_text(Some(value), false)
    }
}
