//! Whether a `/loop` tick's turn may run at all.
//!
//! PARITY: `gateway/run_loop_acceptance.py` @ a6d60ed (whole module, 55 LOC).
//!
//! A tick is claimed with a token (`LoopState.queued_turn`) that names the turn
//! it runs as: the admission identity `["loop-tick", route, <token>]`. Under a
//! session authority that turn may wait in the durable FIFO behind a running
//! reply; a `/loop stop`, `off`, `clear` or a replacing `/loop` drops the claim
//! meanwhile, and the turn must then never run. The admitted turn carries the
//! identity as its `message_id`; the adapter path (no authority) carries the
//! token in `metadata[LOOP_TICK_METADATA]`.
//!
//! LAYERING NOTE: upstream checks ownership inside
//! `runner._run_in_executor_with_context`, and `LoopManager` belongs to the
//! CLI. This crate owns neither, so [`loop_tick_is_current`] takes the
//! ownership check as a callback. The caller performs the executor hop and
//! supplies the real `LoopManager.owns_tick` for each session scope; no
//! ownership policy or fallback lives here.

use serde_json::{Map, Value};

/// PARITY: `LOOP_TICK_METADATA`.
pub const LOOP_TICK_METADATA: &str = "loop_tick_id";

/// The admitted turn as the acceptance check sees it.
#[derive(Debug, Clone, Default)]
pub struct LoopTickEvent {
    pub message_id: Option<String>,
    pub metadata: Map<String, Value>,
}

/// PARITY: `claim_of_identity` (upstream lines 30-38).
///
/// The claim token in a `["loop-tick", route, <token>]` admission identity,
/// else `None`. Only a JSON list of exactly three strings with the frozen
/// producer is a tick identity; a malformed or foreign identity claims nothing.
pub fn claim_of_identity(identity: Option<&str>) -> Option<String> {
    let identity = identity?;
    if !identity.starts_with("[\"loop-tick\"") {
        return None;
    }
    let parts = serde_json::from_str::<Value>(identity).ok()?;
    let parts = parts.as_array()?;
    if parts.len() != 3 {
        return None;
    }
    parts[2].as_str().map(str::to_owned)
}

/// PARITY: `loop_tick_id` (upstream lines 20-27).
///
/// The adapter path's metadata token wins over the admitted `message_id`;
/// an empty or non-string metadata token falls through to the identity.
pub fn loop_tick_id(event: &LoopTickEvent) -> Option<String> {
    if let Some(token) = event
        .metadata
        .get(LOOP_TICK_METADATA)
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
    {
        return Some(token.to_owned());
    }
    claim_of_identity(event.message_id.as_deref())
}

/// PARITY: `dict.fromkeys(filter(None, (session_id, metadata["gateway_session_id"])))`
/// in `owned` (upstream line 49): non-empty scopes, in order, without repeats.
fn session_scopes<'a>(event: &'a LoopTickEvent, session_id: &'a str) -> Vec<&'a str> {
    let gateway_session_id = event
        .metadata
        .get("gateway_session_id")
        .and_then(Value::as_str);
    let mut scopes = Vec::new();
    for scope in [Some(session_id), gateway_session_id].into_iter().flatten() {
        if !scope.is_empty() && !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    scopes
}

/// PARITY: `loop_tick_is_current` (upstream lines 41-55).
///
/// `owns_tick(session_id, tick)` is `LoopManager(session_id=...).owns_tick(tick)`;
/// it is called once per distinct non-empty session scope. A turn that is not a
/// tick, or a tick whose claim still exists in any scope, may run. A dropped
/// claim returns `false` and is logged by token only, never by user content.
pub fn loop_tick_is_current(
    owns_tick: impl Fn(&str, &str) -> bool,
    event: &LoopTickEvent,
    session_id: &str,
) -> bool {
    let Some(tick) = loop_tick_id(event) else {
        return true;
    };
    if session_scopes(event, session_id)
        .into_iter()
        .any(|scope| owns_tick(scope, &tick))
    {
        return true;
    }
    log::info!("Dropping a /loop tick whose loop was stopped or replaced before it ran ({tick})");
    false
}
