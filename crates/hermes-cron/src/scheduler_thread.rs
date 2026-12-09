//! Supervised ticker thread (`cron/scheduler_thread.py`).
//!
//! The ticker host polls [`SupervisedTickerThread::restart_if_dead`] once per
//! housekeeping cycle. A ticker that escaped with a panic is respawned; one
//! that returned normally (an external provider that arms remote one-shots
//! and returns) is left alone, and a stop request wins over any restart.
//!
//! Divergence: Python threads are daemons; Rust threads are terminated when
//! the process exits. The stop event is an `Arc<AtomicBool>` owned by the
//! shutdown path, not a `threading.Event`.

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

type TickerTarget = dyn Fn() + Send + Sync + 'static;

struct TickerState {
    handle: Option<JoinHandle<()>>,
}

/// `threading.Thread`-shaped handle whose `restart_if_dead` respawns a dead ticker.
pub struct SupervisedTickerThread {
    target: Arc<TickerTarget>,
    stop: Arc<AtomicBool>,
    name: String,
    crashed: Arc<AtomicBool>,
    restarts: Arc<AtomicUsize>,
    state: Mutex<TickerState>,
}

impl SupervisedTickerThread {
    /// Build the handle with the upstream default thread name. The ticker
    /// does not run until [`Self::start`].
    pub fn new<F>(target: F, stop: Arc<AtomicBool>) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        Self::with_name(target, stop, "cron-scheduler")
    }

    /// Build the handle with an explicit thread name.
    pub fn with_name<F>(target: F, stop: Arc<AtomicBool>, name: impl Into<String>) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        Self {
            target: Arc::new(target),
            stop,
            name: name.into(),
            crashed: Arc::new(AtomicBool::new(false)),
            restarts: Arc::new(AtomicUsize::new(0)),
            state: Mutex::new(TickerState { handle: None }),
        }
    }

    fn spawn(&self) -> JoinHandle<()> {
        self.crashed.store(false, Ordering::SeqCst);
        let target = Arc::clone(&self.target);
        let crashed = Arc::clone(&self.crashed);
        thread::Builder::new()
            .name(self.name.clone())
            .spawn(move || {
                if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(|| target())) {
                    crashed.store(true, Ordering::SeqCst);
                    panic::resume_unwind(payload);
                }
            })
            .unwrap_or_else(|e| panic!("failed to spawn cron ticker thread: {e}"))
    }

    /// Start the ticker once.
    pub fn start(&self) {
        let handle = self.spawn();
        self.state.lock().unwrap().handle = Some(handle);
    }

    pub fn is_alive(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .handle
            .as_ref()
            .is_some_and(|h| !h.is_finished())
    }

    /// Wait for the current ticker. A call after a finished run is a no-op.
    pub fn join(&self) {
        let handle = self.state.lock().unwrap().handle.take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    /// Number of respawns performed by [`Self::restart_if_dead`].
    pub fn restarts(&self) -> usize {
        self.restarts.load(Ordering::SeqCst)
    }

    /// Respawn a ticker that panicked without a stop request. True only when
    /// a new thread was started.
    pub fn restart_if_dead(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if self.stop.load(Ordering::SeqCst)
            || state.handle.as_ref().is_some_and(|h| !h.is_finished())
            || !self.crashed.load(Ordering::SeqCst)
        {
            return false;
        }
        let restarts = self.restarts.fetch_add(1, Ordering::SeqCst) + 1;
        let name = &self.name;
        log::error!(
            "Cron ticker thread '{name}' died without a stop request; restarting (restart #{restarts}). Scheduled jobs did not fire while it was down — check errors.log for the escaping exception."
        );
        state.handle = Some(self.spawn());
        true
    }
}
