//! MCP form elicitation: ask the user for the fields a server's
//! `requestedSchema` names and return schema-valid content.
//!
//! PARITY: `tools/mcp/elicitation_form.py` @ a6d60ed (whole module, 343 lines).
//!
//! The questions go through the running agent's clarify callback, which every
//! interactive surface already implements. The executor binds that callback
//! for each dispatched tool call (`bound_form_asker`); the MCP elicitation
//! runs later on another thread inside the call's contextvars snapshot and
//! reads it with `current_form_asker`. The answers go back to the MCP server
//! only: nothing here writes them to the transcript, and the model sees them
//! only if the server echoes them in its tool result.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python uses a `contextvars.ContextVar` so the asker snapshot crosses
//!   async task hops; Rust uses a thread-local slot (`set_form_asker` /
//!   `bound_form_asker` guard restores the previous value on drop). The
//!   cross-thread handoff lives in the sampling bridge (another lane).
//! - `human_input_request` records `outcome` on its guard but does not
//!   dispatch plugin hooks (`on_human_input_request` /
//!   `on_human_input_resolved`): observability only, no prompt effect.
//! - A non-string, non-list `multi` answer is read as a single pick instead
//!   of raising `TypeError`; an unmatchable pick is re-asked, then declined.
//! - Integers beyond `i64`/`u64` range come back as `f64` (documented
//!   precision loss); Python ints are unbounded.
//! - An integer like `1e999` that is whole but unrepresentable is declined as
//!   out of range; Python would carry the exact int.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};

use crate::clarify::{MAX_CHOICES, MAX_QUESTIONS};

/// Wrong answers are re-asked this many times before the form is declined.
///
/// PARITY: `MAX_REASKS` (upstream line 30).
pub const MAX_REASKS: usize = 2;

const YES: &[&str] = &["yes", "y", "true", "t", "1", "on"];
const NO: &[&str] = &["no", "n", "false", "f", "0", "off"];

static EMAIL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").expect("email regex"));
static URI: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:\S+$").expect("uri regex"));
static RFC3339_DATE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("date regex"));
static RFC3339_DATE_TIME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\d{4}-\d{2}-\d{2}[Tt ]\d{2}:\d{2}:\d{2}(\.\d+)?([Zz]|[+-]\d{2}:\d{2})$")
        .expect("date-time regex")
});

/// One question as handed to the clarify callback.
///
/// PARITY: the `{"qid", "question", "choices", "choices_offered",
/// "multi_select"}` dict built in `_ask_batch` (upstream lines 275-279).
#[derive(Debug, Clone, PartialEq)]
pub struct AskedQuestion {
    pub qid: String,
    pub question: String,
    pub choices: Option<Vec<String>>,
    pub choices_offered: Option<Vec<String>>,
    pub multi_select: bool,
}

/// The agent's clarify callback: questions in, `{outcome, answers}` out.
///
/// PARITY: `FormAsker` (upstream line 26). The reply value mirrors the
/// upstream dict: `{"outcome": "submitted", "answers": {qid: raw}}`; a
/// missing/empty outcome reads as `"submitted"`, missing answers as `{}`.
pub type FormAsker = Arc<dyn Fn(Vec<AskedQuestion>) -> Value + Send + Sync>;

thread_local! {
    static FORM_ASKER: RefCell<Option<FormAsker>> = const { RefCell::new(None) };
}

/// Set the form asker for this thread.
pub fn set_form_asker(asker: FormAsker) {
    FORM_ASKER.with(|slot| *slot.borrow_mut() = Some(asker));
}

/// Clear the form asker for this thread.
pub fn clear_form_asker() {
    FORM_ASKER.with(|slot| *slot.borrow_mut() = None);
}

/// Read the form asker bound for this thread, if any.
///
/// PARITY: `current_form_asker` (upstream lines 49-50).
pub fn current_form_asker() -> Option<FormAsker> {
    FORM_ASKER.with(|slot| slot.borrow().clone())
}

/// RAII guard restoring the previous asker on drop.
///
/// PARITY: `bound_form_asker` (upstream lines 39-46), a context manager in
/// Python; construction binds, drop resets (nesting restores in order).
pub struct BoundFormAskerGuard {
    previous: Option<FormAsker>,
}

impl Drop for BoundFormAskerGuard {
    fn drop(&mut self) {
        FORM_ASKER.with(|slot| *slot.borrow_mut() = self.previous.clone());
    }
}

/// Bind the agent's clarify callback for one dispatched tool call.
///
/// PARITY: `bound_form_asker` (upstream lines 39-46).
pub fn bound_form_asker(callback: Option<FormAsker>) -> BoundFormAskerGuard {
    let previous = FORM_ASKER.with(|slot| slot.borrow().clone());
    FORM_ASKER.with(|slot| *slot.borrow_mut() = callback);
    BoundFormAskerGuard { previous }
}

/// Field shape: `string` covers text, formats, and unknown/missing `type`.
///
/// PARITY: the `kind` string built by `_field_kind` (upstream lines 76-84).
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
    /// The upstream `kind` string (`"string"`, `"multi"`, ...).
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

/// One flat elicitation field in declaration order.
///
/// PARITY: `FormField` (upstream lines 53-63).
#[derive(Debug, Clone)]
pub struct FormField {
    pub name: String,
    pub kind: FieldKind,
    pub label: String,
    pub description: String,
    pub required: bool,
    pub default: Option<Value>,
    /// `(value, label)` pairs in schema order for `enum`/`multi`.
    pub options: Vec<(Value, String)>,
    pub spec: Value,
}

/// Python `str()` of a JSON scalar for messages: strings raw,
/// `True`/`False` capitalized, numbers plain.
fn scalar_display(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => "None".to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// Raw surface answer as text for scalar coercers.
///
/// PARITY: `str(raw).strip()` in `coerce_answer` (upstream line 259):
/// strings verbatim, `True`/`False` capitalized, numbers plain.
fn raw_text(raw: &Value) -> String {
    match raw {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => "None".to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// `int()` of a `minItems`/`maxItems`/`minLength`/`maxLength` bound.
fn json_int_bound(bound: Option<&Value>) -> Option<i64> {
    match bound {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else {
                n.as_f64().map(|f| f.trunc() as i64)
            }
        }
        Some(Value::Bool(true)) => Some(1),
        Some(Value::Bool(false)) => Some(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// `enum` (+ legacy `enumNames`) or titled `oneOf`/`anyOf` `const` lists.
///
/// PARITY: `_options` (upstream lines 66-73).
fn options_of(spec: &Value) -> Vec<(Value, String)> {
    if let Some(values) = spec.get("enum").and_then(Value::as_array) {
        let names: Vec<String> = match spec.get("enumNames").and_then(Value::as_array) {
            Some(list) => list.iter().map(scalar_display).collect(),
            None => Vec::new(),
        };
        return values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let label = names.get(i).cloned().unwrap_or_else(|| scalar_display(v));
                (v.clone(), label)
            })
            .collect();
    }
    let titled = spec
        .get("oneOf")
        .or_else(|| spec.get("anyOf"))
        .and_then(Value::as_array);
    match titled {
        Some(list) => list
            .iter()
            .filter_map(|entry| {
                let value = entry.get("const")?.clone();
                let title = match entry.get("title") {
                    Some(Value::String(t)) if !t.is_empty() => t.clone(),
                    _ => scalar_display(&value),
                };
                Some((value, title))
            })
            .collect(),
        None => Vec::new(),
    }
}

/// Schema `type` plus options -> the flat field kind.
///
/// PARITY: `_field_kind` (upstream lines 76-84).
fn field_kind_of(spec: &Value) -> (FieldKind, Vec<(Value, String)>) {
    if spec.get("type").and_then(Value::as_str) == Some("array") {
        let items = spec.get("items").cloned().unwrap_or(Value::Null);
        let items = if items.is_object() { items } else { Value::Null };
        return (FieldKind::Multi, options_of(&items));
    }
    let options = options_of(spec);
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

/// The flat object schema MCP elicitation allows -> fields in order.
///
/// PARITY: `parse_form` (upstream lines 87-100).
pub fn parse_form(schema: &Value) -> Vec<FormField> {
    let props = match schema.get("properties").and_then(Value::as_object) {
        Some(map) => map,
        None => return Vec::new(),
    };
    let required: Vec<String> = match schema.get("required").and_then(Value::as_array) {
        Some(list) => list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        None => Vec::new(),
    };
    props
        .iter()
        .map(|(name, raw)| {
            let spec = if raw.is_object() {
                raw.clone()
            } else {
                Value::Object(Map::new())
            };
            let (kind, options) = field_kind_of(&spec);
            let default = match spec.get("default") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.clone()),
            };
            FormField {
                name: name.clone(),
                kind,
                label: match spec.get("title").and_then(Value::as_str) {
                    Some(title) if !title.is_empty() => title.to_string(),
                    _ => name.clone(),
                },
                description: spec
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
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
fn hint_of(field: &FormField) -> String {
    let spec = &field.spec;
    let mut parts: Vec<String> = Vec::new();
    if matches!(field.kind, FieldKind::Enum | FieldKind::Multi) && field.options.len() > MAX_CHOICES
    {
        let labels: Vec<&str> = field.options.iter().map(|(_, l)| l.as_str()).collect();
        let prefix = if field.kind == FieldKind::Multi {
            "one or more of"
        } else {
            "one of"
        };
        parts.push(format!("{prefix}: {}", labels.join(", ")));
    } else if field.kind == FieldKind::Multi {
        parts.push("pick one or more".to_string());
    }
    if matches!(field.kind, FieldKind::Number | FieldKind::Integer) {
        parts.push(if field.kind == FieldKind::Integer {
            "a whole number".to_string()
        } else {
            "a number".to_string()
        });
        if let Some(min) = spec.get("minimum") {
            parts.push(format!("min {}", scalar_display(min)));
        }
        if let Some(max) = spec.get("maximum") {
            parts.push(format!("max {}", scalar_display(max)));
        }
    }
    if let Some(Value::String(fmt)) = spec.get("format") {
        parts.push(fmt.clone());
    }
    if let Some(default) = &field.default {
        parts.push(format!("default: {}", scalar_display(default)));
    }
    parts.push(if field.required {
        "required".to_string()
    } else {
        "optional, skip to leave blank".to_string()
    });
    parts.join("; ")
}

/// Row choices for the surface; `None` means open-ended.
///
/// PARITY: `_choices` (upstream lines 125-130).
fn choices_of(field: &FormField) -> Option<Vec<String>> {
    if field.kind == FieldKind::Boolean {
        return Some(vec!["Yes".to_string(), "No".to_string()]);
    }
    if matches!(field.kind, FieldKind::Enum | FieldKind::Multi)
        && field.options.len() <= MAX_CHOICES
    {
        return Some(field.options.iter().map(|(_, l)| l.clone()).collect());
    }
    None
}

/// One question's text with header and re-ask error attached.
///
/// PARITY: `_question` (upstream lines 133-141).
fn build_question(field: &FormField, header: &str, error: &str) -> AskedQuestion {
    let mut text = field.label.clone();
    if !field.description.is_empty() {
        text.push_str(": ");
        text.push_str(&field.description);
    }
    text.push_str(&format!(" ({})", hint_of(field)));
    if !error.is_empty() {
        text.push_str(&format!("\n\u{26a0} {error}"));
    }
    if !header.is_empty() {
        text = format!("{header}\n\n{text}");
    }
    let choices = choices_of(field);
    AskedQuestion {
        qid: String::new(),
        question: text,
        choices_offered: choices.clone(),
        multi_select: field.kind == FieldKind::Multi && choices.is_some(),
        choices,
    }
}

/// Exact label/value first; a case-insensitive hit only when exactly one
/// option fits, so `enum: ["US", "us"]` never silently swaps the pick.
///
/// PARITY: `_match_option` (upstream lines 144-153).
fn match_option(field: &FormField, text: &str) -> (bool, Option<Value>) {
    let wanted = text.trim();
    for (value, label) in &field.options {
        if wanted == label.as_str() || wanted == scalar_display(value) {
            return (true, Some(value.clone()));
        }
    }
    let folded = wanted.to_lowercase();
    let hits: Vec<&Value> = field
        .options
        .iter()
        .filter(|(value, label)| {
            label.to_lowercase() == folded || scalar_display(value).to_lowercase() == folded
        })
        .map(|(value, _)| value)
        .collect();
    if hits.len() == 1 {
        (true, Some(hits[0].clone()))
    } else {
        (false, None)
    }
}

/// One raw multi answer -> validated values.
///
/// PARITY: `_coerce_multi` (upstream lines 156-173). A JSON list string
/// parses first; otherwise the answer splits on commas.
fn coerce_multi(field: &FormField, raw: &Value) -> (Option<Value>, String) {
    let items: Vec<Value> = match raw {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(list)) => list,
            _ => s
                .split(',')
                .filter(|p| !p.trim().is_empty())
                .map(|p| Value::String(p.to_string()))
                .collect(),
        },
        Value::Array(list) => list.clone(),
        other => vec![other.clone()],
    };
    let mut values = Vec::with_capacity(items.len());
    for item in &items {
        let text = raw_text(item);
        let (ok, value) = match_option(field, &text);
        if !ok {
            let labels: Vec<&str> = field.options.iter().map(|(_, l)| l.as_str()).collect();
            return (None, format!("'{}' is not one of: {}", text.trim(), labels.join(", ")));
        }
        values.push(value.unwrap_or(Value::Null));
    }
    if let Some(min) = json_int_bound(field.spec.get("minItems")) {
        if values.len() as i64 < min {
            let bound = field.spec.get("minItems").map(scalar_display).unwrap_or_default();
            return (None, format!("pick at least {bound}"));
        }
    }
    if let Some(max) = json_int_bound(field.spec.get("maxItems")) {
        if values.len() as i64 > max {
            let bound = field.spec.get("maxItems").map(scalar_display).unwrap_or_default();
            return (None, format!("pick at most {bound}"));
        }
    }
    (Some(Value::Array(values)), String::new())
}

/// Shape of a finite decimal: sign, digit runs, fraction and exponent.
struct DecimalShape {
    negative: bool,
    digits: String,
    frac_len: usize,
    exponent: i32,
}

/// Validate a decimal literal; `None` means "not a number".
fn decimal_shape(text: &str) -> Option<DecimalShape> {
    let body = text.strip_prefix('+').unwrap_or(text);
    let negative = body.starts_with('-');
    let body = body.strip_prefix('-').unwrap_or(body);
    if body.is_empty() {
        return None;
    }
    let (mantissa, exp_text) = match body.split_once(['e', 'E']) {
        Some((m, e)) => {
            if m.is_empty() || e.is_empty() {
                return None;
            }
            let exp_body = e.strip_prefix('+').unwrap_or(e);
            let exp_neg = exp_body.starts_with('-');
            let exp_digits = exp_body.strip_prefix('-').unwrap_or(exp_body);
            if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let exponent: i32 = exp_digits.parse().ok()?;
            (m, if exp_neg { -exponent } else { exponent })
        }
        None => (body, 0),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    if !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let frac_len = match frac_part {
        Some(f) => {
            if !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            f.len()
        }
        None => 0,
    };
    if int_part.is_empty() && frac_len == 0 {
        // Covers a bare `"."` (and any other digit-less mantissa).
        return None;
    }
    let mut digits = String::with_capacity(int_part.len() + frac_len);
    digits.push_str(int_part);
    if let Some(f) = frac_part {
        digits.push_str(f);
    }
    if digits.is_empty() || !digits.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    if !digits.chars().any(|c| c != '0') {
        digits = "0".to_string();
    }
    Some(DecimalShape {
        negative,
        digits,
        frac_len,
        exponent: exp_text,
    })
}

/// Whole-number value of a validated decimal, if it fits.
fn decimal_integer_value(shape: &DecimalShape) -> Option<i128> {
    let point_shift = shape.exponent as i64 - shape.frac_len as i64;
    let digits = shape.digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if point_shift >= 0 {
        let mut acc: i128 = digits.parse().ok()?;
        for _ in 0..point_shift {
            acc = acc.checked_mul(10)?;
        }
        Some(if shape.negative { -acc } else { acc })
    } else {
        let zeros = (-point_shift) as usize;
        if digits.len() <= zeros {
            return Some(0);
        }
        let (head, tail) = digits.split_at(digits.len() - zeros);
        if tail.chars().any(|c| c != '0') {
            return None;
        }
        let head = head.trim_start_matches('0');
        let acc: i128 = if head.is_empty() {
            0
        } else {
            head.parse().ok()?
        };
        Some(if shape.negative { -acc } else { acc })
    }
}

/// Decimal, not float: a float round trip silently changes integers past 2**53.
///
/// PARITY: `_coerce_number` (upstream lines 176-196).
fn coerce_number(field: &FormField, text: &str) -> (Option<Value>, String) {
    let shape = match decimal_shape(text) {
        Some(shape) => shape,
        None => return (None, format!("'{text}' is not a number")),
    };
    if field.kind == FieldKind::Integer {
        match decimal_integer_value(&shape) {
            Some(n) => {
                let value = if let Ok(i) = i64::try_from(n) {
                    Value::from(i)
                } else if let Ok(u) = u64::try_from(n) {
                    Value::from(u)
                } else {
                    match serde_json::Number::from_f64(n as f64) {
                        Some(num) => Value::Number(num),
                        None => return (None, format!("'{text}' is out of range")),
                    }
                };
                check_numeric_bounds(field, &value)
            }
            None => (None, format!("'{text}' is not a whole number")),
        }
    } else {
        let number: f64 = match text.parse() {
            Ok(n) => n,
            Err(_) => return (None, format!("'{text}' is not a number")),
        };
        if !number.is_finite() {
            return (None, format!("'{text}' is out of range"));
        }
        match serde_json::Number::from_f64(number) {
            Some(n) => check_numeric_bounds(field, &Value::Number(n)),
            None => (None, format!("'{text}' is out of range")),
        }
    }
}

fn numeric_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn check_numeric_bounds(field: &FormField, value: &Value) -> (Option<Value>, String) {
    let number = numeric_f64(value).unwrap_or(f64::NAN);
    if let Some(min) = field.spec.get("minimum").and_then(numeric_f64) {
        if number < min {
            let bound = field.spec.get("minimum").map(scalar_display).unwrap_or_default();
            return (None, format!("must be at least {bound}"));
        }
    }
    if let Some(max) = field.spec.get("maximum").and_then(numeric_f64) {
        if number > max {
            let bound = field.spec.get("maximum").map(scalar_display).unwrap_or_default();
            return (None, format!("must be at most {bound}"));
        }
    }
    (Some(value.clone()), String::new())
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn is_valid_date(text: &str) -> bool {
    if !RFC3339_DATE.is_match(text) {
        return false;
    }
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        parts[0].parse::<i32>(),
        parts[1].parse::<i32>(),
        parts[2].parse::<i32>(),
    ) else {
        return false;
    };
    if !(1..=9999).contains(&year) {
        // Python `date` rejects year 0; the regex alone allows it.
        return false;
    }
    (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day)
}

/// RFC 3339 `date-time`: full date, `T` (or space), full time, mandatory offset.
///
/// PARITY: `_is_rfc3339_date_time` (upstream lines 199-204): the regex plus
/// a real calendar/clock check (`datetime.fromisoformat` upstream).
fn is_rfc3339_date_time(text: &str) -> bool {
    if !RFC3339_DATE_TIME.is_match(text) {
        return false;
    }
    let upper = text.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    if bytes.len() < 19 || !is_valid_date(&upper[0..10]) {
        return false;
    }
    if bytes[10] != b'T' && bytes[10] != b' ' {
        return false;
    }
    let time = &upper[11..19];
    let tb = time.as_bytes();
    if tb[2] != b':' || tb[5] != b':' {
        return false;
    }
    let (Ok(hour), Ok(min), Ok(sec)) = (
        time[0..2].parse::<i32>(),
        time[3..5].parse::<i32>(),
        time[6..8].parse::<i32>(),
    ) else {
        return false;
    };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=59).contains(&sec) {
        return false;
    }
    let rest = &upper[19..];
    if rest.is_empty() {
        return false;
    }
    let offset = if rest.starts_with('.') {
        let end = rest[1..].find(|c: char| !c.is_ascii_digit()).map(|i| i + 1).unwrap_or(rest.len());
        if end <= 1 {
            return false;
        }
        &rest[end..]
    } else {
        rest
    };
    if offset == "Z" {
        return true;
    }
    let ob = offset.as_bytes();
    if ob.len() != 6 || (ob[0] != b'+' && ob[0] != b'-') || ob[3] != b':' {
        return false;
    }
    let (Ok(oh), Ok(om)) = (offset[1..3].parse::<i32>(), offset[4..6].parse::<i32>()) else {
        return false;
    };
    (0..=23).contains(&oh) && (0..=59).contains(&om)
}

/// `format` check; unknown formats pass.
///
/// PARITY: `_format_error` (upstream lines 207-219). `uri` follows RFC 3986
/// (a scheme, then anything: `mailto:` and `urn:` URIs have no authority).
fn format_error(fmt: &str, text: &str) -> String {
    let valid = match fmt {
        "email" => EMAIL.is_match(text),
        "uri" => URI.is_match(text),
        "date" => is_valid_date(text),
        "date-time" => is_rfc3339_date_time(text),
        _ => return String::new(),
    };
    if valid {
        String::new()
    } else {
        format!("'{text}' is not a valid {fmt}")
    }
}

/// Length and `format` bounds for text.
///
/// PARITY: `_coerce_string` (upstream lines 222-228). Length counts
/// characters, like Python `len`.
fn coerce_string(field: &FormField, text: &str) -> (Option<Value>, String) {
    let len = text.chars().count() as i64;
    if let Some(min) = json_int_bound(field.spec.get("minLength")) {
        if len < min {
            return (
                None,
                format!(
                    "must be at least {} characters",
                    scalar_display(field.spec.get("minLength").unwrap())
                ),
            );
        }
    }
    if let Some(max) = json_int_bound(field.spec.get("maxLength")) {
        if len > max {
            return (
                None,
                format!(
                    "must be at most {} characters",
                    scalar_display(field.spec.get("maxLength").unwrap())
                ),
            );
        }
    }
    let fmt = field
        .spec
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("");
    let error = format_error(fmt, text);
    if error.is_empty() {
        (Some(Value::String(text.to_string())), String::new())
    } else {
        (None, error)
    }
}

/// Yes/no variants; anything else is re-asked.
///
/// PARITY: `_coerce_boolean` (upstream lines 231-237).
fn coerce_boolean(text: &str) -> (Option<Value>, String) {
    let lowered = text.to_lowercase();
    if YES.contains(&lowered.as_str()) {
        return (Some(Value::Bool(true)), String::new());
    }
    if NO.contains(&lowered.as_str()) {
        return (Some(Value::Bool(false)), String::new());
    }
    (None, format!("'{text}' is not yes or no"))
}

/// One raw enum answer must name exactly one option.
///
/// PARITY: `_coerce_enum` (upstream lines 240-242).
fn coerce_enum(field: &FormField, text: &str) -> (Option<Value>, String) {
    let (ok, value) = match_option(field, text);
    if ok {
        (value, String::new())
    } else {
        let labels: Vec<&str> = field.options.iter().map(|(_, l)| l.as_str()).collect();
        (None, format!("'{text}' is not one of: {}", labels.join(", ")))
    }
}

/// One raw surface answer -> `(present, value, error)`; blank takes default.
///
/// PARITY: `coerce_answer` (upstream lines 249-260).
pub fn coerce_answer(field: &FormField, raw: Option<&Value>) -> (bool, Option<Value>, String) {
    let blank = match raw {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        _ => false,
    };
    if blank {
        if let Some(default) = &field.default {
            return (true, Some(default.clone()), String::new());
        }
        return (
            false,
            None,
            if field.required {
                "this field is required".to_string()
            } else {
                String::new()
            },
        );
    }
    let raw = raw.unwrap_or(&Value::Null);
    if field.kind == FieldKind::Multi {
        let (value, error) = coerce_multi(field, raw);
        return (error.is_empty(), value, error);
    }
    let text = raw_text(raw);
    let text = text.trim();
    let (value, error) = match field.kind {
        FieldKind::Number | FieldKind::Integer => coerce_number(field, text),
        FieldKind::Boolean => coerce_boolean(text),
        FieldKind::Enum => coerce_enum(field, text),
        _ => coerce_string(field, text),
    };
    (error.is_empty(), value, error)
}

/// Elicitation result: accept carries schema-valid content.
///
/// PARITY: `FormOutcome` (upstream lines 263-266).
#[derive(Debug, Clone, PartialEq)]
pub struct FormOutcome {
    pub action: String,
    pub content: Option<Map<String, Value>>,
}

impl FormOutcome {
    /// Accept with schema-valid content.
    pub fn accept(content: Map<String, Value>) -> Self {
        Self {
            action: "accept".to_string(),
            content: Some(content),
        }
    }

    /// Decline: the user provided no data.
    pub fn decline() -> Self {
        Self {
            action: "decline".to_string(),
            content: None,
        }
    }

    /// Cancel: dismissed, expired, or answered late.
    pub fn cancel() -> Self {
        Self {
            action: "cancel".to_string(),
            content: None,
        }
    }
}

/// Clarify `outcome` for a wait that ended without a submit -> elicitation
/// action. Nobody could be reached (undelivered) reads as the user not
/// providing the data; a dismissed or expired prompt is the spec's "cancel"
/// (no explicit choice).
///
/// PARITY: `_UNSUBMITTED` (upstream lines 272-273).
fn unsubmitted_action(outcome: &str) -> &str {
    match outcome {
        "cancelled" | "timed_out" => "cancel",
        "undelivered" => "decline",
        _ => "cancel",
    }
}

fn reply_outcome(reply: &Value) -> String {
    match reply.get("outcome") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => "submitted".to_string(),
    }
}

fn reply_answers(reply: &Value) -> Map<String, Value> {
    reply.get("answers").and_then(Value::as_object).cloned().unwrap_or_default()
}

/// Ask one batch; a non-submitted outcome stops the form.
///
/// PARITY: `_ask_batch` (upstream lines 275-286). Returns the stop action
/// plus the raw answers keyed by field name.
fn ask_batch(
    asker: &FormAsker,
    batch: &[FormField],
    header: &str,
    errors: &HashMap<String, String>,
) -> (Option<String>, HashMap<String, Option<Value>>) {
    let mut questions = Vec::with_capacity(batch.len());
    for (index, field) in batch.iter().enumerate() {
        let head = if index == 0 { header } else { "" };
        let error = errors.get(&field.name).map(String::as_str).unwrap_or("");
        let mut entry = build_question(field, head, error);
        entry.qid = format!("q{index}");
        questions.push(entry);
    }
    let reply = asker(questions);
    let outcome = reply_outcome(&reply);
    if outcome != "submitted" {
        return (Some(unsubmitted_action(&outcome).to_string()), HashMap::new());
    }
    let answers = reply_answers(&reply);
    let mut raw = HashMap::with_capacity(batch.len());
    for (i, field) in batch.iter().enumerate() {
        raw.insert(field.name.clone(), answers.get(&format!("q{i}")).cloned());
    }
    (None, raw)
}

/// A raw answer counts as given unless it is missing, null, `""`, or `[]`.
///
/// PARITY: `raw.get(f.name) not in (None, "", [])` in `_collect` (upstream
/// line 302). A whitespace-only string counts as given here; `coerce_answer`
/// still treats it as blank and takes the default.
fn raw_is_given(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

/// Ask every field in `MAX_QUESTIONS` batches with `MAX_REASKS` re-asks.
///
/// PARITY: `_collect` (upstream lines 288-316). `ended` turns true once the
/// elicitation has been answered without this form (its deadline passed):
/// no further question opens afterwards.
fn collect(
    asker: &FormAsker,
    fields: &[FormField],
    header: &str,
    ended: &dyn Fn() -> bool,
) -> FormOutcome {
    let mut content: Map<String, Value> = Map::new();
    let mut answered_any = false;
    let mut start = 0;
    while start < fields.len() {
        let end = (start + MAX_QUESTIONS).min(fields.len());
        let mut pending: Vec<FormField> = fields[start..end].to_vec();
        let mut errors: HashMap<String, String> = HashMap::new();
        for _ in 0..=MAX_REASKS {
            if ended() {
                return FormOutcome::cancel();
            }
            let batch_header = if start == 0 && errors.is_empty() { header } else { "" };
            let (stop, raw) = ask_batch(asker, &pending, batch_header, &errors);
            if let Some(action) = stop {
                return FormOutcome { action, content: None };
            }
            errors.clear();
            for field in &pending {
                let value = raw.get(&field.name).and_then(|v| v.as_ref());
                answered_any = answered_any || raw_is_given(value);
                let (present, coerced, error) = coerce_answer(field, value);
                if !error.is_empty() {
                    errors.insert(field.name.clone(), error);
                } else if present {
                    if let Some(v) = coerced {
                        content.insert(field.name.clone(), v);
                    }
                }
            }
            pending = pending.into_iter().filter(|f| errors.contains_key(&f.name)).collect();
            if pending.is_empty() {
                break;
            }
        }
        if !pending.is_empty() {
            return FormOutcome::decline();
        }
        start = end;
    }
    // A form whose every field was skipped and has no default is the user
    // saying no (optional fields included: an accepted empty form would read
    // as the user agreeing).
    if !answered_any && content.is_empty() {
        return FormOutcome::decline();
    }
    FormOutcome::accept(content)
}

/// A form with no fields is a yes/no question: the server's own words, Yes / No.
///
/// PARITY: `ask_consent` (upstream lines 319-328).
pub fn ask_consent(asker: &FormAsker, message: &str) -> FormOutcome {
    let questions = vec![AskedQuestion {
        qid: "q0".to_string(),
        question: message.to_string(),
        choices: Some(vec!["Yes".to_string(), "No".to_string()]),
        choices_offered: Some(vec!["Yes".to_string(), "No".to_string()]),
        multi_select: false,
    }];
    let reply = asker(questions);
    let outcome = reply_outcome(&reply);
    if outcome != "submitted" {
        return FormOutcome { action: unsubmitted_action(&outcome).to_string(), content: None };
    }
    let answers = reply_answers(&reply);
    let yes = match answers.get("q0") {
        Some(Value::String(answer)) => YES.contains(&answer.trim().to_lowercase().as_str()),
        _ => false,
    };
    if yes {
        FormOutcome::accept(Map::new())
    } else {
        FormOutcome::decline()
    }
}

static HUMAN_INPUT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Observer handle for one human wait; set `outcome` before it drops.
///
/// PARITY: `HumanInputRequest` in `approval/human_input_hooks.py` @ a6d60ed
/// as used by `ask_form` (upstream line 341): the hooks fire around the
/// block and `outcome` resolves the wait. Only the recording survives here;
/// plugin dispatch lives outside this crate (see module docs).
#[derive(Debug)]
pub struct HumanInputRequest {
    /// Unique id for this wait (upstream: `uuid4().hex`).
    pub request_id: String,
    /// Upstream: always `"elicitation"` from `ask_form`.
    pub kind: String,
    /// The redacted header shown to the human (stored, never logged).
    pub prompt: String,
    /// Set to the elicitation action before the wait ends.
    pub outcome: String,
}

impl HumanInputRequest {
    fn new(kind: &str, prompt: &str) -> Self {
        let id = HUMAN_INPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        Self {
            request_id: format!("elicitation-{id}"),
            kind: kind.to_string(),
            prompt: prompt.to_string(),
            outcome: String::new(),
        }
    }
}

/// Open the observer window around one elicitation wait.
///
/// PARITY: `human_input_request("elicitation", prompt=header)` (upstream
/// line 341). Construction opens the window; setting `outcome` on the
/// returned guard resolves it.
pub fn human_input_request(kind: &str, prompt: &str) -> HumanInputRequest {
    HumanInputRequest::new(kind, prompt)
}

/// Ask the user for `schema`'s fields; accept + validated content, else decline/cancel.
///
/// PARITY: `ask_form` (upstream lines 331-343).
pub fn ask_form(
    asker: &FormAsker,
    server_name: &str,
    message: &str,
    schema: &Value,
    ended: &dyn Fn() -> bool,
) -> FormOutcome {
    let fields = parse_form(schema);
    let header = format!("{server_name} asks: {message}");
    let mut human = human_input_request("elicitation", &header);
    let result = if fields.is_empty() {
        ask_consent(asker, &header)
    } else {
        collect(asker, &fields, &header, ended)
    };
    human.outcome = result.action.clone();
    result
}
