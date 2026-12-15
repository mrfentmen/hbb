//! Parity tests for `agent/auxiliary_local_runtime.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_llamacpp_alias_managed_endpoint.py`: a bare alias
//! uses the managed endpoint or nothing, and follows the endpoint on every
//! lookup. The endpoint is supplied as a fresh input because the resolver and
//! process supervision live in the CLI layer, not this crate.

use hermes_agent::auxiliary_local_runtime::bare_llamacpp_endpoint;

// Tier: unit — mirrors test_fallback_resolution_uses_live_managed_server_or_nothing.
#[test]
fn bare_alias_uses_managed_server_key_and_trimmed_url() {
    for alias in [
        "llamacpp",
        " LLAMACPP ",
        "Llama.Cpp",
        "llama-cpp",
        " LLAMA-CPP ",
    ] {
        assert_eq!(
            bare_llamacpp_endpoint(
                Some(alias),
                None,
                None,
                false,
                Some((" http://127.0.0.1:18001/v1 ", "key-a")),
            ),
            Some(("http://127.0.0.1:18001/v1".into(), "key-a".into())),
            "{alias}"
        );
    }
}

// Tier: unit — mirrors the stopped-server half of the upstream fallback test.
#[test]
fn stopped_server_is_unavailable_not_a_cloud_fallback() {
    assert_eq!(
        bare_llamacpp_endpoint(
            Some("llamacpp"),
            None,
            Some("cloud-key-must-not-be-used"),
            false,
            None,
        ),
        Some(("".into(), "cloud-key-must-not-be-used".into()))
    );
    assert_eq!(
        bare_llamacpp_endpoint(Some("llamacpp"), None, None, false, None),
        Some(("".into(), "no-key-required".into()))
    );
}

// Tier: unit — mirrors test_cached_client_follows_managed_endpoint_restart.
#[test]
fn managed_endpoint_is_reread_on_every_call() {
    let first = bare_llamacpp_endpoint(
        Some("llama.cpp"),
        None,
        None,
        false,
        Some(("http://127.0.0.1:18001/v1", "key-a")),
    );
    let second = bare_llamacpp_endpoint(
        Some("llama.cpp"),
        None,
        None,
        false,
        Some(("http://127.0.0.1:18002/v1", "key-b")),
    );
    let stopped = bare_llamacpp_endpoint(Some("llama.cpp"), None, None, false, None);

    assert_eq!(
        first,
        Some(("http://127.0.0.1:18001/v1".into(), "key-a".into()))
    );
    assert_eq!(
        second,
        Some(("http://127.0.0.1:18002/v1".into(), "key-b".into()))
    );
    assert_eq!(stopped, Some(("".into(), "no-key-required".into())));
}

// Tier: unit — mirrors the source's `base_url` and named-provider early returns.
#[test]
fn explicit_endpoint_or_named_provider_keeps_normal_resolution() {
    let managed = Some(("http://127.0.0.1:18001/v1", "key-a"));
    assert_eq!(
        bare_llamacpp_endpoint(
            Some("llamacpp"),
            Some("https://cloud.example/v1"),
            Some("cloud-key"),
            false,
            managed,
        ),
        None
    );
    assert_eq!(
        bare_llamacpp_endpoint(Some("llamacpp"), None, None, true, managed),
        None
    );
    // Python treats an empty `base_url` as falsy: the alias still applies.
    assert_eq!(
        bare_llamacpp_endpoint(Some("llamacpp"), Some(""), None, false, managed),
        Some(("http://127.0.0.1:18001/v1".into(), "key-a".into()))
    );
}

// Tier: unit — mirrors the source's `api_key or endpoint key or placeholder` chain.
#[test]
fn key_precedence_follows_python_truthiness() {
    let managed = Some(("http://127.0.0.1:18001/v1", "endpoint-key"));
    assert_eq!(
        bare_llamacpp_endpoint(Some("llamacpp"), None, Some("caller-key"), false, managed),
        Some(("http://127.0.0.1:18001/v1".into(), "caller-key".into()))
    );
    assert_eq!(
        bare_llamacpp_endpoint(Some("llamacpp"), None, Some(""), false, managed),
        Some(("http://127.0.0.1:18001/v1".into(), "endpoint-key".into()))
    );
    assert_eq!(
        bare_llamacpp_endpoint(
            Some("llamacpp"),
            None,
            None,
            false,
            Some(("http://127.0.0.1:18001/v1", "")),
        ),
        Some(("http://127.0.0.1:18001/v1".into(), "no-key-required".into()))
    );
}

// Tier: unit — only the three bare aliases take the local route.
#[test]
fn other_providers_are_not_local_routes() {
    for provider in [
        None,
        Some(""),
        Some("custom"),
        Some("ollama"),
        Some("llama-cpp-extra"),
        Some("llamacpp:"),
    ] {
        assert_eq!(
            bare_llamacpp_endpoint(
                provider,
                None,
                None,
                false,
                Some(("http://127.0.0.1:18001/v1", "key-a")),
            ),
            None,
            "{provider:?}"
        );
    }
}
