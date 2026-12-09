//! Parity for `plugins/platforms/signal/signal_rate_limit.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_signal_rate_limit.py`: wait is proportional to the token deficit,
//! acquiring inside capacity never sleeps, a drained bucket sleeps exactly the refill window,
//! feedback calibrates from the server hint, refill clamps at capacity, and concurrent acquires
//! serialize FIFO. Helper behaviour (429 classification, Retry-After extraction, wait labels and
//! send timeout) is covered from the upstream module's contracts.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use hermes_platforms::signal_rate_limit::{
    extract_retry_after_seconds, format_wait, get_scheduler, is_signal_rate_limit_error,
    reset_scheduler, signal_send_timeout, SchedulerState, SignalAttachmentScheduler,
    SIGNAL_MAX_ATTACHMENTS_PER_MSG, SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
    SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER, SIGNAL_RPC_ERROR_RATELIMIT,
};
use serde_json::json;

const APPROX: f64 = 1e-9;

struct FakeTime {
    now: Arc<Mutex<f64>>,
    sleeps: Arc<Mutex<Vec<f64>>>,
}

impl FakeTime {
    fn new() -> Self {
        Self {
            now: Arc::new(Mutex::new(0.0)),
            sleeps: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn scheduler(&self, capacity: f64, retry_after: f64) -> SignalAttachmentScheduler {
        let now = Arc::clone(&self.now);
        let clock = move || *now.lock().unwrap();

        let now_for_sleep = Arc::clone(&self.now);
        let sleeps = Arc::clone(&self.sleeps);
        let sleep = move |seconds: f64| {
            sleeps.lock().unwrap().push(seconds);
            *now_for_sleep.lock().unwrap() += seconds;
        };

        SignalAttachmentScheduler::with_clock(capacity, retry_after, clock, sleep)
    }

    fn advance(&self, seconds: f64) {
        *self.now.lock().unwrap() += seconds;
    }

    fn sleeps(&self) -> MutexGuard<'_, Vec<f64>> {
        self.sleeps.lock().unwrap()
    }
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < APPROX,
        "expected {expected}, got {actual}"
    );
}

/// Drain a full bucket through the public API (upstream tests assign `tokens = 0.0` directly).
fn drain(scheduler: &SignalAttachmentScheduler) {
    scheduler.report_rpc_duration(0.0, SIGNAL_RATE_LIMIT_BUCKET_CAPACITY as usize);
}

#[test]
fn estimate_wait_is_proportional_to_deficit_when_empty() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );
    drain(&scheduler);

    close(
        scheduler.estimate_wait(SIGNAL_MAX_ATTACHMENTS_PER_MSG),
        128.0,
    );
    close(scheduler.estimate_wait(1), 4.0);
    close(
        scheduler.estimate_wait(SIGNAL_MAX_ATTACHMENTS_PER_MSG),
        SIGNAL_MAX_ATTACHMENTS_PER_MSG as f64 / scheduler.refill_rate(),
    );
}

#[test]
fn acquire_within_capacity_does_not_sleep_but_the_rpc_deducts() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );

    close(scheduler.acquire(10).unwrap(), 0.0);
    assert!(time.sleeps().is_empty());
    scheduler.report_rpc_duration(0.001, 10);
    close(
        scheduler.available_tokens(),
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY - 10.0,
    );
}

#[test]
fn acquire_when_empty_sleeps_for_the_deficit() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );
    drain(&scheduler);

    let waited = scheduler.acquire(SIGNAL_MAX_ATTACHMENTS_PER_MSG).unwrap();
    close(waited, 128.0);
    assert_eq!(*time.sleeps(), vec![128.0]);

    scheduler.report_rpc_duration(1e-12, SIGNAL_MAX_ATTACHMENTS_PER_MSG);
    close(scheduler.available_tokens(), 0.0);
}

#[test]
fn acquire_rejects_an_impossible_request_and_ignores_zero() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );
    drain(&scheduler);

    close(scheduler.acquire(0).unwrap(), 0.0);
    assert!(time.sleeps().is_empty());

    let error = scheduler
        .acquire(SIGNAL_RATE_LIMIT_BUCKET_CAPACITY as usize + 1)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Signal scheduler was called requesting 51 tokens (max is 50.0)"
    );
}

#[test]
fn feedback_calibrates_refill_rate_from_retry_after() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );
    let original = scheduler.refill_rate();
    scheduler.feedback(Some(42.0), 1);

    close(scheduler.refill_rate(), 1.0 / 42.0);
    assert_ne!(scheduler.refill_rate(), original);
    close(scheduler.available_tokens(), 0.0);
}

#[test]
fn refill_clamps_at_capacity_after_a_long_window() {
    let time = FakeTime::new();
    let scheduler = time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    );
    drain(&scheduler);

    time.advance(365.0 * 24.0 * 3600.0);
    close(scheduler.acquire(1).unwrap(), 0.0);
    scheduler.report_rpc_duration(0.0, 1);
    close(
        scheduler.available_tokens(),
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY - 1.0,
    );
    assert_eq!(
        scheduler.state(),
        SchedulerState {
            tokens: 49.0,
            capacity: 50,
            refill_rate: 0.25,
            refill_seconds_per_token: 4.0,
        }
    );
}

#[test]
fn concurrent_acquires_serialize_and_second_waits_for_a_full_refill() {
    let time = FakeTime::new();
    let scheduler = Arc::new(time.scheduler(
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
        SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
    ));
    let results = Arc::new(Mutex::new(Vec::new()));
    let finished = Arc::new((Mutex::new(false), Condvar::new()));
    let release_second = Arc::new((Mutex::new(false), Condvar::new()));

    let run = |label: &'static str, gate: Option<Arc<(Mutex<bool>, Condvar)>>| {
        let scheduler = Arc::clone(&scheduler);
        let results = Arc::clone(&results);
        let finished = Arc::clone(&finished);
        thread::spawn(move || {
            if let Some(gate) = gate {
                let (lock, cv) = &*gate;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = cv.wait(released).unwrap();
                }
            }
            let waited = scheduler
                .acquire(SIGNAL_RATE_LIMIT_BUCKET_CAPACITY as usize)
                .unwrap();
            scheduler.report_rpc_duration(1e-12, SIGNAL_RATE_LIMIT_BUCKET_CAPACITY as usize);
            results.lock().unwrap().push((label, waited));
            *finished.0.lock().unwrap() = true;
            finished.1.notify_all();
        })
    };

    let first = run("A", None);
    let second = run("B", Some(Arc::clone(&release_second)));
    let mut done = finished.0.lock().unwrap();
    while !*done {
        done = finished.1.wait(done).unwrap();
    }
    drop(done);
    *release_second.0.lock().unwrap() = true;
    release_second.1.notify_all();

    first.join().unwrap();
    second.join().unwrap();

    let results = results.lock().unwrap();
    assert_eq!(results[0].0, "A");
    assert_eq!(results[1].0, "B");
    close(results[0].1, 0.0);
    close(
        results[1].1,
        SIGNAL_RATE_LIMIT_BUCKET_CAPACITY / scheduler.refill_rate(),
    );
}

#[test]
fn retry_after_is_read_from_results_then_from_the_message() {
    let from_results = json!({
        "data": {"response": {"results": [
            {"retryAfterSeconds": 2},
            {"retryAfterSeconds": 7},
            {"retryAfterSeconds": 0}
        ]}}
    });
    assert_eq!(extract_retry_after_seconds(&from_results), Some(7.0));

    let from_message = json!({"message": "AttachmentInvalidException: Retry after 3.5 Seconds"});
    assert_eq!(extract_retry_after_seconds(&from_message), Some(3.5));
    assert_eq!(
        extract_retry_after_seconds(&json!({"message": "no hint"})),
        None
    );
}

#[test]
fn rate_limit_errors_cover_typed_legacy_and_wrapped_forms() {
    assert!(is_signal_rate_limit_error(
        &json!({"code": SIGNAL_RPC_ERROR_RATELIMIT})
    ));
    assert!(is_signal_rate_limit_error(
        &json!({"message": "[429] too many attachments"})
    ));
    assert!(is_signal_rate_limit_error(
        &json!({"message": "RateLimitException"})
    ));
    assert!(is_signal_rate_limit_error(
        &json!({"message": "RetryLaterException"})
    ));
    assert!(is_signal_rate_limit_error(&json!("Retry after 4 seconds")));
    assert!(!is_signal_rate_limit_error(
        &json!({"code": 1, "message": "ok"})
    ));
}

#[test]
fn wait_labels_and_send_timeout_match_upstream() {
    assert_eq!(format_wait(4.0), "4s");
    assert_eq!(format_wait(89.0), "89s");
    assert_eq!(format_wait(-1.0), "0s");
    assert_eq!(format_wait(120.0), "2 min");
    assert_eq!(format_wait(90.0), "2 min");

    close(signal_send_timeout(0), 30.0);
    close(signal_send_timeout(1), 60.0);
    close(signal_send_timeout(32), 160.0);
}

#[test]
fn process_wide_scheduler_is_lazy_and_resettable() {
    reset_scheduler();
    let first = get_scheduler();
    assert!(Arc::ptr_eq(&first, &get_scheduler()));
    reset_scheduler();
    assert!(!Arc::ptr_eq(&first, &get_scheduler()));
    reset_scheduler();
}
