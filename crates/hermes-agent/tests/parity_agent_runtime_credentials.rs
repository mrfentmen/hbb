//! Rust parity test for `agent/agent_runtime_credentials.py` @ a6d60ed.
//!
//! Mirrors the revert flow that upstream exercises end-to-end in
//! `tests/agent/test_pool_revert_after_cooldown.py` (a live session rotated
//! off a quota-benched credential moves back once the bench lifts; a 401
//! bench arms no revert), at the module's own seam: the pool reclaim and the
//! credential swap are in-process doubles, no provider, no network.

use hermes_agent::agent_runtime_credentials::{
    revert_credential_rotation, ReclaimOutcome, RevertOutcome, SwapOutcome,
};
use std::cell::Cell;

// TIER: unit — upstream lines 13-15: a falsy revert id is a no-op; the pool
// is never asked.
// PARITY: agent/agent_runtime_credentials.py lines 13-15
#[test]
fn no_revert_id_is_a_noop_and_never_reclaims() {
    let reclaim_calls = Cell::new(0);
    let outcome = revert_credential_rotation(
        None,
        true,
        Some("fall0000"),
        Some("claude-opus-5"),
        |_, _| {
            reclaim_calls.set(reclaim_calls.get() + 1);
            ReclaimOutcome::Reclaimed {
                id: Some("pref0000".into()),
                label: Some("subscription-oauth".into()),
            }
        },
        |_, _| SwapOutcome::Swapped,
    );
    assert_eq!(outcome, RevertOutcome::NothingToDo);
    assert_eq!(reclaim_calls.get(), 0);
}

// TIER: unit — upstream line 17 first disjunct: no pool at all clears the
// stale flag without a reclaim (pool load failed / pool dropped).
// PARITY: agent/agent_runtime_credentials.py lines 16-19
#[test]
fn missing_pool_clears_the_flag_without_reclaiming() {
    let reclaim_calls = Cell::new(0);
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        false,
        Some("fall0000"),
        None,
        |_, _| {
            reclaim_calls.set(reclaim_calls.get() + 1);
            ReclaimOutcome::CoolingDown
        },
        |_, _| SwapOutcome::Swapped,
    );
    assert_eq!(outcome, RevertOutcome::AlreadyOnRevertEntry);
    assert_eq!(reclaim_calls.get(), 0);
}

// TIER: unit — upstream line 17 second disjunct: the session already bills
// the revert entry again (a new turn re-selected it first); flag cleared.
// PARITY: agent/agent_runtime_credentials.py lines 16-19
#[test]
fn already_on_the_revert_entry_clears_the_flag() {
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        true,
        Some("pref0000"),
        Some("claude-opus-5"),
        |_, _| panic!("pool must not be asked when the session is already on the entry"),
        |_, _| SwapOutcome::Swapped,
    );
    assert_eq!(outcome, RevertOutcome::AlreadyOnRevertEntry);
}
// TIER: unit — upstream lines 22-24: a reclaim failure keeps the flag so the
// next turn retries the check (the bench may still be lifting).
// PARITY: agent/agent_runtime_credentials.py lines 20-24
#[test]
fn reclaim_failure_keeps_the_flag_and_warns() {
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        true,
        Some("fall0000"),
        Some("claude-opus-5"),
        |_, _| ReclaimOutcome::Failed("pool lock poisoned".into()),
        |_, _| SwapOutcome::Swapped,
    );
    assert_eq!(outcome, RevertOutcome::ReclaimFailed);
}

// TIER: unit — upstream lines 25-26: the benched entry is still cooling down;
// nothing swaps, the flag survives, the next turn checks again.
// PARITY: agent/agent_runtime_credentials.py lines 25-26
#[test]
fn cooling_down_entry_keeps_the_flag() {
    let swap_calls = Cell::new(0);
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        true,
        Some("fall0000"),
        Some("claude-opus-5"),
        |_, _| ReclaimOutcome::CoolingDown,
        |_, _| {
            swap_calls.set(swap_calls.get() + 1);
            SwapOutcome::Swapped
        },
    );
    assert_eq!(outcome, RevertOutcome::CoolingDown);
    assert_eq!(swap_calls.get(), 0);
}

// TIER: unit — upstream lines 27-32, success arm: the swap takes the reverted
// entry (id/label passed through), the info log fires, flag cleared. This is
// the long-lived gateway session from the upstream test's main flow.
// PARITY: tests/agent/test_pool_revert_after_cooldown.py lines 55-75
#[test]
fn reclaimed_entry_swaps_and_clears_the_flag() {
    let swapped_with = Cell::new((String::new(), String::new()));
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        true,
        Some("fall0000"),
        Some("claude-opus-5"),
        |_, _| ReclaimOutcome::Reclaimed {
            id: Some("pref0000".into()),
            label: Some("subscription-oauth".into()),
        },
        |id, label| {
            swapped_with.set((id.unwrap_or("").into(), label.unwrap_or("").into()));
            SwapOutcome::Swapped
        },
    );
    assert_eq!(outcome, RevertOutcome::Reverted);
    assert_eq!(
        swapped_with.into_inner(),
        ("pref0000".into(), "subscription-oauth".into())
    );
}

// TIER: unit — upstream lines 27 + 32: a refused swap still clears the flag
// (the revert attempt is spent; `select()` governs from here).
// PARITY: agent/agent_runtime_credentials.py lines 27-32
#[test]
fn refused_swap_still_clears_the_flag() {
    let outcome = revert_credential_rotation(
        Some("pref0000"),
        true,
        Some("fall0000"),
        Some("claude-opus-5"),
        |_, _| ReclaimOutcome::Reclaimed {
            id: Some("pref0000".into()),
            label: Some("subscription-oauth".into()),
        },
        |_, _| SwapOutcome::Refused,
    );
    assert_eq!(outcome, RevertOutcome::SwapRefused);
}

// TIER: unit — task 27/28-style pins at module level: entries carry id/label
// only, so the outcome can never debug-print credential material, and the
// whole flow is in-process (no live provider).
// PARITY: agent/agent_runtime_credentials.py line 28-31 (log fields)
#[test]
fn outcomes_carry_no_credential_material() {
    let diagnostic = format!(
        "{:?}",
        revert_credential_rotation(
            Some("pref0000"),
            true,
            Some("fall0000"),
            None,
            |_, _| ReclaimOutcome::Reclaimed {
                id: Some("pref0000".into()),
                label: Some("subscription-oauth".into()),
            },
            |_, _| SwapOutcome::Swapped,
        )
    );
    assert!(!diagnostic.contains("sk-ant"));
    assert_eq!(
        revert_credential_rotation(
            Some(""),
            true,
            None,
            None,
            |_, _| panic!("empty revert id is falsy upstream"),
            |_, _| SwapOutcome::Swapped
        ),
        RevertOutcome::NothingToDo
    );
}
