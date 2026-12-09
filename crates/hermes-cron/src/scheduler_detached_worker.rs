//! PARITY: `cron/scheduler_detached_worker.py` @ a6d60ed (69 LOC).
//!
//! A worker abandoned by `shutdown(wait=False)` still owns its teardown. A
//! late store open must be closed from the Future's result; a still-running
//! worker must finalize its session and tear down its agent exactly once; and
//! an external worker that exited before its waiter returned must still be
//! reaped. Upstream behavior tests: `tests/cron/test_cleanup_timeout.py`
//! (`test_detached_worker_teardown_waits_for_future`),
//! `tests/cron/test_restart_safe_worker.py`
//! (`test_terminal_early_return_reaps_a_real_worker_process`).
//!
//! Upstream imports process globals late-bound (`concurrent.futures.Future`,
//! `cron.scheduler._finalize_cron_session` / `_teardown_cron_agent`,
//! `subprocess.Popen`). This port takes those seams as arguments:
//! - [`DoneFuture`] is the `done()` / `add_done_callback()` contract the caller
//!   implements for its real worker Future.
//! - `finalize` / `teardown` are the real scheduler functions supplied by the
//!   caller; no stand-in is defined here.
//! - `reap_terminal_worker_in_background` takes the worker's pid and its real
//!   `wait` function.
//!
//! Divergences (RULES §2):
//! - Rust threads have no daemon flag. The reaper returns its `JoinHandle`;
//!   the caller decides to join or detach it. Upstream starts a daemon thread
//!   and returns nothing.
//! - `Thread.start()` failures raise in Python; `spawn` failures are returned
//!   as `std::io::Error` here.
//! - All exceptions are suppressed when closing a late handle; Rust's
//!   `Result::Err` from `close()` is ignored (a panic is not an exception).

use std::io;
use std::thread::JoinHandle;

/// `future.add_done_callback(cb)`: `FnOnce` because the callback consumes its
/// captured teardown context once.
pub type DoneCallback = Box<dyn FnOnce() + Send + 'static>;

/// The `concurrent.futures.Future` seam the scheduler uses.
pub trait DoneFuture {
    /// `future.done()`.
    fn is_done(&self) -> bool;
    /// `future.add_done_callback(cb)`. This may invoke `cb` inline when the
    /// worker finished between `done()` and registration.
    fn add_done_callback(&self, callback: DoneCallback);
}

/// The session store handle's `close()` seam.
pub trait StoreHandle {
    fn close(&mut self) -> Result<(), Box<dyn std::error::Error>>;
}

/// `_close_late_session_db_result` (upstream lines 18-30): close the handle a
/// late open eventually produced, swallowing `future.result()` and `close()`
/// errors.
pub fn close_late_session_db_result<E, H: StoreHandle>(result: Result<Option<H>, E>) {
    if let Ok(Some(mut handle)) = result {
        let _ = handle.close();
    }
}

/// Arguments upstream passes to `_finalize_cron_session` and
/// `_teardown_cron_agent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeardownContext {
    pub job_id: String,
    pub job_name: String,
    pub cron_session_id: String,
    pub workdir: Option<String>,
}

/// `Drop` is the `finally`: teardown runs even when finalization unwinds.
struct TeardownGuard<'a> {
    teardown: &'a (dyn Fn(&str) + Send + 'static),
    job_id: &'a str,
}

impl Drop for TeardownGuard<'_> {
    fn drop(&mut self) {
        (self.teardown)(self.job_id);
    }
}

/// `defer_teardown_to_running_worker` (upstream lines 32-52). `true` means the
/// Future's done-callback owns finalization and teardown; `false` means the
/// caller must do both now.
pub fn defer_teardown_to_running_worker(
    future: Option<&dyn DoneFuture>,
    has_session_db: bool,
    context: TeardownContext,
    finalize: impl Fn(&TeardownContext) + Send + 'static,
    teardown: impl Fn(&str) + Send + 'static,
) -> bool {
    let Some(future) = future.filter(|future| !future.is_done()) else {
        return false;
    };
    let callback = move || {
        let guard = TeardownGuard {
            teardown: &teardown,
            job_id: &context.job_id,
        };
        if has_session_db {
            finalize(&context);
        }
        drop(guard);
    };
    // Inline execution (the worker finished between `done()` and here) is
    // still exactly once: the callback is registered only on this path.
    future.add_done_callback(Box::new(callback));
    true
}

/// `reap_terminal_worker_in_background` (upstream lines 55-68): a short-lived
/// thread holds the single responsibility of waiting for a worker that exited
/// before its waiter returned, so it cannot linger as a zombie. `pid` is the
/// worker's pid, or `"?"` when unknown.
pub fn reap_terminal_worker_in_background(
    pid: &str,
    wait: impl FnOnce() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(format!("cron-worker-reap-{pid}"))
        .spawn(wait)
}
