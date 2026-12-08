//! Published main-runtime key rotation.
//!
//! PARITY: `agent/auxiliary_key_rotation.py` @ a6d60ed (whole module, 21 LOC).
//!
//! Upstream rotates the auxiliary main route's key in place, because a refresh
//! can run in a request worker's copied Context: rebinding the `ContextVar`
//! there would stay invisible to the turn thread, while mutating the shared
//! `dict` is visible. The Rust port binds a shared `Arc<Mutex<Map>>` in a
//! thread-local slot, so capturing [`runtime_main`] before spawning a worker
//! reproduces that copied-Context aliasing.
//!
//! DOCUMENTED DIVERGENCE: upstream `_normalize_api_key` also preserves zero-arg
//! callables (Entra ID / `key_cmd` token providers). Rust credential sources
//! resolve to strings, so [`rotate_runtime_main_api_key`] takes `&str` and
//! stores the trimmed string. A non-string `api_key` is left untouched, which
//! matches upstream's `runtime.get("api_key") == old` guard for string `old`.
//! The caller side (`client_lifecycle._move_anthropic_token_holders`) is not
//! ported yet; this is the real rotation primitive it will call.

use serde_json::{Map, Value};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

/// The published main runtime dict.
///
/// PARITY: the `dict[str, Any]` held by `_RUNTIME_MAIN_CONTEXT` upstream.
pub type RuntimeMain = Arc<Mutex<Map<String, Value>>>;

thread_local! {
    /// PARITY: `_RUNTIME_MAIN_CONTEXT: ContextVar[Optional[dict]]` (upstream
    /// `auxiliary_client.py` lines 2475-2478): context-local binding, not a
    /// process-global. A cloned [`RuntimeMain`] is the Rust copied-Context.
    static RUNTIME_MAIN_CONTEXT: RefCell<Option<RuntimeMain>> = const { RefCell::new(None) };
}

/// Publish the active main runtime for this context and return the previous
/// binding (the upstream `ContextVar.set` token).
///
/// PARITY: `auxiliary_client.set_runtime_main` / `clear_runtime_main` ownership
/// seam. Passing `None` clears the binding.
pub fn set_runtime_main(runtime: Option<RuntimeMain>) -> Option<RuntimeMain> {
    RUNTIME_MAIN_CONTEXT.with(|slot| slot.borrow_mut().replace(runtime))
}

/// Clone the published runtime for use in another context or thread.
///
/// PARITY: `_RUNTIME_MAIN_CONTEXT.get()` in a `contextvars.copy_context()`
/// worker: the clone aliases the same dict, so rotation in either context is
/// visible in both.
pub fn runtime_main() -> Option<RuntimeMain> {
    RUNTIME_MAIN_CONTEXT.with(|slot| slot.borrow().clone())
}

/// Swap a revoked main key for its replacement in the published runtime, IN
/// PLACE. No-op when no runtime is bound or its `api_key` is not `old`.
///
/// PARITY: `rotate_runtime_main_api_key` (upstream lines 11-21) with
/// `_normalize_api_key` (upstream `auxiliary_custom_credentials.py` lines
/// 23-27) for string inputs.
pub fn rotate_runtime_main_api_key(old: &str, new: &str) {
    let Some(runtime) = runtime_main() else {
        return;
    };
    let mut guard = runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.get("api_key").and_then(Value::as_str) == Some(old) {
        guard.insert("api_key".into(), Value::String(new.trim().into()));
    }
}
