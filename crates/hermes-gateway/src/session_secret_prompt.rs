//! The masked skill-secret prompt for a local viewer's turn.
//!
//! PARITY: `gateway/session_secret_prompt.py` @ a6d60ed (whole module).
//!
//! A local viewer's turn binds a turn-scoped capture callback: a skill missing a
//! `required_environment_variables` value asks the viewer through main's masked
//! `secret` server→client request, saves a non-empty answer in this profile's
//! `.env`, and never sends the value back to the model. Other turns keep the
//! gateway-surface "secret entry is not available" hint.
//!
//! LAYERING NOTE: upstream closes over a live `TurnRunner`, authority and
//! `hermes_cli.config`. This crate does not own those layers yet, so the authority
//! lookup, viewer request and `.env` write are injected traits; the callback
//! result, params, skip policy and turn-scoped binding below are the real ported
//! behavior. The value only crosses the viewer seam [`ViewerRequester`] and the
//! storage seam [`SecretEnvSaver`]; nothing here logs or derives `Debug` for it.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::Arc;

use serde_json::{Map, Value};

/// PARITY: `SECRET_TIMEOUT_S` (main's CLI secret panel deadline).
pub const SECRET_TIMEOUT_S: u64 = 120;

pub const SKIPPED_MESSAGE: &str = "Secret setup was skipped.";
pub const STORED_MESSAGE: &str =
    "Secret stored securely. The secret value was not exposed to the model.";

/// PARITY: `authority.sessions.get(session_id)` — an ended session cannot settle the prompt.
pub trait SessionAuthority: Send + Sync {
    fn has_live_session(&self, session_id: &str) -> bool;
}

/// PARITY: `ask_viewer(events, session_id, "secret", params, timeout=..., cancelled=...)`.
/// The concrete requester adds `session_id` to the outgoing frame's params.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewerRequest {
    pub session_id: String,
    pub params: Map<String, Value>,
    pub timeout_s: u64,
}

pub trait ViewerRequester: Send + Sync {
    /// Returns the one-string `ValueResult`, or "" on skip, interrupt, timeout or no viewer.
    fn ask(&self, request: &ViewerRequest, cancelled: &dyn Fn() -> bool) -> String;
}

/// PARITY: `hermes_cli.config.save_env_value_secure(key, value)`.
pub trait SecretEnvSaver: Send + Sync {
    fn save_env_value_secure(&self, var_name: &str, value: &str) -> Map<String, Value>;
}

/// The turn fields upstream reads from `turn._approval_owner` and `turn._ctx.source`.
pub struct SecretPromptTurn {
    pub platform: String,
    pub detached_route: bool,
    pub has_approval_owner: bool,
}

/// PARITY: `run_turn_progress.local_viewer_turn` — local routes and detached chats
/// read the canonical event stream, so their viewers can answer a secret request.
pub fn is_local_viewer_turn(turn: &SecretPromptTurn) -> bool {
    turn.has_approval_owner && (turn.platform == "local" || turn.detached_route)
}

/// PARITY: the `callback` closure bound by `secret_prompt_scope`.
#[derive(Clone)]
pub struct SecretCapture {
    authority: Arc<dyn SessionAuthority>,
    session_id: String,
    viewer: Arc<dyn ViewerRequester>,
    env_saver: Arc<dyn SecretEnvSaver>,
    interrupt_requested: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl SecretCapture {
    pub fn new(
        authority: Arc<dyn SessionAuthority>,
        session_id: impl Into<String>,
        viewer: Arc<dyn ViewerRequester>,
        env_saver: Arc<dyn SecretEnvSaver>,
        interrupt_requested: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            authority,
            session_id: session_id.into(),
            viewer,
            env_saver,
            interrupt_requested,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// PARITY: `callback(var_name, prompt, metadata)`.
    pub fn capture(
        &self,
        var_name: &str,
        prompt: &str,
        metadata: Option<&Map<String, Value>>,
    ) -> Map<String, Value> {
        if !self.authority.has_live_session(&self.session_id) {
            return skipped(var_name, "cancelled", SKIPPED_MESSAGE);
        }

        let mut params = Map::new();
        params.insert("env_var".to_string(), Value::String(var_name.to_string()));
        params.insert("prompt".to_string(), Value::String(prompt.to_string()));
        if let Some(metadata) = metadata.filter(|metadata| !metadata.is_empty()) {
            params.insert("metadata".to_string(), Value::Object(metadata.clone()));
        }
        let request = ViewerRequest {
            session_id: self.session_id.clone(),
            params,
            timeout_s: SECRET_TIMEOUT_S,
        };

        let value = self.viewer.ask(&request, self.interrupt_requested.as_ref());
        if value.is_empty() {
            return skipped(var_name, "cancelled", SKIPPED_MESSAGE);
        }

        let mut result = self.env_saver.save_env_value_secure(var_name, &value);
        result.insert("skipped".to_string(), Value::Bool(false));
        result.insert("message".to_string(), Value::String(STORED_MESSAGE.to_string()));
        result
    }
}

/// PARITY: `_skipped(var_name, reason, message)`.
fn skipped(var_name: &str, reason: &str, message: &str) -> Map<String, Value> {
    Map::from([
        ("success".to_string(), Value::Bool(true)),
        ("reason".to_string(), Value::String(reason.to_string())),
        ("stored_as".to_string(), Value::String(var_name.to_string())),
        ("validated".to_string(), Value::Bool(false)),
        ("skipped".to_string(), Value::Bool(true)),
        ("message".to_string(), Value::String(message.to_string())),
    ])
}

thread_local! {
    /// PARITY: `tools.skills_tool._turn_secret_capture` (a ContextVar).
    static TURN_SECRET_CAPTURE: RefCell<Option<Arc<SecretCapture>>> = const { RefCell::new(None) };
}

/// PARITY: `_turn_secret_capture.get()` — the current turn's capture, if bound.
pub fn current_secret_capture() -> Option<Arc<SecretCapture>> {
    TURN_SECRET_CAPTURE.with(|slot| slot.borrow().clone())
}

/// PARITY: the `ContextVar` token restored by `bind_turn_secret_capture`'s `finally`.
/// `!Send`: a scope must be dropped on the thread that entered it.
pub struct SecretCaptureScope {
    previous: Option<Arc<SecretCapture>>,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for SecretCaptureScope {
    fn drop(&mut self) {
        let previous = self.previous.take();
        TURN_SECRET_CAPTURE.with(|slot| *slot.borrow_mut() = previous);
    }
}

/// PARITY: `bind_turn_secret_capture(callback)`. Tool workers that inherit the
/// turn's capture are started with this same binding on their own thread.
pub fn bind_turn_secret_capture(capture: Arc<SecretCapture>) -> SecretCaptureScope {
    let previous = TURN_SECRET_CAPTURE.with(|slot| slot.replace(Some(capture)));
    SecretCaptureScope {
        previous,
        _not_send: PhantomData,
    }
}

/// PARITY: `secret_prompt_scope(turn, agent)`. `None` is the plain `yield` for a
/// non-local turn: no callback is bound and the unsupported hint stays in force.
pub fn secret_prompt_scope(
    turn: &SecretPromptTurn,
    capture: Arc<SecretCapture>,
) -> Option<SecretCaptureScope> {
    if !is_local_viewer_turn(turn) {
        return None;
    }
    Some(bind_turn_secret_capture(capture))
}
