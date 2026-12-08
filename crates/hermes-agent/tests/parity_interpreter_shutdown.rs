// Tier: unit — upstream-derived from
// tests/agent/test_conversation_loop_interpreter_shutdown.py (message variants),
// tests/agent/test_interpreter_shutdown_turn_exit.py (shared predicate), and
// tests/cron/test_scheduler_shutdown_guard.py (is_finalizing arm).
//
// PARITY DIVERGENCE: Python's `sys.is_finalizing()` probe is an explicit
// `finalizing` argument; exceptions arrive as their rendered text.

use hermes_agent::interpreter_shutdown::interpreter_shutting_down;

#[test]
fn matches_full_interpreter_shutdown_message() {
    let error = "cannot schedule new futures after interpreter shutdown";
    assert!(interpreter_shutting_down(false, Some(error)));
}

#[test]
fn matches_short_shutdown_variant() {
    let error = "cannot schedule new futures after shutdown";
    assert!(interpreter_shutting_down(false, Some(error)));
}

#[test]
fn matches_case_insensitively() {
    let error = "Cannot Schedule New Futures After Interpreter Shutdown";
    assert!(interpreter_shutting_down(false, Some(error)));
}

#[test]
fn matches_bare_prefix_inside_a_longer_message() {
    // The upstream predicate uses a substring test, not a full-message match.
    let error = "scheduler: cannot schedule new futures (pool closed)";
    assert!(interpreter_shutting_down(false, Some(error)));
}

#[test]
fn ignores_unrelated_errors() {
    assert!(!interpreter_shutting_down(false, Some("connection reset by peer")));
    assert!(!interpreter_shutting_down(false, Some("boom")));
}

#[test]
fn ignores_missing_error() {
    assert!(!interpreter_shutting_down(false, None));
}

#[test]
fn finalizing_without_error_is_shutdown() {
    // The concurrent.futures flag can flip before a scheduling error exists.
    assert!(interpreter_shutting_down(true, None));
}

#[test]
fn finalizing_overrides_an_unrelated_error() {
    assert!(interpreter_shutting_down(true, Some("some other problem")));
}
