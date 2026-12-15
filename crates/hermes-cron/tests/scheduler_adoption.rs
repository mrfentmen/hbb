//! Behavior parity for `cron/scheduler_adoption.py` @ a6d60ed
//! (`tests/cron/test_worker_adoption_contention.py`): only real contention is
//! retried, the CAS refusal is never retried, the budget is one handoff grace
//! from the first attempt, and a row still pending after worker exit is a
//! dispatch failure.

use std::cell::{Cell, RefCell};

use hermes_cron::scheduler_adoption::{
    adopt_with_retry_with, is_contention, raise_if_never_adopted, retry_pause, AdoptionClock,
    SqliteOperationalError, WorkerNeverAdoptedError, HANDOFF_ADOPTION_GRACE_SECONDS,
    MAX_BACKOFF_SECONDS, SQLITE_BUSY, SQLITE_LOCKED,
};
use serde_json::{json, Value};

const GRACE: f64 = 30.0;

/// Fake monotonic clock: sleeps advance it, and each attempt pays a simulated
/// ledger busy-timeout wait. No real time passes in these tests.
struct FakeClock {
    now: Cell<f64>,
    jitter: f64,
    sleeps: RefCell<Vec<f64>>,
    attempt_wait: f64,
}

impl FakeClock {
    fn new(jitter: f64, attempt_wait: f64) -> Self {
        Self {
            now: Cell::new(0.0),
            jitter,
            sleeps: RefCell::new(Vec::new()),
            attempt_wait,
        }
    }

    fn tick(&self) {
        self.now.set(self.now.get() + self.attempt_wait);
    }
}

impl AdoptionClock for FakeClock {
    fn monotonic(&self) -> f64 {
        self.now.get()
    }

    fn sleep(&self, seconds: f64) {
        self.sleeps.borrow_mut().push(seconds);
        self.now.set(self.now.get() + seconds);
    }

    fn jitter(&self) -> f64 {
        self.jitter
    }
}

fn busy(code: i32) -> SqliteOperationalError {
    SqliteOperationalError::new(code, "database is locked")
}

#[test]
fn contention_is_masked_primary_code_only() {
    assert!(is_contention(SQLITE_BUSY));
    assert!(is_contention(SQLITE_LOCKED));
    assert!(is_contention(SQLITE_LOCKED | (1 << 8)));
    assert!(!is_contention(10)); // SQLITE_IOERR
    assert!(!is_contention(0)); // an OperationalError with no code
    assert_eq!(MAX_BACKOFF_SECONDS, 2.0);
    assert_eq!(HANDOFF_ADOPTION_GRACE_SECONDS, GRACE);
}

#[test]
fn pause_is_equal_jitter_capped_at_two_seconds() {
    assert_eq!(retry_pause(0, 0.0), 0.125);
    assert_eq!(retry_pause(0, 1.0), 0.25);
    assert_eq!(retry_pause(1, 0.5), 0.375);
    assert_eq!(retry_pause(2, 0.5), 0.75);
    assert_eq!(retry_pause(3, 0.5), 1.5);
    assert_eq!(retry_pause(12, 0.5), 1.5, "backoff stops growing at 2s");
}

#[test]
fn busy_then_cas_success_retries_and_runs_once() {
    let clock = FakeClock::new(0.5, 5.0);
    let calls = Cell::new(0);
    let record = adopt_with_retry_with("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        clock.tick();
        if calls.get() == 1 {
            Err(busy(SQLITE_BUSY))
        } else {
            Ok(Some(json!({ "status": "running" })))
        }
    })
    .expect("recoverable contention must not abandon the occurrence");

    assert_eq!(calls.get(), 2);
    assert_eq!(record, Some(json!({ "status": "running" })));
    assert_eq!(*clock.sleeps.borrow(), vec![0.1875]);
}

#[test]
fn extended_locked_code_is_retried() {
    let clock = FakeClock::new(0.0, 5.0);
    let calls = Cell::new(0);
    let record = adopt_with_retry_with("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        clock.tick();
        match calls.get() {
            1 => Err(busy(SQLITE_LOCKED | (1 << 8))),
            2 => Err(busy(SQLITE_BUSY)),
            _ => Ok(Some(json!({ "status": "running" }))),
        }
    })
    .expect("extended code must be treated as contention");

    assert_eq!(calls.get(), 3);
    assert!(record.is_some());
    assert_eq!(*clock.sleeps.borrow(), vec![0.125, 0.25]);
}

#[test]
fn non_contention_error_surfaces_on_first_attempt() {
    let clock = FakeClock::new(0.5, 5.0);
    let calls = Cell::new(0);
    let error = adopt_with_retry_with::<Option<Value>>("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        clock.tick();
        Err(SqliteOperationalError::new(10, "disk I/O error"))
    })
    .unwrap_err();

    assert_eq!(calls.get(), 1);
    assert_eq!(error, SqliteOperationalError::new(10, "disk I/O error"));
    assert!(clock.sleeps.borrow().is_empty());
}

#[test]
fn cas_refusal_is_never_retried() {
    let clock = FakeClock::new(0.5, 5.0);
    let calls = Cell::new(0);
    let record = adopt_with_retry_with::<Option<Value>>("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        Ok(None) // another process already adopted the row
    })
    .expect("None is a CAS result, not an error");

    assert!(record.is_none());
    assert_eq!(calls.get(), 1);
    assert!(clock.sleeps.borrow().is_empty());
}

#[test]
fn exhaustion_returns_last_contention_error_inside_budget() {
    let clock = FakeClock::new(0.5, 5.0);
    let calls = Cell::new(0);
    let error = adopt_with_retry_with::<Option<Value>>("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        clock.tick(); // each attempt waits out the ledger's busy timeout
        Err(busy(SQLITE_BUSY))
    })
    .unwrap_err();

    assert_eq!(error, busy(SQLITE_BUSY), "last error returned unchanged");
    assert!(calls.get() > 1, "contention was retried");
    assert_eq!(calls.get(), 6);
    // The last attempt starts inside the budget; it may then wait one timeout.
    assert!(clock.now.get() <= GRACE + 5.0);
}

#[test]
fn contention_after_ack_window_still_adopts() {
    let clock = FakeClock::new(0.5, 5.0);
    let calls = Cell::new(0);
    let record = adopt_with_retry_with("exec", GRACE, &clock, || {
        calls.set(calls.get() + 1);
        clock.tick();
        if calls.get() <= 3 {
            Err(busy(SQLITE_BUSY))
        } else {
            Ok(Some(json!({ "status": "running" })))
        }
    })
    .expect("a late adoption still runs the occurrence");

    assert_eq!(record, Some(json!({ "status": "running" })));
    assert_eq!(calls.get(), 4);
}

#[test]
fn never_adopted_is_only_a_claimed_pending_handoff() {
    let claimed = json!({ "status": "claimed", "handoff_pending": true });
    let error = raise_if_never_adopted(Some(&claimed), 7, " tail").unwrap_err();
    assert_eq!(
        error,
        WorkerNeverAdoptedError(
            "cron external worker exited before ownership acknowledgement (exit 7) tail".into()
        )
    );

    for record in [
        json!({ "status": "running", "handoff_pending": true }),
        json!({ "status": "claimed", "handoff_pending": false }),
        json!({ "status": "claimed" }),
        json!({}),
    ] {
        assert!(
            raise_if_never_adopted(Some(&record), 0, "").is_ok(),
            "unexpected failure for {record}"
        );
    }
    // SQLite stores the flag as an integer; Python treats 1 as truthy.
    let integer_flag = json!({ "status": "claimed", "handoff_pending": 1 });
    assert!(raise_if_never_adopted(Some(&integer_flag), 0, "").is_err());
    assert!(raise_if_never_adopted(None, 0, "").is_ok());
}
