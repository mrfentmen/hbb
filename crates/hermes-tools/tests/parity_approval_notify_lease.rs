//! Parity oracles for `approval/notify_lease.py` @ a6d60ed — the module the
//! generated `tools/approval_notify_lease.py` shim forwards to.
//!
//! Oracle: `tests/tools/test_async_approval_lease.py` (child approval after
//! parent ends; cancelled queued worker; concurrent children with independent
//! consent; cleared session revokes child transport). Gate/turn/dispatch
//! orchestration lives in other crates, so these tests drive the lease
//! contract directly with recording notifiers.
//!
//! Checks deferred to CI (RULES §0.1): `cargo test -p hermes-tools --test
//! parity_approval_notify_lease`.

use std::sync::{Arc, Mutex};

use hermes_tools::approval_notify_lease::{
    acquire, current, enqueue_approval, pending_approvals, register_gateway_notify,
    revoke_session_locked, run, stranded_denial, unregister_gateway_notify, GatewayNotify,
    NotifyFn,
};
use serde_json::{json, Value};

const UNAVAILABLE: &str =
    "Approval notification unavailable: background task ended or transport missing";

fn recorder() -> (Arc<Mutex<Vec<Value>>>, NotifyFn) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let callback: NotifyFn = Arc::new(move |data: &Value| {
        sink.lock().expect("seen lock poisoned").push(data.clone());
        Ok(())
    });
    (seen, callback)
}

#[test]
fn lease_transport_survives_parent_notifier_withdrawal() {
    let key = "anl-survive";
    let (seen, callback) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&callback),
            background_notify: Some(callback),
        },
    );

    let lease = acquire(key);
    unregister_gateway_notify(key);
    assert!(lease.is_active());
    assert!(lease.deliverable());
    lease.notify(&json!({"command": "print(1)"})).unwrap();
    assert_eq!(seen.lock().expect("seen lock poisoned").len(), 1);

    lease.release();
    assert!(!lease.is_active());
    assert!(!lease.has_callback());
    assert_eq!(lease.notify(&json!({})).unwrap_err().to_string(), UNAVAILABLE);
    // Upstream `deliverable` returns `not active or target is not None`;
    // an inactive lease is no longer "live", so it reports deliverable.
    assert!(lease.deliverable());
}

#[test]
fn acquire_keeps_only_background_transport_and_falls_back_to_session_notifier() {
    let key = "anl-capture";
    let (foreground_seen, foreground) = recorder();
    let (background_seen, background) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&foreground),
            background_notify: Some(background),
        },
    );

    let child = acquire(key);
    unregister_gateway_notify(key);
    child.notify(&json!({"id": 1})).unwrap();
    assert_eq!(background_seen.lock().expect("seen lock poisoned").len(), 1);
    assert!(foreground_seen.lock().expect("seen lock poisoned").is_empty());

    // A notifier without `background_notify` is not captured at dispatch;
    // the lease borrows it only while the session still has one.
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&foreground),
            background_notify: None,
        },
    );
    let foreground_lease = acquire(key);
    assert!(!foreground_lease.has_callback());
    assert!(foreground_lease.deliverable());
    foreground_lease.notify(&json!({"id": 2})).unwrap();
    assert_eq!(foreground_seen.lock().expect("seen lock poisoned").len(), 1);

    unregister_gateway_notify(key);
    assert!(!foreground_lease.deliverable());
    assert_eq!(
        foreground_lease.notify(&json!({})).unwrap_err().to_string(),
        UNAVAILABLE
    );
    child.release();
    foreground_lease.release();
}

#[test]
fn run_installs_restores_and_releases_even_when_nested() {
    let key = "anl-run";
    let lease = acquire(key);
    let nested = acquire("anl-run-nested");
    assert!(current(key).is_none());

    run(&lease, || {
        assert!(lease.is_current());
        assert_eq!(current(key).unwrap().session_key(), key);
        run(&nested, || {
            assert!(nested.is_current());
            assert!(!lease.is_current());
        });
        assert!(lease.is_current());
        assert!(!nested.is_active());
    });

    assert!(!lease.is_active());
    assert!(!lease.is_current());
    assert!(current(key).is_none());
}

#[test]
fn concurrent_children_have_independent_single_use_consent() {
    let key = "anl-concurrent";
    let (seen, callback) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&callback),
            background_notify: Some(callback),
        },
    );
    let leases = [acquire(key), acquire(key)];
    unregister_gateway_notify(key);

    let workers: Vec<_> = leases
        .into_iter()
        .map(|lease| {
            std::thread::spawn(move || {
                run(&lease, || {
                    assert!(lease.is_current());
                    lease.notify(&json!({"prompt": "x"})).unwrap();
                });
                !lease.is_active()
            })
        })
        .collect();
    for worker in workers {
        assert!(worker.join().unwrap());
    }
    assert_eq!(seen.lock().expect("seen lock poisoned").len(), 2);
}

#[test]
fn release_cancels_only_owned_queued_approvals_and_is_idempotent() {
    let key = "anl-queue";
    let (_, callback) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&callback),
            background_notify: Some(callback),
        },
    );
    let lease = acquire(key);
    let owned = enqueue_approval(key, "owned", Some(&lease));
    let foreground = enqueue_approval(key, "foreground", None);
    assert_eq!(pending_approvals(key).len(), 2);

    // Withdrawing the turn's notifier drops foreground waits but leaves a
    // background child's answerable wait in the queue.
    unregister_gateway_notify(key);
    assert_eq!(pending_approvals(key).len(), 1);
    assert_eq!(pending_approvals(key)[0].request_id(), "owned");
    assert!(foreground.is_signaled());
    assert!(foreground.cancelled().is_none());

    lease.release();
    assert!(pending_approvals(key).is_empty());
    assert_eq!(
        owned.cancelled().as_deref(),
        Some("background task ended")
    );
    assert!(owned.is_signaled());

    // Finalization, interruption and Future completion can all release it.
    lease.release();
    assert!(!lease.is_active());
}

#[test]
fn clearing_session_revokes_child_transport() {
    let key = "anl-clear";
    let (seen, callback) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&callback),
            background_notify: Some(callback),
        },
    );
    let lease = acquire(key);

    // `clear_session` withdraws the notifier then calls revoke_session_locked.
    unregister_gateway_notify(key);
    revoke_session_locked(key);
    assert!(!lease.is_active());
    assert!(!lease.has_callback());
    assert_eq!(lease.notify(&json!({"command": "print(1)"})).unwrap_err().to_string(), UNAVAILABLE);
    assert!(seen.lock().expect("seen lock poisoned").is_empty());
    lease.release();
}

#[test]
fn stranded_denial_is_fail_closed_only_for_undeliverable_gateway_children() {
    let key = "anl-denial";
    let lease = acquire(key); // no notifier -> nothing can show its prompt
    run(&lease, || {
        let denial = stranded_denial(key, true, "command", "PATTERN", "description").unwrap();
        assert_eq!(denial["approved"].as_bool(), Some(false));
        assert_eq!(denial["outcome"].as_str(), Some("notify_failed"));
        assert_eq!(denial["user_consent"].as_bool(), Some(false));
        assert_eq!(denial["pattern_key"].as_str(), Some("PATTERN"));
        assert_eq!(denial["description"].as_str(), Some("description"));
        assert_eq!(
            denial["message"].as_str(),
            Some(
                "BLOCKED: no approval channel is available to ask the user — the gateway turn \
                 that delivers approval prompts has ended, so this command did not run \
                 and no prompt can be answered from this context. Do NOT retry or rephrase; \
                 run it from an interactive turn instead."
            )
        );
        assert!(stranded_denial(key, false, "command", "PATTERN", "description").is_none());
        assert!(stranded_denial("other-session", true, "command", "PATTERN", "description")
            .is_none());
    });

    let (_, callback) = recorder();
    register_gateway_notify(
        key,
        GatewayNotify {
            notify: Arc::clone(&callback),
            background_notify: Some(callback),
        },
    );
    let deliverable = acquire(key);
    run(&deliverable, || {
        assert!(stranded_denial(key, true, "command", "PATTERN", "description").is_none());
    });
    unregister_gateway_notify(key);
}
