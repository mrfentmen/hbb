//! Parity tests for `hermes_cli.gateway_migrate_backends_timeouts`.
//!
//! No upstream test module exists for this file (checked @ a6d60ed);
//! these assert the pinned budget values and their documented ordering.

use hermes_cli::gateway_migrate_backends_timeouts::{
    RESTART_HANDOFF_SECONDS, ROLLBACK_VERIFY_SECONDS, VERIFY_SECONDS,
};

#[test]
fn budgets_match_upstream_pins() {
    assert_eq!(VERIFY_SECONDS, 300.0);
    assert_eq!(RESTART_HANDOFF_SECONDS, 240.0);
    assert_eq!(ROLLBACK_VERIFY_SECONDS, 60.0);
}

#[test]
fn budgets_are_strictly_ordered_verify_over_handoff_over_rollback() {
    // Verify is the floor for the whole boot, handoff advisory, rollback
    // the tightest bound (old address stays dark only briefly).
    const {
        assert!(VERIFY_SECONDS > RESTART_HANDOFF_SECONDS);
        assert!(RESTART_HANDOFF_SECONDS > ROLLBACK_VERIFY_SECONDS);
    }
}
