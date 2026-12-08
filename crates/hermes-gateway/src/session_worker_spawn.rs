//! Cancellation-safe handoff of a managed subprocess acquired off the owner loop.
//!
//! PARITY: `gateway/session_worker_spawn.py` @ a6d60ed — whole module (36 LOC).
//!
//! Upstream spawns `Popen` in `asyncio.to_thread`, shields the await, and
//! latches cancellation under a lock: a child published before cancellation
//! goes to the owner; otherwise whichever side wins the lock closes it. Here
//! the owner thread calls [`ProcessHandoff::acquire`] and cancellation comes
//! from any thread via [`ProcessHandoff::cancel`]. The spawn thread is never
//! cancelled, so a child created after cancellation is still closed.
//!
//! A spawn error reaches the owner unless cancellation consumed it, matching
//! upstream's exception path and its `add_done_callback` on the cancelled path.

use std::process::Child;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// A spawned child that can be closed when the owner never takes it.
///
/// PARITY: the `ManagedWorker(process).close()` calls in upstream lines 18/33.
pub trait Closeable: Send + 'static {
    /// Terminate and reap the child. The handoff moves the child, never clones
    /// it, so each child has exactly one closer.
    fn close(self);
}

impl Closeable for Child {
    fn close(mut self) {
        let _ = self.kill();
        let _ = self.wait();
    }
}

struct State<P, E> {
    cancelled: bool,
    acquired: bool,
    result: Option<Result<P, E>>,
}

/// Owns an in-flight spawn until the owner acquires it or cancellation closes
/// the child.
pub struct ProcessHandoff<P: Closeable, E> {
    state: Arc<Mutex<State<P, E>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

/// Start `spawn` on a worker thread.
///
/// PARITY: `acquire_process` lines 6-21 — `create` and
/// `asyncio.create_task(asyncio.to_thread(create))`.
pub fn acquire_process<P, E, F>(spawn: F) -> ProcessHandoff<P, E>
where
    P: Closeable,
    E: Send + 'static,
    F: FnOnce() -> Result<P, E> + Send + 'static,
{
    let state = Arc::new(Mutex::new(State {
        cancelled: false,
        acquired: false,
        result: None,
    }));
    let worker_state = Arc::clone(&state);
    let worker = thread::spawn(move || {
        let result = spawn();
        let mut state = worker_state.lock().unwrap();
        if state.cancelled {
            // Cancellation owns a late child and consumes a spawn error.
            if let Ok(process) = result {
                process.close();
            }
        } else {
            state.result = Some(result);
        }
    });
    ProcessHandoff {
        state,
        worker: Mutex::new(Some(worker)),
    }
}

impl<P: Closeable, E> ProcessHandoff<P, E> {
    /// Wait for the spawn thread and take the child unless cancellation won.
    ///
    /// PARITY: the shielded await and success branch (lines 22-26). Joining
    /// keeps a spawn error on the owner side instead of losing it.
    pub fn acquire(&self) -> Result<Option<P>, E> {
        let worker = self.worker.lock().unwrap().take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        let mut state = self.state.lock().unwrap();
        state.acquired = true;
        match state.result.take() {
            Some(Ok(process)) => Ok(Some(process)),
            Some(Err(error)) => Err(error),
            None => Ok(None),
        }
    }

    /// Latch cancellation, closing a published child here and leaving a late
    /// one to the spawn thread. Returns `false` once the owner has acquired.
    ///
    /// PARITY: the `CancelledError` branch (lines 27-36).
    pub fn cancel(&self) -> bool {
        let result = {
            let mut state = self.state.lock().unwrap();
            if state.acquired {
                return false;
            }
            state.cancelled = true;
            state.result.take()
        };
        if let Some(Ok(process)) = result {
            process.close();
        }
        true
    }
}

impl<P: Closeable, E> Drop for ProcessHandoff<P, E> {
    fn drop(&mut self) {
        // Abandoned handoff: latch cancellation so a running spawn closes its
        // child. Do not join — the spawn thread owns late cleanup.
        let _ = self.cancel();
    }
}
