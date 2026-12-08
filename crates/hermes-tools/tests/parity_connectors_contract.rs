//! Parity oracles for `tools/connectors/contract.py` @ a6d60ed.
//!
//! Upstream has no dedicated contract test file; the observable contract is
//! exercised by `operation.py` (`transition` compares `allowed(...) == actor`;
//! `Target.resolved` delegates to `resolves`) and asserted in
//! `tests/tools/test_connector_wire_identity.py` (open/transition/settle log
//! lines; Try-again after `failed`) and `tests/tools/test_connectors_mcp.py`
//! (pending/connected/`not_connected` snapshots, `settled_by` values).

use std::str::FromStr;

use hermes_tools::connectors_contract::{
    Actor, SettleReason, TargetState, allowed, resolves, KINDS, RESOLVED_STATES,
};

const ALL_STATES: [TargetState; 7] = [
    TargetState::Pending,
    TargetState::Initiated,
    TargetState::Connected,
    TargetState::Skipped,
    TargetState::Failed,
    TargetState::Expired,
    TargetState::NotConnected,
];

#[test]
fn wire_values_serialise_to_bare_values() {
    assert_eq!(TargetState::Pending.as_str(), "pending");
    assert_eq!(TargetState::Initiated.as_str(), "initiated");
    assert_eq!(TargetState::Connected.as_str(), "connected");
    assert_eq!(TargetState::Skipped.as_str(), "skipped");
    assert_eq!(TargetState::Failed.as_str(), "failed");
    assert_eq!(TargetState::Expired.as_str(), "expired");
    assert_eq!(TargetState::NotConnected.as_str(), "not_connected");
    assert_eq!(Actor::User.as_str(), "user");
    assert_eq!(Actor::BackendWatcher.as_str(), "backend_watcher");
    assert_eq!(Actor::Clock.as_str(), "clock");
    assert_eq!(SettleReason::AllResolved.as_str(), "all_resolved");
    // `continue_` upstream: `continue` is a keyword.
    assert_eq!(SettleReason::Continue.as_str(), "continue");
    assert_eq!(SettleReason::Deadline.as_str(), "deadline");
    assert_eq!(SettleReason::Interrupt.as_str(), "interrupt");
    // Display is the payload form.
    assert_eq!(TargetState::Connected.to_string(), "connected");
    assert_eq!(Actor::BackendWatcher.to_string(), "backend_watcher");
    assert_eq!(SettleReason::Deadline.to_string(), "deadline");
}

#[test]
fn wire_values_round_trip_and_reject_unknown() {
    for state in ALL_STATES {
        assert_eq!(TargetState::from_str(state.as_str()), Ok(state));
    }
    for actor in [Actor::User, Actor::BackendWatcher, Actor::Clock] {
        assert_eq!(Actor::from_str(actor.as_str()), Ok(actor));
    }
    for reason in [
        SettleReason::AllResolved,
        SettleReason::Continue,
        SettleReason::Deadline,
        SettleReason::Interrupt,
    ] {
        assert_eq!(SettleReason::from_str(reason.as_str()), Ok(reason));
    }
    assert!(TargetState::from_str("CONNECTED").is_err());
    assert!(TargetState::from_str("").is_err());
    assert!(Actor::from_str("backend").is_err());
    assert!(SettleReason::from_str("continue_").is_err());
}

#[test]
fn kinds_and_resolved_states_match_upstream() {
    assert_eq!(KINDS, ["connector", "mcp", "plugin", "skill"]);
    assert_eq!(RESOLVED_STATES, [TargetState::Connected, TargetState::Skipped]);
}

#[test]
fn resolves_counts_connected_and_skipped_for_base_kinds() {
    for kind in ["connector", "mcp", "unknown-kind"] {
        assert!(resolves(kind, TargetState::Connected), "{kind}");
        assert!(resolves(kind, TargetState::Skipped), "{kind}");
        assert!(!resolves(kind, TargetState::Failed), "{kind}");
        assert!(!resolves(kind, TargetState::Pending), "{kind}");
        assert!(!resolves(kind, TargetState::Initiated), "{kind}");
        assert!(!resolves(kind, TargetState::Expired), "{kind}");
        assert!(!resolves(kind, TargetState::NotConnected), "{kind}");
    }
}

#[test]
fn resolves_counts_failed_as_done_for_plugin_and_skill() {
    // contract.py: a failed catalog row keeps its state and reason while
    // another row keeps the operation open; only plugin/skill get this.
    for kind in ["plugin", "skill"] {
        assert!(resolves(kind, TargetState::Connected), "{kind}");
        assert!(resolves(kind, TargetState::Skipped), "{kind}");
        assert!(resolves(kind, TargetState::Failed), "{kind}");
        assert!(!resolves(kind, TargetState::Pending), "{kind}");
        assert!(!resolves(kind, TargetState::Initiated), "{kind}");
        assert!(!resolves(kind, TargetState::Expired), "{kind}");
        assert!(!resolves(kind, TargetState::NotConnected), "{kind}");
    }
}

#[test]
fn connector_pending_edges() {
    use Actor as A;
    use TargetState as S;
    assert_eq!(allowed("connector", S::Pending, S::Initiated), Some(A::BackendWatcher));
    assert_eq!(allowed("connector", S::Pending, S::Failed), Some(A::BackendWatcher));
    assert_eq!(allowed("connector", S::Pending, S::Skipped), Some(A::User));
    // No direct jump to connected; the watcher must initiate first.
    assert_eq!(allowed("connector", S::Pending, S::Connected), None);
    assert_eq!(allowed("connector", S::Pending, S::Expired), None);
    assert_eq!(allowed("connector", S::Pending, S::Pending), None);
}

#[test]
fn connector_initiated_edges_clock_owns_expiry() {
    use Actor as A;
    use TargetState as S;
    assert_eq!(
        allowed("connector", S::Initiated, S::Connected),
        Some(A::BackendWatcher)
    );
    assert_eq!(allowed("connector", S::Initiated, S::Failed), Some(A::BackendWatcher));
    assert_eq!(allowed("connector", S::Initiated, S::Expired), Some(A::Clock));
    assert_eq!(allowed("connector", S::Initiated, S::Skipped), Some(A::User));
    // The user cannot self-report connected; the backend witnesses it.
    assert_eq!(allowed("connector", S::Initiated, S::Initiated), None);
}

#[test]
fn connector_failed_and_expired_offer_try_again_or_skip() {
    use Actor as A;
    use TargetState as S;
    // test_connector_wire_identity: failed -> Try again runs via the card.
    for from in [S::Failed, S::Expired] {
        assert_eq!(allowed("connector", from, S::Initiated), Some(A::User));
        assert_eq!(allowed("connector", from, S::Skipped), Some(A::User));
        assert_eq!(allowed("connector", from, S::Connected), None);
        assert_eq!(allowed("connector", from, S::Failed), None);
    }
}

#[test]
fn mcp_edges_have_no_expiry() {
    use Actor as A;
    use TargetState as S;
    assert_eq!(allowed("mcp", S::Pending, S::Initiated), Some(A::BackendWatcher));
    assert_eq!(allowed("mcp", S::Pending, S::Failed), Some(A::BackendWatcher));
    assert_eq!(allowed("mcp", S::Pending, S::Skipped), Some(A::User));
    assert_eq!(allowed("mcp", S::Initiated, S::Connected), Some(A::BackendWatcher));
    assert_eq!(allowed("mcp", S::Initiated, S::Failed), Some(A::BackendWatcher));
    assert_eq!(allowed("mcp", S::Initiated, S::Skipped), Some(A::User));
    // Unlike connector: expiry is not a transition here.
    assert_eq!(allowed("mcp", S::Initiated, S::Expired), None);
    assert_eq!(allowed("mcp", S::Failed, S::Initiated), Some(A::User));
    assert_eq!(allowed("mcp", S::Failed, S::Skipped), Some(A::User));
}

#[test]
fn plugin_and_skill_share_the_mcp_edges_exactly() {
    use TargetState as S;
    for kind in ["plugin", "skill"] {
        for (from, to) in [
            (S::Pending, S::Initiated),
            (S::Pending, S::Failed),
            (S::Pending, S::Skipped),
            (S::Initiated, S::Connected),
            (S::Initiated, S::Failed),
            (S::Initiated, S::Skipped),
            (S::Failed, S::Initiated),
            (S::Failed, S::Skipped),
        ] {
            assert_eq!(
                allowed(kind, from, to),
                allowed("mcp", from, to),
                "{kind} {from:?} -> {to:?}"
            );
            assert!(allowed(kind, from, to).is_some());
        }
        assert_eq!(allowed(kind, S::Initiated, S::Expired), None);
    }
}

#[test]
fn not_connected_is_never_a_transition_target() {
    // Stamped by settle() only; no edge may produce it.
    for kind in KINDS {
        for from in ALL_STATES {
            assert_eq!(allowed(kind, from, TargetState::NotConnected), None);
        }
    }
}

#[test]
fn unknown_kind_and_terminal_states_have_no_edges() {
    use TargetState as S;
    assert_eq!(allowed("webhook", S::Pending, S::Initiated), None);
    assert_eq!(allowed("", S::Pending, S::Skipped), None);
    for kind in KINDS {
        for from in [S::Connected, S::Skipped, S::NotConnected] {
            for to in ALL_STATES {
                assert_eq!(allowed(kind, from, to), None, "{kind} {from:?} -> {to:?}");
            }
        }
    }
}
