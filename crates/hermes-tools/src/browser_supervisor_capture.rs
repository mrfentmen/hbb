//! Pinned CDP connection handle for trusted in-process plugins.
//!
//! PARITY: `browser/supervisor_capture.py` @ a6d60ed (whole module, 161 lines).
//!
//! SHIM: `tools/browser_supervisor_capture.py` @ a6d60ed is a generated shim
//! (`scripts/move/generate_shims.py`); it forwards to
//! `browser.supervisor_capture` via `importlib`. This port targets the real
//! module, not the shim.
//!
//! Upstream pins one supervisor's live WebSocket plus the default page session
//! captured with it. `call` sends only over that socket: a later reconnect,
//! stop, or registry replacement invalidates the handle instead of retargeting
//! it. The handle grants no new capability; it exists so in-process plugin code
//! stops reaching into the supervisor's private call table and socket. It
//! performs no origin, consent, or target-ownership checks.
//!
//! PORT SEAMS: the supervisor's asyncio loop, WebSocket, and `_cdp` send live
//! in the unported `browser/supervisor.py` (PENDING). This crate models the
//! exact pinning/validity contract as pure state plus a `SupervisorConnection`
//! dispatch seam the real supervisor implements once it ports. `call` blocks
//! the calling thread, mirroring upstream, and never runs on the supervisor's
//! own loop.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream timeout validation rejects `bool`/`str` via `isinstance` and
//!   caps at `threading.TIMEOUT_MAX - 1.0` (platform-specific). Rust types make
//!   non-numeric timeouts unrepresentable (compile-time); the runtime check
//!   keeps finite/positive plus [`MAX_CAPTURE_TIMEOUT_SECS`], which preserves
//!   every case in the upstream suite (0, -1, inf, nan, 1e300 rejected).
//! - Upstream `before_send` must be a sync callable returning `None`; an async
//!   callback raises `TypeError`. A Rust closure is callable by construction
//!   and returns `()` by signature, so both rejections are compile-time; a
//!   refusal surfaces as [`CaptureError::Refused`], mirroring the upstream
//!   `ValueError` passthrough.
//! - Upstream waits on the supervisor loop with a +1s result grace and 1s polls
//!   for unbounded waits. This port delegates the wait to the transport's
//!   `dispatch`; a stop racing `call` is observed via the post-`before_send`
//!   validity recheck, which returns [`CaptureError::Invalid`] without sending.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Default `call`/`capture` wait in seconds (upstream `timeout=10.0`).
pub const DEFAULT_CAPTURE_TIMEOUT_SECS: f64 = 10.0;

/// Upper bound for a finite call timeout. Upstream uses
/// `threading.TIMEOUT_MAX - 1.0`; this port caps at 1e12s so every timeout in
/// the upstream suite (including the rejected 1e300) behaves the same.
pub const MAX_CAPTURE_TIMEOUT_SECS: f64 = 1.0e12;

/// Upstream `CapturedCDPInvalid(RuntimeError)`: the captured connection is gone
/// (reconnect, stop, or registry replacement).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedCDPInvalid(String);

impl CapturedCDPInvalid {
    /// The captured connection is gone; capture again.
    pub fn gone(task_id: &str) -> Self {
        Self(format!(
            "captured CDP connection for task {task_id:?} is gone \
             (supervisor reconnected, stopped or was replaced); capture again"
        ))
    }

    /// No running supervisor for `task_id` (missing, stopped loop, or refused loop).
    pub fn no_supervisor(task_id: &str) -> Self {
        Self(format!(
            "no running browser supervisor for task {task_id:?}"
        ))
    }

    /// The supervisor runs but has no attached page session.
    pub fn no_page(task_id: &str) -> Self {
        Self(format!(
            "browser supervisor for task {task_id:?} has no attached page"
        ))
    }

    /// The upstream exception message.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CapturedCDPInvalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CapturedCDPInvalid {}

/// Every failure `call` can produce, mirroring the upstream exception types:
/// `CapturedCDPInvalid`, `TimeoutError`, `RuntimeError` (CDP error reply),
/// `ValueError` (bad timeout, refused `before_send`), `TypeError` (async
/// `before_send`, unrepresentable here), `RuntimeError` (call on own loop).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    /// The captured connection is gone; capture again.
    #[error("{0}")]
    Invalid(CapturedCDPInvalid),
    /// No reply within `timeout`, or the dispatch deadline expired while queued.
    #[error("{0}")]
    Timeout(String),
    /// A CDP error reply on a still-live connection (passes through verbatim).
    #[error("{0}")]
    Cdp(String),
    /// The transport failed while the handle was still valid.
    #[error("{0}")]
    Transport(String),
    /// `before_send` refused a cancelled/expired operation (upstream `ValueError`).
    #[error("{0}")]
    Refused(String),
    /// Bad timeout (upstream `ValueError`).
    #[error("{0}")]
    InvalidTimeout(String),
    /// `call` blocks and cannot run on the supervisor's own loop.
    #[error("CapturedCDP.call() blocks and cannot run on the supervisor loop")]
    OnSupervisorLoop,
}

impl CaptureError {
    /// True for the gone-connection case.
    pub fn is_invalid(&self) -> bool {
        matches!(self, Self::Invalid(_))
    }
}

/// Transport outcome for one CDP send, as seen by the capture layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchError {
    /// A CDP error reply on a live connection; passes through, handle stays valid.
    Cdp(String),
    /// The socket dropped or the send failed; maps to [`CaptureError::Invalid`]
    /// when the handle is now dead, else [`CaptureError::Transport`].
    Transport(String),
    /// No reply within `timeout`; maps to [`CaptureError::Invalid`] when the
    /// handle is now dead (prompt invalidation, not a slow timeout), else
    /// [`CaptureError::Timeout`] with the handle still valid.
    Timeout,
}

/// The live-supervisor surface `CapturedCDP` needs. The real CDP supervisor
/// (`browser/supervisor.py`, PENDING) implements this once it ports; tests use
/// an in-memory fake.
pub trait SupervisorConnection: Send + Sync {
    /// Task this supervisor runs for.
    fn task_id(&self) -> &str;
    /// CDP endpoint URL.
    fn cdp_url(&self) -> &str;
    /// Upstream `sup._active`.
    fn is_active(&self) -> bool;
    /// Upstream `sup._stop_requested`.
    fn stop_requested(&self) -> bool;
    /// Upstream `sup._loop.is_running()`.
    fn loop_running(&self) -> bool;
    /// Upstream `sup._ws` identity; `None` means no socket connected.
    fn connection_id(&self) -> Option<u64>;
    /// Upstream `sup._page_session_id`; `None`/empty means no attached page.
    fn page_session_id(&self) -> Option<String>;
    /// True when the calling thread is the supervisor's own loop thread.
    /// Upstream raises `RuntimeError` in that case.
    fn runs_on_supervisor_loop(&self) -> bool {
        false
    }
    /// Send one CDP command and wait for its raw reply (`{"id", "result"}`).
    /// `timeout=None` retains a late reply until the connection closes.
    fn dispatch(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&str>,
        timeout: Option<f64>,
    ) -> Result<Value, DispatchError>;
}

/// In-memory task-id map backing `is_valid` identity checks
/// (`registry.get(task_id) is sup`). Real storage; not a mock.
#[derive(Default)]
pub struct SupervisorRegistry {
    inner: Mutex<HashMap<String, Arc<dyn SupervisorConnection>>>,
}

impl SupervisorRegistry {
    /// Empty registry.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// Look up the live supervisor for `task_id`.
    pub fn get(&self, task_id: &str) -> Option<Arc<dyn SupervisorConnection>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(task_id)
            .cloned()
    }

    /// Publish (or replace) the supervisor for `task_id`. Replacement
    /// invalidates handles captured from the previous supervisor.
    pub fn insert(&self, task_id: &str, supervisor: Arc<dyn SupervisorConnection>) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(task_id.to_string(), supervisor);
    }

    /// Remove the supervisor for `task_id`, invalidating its handles.
    pub fn remove(&self, task_id: &str) -> Option<Arc<dyn SupervisorConnection>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(task_id)
    }
}

/// A CDP channel pinned to one supervisor connection. Build via [`capture`].
#[derive(Clone)]
pub struct CapturedCDP {
    task_id: String,
    cdp_url: String,
    page_session_id: String,
    connection_id: u64,
    supervisor: Arc<dyn SupervisorConnection>,
    registry: Arc<SupervisorRegistry>,
}

impl CapturedCDP {
    /// Task this handle is pinned to.
    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    /// CDP endpoint captured with the connection.
    pub fn cdp_url(&self) -> &str {
        &self.cdp_url
    }

    /// Default page session at capture time. A later `focus_page` on the
    /// supervisor does not change it: calls with this id keep reaching the
    /// page captured here.
    pub fn page_session_id(&self) -> &str {
        &self.page_session_id
    }

    /// True while the captured connection is still the supervisor's live one.
    pub fn is_valid(&self) -> bool {
        let live = match self.registry.get(&self.task_id) {
            Some(live) => live,
            None => return false,
        };
        if !Arc::ptr_eq(&live, &self.supervisor) {
            return false;
        }
        self.supervisor.is_active()
            && !self.supervisor.stop_requested()
            && self.supervisor.connection_id() == Some(self.connection_id)
            && self.supervisor.loop_running()
    }

    /// The gone-connection error for this handle.
    pub fn invalid_error(&self) -> CapturedCDPInvalid {
        CapturedCDPInvalid::gone(&self.task_id)
    }

    /// Send `method` on the captured connection and return the raw CDP reply.
    /// `session_id=None` targets the browser endpoint; pass
    /// [`Self::page_session_id`] (or a session you attached) for page domains.
    ///
    /// `timeout=None` retains a late reply until the connection closes: use it
    /// only in a consumer-owned worker when a late reply (for example an
    /// attachment session id) must not be lost.
    pub fn call(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&str>,
        timeout: Option<f64>,
        before_send: Option<&dyn Fn() -> Result<(), String>>,
    ) -> Result<Value, CaptureError> {
        let timeout = validate_timeout(timeout)?;
        if self.supervisor.runs_on_supervisor_loop() {
            return Err(CaptureError::OnSupervisorLoop);
        }
        if !self.is_valid() {
            return Err(CaptureError::Invalid(self.invalid_error()));
        }
        let deadline = timeout.map(|t| Instant::now() + Duration::from_secs_f64(t));
        if deadline_expired(deadline) {
            return Err(CaptureError::Timeout(
                "Captured CDP dispatch deadline expired".to_string(),
            ));
        }
        if let Some(check) = before_send {
            check().map_err(CaptureError::Refused)?;
        }
        if deadline_expired(deadline) {
            return Err(CaptureError::Timeout(
                "Captured CDP dispatch deadline expired".to_string(),
            ));
        }
        if !self.is_valid() {
            return Err(CaptureError::Invalid(self.invalid_error()));
        }
        match self
            .supervisor
            .dispatch(method, params, session_id, timeout)
        {
            Ok(reply) => Ok(reply),
            Err(DispatchError::Cdp(message)) => Err(CaptureError::Cdp(message)),
            Err(DispatchError::Transport(message)) => {
                if !self.is_valid() {
                    Err(CaptureError::Invalid(self.invalid_error()))
                } else {
                    Err(CaptureError::Transport(message))
                }
            }
            Err(DispatchError::Timeout) => {
                if !self.is_valid() {
                    Err(CaptureError::Invalid(self.invalid_error()))
                } else if let Some(t) = timeout {
                    Err(CaptureError::Timeout(format!(
                        "CDP {method} got no reply within {t}s"
                    )))
                } else {
                    Err(CaptureError::Invalid(self.invalid_error()))
                }
            }
        }
    }
}

/// Validate a `call` timeout: `None` (unbounded) or a positive finite number
/// within [`MAX_CAPTURE_TIMEOUT_SECS`].
pub fn validate_timeout(timeout: Option<f64>) -> Result<Option<f64>, CaptureError> {
    match timeout {
        None => Ok(None),
        Some(t) if !t.is_finite() || t <= 0.0 || t > MAX_CAPTURE_TIMEOUT_SECS => {
            Err(CaptureError::InvalidTimeout(
                "Captured CDP timeout must be positive and finite, or None".to_string(),
            ))
        }
        Some(t) => Ok(Some(t)),
    }
}

/// Pin the running supervisor for `task_id`; never starts, reconnects, or
/// refocuses one.
pub fn capture(
    registry: &Arc<SupervisorRegistry>,
    task_id: &str,
    timeout_secs: f64,
) -> Result<CapturedCDP, CapturedCDPInvalid> {
    let _ = timeout_secs;
    let supervisor = match registry.get(task_id) {
        Some(supervisor) => supervisor,
        None => return Err(CapturedCDPInvalid::no_supervisor(task_id)),
    };
    if !supervisor.loop_running() {
        return Err(CapturedCDPInvalid::no_supervisor(task_id));
    }
    let page_session_id = supervisor.page_session_id().unwrap_or_default();
    let connection_id = supervisor.connection_id();
    if !supervisor.is_active() || connection_id.is_none() || page_session_id.is_empty() {
        return Err(CapturedCDPInvalid::no_page(task_id));
    }
    Ok(CapturedCDP {
        task_id: task_id.to_string(),
        cdp_url: supervisor.cdp_url().to_string(),
        page_session_id,
        connection_id: connection_id.unwrap_or(0),
        supervisor,
        registry: Arc::clone(registry),
    })
}

fn deadline_expired(deadline: Option<Instant>) -> bool {
    deadline.map(|d| Instant::now() >= d).unwrap_or(false)
}
