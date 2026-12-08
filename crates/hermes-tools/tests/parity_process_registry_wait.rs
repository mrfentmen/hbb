//! Parity oracles for `terminal_backends/process_registry_wait.py` @ a6d60ed.
//! Upstream has no direct test module; the contract is exercised by
//! `tests/tools/test_process_wait_clarity.py` (TERMINAL_TIMEOUT clamps a
//! requested wait) and `tests/agent/test_tool_deadline_declared_floor.py`
//! (a declared floor outlives the generic tool deadline). TERMINAL_TIMEOUT is
//! process-global, so these tests serialize through `ENV_LOCK`.

use std::sync::Mutex;

use hermes_tools::process_registry_wait::{max_wait_timeout, process_deadline_floor};
use serde_json::{json, Value};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    previous: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(value: Option<&str>) -> Self {
        let previous = std::env::var_os("TERMINAL_TIMEOUT");
        match value {
            Some(value) => std::env::set_var("TERMINAL_TIMEOUT", value),
            None => std::env::remove_var("TERMINAL_TIMEOUT"),
        }
        Self { previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("TERMINAL_TIMEOUT", value),
            None => std::env::remove_var("TERMINAL_TIMEOUT"),
        }
    }
}

fn floor(action: &str, timeout: Option<Value>) -> Option<f64> {
    let mut args = json!({"action": action});
    if let Some(timeout) = timeout {
        args["timeout"] = timeout;
    }
    process_deadline_floor(&args)
}

#[test]
fn unset_timeout_uses_180_for_wait_only() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(None);

    assert_eq!(max_wait_timeout(), 180);
    assert_eq!(floor("wait", None), Some(180.0));
    assert_eq!(floor("poll", Some(json!(600))), None);
    assert_eq!(floor("", None), None);
    assert_eq!(process_deadline_floor(&json!({"timeout": 5})), None);
}

#[test]
fn configured_timeout_is_both_default_and_cap() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(Some("45"));

    assert_eq!(max_wait_timeout(), 45);
    assert_eq!(floor("wait", None), Some(45.0));
    assert_eq!(floor("wait", Some(json!(600))), Some(45.0));
    assert_eq!(floor("wait", Some(json!("600"))), Some(45.0));
    assert_eq!(floor("wait", Some(json!(12.5))), Some(12.5));
}

#[test]
fn python_int_accepts_sign_spaces_and_digit_separators() {
    let _lock = ENV_LOCK.lock().unwrap();
    for (raw, expected) in [(" 7 ", 7), ("+8", 8), ("1_0", 10), ("-3", -3)] {
        let _env = EnvGuard::set(Some(raw));
        assert_eq!(max_wait_timeout(), expected, "TERMINAL_TIMEOUT={raw}");
    }
}

#[test]
fn unparsable_timeout_falls_back_to_180() {
    let _lock = ENV_LOCK.lock().unwrap();
    for raw in ["oops", "1.5", "", "  ", "0x10", "1__0", "999999999999999999999999"] {
        let _env = EnvGuard::set(Some(raw));
        assert_eq!(max_wait_timeout(), 180, "TERMINAL_TIMEOUT={raw}");
    }
}

#[test]
fn unusable_timeout_argument_uses_the_configured_maximum() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(Some("30"));

    assert_eq!(floor("wait", Some(json!(null))), Some(30.0));
    assert_eq!(floor("wait", Some(json!("nope"))), Some(30.0));
    assert_eq!(floor("wait", Some(json!([]))), Some(30.0));
    assert_eq!(floor("wait", Some(json!({}))), Some(30.0));
    assert_eq!(floor("wait", Some(json!(true))), Some(1.0), "float(True) == 1.0");
    assert_eq!(floor("wait", Some(json!("inf"))), Some(30.0));
}

#[test]
fn nonpositive_and_nan_waits_declare_no_floor() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(Some("30"));

    for timeout in [
        json!(0),
        json!(-2),
        json!(0.0),
        json!("-1"),
        json!("nan"),
        json!("-inf"),
        json!(false),
    ] {
        assert_eq!(floor("wait", Some(timeout.clone())), None, "timeout={timeout}");
    }
}

#[test]
fn zero_and_negative_caps_are_not_replaced_by_the_default() {
    let _lock = ENV_LOCK.lock().unwrap();
    {
        let _env = EnvGuard::set(Some("0"));
        assert_eq!(max_wait_timeout(), 0);
        assert_eq!(floor("wait", None), Some(0.0));
        assert_eq!(floor("wait", Some(json!(5))), Some(0.0));
        assert_eq!(floor("wait", Some(json!(0))), None);
    }
    {
        let _env = EnvGuard::set(Some("-5"));
        assert_eq!(max_wait_timeout(), -5);
        assert_eq!(floor("wait", None), Some(-5.0));
        assert_eq!(floor("wait", Some(json!(3))), Some(-5.0));
    }
}
