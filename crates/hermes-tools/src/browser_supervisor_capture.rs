//! Captured CDP connection handle for trusted in-process plugins.
//!
//! PARITY: `browser/supervisor_capture.py` @ a6d60ed (whole module, lines
//! 1-161). `SUPERVISOR_REGISTRY.capture(task_id)` pins one supervisor's
//! current connection and the default page session attached on it. `call()`
//! sends only over that socket. Once the supervisor reconnects, stops, or is
//! replaced in the registry, the handle is invalid and every call fails with
//! [`CaptureError::Invalid`]: it never retargets a newer connection.
//!
//! This grants no new capability. In-process plugin code can already reach
//! the supervisor; the handle exists so plugins stop writing its private
//! call table and socket. It performs no origin, consent, or
//! target-ownership checks.
//!
//! PORT SEAMS (each names the upstream object it stands in for):
//! - `CDPSupervisor._loop` / `._ws` / `._active` / `._stop_requested` /
//!   `._page_session_id` — the [`SupervisorConnection`] trait (identity +
//!   liveness + dispatch). The loop is modelled as two predicates
//!   (`is_loop_running`, `is_on_loop_thread`); the socket as an opaque
//!   `connection_id` (`None` = no socket, mirroring `._ws is None`).
//! - `CDPSupervisor._cdp` — [`SupervisorConnection::cdp_call`]. The Python
//!   `pending_calls` / `read_loop` / `asyncio.wait_for` machinery lives in
//!   the supervisor owner; this crate only maps its outcome the way
//!   `CapturedCDP._send` does (reply lost on a dead connection surfaces as
//!   invalidation, a CDP error on a live connection passes through).
//! - `_SupervisorRegistry` — the [`CaptureRegistry`] trait (`get` only; the
//!   `get_or_start` / `stop` lifecycle lives with the supervisor owner).
//! - `agent.async_utils.safe_schedule_threadsafe` returning `None` —
//!   [`DispatchError::Unavailable`], which `call()` maps to `Invalid`
//!   exactly like the upstream `fut is None` path.
//! - `threading.TIMEOUT_MAX` — [`MAX_CAPTURE_TIMEOUT_SECS`]. Rust has no
//!   boolean/integer timeout overloads, so the `isinstance(timeout, bool)`
//!   branch has no equivalent (the signature is `Option<f64>`); every other
//!   validation rule is ported 1:1.
//! - `asyncio.get_running_loop() is self._loop` —
//!   [`SupervisorConnection::is_on_loop_thread`]. A `true` answer fails the
//!   call with [`CaptureError::OnLoop`], the upstream `RuntimeError`.
//! - The Python `before_send` coroutine-return check (`TypeError when the
//!   callback returns non-None`) has no Rust equivalent: every Rust closure
//!   is synchronous, so `before_send` is `Fn() -> Result<(), String>` and a
//!   refusal is its `Err`. A refusal blocks dispatch exactly like an
//!   upstream raise.
//! - The Python `fut.result(timeout + 1.0)` grace and the unbounded
//!   `fut.result(1.0)` poll loop are executor details of the
//!   `run_coroutine_threadsafe` bridge. The synchronous `cdp_call` seam
//!   owns the wait; a closed loop surfaces as `Unavailable` (mapped to
//!   `Invalid`), so no polling loop is needed here.

use std::sync::Arc;
use std::time::{Duration, Instant};

/// PARITY: `call(..., timeout=10.0)` default (upstream line 85).
pub const DEFAULT_CAPTURE_TIMEOUT_SECS: f64 = 10.0;

/// PARITY: `threading.TIMEOUT_MAX - 1.0` bound for `call()` timeouts
/// (upstream lines 107-111). CPython's `_thread.TIMEOUT_MAX` is
/// `2**48 / 1000` seconds on 64-bit builds; the exact float is a stdlib
/// detail, so this port pins the same magnitude. Anything above it (notably
/// `1e300`) is rejected exactly like upstream.
pub const MAX_CAPTURE_TIMEOUT_SECS: f64 = 281_474_976_710.0;

/// Failure of a captured-CDP call, mirroring the upstream exception surface:
/// `CapturedCDPInvalid` → [`CaptureError::Invalid`], `TimeoutError` →
/// [`CaptureError::Timeout`], CDP error reply → [`CaptureError::Cdp`],
/// call-on-loop `RuntimeError` → [`CaptureError::OnLoop`], bad timeout
/// `ValueError` → [`CaptureError::InvalidTimeout`], `before_send` refusal
/// (raised upstream) → [`CaptureError::BeforeSend`].
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureError {
    /// The captured connection is gone (reconnect, stop, or registry
    /// replacement). Never retargets; capture again.
    Invalid(String),
    /// No reply arrived in `timeout` seconds, or the dispatch deadline
    /// expired while the call waited in the supervisor queue.
    Timeout(String),
    /// A CDP error reply on a still-live connection (passes through).
    Cdp(String),
    /// `call()` blocks and cannot run on the supervisor loop.
    OnLoop(String),
    /// Timeout failed validation (non-positive, non-finite, or over the max).
    InvalidTimeout(String),
    /// `before_send` refused the call (raised upstream).
    BeforeSend(String),
    /// Supervisor has no attached page (`capture` only).
    NoPage(String),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message)
            | Self::Timeout(message)
            | Self::Cdp(message)
            | Self::OnLoop(message)
            | Self::InvalidTimeout(message)
            | Self::BeforeSend(message)
            | Self::NoPage(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for CaptureError {}

/// Outcome of the supervisor dispatch behind `call()`.
///
/// `Timeout` / `ConnectionClosed` model replies lost to a dropped socket;
/// `Cdp` models a CDP error reply on a live connection; `Unavailable`
/// models `safe_schedule_threadsafe` returning `None` (loop closed before
/// the queued dispatch ran).
#[derive(Debug, Clone, PartialEq)]
pub enum DispatchError {
    Timeout(String),
    ConnectionClosed(String),
    Cdp(String),
    Unavailable(String),
}

/// The supervisor surface a captured handle pins.
///
/// Implementations must be thread-safe: every getter is read from the
/// calling thread while the supervisor loop mutates the live state.
pub trait SupervisorConnection: Send + Sync {
    fn task_id(&self) -> &str;
    fn cdp_url(&self) -> &str;
    /// Current default page session (`None` mirrors `._page_session_id`
    /// being falsy: no attached page).
    fn current_page_session(&self) -> Option<String>;
    fn is_active(&self) -> bool;
    fn is_stop_requested(&self) -> bool;
    /// Opaque identity of the live socket (`None` mirrors `._ws is None`).
    /// A reconnect assigns a new id; the captured id never follows it.
    fn connection_id(&self) -> Option<u64>;
    /// Mirrors `loop.is_running()` on the supervisor loop.
    fn is_loop_running(&self) -> bool;
    /// Mirrors `asyncio.get_running_loop() is self._loop`. `true` means the
    /// caller runs on the supervisor loop and must not block.
    fn is_on_loop_thread(&self) -> bool {
        false
    }
    /// Raw CDP round-trip on the live connection (`{"id", "result"}` on
    /// success). `timeout=None` retains a late reply until the connection
    /// closes (upstream unbounded wait).
    fn cdp_call(
        &self,
        method: &str,
        params: Option<&serde_json::Value>,
        session_id: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<serde_json::Value, DispatchError>;
}

/// Registry surface `CapturedCdp` pins against: `get` only. The same
/// `Arc` identity check as upstream (`registry.get(task_id) is sup`)
/// applies — a replacement supervisor has a different `Arc`.
pub trait CaptureRegistry: Send + Sync {
    fn get(&self, task_id: &str) -> Option<Arc<dyn SupervisorConnection>>;
}

/// A CDP channel pinned to one supervisor connection. Build via
/// [`capture`]; never retargets a newer connection.
pub struct CapturedCdp {
    supervisor: Arc<dyn SupervisorConnection>,
    registry: Arc<dyn CaptureRegistry>,
    task_id: String,
    cdp_url: String,
    page_session_id: String,
    connection_id: u64,
}

impl CapturedCdp {
    /// Snapshot the supervisor's loop/socket/session trio (upstream
    /// `__init__` runs on the supervisor loop so the three are one
    /// snapshot; the trait getters are the thread-safe equivalent).
    pub fn new(
        supervisor: Arc<dyn SupervisorConnection>,
        registry: Arc<dyn CaptureRegistry>,
    ) -> Self {
        let task_id = supervisor.task_id().to_string();
        let cdp_url = supervisor.cdp_url().to_string();
        let page_session_id = supervisor.current_page_session().unwrap_or_default();
        // `capture()` refuses `None`; a direct `new` on a socketless
        // supervisor pins id `0`, which matches nothing live.
        let connection_id = supervisor.connection_id().unwrap_or(0);
        Self {
            supervisor,
            registry,
            task_id,
            cdp_url,
            page_session_id,
            connection_id,
        }
    }

    /// PARITY: `task_id` (upstream line 40).
    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    /// PARITY: `cdp_url` (upstream line 41).
    pub fn cdp_url(&self) -> &str {
        &self.cdp_url
    }

    /// The default page session at capture time. A later `focus_page` on
    /// the supervisor does not change it.
    pub fn page_session_id(&self) -> &str {
        &self.page_session_id
    }

    /// True while the captured connection is still the supervisor's live
    /// one (upstream `is_valid`, lines 46-50).
    pub fn is_valid(&self) -> bool {
        let live = self.registry.get(&self.task_id);
        let Some(live) = live else {
            return false;
        };
        Arc::ptr_eq(&live, &self.supervisor)
            && self.supervisor.is_active()
            && !self.supervisor.is_stop_requested()
            && self.supervisor.connection_id() == Some(self.connection_id)
            && self.supervisor.is_loop_running()
    }

    fn invalid_error(&self) -> CaptureError {
        CaptureError::Invalid(format!(
            "captured CDP connection for task {:?} is gone \
             (supervisor reconnected, stopped or was replaced); capture again",
            self.task_id
        ))
    }

    /// Send `method` on the captured connection and return the raw CDP
    /// reply. `session_id=None` targets the browser endpoint; pass
    /// [`Self::page_session_id`] (or a session you attached) for page
    /// domains. Blocks the calling thread; never call it from the
    /// supervisor's own loop.
    ///
    /// PARITY: `CapturedCDP.call` (upstream lines 84-140). A finite timeout
    /// also fences send admission while this call waits in the supervisor
    /// queue. `timeout=None` retains a late reply until the connection
    /// closes: use it only in a consumer-owned worker and keep cleanup
    /// responsibility after it expires. `before_send` is a trusted
    /// synchronous nonblocking validation callback run immediately before
    /// dispatch; it may return `Err` to refuse a cancelled/expired
    /// operation and must not call a blocking capture/CDP API.
    pub fn call(
        &self,
        method: &str,
        params: Option<&serde_json::Value>,
        session_id: Option<&str>,
        timeout_secs: Option<f64>,
        before_send: Option<&dyn Fn() -> Result<(), String>>,
    ) -> Result<serde_json::Value, CaptureError> {
        let timeout = validate_capture_timeout(timeout_secs)?;
        if self.supervisor.is_on_loop_thread() {
            return Err(CaptureError::OnLoop(
                "CapturedCDP.call() blocks and cannot run on the supervisor loop".to_string(),
            ));
        }
        if !self.is_valid() {
            return Err(self.invalid_error());
        }
        let deadline = timeout.map(|d| Instant::now() + d);
        self.send(method, params, session_id, timeout, deadline, before_send)
    }

    fn send(
        &self,
        method: &str,
        params: Option<&serde_json::Value>,
        session_id: Option<&str>,
        timeout: Option<Duration>,
        deadline: Option<Instant>,
        before_send: Option<&dyn Fn() -> Result<(), String>>,
    ) -> Result<serde_json::Value, CaptureError> {
        // The validity check and the dispatch run as one step: a reconnect
        // cannot swap the socket in between (upstream `_send`, lines 56-82).
        if !self.is_valid() {
            return Err(self.invalid_error());
        }
        if deadline_expired(deadline) {
            return Err(CaptureError::Timeout(
                "Captured CDP dispatch deadline expired".to_string(),
            ));
        }
        if let Some(check) = before_send {
            check().map_err(CaptureError::BeforeSend)?;
        }
        if deadline_expired(deadline) {
            return Err(CaptureError::Timeout(
                "Captured CDP dispatch deadline expired".to_string(),
            ));
        }
        if !self.is_valid() {
            return Err(self.invalid_error());
        }
        match self
            .supervisor
            .cdp_call(method, params, session_id, timeout)
        {
            Ok(reply) => Ok(reply),
            Err(DispatchError::Unavailable(_)) => Err(self.invalid_error()),
            Err(other) => {
                // A reply lost to a dropped socket surfaces as invalidation;
                // a CDP error on a live connection passes through.
                if !self.is_valid() {
                    return Err(self.invalid_error());
                }
                match other {
                    DispatchError::Timeout(message) => Err(CaptureError::Timeout(message)),
                    DispatchError::ConnectionClosed(message) => {
                        Err(CaptureError::Timeout(message))
                    }
                    DispatchError::Cdp(message) => Err(CaptureError::Cdp(message)),
                    DispatchError::Unavailable(_) => unreachable!(),
                }
            }
        }
    }

    /// Test-only message helper for fakes that simulate a reply timeout
    /// without sleeping out the full `timeout`. Kept beside the dispatch
    /// mapping so the `CDP {method} got no reply within {timeout}s` wording
    /// stays byte-exact in one place.
    #[doc(hidden)]
    pub fn no_reply_message_for_test(method: &str, timeout_secs: f64) -> String {
        format!("CDP {method} got no reply within {timeout_secs}s")
    }
}

fn deadline_expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|d| Instant::now() >= d)
}

/// PARITY: `call()` timeout validation (upstream lines 107-111). `None`
/// retains a late reply until the connection closes; otherwise the value
/// must be positive, finite, and within `MAX_CAPTURE_TIMEOUT_SECS`.
pub fn validate_capture_timeout(
    timeout_secs: Option<f64>,
) -> Result<Option<Duration>, CaptureError> {
    let Some(timeout) = timeout_secs else {
        return Ok(None);
    };
    if !timeout.is_finite() || timeout <= 0.0 || timeout > MAX_CAPTURE_TIMEOUT_SECS {
        return Err(CaptureError::InvalidTimeout(
            "Captured CDP timeout must be positive and finite, or None".to_string(),
        ));
    }
    Ok(Some(Duration::from_secs_f64(timeout)))
}

/// Pin the running supervisor for `task_id`; never starts, reconnects, or
/// refocuses one.
///
/// PARITY: `capture` (upstream lines 143-161). Fails when no supervisor is
/// registered or its loop is not running, and when the supervisor has no
/// attached page. Never starts, reconnects, or refocuses one.
pub fn capture(
    registry: &Arc<dyn CaptureRegistry>,
    task_id: &str,
    timeout_secs: f64,
) -> Result<CapturedCdp, CaptureError> {
    let found = registry.get(task_id);
    let live = match found {
        Some(sup) if sup.is_loop_running() => sup,
        _ => {
            return Err(CaptureError::Invalid(format!(
                "no running browser supervisor for task {task_id:?}"
            )));
        }
    };
    // Upstream `_schedule(_snapshot(), loop, timeout)`: the snapshot runs on
    // the loop and `_LoopUnavailable` maps to `CapturedCDPInvalid`. The
    // trait getters are thread-safe, so only the refusal branch is modelled.
    let _schedule_timeout = validate_capture_timeout(Some(timeout_secs)).map_err(|_| {
        CaptureError::Invalid(format!(
            "no running browser supervisor for task {task_id:?}"
        ))
    })?;
    let _ = _schedule_timeout;
    if !live.is_active()
        || live.connection_id().is_none()
        || live.current_page_session().as_deref().unwrap_or("").is_empty()
    {
        return Err(CaptureError::NoPage(format!(
            "browser supervisor for task {task_id:?} has no attached page"
        )));
    }
    Ok(CapturedCdp::new(live, Arc::clone(registry)))
}
