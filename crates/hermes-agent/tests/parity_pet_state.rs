//! Rust parity test for `agent/pet/state.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (the consumers are
//! the CLI/TUI/Desktop pet rows), so the tests derive from the module
//! source: the strict priority order and the todos-all-done celebrate gate.

use hermes_agent::pet_state::{derive_pet_state, todos_all_done, PetState};
use serde_json::json;

// TIER: unit — the strict priority: the most salient signal wins over all
// lower ones, and the first-ranked flag wins ties.
// PARITY: agent/pet/state.py lines 33-60 (the ranked table)
#[test]
fn priority_order_is_strict() {
    let all = (true, true, true, true, true, true, true);
    assert_eq!(
        derive_pet_state(all.0, all.1, all.2, all.3, all.4, all.5, all.6),
        PetState::Failed
    );
    assert_eq!(
        derive_pet_state(true, true, false, true, true, true, true),
        PetState::Jump
    );
    assert_eq!(
        derive_pet_state(true, true, false, false, true, true, true),
        PetState::Wave
    );
    assert_eq!(
        derive_pet_state(true, true, false, false, false, true, true),
        PetState::Waiting
    );
    assert_eq!(
        derive_pet_state(true, false, false, false, false, true, true),
        PetState::Run
    );
    assert_eq!(
        derive_pet_state(true, false, false, false, false, false, true),
        PetState::Review
    );
    assert_eq!(
        derive_pet_state(true, false, false, false, false, false, false),
        PetState::Run
    );
    assert_eq!(
        derive_pet_state(false, false, false, false, false, false, false),
        PetState::Idle
    );
}

// TIER: unit — tool_running and busy both map to RUN (the animation row is
// the same; only the ranking differs).
// PARITY: agent/pet/state.py lines 44-52
#[test]
fn tool_running_and_busy_share_the_run_row() {
    assert_eq!(
        derive_pet_state(false, false, false, false, false, true, false),
        PetState::Run
    );
}

// TIER: unit — mirrors todos_all_done: ≥1 todo AND every status in
// {completed, cancelled}; an absent list, an empty one, a non-dict row, or a
// missing status breaks it.
// PARITY: agent/pet/state.py lines 15-20
#[test]
fn todos_all_done_rules() {
    assert!(!todos_all_done(None));
    assert!(!todos_all_done(Some(&[])));
    let done = [
        json!({"status": "completed"}),
        json!({"status": "cancelled"}),
    ];
    assert!(todos_all_done(Some(&done)));
    let pending = [json!({"status": "completed"}), json!({"status": "pending"})];
    assert!(!todos_all_done(Some(&pending)));
    let missing = [
        json!({"status": "completed"}),
        json!({"title": "no status"}),
    ];
    assert!(!todos_all_done(Some(&missing)));
    let junk = [json!("a string row")];
    assert!(!todos_all_done(Some(&junk)));
}
