//! Parity oracles for inventory key `tests.tools.test_browser_vault`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_browser_vault.py —
//! `test_every_registered_tool_schema_declares_openai_style_parameters`,
//! `test_every_vault_tool_is_in_the_browser_toolset`, `test_login_requires_origin`,
//! and `test_listing_is_password_free`. The vault store and browser backend do
//! not exist in this repo; the browser tool surface fails closed rather than
//! faking a vault, so only those public contracts are asserted here.

use hermes_tools::browser::{browser_schema, Browser};
use serde_json::json;

#[test]
fn browser_schema_declares_openai_style_parameters() {
    let schema = browser_schema();
    assert_eq!(schema["name"], "browser");
    assert_eq!(schema["parameters"]["type"], "object");
    assert!(schema["parameters"]["properties"].is_object());
    assert_eq!(schema["parameters"]["required"], json!(["action"]));
    assert_eq!(schema["parameters"]["additionalProperties"], false);
}

#[test]
fn browser_tool_never_fakes_vault_results() {
    // Upstream vault tools must not return secrets in listings; here there is
    // no backend at all, so every call is a typed unavailability failure.
    for action in [
        "browser_vault_list",
        "browser_vault_unlock",
        "browser_vault_fill",
        "browser_vault_save_login",
        "browser_vault_enter_code",
    ] {
        let error = Browser::execute(action).expect_err("vault tool must fail closed");
        let message = error.to_string();
        assert!(message.contains("browser unavailable"), "{message}");
        assert!(!message.contains("password"));
    }
}

#[test]
fn vault_actions_are_not_published_as_real_tools() {
    // Upstream: test_every_vault_tool_is_in_the_browser_toolset. Until a real
    // backend lands, the browser schema exposes no vault action enum at all.
    let schema = browser_schema();
    let actions = schema["parameters"]["properties"]["action"].clone();
    assert!(actions.get("enum").is_none());
}
