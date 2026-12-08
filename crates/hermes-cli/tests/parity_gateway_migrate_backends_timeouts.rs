//! Rust parity tests for `hermes_cli.gateway_migrate_backends_timeouts`
//! @ a6d60ed.
//!
//! The pinned tree has no dedicated upstream test file; the constants
//! themselves are the complete contract.

use hermes_cli::gateway_migrate_backends_timeouts::{
    RESTART_HANDOFF_SECONDS, ROLLBACK_VERIFY_SECONDS, VERIFY_SECONDS,
};

#[test]
fn timeout_budgets_match_upstream_values() {
    assert_eq!(VERIFY_SECONDS, 300.0);
    assert_eq!(RESTART_HANDOFF_SECONDS, 240.0);
    assert_eq!(ROLLBACK_VERIFY_SECONDS, 60.0);
}

#[test]
fn budgets_keep_their_relative_order() {
    const { assert!(VERIFY_SECONDS > RESTART_HANDOFF_SECONDS) };
    const { assert!(RESTART_HANDOFF_SECONDS > ROLLBACK_VERIFY_SECONDS) };
    const { assert!(ROLLBACK_VERIFY_SECONDS > 0.0) };
}
