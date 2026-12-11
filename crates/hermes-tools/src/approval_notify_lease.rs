//! Dispatch-owned approval notification leases for background children.
//!
//! PARITY: `approval/notify_lease.py` @ a6d60ed (110 LOC, the module the
//! generated `tools/approval_notify_lease.py` shim forwards to).
//!
//! A background child takes a lease at dispatch. Its prompts go through the
//! transport published for the chat, before and after the parent turn ends:
//! ending the parent must not withdraw or strand the child's approval. A
//! surface that published no transport keeps the session notifier while one
//! is registered and fails closed once none is, instead of parking a prompt
//! nobody can answer.
//!
//! SEAMS (documented divergences):
//!  * Upstream state lives in `approval.gate` (`_lock`, `_gateway_notify_cbs`,
//!    `_gateway_queues`). This module owns the matching maps until the gate
//!    port owns them; every mutation is under one mutex, as upstream is under
//!    `_lock`. Callbacks run after the guard is dropped, as upstream does.
//!  * Upstream `threading.Event` wakeups become a `signaled` flag read by the
//!    waiting loop (owned by the gate port).
//!  * `stranded_denial` omits `user_summary`: upstream builds it from the
//!    i18n `t()` plus approval-timeout layer, which is not in this crate. The
//!    fail-closed fields (`approved`, `message`, `pattern_key`, `description`,
//!    `outcome`, `user_consent`) are exact.
//!  * Upstream `ContextVar` becomes a thread-local stack. `run` restores the
//!    previous lease on exit, including on panic, as upstream's `finally` does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use serde_json::{json, Value};
use thiserror::Error;

/// Upstream `cb(approval_data: dict) -> None`. A callback error propagates to
/// the caller of [`NotifyLease::notify`], as a Python exception would.
pub type NotifyFn = Arc<dyn Fn(&Value) -> Result<(), NotifyError> + Send + Sync>;

#[derive(Debug, Error)]
pub enum NotifyError {
    #[error("Approval notification unavailable: background task ended or transport missing")]
    Unavailable,
    #[error("{0}")]
    Delivery(String),
}

/// The gateway turn's notifier, with the optional `background_notify`
/// attribute that [`acquire`] reads (upstream lines 69, 21).
#[derive(Clone)]
pub struct GatewayNotify {
    pub notify: NotifyFn,
    pub background_notify: Option<NotifyFn>,
}

struct LeaseInner {
    session_key: String,
    callback: Mutex<Option<NotifyFn>>,
    active: AtomicBool,
}

struct QueueEntry {
    request_id: String,
    owner: Option<Weak<LeaseInner>>,
    cancelled: Mutex<Option<String>>,
    signaled: AtomicBool,
}

/// A queued approval the gate's waiter holds. Cancellation stays observable
/// after [`NotifyLease::release`] removes the entry from the queue, matching
/// upstream where the waiter keeps its own reference to the entry.
#[derive(Clone)]
pub struct PendingApproval(Arc<QueueEntry>);

impl PendingApproval {
    pub fn request_id(&self) -> &str {
        &self.0.request_id
    }

    pub fn cancelled(&self) -> Option<String> {
        self.0
            .cancelled
            .lock()
            .expect("cancelled lock poisoned")
            .clone()
    }

    pub fn is_signaled(&self) -> bool {
        self.0.signaled.load(Ordering::Acquire)
    }
}

#[derive(Default)]
struct Registry {
    notifiers: HashMap<String, GatewayNotify>,
    queues: HashMap<String, Vec<Arc<QueueEntry>>>,
    leases: Vec<Weak<LeaseInner>>,
}

static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();

fn registry() -> &'static Mutex<Registry> {
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<LeaseInner>>> = const { RefCell::new(None) };
}

/// PARITY: `NotifyLease` (upstream lines 17-62). Cloneable handle; clones
/// share the same lease state and identity.
#[derive(Clone)]
pub struct NotifyLease {
    inner: Arc<LeaseInner>,
}

impl NotifyLease {
    pub fn session_key(&self) -> &str {
        &self.inner.session_key
    }

    pub fn is_active(&self) -> bool {
        self.inner.active.load(Ordering::Acquire)
    }

    pub fn has_callback(&self) -> bool {
        self.inner
            .callback
            .lock()
            .expect("callback lock poisoned")
            .is_some()
    }

    /// True when this lease is the one installed by [`run`] on this thread.
    pub fn is_current(&self) -> bool {
        CURRENT.with(|slot| {
            slot.borrow()
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &self.inner))
        })
    }

    /// PARITY: `_target_locked` (upstream lines 23-33). The lease's own
    /// transport wins over the session notifier; both require an active lease.
    /// Caller holds the registry lock.
    fn target_locked(&self, reg: &Registry) -> Option<NotifyFn> {
        if !self.is_active() {
            return None;
        }
        if let Some(cb) = self
            .inner
            .callback
            .lock()
            .expect("callback lock poisoned")
            .clone()
        {
            return Some(cb);
        }
        reg.notifiers
            .get(&self.inner.session_key)
            .map(|notify| notify.notify.clone())
    }

    /// PARITY: `deliverable` (upstream lines 35-39). False only while the
    /// lease is live and nothing could show its prompt.
    pub fn deliverable(&self) -> bool {
        let reg = registry().lock().expect("registry lock poisoned");
        !self.is_active() || self.target_locked(&reg).is_some()
    }

    /// PARITY: `notify` (upstream lines 41-47). No target fails closed with
    /// the exact upstream error text instead of parking an approval.
    pub fn notify(&self, data: &Value) -> Result<(), NotifyError> {
        let target = {
            let reg = registry().lock().expect("registry lock poisoned");
            self.target_locked(&reg)
        };
        match target {
            Some(target) => target(data),
            None => Err(NotifyError::Unavailable),
        }
    }

    /// PARITY: `release` (upstream lines 49-62). Idempotent. Cancels every
    /// queued approval owned by this lease with `"background task ended"`,
    /// wakes its waiter, and drops the queue when empty.
    pub fn release(&self) {
        let mut reg = registry().lock().expect("registry lock poisoned");
        self.inner.active.store(false, Ordering::Release);
        *self.inner.callback.lock().expect("callback lock poisoned") = None;
        let weak = Arc::downgrade(&self.inner);
        reg.leases
            .retain(|entry| !entry.ptr_eq(&weak) && entry.upgrade().is_some());

        let now_empty = if let Some(queue) = reg.queues.get_mut(&self.inner.session_key) {
            let mut index = 0;
            while index < queue.len() {
                let owned = queue[index]
                    .owner
                    .as_ref()
                    .is_some_and(|owner| owner.ptr_eq(&weak));
                if owned {
                    let entry = queue.remove(index);
                    *entry.cancelled.lock().expect("cancelled lock poisoned") =
                        Some("background task ended".to_owned());
                    entry.signaled.store(true, Ordering::Release);
                } else {
                    index += 1;
                }
            }
            queue.is_empty()
        } else {
            false
        };
        if now_empty {
            reg.queues.remove(&self.inner.session_key);
        }
    }
}

/// PARITY: `register_gateway_notify` (upstream gate lines 127-132).
pub fn register_gateway_notify(session_key: impl Into<String>, notify: GatewayNotify) {
    registry()
        .lock()
        .expect("registry lock poisoned")
        .notifiers
        .insert(session_key.into(), notify);
}

/// PARITY: `unregister_gateway_notify` (upstream gate lines 134-146).
/// Withdraws foreground waits; a background child's wait stays answerable
/// while its lease still owns a transport.
pub fn unregister_gateway_notify(session_key: &str) {
    let mut reg = registry().lock().expect("registry lock poisoned");
    reg.notifiers.remove(session_key);
    let now_empty = if let Some(queue) = reg.queues.get_mut(session_key) {
        let mut index = 0;
        while index < queue.len() {
            let foreground = queue[index].owner.as_ref().is_none_or(|owner| {
                owner
                    .upgrade()
                    .is_none_or(|lease| !lease.has_callback())
            });
            if foreground {
                let entry = queue.remove(index);
                entry.signaled.store(true, Ordering::Release);
            } else {
                index += 1;
            }
        }
        queue.is_empty()
    } else {
        false
    };
    if now_empty {
        reg.queues.remove(session_key);
    }
}

/// PARITY: `acquire` (upstream lines 65-71). Only a transport built to
/// outlive its turn (`background_notify`) is kept; a turn-scoped callback is
/// not captured.
pub fn acquire(session_key: impl Into<String>) -> NotifyLease {
    let session_key = session_key.into();
    let mut reg = registry().lock().expect("registry lock poisoned");
    let callback = reg
        .notifiers
        .get(&session_key)
        .and_then(|notify| notify.background_notify.clone());
    let inner = Arc::new(LeaseInner {
        session_key,
        callback: Mutex::new(callback),
        active: AtomicBool::new(true),
    });
    reg.leases.push(Arc::downgrade(&inner));
    NotifyLease { inner }
}

/// PARITY: `revoke_session_locked` (upstream lines 74-81). Called by the
/// gate's `clear_session` under the gate lock, before waking pending waits.
pub fn revoke_session_locked(session_key: &str) {
    let mut reg = registry().lock().expect("registry lock poisoned");
    reg.leases.retain(|weak| match weak.upgrade() {
        Some(inner) if inner.session_key == session_key => {
            inner.active.store(false, Ordering::Release);
            *inner.callback.lock().expect("callback lock poisoned") = None;
            false
        }
        Some(_) => true,
        None => false,
    });
}

/// PARITY: `stranded_denial` (upstream lines 83-96). The fail-closed result
/// for a gateway background child whose dispatching turn ended with no
/// channel left to show its prompt, else `None`.
pub fn stranded_denial(
    session_key: &str,
    is_gateway: bool,
    noun: &str,
    pattern_key: &str,
    description: &str,
) -> Option<Value> {
    let Some(lease) = current(session_key) else {
        return None;
    };
    if !is_gateway || lease.deliverable() {
        return None;
    }
    let message = format!(
        concat!(
            "BLOCKED: no approval channel is available to ask the user — the gateway turn ",
            "that delivers approval prompts has ended, so this {} did not run ",
            "and no prompt can be answered from this context. Do NOT retry or rephrase; ",
            "run it from an interactive turn instead."
        ),
        noun
    );
    Some(json!({
        "approved": false,
        "message": message,
        "pattern_key": pattern_key,
        "description": description,
        "outcome": "notify_failed",
        "user_consent": false,
    }))
}

/// PARITY: `current` (upstream lines 99-101). A lease from another session is
/// invisible here.
pub fn current(session_key: &str) -> Option<NotifyLease> {
    CURRENT.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|lease| lease.session_key == session_key)
            .cloned()
            .map(|inner| NotifyLease { inner })
    })
}

struct CurrentGuard {
    previous: Option<Arc<LeaseInner>>,
    lease: NotifyLease,
}

impl Drop for CurrentGuard {
    fn drop(&mut self) {
        CURRENT.with(|slot| *slot.borrow_mut() = self.previous.take());
        self.lease.release();
    }
}

/// PARITY: `run` (upstream lines 104-110). Installs the lease for `f`, then
/// restores the previous one and releases the lease even if `f` panics.
pub fn run<T, F: FnOnce() -> T>(lease: &NotifyLease, f: F) -> T {
    let previous = CURRENT.with(|slot| slot.borrow_mut().replace(lease.inner.clone()));
    let _guard = CurrentGuard {
        previous,
        lease: lease.clone(),
    };
    f()
}

/// PARITY: the gate's queue insertion before a blocking wait. Exposed here
/// so the lease can cancel entries it owns; the wait loop stays in the gate.
pub fn enqueue_approval(
    session_key: impl Into<String>,
    request_id: impl Into<String>,
    owner: Option<&NotifyLease>,
) -> PendingApproval {
    let entry = Arc::new(QueueEntry {
        request_id: request_id.into(),
        owner: owner.map(|lease| Arc::downgrade(&lease.inner)),
        cancelled: Mutex::new(None),
        signaled: AtomicBool::new(false),
    });
    registry()
        .lock()
        .expect("registry lock poisoned")
        .queues
        .entry(session_key.into())
        .or_default()
        .push(entry.clone());
    PendingApproval(entry)
}

/// PARITY: `approval.list_gateway_approvals(session_key)` for the entries
/// this lease's registry holds.
pub fn pending_approvals(session_key: &str) -> Vec<PendingApproval> {
    registry()
        .lock()
        .expect("registry lock poisoned")
        .queues
        .get(session_key)
        .map(|queue| queue.iter().cloned().map(PendingApproval).collect())
        .unwrap_or_default()
}
