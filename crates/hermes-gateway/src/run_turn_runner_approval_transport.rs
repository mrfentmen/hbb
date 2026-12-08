//! The approval notifier a gateway turn registers, and the transport background children keep.
//!
//! PARITY: `gateway/run_turn_runner_approval_transport.py` @ a6d60ed (whole module).
//!
//! A background `delegate_task` child outlives the turn that dispatched it; that turn's `finally`
//! unregisters the session's notifier. The child takes this transport at dispatch, so a later
//! approval reaches the chat it came from through the adapter that answers *now*, not through the
//! finished turn's stream or typing state, and never through its canonical execution generation.
//!
//! LAYERING NOTE: upstream builds closures over a live `TurnRunner`. This crate does not own a
//! `TurnRunner` yet, so the two runner seams are injected traits: [`ApprovalNotifier`] is the
//! turn's `_approval_notify_sync`, [`ApprovalRenderer`] is `TurnRunner._render_approval_sync`.
//! The renderer receives only the frozen [`ApprovalOrigin`], which is what keeps a finished turn
//! out of the background path. Concrete implementations belong to the owning runner layer.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use serde_json::{Map, Value};

/// PARITY: `session_context.NON_MESSAGING_SESSION_SURFACES` (upstream lines 255-258).
/// Empty/absent platform stays out of this set via `""`, so it publishes no transport.
pub const NON_MESSAGING_SESSION_SURFACES: &[&str] = &[
    "",
    "api_server",
    "cli",
    "codex",
    "desktop",
    "gateway",
    "kanban",
    "local",
    "msgraph_webhook",
    "tool",
    "tui",
    "webhook",
];

/// An adapter handle is opaque here: the renderer that owns the concrete adapter downcasts it.
pub type AdapterHandle = Arc<dyn Any + Send + Sync>;
/// PARITY: `TurnContext._status_adapter_resolver`, re-asked at every send so a reconnect wins.
pub type AdapterResolver = Arc<dyn Fn() -> Option<AdapterHandle> + Send + Sync>;
type Delivery = Arc<dyn Fn(&Value) -> Result<(), ApprovalError> + Send + Sync>;

/// PARITY: the `RuntimeError` raised when `origin._status_adapter is None`, plus renderer failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalError {
    NoChat,
    Delivery(String),
}

impl fmt::Display for ApprovalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoChat => {
                f.write_str("Approval notification unavailable: no chat can show this prompt")
            }
            Self::Delivery(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ApprovalError {}

/// The turn-scoped notifier: PARITY: `turn._approval_notify_sync`.
pub trait ApprovalNotifier: Send + Sync {
    fn notify_sync(&self, data: &Value) -> Result<(), ApprovalError>;
}

/// The lightweight presenter: PARITY: `TurnRunner._render_approval_sync(data, background=True)`
/// on a runner built without `TurnRunner.__init__` (no canonical owner or generation).
pub trait ApprovalRenderer: Send + Sync {
    fn render_approval_sync(
        &self,
        origin: &ApprovalOrigin,
        data: &Value,
        background: bool,
    ) -> Result<(), ApprovalError>;
}

/// The values the background closure captures instead of holding the finished turn.
#[derive(Clone)]
pub struct ApprovalOrigin {
    pub session_key: String,
    pub session_id: String,
    pub platform: String,
    pub status_chat_id: String,
    pub status_thread_metadata: Map<String, Value>,
    pinned_adapter: Option<AdapterHandle>,
    adapter_resolver: Option<AdapterResolver>,
}

impl ApprovalOrigin {
    /// PARITY: `TurnContext._status_adapter` (upstream lines 114-122): the resolver is asked on
    /// every send; the pinned adapter is only the reconnect-gap fallback.
    pub fn status_adapter(&self) -> Option<AdapterHandle> {
        self.adapter_resolver
            .as_ref()
            .and_then(|resolve| resolve())
            .or_else(|| self.pinned_adapter.clone())
    }

    /// PARITY: `_run_still_current=lambda: True` (upstream line 25). A background prompt's timeout
    /// notice must fire even after a newer turn owns the chat.
    pub fn is_run_current(&self) -> bool {
        true
    }
}

/// The turn as seen at registration. `platform` is the source platform's `.value`, or `""`.
/// `detached_route` is upstream `detached_route_of(source) is not None`.
pub struct ApprovalTurn {
    pub session_key: String,
    pub session_id: String,
    pub platform: String,
    pub detached_route: bool,
    pub has_approval_owner: bool,
    pub status_chat_id: String,
    pub status_thread_metadata: Map<String, Value>,
    pub pinned_adapter: Option<AdapterHandle>,
    pub adapter_resolver: Option<AdapterResolver>,
    pub notifier: Arc<dyn ApprovalNotifier>,
    pub runner: Arc<dyn ApprovalRenderer>,
}

/// PARITY: `run_turn_progress.local_viewer_turn` (upstream lines 1235-1241): the local viewer's
/// prompts ride the turn's canonical stream, so no separate transport is published.
pub fn is_local_viewer_turn(turn: &ApprovalTurn) -> bool {
    turn.has_approval_owner && (turn.platform == "local" || turn.detached_route)
}

/// PARITY: `str(platform or "") not in NON_MESSAGING_SESSION_SURFACES`.
pub fn is_messaging_surface(platform: &str) -> bool {
    !NON_MESSAGING_SESSION_SURFACES.contains(&platform)
}

/// PARITY: `approval_transport` (upstream lines 13-47).
pub fn approval_transport(turn: &ApprovalTurn) -> ApprovalTransport {
    let origin = ApprovalOrigin {
        session_key: turn.session_key.clone(),
        session_id: turn.session_id.clone(),
        platform: turn.platform.clone(),
        status_chat_id: turn.status_chat_id.clone(),
        status_thread_metadata: turn.status_thread_metadata.clone(),
        pinned_adapter: turn.pinned_adapter.clone(),
        adapter_resolver: turn.adapter_resolver.clone(),
    };

    let notifier = Arc::clone(&turn.notifier);
    let notify: Delivery = Arc::new(move |data| notifier.notify_sync(data));

    let background_notify = if is_messaging_surface(&turn.platform) && !is_local_viewer_turn(turn) {
        let runner = Arc::clone(&turn.runner);
        let origin = origin.clone();
        let delivery: Delivery = Arc::new(move |data| {
            if origin.status_adapter().is_none() {
                return Err(ApprovalError::NoChat);
            }
            runner.render_approval_sync(&origin, data, true)
        });
        Some(delivery)
    } else {
        None
    };

    ApprovalTransport {
        notify,
        background_notify,
    }
}

/// PARITY: the returned `notify` callable and its optional `background_notify` attribute.
pub struct ApprovalTransport {
    notify: Delivery,
    pub background_notify: Option<Delivery>,
}

impl ApprovalTransport {
    /// PARITY: `notify(data)` — the turn-scoped path, including canonical generation checks.
    pub fn notify(&self, data: &Value) -> Result<(), ApprovalError> {
        (self.notify)(data)
    }

    /// PARITY: `notify.background_notify(data)` — absent transport fails closed to the caller.
    pub fn background_notify(&self, data: &Value) -> Result<(), ApprovalError> {
        match &self.background_notify {
            Some(delivery) => delivery(data),
            None => Err(ApprovalError::NoChat),
        }
    }
}
