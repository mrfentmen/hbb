//! Parity test for `gateway/active_lease_io.py` @ a6d60ed, mirroring
//! `tests/gateway/test_active_lease_release_order.py`: a turn end frees its
//! slot in this process's view before the single durable-release worker (held
//! busy by an earlier release) writes the registry.

use hermes_gateway::active_lease_io::{
    release_soon, ActiveLease, ActiveSessionRegistry, DurableRelease, Refusal,
    MAX_CONCURRENT_SESSIONS, SESSION_NOT_OWNED,
};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// A queued release that occupies the worker until the test lets it finish.
struct BlockingRelease {
    started: Sender<()>,
    finish: Receiver<()>,
}

impl DurableRelease for BlockingRelease {
    fn release(&self) {
        let _ = self.started.send(());
        let _ = self.finish.recv_timeout(Duration::from_secs(5));
    }
}

/// FIFO marker: runs after the lease releases queued before it.
struct MarkerRelease(Sender<()>);

impl DurableRelease for MarkerRelease {
    fn release(&self) {
        let _ = self.0.send(());
    }
}

fn state_path(home: &Path) -> PathBuf {
    home.join("runtime").join("active_sessions.json")
}

fn durable_entries(path: &Path) -> Vec<Value> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => panic!("registry read failed: {err}"),
    };
    let doc: Value = serde_json::from_str(&raw).expect("valid registry JSON");
    doc.get("entries")
        .and_then(Value::as_array)
        .expect("registry entries array")
        .clone()
}

fn field(path: &Path, name: &str) -> Vec<String> {
    let mut values = Vec::new();
    for entry in durable_entries(path) {
        if let Some(value) = entry.get(name).and_then(Value::as_str) {
            values.push(value.to_owned());
        }
    }
    values
}

fn assert_refused(claim: Result<ActiveLease, Refusal>, reason: &'static str) {
    match claim {
        Err(refusal) => assert_eq!(refusal.reason, reason),
        Ok(_) => panic!("claim unexpectedly succeeded"),
    }
}

fn occupy_worker(registry: &ActiveSessionRegistry) -> Sender<()> {
    let (started_tx, started_rx) = mpsc::channel();
    let (finish_tx, finish_rx) = mpsc::channel();
    registry.release_queue().submit(Box::new(BlockingRelease {
        started: started_tx,
        finish: finish_rx,
    }));
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("release worker never started");
    finish_tx
}

fn wait_for_drain(registry: &ActiveSessionRegistry, finish: Sender<()>) {
    finish.send(()).expect("release worker stopped listening");
    let (done_tx, done_rx) = mpsc::channel();
    registry
        .release_queue()
        .submit(Box::new(MarkerRelease(done_tx)));
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("release worker never drained");
}

#[test]
fn next_claim_at_cap_sees_ended_turn_slot_free() {
    let home = tempfile::tempdir().expect("temp home");
    let registry = ActiveSessionRegistry::new(home.path(), Some(1));
    let finish = occupy_worker(&registry);
    let path = state_path(home.path());

    let lease_a = registry
        .claim("agent:main:telegram:dm:a", "telegram")
        .unwrap();
    assert_refused(
        registry.claim("agent:main:telegram:dm:b", "telegram"),
        MAX_CONCURRENT_SESSIONS,
    );

    release_soon(&lease_a);
    assert!(
        !lease_a.is_released(),
        "durable drop landed while worker was stuck"
    );
    assert_eq!(field(&path, "session_id"), ["agent:main:telegram:dm:a"]);

    let lease_b = registry
        .claim("agent:main:telegram:dm:b", "telegram")
        .expect("cap slot must be free before the worker finishes");
    assert_eq!(lease_b.session_id(), "agent:main:telegram:dm:b");

    wait_for_drain(&registry, finish);
    assert!(lease_a.is_released());
    assert_eq!(field(&path, "session_id"), ["agent:main:telegram:dm:b"]);
    lease_b.release();
}

#[test]
fn desktop_claim_of_ended_turn_session_is_not_already_owned() {
    let home = tempfile::tempdir().expect("temp home");
    let registry = ActiveSessionRegistry::new(home.path(), None);
    let finish = occupy_worker(&registry);
    let path = state_path(home.path());
    let key = "agent:main:telegram:dm:shared";

    let lease_gw = registry.claim(key, "telegram").unwrap();
    assert_refused(registry.claim(key, "desktop"), SESSION_NOT_OWNED);

    release_soon(&lease_gw);
    assert!(!lease_gw.is_released());
    let lease_desk = registry
        .claim(key, "desktop")
        .expect("Desktop must not see the ended gateway turn as owner");

    wait_for_drain(&registry, finish);
    assert!(lease_gw.is_released());
    assert_eq!(field(&path, "session_id"), [key]);
    assert_eq!(field(&path, "surface"), ["desktop"]);
    lease_desk.release();
}
