//! Rust parity tests for `utils.urls` @ a6d60ed.
//!
//! // PARITY: utils/urls.py @ a6d60ed
//! // PARITY: tests/utils/test_base_url_hostname.py @ a6d60ed
//! // PARITY: tests/utils/test_utils_atomic_roundtrip_yaml_save.py @ a6d60ed (facade users)

use hermes_utils::{
    base_url_host_matches, base_url_hostname, base_url_origin, base_url_path, same_base_url_origin,
};

// TIER: unit — hostname: bare hosts, ports, trailing dots and suffix lookalikes.
// PARITY: tests/utils/test_base_url_hostname.py @ a6d60ed
#[test]
fn unit_base_url_hostname_contract() {
    assert_eq!(base_url_hostname(""), "");
    assert_eq!(base_url_hostname("   "), "");
    assert_eq!(base_url_hostname("api.openai.com"), "api.openai.com");
    assert_eq!(base_url_hostname("api.openai.com/v1"), "api.openai.com");
    assert_eq!(
        base_url_hostname("https://api.openai.com./v1"),
        "api.openai.com"
    );
    assert_eq!(
        base_url_hostname("https://api.openai.com.example/v1"),
        "api.openai.com.example"
    );
    assert_eq!(
        base_url_hostname("https://api.openai.com:443/v1"),
        "api.openai.com"
    );
}

// TIER: unit — path is lowercased, trailing slashes removed, bare host has empty path.
// PARITY: utils/urls.py::base_url_path @ a6d60ed
#[test]
fn unit_base_url_path_contract() {
    assert_eq!(base_url_path(""), "");
    assert_eq!(base_url_path("api.openai.com"), "");
    assert_eq!(base_url_path("https://example.com/V1/"), "/v1");
    assert_eq!(base_url_path("api.openai.com/v1/"), "/v1");
}

// TIER: unit — origin is scheme + hostname + effective port, defaults 443/80.
// PARITY: utils/urls.py::base_url_origin @ a6d60ed
#[test]
fn unit_base_url_origin_contract() {
    assert_eq!(
        base_url_origin("https://example.com/v1"),
        ("https".to_string(), "example.com".to_string(), 443)
    );
    assert_eq!(
        base_url_origin("http://example.com:8080/v1"),
        ("http".to_string(), "example.com".to_string(), 8080)
    );
    assert_eq!(
        base_url_origin("example.com/v1"),
        (String::new(), "example.com".to_string(), 0)
    );
    assert_eq!(base_url_origin(""), (String::new(), String::new(), 0));
}

// TIER: unit — same-origin check powers credential reuse; host-only or path equality is not enough.
// PARITY: utils/urls.py::same_base_url_origin @ a6d60ed
#[test]
fn unit_same_base_url_origin_contract() {
    assert!(same_base_url_origin(
        "https://example.com/v1",
        "https://example.com:443/other"
    ));
    assert!(!same_base_url_origin(
        "https://example.com/v1",
        "http://example.com/v1"
    ));
    assert!(!same_base_url_origin(
        "https://example.com/v1",
        "https://other.example/v1"
    ));
    assert!(!same_base_url_origin("", ""));
    assert!(!same_base_url_origin(
        "https://example.com",
        "https://example.com:8443"
    ));
}

// TIER: unit — host matching is exact-host/subdomain, never a substring match.
// PARITY: tests/utils/test_base_url_hostname.py @ a6d60ed
#[test]
fn unit_host_matching_rejects_substrings() {
    assert!(base_url_host_matches(
        "https://openrouter.ai/api/v1",
        "openrouter.ai"
    ));
    assert!(base_url_host_matches(
        "https://api.moonshot.ai/v1",
        "moonshot.ai"
    ));
    for (base, domain) in [
        ("https://evil.test/moonshot.ai/v1", "moonshot.ai"),
        ("https://moonshot.ai.evil/v1", "moonshot.ai"),
        ("https://fake-openrouter.ai/v1", "openrouter.ai"),
        ("http://127.0.0.1:9000/ollama.com/v1", "ollama.com"),
        ("http://ollama.com.attacker.test:9000/v1", "ollama.com"),
        ("", "openrouter.ai"),
    ] {
        assert!(!base_url_host_matches(base, domain), "{base} / {domain}");
    }
}
