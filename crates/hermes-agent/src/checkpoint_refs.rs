//! Shared reading of a `/rollback` argument: a checkpoint list number or hash.
//!
//! PARITY: `agent/checkpoints/refs.py` @ a6d60ed (whole module, lines 1-23).
//!
//! A hash copied from the `/rollback` list keeps naming the same checkpoint after
//! another is taken (a list position moves), and a short hash can be all digits.
//! A digit string without a leading zero is a list number while it is in range
//! (`1..N`); any other string of [`MIN_HASH_LEN`] or more characters is a hash.
//! Shorter out-of-range digits stay main's "Invalid checkpoint number" error.
//!
//! `checkpoints` is `CheckpointManager.list_checkpoints(cwd)` (newest first;
//! `agent/checkpoints/manager.py` line 1071), whose rows carry a `hash` key.
//! Upstream has no dedicated test module; the behavior is pinned here against the
//! module docstring and its callers (`hermes_cli/cli_session_mixin.py` lines
//! 265-272, `tests/gateway/test_session_tui_ops.py` lines 227-235).
//!
//! DOCUMENTED DIVERGENCE: Python `str.isdigit()` also accepts non-ASCII digits,
//! some of which `int()` rejects; only ASCII decimal digits are list numbers
//! here. A digit string too long for `usize` falls through as a hash, matching
//! Python's arbitrary-precision integer being out of range for a short list.

use serde_json::Value;

/// Minimum hash length (upstream `_MIN_HASH`).
pub const MIN_HASH_LEN: usize = 4;

/// PARITY: the `ValueError` raised for a short, out-of-range list number
/// (upstream line 22). The message is operator-facing and unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Invalid checkpoint number. Use 1-{count}.")]
pub struct InvalidCheckpointNumber {
    pub count: usize,
}

/// PARITY: `resolve_checkpoint_ref` (upstream lines 13-23). The returned string
/// is the checkpoint's `hash` for an in-range list number, the stripped `ref`
/// otherwise; `restore`/`diff` validate hash pass-through downstream.
pub fn resolve_checkpoint_ref(
    checkpoints: &[Value],
    reference: &str,
) -> Result<String, InvalidCheckpointNumber> {
    let reference = reference.trim();
    let all_digits = !reference.is_empty() && reference.bytes().all(|b| b.is_ascii_digit());

    if all_digits && !reference.starts_with('0') {
        if let Some(index) = reference
            .parse::<usize>()
            .ok()
            .filter(|&n| n <= checkpoints.len())
        {
            // A non-empty digit string without a leading zero is at least 1.
            return Ok(checkpoints[index - 1]
                .get("hash")
                .and_then(Value::as_str)
                .unwrap_or(reference)
                .to_string());
        }
    }
    if all_digits && reference.len() < MIN_HASH_LEN {
        return Err(InvalidCheckpointNumber {
            count: checkpoints.len(),
        });
    }
    Ok(reference.to_string())
}
