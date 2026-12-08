//! External-process providers (DirectSDK, ACP agents) versus local inference
//! servers.
//!
//! PARITY: `agent/process_transport.py` @ a6d60ed (whole module, lines 1-49).
//! An external-process provider's `process://<name>` base URL has no dots, so
//! `is_local_endpoint` reads it as an unqualified LAN host. It is a hosted
//! model behind a child process: there is no shared server slot to wait out
//! and no local server to probe (#129153). It does keep a local server's
//! patience, because the child is silent until the model's first token.
//! Every rule here is keyed on the provider's `auth_type`, never on the URL.
//!
//! Seams: `is_local_endpoint` (`agent.model_metadata`'s row) and
//! `_is_external_process_provider` (`hermes_cli.runtime_provider_backends`'s
//! row) arrive as closures; the stall budget's inputs
//! (`_stale_timeout_is_explicit`, `_resolved_api_call_timeout`,
//! `cap_to_run_budget`) arrive as the caller's values — the config and
//! timeout formulas are those rows' contracts.

/// A local or LAN HTTP server: one request slot, Ollama/llama.cpp probes,
/// local-server copy.
///
/// PARITY: `is_local_server` (upstream lines 15-20): a truthy base_url that
/// `is_local_endpoint` accepts, and NOT an external-process provider.
pub fn is_local_server(
    base_url: Option<&str>,
    provider: Option<&str>,
    is_local_endpoint: impl Fn(&str) -> bool,
    is_external_process_provider: impl Fn(&str) -> bool,
) -> bool {
    let Some(base_url) = base_url.filter(|url| !url.is_empty()) else {
        return false;
    };
    is_local_endpoint(base_url)
        && !is_external_process_provider(provider.unwrap_or(""))
}

/// Silent for minutes before the first token, so the stream detectors use the
/// local ceiling.
///
/// PARITY: `waits_like_local` (upstream lines 23-28): an external-process
/// provider, OR a truthy base_url that is a local endpoint.
pub fn waits_like_local(
    base_url: Option<&str>,
    provider: Option<&str>,
    is_local_endpoint: impl Fn(&str) -> bool,
    is_external_process_provider: impl Fn(&str) -> bool,
) -> bool {
    is_external_process_provider(provider.unwrap_or(""))
        || base_url.is_some_and(|url| {
            !url.is_empty() && is_local_endpoint(url)
        })
}

/// The buffered-call stall budget when the cloud formula does not apply, else
/// none.
///
/// PARITY: `implicit_non_stream_stale_timeout` (upstream lines 31-49). An
/// external process with nothing explicit configured gets the request timeout
/// its client is already given, for every model: reasoning floors (240s for
/// opus) are for HTTP gateways that idle-kill (#149555). The bound stays
/// finite because a client blocked writing a prompt to a child that stopped
/// reading never reaches its own deadline (ACP). A local server with nothing
/// configured gets NO kill — the infinite sentinel, exactly upstream's
/// `float("inf")`. `uses_implicit_default` is the caller's
/// `uses_implicit_default`; `explicit_stale_timeout` is
/// `agent._stale_timeout_is_explicit()`; `capped_api_call_timeout` is the
/// already-capped `cap_to_run_budget(agent, agent._resolved_api_call_timeout())`.
pub fn implicit_non_stream_stale_timeout(
    base_url: Option<&str>,
    provider: Option<&str>,
    uses_implicit_default: bool,
    explicit_stale_timeout: bool,
    capped_api_call_timeout: Option<f64>,
    is_local_endpoint: impl Fn(&str) -> bool,
    is_external_process_provider: impl Fn(&str) -> bool,
) -> Option<f64> {
    if is_external_process_provider(provider.unwrap_or("")) {
        if explicit_stale_timeout {
            return None;
        }
        return capped_api_call_timeout;
    }
    if uses_implicit_default
        && is_local_server(
            base_url,
            provider,
            is_local_endpoint,
            is_external_process_provider,
        )
    {
        return Some(f64::INFINITY);
    }
    None
}
