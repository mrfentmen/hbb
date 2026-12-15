//! Running a turn's one-shot post-delivery callback.
//!
//! PARITY: `gateway/platforms/base_post_delivery.py` @ a6d60ed (whole
//! module — `turn_run_generation` and `run_post_delivery_callback`).
//!
//! Shared by the adapter task that delivered a messaging reply and the
//! session authority's drain, which settles every turn no adapter task
//! brackets. A slow or failing callback must never hold up the session.

use serde_json::Value;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// The run generation stamped on one turn's own event
/// (`_hermes_run_generation`), or None.
///
/// PARITY: `turn_run_generation` (upstream lines 12-18). `event` is the
/// event's JSON attribute bag; bool, float and string values are rejected
/// just like Python's `isinstance(x, int) and not isinstance(x, bool)`.
/// Values outside `i64` cannot be represented and yield None.
pub fn turn_run_generation(event: Option<&Value>) -> Option<i64> {
    let generation = event?.get("_hermes_run_generation")?;
    generation
        .as_i64()
        .or_else(|| generation.as_u64().and_then(|n| i64::try_from(n).ok()))
}

/// Run *callback* (a no-op when None): bounded, errors swallowed, so a stuck
/// or failing callback never holds up the session whose reply it follows.
///
/// PARITY: `run_post_delivery_callback` (upstream lines 21-28). Python's
/// awaitable result is a blocking callable here; the callback runs on a
/// worker and the caller waits with a hard deadline.
pub fn run_post_delivery_callback<F>(callback: Option<F>, timeout: Duration)
where
    F: FnOnce() + Send + 'static,
{
    let Some(callback) = callback else {
        return;
    };

    let (done_tx, done_rx) = mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        if catch_unwind(AssertUnwindSafe(callback)).is_err() {
            log::debug!("post-delivery callback panicked; ignored");
        }
        let _ = done_tx.send(());
    });

    match done_rx.recv_timeout(timeout) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            let _ = worker.join();
        }
        Err(RecvTimeoutError::Timeout) => {
            // shortcut: a blocked worker is detached, not cancelled; upgrade when the gateway runs on an async runtime that can abort the callback task.
            std::mem::forget(worker);
            log::debug!("post-delivery callback timed out after {timeout:?}");
        }
    }
}
