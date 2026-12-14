//! Tools URL safety shim, ported from `tools/url_safety.py` @ a6d60ed.
//!
//! Upstream is a 34-line shim: it forwards every public name to
//! `utils/url_safety.py` (694 lines, the SSRF guard). The real verdicts
//! already live in [`hermes_utils::url_safety`]; this module forwards tools
//! callers there, mirroring upstream's `globals().update(...)` import.
//!
//! Chosen name: `url_safety` (the inventory leaf name; no collision in this
//! crate — `file_safety.rs` is a distinct module).
//!
//! PORT SEAMS (inherited from `hermes_utils::url_safety`; see its docs):
//! - Policy arrives as [`UrlPolicy`], not from config or the managed scope;
//!   [`policy_from_inputs`] applies the same precedence upstream resolves
//!   itself. [`UrlPolicy::from_process`] covers callers without a scope.
//! - DNS sits behind [`DnsResolver`]; [`StdResolver`] uses the OS, tests
//!   inject answers the way upstream patches `socket.getaddrinfo`.
//! - `async_is_safe_url` has no separate API: verdicts are sync and pure; an
//!   async caller runs them on its own executor.
//! - `create_ssrf_safe_[async_]client`, the `_SSRFGuarded*Backend` pair, and
//!   the `_origin_scope` / `_install_ssrf_guard_*` helpers have no Rust
//!   analog (no httpx/httpcore here). The transport lane calls
//!   [`resolved_http_connect_ips`] at connect time instead.

use std::net::IpAddr;

pub use hermes_utils::url_safety::{
    DnsResolver, StdResolver, SsrfConnectionBlocked, UrlPolicy, DEFAULT_USER_AGENT,
    MAX_SSRF_CONNECT_IPS,
};

/// PARITY: `utils/url_safety.py::_proxy_is_configured` — any proxy env set.
pub fn proxy_is_configured() -> bool {
    hermes_utils::url_safety::proxy_is_configured()
}

/// PARITY: `utils/url_safety.py::_resolve_allow_private_urls` plus the
/// managed-scope pin — same precedence over caller-supplied values.
pub fn policy_from_inputs(
    managed: Option<&str>,
    env: Option<&str>,
    security: Option<&str>,
    legacy: Option<&str>,
    fake_ranges: &[String],
    proxy_configured: bool,
) -> UrlPolicy {
    hermes_utils::url_safety::policy_from_inputs(
        managed,
        env,
        security,
        legacy,
        fake_ranges,
        proxy_configured,
    )
}

/// PARITY: `utils/url_safety.py::_is_always_blocked_ip` — cloud metadata only.
pub fn is_always_blocked_ip(ip: IpAddr) -> bool {
    hermes_utils::url_safety::is_always_blocked_ip(ip)
}

/// PARITY: `utils/url_safety.py::_is_blocked_ip` — private/internal/reserved.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    hermes_utils::url_safety::is_blocked_ip(ip)
}

/// PARITY: `utils/url_safety.py::is_safe_url` — full pre-flight verdict.
pub fn is_safe_url_with(url: &str, policy: &UrlPolicy, resolver: &dyn DnsResolver) -> bool {
    hermes_utils::url_safety::is_safe_url_with(url, policy, resolver)
}

/// PARITY: `utils/url_safety.py::is_always_blocked_url` — metadata floor only.
pub fn is_always_blocked_url_with(url: &str, resolver: &dyn DnsResolver) -> bool {
    hermes_utils::url_safety::is_always_blocked_url_with(url, resolver)
}

/// PARITY: `is_safe_url` with the process policy and the OS resolver.
pub fn is_safe_url(url: &str) -> bool {
    hermes_utils::url_safety::is_safe_url(url)
}

/// PARITY: `is_always_blocked_url` with the OS resolver.
pub fn is_always_blocked_url(url: &str) -> bool {
    hermes_utils::url_safety::is_always_blocked_url(url)
}

/// PARITY: `utils/url_safety.py::_resolved_http_connect_ips` — connect-time
/// re-resolve; every answer validated, dialable list capped at
/// [`MAX_SSRF_CONNECT_IPS`].
pub fn resolved_http_connect_ips(
    host: &str,
    port: u16,
    scheme: &str,
    policy: &UrlPolicy,
    resolver: &dyn DnsResolver,
) -> Result<Vec<String>, SsrfConnectionBlocked> {
    hermes_utils::url_safety::resolved_http_connect_ips(host, port, scheme, policy, resolver)
}

/// PARITY: `utils/url_safety.py::normalize_url_for_request` (IRI to URI).
pub fn normalize_url_for_request(url: &str) -> String {
    hermes_utils::url_safety::normalize_url_for_request(url)
}

/// PARITY: `utils/url_safety.py::redirect_target_from_response` — `Location`
/// first, `next_request` fallback, `None` when not a redirect.
pub fn redirect_target_from_response(
    is_redirect: bool,
    location: Option<&str>,
    response_url: &str,
    next_request_url: Option<&str>,
) -> Option<String> {
    hermes_utils::url_safety::redirect_target_from_response(
        is_redirect,
        location,
        response_url,
        next_request_url,
    )
}
