//! First-party gateway bearer trust, ported from
//! `tools/managed_gateway_auth.py` @ a6d60ed (75 LOC).
//!
//! Anything granting a URL extra trust — the gateway bearer, reading files
//! off disk to upload — must gate on [`is_managed_nous_gateway_url`], so an
//! arbitrary URL can never inherit it.
//!
//! PARITY: `connector_gateway_origin`, `is_managed_nous_gateway_url`, and
//! `managed_gateway_auth_headers` match the upstream observable contract:
//! both first-party surfaces (the `tool` media/vendor host and the
//! `connector` host) compare as exact `(scheme, netloc)` pairs, never as a
//! name or domain suffix. Auth headers are read fresh on every call; `{}` is
//! returned instead of raising when the URL is not managed or no token is
//! available.
//!
//! DEFERRED SEAMS (each fails closed to `{}` / `false`, exactly like the
//! upstream `except` / `None` paths):
//! - `tools.managed_tool_gateway.read_nous_access_token` (auth-store +
//!   OAuth refresh via `hermes_cli.auth`): unported. The default token reader
//!   covers the real `TOOL_GATEWAY_USER_TOKEN` env-override path; pass an
//!   explicit `token_reader` in tests to stand in for the store.
//! - `tools.managed_gateway_identity.user_agent` (`version_info` +
//!   `request_surface` + `os_family`): unported. The default pins the
//!   surface to `cli` and the version to this crate's `CARGO_PKG_VERSION`;
//!   pass an explicit provider to pin the identity string in tests.
//! - Upstream catches a raising `token_reader` (`except Exception: return
//!   {}`); Rust readers signal failure with `None` instead of raising.

use std::collections::HashMap;

/// Callable that builds a gateway origin for a vendor label (`"tool"`,
/// `"connector"`). Stands in for upstream's injectable `gateway_builder`.
pub type GatewayBuilder = dyn Fn(&str) -> String;

/// Callable that returns the current Nous access token, if any. Stands in
/// for upstream's injectable `token_reader`.
pub type TokenReader = dyn Fn() -> Option<String>;

/// Callable that returns the caller identity string. Stands in for
/// `tools.managed_gateway_identity.user_agent`.
pub type UserAgentProvider = dyn Fn() -> String;

/// Shared gateway domain when `TOOL_GATEWAY_DOMAIN` is unset.
pub const DEFAULT_TOOL_GATEWAY_DOMAIN: &str = "nousresearch.com";

/// Typed failure for a misconfigured gateway scheme. Upstream raises
/// `ValueError("TOOL_GATEWAY_SCHEME must be 'http' or 'https'")`; the
/// message text is preserved verbatim. Carries no URL or secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GatewayAuthError {
    #[error("TOOL_GATEWAY_SCHEME must be 'http' or 'https'")]
    InvalidScheme,
}

/// Configured shared gateway URL scheme (`http` or `https`).
///
/// PARITY: `tools/managed_tool_gateway.py::get_tool_gateway_scheme`.
pub fn get_tool_gateway_scheme() -> Result<String, GatewayAuthError> {
    let raw = std::env::var("TOOL_GATEWAY_SCHEME").unwrap_or_default();
    let scheme = raw.trim().to_lowercase();
    if scheme.is_empty() {
        return Ok("https".to_string());
    }
    if scheme == "http" || scheme == "https" {
        return Ok(scheme);
    }
    Err(GatewayAuthError::InvalidScheme)
}

/// Gateway origin for one vendor label.
///
/// PARITY: `tools/managed_tool_gateway.py::build_vendor_gateway_url`.
/// `<VENDOR>_GATEWAY_URL` (dashes become underscores, uppercased) pins the
/// full origin; otherwise `{scheme}://{vendor}-gateway.{domain}`.
pub fn build_vendor_gateway_url(vendor: &str) -> Result<String, GatewayAuthError> {
    let key = format!("{}_GATEWAY_URL", vendor.to_uppercase().replace('-', "_"));
    let explicit = std::env::var(&key).unwrap_or_default();
    let pinned = explicit.trim().trim_end_matches('/');
    if !pinned.is_empty() {
        return Ok(pinned.to_string());
    }
    let raw_domain = std::env::var("TOOL_GATEWAY_DOMAIN").unwrap_or_default();
    let domain = raw_domain.trim().trim_matches('/');
    let domain = if domain.is_empty() {
        DEFAULT_TOOL_GATEWAY_DOMAIN
    } else {
        domain
    };
    Ok(format!(
        "{}://{}-gateway.{}",
        get_tool_gateway_scheme()?,
        vendor,
        domain
    ))
}

/// Separate connector deployment origin; honors `CONNECTOR_GATEWAY_URL`.
///
/// PARITY: `tools/managed_gateway_auth.py::connector_gateway_origin`.
pub fn connector_gateway_origin() -> Result<String, GatewayAuthError> {
    build_vendor_gateway_url("connector")
}

/// `(scheme, netloc)` of a URL, lowercased scheme, verbatim netloc.
///
/// Returns `None` for values upstream's `urlsplit` rejects with
/// `ValueError` (unbalanced brackets, whitespace in the authority).
/// A URL without `://` yields an empty scheme, which callers treat as
/// "not managed", matching upstream's `bool(actual.scheme)` guard.
fn split_scheme_netloc(url: &str) -> Option<(String, String)> {
    let pos = url.find("://")?;
    let scheme_raw = &url[..pos];
    if scheme_raw.is_empty() {
        return Some((String::new(), String::new()));
    }
    let mut chars = scheme_raw.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !scheme_raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return None;
    }
    let rest = &url[pos + 3..];
    let netloc = rest
        .split(|c| c == '/' || c == '?' || c == '#')
        .next()
        .unwrap_or("");
    if netloc.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    if netloc.contains('[') || netloc.contains(']') {
        let open = netloc.find('[');
        let close = netloc.find(']');
        match (open, close) {
            (Some(o), Some(c)) if o < c => {}
            _ => return None,
        }
    }
    Some((scheme_raw.to_lowercase(), netloc.to_string()))
}

/// True when `url` is on one of the first-party gateway origins we build.
///
/// Both surfaces count: the media/on-origin-vendor host
/// (`build_vendor_gateway_url("tool")`) and the connectors host
/// ([`connector_gateway_origin`]). Each compares as an exact
/// `(scheme, netloc)` pair, so `evil-connector-gateway...attacker.dev`
/// and an `http` downgrade of a real host stay outside the set.
///
/// Blank input is `false`. A misconfigured scheme or an unparsable origin
/// is `false`, matching upstream's `except ValueError: return False`.
/// Never logs or returns the token.
pub fn is_managed_nous_gateway_url(
    url: &str,
    gateway_builder: Option<&GatewayBuilder>,
) -> bool {
    if url.trim().is_empty() {
        return false;
    }
    let mut expected: Vec<(String, String)> = Vec::with_capacity(2);
    for label in ["tool", "connector"] {
        let origin = match gateway_builder {
            Some(build) => build(label),
            None => match build_vendor_gateway_url(label) {
                Ok(origin) => origin,
                Err(_) => return false,
            },
        };
        match split_scheme_netloc(&origin) {
            Some(pair) => expected.push(pair),
            None => return false,
        }
    }
    let actual = match split_scheme_netloc(url.trim()) {
        Some(pair) => pair,
        None => return false,
    };
    if actual.0.is_empty() {
        return false;
    }
    expected.contains(&actual)
}

/// Default token probe: the real `TOOL_GATEWAY_USER_TOKEN` env override,
/// trimmed. The auth-store + refresh path is a deferred seam (see module
/// docs); it arrives via an explicit `token_reader`.
pub fn default_token_reader() -> Option<String> {
    let raw = std::env::var("TOOL_GATEWAY_USER_TOKEN").unwrap_or_default();
    let token = raw.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// Default caller identity. Upstream composes the agent version, the turn
/// surface, and the OS family; the surface is pinned to `cli` until the
/// gateway session context lands, so this never claims a live backend.
pub fn default_user_agent() -> String {
    let os = std::env::consts::OS;
    let family = match os {
        "macos" => "macos",
        "linux" => "linux",
        "windows" => "windows",
        _ => "unknown",
    };
    format!("hermes-agent/{} (cli; {})", env!("CARGO_PKG_VERSION"), family)
}

/// Live auth headers for a managed gateway URL, or empty when not managed.
///
/// Read fresh on every call: a Nous access token expires within the hour.
/// Returns empty instead of raising when no token is available, so a caller
/// can report "sign in" instead of sending an unauthenticated request.
/// Never logs the token.
pub fn managed_gateway_auth_headers(
    url: &str,
    gateway_builder: Option<&GatewayBuilder>,
    token_reader: Option<&TokenReader>,
    user_agent: Option<&UserAgentProvider>,
) -> HashMap<String, String> {
    if !is_managed_nous_gateway_url(url, gateway_builder) {
        return HashMap::new();
    }
    let token = match token_reader {
        Some(read) => read(),
        None => default_token_reader(),
    };
    let token = match token {
        Some(t) => t.trim().to_string(),
        None => return HashMap::new(),
    };
    if token.is_empty() {
        return HashMap::new();
    }
    let agent = match user_agent {
        Some(provider) => provider(),
        None => default_user_agent(),
    };
    let mut headers = HashMap::with_capacity(2);
    headers.insert("Authorization".to_string(), format!("Bearer {token}"));
    headers.insert("User-Agent".to_string(), agent);
    headers
}
