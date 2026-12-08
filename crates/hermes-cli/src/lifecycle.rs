//! Hermes lifecycle dispatch for first-party observers and plugins.
//!
//! PARITY: `hermes_cli/lifecycle.py` @ a6d60ed (whole module, lines 1-115).
//!
//! The safe-worker gate is an installed flag here: upstream reads the current
//! worker policy's `safe_mode` from a context variable, which belongs to the
//! agent crate. `set_safe_worker_enabled` is the seam the agent installs.
//!
//! Upstream resolves three dependencies at call time — `hermes_cli.
//! observability`, `hermes_cli.plugins`, and `agent.relay_runtime` — inside
//! `try`/`except` blocks that fail open to the next stage. Those modules are
//! not ported yet, so this leaf mirrors the source's call-time imports with
//! installable seams:
//!
//! SEAMS (documented):
//!  * [`LifecycleObserver`] stands in for `observability.observe_lifecycle`
//!    / `handles_hook`. A `Result::Err` return models the exception the
//!    source catches; an uninstalled slot models the source's `ImportError`
//!    arm — the same warning, then fail-open to the next stage (upstream
//!    puts the import inside its `try`).
//!  * [`LifecyclePlugins`] stands in for the `plugins` hook manager.
//!    Upstream does *not* catch exceptions from `plugins.invoke_hook`, so
//!    that seam reports no failure channel — plugin errors propagate. Its
//!    import cannot fail upstream (core module), so an uninstalled slot is
//!    the empty-registry state and returns no results.
//!  * [`RelayCoordinator`] stands in for `relay_runtime.SESSION_COORDINATOR`
//!    and `current_profile_key`. Upstream evaluates both inside one
//!    `try`/`except`, so a `Result::Err` from either method feeds the same
//!    "Core Relay session finalization failed" warning; an uninstalled slot
//!    models the `from agent import relay_runtime` `ImportError` arm.
//!
//! The crate that owns the real implementations (CLI entry point, plugin
//! registry, relay runtime) installs them once at startup with the
//! `set_lifecycle_*` accessors, exactly as upstream's import system would
//! resolve them.

use parking_lot::RwLock;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Keyword arguments carried through a lifecycle dispatch (upstream's
/// `**kwargs`).
pub type LifecycleKwargs = Map<String, Value>;

/// PARITY: `hermes_cli.observability.observe_lifecycle` / `handles_hook`.
pub trait LifecycleObserver: Send + Sync {
    /// Notify the built-in observers of one lifecycle event. `Err` models the
    /// raised exception the source catches.
    fn observe_lifecycle(&self, hook_name: &str, kwargs: &LifecycleKwargs) -> Result<(), String>;
    /// Return whether a built-in observer consumes `hook_name`. `Err` models
    /// an inspection-time exception.
    fn handles_hook(&self, hook_name: &str) -> Result<bool, String>;
}

/// PARITY: `hermes_cli.plugins.invoke_hook` / `has_hook` on the plugin
/// manager.
pub trait LifecyclePlugins: Send + Sync {
    /// Invoke plugin hooks; returns the collected results. Upstream performs
    /// no exception handling here, so there is deliberately no error channel.
    fn invoke_hook(&self, hook_name: &str, kwargs: &LifecycleKwargs) -> Vec<Value>;
    /// Return whether a plugin consumes `hook_name`.
    fn has_hook(&self, hook_name: &str) -> bool;
    /// Return whether this loaded registry has no consumer for `hook_name`.
    ///
    /// PARITY: `plugins.hook_unused_nowait`. The installed manager answers
    /// from its loaded registry; no manager means the answer is unknown,
    /// which the caller treats as "may be consumed".
    fn hook_unused_nowait(&self, hook_name: &str) -> bool {
        !self.has_hook(hook_name)
    }
}

/// PARITY: `hermes_cli.plugins.ainvoke_hook` on the async manager.
#[async_trait::async_trait]
pub trait AsyncLifecyclePlugins: Send + Sync {
    async fn ainvoke_hook(&self, hook_name: &str, kwargs: &LifecycleKwargs) -> Vec<Value>;
}

/// PARITY: `agent.relay_runtime.SESSION_COORDINATOR` /
/// `current_profile_key`.
pub trait RelayCoordinator: Send + Sync {
    /// The currently active Relay profile key. `Err` models the resolution
    /// exception upstream catches inside the finalization `try` block.
    fn current_profile_key(&self) -> Result<String, String>;
    /// Hard-close one core-owned Relay conversation. `Err` models the
    /// exception the source catches.
    fn finalize_conversation(&self, profile_key: &str, session_id: &str) -> Result<(), String>;
}

static OBSERVER: RwLock<Option<Arc<dyn LifecycleObserver>>> = RwLock::new(None);
static PLUGINS: RwLock<Option<Arc<dyn LifecyclePlugins>>> = RwLock::new(None);
static ASYNC_PLUGINS: RwLock<Option<Arc<dyn AsyncLifecyclePlugins>>> = RwLock::new(None);
static RELAY: RwLock<Option<Arc<dyn RelayCoordinator>>> = RwLock::new(None);
static SAFE_WORKER: AtomicBool = AtomicBool::new(false);

/// Install (or clear with `None`) the built-in observability seam.
pub fn set_lifecycle_observer(observer: Option<Arc<dyn LifecycleObserver>>) {
    *OBSERVER.write() = observer;
}

/// Install (or clear with `None`) the plugin hook-manager seam.
pub fn set_lifecycle_plugins(plugins: Option<Arc<dyn LifecyclePlugins>>) {
    *PLUGINS.write() = plugins;
}

/// Install (or clear with `None`) the async plugin hook-manager seam.
pub fn set_async_lifecycle_plugins(plugins: Option<Arc<dyn AsyncLifecyclePlugins>>) {
    *ASYNC_PLUGINS.write() = plugins;
}

/// Install the worker safe-mode flag.
///
/// PARITY: `agent.safe_worker_policy.safe_worker_enabled`; the policy context
/// lives in the agent crate, so the agent installs its current value here.
pub fn set_safe_worker_enabled(enabled: bool) {
    SAFE_WORKER.store(enabled, Ordering::SeqCst);
}

/// True while the worker safe-mode flag is installed.
pub fn safe_worker_enabled() -> bool {
    SAFE_WORKER.load(Ordering::SeqCst)
}

/// Install (or clear with `None`) the Relay session-coordinator seam.
pub fn set_relay_coordinator(relay: Option<Arc<dyn RelayCoordinator>>) {
    *RELAY.write() = relay;
}

fn observer() -> Option<Arc<dyn LifecycleObserver>> {
    OBSERVER.read().clone()
}

fn plugins() -> Option<Arc<dyn LifecyclePlugins>> {
    PLUGINS.read().clone()
}

fn relay() -> Option<Arc<dyn RelayCoordinator>> {
    RELAY.read().clone()
}

fn async_plugins() -> Option<Arc<dyn AsyncLifecyclePlugins>> {
    ASYNC_PLUGINS.read().clone()
}

/// Notify built-in observers unless safe mode is installed.
///
/// PARITY: `_observe` (upstream lines 12-21): the safe-worker gate runs
/// before the import, and observer exceptions are fail-open.
fn observe(hook_name: &str, kwargs: &LifecycleKwargs) {
    if safe_worker_enabled() {
        return;
    }
    match observer() {
        Some(builtin) => {
            if let Err(error) = builtin.observe_lifecycle(hook_name, kwargs) {
                log::warn!("Built-in observability hook failed: {error}");
            }
        }
        None => log::warn!("Built-in observability hook failed: observability seam not installed"),
    }
}

/// Notify first-party observers, then invoke compatibility plugin hooks.
///
/// PARITY: `invoke_hook` (upstream lines 11-22). The observer stage is
/// fail-open (`except Exception: logger.warning(...)`); the plugin stage is
/// not, matching the source's unguarded `plugins.invoke_hook` call.
pub fn invoke_hook(hook_name: &str, kwargs: &LifecycleKwargs) -> Vec<Value> {
    if safe_worker_enabled() {
        return Vec::new();
    }
    observe(hook_name, kwargs);
    match plugins() {
        Some(manager) => manager.invoke_hook(hook_name, kwargs),
        None => Vec::new(),
    }
}

/// Dispatch to async plugin callbacks on the caller's executor.
///
/// PARITY: `ainvoke_hook` (upstream lines 41-47): observers run first, then
/// async plugin callbacks. Safe mode suppresses only the observer stage.
pub async fn ainvoke_hook(hook_name: &str, kwargs: &LifecycleKwargs) -> Vec<Value> {
    observe(hook_name, kwargs);
    match async_plugins() {
        Some(manager) => manager.ainvoke_hook(hook_name, kwargs).await,
        None => match plugins() {
            Some(manager) => manager.invoke_hook(hook_name, kwargs),
            None => Vec::new(),
        },
    }
}

/// Return whether a first-party observer or plugin consumes a hook.
///
/// PARITY: `has_hook` (upstream lines 25-37). An observer that handles the
/// hook answers `True` without consulting plugins; an inspection failure is
/// fail-open, falling through to the plugin seam.
pub fn has_hook(hook_name: &str) -> bool {
    if safe_worker_enabled() {
        return false;
    }
    let builtin_handles = match observer() {
        Some(builtin) => match builtin.handles_hook(hook_name) {
            Ok(handles) => Some(handles),
            Err(error) => {
                log::warn!("Unable to inspect built-in observability hooks: {error}");
                None
            }
        },
        None => {
            log::warn!(
                "Unable to inspect built-in observability hooks: observability seam not installed"
            );
            None
        }
    };
    if builtin_handles == Some(true) {
        return true;
    }
    plugins().is_some_and(|manager| manager.has_hook(hook_name))
}

/// Notify observers and hard-close one core-owned Relay conversation.
///
/// PARITY: `finalize_session` (upstream lines 40-63). Order is fixed:
/// builtin observer → core Relay finalization → plugin export, each of the
/// first two fail-open. The core step only runs for a truthy session id
/// (`str(kwargs.get("session_id") or "")`).
pub fn finalize_session(kwargs: &LifecycleKwargs) -> Vec<Value> {
    observe("on_session_finalize", kwargs);

    let session_id = session_id_of(kwargs);
    if !session_id.is_empty() {
        match relay() {
            Some(coordinator) => {
                let outcome = match coordinator.current_profile_key() {
                    Ok(profile_key) => coordinator.finalize_conversation(&profile_key, &session_id),
                    Err(error) => Err(error),
                };
                if let Err(error) = outcome {
                    log::warn!("Core Relay session finalization failed: {error}");
                }
            }
            None => log::warn!("Core Relay session finalization failed: relay seam not installed"),
        }
    }

    match plugins() {
        Some(manager) => manager.invoke_hook("on_session_finalize", kwargs),
        None => Vec::new(),
    }
}

/// Hooks consumed by the built-in Relay shared-metrics observer.
///
/// PARITY: `HANDLED_HOOKS` (hermes_cli/observability/relay_shared_metrics.py
/// lines 1475-1491 @ a6d60ed).
pub const HANDLED_HOOKS: [&str; 14] = [
    "on_session_start",
    "pre_llm_call",
    "pre_api_request",
    "pre_tool_call",
    "post_tool_call",
    "post_approval_response",
    "on_skill_lifecycle",
    "post_api_request",
    "post_auxiliary_call",
    "api_request_error",
    "on_session_end",
    "subagent_stop",
    "on_session_finalize",
    "on_session_reset",
];

/// True when nothing in the active profile can consume `hook_name`.
///
/// PARITY: `hook_known_unused` (upstream lines 75-89): safe mode answers
/// without loading anything; a built-in handled hook is always consumed;
/// otherwise the loaded plugin registry decides.
pub fn hook_known_unused(hook_name: &str) -> bool {
    if safe_worker_enabled() {
        return true;
    }
    if HANDLED_HOOKS.contains(&hook_name) {
        return false;
    }
    plugins().is_some_and(|manager| manager.hook_unused_nowait(hook_name))
}

/// User-facing text from `on_session_finalize` results: a non-empty string,
/// or an object's `message` string.
///
/// PARITY: `session_end_messages` (upstream lines 92-101).
pub fn session_end_messages(results: &[Value]) -> Vec<String> {
    let mut messages = Vec::new();
    for result in results {
        let text = match result {
            Value::Object(map) => map.get("message"),
            other => Some(other),
        };
        if let Some(Value::String(text)) = text {
            let text = text.trim();
            if !text.is_empty() {
                messages.push(text.to_string());
            }
        }
    }
    messages
}

/// PARITY: `str(kwargs.get("session_id") or "")` (upstream line 49) —
/// Python's `or` falls to `""` for any falsy value (`None`, `""`, `0`,
/// `False`, empty containers), and `str()` stringifies the survivors.
fn session_id_of(kwargs: &LifecycleKwargs) -> String {
    match kwargs.get("session_id") {
        Some(value) if python_truthy(value) => python_str(value),
        _ => String::new(),
    }
}

/// Python truthiness for the JSON shapes this seam can carry.
fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `str()` for scalar JSON shapes. Container shapes render compactly
/// instead of Python's spaced repr — unreachable upstream, where a session id
/// is always a string; floats use the shortest round-trip form except that a
/// zero fraction keeps `.0` like `str(5.0) == "5.0"`.
fn python_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 {
                    format!("{f:.1}")
                } else {
                    format!("{f}")
                }
            } else {
                n.to_string()
            }
        }
        other => other.to_string(),
    }
}
