//! Async/sync bridging helpers.
//!
//! PARITY: `agent/async_utils.py` @ a6d60ed (whole module, lines 1-50).
//!
//! `asyncio.run_coroutine_threadsafe` can raise (`RuntimeError` — loop closed
//! during a shutdown race); the coroutine is then never awaited or closed,
//! which leaks its frame with a "coroutine was never awaited"
//! `RuntimeWarning`. The helpers here drop the task on scheduling failure.
//! `future.result()` failures are deliberately NOT handled: once the loop
//! accepts the task its lifecycle belongs to the loop.
//!
//! TRANSLATION NOTE: this crate has no async runtime, so a "coroutine" is a
//! `FnOnce() -> T + Send` closure and "closing" it is dropping it without
//! running — silent by construction, there is no un-awaited warning to
//! suppress. The loop is the [`ScheduleLoop`] seam; [`ThreadLoop`] runs each
//! task on its own std thread. Python's `logger` argument has no analog: the
//! global `log` crate records the failure; `log_message` and the level are
//! preserved. The returned [`ScheduledHandle`] keeps Python's caller control:
//! `result(timeout)` mirrors `Future.result(timeout=...)` and dropping the
//! handle is fire-and-forget; there is no done-callback registry — a caller
//! that needs one waits on its own thread.

use std::sync::mpsc;
use std::time::Duration;

/// PARITY: `log_message="Failed to schedule coroutine on loop"` default.
pub const DEFAULT_LOG_MESSAGE: &str = "Failed to schedule coroutine on loop";

/// Scheduling seam. PARITY: the `loop` argument of `safe_schedule_threadsafe`
/// (upstream lines 20-40) — what `asyncio.run_coroutine_threadsafe` is called
/// on.
///
/// A scheduler that rejects a task MUST drop it without running it: that drop
/// is the `coro.close()` on the scheduling-failure paths.
pub trait ScheduleLoop<T, F>
where
    F: FnOnce() -> T + Send,
{
    /// Accepted-task handle (Python: `concurrent.futures.Future`).
    type Handle;
    /// Submit `task` for execution elsewhere. The `Err` text mirrors `exc` in
    /// the `log_message: exc` log line; the rejected task must already be
    /// dropped (closed) by the time `Err` returns.
    fn submit(&self, task: F) -> Result<Self::Handle, String>;
}

/// Std-thread loop: each accepted task runs on its own thread and posts its
/// value back over a channel. PARITY: a running asyncio loop entered via
/// `run_coroutine_threadsafe`, waited on via `Future.result(timeout=...)`.
#[derive(Debug, Default)]
pub struct ThreadLoop;

impl<T, F> ScheduleLoop<T, F> for ThreadLoop
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    type Handle = ScheduledHandle<T>;

    fn submit(&self, task: F) -> Result<Self::Handle, String> {
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new().spawn(move || {
            let _ = tx.send(task());
        }) {
            Ok(join) => Ok(ScheduledHandle {
                receiver: rx,
                join: Some(join),
            }),
            // `task` (and `tx`) drop here without running: the close path.
            Err(exc) => Err(exc.to_string()),
        }
    }
}

/// Caller-owned accepted task. PARITY: the `Future` from
/// `asyncio.run_coroutine_threadsafe` — dropping it is fire-and-forget (the
/// worker keeps running or stays parked on its own, like a detached future).
pub struct ScheduledHandle<T> {
    receiver: mpsc::Receiver<T>,
    join: Option<std::thread::JoinHandle<()>>,
}

/// How [`ScheduledHandle::result`] can fail. PARITY: `Future.result(timeout)`
/// raising `TimeoutError`, or raising the task's own exception.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitError {
    /// Nothing arrived within the deadline. The worker stays detached — it
    /// runs or parks on its own (same shortcut as the dispatch timeout).
    Timeout,
    /// The worker died before posting a value (a panicking task). Python
    /// surfaces the task exception here instead; without an async executor
    /// the panic payload is reaped and dropped.
    Disconnected,
}

impl<T> ScheduledHandle<T> {
    /// Wait for the task value up to `timeout`. PARITY: `Future.result(timeout)`
    /// (upstream: LSP `run` waits on it; gateway housekeeping waits with
    /// `timeout=30`).
    pub fn result(mut self, timeout: Duration) -> Result<T, WaitError> {
        let outcome = match self.receiver.recv_timeout(timeout) {
            Ok(value) => Ok(value),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(WaitError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(WaitError::Disconnected),
        };
        // Reap a settled worker; a still-running one detaches (drop) — joining
        // here would block past the caller's deadline.
        if !matches!(outcome, Err(WaitError::Timeout)) {
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
        outcome
    }
}

/// Schedule `task` on `loop_` from a sync context, leak-safe.
///
/// PARITY: `safe_schedule_threadsafe` (upstream lines 20-40). Returns the
/// handle on success, or `None` when the loop is missing (`None` mirrors
/// `RuntimeError("loop is None")`) or scheduling raised; every failure path
/// closes the task and logs `log_message: exc` at `level` (upstream default:
/// `DEBUG`). Callers keep full control over the returned handle
/// (`result(timeout)`, fire-and-forget by drop).
pub fn safe_schedule_threadsafe<T, F, L>(
    task: F,
    loop_: Option<&L>,
    log_message: &str,
    level: log::Level,
) -> Option<L::Handle>
where
    F: FnOnce() -> T + Send,
    L: ScheduleLoop<T, F>,
{
    match loop_ {
        None => {
            // PARITY: `raise RuntimeError("loop is None")` → close + log + None.
            drop(task);
            log::log!(level, "{}: {}", log_message, "loop is None");
            None
        }
        Some(loop_) => match loop_.submit(task) {
            Ok(handle) => Some(handle),
            Err(exc) => {
                // The rejecting scheduler already dropped (closed) the task.
                log::log!(level, "{}: {}", log_message, exc);
                None
            }
        },
    }
}

/// Observe a detached task's settled outcome so nothing is ever "unretrieved",
/// then swallow it: cancellation and terminal errors alike, because the
/// task's owner already gave up on it.
///
/// PARITY: `consume_detached_task_result` (upstream lines 43-50) — the
/// `add_done_callback` that stops the loop logging "exception was never
/// retrieved". Rust has no unretrieved-exception log: taking ownership here
/// marks the outcome retrieved, and `drop` swallows `Ok`, `Err`, and
/// cancellation-shaped errors without raising.
pub fn consume_detached_task_result<T, E>(result: Result<T, E>) {
    drop(result);
}
