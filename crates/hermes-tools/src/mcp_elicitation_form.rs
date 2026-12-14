//! MCP form elicitation: ask the user for the fields a server's
//! `requestedSchema` names and return schema-valid content.
//!
//! PARITY: `tools/mcp/elicitation_form.py` @ a6d60ed (whole module, 343 lines).
//! The inventory shim `tools/mcp_elicitation_form.py` (34 LOC) is a generated
//! forwarder with no behavior of its own: it re-exports this module
//! (`tools.mcp.elicitation_form`). This file ports the real target.
//!
//! DIVERGENCES:
//! - Python carries the asker through `contextvars`; here it is a
//!   thread-local slot (`bound_form_asker` guard + `current_form_asker`),
//!   mirroring the `clarify` module's callback seam in this crate.
//! - `ask_form` runs the form directly. Upstream wraps the collect in
//!   `approval.human_input_hooks.human_input_request("elicitation")` to record
//!   the outcome for telemetry; that hook lives outside the tools layer, so
//!   the caller records `FormOutcome.action` itself.
//! - `FieldKind` is an enum, not an upstream `kind` string; `kind_str()`
//!   returns the exact upstream string for message parity.
//! - Numbers avoid float round trips the same way upstream's `Decimal` does:
//!   integers parse as exact `i64` (scientific notation accepted, so `"1e3"`
//!   is `1000` and `9007199254740993` survives past 2**53); overflow past
//!   `i64` reports out-of-range. `inf`/`NaN` spellings are rejected as
//!   "not a number", while a finite parse that overflows `f64` (`"1e999"`)
//!   reports "out of range", matching upstream's two messages.
//! - Date validation uses `chrono` (`NaiveDate` / RFC 3339) against the same
//!   regex gates upstream applies first; `str.casefold` is `to_lowercase`
//!   (the YES/NO sets are ASCII).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

use crate::clarify::{MAX_CHOICES, MAX_QUESTIONS};

/// Wrong answers are re-asked this many times before the form is declined.
///
/// PARITY: `MAX_REASKS` (upstream line 30).
pub const MAX_REASKS: u32 = 2;

static EMAIL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").expect("email regex"));
static URI_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:\S+$").expect("uri regex"));
static DATE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("date regex"));
static DATE_TIME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\d{4}-\d{2}-\d{2}[Tt ]\d{2}:\d{2}:\d{2}(\.\d+)?([Zz]|[+-]\d{2}:\d{2})$")
        .expect("date-time regex")
});

const YES: &[&str] = &["yes", "y", "true", "t", "1", "on"];
const NO: &[&str] = &["no", "n", "false", "f", "0", "off"];

fn is_yes(text: &str) -> bool {
    YES.contains(&text.to_lowercase().as_str())
}

fn is_no(text: &str) -> bool {
    NO.contains(&text.to_lowercase().as_str())
}

/// Upstream `kind` strings (`string | number | integer | boolean | enum | multi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    String,
    Number,
    Integer,
    Boolean,
    Enum,
    Multi,
}

impl FieldKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FieldKind::String => "string",
            FieldKind::Number => "number",
            FieldKind::Integer => "integer",
            FieldKind::Boolean => "boolean",
            FieldKind::Enum => "enum",
            FieldKind::Multi => "multi",
        }
    }
}

/// One parsed schema field.
///
/// PARITY: `FormField` (upstream lines 53-63).
#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    pub name: String,
    pub kind: FieldKind,
    pub label: String,
    pub description: String,
    pub required: bool,
    pub default: Option<Value>,
    /// enum/multi: (value, label) pairs in schema order.
    pub options: Vec<(Value, String)>,
    pub spec: Value,
}

/// `enum` (+ legacy `enumNames`) or titled `oneOf`/`anyOf` `const` lists.
///
/// PARITY: `_options` (upstream lines 66-73).
pub fn field_options(spec: &Value) -> Vec<(Value, String)> {
    if let Some(values) = spec.get("enum").and_then(Value::as_array) {
        let names: Vec<String> = match spec.get("enumNames").and_then(Value::as_array) {
            Some(names) => names
                .iter()
                .map(|n| value_text(n).unwrap_or_default())
                .collect(),
            None => Vec::new(),
        };
        return values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let label = names.get(i).cloned().unwrap_or_else(|| value_text(v).unwrap_or_default());
                (v.clone(), label)
            })
            .collect();
    }
    let titled = spec
        .get("oneOf")
        .or_else(|| spec.get("anyOf"))
        .and_then(Value::as_array);
    match titled {
        Some(items) => items
            .iter()
            .filter_map(|c| {
                let value = c.get("const")?.clone();
                let label = c
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| value_text(&value).unwrap_or_default());
                Some((value, label))
            })
            .collect(),
        None => Vec::new(),
    }
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => None,
        _ => Some(v.to_string()),
    }
}

/// Python `str()` spelling for hint text (`True`/`False`, bare strings).
fn py_display(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn spec_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// PARITY: `_field_kind` (upstream lines 76-84).
pub fn field_kind(spec: &Value) -> (FieldKind, Vec<(Value, String)>) {
    if spec.get("type").and_then(Value::as_str) == Some("array") {
        let items = spec.get("items").cloned().unwrap_or(Value::Null);
        let items_obj = if items.is_object() { items } else { Value::Null };
        let empty = Value::Object(Default::default());
        let items_ref = if items_obj.is_object() {
            &items_obj
        } else {
            &empty
        };
        return (FieldKind::Multi, field_options(items_ref));
    }
    let options = field_options(spec);
    if !options.is_empty() {
        return (FieldKind::Enum, options);
    }
    let kind = match spec.get("type").and_then(Value::as_str) {
        Some("number") => FieldKind::Number,
        Some("integer") => FieldKind::Integer,
        Some("boolean") => FieldKind::Boolean,
        _ => FieldKind::String,
    };
    (kind, Vec::new())
}

/// The flat object schema MCP elicitation allows -> fields in declaration order.
///
/// PARITY: `parse_form` (upstream lines 87-100).
pub fn parse_form(schema: &Value) -> Vec<FormField> {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required: Vec<String> = match schema.get("required").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        None => Vec::new(),
    };
    props
        .iter()
        .map(|(name, raw)| {
            let spec = if raw.is_object() {
                raw.clone()
            } else {
                Value::Object(Default::default())
            };
            let (kind, options) = field_kind(&spec);
            let default = match spec.get("default") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.clone()),
            };
            FormField {
                name: name.clone(),
                kind,
                label: spec
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| name.clone()),
                description: spec
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_default(),
                required: required.iter().any(|r| r == name),
                default,
                options,
                spec,
            }
        })
        .collect()
}

/// Short type/constraint hint shown after the field label.
///
/// PARITY: `_hint` (upstream lines 103-122).
pub fn field_hint(f: &FormField) -> String {
    let spec = &f.spec;
    let mut parts: Vec<String> = Vec::new();
    if (f.kind == FieldKind::Enum || f.kind == FieldKind::Multi)
        && f.options.len() > MAX_CHOICES
    {
        let prefix = if f.kind == FieldKind::Multi {
            "one or more of"
        } else {
            "one of"
        };
        let labels: Vec<&str> = f.options.iter().map(|(_, l)| l.as_str()).collect();
        parts.push(format!("{prefix}: {}", labels.join(", ")));
    } else if f.kind == FieldKind::Multi {
        parts.push("pick one or more".to_string());
    }
    if f.kind == FieldKind::Number || f.kind == FieldKind::Integer {
        parts.push(if f.kind == FieldKind::Integer {
            "a whole number".to_string()
        } else {
            "a number".to_string()
        });
        if let Some(min) = spec.get("minimum") {
            parts.push(format!("min {}", py_display(min)));
        }
        if let Some(max) = spec.get("maximum") {
            parts.push(format!("max {}", py_display(max)));
        }
    }
    if let Some(fmt) = spec.get("format").and_then(Value::as_str) {
        parts.push(fmt.to_string());
    }
    if let Some(default) = &f.default {
        parts.push(format!("default: {}", py_display(default)));
    }
    parts.push(if f.required {
        "required".to_string()
    } else {
        "optional, skip to leave blank".to_string()
    });
    parts.join("; ")
}

/// Predefined answer rows, or `None` for open-ended input.
///
/// PARITY: `_choices` (upstream lines 125-130).
pub fn field_choices(f: &FormField) -> Option<Vec<String>> {
    if f.kind == FieldKind::Boolean {
        return Some(vec!["Yes".to_string(), "No".to_string()]);
    }
    if (f.kind == FieldKind::Enum || f.kind == FieldKind::Multi)
        && f.options.len() <= MAX_CHOICES
    {
        return Some(f.options.iter().map(|(_, l)| l.clone()).collect());
    }
    None
}

/// One question the asker surface renders.
#[derive(Debug, Clone, PartialEq)]
pub struct AskQuestion {
    pub qid: String,
    pub question: String,
    pub choices: Option<Vec<String>>,
    pub choices_offered: Option<Vec<String>>,
    pub multi_select: bool,
}

/// The asker's reply: submit outcome plus raw answers keyed by `qid`.
#[derive(Debug, Clone, PartialEq)]
pub struct AskReply {
    pub outcome: String,
    pub answers: HashMap<String, Value>,
}

impl AskReply {
    pub fn submitted(answers: HashMap<String, Value>) -> Self {
        Self {
            outcome: "submitted".to_string(),
            answers,
        }
    }
}

/// PARITY: `_question` (upstream lines 133-141); `qid` added by the batch.
pub fn build_question(f: &FormField, header: &str, error: &str) -> AskQuestion {
    let mut text = f.label.clone();
    if !f.description.is_empty() {
        text.push_str(": ");
        text.push_str(&f.description);
    }
    text.push_str(&format!(" ({})", field_hint(f)));
    if !error.is_empty() {
        text.push_str(&format!("\n⚠ {error}"));
    }
    if !header.is_empty() {
        text = format!("{header}\n\n{text}");
    }
    let choices = field_choices(f);
    AskQuestion {
        qid: String::new(),
        question: text,
        choices_offered: choices.clone(),
        multi_select: f.kind == FieldKind::Multi && choices.is_some(),
        choices,
    }
}

/// Exact label/value first; a case-insensitive match only when exactly one
/// option fits, so `enum: ["US", "us"]` never silently swaps the pick.
///
/// PARITY: `_match_option` (upstream lines 144-153).
pub fn match_option(f: &FormField, text: &str) -> Option<Value> {
    let wanted = text.trim();
    for (value, label) in &f.options {
        if wanted == label || wanted == value_text(value).unwrap_or_default() {
            return Some(value.clone());
        }
    }
    let folded = wanted.to_lowercase();
    let mut hits: Vec<Value> = Vec::new();
    for (value, label) in &f.options {
        let label_hit = label.to_lowercase() == folded;
        let value_hit = value_text(value).unwrap_or_default().to_lowercase() == folded;
        if label_hit || value_hit {
            hits.push(value.clone());
        }
    }
    if hits.len() == 1 {
        hits.into_iter().next()
    } else {
        None
    }
}

fn option_labels(f: &FormField) -> String {
    f.options
        .iter()
        .map(|(_, l)| l.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// PARITY: `_coerce_multi` (upstream lines 156-173).
pub fn coerce_multi(f: &FormField, raw: &Value) -> (Option<Value>, String) {
    let items: Vec<String> = match raw {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(list)) => list
                .iter()
                .map(|v| match v {
                    Value::String(item) => item.trim().to_string(),
                    _ => v.to_string().trim().to_string(),
                })
                .filter(|item| !item.is_empty())
                .collect(),
            _ => s
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
        },
        Value::Array(list) => list
            .iter()
            .map(|v| match v {
                Value::String(item) => item.trim().to_string(),
                _ => v.to_string().trim().to_string(),
            })
            .filter(|item| !item.is_empty())
            .collect(),
        _ => {
            return (None, format!("'{}' is not one of: {}", raw, option_labels(f)));
        }
    };
    let mut values: Vec<Value> = Vec::new();
    for item in &items {
        match match_option(f, item) {
            Some(v) => values.push(v),
            None => return (None, format!("'{item}' is not one of: {}", option_labels(f))),
        }
    }
    if let Some(min) = f.spec.get("minItems").and_then(spec_int) {
        if (values.len() as i64) < min {
            return (None, format!("pick at least {}", f.spec["minItems"]));
        }
    }
    if let Some(max) = f.spec.get("maxItems").and_then(spec_int) {
        if (values.len() as i64) > max {
            return (None, format!("pick at most {}", f.spec["maxItems"]));
        }
    }
    (Some(Value::Array(values)), String::new())
}

fn is_nonfinite_literal(text: &str) -> bool {
    matches!(
        text.trim().to_lowercase().as_str(),
        "inf" | "+inf" | "-inf" | "infinity" | "+infinity" | "-infinity" | "nan" | "+nan" | "-nan"
    )
}

/// Parse an exact integer (scientific notation accepted) into `i64`.
fn parse_integer_exact(text: &str) -> Option<i64> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    let (sign, rest) = match s.strip_prefix(['+', '-']) {
        Some(r) => (if s.starts_with('-') { -1i128 } else { 1i128 }, r),
        None => (1i128, s),
    };
    let (mantissa, exp): (&str, i32) = match rest.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.trim().parse::<i32>().ok()?),
        None => (rest, 0),
    };
    if mantissa.is_empty() {
        return None;
    }
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_digit()) || !frac_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if int_part.len() + frac_part.len() > 38 {
        return None;
    }
    let mut digits: i128 = 0;
    for c in int_part.chars().chain(frac_part.chars()) {
        digits = digits.checked_mul(10)?.checked_add((c as i128) - ('0' as i128))?;
    }
    let scale = frac_part.len() as i32 - exp;
    let value = if scale <= 0 {
        let mut v = digits;
        for _ in 0..(-scale) {
            v = v.checked_mul(10)?;
        }
        v
    } else {
        let mut divisor: i128 = 1;
        for _ in 0..scale {
            divisor = divisor.checked_mul(10)?;
        }
        if digits % divisor != 0 {
            return None;
        }
        digits / divisor
    };
    let signed = value * sign;
    i64::try_from(signed).ok()
}

/// PARITY: `_coerce_number` (upstream lines 176-196).
pub fn coerce_number(f: &FormField, text: &str) -> (Option<Value>, String) {
    let trimmed = text.trim();
    if is_nonfinite_literal(trimmed) {
        return (None, format!("'{text}' is not a number"));
    }
    if f.kind == FieldKind::Integer {
        match parse_integer_exact(trimmed) {
            None => {
                let looks_numeric = trimmed.parse::<f64>().is_ok();
                if looks_numeric {
                    return (None, format!("'{text}' is not a whole number"));
                }
                return (None, format!("'{text}' is not a number"));
            }
            Some(number) => {
                if let Some(min) = f.spec.get("minimum").and_then(number_as_f64) {
                    if (number as f64) < min {
                        return (None, format!("must be at least {}", f.spec["minimum"]));
                    }
                }
                if let Some(max) = f.spec.get("maximum").and_then(number_as_f64) {
                    if (number as f64) > max {
                        return (None, format!("must be at most {}", f.spec["maximum"]));
                    }
                }
                return (Some(Value::from(number)), String::new());
            }
        }
    }
    match trimmed.parse::<f64>() {
        Err(_) => (None, format!("'{text}' is not a number")),
        Ok(number) => {
            if !number.is_finite() {
                return (None, format!("'{text}' is out of range"));
            }
            if let Some(min) = f.spec.get("minimum").and_then(number_as_f64) {
                if number < min {
                    return (None, format!("must be at least {}", f.spec["minimum"]));
                }
            }
            if let Some(max) = f.spec.get("maximum").and_then(number_as_f64) {
                if number > max {
                    return (None, format!("must be at most {}", f.spec["maximum"]));
                }
            }
            match serde_json::Number::from_f64(number) {
                Some(n) => (Some(Value::Number(n)), String::new()),
                None => (None, format!("'{text}' is out of range")),
            }
        }
    }
}

fn number_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// RFC 3339 `date-time`: full date, `T` (or space), full time, mandatory offset.
///
/// PARITY: `_is_rfc3339_date_time` (upstream lines 199-204).
pub fn is_rfc3339_date_time(text: &str) -> bool {
    if !DATE_TIME_RE.is_match(text) {
        return false;
    }
    let mut normalized = text.to_uppercase();
    if normalized.ends_with('Z') {
        normalized.pop();
        normalized.push_str("+00:00");
    }
    normalized = normalized.replacen(' ', "T", 1);
    // `chrono` validates out-of-range fields the way `fromisoformat` does.
    normalized.parse::<DateTime<chrono::FixedOffset>>().is_ok()
}

/// PARITY: `_format_error` (upstream lines 207-219).
pub fn format_error(fmt: &str, text: &str) -> String {
    let valid = match fmt {
        "email" => EMAIL_RE.is_match(text),
        // RFC 3986: a scheme, then anything; `mailto:`/`urn:` need no authority.
        "uri" => URI_RE.is_match(text),
        "date" => {
            DATE_RE.is_match(text) && text.parse::<NaiveDate>().is_ok()
        }
        "date-time" => is_rfc3339_date_time(text),
        _ => return String::new(),
    };
    if valid {
        String::new()
    } else {
        format!("'{text}' is not a valid {fmt}")
    }
}

/// PARITY: `_coerce_string` (upstream lines 222-228).
pub fn coerce_string(f: &FormField, text: &str) -> (Option<Value>, String) {
    let len = text.chars().count() as i64;
    if let Some(min) = f.spec.get("minLength").and_then(spec_int) {
        if len < min {
            return (None, format!("must be at least {} characters", f.spec["minLength"]));
        }
    }
    if let Some(max) = f.spec.get("maxLength").and_then(spec_int) {
        if len > max {
            return (None, format!("must be at most {} characters", f.spec["maxLength"]));
        }
    }
    let fmt = f
        .spec
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let error = format_error(&fmt, text);
    if error.is_empty() {
        (Some(Value::String(text.to_string())), String::new())
    } else {
        (None, error)
    }
}

/// PARITY: `_coerce_boolean` (upstream lines 231-237).
pub fn coerce_boolean(text: &str) -> (Option<Value>, String) {
    let lowered = text.to_lowercase();
    if YES.contains(&lowered.as_str()) {
        return (Some(Value::Bool(true)), String::new());
    }
    if NO.contains(&lowered.as_str()) {
        return (Some(Value::Bool(false)), String::new());
    }
    (None, format!("'{text}' is not yes or no"))
}

/// PARITY: `_coerce_enum` (upstream lines 240-242).
pub fn coerce_enum(f: &FormField, text: &str) -> (Option<Value>, String) {
    match match_option(f, text) {
        Some(v) => (Some(v), String::new()),
        None => (
            None,
            format!("'{text}' is not one of: {}", option_labels(f)),
        ),
    }
}

/// One raw surface answer -> `(present, value, error)`; blank takes the default.
///
/// PARITY: `coerce_answer` (upstream lines 249-260).
pub fn coerce_answer(f: &FormField, raw: Option<&Value>) -> (bool, Option<Value>, String) {
    let blank = match raw {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        _ => false,
    };
    if blank {
        if let Some(default) = &f.default {
            return (true, Some(default.clone()), String::new());
        }
        if f.required {
            return (false, None, "this field is required".to_string());
        }
        return (false, None, String::new());
    }
    let raw = raw.expect("non-blank answer");
    if f.kind == FieldKind::Multi {
        let (value, error) = coerce_multi(f, raw);
        return (error.is_empty(), value, error);
    }
    let text = match raw {
        Value::String(s) => s.trim().to_string(),
        _ => raw.to_string().trim().to_string(),
    };
    let (value, error) = match f.kind {
        FieldKind::Number | FieldKind::Integer => coerce_number(f, &text),
        FieldKind::Boolean => coerce_boolean(&text),
        FieldKind::Enum => coerce_enum(f, &text),
        FieldKind::String | FieldKind::Multi => coerce_string(f, &text),
    };
    (error.is_empty(), value, error)
}

/// Elicitation result: `accept` carries validated content, `decline` and
/// `cancel` carry none.
///
/// PARITY: `FormOutcome` (upstream lines 263-266).
#[derive(Debug, Clone, PartialEq)]
pub struct FormOutcome {
    pub action: String,
    pub content: Option<HashMap<String, Value>>,
}

impl FormOutcome {
    pub fn accept(content: HashMap<String, Value>) -> Self {
        Self {
            action: "accept".to_string(),
            content: Some(content),
        }
    }

    pub fn decline() -> Self {
        Self {
            action: "decline".to_string(),
            content: None,
        }
    }

    pub fn cancel() -> Self {
        Self {
            action: "cancel".to_string(),
            content: None,
        }
    }
}

/// clarify `outcome` for a wait that ended without a submit -> elicitation
/// action. Undelivered (nobody could be reached) reads as the user not
/// providing the data; dismissed or expired is the spec's "cancel".
///
/// PARITY: `_UNSUBMITTED` (upstream line 272).
pub fn unsubmitted_action(outcome: &str) -> &'static str {
    match outcome {
        "cancelled" | "timed_out" => "cancel",
        "undelivered" => "decline",
        _ => "cancel",
    }
}

fn ask_batch(
    asker: &dyn Fn(&[AskQuestion]) -> AskReply,
    batch: &[FormField],
    header: &str,
    errors: &HashMap<String, String>,
) -> (Option<String>, HashMap<String, Value>) {
    let questions: Vec<AskQuestion> = batch
        .iter()
        .enumerate()
        .map(|(index, f)| {
            let mut q = build_question(
                f,
                if index == 0 { header } else { "" },
                errors.get(&f.name).map(String::as_str).unwrap_or(""),
            );
            q.qid = format!("q{index}");
            q
        })
        .collect();
    let reply = asker(&questions);
    let outcome = if reply.outcome.is_empty() {
        "submitted".to_string()
    } else {
        reply.outcome.clone()
    };
    if outcome != "submitted" {
        return (Some(unsubmitted_action(&outcome).to_string()), HashMap::new());
    }
    let raw = batch
        .iter()
        .enumerate()
        .map(|(i, f)| {
            (
                f.name.clone(),
                reply
                    .answers
                    .get(&format!("q{i}"))
                    .cloned()
                    .unwrap_or(Value::Null),
            )
        })
        .collect();
    (None, raw)
}

fn raw_is_answered(raw: &Value) -> bool {
    match raw {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}

/// PARITY: `_collect` (upstream lines 288-316).
pub fn collect_form(
    asker: &dyn Fn(&[AskQuestion]) -> AskReply,
    fields: &[FormField],
    header: &str,
    ended: &dyn Fn() -> bool,
) -> FormOutcome {
    let mut content: HashMap<String, Value> = HashMap::new();
    let mut answered_any = false;
    let mut start = 0;
    while start < fields.len() {
        let end = (start + MAX_QUESTIONS).min(fields.len());
        let mut pending: Vec<FormField> = fields[start..end].to_vec();
        let mut errors: HashMap<String, String> = HashMap::new();
        for _ in 0..=MAX_REASKS {
            // The server already got its answer: never open another prompt.
            if ended() {
                return FormOutcome::cancel();
            }
            let batch_header = if start == 0 && errors.is_empty() {
                header
            } else {
                ""
            };
            let (stop, raw) = ask_batch(asker, &pending, batch_header, &errors);
            if let Some(action) = stop {
                return FormOutcome {
                    action,
                    content: None,
                };
            }
            errors.clear();
            for f in &pending {
                let value = raw.get(&f.name).unwrap_or(&Value::Null);
                answered_any = answered_any || raw_is_answered(value);
                let (present, coerced, error) = coerce_answer(f, raw.get(&f.name));
                if !error.is_empty() {
                    errors.insert(f.name.clone(), error);
                } else if present {
                    if let Some(v) = coerced {
                        content.insert(f.name.clone(), v);
                    }
                }
            }
            pending.retain(|f| errors.contains_key(&f.name));
            if pending.is_empty() {
                break;
            }
        }
        if !pending.is_empty() {
            // Still invalid after the re-asks.
            return FormOutcome::decline();
        }
        start = end;
    }
    // A form whose every field was skipped and has no default is the user
    // saying no (an accepted empty form would read as agreement).
    if !answered_any && content.is_empty() {
        return FormOutcome::decline();
    }
    FormOutcome::accept(content)
}

/// A form with no fields is a yes/no question: the server's own words, then Yes / No.
///
/// PARITY: `ask_consent` (upstream lines 319-328).
pub fn ask_consent(asker: &dyn Fn(&[AskQuestion]) -> AskReply, message: &str) -> FormOutcome {
    let questions = vec![AskQuestion {
        qid: "q0".to_string(),
        question: message.to_string(),
        choices: Some(vec!["Yes".to_string(), "No".to_string()]),
        choices_offered: Some(vec!["Yes".to_string(), "No".to_string()]),
        multi_select: false,
    }];
    let reply = asker(&questions);
    let outcome = if reply.outcome.is_empty() {
        "submitted".to_string()
    } else {
        reply.outcome.clone()
    };
    if outcome != "submitted" {
        return FormOutcome {
            action: unsubmitted_action(&outcome).to_string(),
            content: None,
        };
    }
    let yes = matches!(reply.answers.get("q0"), Some(Value::String(a)) if is_yes(a.trim()));
    if yes {
        FormOutcome::accept(HashMap::new())
    } else {
        FormOutcome::decline()
    }
}

/// Ask the user for *schema*'s fields; accept + validated content, decline, or cancel.
///
/// PARITY: `ask_form` (upstream lines 331-342) minus the
/// `human_input_request("elicitation")` telemetry guard, which the caller owns.
pub fn ask_form(
    asker: &dyn Fn(&[AskQuestion]) -> AskReply,
    server_name: &str,
    message: &str,
    schema: &Value,
    ended: &dyn Fn() -> bool,
) -> FormOutcome {
    let fields = parse_form(schema);
    let header = format!("{server_name} asks: {message}");
    if fields.is_empty() {
        ask_consent(asker, &header)
    } else {
        collect_form(asker, &fields, &header, ended)
    }
}

/// Thread-local asker bound for one dispatched tool call.
///
/// PARITY: `bound_form_asker` / `current_form_asker` (upstream lines 39-50).
pub type FormAsker = Arc<dyn Fn(&[AskQuestion]) -> AskReply + Send + Sync>;

thread_local! {
    static FORM_ASKER: RefCell<Option<FormAsker>> = const { RefCell::new(None) };
}

/// Bind the agent's clarify callback for one dispatched tool call; the
/// previous binding returns on drop.
pub struct BoundFormAskerGuard {
    previous: Option<FormAsker>,
}

impl Drop for BoundFormAskerGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        FORM_ASKER.with(|slot| *slot.borrow_mut() = previous);
    }
}

pub fn bound_form_asker(callback: Option<FormAsker>) -> BoundFormAskerGuard {
    let previous =
        FORM_ASKER.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), callback));
    BoundFormAskerGuard { previous }
}

pub fn current_form_asker() -> Option<FormAsker> {
    FORM_ASKER.with(|slot| slot.borrow().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_restores_previous_binding() {
        assert!(current_form_asker().is_none());
        let asker: FormAsker = Arc::new(|_| AskReply::submitted(HashMap::new()));
        {
            let _guard = bound_form_asker(Some(asker.clone()));
            assert!(current_form_asker().is_some());
            {
                let _inner = bound_form_asker(None);
                assert!(current_form_asker().is_none());
            }
            assert!(current_form_asker().is_some());
        }
        assert!(current_form_asker().is_none());
    }
}
