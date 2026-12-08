// Tier: unit — mirrors tests/agent/test_anthropic_third_party_oauth_guard.py
// ::test_auxiliary_main_route_uses_refreshed_token and the in-place mutation
// contract recorded in tests/conftest.py for `agent.auxiliary_key_rotation`.
//
// The binding is thread-local, like the upstream ContextVar in a production
// turn, so each test publishes its own runtime and restores the previous one.

use hermes_agent::auxiliary_key_rotation::{
    rotate_runtime_main_api_key, runtime_main, set_runtime_main, RuntimeMain,
};
use serde_json::{json, Map, Value};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

fn published_runtime(api_key: Value) -> RuntimeMain {
    let mut map = Map::new();
    map.insert("api_key".into(), api_key);
    Arc::new(Mutex::new(map))
}

fn key(runtime: &RuntimeMain) -> Value {
    runtime
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get("api_key")
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn rotation_mutates_the_published_runtime_in_place() {
    let runtime = published_runtime(json!("sk-ant...aaaa"));
    let previous = set_runtime_main(Some(Arc::clone(&runtime)));
    let worker_view = runtime_main().expect("copied context sees the published runtime");

    rotate_runtime_main_api_key("sk-ant...aaaa", "  sk-ant...bbbb  ");

    let bound = runtime_main().expect("binding survives rotation");
    assert!(Arc::ptr_eq(&bound, &runtime));
    assert_eq!(key(&runtime), json!("sk-ant...bbbb"));
    assert_eq!(key(&worker_view), json!("sk-ant...bbbb"));

    set_runtime_main(previous);
}

#[test]
fn worker_thread_capturing_the_runtime_sees_the_rotated_key() {
    let runtime = published_runtime(json!("sk-ant...aaaa"));
    let previous = set_runtime_main(Some(Arc::clone(&runtime)));
    let worker_view = runtime_main().expect("copied context sees the published runtime");
    let (signal, wait) = mpsc::channel();

    let worker = thread::spawn(move || {
        wait.recv().expect("rotation signal");
        key(&worker_view)
    });

    rotate_runtime_main_api_key("sk-ant...aaaa", "sk-ant...bbbb");
    signal.send(()).expect("worker is waiting");

    assert_eq!(worker.join().expect("worker finishes"), json!("sk-ant...bbbb"));
    set_runtime_main(previous);
}

#[test]
fn rotation_ignores_a_stale_old_key() {
    let runtime = published_runtime(json!("sk-ant...current"));
    let previous = set_runtime_main(Some(Arc::clone(&runtime)));

    rotate_runtime_main_api_key("sk-ant...revoked", "sk-ant...replacement");

    assert_eq!(key(&runtime), json!("sk-ant...current"));
    set_runtime_main(previous);
}

#[test]
fn rotation_is_a_noop_without_a_published_runtime() {
    let previous = set_runtime_main(None);

    rotate_runtime_main_api_key("sk-ant...aaaa", "sk-ant...bbbb");

    assert!(runtime_main().is_none());
    set_runtime_main(previous);
}

#[test]
fn rotation_leaves_a_non_string_key_alone() {
    let runtime = published_runtime(json!(true));
    let previous = set_runtime_main(Some(Arc::clone(&runtime)));

    rotate_runtime_main_api_key("sk-ant...aaaa", "sk-ant...bbbb");

    assert_eq!(key(&runtime), json!(true));
    set_runtime_main(previous);
}

#[test]
fn scoped_binding_rotates_only_the_inner_runtime() {
    let outer = published_runtime(json!("sk-ant...outer"));
    let before_outer = set_runtime_main(Some(Arc::clone(&outer)));
    let inner = published_runtime(json!("sk-ant...inner"));
    let before_inner = set_runtime_main(Some(Arc::clone(&inner)));

    rotate_runtime_main_api_key("sk-ant...inner", "sk-ant...inner-rotated");

    assert_eq!(key(&inner), json!("sk-ant...inner-rotated"));
    assert_eq!(key(&outer), json!("sk-ant...outer"));

    set_runtime_main(before_inner);
    set_runtime_main(before_outer);
}
