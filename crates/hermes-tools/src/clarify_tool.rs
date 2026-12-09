//! Clarify tool: structured multiple-choice / open-ended questions to the user.
//!
//! PARITY: `tools/clarify_tool.py` @ a6d60ed (whole module, 225 lines).
//! Schema, validation and a thin dispatcher; the UI lives in a
//! platform-provided callback (cli.py, gateway/run.py, tui_gateway).
//!
//! DIVERGENCES (documented, invisible to upstream tests):
//! - `redact_approval_display` lives in the agent/approval crates (not
//!   ported); the display copy here equals the raw text plus the
//!   identical-label ` (n)` dedupe, so a display pick still maps back to
//!   its own raw choice by position.
//! - `approval.human_input_hooks.human_input_request` is an observer-only
//!   context manager (records outcome); there is no observer sink in the
//!   tools layer, so the wait runs without it. Validation, mapping, and
//!   result shape are unchanged.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};

/// The UI always appends an "Other (type your answer)" row.
///
/// PARITY: `MAX_CHOICES` (upstream line 8).
pub const MAX_CHOICES: usize = 4;
/// Independent questions per call.
///
/// PARITY: `MAX_QUESTIONS` (upstream line 9).
pub const MAX_QUESTIONS: usize = 5;
/// Per-choice cap; longer choices are rejected at the source so a surface
/// never silently drops a choice `choices_offered` still reports as shown.
///
/// PARITY: `MAX_CHOICE_CHARS` (upstream line 12).
pub const MAX_CHOICE_CHARS: usize = 8000;
/// Applied to the first choice here (not per-surface) so every adapter
/// renders it identically.
///
/// PARITY: `RECOMMENDED_LABEL` (upstream line 14).
pub const RECOMMENDED_LABEL: &str = "(Recommended)";
const UNAVAILABLE: &str = "Clarify tool is not available in this execution context.";
const SHAPE: &str =
    "Pass questions=[{question, choices?, multi_select?}]; a single question is a one-entry array.";

/// One validated batch question: stable wire id, echoed text, decorated +
/// bare choices, multi-select flag.
///
/// PARITY: the normalized entry (upstream lines 79-83).
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedQuestion {
    pub qid: String,
    pub question: String,
    pub choices: Option<Vec<String>>,
    pub choices_offered: Option<Vec<String>>,
    pub multi_select: bool,
}

/// Platform callback: receives the shown (display-copy) list, replies
/// `{"answers": {qid: raw | None}, "outcome", "notice"?}` as JSON value.
///
/// PARITY: `callback(questions)` (upstream line 115).
pub type ClarifyToolCallback = Arc<dyn Fn(Vec<NormalizedQuestion>) -> Value + Send + Sync>;

thread_local! {
    static TOOL_CALLBACK: RefCell<Option<ClarifyToolCallback>> = const { RefCell::new(None) };
}

/// Set the platform interaction callback for this thread (the runner
/// injects this before dispatch, matching the Python `callback` kwarg).
pub fn set_clarify_tool_callback(cb: ClarifyToolCallback) {
    TOOL_CALLBACK.with(|slot| *slot.borrow_mut() = Some(cb));
}

/// Clear the thread-local callback (tests / non-interactive contexts).
pub fn clear_clarify_tool_callback() {
    TOOL_CALLBACK.with(|slot| *slot.borrow_mut() = None);
}

fn tool_callback() -> Option<ClarifyToolCallback> {
    TOOL_CALLBACK.with(|slot| slot.borrow().clone())
}

/// Suffix the first choice (schema says best-first) with the recommended
/// label; idempotent, and a lone choice is left untouched.
///
/// PARITY: `mark_recommended` (upstream lines 19-25).
pub fn mark_recommended(choices: &[String]) -> Vec<String> {
    if choices.len() < 2 {
        return choices.to_vec();
    }
    let first = choices[0].trim().to_string();
    if first != strip_recommended(&first) {
        return choices.to_vec();
    }
    let mut out = vec![format!("{first} {RECOMMENDED_LABEL}")];
    out.extend(choices[1..].iter().cloned());
    out
}

/// Remove the recommendation label so presentation never leaks into
/// `user_response`.
///
/// PARITY: `strip_recommended` (upstream lines 28-34).
pub fn strip_recommended(text: &str) -> String {
    let stripped = text.trim();
    if stripped.to_lowercase().ends_with(&RECOMMENDED_LABEL.to_lowercase()) {
        return stripped[..stripped.len() - RECOMMENDED_LABEL.len()]
            .trim()
            .to_string();
    }
    stripped.to_string()
}

/// Strip presentation (the label, multi-select JSON) from a locked answer:
/// a multi-select answer is a list, a JSON array string, or one typed
/// ("Other") answer.
///
/// PARITY: `_clean_answer` (upstream lines 36-47).
pub fn clean_answer(raw: Option<&Value>, multi: bool) -> Value {
    if !multi {
        return match raw {
            None => Value::String(String::new()),
            Some(Value::String(s)) => Value::String(strip_recommended(s)),
            Some(Value::Null) => Value::String(String::new()),
            Some(other) => Value::String(strip_recommended(&other.to_string())),
        };
    }
    match raw {
        None | Some(Value::Null) => Value::Array(vec![]),
        Some(Value::String(s)) => {
            let items: Option<Vec<Value>> = match serde_json::from_str::<Value>(s) {
                Ok(Value::Array(items)) => Some(items),
                _ => None,
            };
            match items {
                Some(items) => Value::Array(
                    items
                        .into_iter()
                        .filter_map(|item| {
                            let text = match &item {
                                Value::String(t) => t.clone(),
                                Value::Null => String::new(),
                                other => other.to_string(),
                            };
                            if text.trim().is_empty() {
                                return None;
                            }
                            Some(Value::String(strip_recommended(&text)))
                        })
                        .collect(),
                ),
                None => {
                    if s.trim().is_empty() {
                        return Value::Array(vec![]);
                    }
                    Value::Array(vec![Value::String(strip_recommended(s))])
                }
            }
        }
        Some(Value::Array(items)) => Value::Array(
            items
                .iter()
                .filter_map(|item| {
                    let text = match item {
                        Value::String(t) => t.clone(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    };
                    if text.trim().is_empty() {
                        return None;
                    }
                    Some(Value::String(strip_recommended(&text)))
                })
                .collect(),
        ),
        Some(other) => {
            let text = other.to_string();
            if text.trim().is_empty() {
                return Value::Array(vec![]);
            }
            Value::Array(vec![Value::String(strip_recommended(&text))])
        }
    }
}

/// Validate `questions` -> normalized list; the error string mirrors
/// upstream exactly (tests assert its substrings).
///
/// PARITY: `_normalize_questions` (upstream lines 50-84).
pub fn normalize_questions(questions: &Value) -> Result<Vec<NormalizedQuestion>, String> {
    let Some(items) = questions.as_array() else {
        return Err(format!("questions must be a non-empty array. {SHAPE}"));
    };
    if items.is_empty() {
        return Err(format!("questions must be a non-empty array. {SHAPE}"));
    }
    if items.len() > MAX_QUESTIONS {
        return Err(format!("questions supports at most {MAX_QUESTIONS} items."));
    }
    let mut normalized = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            return Err(format!("questions[{index}] must be an object. {SHAPE}"));
        };
        let text = match obj.get("question") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.trim().to_string(),
            Some(other) => other.to_string().trim().to_string(),
        };
        if text.is_empty() {
            return Err(format!("questions[{index}].question must be non-empty text."));
        }
        let mut choices: Option<Vec<String>> = None;
        if let Some(raw_choices) = obj.get("choices") {
            if raw_choices.is_null() {
                choices = None;
            } else {
                let Some(list) = raw_choices.as_array() else {
                    return Err(format!("questions[{index}].choices must be a list of strings."));
                };
                if !list.iter().all(|c| c.is_string()) {
                    return Err(format!("questions[{index}].choices must be a list of strings."));
                }
                for (pos, choice) in list.iter().enumerate() {
                    let s = choice.as_str().unwrap_or("");
                    if s.trim().len() > MAX_CHOICE_CHARS {
                        return Err(format!(
                            "questions[{index}].choices[{pos}] is {} characters; the limit is \
                             {MAX_CHOICE_CHARS}. Move detail into the question text and resend.",
                            s.trim().len()
                        ));
                    }
                }
                let cleaned: Vec<String> = list
                    .iter()
                    .filter_map(|c| {
                        let s = c.as_str().unwrap_or("").trim().to_string();
                        if s.is_empty() { None } else { Some(s) }
                    })
                    .take(MAX_CHOICES)
                    .collect();
                if !list.is_empty() && cleaned.is_empty() {
                    return Err(format!(
                        "questions[{index}].choices has {} entries but all are blank. \
                         Send real labels, or omit choices to ask open-ended.",
                        list.len()
                    ));
                }
                choices = if cleaned.is_empty() { None } else { Some(cleaned) };
            }
        }
        let multi = obj
            .get("multi_select")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && choices.is_some();
        normalized.push(NormalizedQuestion {
            qid: format!("q{index}"),
            question: text,
            choices: choices.clone().map(|c| mark_recommended(&c)),
            choices_offered: choices,
            multi_select: multi,
        });
    }
    Ok(normalized)
}

/// One question's status: `answered` with the cleaned value, `skipped`
/// when the surface locked it empty, else `unanswered`.
///
/// PARITY: `_response_status` (upstream lines 87-92).
fn response_status(
    qid: &str,
    answers: &serde_json::Map<String, Value>,
    multi: bool,
) -> (String, Option<Value>) {
    let raw = answers.get(qid);
    let cleaned = match raw {
        None => None,
        Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(v) => {
            let c = clean_answer(Some(v), multi);
            let empty = match &c {
                Value::String(s) => s.is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Null => true,
                _ => false,
            };
            if empty { None } else { Some(c) }
        }
    };
    if let Some(value) = cleaned {
        return ("answered".to_string(), Some(value));
    }
    if raw.is_some() {
        ("skipped".to_string(), None)
    } else {
        ("unanswered".to_string(), None)
    }
}

/// Result JSON from a callback reply
/// `{"answers": {qid: raw | None}, "outcome", "notice"?}`.
///
/// PARITY: `_result` (upstream lines 95-112).
fn build_result(
    normalized: &[NormalizedQuestion],
    reply: &Value,
    shown: &[NormalizedQuestion],
) -> Result<String, String> {
    let answers: serde_json::Map<String, Value> = reply
        .get("answers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let outcome = reply
        .get("outcome")
        .ok_or_else(|| "reply is missing outcome".to_string())?;
    let mut responses = Vec::new();
    for (entry, seen) in normalized.iter().zip(shown.iter()) {
        let (status, mut value) = response_status(&entry.qid, &answers, entry.multi_select);
        let seen_offered = seen.choices_offered.clone().unwrap_or_default();
        let raw_offered = entry.choices_offered.clone().unwrap_or_default();
        if !seen_offered.is_empty() {
            let back: HashMap<&str, &str> = seen_offered
                .iter()
                .zip(raw_offered.iter())
                .map(|(display, raw)| (display.as_str(), raw.as_str()))
                .collect();
            if !back.is_empty() {
                if let Some(v) = value {
                    value = Some(match v {
                        Value::Array(items) => Value::Array(
                            items
                                .into_iter()
                                .map(|item| match item {
                                    Value::String(s) => Value::String(
                                        back.get(s.as_str()).map(|r| r.to_string()).unwrap_or(s),
                                    ),
                                    other => other,
                                })
                                .collect(),
                        ),
                        Value::String(s) => Value::String(
                            back.get(s.as_str()).map(|r| r.to_string()).unwrap_or(s),
                        ),
                        other => other,
                    });
                }
            }
        }
        responses.push(json!({
            "question": entry.question,
            "choices_offered": entry.choices_offered,
            "status": status,
            "user_response": value.unwrap_or(Value::Null),
        }));
    }
    let mut result = serde_json::Map::new();
    result.insert("responses".to_string(), Value::Array(responses));
    result.insert("outcome".to_string(), outcome.clone());
    let has_notice = match reply.get("notice") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Bool(true)) => true,
    };
    if has_notice {
        if let Some(notice) = reply.get("notice") {
            result.insert("notice".to_string(), Value::String(notice.to_string_value()));
        }
    }
    serde_json::to_string(&Value::Object(result)).map_err(|e| e.to_string())
}

trait ValueString {
    fn to_string_value(&self) -> String;
}

impl ValueString for Value {
    fn to_string_value(&self) -> String {
        match self {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }
    }
}

/// Dedupe identical display labels (`redact alike` case upstream): the
/// second `***` becomes `*** (2)`, so a pick maps back to its own raw.
///
/// PARITY: `prose` inner loop (upstream lines 126-136, minus redaction).
fn dedupe_labels(texts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in texts {
        let mut label = text.clone();
        let mut n = 1;
        while out.contains(&label) {
            n += 1;
            label = format!("{text} ({n})");
        }
        out.push(label);
    }
    out
}

/// Ask 1-5 questions in one call. `callback` receives the shown
/// (display-copy) list and replies `{"answers", "outcome", "notice"?}`.
///
/// PARITY: `clarify_tool` (upstream lines 115-151, minus the
/// redact/observer seams documented above).
pub fn clarify_tool(questions: &Value, callback: Option<ClarifyToolCallback>) -> String {
    let normalized = match normalize_questions(questions) {
        Ok(list) => list,
        Err(error) => return tool_error(error, &[]),
    };
    let Some(callback) = callback else {
        return tool_error(UNAVAILABLE, &[]);
    };
    // Every surface renders the prose display copy; the result echoes raw.
    let shown: Vec<NormalizedQuestion> = normalized
        .iter()
        .map(|q| {
            let offered = q.choices_offered.clone().map(|c| dedupe_labels(&c));
            let question = dedupe_labels(&[q.question.clone()])
                .into_iter()
                .next()
                .unwrap_or_default();
            NormalizedQuestion {
                qid: q.qid.clone(),
                question,
                choices: offered.clone().map(|o| mark_recommended(&o)),
                choices_offered: offered,
                multi_select: q.multi_select,
            }
        })
        .collect();
    let reply = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        callback(shown.clone())
    })) {
        Ok(reply) => reply,
        Err(panic) => {
            let detail = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "callback raised".to_string());
            return tool_error(format!("Failed to get user input: {detail}"), &[]);
        }
    };
    if !reply.is_object() {
        return tool_error("Failed to get user input: reply must be an object", &[]);
    }
    match build_result(&normalized, &reply, &shown) {
        Ok(output) => output,
        Err(detail) => tool_error(format!("Failed to get user input: {detail}"), &[]),
    }
}

/// Clarify has no external requirements.
///
/// PARITY: `check_clarify_requirements` (upstream lines 154-156).
pub fn check_clarify_requirements() -> bool {
    true
}

/// PARITY: `CLARIFY_SCHEMA` (upstream lines 159-212).
pub static CLARIFY_TOOL_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "clarify",
        "description": (
            "Ask the user one or more questions when you need a decision or feedback. "
            "Pass every question "
            "in `questions` — a single question is a "
            "one-entry array, and several INDEPENDENT questions belong in ONE "
            "call (one form beats a chain of clarify calls; if one answer would "
            "change another question, ask separately). Per question: "
            "single-select (put your recommended "
            "option FIRST, the UI marks it '(Recommended)' and auto-appends an "
            "'Other' free-text row), multi-select (multi_select=true), or "
            "open-ended (omit choices). Options go ONLY in `choices`, never "
            "enumerated inside the question text (choices render as pickable "
            "rows; options written into the question are dead prose the user "
            "can't click). Result: {responses: [...], outcome} in question order. "
            "Each response has status answered, skipped or unanswered "
            "(user_response is null unless answered); outcome is submitted, "
            "cancelled, timed_out or undelivered, with a notice saying why "
            "when the wait ended without a submit. Prefer deciding "
            "low-stakes questions yourself; don't use this for dangerous-command "
            "confirmation (the terminal tool handles that)."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_QUESTIONS,
                    "description": (
                        "The question(s). Each: question text (options excluded), "
                        "optional choices (recommended first; omit for free-text), "
                        "optional multi_select. Responses come back in question "
                        "order with the question text echoed."
                    ),
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": {"type": "string"},
                            "choices": {
                                "type": "array",
                                "items": {"type": "string"},
                                "maxItems": MAX_CHOICES,
                            },
                            "multi_select": {"type": "boolean"},
                        },
                        "required": ["question"],
                    },
                },
            },
            "required": ["questions"],
        },
    })
});

struct ClarifyToolHandler;

impl ToolHandler for ClarifyToolHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `clarify_tool(args.get("questions"), callback=kw.get("callback"))`.
        let questions = args.get("questions").cloned().unwrap_or(Value::Null);
        ToolResult::Text(clarify_tool(&questions, tool_callback()))
    }
}

pub struct ClarifyToolCheck;

impl CheckFn for ClarifyToolCheck {
    fn check(&self) -> bool {
        check_clarify_requirements()
    }
}

/// Register the `clarify` tool (`clarify` toolset, emoji ❓).
///
/// PARITY: `registry.register(name="clarify", ...)` (upstream lines 217-225).
pub fn register_clarify_tool() {
    registry()
        .register(
            "clarify",
            "clarify",
            CLARIFY_TOOL_SCHEMA.clone(),
            Arc::new(ClarifyToolHandler),
            Some(Arc::new(ClarifyToolCheck)),
            Some("check_clarify_requirements"),
            vec![],
            None,
            Some("❓".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register clarify");
}
