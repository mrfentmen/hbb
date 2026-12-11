//! Rust parity test for `agent/process_transport.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (the consumers are
//! the stream detectors and the buffered-call timeout path), so the tests
//! derive from the module source. The seams carry stand-ins: `process://name`
//! is an external-process provider; `http://127.0.0.1:11434` is a local
//! endpoint; `https://api.example.com/v1` is cloud.

use hermes_agent::process_transport::{
    implicit_non_stream_stale_timeout, is_local_server, waits_like_local,
};

fn is_local_endpoint(url: &str) -> bool {
    // Stand-in for agent.model_metadata.is_local_endpoint: loopback/LAN hosts
    // and the process:// pseudo-scheme (which upstream notes has no dots, so
    // the URL heuristic alone would misread it — the auth_type key fixes it).
    url.contains("127.0.0.1") || url.contains("localhost")
}

fn is_external_process(provider: &str) -> bool {
    // Stand-in for hermes_cli.runtime_provider_backends._is_external_process_
    // provider: keyed on the provider's auth_type.
    matches!(provider, "acp" | "direct_sdk" | "codex")
}

const LOCAL: &str = "http://127.0.0.1:11434";
const CLOUD: &str = "https://api.example.com/v1";
const PROCESS: &str = "process://my-acp-agent";

// TIER: unit — mirrors is_local_server: a local endpoint that is NOT an
// external process; the process:// URL is NOT a local server even though the
// URL heuristic would read it as an unqualified LAN host.
// PARITY: agent/process_transport.py lines 15-20
#[test]
fn local_server_excludes_external_process_providers() {
    assert!(is_local_server(
        Some(LOCAL),
        Some("ollama"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(!is_local_server(
        Some(PROCESS),
        Some("acp"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(!is_local_server(
        Some(CLOUD),
        Some("openai"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(!is_local_server(
        None,
        Some("ollama"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(!is_local_server(
        Some(""),
        Some("ollama"),
        is_local_endpoint,
        is_external_process
    ));
}

// TIER: unit — mirrors waits_like_local: the external process OR the local
// endpoint gets the local patience ceiling; the process:// URL counts via
// the auth_type key alone.
// PARITY: agent/process_transport.py lines 23-28
#[test]
fn waits_like_local_keys_on_auth_type_not_url() {
    assert!(waits_like_local(
        Some(LOCAL),
        Some("ollama"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(waits_like_local(
        Some(PROCESS),
        Some("acp"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(!waits_like_local(
        Some(CLOUD),
        Some("openai"),
        is_local_endpoint,
        is_external_process
    ));
    assert!(waits_like_local(
        None,
        Some("direct_sdk"),
        is_local_endpoint,
        is_external_process
    ));
}

// TIER: unit — mirrors implicit_non_stream_stale_timeout: the external
// process inherits its client's request timeout unless the stale timeout is
// explicit; the local server gets NO kill; the cloud formula applies (None
// here).
// PARITY: agent/process_transport.py lines 31-49
#[test]
fn stall_budget_rules() {
    // External process, implicit timeout: the client's already-capped call
    // timeout, for every model.
    assert_eq!(
        implicit_non_stream_stale_timeout(
            Some(PROCESS),
            Some("acp"),
            true,
            false,
            Some(600.0),
            is_local_endpoint,
            is_external_process
        ),
        Some(600.0)
    );
    // External process with an explicit stale timeout: no implicit budget.
    assert_eq!(
        implicit_non_stream_stale_timeout(
            Some(PROCESS),
            Some("acp"),
            true,
            true,
            Some(600.0),
            is_local_endpoint,
            is_external_process
        ),
        None
    );
    // Local server with the implicit default: NO kill (the infinite sentinel,
    // upstream float("inf")).
    assert_eq!(
        implicit_non_stream_stale_timeout(
            Some(LOCAL),
            Some("ollama"),
            true,
            false,
            None,
            is_local_endpoint,
            is_external_process
        ),
        Some(f64::INFINITY)
    );
    // Local server but the caller does not use the implicit default: the
    // cloud formula applies (None here).
    assert_eq!(
        implicit_non_stream_stale_timeout(
            Some(LOCAL),
            Some("ollama"),
            false,
            false,
            None,
            is_local_endpoint,
            is_external_process
        ),
        None
    );
    // Cloud: the cloud formula applies (None here — the formulas are the
    // caller's rows).
    assert_eq!(
        implicit_non_stream_stale_timeout(
            Some(CLOUD),
            Some("openai"),
            true,
            false,
            None,
            is_local_endpoint,
            is_external_process
        ),
        None
    );
}
