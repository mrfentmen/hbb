//! ACP auth-method advertisement — port of `acp_adapter/auth.py` @ a6d60ed
//! (whole module, 51 LOC).
//!
//! Upstream treats a provider as configured only when its name is non-blank
//! and the runtime carries either a non-blank API key or a callable key
//! (Azure Foundry Entra ID, where the token is minted at request time). The
//! terminal setup method is advertised even on a fresh install: editors
//! require at least one method in the initial handshake.
//!
//! Divergence: upstream resolves the runtime through
//! `hermes_cli.runtime_provider.resolve_runtime_provider()`. That resolver
//! does not exist in this crate (no config dependency here), so callers pass
//! the resolved values in [`RuntimeCredentials`]. Validation and advertised
//! payloads are unchanged. A failed upstream resolution is `None`; a caller
//! with no resolved runtime passes a provider of `None`.

use crate::types::AuthMethod;
use serde_json::json;

/// Terminal method id advertised even before Hermes has credentials.
pub const TERMINAL_SETUP_AUTH_METHOD_ID: &str = "hermes-setup";

/// The resolved `api_key` shape of a Hermes runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKey {
    /// No key resolved (`None` in the upstream runtime dict).
    Missing,
    /// A static key string; blank strings are not credentials.
    Static(String),
    /// A callable key: the provider mints its own token (Entra ID).
    ProviderManaged,
}

/// Resolved runtime values consumed by [`detect_provider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCredentials {
    /// Runtime provider name; whitespace and case are normalized on detect.
    pub provider: Option<String>,
    /// Runtime API key, static or provider-managed.
    pub api_key: ApiKey,
}

/// The active provider, normalized like upstream `strip().lower()`, or `None`
/// when the provider name or its credential is missing.
pub fn detect_provider(runtime: &RuntimeCredentials) -> Option<String> {
    let provider = runtime.provider.as_deref()?.trim();
    if provider.is_empty() {
        return None;
    }
    let has_credential = match &runtime.api_key {
        ApiKey::Static(key) => !key.trim().is_empty(),
        ApiKey::ProviderManaged => true,
        ApiKey::Missing => false,
    };
    if !has_credential {
        return None;
    }
    Some(provider.to_lowercase())
}

/// Build the ACP `authMethods` payload in advertisement order: the resolved
/// provider first (when configured), then terminal setup.
pub fn build_auth_methods(runtime: &RuntimeCredentials) -> Vec<AuthMethod> {
    let mut methods = Vec::with_capacity(2);
    if let Some(provider) = detect_provider(runtime) {
        methods.push(auth_method(json!({
            "id": provider,
            "name": format!("{provider} runtime credentials"),
            "description": format!(
                "Authenticate Hermes using the currently configured {provider} runtime credentials."
            ),
        })));
    }
    methods.push(auth_method(json!({
        "id": TERMINAL_SETUP_AUTH_METHOD_ID,
        "name": "Configure Hermes provider",
        "type": "terminal",
        "args": ["--setup"],
        "description": concat!(
            "Open Hermes' interactive model/provider setup in a terminal. ",
            "Use this when Hermes has not been configured on this machine yet."
        ),
    })));
    methods
}

/// Auth methods ride the ACP wire as objects; [`AuthMethod`] is the crate's
/// open map for payload fields the contract has not pinned.
fn auth_method(value: serde_json::Value) -> AuthMethod {
    value
        .as_object()
        .expect("auth method literal is a JSON object")
        .clone()
}
