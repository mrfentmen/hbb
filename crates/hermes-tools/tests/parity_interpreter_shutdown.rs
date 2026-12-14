//! Parity tests for `tools/interpreter_shutdown.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream's 34 LOC file is a generated forwarding shim.
//! The predicate lives in `agent/interpreter_shutdown.py`; its observable
//! contract is pinned by upstream callers:
//! `tests/agent/test_interpreter_shutdown_turn_exit.py` (unrelated errors stay
//! false), `tests/cron/test_scheduler_shutdown_guard.py` (both CPython messages
//! match while `sys.is_finalizing()` is false), and
//! `agent/conversation_loop.py` (the `RuntimeError` type gate stays at the
//! caller, not in the predicate).

use hermes_tools::interpreter_shutdown::{interpreter_shutting_down, is_shutdown_message};
use std::io::Error;

fn scheduling_error(message: &str) -> Error {
    Error::other(message)
}

#[test]
fn matches_both_cpython_shutdown_messages() {
    assert!(interpreter_shutting_down(Some(&scheduling_error(
        "cannot schedule new futures after interpreter shutdown"
    ))));
    assert!(interpreter_shutting_down(Some(&scheduling_error(
        "cannot schedule new futures after shutdown"
    ))));
}

#[test]
fn matches_without_regard_to_case_like_python_lower() {
    assert!(interpreter_shutting_down(Some(&scheduling_error(
        "Cannot Schedule New Futures After Interpreter Shutdown"
    ))));
    assert!(is_shutdown_message("CANNOT SCHEDULE NEW FUTURES after shutdown"));
}

#[test]
fn ignores_unrelated_errors_and_absent_error() {
    assert!(!interpreter_shutting_down(Some(&scheduling_error("boom"))));
    assert!(!interpreter_shutting_down(None));
    assert!(!is_shutdown_message("shutdown in progress"));
    assert!(!is_shutdown_message("cannot schedule new jobs"));
}
