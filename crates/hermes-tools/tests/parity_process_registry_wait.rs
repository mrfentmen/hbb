//! Parity oracles for `terminal_backends/process_registry_wait.py` @ a6d60ed.
//!
//! Evidence tier: unit (pure functions plus process-global `TERMINAL_TIMEOUT`;
//! cases in this binary are serialized under one env lock).
//!
//! Upstream has no dedicated test file for this 32-LOC module. Cases derive
//! from the call sites:
//! - `tests/agent/test_tool_deadline_declared_floor.py` — only `wait` declares
//!   a floor; the declared floor must outlive a shorter generic deadline.
//! - `tests/tools/test_process_wait_clarity.py` — `TERMINAL_TIMEOUT=1` clamps a
//!   requested 600s wait.
//! - `terminal_backends/process_registry.py::wait` — the requested window is
//!   clamped by `max_wait_timeout()`, or that default when none was requested.

use std::sync::Mutex;

use hermes_tools::process_registry_wait::{max_wait_timeout, process_deadline_floor};
use serde_json::json;

// TERMINAL_TIMEOUT is process-global; integration-test cases in this binary
// run concurrently unless explicitly serialized.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_timeout(value: Option<&str>, f: impl FnOnce()) {
    let old = std::env::var_os("TERMINAL_TIMEOUT");
    match value {
        Some(v) => std::env::set_var("TERMINAL_TIMEOUT", v),
        None => std::env::remove_var("TERMINAL_TIMEOUT"),
    }
    f();
    match old {
        Some(v) => std::env::set_var("TERMINAL_TIMEOUT", v),
        None => std::env::remove_var("TERMINAL_TIMEOUT"),
    }
}

#[test]
fn unset_timeout_defaults_to_180() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(None, || {
        // PARITY: max_wait_timeout() @ a6d60ed — default "180".
        assert_eq!(max_wait_timeout(), 180);
        // PARITY: process_deadline_floor() @ a6d60ed — no requested timeout
        // means the full default window.
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait"})),
            Some(180.0)
        );
    });
}

#[test]
fn env_timeout_is_int_with_fallback() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(Some("300"), || {
        // PARITY: max_wait_timeout() @ a6d60ed — TERMINAL_TIMEOUT override.
        assert_eq!(max_wait_timeout(), 300);
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait"})),
            Some(300.0)
        );
    });
    with_timeout(Some(" 42 "), || {
        // PARITY: Python int() strips surrounding whitespace.
        assert_eq!(max_wait_timeout(), 42);
    });
    for bad in ["", "5m", "42.0", "nan"] {
        with_timeout(Some(bad), || {
            // PARITY: ValueError/TypeError -> 180.
            assert_eq!(max_wait_timeout(), 180);
        });
    }
}

#[test]
fn only_wait_declares_a_floor() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(Some("180"), || {
        // PARITY: args.get("action") != "wait" -> None (no floor declared).
        for args in [
            json!({}),
            json!({"action": "poll", "timeout": 10}),
            json!({"action": 7, "timeout": 10}),
            json!({"action": null, "timeout": 10}),
        ] {
            assert_eq!(process_deadline_floor(&args), None);
        }
    });
}

#[test]
fn missing_or_unparseable_requested_timeout_uses_cap() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(Some("45"), || {
        // PARITY: `requested is None` -> max_timeout, and float() failure
        // (TypeError/ValueError) -> max_timeout.
        for args in [
            json!({"action": "wait"}),
            json!({"action": "wait", "timeout": null}),
            json!({"action": "wait", "timeout": "soon"}),
            json!({"action": "wait", "timeout": []}),
            json!({"action": "wait", "timeout": {}}),
        ] {
            assert_eq!(process_deadline_floor(&args), Some(45.0));
        }
    });
}

#[test]
fn requested_timeout_is_clamped_by_cap() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(Some("1"), || {
        // PARITY: test_process_wait_clarity.py — TERMINAL_TIMEOUT=1, 600s wait.
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait", "timeout": 600})),
            Some(1.0)
        );
    });
    with_timeout(Some("180"), || {
        // PARITY: min(requested, max_timeout) when requested > 0.
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait", "timeout": 30})),
            Some(30.0)
        );
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait", "timeout": "30.5"})),
            Some(30.5)
        );
        // PARITY: float(True) == 1.0; float("inf") is clamped to the cap.
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait", "timeout": true})),
            Some(1.0)
        );
        assert_eq!(
            process_deadline_floor(&json!({"action": "wait", "timeout": "inf"})),
            Some(180.0)
        );
    });
}

#[test]
fn non_positive_requested_timeout_has_no_floor() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_timeout(Some("180"), || {
        // PARITY: requested <= 0 -> None. NaN also fails `requested > 0`.
        for timeout in [json!(0), json!(-5), json!("nan"), json!(false)] {
            let args = json!({"action": "wait", "timeout": timeout});
            assert_eq!(process_deadline_floor(&args), None);
        }
    });
}
