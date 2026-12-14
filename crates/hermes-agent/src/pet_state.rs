//! Map agent activity → a [`PetState`].
//!
//! PARITY: `agent/pet/state.py` @ a6d60ed (whole module, lines 1-60). The one
//! place the "what is the agent doing?" → "which row?" decision lives; CLI,
//! TUI and Desktop (TS mirror of this priority order) feed it the signals
//! they track.
//!
//! Divergences: `PetState` (the string enum in `agent/pet/constants.py`,
//! lines 56-65) is that row's — the enum is declared here with the same
//! snake_case wire values until the constants row lands, so the mapping is
//! testable; `todos_all_done` reads dict rows only (upstream also duck-types
//! objects with a `.status` attribute — unrepresentable over JSON values).

use serde::{Deserialize, Serialize};

/// The pet animation state. PARITY: `agent/pet/constants.py` lines 56-65
/// (`PetState(str, Enum)` — the values are the wire names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetState {
    Idle,
    Wave,
    Run,
    Failed,
    Review,
    Jump,
    Waiting,
}

/// True iff ≥1 todo and all completed/cancelled (the `JUMP` celebrate beat;
/// mirrors the TUI's `isTodoDone`).
///
/// PARITY: `todos_all_done` (upstream lines 15-20): an absent/None list is
/// false; an item without a status (or a non-dict row) breaks the `all`.
pub fn todos_all_done(todos: Option<&[serde_json::Value]>) -> bool {
    let Some(todos) = todos else {
        return false;
    };
    if todos.is_empty() {
        return false;
    }
    todos.iter().all(|todo| {
        todo.get("status")
            .and_then(|status| status.as_str())
            .is_some_and(|status| status == "completed" || status == "cancelled")
    })
}

/// Resolve the animation state from coarse activity signals.
///
/// PARITY: `derive_pet_state` (upstream lines 23-60). Priority (highest
/// first) — only one row can show at a time, so the most salient signal
/// wins: error → `FAILED`; celebrate → `JUMP`; just_completed → `WAVE`;
/// awaiting_input → `WAITING` (outranks the in-flight signals below because
/// the turn is paused on *you*, even mid tool call); tool_running → `RUN`;
/// reasoning → `REVIEW`; busy → `RUN`; otherwise `IDLE`.
pub fn derive_pet_state(
    busy: bool,
    awaiting_input: bool,
    error: bool,
    celebrate: bool,
    just_completed: bool,
    tool_running: bool,
    reasoning: bool,
) -> PetState {
    let ranked = [
        (error, PetState::Failed),
        (celebrate, PetState::Jump),
        (just_completed, PetState::Wave),
        (awaiting_input, PetState::Waiting),
        (tool_running, PetState::Run),
        (reasoning, PetState::Review),
        (busy, PetState::Run),
    ];
    ranked
        .into_iter()
        .find(|(flag, _)| *flag)
        .map(|(_, state)| state)
        .unwrap_or(PetState::Idle)
}
