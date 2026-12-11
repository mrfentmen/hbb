//! Rust parity tests for `acp_adapter/auth.py` @ a6d60ed.
//!
//! Vectors come from `tests/acp_adapter/test_auth.py` and
//! `tests/acp_adapter/test_detect_provider_entra.py`; advertisement shape and
//! order from `tests/acp_adapter/test_server.py` (initialize).

use hermes_acp::auth::{
    build_auth_methods, detect_provider, ApiKey, RuntimeCredentials, TERMINAL_SETUP_AUTH_METHOD_ID,
};
use serde_json::json;

fn runtime(provider: Option<&str>, api_key: ApiKey) -> RuntimeCredentials {
    RuntimeCredentials {
        provider: provider.map(str::to_owned),
        api_key,
    }
}

fn object(method: &serde_json::Map<String, serde_json::Value>) -> serde_json::Value {
    serde_json::Value::Object(method.clone())
}

// TIER: contract — no credential means no advertised provider, even when the
// runtime names one. `test_has_provider_false_without_credentials`.
#[test]
fn no_credentials_yields_no_provider() {
    for key in [ApiKey::Static(""), ApiKey::Static("   "), ApiKey::Missing] {
        let runtime = runtime(Some("openrouter"), key);
        assert_eq!(detect_provider(&runtime), None);
    }
}

// TIER: contract — `test_detect_openrouter`.
#[test]
fn keyed_runtime_provider_is_detected() {
    let runtime = runtime(Some("openrouter"), ApiKey::Static("sk-or-test"));
    assert_eq!(detect_provider(&runtime).as_deref(), Some("openrouter"));
}

// TIER: contract — the Entra regression: a callable key (a token minted by the
// provider) is a credential. `test_callable_api_key_is_a_valid_credential`.
#[test]
fn provider_managed_key_is_a_valid_credential() {
    let runtime = runtime(Some("azure-foundry"), ApiKey::ProviderManaged);
    assert_eq!(detect_provider(&runtime).as_deref(), Some("azure-foundry"));
}

// TIER: contract — upstream strips and lowercases the provider, and treats a
// blank provider or missing resolver value as unavailable.
#[test]
fn provider_is_trimmed_and_lowercased() {
    let runtime = runtime(Some("  OpenRouter \t"), ApiKey::Static("sk-or-test"));
    assert_eq!(detect_provider(&runtime).as_deref(), Some("openrouter"));

    let runtime = runtime(Some("   "), ApiKey::Static("sk-or-test"));
    assert_eq!(detect_provider(&runtime), None);

    let runtime = runtime(None, ApiKey::Static("sk-or-test"));
    assert_eq!(detect_provider(&runtime), None);
}

// TIER: contract — the terminal method is always advertised, verbatim.
#[test]
fn terminal_setup_is_advertised_without_credentials() {
    let runtime = runtime(Some("openrouter"), ApiKey::Static(""));
    let methods = build_auth_methods(&runtime);
    assert_eq!(methods.len(), 1);
    assert_eq!(
        object(&methods[0]),
        json!({
            "id": TERMINAL_SETUP_AUTH_METHOD_ID,
            "name": "Configure Hermes provider",
            "type": "terminal",
            "args": ["--setup"],
            "description": "Open Hermes' interactive model/provider setup in a terminal. Use this when Hermes has not been configured on this machine yet."
        })
    );
}

// TIER: contract — when credentials resolve, the provider method leads the
// list and the terminal method follows (`payloads[0]["id"] == "openrouter"`).
#[test]
fn provider_method_leads_terminal_method_when_configured() {
    let runtime = runtime(Some("azure-foundry"), ApiKey::ProviderManaged);
    let methods = build_auth_methods(&runtime);
    assert_eq!(methods.len(), 2);
    assert_eq!(
        object(&methods[0]),
        json!({
            "id": "azure-foundry",
            "name": "azure-foundry runtime credentials",
            "description": "Authenticate Hermes using the currently configured azure-foundry runtime credentials."
        })
    );
    assert_eq!(methods[1].get("id"), Some(&json!(TERMINAL_SETUP_AUTH_METHOD_ID)));
    assert_eq!(methods[1].get("type"), Some(&json!("terminal")));
    assert_eq!(methods[1].get("args"), Some(&json!(["--setup"])));
}
