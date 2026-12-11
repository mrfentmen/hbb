//! The one reading of a `/rollback` argument every surface shares.
//!
//! PARITY: `agent/checkpoints/refs.py` @ a6d60ed (whole module, 23 lines).
//!
//! A hash copied from the `/rollback` list keeps naming the same checkpoint
//! after another is taken (a list position moves), and a short hash can be
//! all digits. A digit string without a leading zero is a list number while
//! it is in range (`1..=N`); any other string of 4+ characters (the hash
//! minimum) is a hash. Shorter out-of-range digits stay main's "Invalid
//! checkpoint number" error.
//!
//! shortcut: ASCII digits only — Python `str.isdigit()` also accepts
//! Unicode digits (and `int()` parses some of them); upgrade only if an
//! upstream surface is shown to feed non-ASCII refs here.

use serde_json::{Map, Value};

/// PARITY: `_MIN_HASH` (upstream line 11) — shortest hash-shaped ref.
pub const MIN_HASH_LEN: usize = 4;

/// PARITY: the upstream `ValueError`, message verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRefError {
    pub message: String,
}

impl std::fmt::Display for CheckpointRefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CheckpointRefError {}

/// PARITY: `resolve_checkpoint_ref` (upstream lines 14-23).
///
/// `checkpoints` is `list_checkpoints`, newest first; each entry is read
/// with `dict.get("hash", ref)` semantics — a present key passes its value
/// through as-is, an absent key falls back to the digit string itself.
pub fn resolve_checkpoint_ref(
    checkpoints: &[Map<String, Value>],
    reference: &str,
) -> Result<Value, CheckpointRefError> {
    let reference = reference.trim();
    let is_digits = !reference.is_empty()
        && reference.bytes().all(|byte| byte.is_ascii_digit());
    if is_digits && !reference.starts_with('0') {
        // `int(ref) <= len(checkpoints)`; a digit string too long for
        // `usize` is out of range by construction and falls through.
        if let Ok(number) = reference.parse::<usize>() {
            if number >= 1 && number <= checkpoints.len() {
                let entry = &checkpoints[number - 1];
                return Ok(match entry.get("hash") {
                    Some(hash) => hash.clone(),
                    None => Value::String(reference.to_string()),
                });
            }
        }
    }
    if is_digits && reference.len() < MIN_HASH_LEN {
        return Err(CheckpointRefError {
            message: format!(
                "Invalid checkpoint number. Use 1-{}.",
                checkpoints.len()
            ),
        });
    }
    Ok(Value::String(reference.to_string()))
}
