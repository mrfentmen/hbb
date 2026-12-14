//! Thread-safe positive refusal evidence bound to the attempt's original
//! turn.
//!
//! PARITY: `agent/turn_tool_tally.py` @ a6d60ed (whole module, lines 1-60).
//! The tally counts what a turn's tool calls DID: every executed attempt
//! (even one whose arguments never parsed — it counts before the execution
//! middleware runs, else one malformed call beside one refused call would
//! read as every call refused) and the positive refusals: middleware-
//! blocked calls and the terminal tool's guard envelopes.
//!
//! Divergences: upstream keeps the tally dict on the agent object mutated
//! under a module-level lock; here the tally is a plain struct the turn owns
//! (the loop's single-threaded turn body is the lock — document: callers
//! that share it across threads wrap it). The `track_attempt` decorator
//! becomes explicit calls: [`TurnToolTally::count_attempt`] before the run,
//! [`record_attempt_outcome`] after it.

use serde_json::{json, Value};

/// The turn's tool-call tally.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnToolTally {
    attempted: u64,
    refused: u64,
    refused_names: Vec<String>,
}

impl TurnToolTally {
    /// Book one attempt that is not a refusal.
    ///
    /// PARITY: `count_attempt` (upstream lines 35-43).
    pub fn count_attempt(&mut self) {
        self.attempted += 1;
    }

    /// Record one positive refusal: the count always increments; the name
    /// joins the evidence list once, capped at five names.
    ///
    /// PARITY: `track_attempt`'s refusal arm (upstream lines 53-58).
    pub fn record_refusal(&mut self, name: &str) {
        self.refused += 1;
        if !self.refused_names.iter().any(|known| known == name)
            && self.refused_names.len() < 5
        {
            self.refused_names.push(name.to_owned());
        }
    }

    /// Write the tally into the turn's result dict — only when at least one
    /// attempt ran (a turn with no tool calls carries no tally fields).
    ///
    /// PARITY: `export` (upstream lines 14-19): the dict result gains
    /// `tool_calls_attempted`, `tool_calls_refused`, and
    /// `tool_calls_refused_names` (a copy).
    pub fn export_into(&self, result: &mut Value) {
        if self.attempted == 0 {
            return;
        }
        if let Some(map) = result.as_object_mut() {
            map.insert("tool_calls_attempted".into(), json!(self.attempted));
            map.insert("tool_calls_refused".into(), json!(self.refused));
            map.insert(
                "tool_calls_refused_names".into(),
                json!(self.refused_names),
            );
        }
    }

    /// The count of attempted calls.
    pub fn attempted(&self) -> u64 {
        self.attempted
    }

    /// The count of positive refusals.
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The refused tool names (evidence, capped at five).
    pub fn refused_names(&self) -> &[String] {
        &self.refused_names
    }
}

/// The terminal tool's refusal envelope: a positive refusal to record, not a
/// failure.
///
/// PARITY: `_guard_refused` (upstream lines 22-32): only the `terminal`
/// tool; a str result under 65536 chars whose stripped form starts with `{`
/// and parses to a dict with `output == ""`, `exit_code` in `(-1, 1)` (-1 =
/// the approval/workdir envelope, 1 = the terminal guards' `_blocked_json`),
/// an `error` key, and either `status` in `("blocked", "pending_approval")`
/// or `approval_pending is True`. Python's `1.0 in (-1, 1)` is truthy, so a
/// float-integral exit code matches.
pub fn guard_refused(name: &str, result: Option<&str>) -> bool {
    if name != "terminal" {
        return false;
    }
    let Some(result) = result else {
        return false;
    };
    if result.len() >= 65536 {
        return false;
    }
    if !result.trim_start().starts_with('{') {
        return false;
    }
    let Ok(body) = serde_json::from_str::<Value>(result) else {
        return false;
    };
    let Some(map) = body.as_object() else {
        return false;
    };
    let exit_code_ok = map
        .get("exit_code")
        .and_then(|value| value.as_f64())
        .is_some_and(|code| code == -1.0 || code == 1.0);
    let approval_pending = map.get("approval_pending") == Some(&Value::Bool(true));
    map.get("output").and_then(|value| value.as_str()) == Some("")
        && exit_code_ok
        && map.contains_key("error")
        && (matches!(
            map.get("status").and_then(|value| value.as_str()),
            Some("blocked") | Some("pending_approval")
        ) || approval_pending)
}

/// Record the outcome of one tracked attempt: middleware short-circuits and
/// the terminal guard's refusal envelope are positive refusals; exceptions
/// and unfinished calls are attempts, never refusals (execution middleware
/// may replace a call with a real result — cache, Relay handoff).
///
/// PARITY: `track_attempt`'s decision (upstream lines 53-58): `blocked or
/// _guard_refused(...)`.
pub fn record_attempt_outcome(
    tally: &mut TurnToolTally,
    name: &str,
    blocked: bool,
    result: Option<&str>,
) {
    if blocked || guard_refused(name, result) {
        tally.record_refusal(name);
    }
}
