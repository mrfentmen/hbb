//! PARITY: `plugins/platforms/matrix/session_proxy.py` @ `a6d60ed` (21 LOC).
//!
//! The proxy a Matrix `ClientSession` actually uses, for error redaction.
//! The upstream module reads the environment through the gateway base helper;
//! this crate reads no environment, so the caller supplies the resolved
//! environment proxy and whether an aiohttp SOCKS connector is installed.
//! Checks deferred — agent execution disabled (RULES §0.1).

/// True when `proxy_url` uses a `socks*` scheme (scheme case-insensitive).
pub fn is_socks_proxy(proxy_url: &str) -> bool {
    proxy_url
        .split("://")
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .starts_with("socks")
}

/// Upstream `matrix_redaction_proxy`: the configured proxy the session dials,
/// else the environment proxy a `trust_env` session reads after a SOCKS
/// fallback (no connector installed) or when no proxy was configured.
pub fn matrix_redaction_proxy(
    proxy_url: Option<&str>,
    socks_connector_available: bool,
    env_proxy: Option<&str>,
) -> Option<String> {
    let configured = proxy_url.filter(|url| !url.is_empty());
    if let Some(url) = configured {
        if !(is_socks_proxy(url) && !socks_connector_available) {
            return Some(url.to_string());
        }
    }
    env_proxy.map(str::to_string)
}
