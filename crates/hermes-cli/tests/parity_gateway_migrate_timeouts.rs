//! Rust parity tests for `hermes_cli.gateway_migrate_backends_timeouts` @ a6d60ed.
//!
//! // PARITY: hermes_cli/gateway_migrate_backends_timeouts.py @ a6d60ed
//! // PARITY: tests/hermes_cli/gateway_migrate_backends_apply/test_restart_handoff.py @ a6d60ed

use hermes_cli::{RESTART_HANDOFF_SECONDS, ROLLBACK_VERIFY_SECONDS, VERIFY_SECONDS};

// TIER: unit — shared budgets are single source of truth for plan/host/apply.
#[test]
fn unit_timeout_budgets() {
    assert_eq!(VERIFY_SECONDS, 300.0);
    assert_eq!(RESTART_HANDOFF_SECONDS, 240.0);
    assert_eq!(ROLLBACK_VERIFY_SECONDS, 60.0);
}

// TIER: unit — the handoff timeout never exceeds the verify budget relationship
// pinned by the upstream launchd test (verify >= handoff).
#[test]
fn unit_verify_budget_covers_handoff() {
    const { assert!(VERIFY_SECONDS >= RESTART_HANDOFF_SECONDS) };
    const { assert!(ROLLBACK_VERIFY_SECONDS <= VERIFY_SECONDS) };
}
