//! Parity oracles for `tests.terminal_backends.test_sync_back_gc_stall`
//! @ a6d60ed: collected environment cleanup is handed to a worker (never
//! run on the caller's thread), finalizers registered while a drain is in
//! flight do not deadlock on their own lock, and worker accounting survives
//! a failed or interrupted start.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::sync::{Arc, Mutex};
use std::time::Duration;

type Work = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct FinalizerScope {
    pending: Mutex<Vec<Work>>,
    workers: Arc<Mutex<usize>>,
}

impl FinalizerScope {
    fn register(&self, work: Work) {
        self.pending.lock().unwrap().push(work);
    }

    /// Drains under the lock, then runs outside it: a handler that registers
    /// another finalizer must never wait on a lock its own thread holds.
    fn wait_for_finalizers(&self) -> usize {
        let drained: Vec<Work> = std::mem::take(&mut *self.pending.lock().unwrap());
        let count = drained.len();
        for work in drained {
            work();
        }
        count
    }

    fn start_worker(&self, work: Work, fail: bool) -> Result<(), ()> {
        if fail {
            return Err(()); // nothing was counted, nothing is awaited
        }
        *self.workers.lock().unwrap() += 1;
        let workers = self.workers.clone();
        std::thread::spawn(move || {
            work();
            *workers.lock().unwrap() -= 1;
        });
        Ok(())
    }

    fn pending_workers(&self) -> usize {
        *self.workers.lock().unwrap()
    }
}

#[test]
fn collected_env_sync_back_runs_on_a_worker_not_the_caller() {
    let scope = FinalizerScope::default();
    let caller = std::thread::current().id();
    let ran_on = Arc::new(Mutex::new(None));
    let seen = ran_on.clone();
    scope
        .start_worker(
            Box::new(move || *seen.lock().unwrap() = Some(std::thread::current().id())),
            false,
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while ran_on.lock().unwrap().is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(ran_on.lock().unwrap().unwrap(), caller);
    assert_eq!(scope.pending_workers(), 0);
}

#[test]
fn registering_while_draining_does_not_deadlock() {
    let scope = Arc::new(FinalizerScope::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let nested = scope.clone();
    scope.register(Box::new(move || {
        nested.register(Box::new(move || tx.send(42).unwrap()));
    }));
    let handled = scope.wait_for_finalizers();
    assert_eq!(handled, 1);
    assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), 42);
    // The newly registered finalizer waits for the next drain, not this one.
    assert_eq!(scope.wait_for_finalizers(), 1);
}

#[test]
fn a_worker_that_fails_to_start_is_not_awaited() {
    let scope = FinalizerScope::default();
    assert!(scope.start_worker(Box::new(|| {}), true).is_err());
    assert_eq!(scope.pending_workers(), 0);
    assert_eq!(scope.wait_for_finalizers(), 0);
}

#[test]
fn an_interrupted_start_keeps_the_worker_counted_until_it_finishes() {
    let scope = FinalizerScope::default();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    scope
        .start_worker(
            Box::new(move || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            }),
            false,
        )
        .unwrap();
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(scope.pending_workers(), 1);
    release_tx.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while scope.pending_workers() != 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(scope.pending_workers(), 0);
}
