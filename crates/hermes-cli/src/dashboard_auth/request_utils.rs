//! Request-level helpers shared by the auth routes and both middlewares.
//!
//! PARITY: `hermes_cli/dashboard_auth/request_utils.py` @ a6d60ed (whole
//! module, 169 lines). Transport-neutral by design: header values and the
//! request URL cross the seam as plain values (`Request` is the FastAPI
//! surface), `unreachable_detail` is the status+body shape the HTTP layer
//! renders, and `scan_session_providers` runs a caller-supplied sync closure
//! across the registry (async callers run it in a threadpool upstream).
//!
//! `cookie_origin_is_allowed` takes a [`CookieOriginRequest`] value plus the
//! web server's accepted-host predicate; upstream reads the same fields off
//! the Starlette request and imports `_is_accepted_host` from `web_server`
//! (a separate unported row).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::base::{DashboardAuthProvider, ProviderError};
use super::registry::list_session_providers;

/// Paths a post-login redirect must never land on: the auth flow itself
/// (would loop) and any `/api/*` target (raw JSON in the address bar,
/// indistinguishable from a weaponised redirect).
///
/// PARITY: `_NEXT_DENY_PREFIXES` (upstream lines 14-16).
pub const NEXT_DENY_PREFIXES: &[&str] = &["/login", "/auth/", "/api/auth/"];

/// The peer address, or `""`.
///
/// Never parse client-supplied `X-Forwarded-For` here: direct clients can
/// spoof it. Trusted proxy normalization belongs upstream, where the server
/// may rewrite `request.client` only for operator-configured trusted peers.
///
/// PARITY: `client_ip` (upstream lines 19-26).
pub fn client_ip(peer_host: Option<&str>) -> String {
    peer_host.unwrap_or("").to_string()
}

/// `Authorization: Bearer <token>` value (scheme case-insensitive), or
/// `""`.
///
/// PARITY: `extract_bearer` (upstream lines 29-34).
pub fn extract_bearer(authorization_header: &str) -> String {
    let mut parts = authorization_header.splitn(2, ' ');
    match (parts.next(), parts.next()) {
        (Some(scheme), Some(token)) if scheme.trim().eq_ignore_ascii_case("bearer") => {
            token.trim().to_string()
        }
        _ => String::new(),
    }
}

/// One serialized HTTP origin: scheme, lowercase hostname, effective port.
type HttpOrigin = (String, String, u16);

/// Parse one serialized HTTP origin, never an opaque or URL-like origin.
///
/// PARITY: `_http_origin` (upstream lines 37-53).
fn http_origin(value: &str) -> Option<HttpOrigin> {
    if value.is_empty()
        || value.chars().any(|c| {
            (c as u32) <= 32 || (c as u32) >= 127 || matches!(c, '\\' | ',' | '?' | '#' | '%')
        })
    {
        return None;
    }
    let (scheme, rest) = value.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (rest, ""),
    };
    if !path.is_empty() || authority.is_empty() || authority.ends_with(':') {
        return None;
    }
    if authority.contains('@') {
        return None; // username/password present
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped.find(']')?;
        let host = &stripped[..end];
        if host.is_empty() {
            return None;
        }
        let after = &stripped[end + 1..];
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':')?)
        };
        (host.to_ascii_lowercase(), port)
    } else {
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        if host.is_empty() {
            return None;
        }
        (host.to_ascii_lowercase(), port)
    };
    let port = match port {
        Some(port) => port.parse::<u16>().ok()?,
        None if scheme == "https" => 443,
        None => 80,
    };
    Some((scheme, host, port))
}

/// Everything `cookie_origin_is_allowed` reads off the Starlette request.
pub struct CookieOriginRequest<'a> {
    /// `request.app.state.bound_host`.
    pub bound_host: Option<&'a str>,
    /// The request's `Host` header.
    pub host_header: &'a str,
    /// `request.app.state.trusted_public_hosts`.
    pub trusted_public_hosts: &'a [String],
    /// `bool(request.app.state.loopback_companion)`.
    pub loopback_companion: bool,
    /// Every `Origin` header value, in order.
    pub origins: &'a [&'a str],
    /// Every `Sec-Fetch-Site` header value, in order.
    pub fetch_sites: &'a [&'a str],
    /// The request's own URL (used when no public URL is declared).
    pub request_url: &'a str,
    /// `resolve_public_url(request.app.state)`, or `""`.
    pub public_url: &'a str,
}

/// The web server's `_is_accepted_host(host, bound_host, trusted, loopback)`
/// predicate, injected so this module stays transport-neutral.
pub type AcceptedHostPredicate<'a> = dyn Fn(&str, &str, &[String], bool) -> bool + 'a;

/// Cookie writes must come from the listener's own origin, not just its site.
///
/// The gate asks only where the surface policy says so
/// (`SurfacePolicy.own_origin_cookie_writes`). A write without Origin passes
/// only in a shape no page can produce (native Desktop's own requests), and
/// only after the Host guard. With an Origin, `Sec-Fetch-Site` decides when
/// present; a browser without Fetch Metadata falls back to comparing Origin
/// with the public-URL authority, otherwise the request's own URL.
///
/// PARITY: `cookie_origin_is_allowed` (upstream lines 56-95). The
/// `_is_accepted_host` import crosses the seam as a closure.
pub fn cookie_origin_is_allowed(
    request: &CookieOriginRequest<'_>,
    is_accepted_host: &AcceptedHostPredicate<'_>,
) -> bool {
    if let Some(bound_host) = request.bound_host {
        if !bound_host.is_empty()
            && !is_accepted_host(
                request.host_header,
                bound_host,
                request.trusted_public_hosts,
                request.loopback_companion,
            )
        {
            return false;
        }
    }
    if request.origins.is_empty() {
        // Electron's net.request sends Sec-Fetch-Site: none to https and
        // loopback, and no Fetch Metadata to plain http. Pages attach Origin
        // to every non-GET and keep none for typed GETs.
        return request.fetch_sites.is_empty()
            || (request.fetch_sites.len() == 1 && request.fetch_sites[0] == "none");
    }
    let origin = if request.origins.len() == 1 {
        http_origin(request.origins[0])
    } else {
        None
    };
    let Some(origin) = origin else {
        return false;
    };
    if !request.fetch_sites.is_empty() {
        return request.fetch_sites.len() == 1 && request.fetch_sites[0] == "same-origin";
    }
    let target = if request.public_url.is_empty() {
        request.request_url
    } else {
        request.public_url
    };
    let Some((scheme, rest)) = target.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    match http_origin(&format!("{scheme}://{authority}")) {
        Some(target) => origin == target,
        None => false,
    }
}

/// Root-relative path a browser cannot resolve off-origin: no `//` lead, no
/// backslash, no control character (WHATWG collapses `\` to `/` and strips
/// tab/CR/LF before parsing).
///
/// PARITY: `is_same_origin_path` (upstream lines 98-102).
pub fn is_same_origin_path(path: &str) -> bool {
    if !path.starts_with('/') || path.starts_with("//") {
        return false;
    }
    !path.contains('\\') && !path.chars().any(|ch| (ch as u32) < 0x20 || ch == '\u{7f}')
}

/// Same-origin post-login target: rejects non-relative and protocol-relative
/// (`//evil`) values, the backslash/control forms browsers normalise into
/// them, the auth routes themselves, and every `/api` path.
///
/// PARITY: `is_safe_next_path` (upstream lines 106-122).
pub fn is_safe_next_path(path: &str) -> bool {
    if !is_same_origin_path(path) {
        return false;
    }
    if NEXT_DENY_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(prefix))
    {
        return false;
    }
    !(path == "/api" || path.starts_with("/api/"))
}

/// Cookie Max-Age for the access token: seconds to `exp`, floored at 60.
///
/// PARITY: `access_token_max_age` (upstream lines 125-127).
pub fn access_token_max_age(expires_at: i64, now_unix: i64) -> i64 {
    60.max(expires_at.saturating_sub(now_unix))
}

/// Current unix time (the `time.time()` call site, explicit for tests).
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 503 body for a transient IDP/backing-store outage (never a forced
/// re-login). The HTTP layer renders this as JSON with status 503.
///
/// PARITY: `unreachable_response` (upstream lines 130-132).
pub fn unreachable_detail(provider_name: &str) -> String {
    format!("Auth provider {provider_name:?} unreachable")
}

/// HTTP status for [`unreachable_detail`].
pub const UNREACHABLE_STATUS: u16 = 503;

/// Outcome of scanning one provider.
pub enum ScanOutcome<T> {
    /// A definitive answer — stop scanning and return it.
    Done(T),
    /// This candidate rejects the credential — try the next provider.
    Next,
    /// This candidate is unreachable — remember and continue.
    Unreachable,
}

/// Run a closure across the session providers; first definitive answer
/// or `None`.
///
/// The hinted provider goes first (stable sort; a stale/unknown hint leaves
/// registration order intact). An unreachable provider must NOT abort the
/// chain — the credential may belong to a different, reachable provider; if
/// nothing else succeeds, `Err(ProviderError)` so the caller answers 503
/// instead of forcing a re-login.
///
/// PARITY: `scan_session_providers` (upstream lines 135-169). The
/// `swallow`/`on_swallow`/`on_unreachable` hooks fold into [`ScanOutcome`]:
/// swallowed exceptions are `Next`, unreachable is `Unreachable`.
pub fn scan_session_providers<T>(
    provider_hint: Option<&str>,
    mut call: impl FnMut(&Arc<dyn DashboardAuthProvider>) -> ScanOutcome<T>,
) -> Result<Option<T>, ProviderError> {
    let mut providers = list_session_providers();
    if let Some(hint) = provider_hint {
        if !hint.is_empty() {
            providers.sort_by_key(|p| p.name() != hint);
        }
    }
    let mut unreachable: Option<String> = None;
    for provider in &providers {
        match call(provider) {
            ScanOutcome::Done(value) => return Ok(Some(value)),
            ScanOutcome::Next => continue,
            ScanOutcome::Unreachable => {
                log::warn!(
                    "dashboard-auth: provider {:?} unreachable during scan",
                    provider.name()
                );
                if unreachable.is_none() {
                    unreachable = Some(provider.name().to_string());
                }
            }
        }
    }
    match unreachable {
        Some(name) => Err(ProviderError(name)),
        None => Ok(None),
    }
}
