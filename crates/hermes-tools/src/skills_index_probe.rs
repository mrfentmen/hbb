//! Skills index freshness probe, ported from
//! `scripts/ci/skills_index_probe.py` @ a6d60ed.
//!
//! The CI workflow downloads the live `/docs/api/skills-index.json` and runs
//! the probe; its `status=`/`detail=`/`summary=` lines are appended to
//! `$GITHUB_OUTPUT`. Every verdict exits 0 upstream so the issue step decides.
//!
//! Rules (upstream docstring + `evaluate`):
//! - `degraded` when the index is more than [`MAX_AGE_HOURS`] old, a major
//!   source collapsed below its [`SOURCE_FLOORS`] entry, or the total falls
//!   under [`MIN_TOTAL`].
//! - `parse-failed` covers an unreadable file or bad JSON.
//! - `invalid-shape` covers a decoded index whose `skills` is not a list.
//!
//! DOCUMENTED DIVERGENCES:
//! - Timestamp parsing uses RFC 3339 (`chrono::DateTime::parse_from_rfc3339`)
//!   plus `T`/space and `Z`/`+00:00` fallbacks. Python `fromisoformat`
//!   accepts a wider grammar; anything unparseable here skips only the age
//!   check, exactly like the upstream `except (TypeError, ValueError)` path.
//!   Naive timestamps (no offset) never parse here, so they skip the age
//!   check, matching the upstream naive-minus-aware `TypeError` path.
//! - `str(value)` rendering for non-string `source`/`generated_at` values:
//!   `None` renders as `"None"`, bools as `"True"`/`"False"`, numbers plain,
//!   strings verbatim, arrays/objects as compact JSON. Only the string case
//!   is exercised upstream.
//! - Non-object entries inside `skills` count as empty source instead of
//!   raising `AttributeError` (upstream would crash; the probe must stay
//!   total and exit 0).
//! - Non-numeric `skill_count` counts as `0` (fail-closed `degraded`) instead
//!   of raising `TypeError` on `<`.
//! - `parse-failed` detail text comes from `std::io`/`serde_json`, not
//!   CPython's `json`; the `"detail=JSON decode error: "` prefix is stable,
//!   the text after it is engine-specific.
//! - `invalid-shape` type names map `serde_json` types to Python names:
//!   object `dict`, string `str`, int `int`, float `float`, bool `bool`,
//!   null `NoneType`.

use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// Maximum index age before `degraded` (hours).
pub const MAX_AGE_HOURS: u32 = 26;

/// Minimum total skills before `degraded`.
pub const MIN_TOTAL: i64 = 1500;

/// Per-source floors, in upstream iteration order. `skills.sh` counts both
/// `skills.sh` and `skills-sh` keys; see [`evaluate`].
pub const SOURCE_FLOORS: [(&str, i64); 6] = [
    ("skills.sh", 100),
    ("lobehub", 100),
    ("clawhub", 50),
    ("official", 50),
    ("github", 30),
    ("browse-sh", 50),
];

/// Flatten remote text for `$GITHUB_OUTPUT`, where a newline starts a new
/// `key=value`. Upstream `_one_line`.
pub fn one_line(s: &str) -> String {
    s.replace('\r', " ").replace('\n', " ")
}

/// Python `str(value)` rendering for a JSON value, then [`one_line`].
fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_default()
        }
    }
}

/// [`one_line`] applied to a JSON value's Python-`str` rendering.
pub fn one_line_value(value: &Value) -> String {
    one_line(&value_to_string(value))
}

/// Python `type(value).__name__` for the `invalid-shape` detail line.
fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Remove the colon from a trailing `+HH:MM`/`-HH:MM` offset for `%z`.
fn strip_tz_colon(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 6 && b[b.len() - 3] == b':' {
        let sign = b[b.len() - 6];
        if sign == b'+' || sign == b'-' {
            let mut out = s.to_string();
            out.remove(s.len() - 3);
            return out;
        }
    }
    s.to_string()
}

/// Parse an aware timestamp; `None` means skip only the age check.
fn parse_aware(s: &str) -> Option<DateTime<Utc>> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.with_timezone(&Utc));
    }
    // Lowercase `z` suffix Python accepts; RFC 3339 wants uppercase.
    if t.ends_with('Z') || t.ends_with('z') {
        let with_offset = format!("{}+00:00", &t[..t.len() - 1]);
        if let Ok(dt) = DateTime::parse_from_rfc3339(&with_offset) {
            return Some(dt.with_timezone(&Utc));
        }
    }
    // Space separator instead of `T`.
    if !t.contains('T') && t.contains(' ') {
        let with_t = t.replacen(' ', "T", 1);
        if let Ok(dt) = DateTime::parse_from_rfc3339(&with_t) {
            return Some(dt.with_timezone(&Utc));
        }
    }
    // Colonless-offset fallback for space/`T` variants Python accepts.
    let no_colon = strip_tz_colon(t);
    if no_colon != t {
        for fmt in [
            "%Y-%m-%dT%H:%M:%S%.f%z",
            "%Y-%m-%dT%H:%M%z",
            "%Y-%m-%d %H:%M:%S%.f%z",
            "%Y-%m-%d %H:%M%z",
        ] {
            if let Ok(dt) = DateTime::parse_from_str(&no_colon, fmt) {
                return Some(dt.with_timezone(&Utc));
            }
        }
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(t, fmt) {
            return Some(dt.with_timezone(&Utc));
        }
    }
    None
}

/// Hours from `generated_at` to `now`; `None` skips only the age check.
fn age_hours(generated_at: Option<&Value>, now: DateTime<Utc>) -> Option<f64> {
    let s = generated_at?.as_str()?;
    let parsed = parse_aware(s)?;
    Some((now.timestamp_millis() - parsed.timestamp_millis()) as f64 / 3_600_000.0)
}

fn extract_total(data: &Value) -> i64 {
    match data.get("skill_count") {
        None => 0,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u.min(i64::MAX as u64) as i64
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                0
            }
        }
        Some(_) => 0,
    }
}

/// Return the `key=value` output lines for a decoded index.
/// Upstream `evaluate`.
pub fn evaluate(data: &Value, now: DateTime<Utc>) -> Vec<String> {
    let generated_raw = match data.get("generated_at") {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => value_to_string(v),
    };
    let total = extract_total(data);
    let empty = Value::Array(Vec::new());
    let skills = data.get("skills").unwrap_or(&empty);
    // Upstream default is `[]`, so a missing key is an empty list. Only a
    // present non-list is `invalid-shape`. `None` here means missing.
    let list = skills.as_array();
    if data.get("skills").is_some() && list.is_none() {
        let got = python_type_name(skills);
        return vec![
            "status=invalid-shape".to_string(),
            format!("detail=skills field is not a list (got {got})"),
        ];
    }
    let items: &[Value] = match list {
        Some(v) => v.as_slice(),
        None => &[],
    };

    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in items {
        let src = match item {
            Value::Object(map) => match map.get("source") {
                None => String::new(),
                Some(Value::String(s)) => one_line(s),
                Some(v) => one_line_value(v),
            },
            _ => String::new(),
        };
        if !counts.contains_key(&src) {
            order.push(src.clone());
        }
        *counts.entry(src).or_insert(0) += 1;
    }

    let mut issues: Vec<String> = Vec::new();
    if let Some(age) = age_hours(data.get("generated_at"), now) {
        if age > f64::from(MAX_AGE_HOURS) {
            issues.push(format!("Index is {age:.1}h old (limit {MAX_AGE_HOURS}h)"));
        }
    }
    for (src, floor) in SOURCE_FLOORS {
        let mut count = counts.get(src).copied().unwrap_or(0) as i64;
        if src == "skills.sh" {
            count = counts.get("skills.sh").copied().unwrap_or(0) as i64
                + counts.get("skills-sh").copied().unwrap_or(0) as i64;
        }
        if count < floor {
            issues.push(format!("{src}: {count} < {floor}"));
        }
    }
    if total < MIN_TOTAL {
        issues.push(format!("total skills: {total} < {MIN_TOTAL}"));
    }

    if !issues.is_empty() {
        // GITHUB_OUTPUT doesn't allow newlines without explicit delimiter.
        return vec![
            "status=degraded".to_string(),
            format!("detail={}", issues.join("; ")),
        ];
    }
    let mut ranked: Vec<(String, usize)> = order
        .into_iter()
        .map(|k| {
            let c = counts.get(&k).copied().unwrap_or(0);
            (k, c)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    ranked.truncate(8);
    let by_summary = ranked
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ");
    vec![
        "status=ok".to_string(),
        format!(
            "detail=Index OK \u{2014} {total} skills, generated {}",
            one_line(&generated_raw)
        ),
        format!("summary={by_summary}"),
    ]
}

/// Judge a saved `skills-index.json` file. File-read and JSON errors become
/// `parse-failed`; the verdict still exits 0 upstream. Upstream `judge_file`.
/// Reads with a UTF-8 BOM stripped (`utf-8-sig`).
pub fn judge_file(path: &Path, now: DateTime<Utc>) -> Vec<String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            return vec![
                "status=parse-failed".to_string(),
                format!("detail=JSON decode error: {}", one_line(&e.to_string())),
            ];
        }
    };
    let content: &[u8] = if bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF
    {
        &bytes[3..]
    } else {
        &bytes
    };
    let text = match std::str::from_utf8(content) {
        Ok(t) => t,
        Err(e) => {
            return vec![
                "status=parse-failed".to_string(),
                format!("detail=JSON decode error: {}", one_line(&e.to_string())),
            ];
        }
    };
    let data: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            return vec![
                "status=parse-failed".to_string(),
                format!("detail=JSON decode error: {}", one_line(&e.to_string())),
            ];
        }
    };
    evaluate(&data, now)
}
