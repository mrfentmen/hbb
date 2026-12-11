//! Transport registry for provider response normalization.
//!
//! PARITY: `agent/transports/__init__.py` @ a6d60ed (whole module, lines
//! 1-56) and the `ProviderTransport` ABC of `agent/transports/base.py`
//! (lines 1-53, this file also carries that row's trait; `transports/types`
//! — `NormalizedResponse`/`ToolCall`/`Usage`/`build_tool_call`/
//! `map_finish_reason` — is its own ledger row, so the conversion surfaces
//! use JSON values until it lands).
//!
//! A transport owns one api_mode's data path (convert_messages ->
//! convert_tools -> build_kwargs -> normalize_response), NOT client
//! construction, streaming, credentials, caching, interrupts or retries —
//! those stay on the agent (base.py's contract line).
//!
//! Divergence: upstream discovers the four in-tree transport modules via
//! importlib on first use; Rust has no import machinery — the in-tree
//! transports register themselves at startup (the future binary entry point
//! calls [`discover_transports`] with the concrete constructors), and
//! [`register_transport`] stays the public seam for a provider plugin.

pub mod types;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use serde_json::Value;

pub use types::{NormalizedResponse, ToolCall, Usage};

/// Base class for provider-specific format conversion and normalization.
pub trait ProviderTransport: Send + Sync {
    /// The api_mode string this transport handles (e.g.
    /// `anthropic_messages`).
    fn api_mode(&self) -> &'static str;

    /// Convert OpenAI-format messages to the provider-native structure (e.g.
    /// `(system, messages)` for Anthropic).
    fn convert_messages(&self, messages: &[Value]) -> Value;

    /// Convert OpenAI-format tool definitions to provider-native format.
    fn convert_tools(&self, tools: &[Value]) -> Value;

    /// Primary entry point: convert messages/tools and return kwargs ready
    /// for the provider SDK.
    fn build_kwargs(&self, model: &str, messages: &[Value], tools: Option<&[Value]>) -> Value;

    /// Normalize a raw provider response to the transport-layer return type.
    fn normalize_response(&self, response: &Value) -> Value;

    /// Optional structural validity check; default accepts everything.
    fn validate_response(&self, response: &Value) -> bool {
        let _ = response;
        true
    }

    /// Optional: `{'cached_tokens', 'creation_tokens'}` or None (default).
    fn extract_cache_stats(&self, response: &Value) -> Option<Value> {
        let _ = response;
        None
    }

    /// Map a provider stop reason via `_STOP_REASON_MAP` (unknown -> `stop`);
    /// passthrough when no map.
    ///
    /// PARITY: `map_finish_reason` (base.py lines 52-53); `None` means the
    /// provider already speaks OpenAI vocabulary.
    fn stop_reason_map(&self) -> Option<&[(&str, &str)]> {
        None
    }

    fn map_finish_reason(&self, raw_reason: &str) -> String {
        map_finish_reason_free(self.stop_reason_map(), raw_reason)
    }
}

/// The stop-reason mapping, free-standing (the trait method delegates here).
/// `None` = the provider already speaks OpenAI vocabulary: passthrough. A
/// mapped provider's unknown reason falls back to `stop`.
pub fn map_finish_reason_free(map: Option<&[(&str, &str)]>, raw_reason: &str) -> String {
    match map {
        None => raw_reason.to_owned(),
        Some(map) => map
            .iter()
            .find(|(raw, _)| *raw == raw_reason)
            .map(|(_, finish)| (*finish).to_owned())
            .unwrap_or_else(|| "stop".to_owned()),
    }
}

#[derive(Default)]
struct RegistryState {
    registry: HashMap<String, fn() -> std::sync::Arc<dyn ProviderTransport>>,
    discovered: bool,
}

static REGISTRY: LazyLock<Mutex<RegistryState>> =
    LazyLock::new(|| Mutex::new(RegistryState::default()));

fn registry_state() -> MutexGuard<'static, RegistryState> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Register a transport CONSTRUCTOR for an api_mode string.
///
/// PARITY: `register_transport` (upstream lines 21-23) — upstream stores the
/// class; the constructor fn is the Rust equivalent of `cls()`.
pub fn register_transport(
    api_mode: &str,
    transport: fn() -> std::sync::Arc<dyn ProviderTransport>,
) {
    registry_state().registry.insert(api_mode.to_owned(), transport);
}

/// The in-tree transport modules whose auto-registration upstream triggers
/// by import. PARITY: `_TRANSPORT_MODULES` (upstream line 18).
const TRANSPORT_MODULES: &[&str] = &["anthropic", "codex", "chat_completions", "bedrock"];

/// Import all transport modules to trigger auto-registration.
///
/// PARITY: `_discover_transports` (upstream lines 35-40). Rust has no import
/// machinery: the concrete transport modules call [`register_transport`]
/// from their own startup; this marks the registry discovered so the first
/// use does not retry discovery. The in-tree names are checked for coverage
/// so a missing registration is visible here, not at dispatch.
pub fn discover_transports() {
    let mut state = registry_state();
    state.discovered = true;
    for name in TRANSPORT_MODULES {
        if !state.registry.contains_key(*name) {
            log::debug!("transport module '{name}' has not registered yet");
        }
    }
}

/// Return a transport instance for `api_mode`, or None so callers can fall
/// back to the legacy path.
///
/// PARITY: `get_transport` (upstream lines 26-32): a directly-imported
/// transport leaves the registry partial; (re)discover on first use and on
/// misses.
pub fn get_transport(api_mode: &str) -> Option<std::sync::Arc<dyn ProviderTransport>> {
    {
        let state = registry_state();
        if !state.discovered || !state.registry.contains_key(api_mode) {
            drop(state);
            discover_transports();
        }
    }
    let constructor = registry_state().registry.get(api_mode).copied()?;
    Some(constructor())
}

/// Every api_mode with a registered transport, in-tree and plugin-supplied.
///
/// PARITY: `registered_api_modes` (upstream lines 43-56): `register_transport`
/// is the public seam for a provider plugin that speaks its own dialect, but
/// the api_mode gates elsewhere are closed literals — a plugin's mode was
/// rejected there and rewritten to `chat_completions`, with the dialect
/// translation dropped and no error raised. Callers that validate an api_mode
/// use this so a registered transport is accepted on every path. Discovers
/// first, so a cold registry never reports an empty set.
pub fn registered_api_modes() -> Vec<String> {
    {
        let state = registry_state();
        if !state.discovered {
            drop(state);
            discover_transports();
        }
    }
    let mut modes: Vec<String> = registry_state().registry.keys().cloned().collect();
    modes.sort();
    modes
}
