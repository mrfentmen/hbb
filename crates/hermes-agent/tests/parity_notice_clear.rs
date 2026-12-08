//! Rust parity tests for `agent/notice_clear.py` @ a6d60ed.
//!
//! Mirrors the callback contracts in
//! `tests/agent/test_credits_notice_route_switch.py` (`_emit_notice_clear`
//! and `GatewayAgent._on_notice_clear`). Rust has no `inspect.signature`:
//! the caller declares the probe result as `NoticeClearCallback::takes_scope`.

use hermes_agent::notice_clear::{deliver_notice_clear, NoticeClearCallback};
use parking_lot::Mutex;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

type Calls = Arc<Mutex<Vec<(String, Option<String>)>>>;

fn recorder() -> (Calls, impl Fn(&str, Option<&str>)) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let slot = Arc::clone(&calls);
    let invoke = move |key: &str, scope: Option<&str>| {
        slot.lock()
            .push((key.to_string(), scope.map(str::to_string)));
    };
    (calls, invoke)
}

// PARITY: `test_a_legacy_one_argument_clear_callback_gets_every_clear_once`.
#[test]
fn legacy_one_argument_callback_gets_every_clear_once() {
    let (calls, invoke) = recorder();
    let callback = NoticeClearCallback {
        invoke: &invoke,
        takes_scope: false,
    };
    deliver_notice_clear(callback, "credits.depleted", Some("session"));
    deliver_notice_clear(callback, "credits.usage", Some("account"));
    assert_eq!(
        *calls.lock(),
        vec![
            ("credits.depleted".to_string(), None),
            ("credits.usage".to_string(), None),
        ]
    );
}

#[test]
fn scope_aware_callback_receives_the_scope_once() {
    let (calls, invoke) = recorder();
    let callback = NoticeClearCallback {
        invoke: &invoke,
        takes_scope: true,
    };
    deliver_notice_clear(callback, "credits.depleted", Some("session"));
    assert_eq!(
        *calls.lock(),
        vec![("credits.depleted".to_string(), Some("session".to_string()))]
    );
}

// PARITY: the `scope is not None and ...` short circuit — with no payload
// scope even a scope-aware callback is called with the key alone.
#[test]
fn absent_scope_never_reaches_a_scope_aware_callback() {
    let (calls, invoke) = recorder();
    let callback = NoticeClearCallback {
        invoke: &invoke,
        takes_scope: true,
    };
    deliver_notice_clear(callback, "credits.usage", None);
    assert_eq!(*calls.lock(), vec![("credits.usage".to_string(), None)]);
}

#[test]
fn a_callback_without_scope_support_does_not_get_the_scope() {
    let (calls, invoke) = recorder();
    let callback = NoticeClearCallback {
        invoke: &invoke,
        takes_scope: false,
    };
    deliver_notice_clear(callback, "credits.depleted", Some("session"));
    assert_eq!(
        *calls.lock(),
        vec![("credits.depleted".to_string(), None)]
    );
}

// PARITY: `test_a_scope_aware_callback_that_raises_is_not_called_again_without_scope`.
#[test]
fn callback_error_propagates_without_a_second_call() {
    let (calls, invoke) = recorder();
    let slot = Arc::clone(&calls);
    let raising = move |key: &str, scope: Option<&str>| {
        slot.lock()
            .push((key.to_string(), scope.map(str::to_string)));
        panic!("a bug inside the driver");
    };
    let callback = NoticeClearCallback {
        invoke: &raising,
        takes_scope: true,
    };
    assert!(catch_unwind(AssertUnwindSafe(|| {
        deliver_notice_clear(callback, "credits.depleted", Some("session"));
    }))
    .is_err());
    assert_eq!(
        *calls.lock(),
        vec![("credits.depleted".to_string(), Some("session".to_string()))]
    );
}
