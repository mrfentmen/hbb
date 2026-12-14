//! Socket Mode lifecycle: watchdog cancellation and drain-time inbound stop.
//!
//! PARITY: `plugins/platforms/slack/adapter_socket_lifecycle.py` @ a6d60ed
//! (whole module). Upstream methods are async; this crate has no async
//! runtime, so the two awaited operations are seams owned by the adapter:
//! [`WatchdogTask::join`] stands for `await watchdog_task`, and
//! [`SocketModeHandler::stop_socket_mode_handler`] stands for the adapter's
//! `_stop_socket_mode_handler`. The ported behavior is the ordering: fence
//! `_running` first, cancel and await the watchdog, then take the reconnect
//! lock and close inbound. Web API (egress) clients are never touched.
//!
//! Divergence: upstream debug-logs a non-cancellation watchdog failure and
//! returns nothing. With no logger dependency in this crate, the debug line
//! is returned to the caller instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Debug line upstream emits when awaiting the watchdog raises.
pub const WATCHDOG_STOP_FAILURE: &str = "[Slack] Watchdog task raised during stop_inbound";

/// Handle for the watchdog task (`asyncio.Task` upstream).
pub trait WatchdogTask {
    fn is_done(&self) -> bool;
    fn cancel(&self);
    /// Await the cancelled task. Cancellation is `Ok(())`, matching the
    /// swallowed `asyncio.CancelledError`.
    fn join(self) -> Result<(), String>;
}

/// Inbound Socket Mode handler. Implementations cancel the client's retry
/// tasks before closing the handler, swallow close errors as upstream does,
/// and leave Web API clients open.
pub trait SocketModeHandler {
    fn stop_socket_mode_handler(&mut self);
}

/// Shared state of the Socket Mode lifecycle.
pub struct SocketLifecycle<W, H> {
    /// `_running`: false fences the watchdog and reconnect callbacks.
    pub running: Arc<AtomicBool>,
    /// `_socket_watchdog_task`: cleared before cancellation is awaited.
    pub watchdog_task: Mutex<Option<W>>,
    /// `_socket_reconnect_lock`: shared with the reconnect path so a restart
    /// already past its running check finishes before inbound closes.
    pub reconnect_lock: Arc<Mutex<()>>,
    handler: Mutex<H>,
}

impl<W, H> SocketLifecycle<W, H>
where
    W: WatchdogTask,
    H: SocketModeHandler,
{
    /// Build a fenced lifecycle around the inbound handler.
    pub fn new(handler: H) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            watchdog_task: Mutex::new(None),
            reconnect_lock: Arc::new(Mutex::new(())),
            handler: Mutex::new(handler),
        }
    }

    /// Cancel and await the watchdog task (if any). A task already done is
    /// dropped without cancellation; other await errors become the debug line.
    pub fn cancel_socket_watchdog(&self, failure_msg: &str) -> Option<String> {
        let task = self.watchdog_task.lock().expect("watchdog slot").take()?;
        if task.is_done() {
            return None;
        }
        task.cancel();
        task.join().err().map(|error| format!("{failure_msg}: {error}"))
    }

    /// Gateway drain: fence inbound, retire the watchdog, then close Socket
    /// Mode under the reconnect lock.
    pub fn stop_inbound(&self) -> Option<String> {
        self.running.store(false, Ordering::SeqCst);
        let debug_line = self.cancel_socket_watchdog(WATCHDOG_STOP_FAILURE);
        let _reconnect = self.reconnect_lock.lock().expect("reconnect lock");
        self.handler.lock().expect("handler slot").stop_socket_mode_handler();
        debug_line
    }
}
