//! Parity tests for `cron/scheduler_detached_worker.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cleanup_timeout.py`
//! (`test_detached_worker_teardown_waits_for_future`),
//! `tests/cron/test_restart_safe_worker.py`
//! (`test_terminal_early_return_reaps_a_real_worker_process`).
//! Executable check deferred to CI (RULES §0.1).

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hermes_cron::scheduler_detached_worker::{
    close_late_session_db_result, defer_teardown_to_running_worker,
    reap_terminal_worker_in_background, DoneCallback, DoneFuture, StoreHandle, TeardownContext,
};

type Log = Arc<Mutex<Vec<String>>>;

struct FakeFuture {
    done: Cell<bool>,
    callbacks: RefCell<Vec<DoneCallback>>,
}

impl FakeFuture {
    fn running() -> Self {
        Self {
            done: Cell::new(false),
            callbacks: RefCell::new(Vec::new()),
        }
    }

    fn finished() -> Self {
        let future = Self::running();
        future.done.set(true);
        future
    }

    fn complete(&self) {
        self.done.set(true);
        let callbacks = std::mem::take(&mut *self.callbacks.borrow_mut());
        for callback in callbacks {
            callback();
        }
    }

    fn complete_with_panic(&self) {
        self.done.set(true);
        let callbacks = std::mem::take(&mut *self.callbacks.borrow_mut());
        for callback in callbacks {
            let _ = catch_unwind(AssertUnwindSafe(|| callback()));
        }
    }
}

impl DoneFuture for FakeFuture {
    fn is_done(&self) -> bool {
        self.done.get()
    }

    fn add_done_callback(&self, callback: DoneCallback) {
        self.callbacks.borrow_mut().push(callback);
    }
}

struct InlineFuture;

impl DoneFuture for InlineFuture {
    fn is_done(&self) -> bool {
        false
    }

    fn add_done_callback(&self, callback: DoneCallback) {
        callback();
    }
}

fn context() -> TeardownContext {
    TeardownContext {
        job_id: "detached-worker".to_owned(),
        job_name: "detached worker".to_owned(),
        cron_session_id: "cron_detached-worker".to_owned(),
        workdir: None,
    }
}

fn callbacks(
    log: &Log,
) -> (
    impl Fn(&TeardownContext) + Send + 'static,
    impl Fn(&str) + Send + 'static,
) {
    let finalize_log = Arc::clone(log);
    let teardown_log = Arc::clone(log);
    (
        move |ctx: &TeardownContext| {
            finalize_log.lock().unwrap().push(format!(
                "finalize:{}:{}:{}:{}",
                ctx.job_id,
                ctx.job_name,
                ctx.cron_session_id,
                ctx.workdir.as_deref().unwrap_or("-")
            ));
        },
        move |job_id: &str| {
            teardown_log
                .lock()
                .unwrap()
                .push(format!("teardown:{job_id}"));
        },
    )
}

#[test]
fn teardown_is_deferred_until_the_future_completes() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let future = FakeFuture::running();
    let (finalize, teardown) = callbacks(&log);

    assert!(defer_teardown_to_running_worker(
        Some(&future),
        true,
        context(),
        finalize,
        teardown
    ));
    assert!(log.lock().unwrap().is_empty());

    future.complete();
    assert_eq!(
        log.lock().unwrap().clone(),
        vec![
            "finalize:detached-worker:detached worker:cron_detached-worker:-".to_owned(),
            "teardown:detached-worker".to_owned(),
        ]
    );
}

#[test]
fn absent_or_done_future_returns_false_without_registering() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let (finalize, teardown) = callbacks(&log);
    assert!(!defer_teardown_to_running_worker(
        None,
        true,
        context(),
        finalize,
        teardown
    ));
    assert!(log.lock().unwrap().is_empty());

    let future = FakeFuture::finished();
    let (finalize, teardown) = callbacks(&log);
    assert!(!defer_teardown_to_running_worker(
        Some(&future),
        true,
        context(),
        finalize,
        teardown
    ));
    assert_eq!(future.callbacks.borrow().len(), 0);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn no_session_db_skips_finalize_but_still_tears_down() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let future = FakeFuture::running();
    let (finalize, teardown) = callbacks(&log);

    assert!(defer_teardown_to_running_worker(
        Some(&future),
        false,
        context(),
        finalize,
        teardown
    ));
    future.complete();

    let entries = log.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0], "teardown:detached-worker");
}

#[test]
fn inline_completion_runs_the_callback_exactly_once() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let (finalize, teardown) = callbacks(&log);

    assert!(defer_teardown_to_running_worker(
        Some(&InlineFuture),
        true,
        context(),
        finalize,
        teardown
    ));
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn teardown_runs_even_when_finalize_unwinds() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let teardown_log = Arc::clone(&log);
    let future = FakeFuture::running();
    let finalize = |_ctx: &TeardownContext| {
        panic!("finalize failed");
    };
    let teardown = move |job_id: &str| {
        teardown_log
            .lock()
            .unwrap()
            .push(format!("teardown:{job_id}"));
    };

    assert!(defer_teardown_to_running_worker(
        Some(&future),
        true,
        context(),
        finalize,
        teardown
    ));
    future.complete_with_panic();
    assert_eq!(
        log.lock().unwrap().clone(),
        vec!["teardown:detached-worker".to_owned()]
    );
}

struct CountingHandle {
    closed: Arc<AtomicBool>,
    fail: bool,
}

impl StoreHandle for CountingHandle {
    fn close(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.closed.store(true, Ordering::SeqCst);
        if self.fail {
            Err(std::io::Error::other("close failed").into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn late_handle_is_closed_and_errors_are_swallowed() {
    let closed = Arc::new(AtomicBool::new(false));
    let handle = CountingHandle {
        closed: Arc::clone(&closed),
        fail: true,
    };
    close_late_session_db_result(Ok::<_, ()>(Some(handle)));
    assert!(closed.load(Ordering::SeqCst));

    // No handle (or a failed future) must be a no-op, not a panic.
    close_late_session_db_result(Ok::<Option<CountingHandle>, ()>(None));
    close_late_session_db_result(Err::<Option<CountingHandle>, ()>(()));
}

#[test]
fn reaper_thread_is_named_and_waits_for_the_worker() {
    let waited = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&waited);
    let handle = reap_terminal_worker_in_background("4242", move || {
        flag.store(true, Ordering::SeqCst);
    })
    .unwrap();
    assert_eq!(handle.thread().name(), Some("cron-worker-reap-4242"));
    handle.join().unwrap();
    assert!(waited.load(Ordering::SeqCst));
}
