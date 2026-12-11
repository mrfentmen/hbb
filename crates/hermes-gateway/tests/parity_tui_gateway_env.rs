//! Parity tests for `tui_gateway/_env.py` @ a6d60ed.
//!
//! PARITY: `tui_gateway/_env.py` @ a6d60ed (whole module).
//!
//! The pinned tree has no dedicated test file for this module; these
//! cases are derived from its contract (absent/empty/malformed fall back
//! to the default, valid numerics parse like Python `int()`/`float()`,
//! typo values such as `2s` never raise) and make no oracle claim beyond
//! the module's documented behavior.

use hermes_gateway::tui_gateway_env::{env_float_at, env_int_at};

// TIER: unit — absent or empty takes the default (Python `or default`).
#[test]
fn unit_absent_or_empty_falls_back() {
    assert_eq!(env_int_at(None, 7), 7);
    assert_eq!(env_int_at(Some(""), 7), 7);
    assert_eq!(env_float_at(None, 1.5), 1.5);
    assert_eq!(env_float_at(Some(""), 1.5), 1.5);
}

// TIER: unit — valid values parse.
#[test]
fn unit_valid_values_parse() {
    assert_eq!(env_int_at(Some("42"), 0), 42);
    assert_eq!(env_int_at(Some("-3"), 0), -3);
    assert_eq!(env_int_at(Some("+5"), 0), 5);
    assert_eq!(env_int_at(Some(" 9 "), 0), 9);
    assert_eq!(env_int_at(Some("1_000"), 0), 1000);
    assert_eq!(env_float_at(Some("2.5"), 0.0), 2.5);
    assert_eq!(env_float_at(Some("2"), 0.0), 2.0);
    assert_eq!(env_float_at(Some("-0.25"), 0.0), -0.25);
    assert_eq!(env_float_at(Some("1_0.5"), 0.0), 10.5);
    assert_eq!(env_float_at(Some(" 3.5 "), 0.0), 3.5);
}

// TIER: unit — malformed values (incl. the docstring typo) fall back.
#[test]
fn unit_malformed_falls_back() {
    for bad in ["2s", "abc", "1.5", "1e3", "_1", "1_", "1__0", "--1", " "] {
        assert_eq!(env_int_at(Some(bad), 7), 7, "{bad}");
    }
    for bad in ["2s", "abc", "_1.5", "1.5_", "1__0.5", "--1.5"] {
        assert_eq!(env_float_at(Some(bad), 1.5), 1.5, "{bad}");
    }
}

// TIER: unit — zero parses as zero, never as the default.
#[test]
fn unit_zero_is_not_default() {
    assert_eq!(env_int_at(Some("0"), 7), 0);
    assert_eq!(env_float_at(Some("0.0"), 7.5), 0.0);
}

// TIER: unit — float forms Python float() accepts.
#[test]
fn unit_float_exponent_parses() {
    assert_eq!(env_float_at(Some("1e3"), 0.0), 1000.0);
    assert_eq!(env_float_at(Some("2E-2"), 0.0), 0.02);
    assert_eq!(env_float_at(Some(".5"), 0.0), 0.5);
}
