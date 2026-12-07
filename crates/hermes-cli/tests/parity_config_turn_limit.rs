//! Rust parity tests for `hermes_cli.config_turn_limit` @ a6d60ed.
//!
//! // PARITY: hermes_cli/config_turn_limit.py @ a6d60ed
//!
//! The pinned tree has no dedicated test file for this formatter; these cases
//! are derived from its one-function contract and make no oracle claim.

use hermes_cli::{turn_limit_label, TURN_LIMIT_UNLIMITED};

// TIER: unit — the unlimited sentinel prints as a word, every other number as digits.
#[test]
fn unit_turn_limit_label() {
    assert_eq!(turn_limit_label(TURN_LIMIT_UNLIMITED), "unlimited");
    assert_eq!(turn_limit_label(25), "25");
    assert_eq!(turn_limit_label(0), "0");
    assert_eq!(turn_limit_label(-1), "-1");
    assert_eq!(
        turn_limit_label(TURN_LIMIT_UNLIMITED - 1),
        "9223372036854775806"
    );
}

// TIER: unit — the sentinel matches upstream's platform-sized max int (64-bit here).
#[test]
fn unit_unlimited_sentinel_is_sys_maxsize() {
    assert_eq!(TURN_LIMIT_UNLIMITED, i64::MAX);
}
