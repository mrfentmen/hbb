//! Bounded immutable input references carried by compacting policy
//! callers.
//!
//! PARITY: `gateway/hosted_room_task_input.py` @ a6d60ed (whole module,
//! 25 lines).
//!
//! Upstream works on a raw `dict` and returns a fresh
//! `{"watermark": w, "event_seqs": [...]}` copy; this port layers the same
//! validation as a typed [`TaskInput`] over `serde_json::Value`, plus a
//! raw-document form [`validate_task_input_at`] that returns the validated
//! copy in the upstream dict shape. Every refusal raises the upstream
//! message verbatim (`ValueError` → [`TaskInputError::message`]).

use serde_json::{Map, Value};

/// PARITY: `MAX_TASK_INPUT_EVENTS` (upstream line 5) — bound on the carried
/// event references.
pub const MAX_TASK_INPUT_EVENTS: usize = 128;

/// A validated task-input context (upstream's returned dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInput {
    /// PARITY: `watermark` — events at or below it are already covered.
    pub watermark: i64,
    /// PARITY: `event_seqs` — strictly increasing, each above the watermark
    /// and at most `2**63 - 1`.
    pub event_seqs: Vec<i64>,
}

/// PARITY: the upstream `ValueError` messages, verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInputError {
    message: &'static str,
}

impl TaskInputError {
    /// The upstream refusal text for this failure.
    pub fn message(&self) -> &'static str {
        self.message
    }
}

impl std::fmt::Display for TaskInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for TaskInputError {}

fn refuse(message: &'static str) -> TaskInputError {
    TaskInputError { message }
}

/// Python `type(x) is int`: JSON booleans are not ints, and only an
/// in-range integer qualifies (`2**63 - 1` ceiling enforced by callers).
fn as_python_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        _ => None,
    }
}

/// PARITY: `validate_task_input` (upstream lines 8-25) on a raw document,
/// returning the validated `{"watermark", "event_seqs"}` copy.
pub fn validate_task_input_at(value: &Value) -> Result<Map<String, Value>, TaskInputError> {
    let validated = validate_task_input(value)?;
    let mut out = Map::new();
    out.insert("watermark".to_string(), Value::from(validated.watermark));
    out.insert(
        "event_seqs".to_string(),
        Value::Array(
            validated
                .event_seqs
                .iter()
                .map(|seq| Value::from(*seq))
                .collect(),
        ),
    );
    Ok(out)
}

/// PARITY: `validate_task_input` (upstream lines 8-25), typed form. The
/// key set must be exactly `{"watermark", "event_seqs"}`; the watermark is
/// a non-negative `int` (bool rejected, as `type(True) is int` is False
/// upstream); `event_seqs` is a list of 1..=[`MAX_TASK_INPUT_EVENTS`]
/// ints, strictly increasing after the watermark, each at most `2**63-1`.
pub fn validate_task_input(value: &Value) -> Result<TaskInput, TaskInputError> {
    let object = match value {
        Value::Object(object) => object,
        _ => return Err(refuse("invalid task input context")),
    };
    if object.len() != 2 || !object.contains_key("watermark") || !object.contains_key("event_seqs")
    {
        return Err(refuse("invalid task input context"));
    }
    let watermark = match object.get("watermark").and_then(as_python_int) {
        Some(watermark) if watermark >= 0 => watermark,
        _ => return Err(refuse("invalid task input watermark")),
    };
    let seqs = match object.get("event_seqs") {
        Some(Value::Array(seqs)) if !seqs.is_empty() && seqs.len() <= MAX_TASK_INPUT_EVENTS => {
            seqs
        }
        _ => return Err(refuse("task input context exceeded its bound")),
    };
    let mut event_seqs = Vec::with_capacity(seqs.len());
    let mut previous = watermark;
    for seq in seqs {
        let seq = match as_python_int(seq) {
            Some(seq) if previous < seq => seq,
            _ => {
                return Err(refuse(
                    "task input sequences must be increasing after the watermark",
                ))
            }
        };
        previous = seq;
        event_seqs.push(seq);
    }
    Ok(TaskInput {
        watermark,
        event_seqs,
    })
}
