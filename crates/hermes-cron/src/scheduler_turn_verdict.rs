//! Turn-level failure evidence shared by cron execution and receipt recovery.
//!
//! PARITY: `cron/scheduler_turn_verdict.py` @ a6d60ed (26 LOC). Upstream
//! behavior test: `tests/cron/test_scheduler_turn_verdict.py` — that file
//! drives the scheduler/tally seam end-to-end; the cases here pin this
//! module's own verdict contract, which is what that test ultimately
//! asserts through the seam.
//!
//! Python `str.splitlines()` also splits on vertical whitespace and
//! Unicode line boundaries; Rust `lines()` splits on `\n`/`\r\n` only.
//! Cron final responses are newline-joined, and the marker must be the
//! exact standalone first line either way — documented divergence for
//! exotic line boundaries inside a final response.

use serde_json::Value;

/// `CRON_FAILURE_MARKER` — only this exact standalone first line declares
/// failure.
pub const CRON_FAILURE_MARKER: &str = "[CRON_FAILURE]";

/// PARITY: `_cron_failure_marker_error` — the evidence after a standalone
/// marker first line, or the default failure sentence when the marker
/// carries no evidence. `None` when the first line is not exactly the
/// marker (trailing whitespace tolerated, leading is not).
pub fn cron_failure_marker_error(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let first = lines.next()?;
    if first.trim_end() != CRON_FAILURE_MARKER {
        return None;
    }
    let evidence = lines.collect::<Vec<_>>().join("\n");
    let evidence = evidence.trim();
    if evidence.is_empty() {
        Some("Cron agent reported failure.".to_owned())
    } else {
        Some(evidence.to_owned())
    }
}

/// Integer tally field from a turn-result value. Upstream tallies export
/// ints; a non-integral JSON number never equals an int tally in the
/// comparisons below, mirroring Python's `refused != attempted` on
/// mismatched numeric types.
fn tally_int(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_i64().or_else(|| {
        value
            .and_then(Value::as_f64)
            .filter(|f| f.fract() == 0.0)
            .map(|f| f as i64)
    })?;
    Some(number)
}

/// PARITY: `refused_turn_error` — the failure sentence when every tool
/// call in an otherwise-completed turn was refused, else `None`. A
/// failure marker in the final response already declares the failure, so
/// the refusal verdict stays silent. The refused-names info log fires
/// exactly when the verdict fires (upstream `logging.info`); names
/// rendering in the log line is the one deliberate divergence (Rust
/// debug list vs Python list repr) and never reaches the returned error.
pub fn refused_turn_error(result: &Value, final_response: &str) -> Option<String> {
    if cron_failure_marker_error(final_response).is_some() {
        return None;
    }
    let attempted = tally_int(result.get("tool_calls_attempted"))?;
    let refused = tally_int(result.get("tool_calls_refused"))?;
    if attempted <= 0 || refused != attempted {
        return None;
    }
    let names = match result.get("tool_calls_refused_names") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    log::info!("Cron turn refused tools: {names:?}");
    Some(
        "Every tool call in this run was refused before it ran \
         (by a plugin, guardrail, scope, terminal guard or approval policy); no work was done."
            .to_owned(),
    )
}
