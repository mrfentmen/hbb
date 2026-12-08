//! Live state a `message_agent` sender hears about a teammate's Bot Chat.
//!
//! PARITY: `gateway/session_bot_state.py` @ a6d60ed (whole module).
//!
//! The state is read on the owner loop and never persisted: a receipt holds
//! outcomes, not a snapshot that is stale a second later. The authority,
//! its runner drain flag, and the live session's pending prompts are owned
//! here; the gateway's full `SessionAuthority` is not ported yet.

use std::collections::HashMap;

/// PARITY: `SessionHandle.execution_state` in `gateway/session_contract.py`.
/// Only `Running` lets the sender see a parked prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Idle,
    Running,
    Waiting,
    Unknown,
    Terminal,
}

/// PARITY: one entry of `live.controls.snapshot(session_id, generation)`.
/// `active` is false once the approval/clarify has been resolved.
#[derive(Debug, Clone)]
pub struct PendingPrompt {
    pub kind: &'static str,
    pub generation: u64,
    pub active: bool,
}

/// PARITY: the live session projection read by `bot_chat_state`.
#[derive(Debug, Clone)]
pub struct LiveSession {
    pub execution_state: ExecutionState,
    pub execution_generation: u64,
    pub pending: Vec<PendingPrompt>,
}

/// PARITY: the owner fields `bot_chat_state` reads from `SessionAuthority`
/// and its runner.
#[derive(Debug, Default)]
pub struct BotChatAuthority {
    pub retiring: bool,
    pub draining: bool,
    pub sessions: HashMap<String, LiveSession>,
}

/// PARITY: `bot_chat_state` (upstream lines 14-27).
///
/// Paused wins over every other state; a prompt only parks a running turn
/// when it is still active on that turn's generation. Approval is reported
/// before clarify (upstream `_WAITING_KINDS` order).
pub fn bot_chat_state(authority: &BotChatAuthority, session_id: &str) -> &'static str {
    if authority.retiring || authority.draining {
        return "paused";
    }
    let Some(live) = authority.sessions.get(session_id) else {
        return "idle";
    };
    if live.execution_state != ExecutionState::Running {
        return "idle";
    }
    let waiting = |kind: &str| {
        live.pending.iter().any(|prompt| {
            prompt.active
                && prompt.kind == kind
                && prompt.generation == live.execution_generation
        })
    };
    if waiting("approval") {
        "waiting_approval"
    } else if waiting("clarify") {
        "waiting_clarify"
    } else {
        "working"
    }
}
