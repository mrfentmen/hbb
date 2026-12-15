//! Parity tests for `gateway/platforms/base_post_delivery.py` @ a6d60ed.
//!
//! Mirrors the post-delivery half of upstream
//! `tests/gateway/test_run_cleanup_progress.py`: a hung callback is bounded
//! by the runner's timeout and other cleanup still completes.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_gateway::base_post_delivery::{run_post_delivery_callback, turn_run_generation};
use serde_json::json;

#[test]
fn generation_reads_only_int_attribute() {
    assert_eq!(
        turn_run_generation(Some(&json!({"_hermes_run_generation": 7}))),
        Some(7)
    );
    assert_eq!(
        turn_run_generation(Some(&json!({"_hermes_run_generation": -1}))),
        Some(-1)
    );
    // Python explicitly rejects bools (and non-int scalars).
    assert_eq!(
        turn_run_generation(Some(&json!({"_hermes_run_generation": true}))),
        None
    );
    assert_eq!(
        turn_run_generation(Some(&json!({"_hermes_run_generation": 1.5}))),
        None
    );
    assert_eq!(
        turn_run_generation(Some(&json!({"_hermes_run_generation": "7"}))),
        None
    );
    assert_eq!(turn_run_generation(Some(&json!({}))), None);
    assert_eq!(turn_run_generation(Some(&json!([]))), None);
    assert_eq!(turn_run_generation(None), None);
}

#[test]
fn absent_callback_is_noop() {
    run_post_delivery_callback(None::<fn()>, Duration::from_secs(1));
}

#[test]
fn callback_runs_and_signals_completion() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    run_post_delivery_callback(
        Some(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
        Duration::from_secs(1),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn slow_callback_is_bounded_by_timeout() {
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let timeout = Duration::from_millis(60);
    let start = Instant::now();
    run_post_delivery_callback(
        Some(move || {
            // Blocks until the caller releases it after the bound returns.
            let _ = release_rx.recv();
        }),
        timeout,
    );
    let elapsed = start.elapsed();
    drop(release_tx);

    assert!(
        elapsed >= timeout - Duration::from_millis(10),
        "{elapsed:?}"
    );
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}

#[test]
fn slow_cleanup_does_not_strand_other_bubbles() {
    let deleted = Arc::new(Mutex::new(Vec::<String>::new()));
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let per_step = Duration::from_millis(60);
    let start = Instant::now();

    // Bubble "1" hangs; its bounded call must return without delaying the
    // rest of the cleanup (upstream's hung first delete).
    run_post_delivery_callback(
        Some(move || {
            let _ = release_rx.recv();
        }),
        per_step,
    );
    drop(release_tx);

    for id in ["2", "3"] {
        let id = id.to_string();
        let deleted = Arc::clone(&deleted);
        run_post_delivery_callback(
            Some(move || {
                deleted.lock().unwrap().push(id);
            }),
            per_step,
        );
    }

    assert_eq!(*deleted.lock().unwrap(), vec!["2", "3"]);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn callback_panic_is_swallowed_and_later_callback_still_runs() {
    let calls = Arc::new(AtomicUsize::new(0));
    run_post_delivery_callback(
        Some(move || panic!("post-delivery callback failed")),
        Duration::from_secs(1),
    );

    let seen = Arc::clone(&calls);
    run_post_delivery_callback(
        Some(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
        Duration::from_secs(1),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
