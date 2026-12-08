//! Parity oracles for `tools/managed_gateway_auth.py` @ a6d60ed.
//! Upstream tests: `tests/tools/test_managed_tool_gateway.py` (bearer-gate
//! cases) and `tests/tools/test_connectors_gateway_client.py` (scheme
//! misconfiguration fails closed).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use hermes_tools::managed_gateway_auth::{
    build_vendor_gateway_url, connector_gateway_origin, get_tool_gateway_scheme,
    is_managed_nous_gateway_url, managed_gateway_auth_headers,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn lock() -> Self {
        Self {
            _guard: ENV_LOCK.lock().unwrap(),
            saved: Vec::new(),
        }
    }
    fn set(mut self, key: &'static str, value: &str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::set_var(key, value);
        self
    }
    fn unset(mut self, key: &'static str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::remove_var(key);
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn clean_gateway_env() -> EnvGuard {
    EnvGuard::lock()
        .unset("TOOL_GATEWAY_URL")
        .unset("CONNECTOR_GATEWAY_URL")
        .unset("TOOL_GATEWAY_DOMAIN")
        .unset("TOOL_GATEWAY_SCHEME")
        .unset("TOOL_GATEWAY_USER_TOKEN")
}

#[test]
fn connector_origin_pins_deployed_connectors_host() {
    let _guard = clean_gateway_env()
        .set("TOOL_GATEWAY_DOMAIN", "nousresearch.com")
        .set("TOOL_GATEWAY_SCHEME", "https");
    assert_eq!(
        connector_gateway_origin().unwrap(),
        "https://connector-gateway.nousresearch.com"
    );
}

#[test]
fn tool_origin_honors_harness_override() {
    // TOOL_GATEWAY_URL pins the media origin (e2e harness loopback); the
    // bearer gate must accept exactly that origin.
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_URL", "http://127.0.0.1:3009/");
    assert_eq!(
        build_vendor_gateway_url("tool").unwrap(),
        "http://127.0.0.1:3009"
    );
    assert!(is_managed_nous_gateway_url(
        "http://127.0.0.1:3009/api/vendorx/generations",
        None
    ));
    assert!(!is_managed_nous_gateway_url(
        "https://tools.nousresearch.com/api/vendorx/generations",
        None
    ));
}

#[test]
fn connector_origin_honors_its_own_override() {
    // CONNECTOR_GATEWAY_URL moves the connectors origin without touching
    // the media origin.
    let _guard = clean_gateway_env()
        .set("CONNECTOR_GATEWAY_URL", "http://127.0.0.1:3009/")
        .set("TOOL_GATEWAY_DOMAIN", "nousresearch.com");
    assert_eq!(
        connector_gateway_origin().unwrap(),
        "http://127.0.0.1:3009"
    );
    assert_eq!(
        build_vendor_gateway_url("tool").unwrap(),
        "https://tool-gateway.nousresearch.com"
    );
    assert!(is_managed_nous_gateway_url(
        "http://127.0.0.1:3009/v1/connectors/search",
        None
    ));
}

#[test]
fn bearer_gate_accepts_both_deployed_hosts_only() {
    let _guard = clean_gateway_env()
        .set("TOOL_GATEWAY_DOMAIN", "nousresearch.com")
        .set("TOOL_GATEWAY_SCHEME", "https");
    for trusted in [
        "https://connector-gateway.nousresearch.com/v1/connectors/execute",
        "https://tool-gateway.nousresearch.com/api/vendorx/generations",
    ] {
        assert!(
            is_managed_nous_gateway_url(trusted, None),
            "trusted rejected: {trusted}"
        );
    }
    for untrusted in [
        "https://tools.nousresearch.com/v1/connectors/execute",
        "https://evil-connector-gateway.nousresearch.com.attacker.dev/v1/connectors",
        "https://connector-gateway.nousresearch.com.attacker.dev/v1/connectors",
        "http://connector-gateway.nousresearch.com/v1/connectors",
        "http://tool-gateway.nousresearch.com/api/vendorx/generations",
    ] {
        assert!(
            !is_managed_nous_gateway_url(untrusted, None),
            "untrusted accepted: {untrusted}"
        );
    }
}

#[test]
fn bearer_gate_rejects_blank_and_schemeless_input() {
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_DOMAIN", "nousresearch.com");
    for bad in ["", "   ", "no-scheme-here", "/just/a/path"] {
        assert!(!is_managed_nous_gateway_url(bad, None), "accepted: {bad:?}");
    }
}

#[test]
fn bearer_gate_uses_injected_builder() {
    let _guard = clean_gateway_env();
    let build = |label: &str| match label {
        "tool" => "https://tool.example.com".to_string(),
        "connector" => "https://connector.example.com".to_string(),
        _ => unreachable!(),
    };
    assert!(is_managed_nous_gateway_url(
        "https://tool.example.com/x",
        Some(&build)
    ));
    assert!(is_managed_nous_gateway_url(
        "https://connector.example.com/x",
        Some(&build)
    ));
    assert!(!is_managed_nous_gateway_url(
        "https://tool-gateway.nousresearch.com/x",
        Some(&build)
    ));
}

#[test]
fn misconfigured_scheme_fails_closed() {
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_SCHEME", "ftp");
    assert!(get_tool_gateway_scheme().is_err());
    assert!(connector_gateway_origin().is_err());
    assert!(!is_managed_nous_gateway_url(
        "https://tool-gateway.nousresearch.com/x",
        None
    ));
}

#[test]
fn auth_headers_empty_when_not_managed() {
    let _guard = clean_gateway_env()
        .set("TOOL_GATEWAY_DOMAIN", "nousresearch.com")
        .set("TOOL_GATEWAY_USER_TOKEN", "tok-123");
    let headers: HashMap<String, String> = managed_gateway_auth_headers(
        "https://attacker.dev/steal",
        None,
        Some(&|| Some("tok-123".to_string())),
        Some(&|| "test-agent".to_string()),
    );
    assert!(headers.is_empty());
}

#[test]
fn auth_headers_empty_without_token() {
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_DOMAIN", "nousresearch.com");
    let headers = managed_gateway_auth_headers(
        "https://tool-gateway.nousresearch.com/api/x",
        None,
        Some(&|| None),
        Some(&|| "test-agent".to_string()),
    );
    assert!(headers.is_empty());
    let blank = managed_gateway_auth_headers(
        "https://tool-gateway.nousresearch.com/api/x",
        None,
        Some(&|| Some("   ".to_string())),
        Some(&|| "test-agent".to_string()),
    );
    assert!(blank.is_empty());
}

#[test]
fn auth_headers_carry_bearer_and_user_agent() {
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_DOMAIN", "nousresearch.com");
    let headers = managed_gateway_auth_headers(
        "https://tool-gateway.nousresearch.com/api/vendorx/generations",
        None,
        Some(&|| Some("  tok-123  ".to_string())),
        Some(&|| "test-agent/1".to_string()),
    );
    assert_eq!(
        headers.get("Authorization").map(String::as_str),
        Some("Bearer tok-123")
    );
    assert_eq!(
        headers.get("User-Agent").map(String::as_str),
        Some("test-agent/1")
    );
}

#[test]
fn auth_headers_read_token_fresh_per_call() {
    // A rotating reader must be consulted on every call, never cached.
    let _guard = clean_gateway_env().set("TOOL_GATEWAY_DOMAIN", "nousresearch.com");
    let url = "https://connector-gateway.nousresearch.com/v1/connectors/execute";
    let first = managed_gateway_auth_headers(
        url,
        None,
        Some(&|| Some("tok-one".to_string())),
        Some(&|| "test-agent".to_string()),
    );
    let second = managed_gateway_auth_headers(
        url,
        None,
        Some(&|| Some("tok-two".to_string())),
        Some(&|| "test-agent".to_string()),
    );
    assert_eq!(
        first.get("Authorization").map(String::as_str),
        Some("Bearer tok-one")
    );
    assert_eq!(
        second.get("Authorization").map(String::as_str),
        Some("Bearer tok-two")
    );
}
