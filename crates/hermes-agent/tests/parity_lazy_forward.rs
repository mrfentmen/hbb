//! Rust parity tests for `agent/lazy_forward.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file; the contract comes from the module
//! docstring and its callers (`run_agent.py`, `turn_facade.py`,
//! `client_lifecycle.py`): targets resolve at call time so `patch()` intercepts,
//! and `static=True` drops `self` via a `staticmethod`. Here `register` is the
//! patch seam. Each test uses its own module key so parallel runs cannot clash.

use std::sync::{Arc, Mutex};

use hermes_agent::lazy_forward::{
    forward, forward_static, lazy_attr, register, ForwardError, Forwarder, Target,
};
use serde_json::{json, Value};

fn returning(value: &'static str) -> Target {
    Arc::new(move |_args: &[Value]| Ok(Value::String(value.to_owned())))
}

fn capturing(seen: Arc<Mutex<Vec<Value>>>, value: &'static str) -> Target {
    Arc::new(move |args: &[Value]| {
        *seen.lock().unwrap() = args.to_vec();
        Ok(Value::String(value.to_owned()))
    })
}

// TIER: unit — `lazy_attr` reads the live namespace, not a cached import.
#[test]
fn lazy_attr_resolves_on_each_call() {
    let module = "agent.lazy_forward_test.lazy_attr";
    register(module, "target", returning("first"));
    assert_eq!(
        lazy_attr(module, "target").unwrap()(&[]).unwrap(),
        json!("first")
    );

    register(module, "target", returning("second"));
    assert_eq!(
        lazy_attr(module, "target").unwrap()(&[]).unwrap(),
        json!("second")
    );

    assert!(matches!(
        lazy_attr(module, "absent"),
        Err(ForwardError::NotRegistered(m, n)) if m == module && n == "absent"
    ));
}

// TIER: unit — a forwarder built before registration still resolves later.
#[test]
fn forward_defers_resolution_until_call() {
    let module = "agent.lazy_forward_test.late_registration";
    let forwarder = forward(module, "target", false);
    let method = match forwarder {
        Forwarder::Method(method) => method,
        Forwarder::Static(_) => panic!("static=false must return a bound method"),
    };

    assert!(matches!(
        method.call(&json!("self"), &[]),
        Err(ForwardError::NotRegistered(..))
    ));
    register(module, "target", returning("late"));
    assert_eq!(method.call(&json!("self"), &[]).unwrap(), json!("late"));
}

// TIER: unit — the acceptance: patch after construction is intercepted.
#[test]
fn registered_replacement_intercepts_existing_forwarder() {
    let module = "agent.lazy_forward_test.patch";
    register(module, "target", returning("original"));
    let forwarder = forward_static(module, "target");
    assert_eq!(forwarder.call(&[]).unwrap(), json!("original"));

    register(module, "target", returning("patched"));
    assert_eq!(forwarder.call(&[]).unwrap(), json!("patched"));
}

// TIER: unit — bound forwarder passes `self` as the first positional arg.
#[test]
fn bound_forwarder_passes_self_first() {
    let module = "agent.lazy_forward_test.bound";
    let seen = Arc::new(Mutex::new(Vec::new()));
    register(module, "target", capturing(Arc::clone(&seen), "bound"));
    let forwarder = forward(module, "target", false);

    let result = match forwarder {
        Forwarder::Method(method) => method.call(&json!("agent"), &[json!(7), json!("x")]),
        Forwarder::Static(_) => panic!("static=false must return a bound method"),
    };
    assert_eq!(result.unwrap(), json!("bound"));
    assert_eq!(
        *seen.lock().unwrap(),
        vec![json!("agent"), json!(7), json!("x")]
    );
}

// TIER: unit — static forwarder has no `self` parameter and passes none.
#[test]
fn static_forwarder_drops_self() {
    let module = "agent.lazy_forward_test.static";
    let seen = Arc::new(Mutex::new(Vec::new()));
    register(module, "target", capturing(Arc::clone(&seen), "static"));

    let forwarder = forward(module, "target", true);
    match forwarder {
        Forwarder::Static(forwarder) => {
            assert_eq!(forwarder.call(&[json!(9)]).unwrap(), json!("static"));
        }
        Forwarder::Method(_) => panic!("static=true must return a staticmethod"),
    }
    assert_eq!(*seen.lock().unwrap(), vec![json!(9)]);

    // `forward_static` is the same descriptor, also resolved at call time.
    let forwarder = forward_static(module, "target");
    assert_eq!(forwarder.call(&[json!(10)]).unwrap(), json!("static"));
    assert_eq!(*seen.lock().unwrap(), vec![json!(10)]);
}

// TIER: unit — metadata mirrors `__name__`, `__qualname__` and `__doc__`.
#[test]
fn forwarder_metadata_matches_upstream() {
    let module = "agent.lazy_forward_test.metadata";
    let name = "sanitize_api_messages";
    let expected_doc = format!("Forwarder — see `{module}.{name}`.");

    match forward(module, name, false) {
        Forwarder::Method(method) => {
            assert_eq!(method.name(), name);
            assert_eq!(method.doc(), expected_doc);
        }
        Forwarder::Static(_) => panic!("static=false must return a bound method"),
    }
    let static_forwarder = forward_static(module, name);
    assert_eq!(static_forwarder.name(), name);
    assert_eq!(static_forwarder.doc(), expected_doc);
}

// TIER: unit — target failures propagate unchanged through the seam.
#[test]
fn target_error_propagates() {
    let module = "agent.lazy_forward_test.error";
    register(
        module,
        "target",
        Arc::new(|_args: &[Value]| Err(ForwardError::Call("boom".to_owned()))),
    );
    assert!(matches!(
        forward_static(module, "target").call(&[]),
        Err(ForwardError::Call(message)) if message == "boom"
    ));
}
