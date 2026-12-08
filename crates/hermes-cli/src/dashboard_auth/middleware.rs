//! Auth-gate middleware decision tables for the dashboard.
//!
//! PARITY: `hermes_cli/dashboard_auth/middleware.py` @ a6d60ed (whole
//! module, 385 lines). Transport-neutral by design: the FastAPI
//! `Request`/`Response` plumbing (middleware runner, cookie I/O, thread
//! pool) belongs to the web-server surface; every *decision* the gate
//! makes ports here as pure functions over explicit inputs, and the
//! gate flow itself ports as [`GateDecision`] — the web surface
//! executes it and performs the I/O.
//!
//! The PLUGIN-COMPAT block (upstream lines 232-251) is intentionally
//! unported: compat pointers are off limits in-tree
//! (`scripts/check_compat_pointers.py`).

use super::public_paths::is_public_api_path;
use super::request_utils::is_safe_next_path;

/// Prefix-matched bypass list: auth bootstrap routes and static asset
/// mounts. `/assets/` with the trailing slash matches
/// `/assets/foo.css` but not `/assetsleak`.
///
/// PARITY: `_GATE_PUBLIC_PREFIXES` (upstream lines 37-43).
pub const GATE_PUBLIC_PREFIXES: &[&str] = &[
    "/auth/login",
    "/auth/callback",
    "/auth/native/authorize",
    "/auth/native/token",
    "/auth/native/refresh",
    "/auth/password-login",
    "/auth/logout",
    "/login",
    "/api/auth/providers",
    "/api/mcp/oauth/callback/",
    "/webapp/gateway-connections/oauth/callback",
    "/assets/",
    "/favicon.ico",
    "/ds-assets/",
    "/fonts/",
    "/fonts-terminal/",
];

/// Page icons, matched exactly. Browsers fetch them without cookies, so
/// behind the gate they would hit the sign-in redirect and log a spurious
/// auto-SSO `login_start`.
///
/// PARITY: `_GATE_PUBLIC_ICONS` (upstream lines 48-50).
pub const GATE_PUBLIC_ICONS: &[&str] = &["/apple-touch-icon.png"];

/// `PUBLIC_API_PATHS` (shared with the legacy middleware) and the page
/// icons matched exactly so `/api/status` never exposes
/// `/api/status/extension`; `_GATE_PUBLIC_PREFIXES` prefix-matched.
///
/// PARITY: `_path_is_public` (upstream lines 53-58).
pub fn path_is_public(path: &str) -> bool {
    is_public_api_path(path)
        || GATE_PUBLIC_ICONS.contains(&path)
        || GATE_PUBLIC_PREFIXES
            .iter()
            .any(|p| path == *p || path.starts_with(p))
}

/// Methods that never write state, so the cookie-write origin check skips
/// them.
///
/// PARITY: `_SAFE_METHODS` (upstream line 75).
pub const SAFE_METHODS: &[&str] = &["GET", "HEAD", "OPTIONS", "TRACE"];

/// `Sec-Fetch-Site` verdicts naming a request another page made.
/// `same-site` is a sibling (another port or subdomain) that SameSite=Lax
/// still sends the session cookies from.
///
/// PARITY: `_OTHER_PAGE_FETCH_SITES` (upstream lines 82-84).
pub const OTHER_PAGE_FETCH_SITES: &[&str] = &["same-site", "cross-site"];

/// The header Hermes Desktop's "Session token" connection presents its
/// token in, and the provider that alone may verify it there.
///
/// PARITY: `_SESSION_TOKEN_HEADER` / `_SESSION_TOKEN_PROVIDER` (upstream
/// lines 139-141).
pub const SESSION_TOKEN_HEADER: &str = "x-hermes-session-token";
pub const SESSION_TOKEN_PROVIDER: &str = "session-token";

/// 403 detail for a cookie write from another origin (Webapp surfaces).
///
/// PARITY: `_CROSS_ORIGIN_WRITE_DETAIL` (upstream lines 72-73).
pub const CROSS_ORIGIN_WRITE_DETAIL: &str = "Cookie-authenticated writes must come from the Webapp's own origin. Behind a reverse proxy, set webapp.public_url to the URL the browser uses.";

/// 403 detail for a write the browser says another page made.
///
/// PARITY: `_OTHER_PAGE_WRITE_DETAIL` (upstream lines 78-79).
pub const OTHER_PAGE_WRITE_DETAIL: &str =
    "Cookie-authenticated writes must come from this dashboard's own page.";

/// The browser's own `Sec-Fetch-Site` verdict names another page. Pages
/// cannot set the header and the browser computes it against the URL it
/// addressed, so it holds behind any proxy; a request without Fetch
/// Metadata is not judged.
///
/// PARITY: `_browser_says_other_page` (upstream lines 92-99).
pub fn browser_says_other_page(values: &[&str]) -> bool {
    values.iter().any(|value| {
        let value = value.trim();
        OTHER_PAGE_FETCH_SITES
            .iter()
            .any(|site| value.eq_ignore_ascii_case(site))
    })
}

/// Why a cookie-authenticated write was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteRefusal {
    /// The Webapp requires the listener's own origin.
    CrossOrigin,
    /// The browser says another page made the request.
    OtherPage,
}

fn is_safe_method(method: &str) -> bool {
    SAFE_METHODS
        .iter()
        .any(|safe| method.eq_ignore_ascii_case(safe))
}

/// The refusal for a cookie write from the wrong page, or `None`. Where
/// writes must come from the listener's own origin, any other origin is
/// refused. Elsewhere a write the browser itself says another page made is
/// refused.
///
/// PARITY: `_cookie_write_refusal` (upstream lines 293-302).
pub fn cookie_write_refusal(
    method: &str,
    has_cookies: bool,
    own_origin: bool,
    other_page: bool,
    own_origin_allowed: bool,
) -> Option<WriteRefusal> {
    if !has_cookies || is_safe_method(method) {
        return None;
    }
    if own_origin && !own_origin_allowed {
        return Some(WriteRefusal::CrossOrigin);
    }
    if other_page {
        return Some(WriteRefusal::OtherPage);
    }
    None
}

/// Percent-encode a `next` target the way the gate does (`quote(...,
/// safe="")` — every reserved char encoded).
pub fn percent_encode_all(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// URL-encoded `next` value for the login redirect, or `""`. Only
/// same-origin paths outside the auth flow and `/api` are kept (query
/// preserved); dropped deep links fall back to the SPA's
/// `sessionStorage["hermes.lastLocation"]`.
///
/// PARITY: `_safe_next_target` (upstream lines 54-62).
pub fn safe_next_target(path: &str, query: &str) -> String {
    if path.is_empty() || !is_safe_next_path(path) {
        return String::new();
    }
    let target = if query.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{query}")
    };
    percent_encode_all(&target)
}

/// The login URL for unauthenticated requests: prefix + `/login` with
/// an optional encoded `next`.
pub fn login_url(prefix: &str, next_param: &str) -> String {
    if next_param.is_empty() {
        format!("{prefix}/login")
    } else {
        format!("{prefix}/login?next={next_param}")
    }
}

/// API routes → 401 JSON shape; HTML routes → 302 to `/login`.
/// fetch() follows a 302 opaquely into the cross-origin OAuth dance,
/// so API routes never get redirects; the SPA's 401 handler navigates
/// to `login_url` on `unauthenticated` / `session_expired`.
///
/// PARITY: `_unauth_response` (upstream lines 65-77).
#[derive(Debug, Clone, PartialEq)]
pub enum UnauthResponse {
    /// 401 JSON envelope for `/api/*` routes.
    Api {
        error: String,
        reason: String,
        login_url: String,
    },
    /// 302 redirect target for HTML routes.
    Redirect { location: String },
}

pub fn unauth_response(path: &str, prefix: &str, query: &str, reason: &str) -> UnauthResponse {
    let next_param = safe_next_target(path, query);
    let url = login_url(prefix, &next_param);
    if path.starts_with("/api/") {
        let expired = reason == "invalid_or_expired_session";
        UnauthResponse::Api {
            error: if expired {
                "session_expired".to_string()
            } else {
                "unauthenticated".to_string()
            },
            reason: reason.to_string(),
            login_url: url,
        }
    } else {
        UnauthResponse::Redirect { location: url }
    }
}

/// Auto-SSO decision inputs (explicit so the web surface supplies them).
pub struct SsoInputs<'a> {
    pub path: &'a str,
    /// Whether the one-shot loop-guard cookie is present.
    pub sso_attempt_present: bool,
    /// Names of registered session providers.
    pub session_providers: &'a [String],
    /// Whether the single provider is a password provider.
    pub single_is_password: bool,
    /// The single provider's name.
    pub single_name: &'a str,
}

/// 302 straight to `/auth/login` on an unauthenticated HTML load, or
/// `None`.
///
/// Only for a document load (not `/api/*`) when exactly one interactive
/// OAuth-style provider is registered (a password provider must render
/// the form) and the one-shot loop-guard cookie is absent — a present
/// marker means the portal had no session last time: clear it and fall
/// back to `/login` rather than ping-pong. Convenience, not a security
/// check.
///
/// PARITY: `_auto_sso_response` (upstream lines 80-107). The
/// `Some(ClearAndFallback)` arm carries the follow-up unauth response
/// the web surface must emit after clearing the marker.
#[derive(Debug, Clone, PartialEq)]
pub enum SsoDecision {
    /// Redirect to the provider's `/auth/login` (loop-guard must be set).
    Redirect { location: String },
    /// Marker present: clear it, then emit the inner unauth response.
    ClearAndFallback { fallback: Box<UnauthResponse> },
    /// No silent attempt (API route, or provider shape disallows it).
    None,
}

pub fn auto_sso_response(inputs: &SsoInputs<'_>, prefix: &str, query: &str) -> SsoDecision {
    if inputs.path.starts_with("/api/") {
        return SsoDecision::None;
    }
    if inputs.sso_attempt_present {
        let fallback = unauth_response(inputs.path, prefix, query, "no_cookie");
        return SsoDecision::ClearAndFallback {
            fallback: Box::new(fallback),
        };
    }
    if inputs.session_providers.len() != 1 || inputs.single_is_password {
        return SsoDecision::None;
    }
    let next_param = safe_next_target(inputs.path, query);
    let mut location = format!(
        "{prefix}/auth/login?provider={}",
        percent_encode_all(inputs.single_name)
    );
    if !next_param.is_empty() {
        location.push_str(&format!("&next={next_param}"));
    }
    SsoDecision::Redirect { location }
}

/// The gate's verdict for one request, in evaluation order. The web
/// surface performs the I/O each arm names.
///
/// PARITY: `gated_auth_middleware` (upstream lines 150-207) +
/// `_attempt_refresh` (lines 210-229) + `_serve_refreshed` (lines
/// 125-137) + `_session_expired_response` (lines 140-147).
#[derive(Debug, Clone, PartialEq)]
pub enum GateDecision {
    /// Gate disengaged (`auth_required` false) — pass through.
    PassThrough,
    /// Token-auth seam or public path already cleared it.
    AlreadyCleared,
    /// Verify this bearer against the provider stack (no cookies).
    VerifyBearer,
    /// Try the silent portal bounce before /login (no cookies at all).
    AttemptSso,
    /// Verify the deployment session token from `X-Hermes-Session-Token`.
    AttemptSessionToken,
    /// Cookie-authenticated write from another origin (403).
    RefuseCrossOriginWrite,
    /// Cookie-authenticated write the browser says another page made (403).
    RefuseOtherPageWrite,
    /// Webapp sign-in binding no longer holds: signed out.
    SignedOut,
    /// Verify this access token (with optional provider hint).
    VerifySession { provider_hint: Option<String> },
    /// AT missing/failed but RT present: rotate via the coalesced
    /// refresh, then serve transparently on success.
    AttemptRefresh,
    /// Refresh failed (or no RT): 401/redirect + clear dead cookies.
    SessionExpired,
    /// Provider unreachable: 503, cookies kept (uncertain, not rejected).
    Unreachable,
    /// Verified session: serve, stamping the provider hint when absent.
    ServeWithSession { stamp_provider_hint: bool },
}

/// The already-read request facts the gate branches on. Webapp binding,
/// plugin activation, origin policy and the session-token header cross as
/// booleans from their own (unported) modules.
pub struct GateInputs<'a> {
    pub auth_required: bool,
    pub plugin_activation_token: bool,
    pub token_authenticated: bool,
    pub native_http_principal: bool,
    pub path: &'a str,
    pub method: &'a str,
    pub bearer: Option<&'a str>,
    pub has_access_token: bool,
    pub has_refresh_token: bool,
    pub own_origin_writes: bool,
    pub browser_says_other_page: bool,
    pub cookie_origin_allowed: bool,
    pub webapp_applies: bool,
    pub webapp_binding_ok: bool,
    pub session_token_header_available: bool,
    pub provider_hint: Option<&'a str>,
}

/// Classify one request into its gate verdict, in upstream's branch order.
/// The web surface performs the I/O each arm names.
///
/// PARITY: the branch structure of `gated_auth_middleware` (upstream lines
/// 321-415).
pub fn classify_gate(inputs: &GateInputs<'_>) -> GateDecision {
    if !inputs.auth_required {
        return GateDecision::PassThrough;
    }
    if inputs.plugin_activation_token {
        return GateDecision::AlreadyCleared;
    }
    if inputs.token_authenticated || inputs.native_http_principal {
        return GateDecision::AlreadyCleared;
    }
    let own_origin = inputs.own_origin_writes;
    let other_page = !own_origin && inputs.browser_says_other_page;
    let cookie_logout = (own_origin || other_page) && inputs.path == "/auth/logout";
    if path_is_public(inputs.path) && !cookie_logout {
        return GateDecision::AlreadyCleared;
    }
    if inputs.bearer.is_some() {
        if cookie_logout {
            return GateDecision::PassThrough;
        }
        return GateDecision::VerifyBearer;
    }
    let has_cookies = inputs.has_access_token || inputs.has_refresh_token;
    match cookie_write_refusal(
        inputs.method,
        has_cookies,
        own_origin,
        other_page,
        inputs.cookie_origin_allowed,
    ) {
        Some(WriteRefusal::CrossOrigin) => return GateDecision::RefuseCrossOriginWrite,
        Some(WriteRefusal::OtherPage) => return GateDecision::RefuseOtherPageWrite,
        None => {}
    }
    if cookie_logout {
        return GateDecision::PassThrough;
    }
    if !inputs.has_access_token && !inputs.has_refresh_token {
        return if inputs.session_token_header_available {
            GateDecision::AttemptSessionToken
        } else {
            GateDecision::AttemptSso
        };
    }
    if inputs.webapp_applies && !inputs.webapp_binding_ok {
        return GateDecision::SignedOut;
    }
    if inputs.has_access_token {
        return GateDecision::VerifySession {
            provider_hint: inputs.provider_hint.map(str::to_string),
        };
    }
    GateDecision::AttemptRefresh
}

/// Request facts `peek_session` reads; every side effect stays with the
/// caller (no refresh, no cookie writes, no audit, no 401).
pub struct PeekInputs<'a> {
    pub bearer: Option<&'a str>,
    pub bearer_works_alone: bool,
    pub has_access_token: bool,
    pub has_refresh_token: bool,
    pub webapp_applies: bool,
    pub webapp_binding_ok: bool,
    pub session_token_header_available: bool,
    pub provider_hint: Option<&'a str>,
}

/// What `peek_session` should verify, or `None` for signed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekDecision {
    None,
    VerifyBearer,
    VerifySession { provider_hint: Option<String> },
    SessionTokenHeader,
}

/// The verified Session a request to a PUBLIC path carries, or `None`, with
/// the gate's own checks but none of its side effects. An expired or
/// unverifiable session reads as signed out.
///
/// PARITY: `peek_session` (upstream lines 182-211).
pub fn peek_session_decision(inputs: &PeekInputs<'_>) -> PeekDecision {
    if inputs.bearer.is_some() {
        return if inputs.bearer_works_alone {
            PeekDecision::VerifyBearer
        } else {
            PeekDecision::None
        };
    }
    if !inputs.has_access_token && !inputs.has_refresh_token {
        return if inputs.session_token_header_available {
            PeekDecision::SessionTokenHeader
        } else {
            PeekDecision::None
        };
    }
    if !inputs.has_access_token
        || (inputs.webapp_applies && !inputs.webapp_binding_ok)
    {
        return PeekDecision::None;
    }
    PeekDecision::VerifySession {
        provider_hint: inputs.provider_hint.map(str::to_string),
    }
}

/// Next step after the web surface attempted verification/refresh.
///
/// * `verified = Some(true)` → serve (stamp hint when the request had none).
/// * `verified = Some(false)`, RT present → refresh; no RT → expired.
/// * `verified = None` (unreachable raised) → 503, cookies kept.
/// * `refreshed = Some(true)` → serve with rotated cookies; `Some(false)`
///   → expired; `None` (unreachable) → 503.
pub fn next_after_verify(
    verified: Option<bool>,
    had_provider_hint: bool,
    session_provider: &str,
    has_refresh_token: bool,
    refreshed: Option<bool>,
) -> GateDecision {
    match verified {
        Some(true) => GateDecision::ServeWithSession {
            stamp_provider_hint: !had_provider_hint && !session_provider.is_empty(),
        },
        Some(false) => {
            if has_refresh_token {
                match refreshed {
                    Some(true) => GateDecision::ServeWithSession {
                        stamp_provider_hint: false,
                    },
                    Some(false) => GateDecision::SessionExpired,
                    None => GateDecision::Unreachable,
                }
            } else {
                GateDecision::SessionExpired
            }
        }
        None => GateDecision::Unreachable,
    }
}
