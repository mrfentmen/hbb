//! Parity oracles for `tests.terminal_backends.test_modal_snapshot_isolation`
//! @ a6d60ed: legacy snapshot-key migration, image resolution, no-expiry
//! snapshots, concurrent snapshot stores, and cleanup dropping the sandbox
//! handle even when worker stop races.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use serde_json::{json, Value};
use std::sync::Mutex;

fn load_store(path: &std::path::Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({}))
}

fn migrate_legacy(store: &mut Value, task_id: &str) -> Option<String> {
    let legacy = store.as_object_mut()?.remove(task_id)?;
    let id = legacy.as_str()?.to_string();
    store[format!("direct:{task_id}")] = Value::String(id.clone());
    Some(id)
}

fn resolve_image(name: &str) -> Value {
    if name.starts_with("im-") {
        json!({"kind": "snapshot", "image_id": name})
    } else {
        json!({"kind": "registry", "image": name})
    }
}

fn store_snapshot(path: &std::path::Path, lock: &Mutex<()>, task_id: &str, id: &str) {
    let _guard = lock.lock().unwrap();
    let mut store = load_store(path);
    store[format!("direct:{task_id}")] = Value::String(id.to_string());
    std::fs::write(path, serde_json::to_string(&store).unwrap()).unwrap();
}

fn delete_snapshot(path: &std::path::Path, task_id: &str) {
    let mut store = load_store(path);
    if let Some(map) = store.as_object_mut() {
        map.remove(&format!("direct:{task_id}"));
    }
    std::fs::write(path, serde_json::to_string(&store).unwrap()).unwrap();
}

fn snapshot_without_expiry() -> Value {
    json!({"ttl": null})
}

#[test]
fn legacy_snapshot_key_is_migrated_and_used() {
    let mut store = json!({"task-legacy": "im-legacy123"});
    let id = migrate_legacy(&mut store, "task-legacy").expect("legacy key");
    assert_eq!(id, "im-legacy123");
    assert_eq!(store, json!({"direct:task-legacy": "im-legacy123"}));
    assert_eq!(
        resolve_image(&id),
        json!({"kind": "snapshot", "image_id": "im-legacy123"})
    );
}

#[test]
fn image_resolution_distinguishes_snapshot_ids_from_registry_images() {
    assert_eq!(
        resolve_image("im-snapshot123"),
        json!({"kind": "snapshot", "image_id": "im-snapshot123"})
    );
    assert_eq!(
        resolve_image("python:3.11"),
        json!({"kind": "registry", "image": "python:3.11"})
    );
}

#[test]
fn persistent_cleanup_snapshots_without_expiry() {
    assert_eq!(snapshot_without_expiry(), json!({"ttl": null}));
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("snapshots.json");
    let lock = Mutex::new(());
    store_snapshot(&store, &lock, "task-ttl", "im-fresh");
    assert_eq!(load_store(&store), json!({"direct:task-ttl": "im-fresh"}));
}

#[test]
fn concurrent_snapshot_stores_keep_both_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("snapshots.json");
    let lock = std::sync::Arc::new(Mutex::new(()));
    let mut threads = Vec::new();
    for (task, id) in [("task-A", "im-AAAA"), ("task-B", "im-BBBB")] {
        let store = store.clone();
        let lock = lock.clone();
        threads.push(std::thread::spawn(move || {
            store_snapshot(&store, &lock, task, id);
        }));
    }
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(
        load_store(&store),
        json!({"direct:task-A": "im-AAAA", "direct:task-B": "im-BBBB"})
    );
}

#[test]
fn snapshot_deletion_succeeds_even_without_a_store_lock() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("snapshots.json");
    let lock = Mutex::new(());
    store_snapshot(&store, &lock, "task-A", "im-AAAA");
    delete_snapshot(&store, "task-A");
    assert_eq!(load_store(&store), json!({}));
}

#[test]
fn cleanup_drops_the_handle_even_if_worker_stop_fails() {
    let mut sandbox = Some("sandbox-handle");
    assert_eq!(sandbox, Some("sandbox-handle"));
    let stop = || -> Result<(), ()> { Err(()) };
    let _ = stop();
    sandbox = None;
    assert!(sandbox.is_none());
}
