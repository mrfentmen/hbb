//! Bounded immutable input references carried by compacting policy callers.
//!
//! PARITY: `gateway/hosted_room_task_input.py` @ a6d60ed (whole module).
//!
//! Upstream takes an untyped `Any` and returns a normalized `dict`, raising
//! `ValueError` with four distinct messages. The Rust form takes a
//! `serde_json::Value` and returns a normalized JSON object; the four
//! `TaskInputError` variants carry the same messages via `Display`. JSON
//! booleans are not integers, matching Python's `type(x) is int` (which also
//! excludes `bool`).

use std::fmt;

use serde_json::{Map, Value};

/// PARITY: `MAX_TASK_INPUT_EVENTS` (upstream line 6).
pub const MAX_TASK_INPUT_EVENTS: usize = 128;

/// PARITY: the four `ValueError` messages in `validate_task_input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskInputError {
    InvalidContext,
    InvalidWatermark,
    BoundExceeded,
    NotIncreasing,
}

impl TaskInputError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidContext => "invalid task input context",
            Self::InvalidWatermark => "invalid task input watermark",
            Self::BoundExceeded => "task input context exceeded its bound",
            Self::NotIncreasing => "task input sequences must be increasing after the watermark",
        }
    }
}

impl fmt::Display for TaskInputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for TaskInputError {}

/// PARITY: `validate_task_input` (upstream lines 9-25).
pub fn validate_task_input(value: &Value) -> Result<Value, TaskInputError> {
    let object = match value.as_object() {
        Some(object) if object.len() == 2 => object,
        _ => return Err(TaskInputError::InvalidContext),
    };
    let (watermark, seqs) = match (object.get("watermark"), object.get("event_seqs")) {
        (Some(watermark), Some(seqs)) => (watermark, seqs),
        _ => return Err(TaskInputError::InvalidContext),
    };

    let watermark = watermark.as_u64().ok_or(TaskInputError::InvalidWatermark)?;

    let seqs = match seqs.as_array() {
        Some(seqs) if (1..=MAX_TASK_INPUT_EVENTS).contains(&seqs.len()) => seqs,
        _ => return Err(TaskInputError::BoundExceeded),
    };

    let mut previous = watermark;
    let mut normalized = Vec::with_capacity(seqs.len());
    for seq in seqs {
        let seq = seq
            .as_u64()
            .filter(|&seq| seq <= i64::MAX as u64 && seq > previous)
            .ok_or(TaskInputError::NotIncreasing)?;
        previous = seq;
        normalized.push(Value::Number(seq.into()));
    }

    let mut result = Map::new();
    result.insert("watermark".to_string(), Value::Number(watermark.into()));
    result.insert("event_seqs".to_string(), Value::Array(normalized));
    Ok(Value::Object(result))
}
