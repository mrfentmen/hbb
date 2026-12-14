//! POSIX control workers, separated by callback dependency.
//!
//! PARITY: `gateway/control_dispatch.py` @ a6d60ed (whole module, 40 LOC).
//! Contract from `tests/gateway/test_control_socket_executor_lifetime.py`:
//! - a hosted producer synchronously calls back into this listener while its
//!   own work awaits session work, so it must not share the default pool;
//! - a burst of cron fires must not hold the workers that answer
//!   identify/session-ticket, so cron gets its own pool too;
//! - shutdown must not run queued mutations, but in-flight handlers keep
//!   their RPC deadlines and finish;
//! - scheduling is not authorization: the handler still validates the whole
//!   envelope and peer, so malformed bytes reach it unchanged.
//!
//! No async runtime lives in this crate. [`ControlRequestDispatcher::submit`]
//! is the `run_in_executor` future (returned immediately);
//! [`ControlRequestDispatcher::dispatch`] blocks on that handle. Callers drive
//! `submit` from their own reactor or connection thread.

use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

const CONTROL_PREFIX: &str = "gateway-control";
const HOSTED_PRODUCER_PREFIX: &str = "gateway-hosted-producer";
const CRON_FIRE_PREFIX: &str = "gateway-cron-fire";

/// Why a submitted handler produced no reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchError {
    /// Dispatcher closed before the queued handler could start.
    Closed,
    /// Handler panicked on its pool thread (Python: exception reaches awaiter).
    HandlerPanic,
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("control dispatcher closed"),
            Self::HandlerPanic => f.write_str("control handler panicked"),
        }
    }
}

impl std::error::Error for DispatchError {}

type Reply = Result<Vec<u8>, DispatchError>;

struct Job {
    run: Box<dyn FnOnce() + Send>,
    cancel: Sender<Reply>,
}

struct Pool {
    tx: Mutex<Option<Sender<Job>>>,
    closed: Arc<AtomicBool>,
}

impl Pool {
    fn new(prefix: &'static str, max_workers: usize) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let closed = Arc::new(AtomicBool::new(false));
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..max_workers.max(1) {
            let rx = Arc::clone(&rx);
            let closed = Arc::clone(&closed);
            std::thread::Builder::new()
                .name(format!("{prefix}_{i}"))
                .spawn(move || loop {
                    let job = {
                        let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.recv() {
                            Ok(job) => job,
                            Err(_) => break, // sender dropped: no more work
                        }
                    };
                    if closed.load(Ordering::Acquire) {
                        // shutdown(wait=False, cancel_futures=True): a job
                        // that had not started is replied to, never run.
                        let _ = job.cancel.send(Err(DispatchError::Closed));
                    } else {
                        (job.run)();
                    }
                })
                .expect("spawn control pool worker");
        }
        Self {
            tx: Mutex::new(Some(tx)),
            closed,
        }
    }

    fn submit<F>(
        &self,
        handler: F,
        raw: &[u8],
        peer: Option<&str>,
    ) -> Result<DispatchHandle, DispatchError>
    where
        F: FnOnce(Vec<u8>, Option<String>) -> Vec<u8> + Send + 'static,
    {
        let tx = self
            .tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(DispatchError::Closed)?;
        let (reply_tx, reply_rx) = mpsc::channel();
        let cancel = reply_tx.clone();
        let raw = raw.to_vec();
        let peer = peer.map(str::to_string);
        let run = move || {
            let outcome = catch_unwind(AssertUnwindSafe(|| handler(raw, peer)));
            let _ = reply_tx.send(outcome.map_err(|_| DispatchError::HandlerPanic));
        };
        tx.send(Job {
            run: Box::new(run),
            cancel,
        })
        .map_err(|_| DispatchError::Closed)?;
        Ok(DispatchHandle { rx: reply_rx })
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        // Dropping the sender ends the worker loops once the queue drains;
        // the closed flag makes every remaining job reply `Closed`.
        self.tx.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

/// The pool's reply, returned before the handler finishes (the upstream
/// `asyncio.Future`). `join` blocks for the result.
#[derive(Debug)]
pub struct DispatchHandle {
    rx: Receiver<Reply>,
}

impl DispatchHandle {
    pub fn join(self) -> Reply {
        self.rx.recv().unwrap_or(Err(DispatchError::Closed))
    }
}

/// Three independent pools, matching upstream's exhausting executors.
pub struct ControlRequestDispatcher {
    control: Pool,
    hosted_producer: Pool,
    cron_fire: Pool,
}

impl Default for ControlRequestDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlRequestDispatcher {
    pub fn new() -> Self {
        Self::with_max_workers(default_max_workers())
    }

    /// `max_workers` per pool — the shape upstream's lifetime test installs
    /// by replacing `ThreadPoolExecutor`, and the smallest unit that proves
    /// the pools are independent.
    pub fn with_max_workers(max_workers: usize) -> Self {
        Self {
            control: Pool::new(CONTROL_PREFIX, max_workers),
            hosted_producer: Pool::new(HOSTED_PRODUCER_PREFIX, max_workers),
            cron_fire: Pool::new(CRON_FIRE_PREFIX, max_workers),
        }
    }

    /// Parse only enough to choose a pool. A malformed, non-object, or
    /// non-string `verb` falls back to the default pool; the handler still
    /// receives the original bytes and peer.
    fn pool_for(&self, raw: &[u8]) -> &Pool {
        let verb = serde_json::from_slice::<serde_json::Value>(raw)
            .ok()
            .and_then(|request| request.get("verb")?.as_str().map(str::to_owned));
        match verb.as_deref() {
            Some("hosted-producer") => &self.hosted_producer,
            Some("cron-fire") => &self.cron_fire,
            _ => &self.control,
        }
    }

    /// Schedule the handler on the pool selected by `raw`. Never validates
    /// the envelope or peer — that stays in the handler (auth boundary).
    pub fn submit<F>(
        &self,
        handler: F,
        raw: &[u8],
        peer: Option<&str>,
    ) -> Result<DispatchHandle, DispatchError>
    where
        F: FnOnce(Vec<u8>, Option<String>) -> Vec<u8> + Send + 'static,
    {
        self.pool_for(raw).submit(handler, raw, peer)
    }

    /// Schedule then block for the handler's reply (the `await` form).
    pub fn dispatch<F>(
        &self,
        handler: F,
        raw: &[u8],
        peer: Option<&str>,
    ) -> Result<Vec<u8>, DispatchError>
    where
        F: FnOnce(Vec<u8>, Option<String>) -> Vec<u8> + Send + 'static,
    {
        self.submit(handler, raw, peer)?.join()
    }

    /// Cancel every queued job; in-flight handlers are left alone. A
    /// restarted listener must build a fresh dispatcher, not reuse this one.
    pub fn close(&self) {
        self.control.close();
        self.hosted_producer.close();
        self.cron_fire.close();
    }
}

/// `ThreadPoolExecutor()` default on Python 3.11:
/// `min(32, (os.cpu_count() or 1) + 4)`.
fn default_max_workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .saturating_add(4)
        .min(32)
}
