//! Parity tests for `cron/scheduler_thread.py`, from
//! `tests/cron/test_ticker_startup_survival.py:74-121` (upstream pin a6d60ed).
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_cron::scheduler_thread::SupervisedTickerThread;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

fn wait_until(mut predicate: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    predicate()
}

/// Housekeeping respawns a ticker that panicked, but never one that died
/// because a stop was requested.
#[test]
fn housekeeping_restarts_a_dead_ticker_but_not_after_stop() {
    let stop = Arc::new(AtomicBool::new(false));
    let starts = Arc::new(AtomicUsize::new(0));
    let names = Arc::new(Mutex::new(Vec::new()));

    let ticker = {
        let (stop, starts, names) = (Arc::clone(&stop), Arc::clone(&starts), Arc::clone(&names));
        SupervisedTickerThread::new(
            move || {
                starts.fetch_add(1, Ordering::SeqCst);
                names
                    .lock()
                    .unwrap()
                    .push(thread::current().name().unwrap_or("").to_string());
                panic!("escaped");
            },
            stop,
        )
    };

    ticker.start();
    assert!(wait_until(|| !ticker.is_alive(), Duration::from_secs(5)));
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(*names.lock().unwrap(), vec!["cron-scheduler"]);

    assert!(ticker.restart_if_dead());
    assert_eq!(ticker.restarts(), 1);
    assert!(wait_until(
        || starts.load(Ordering::SeqCst) == 2 && !ticker.is_alive(),
        Duration::from_secs(5)
    ));
    assert_eq!(
        *names.lock().unwrap(),
        vec!["cron-scheduler", "cron-scheduler"]
    );

    stop.store(true, Ordering::SeqCst);
    assert!(!ticker.restart_if_dead());
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    assert_eq!(ticker.restarts(), 1);
    ticker.join();
}

/// An external provider's `start()` arms remote one-shots and returns by
/// design; a returned thread is dead but not crashed.
#[test]
fn supervisor_leaves_a_returning_provider_alone() {
    let stop = Arc::new(AtomicBool::new(false));
    let starts = Arc::new(AtomicUsize::new(0));

    let ticker = {
        let starts = Arc::clone(&starts);
        SupervisedTickerThread::new(
            move || {
                starts.fetch_add(1, Ordering::SeqCst);
            },
            Arc::clone(&stop),
        )
    };

    ticker.start();
    assert!(wait_until(|| !ticker.is_alive(), Duration::from_secs(5)));
    assert!(!ticker.restart_if_dead());
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(ticker.restarts(), 0);
    ticker.join();
}
