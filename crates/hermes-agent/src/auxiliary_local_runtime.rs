//! Bare llama.cpp aliases resolve only to the profile's managed local server.
//!
//! PARITY: `agent/auxiliary_local_runtime.py` @ a6d60ed. The source reads config
//! and the managed endpoint on every call; the two lookups are explicit fresh
//! inputs here, matching the crate's other dependency-safe seams. The endpoint
//! resolver itself (`hermes_cli.local_runtime.endpoint`) stays a higher layer.

/// Upstream `LLAMACPP_ALIASES` (`hermes_cli/local_runtime/endpoint.py` line 18).
const LLAMACPP_ALIASES: &[&str] = &["llamacpp", "llama.cpp", "llama-cpp"];

/// Resolve a bare llama.cpp provider alias to `(base_url, api_key)`.
///
/// `named_custom_provider` is the source's `_get_named_custom_provider(alias)`
/// lookup; `endpoint` is a fresh `resolve_llamacpp_endpoint(config)` result.
/// Callers re-resolve both on every call so a restarted server's new port/key
/// wins and a stopped one cannot fall through to a credentialed cloud provider.
///
/// `None` means the request is not a bare alias: an explicit base URL or a
/// configured provider entry keeps its normal resolution path. A bare alias
/// with no server returns an empty base URL with the keyless placeholder, the
/// "unavailable" signal the source callers check before building a client.
///
/// PARITY: agent/auxiliary_local_runtime.py lines 17-35.
pub fn bare_llamacpp_endpoint(
    provider: Option<&str>,
    base_url: Option<&str>,
    api_key: Option<&str>,
    named_custom_provider: bool,
    endpoint: Option<(&str, &str)>,
) -> Option<(String, String)> {
    let alias = provider.unwrap_or("").trim().to_ascii_lowercase();
    if !LLAMACPP_ALIASES.contains(&alias.as_str())
        || base_url.is_some_and(|url| !url.is_empty())
        || named_custom_provider
    {
        return None;
    }

    let (managed_url, managed_key) = endpoint.unwrap_or(("", ""));
    let resolved_key = match api_key.filter(|key| !key.is_empty()) {
        Some(key) => key,
        None if managed_key.is_empty() => "no-key-required",
        None => managed_key,
    };
    Some((managed_url.trim().to_owned(), resolved_key.to_owned()))
}
