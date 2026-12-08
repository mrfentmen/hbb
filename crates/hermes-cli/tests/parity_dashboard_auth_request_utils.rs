//! Parity tests for `hermes_cli/dashboard_auth/request_utils.py` @
//! a6d60ed (whole module, 169 lines). The `Request`-taking entry points
//! are exercised through their header values (the FastAPI surface owns
//! the `Request`); `scan_session_providers` runs sync closures over the
//! registry.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use hermes_cli::dashboard_auth::base::{DashboardAuthProvider, LoginStart, ProviderError, Session};
use hermes_cli::dashboard_auth::registry::{clear_providers, register_provider};
use hermes_cli::dashboard_auth::request_utils::{
    access_token_max_age, client_ip, cookie_origin_is_allowed, extract_bearer, is_safe_next_path,
    is_same_origin_path, scan_session_providers, unreachable_detail, CookieOriginRequest,
    ScanOutcome, NEXT_DENY_PREFIXES, UNREACHABLE_STATUS,
};

static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

struct StubProvider {
    name: &'static str,
    session: bool,
}

#[async_trait]
impl DashboardAuthProvider for StubProvider {
    fn name(&self) -> &str {
        self.name
    }
    fn display_name(&self) -> &str {
        "Stub"
    }
    fn supports_session(&self) -> bool {
        self.session
    }
    async fn start_login(&self, _: &str) -> Result<LoginStart, ProviderError> {
        unreachable!()
    }
    async fn complete_login(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Session, Box<dyn std::error::Error + Send + Sync>> {
        unreachable!()
    }
    async fn verify_session(&self, _: &str) -> Result<Option<Session>, ProviderError> {
        unreachable!()
    }
    async fn refresh_session(
        &self,
        _: &str,
    ) -> Result<Session, Box<dyn std::error::Error + Send + Sync>> {
        unreachable!()
    }
    async fn revoke_session(&self, _: &str) {}
}

#[test]
fn deny_prefixes_pin_the_redirect_surface() {
    assert_eq!(NEXT_DENY_PREFIXES, &["/login", "/auth/", "/api/auth/"]);
}

/// PARITY: a6d60ed `client_ip` — the ASGI peer only; a spoofable
/// `X-Forwarded-For` has no parameter to reach this helper through.
#[test]
fn client_ip_is_the_peer_address_only() {
    assert_eq!(client_ip(Some("3.3.3.3")), "3.3.3.3");
    assert_eq!(client_ip(None), "");
}

#[test]
fn bearer_extraction_matches_request_utils() {
    assert_eq!(extract_bearer("Bearer abc123"), "abc123");
    assert_eq!(extract_bearer("bearer abc123"), "abc123");
    assert_eq!(extract_bearer("Basic dXNlcjpwYXNz"), "");
    assert_eq!(extract_bearer("BearerOnlyNoSpace"), "");
    assert_eq!(extract_bearer(""), "");
}

/// PARITY: `is_safe_next_path` (+ `test_safe_next_validator_*` in
/// `test_dashboard_auth_401_reauth.py`) — same-origin targets only,
/// never auth routes or `/api`.
#[test]
fn safe_next_path_rejects_open_redirects() {
    assert!(is_safe_next_path("/sessions"));
    assert!(is_safe_next_path("/"));
    assert!(!is_safe_next_path("https://evil.example.com/"));
    assert!(!is_safe_next_path("//evil.example.com/"));
    assert!(!is_safe_next_path("/login"));
    assert!(!is_safe_next_path("/auth/callback"));
    assert!(!is_safe_next_path("/api/auth/ws-ticket"));
    // `/api` prefix lookalikes that are NOT api paths still pass.
    assert!(is_safe_next_path("/apiculture"));
    assert!(!is_safe_next_path("/api"));
    assert!(!is_safe_next_path("/api/sessions"));
    // WHATWG collapses backslashes and strips tab/CR/LF before parsing, so
    // `/\\evil` and `/\t/evil` are really `//evil`.
    assert!(!is_safe_next_path("/\\evil.example.com"));
    assert!(!is_safe_next_path("/\t/evil.example.com"));
    assert!(!is_safe_next_path("/\n/evil.example.com"));
    assert!(is_same_origin_path("/sessions?q=a%20b"));
    assert!(!is_same_origin_path("//evil"));
    assert!(!is_same_origin_path("/a\\b"));
}

const NO_TRUSTED_HOSTS: &[String] = &[];

fn cookie_request<'a>(
    origins: &'a [&'a str],
    fetch_sites: &'a [&'a str],
    public_url: &'a str,
    request_url: &'a str,
) -> CookieOriginRequest<'a> {
    CookieOriginRequest {
        bound_host: None,
        host_header: "app.example",
        trusted_public_hosts: NO_TRUSTED_HOSTS,
        loopback_companion: false,
        origins,
        fetch_sites,
        request_url,
        public_url,
    }
}

fn accept_all(_: &str, _: &str, _: &[String], _: bool) -> bool {
    true
}

/// PARITY: `cookie_origin_is_allowed` — Fetch Metadata decides when present;
/// same-origin passes and cross-site fails.
#[test]
fn cookie_origin_uses_fetch_metadata_verdict() {
    let accept = accept_all as fn(&str, &str, &[String], bool) -> bool;
    let origin = ["https://app.example"];
    let same_origin = ["same-origin"];
    let request = cookie_request(&origin, &same_origin, "", "https://app.example/x");
    assert!(cookie_origin_is_allowed(&request, &accept));

    let cross_site = ["cross-site"];
    let request = cookie_request(&origin, &cross_site, "", "https://app.example/x");
    assert!(!cookie_origin_is_allowed(&request, &accept));

    let duplicate = ["same-origin", "same-origin"];
    let request = cookie_request(&origin, &duplicate, "", "https://app.example/x");
    assert!(
        !cookie_origin_is_allowed(&request, &accept),
        "duplicate headers"
    );
}

/// PARITY: without Fetch Metadata the Origin authority is compared with the
/// declared public URL, else the request URL.
#[test]
fn cookie_origin_falls_back_to_authority_comparison() {
    let accept = accept_all as fn(&str, &str, &[String], bool) -> bool;
    let origin = ["https://app.example"];
    let no_fetch: [&str; 0] = [];
    let declared = cookie_request(
        &origin,
        &no_fetch,
        "https://app.example",
        "https://app.example/x",
    );
    assert!(cookie_origin_is_allowed(&declared, &accept));

    let other = cookie_request(
        &origin,
        &no_fetch,
        "https://other.example",
        "https://app.example/x",
    );
    assert!(!cookie_origin_is_allowed(&other, &accept));

    // No declared public URL: the request's own URL supplies the authority.
    let own = cookie_request(&origin, &no_fetch, "", "https://app.example/x");
    assert!(cookie_origin_is_allowed(&own, &accept));
}

/// PARITY: no Origin passes only in the native shapes (none or absent); the
/// bound-host guard runs first through the injected predicate.
#[test]
fn cookie_origin_no_origin_and_host_guard() {
    let accept_host = |_: &str, _: &str, _: &[String], _: bool| true;
    let no_origins: [&str; 0] = [];
    let no_fetch: [&str; 0] = [];
    let request = cookie_request(&no_origins, &no_fetch, "", "https://app.example/x");
    assert!(cookie_origin_is_allowed(&request, &accept_host));

    let native = ["none"];
    let fetch = cookie_request(&no_origins, &native, "", "https://app.example/x");
    assert!(cookie_origin_is_allowed(&fetch, &accept_host));

    let same_site = ["same-site"];
    let cross = cookie_request(&no_origins, &same_site, "", "https://app.example/x");
    assert!(!cookie_origin_is_allowed(&cross, &accept_host));

    let reject_host = |_: &str, _: &str, _: &[String], _: bool| false;
    let mut bound = cookie_request(&no_origins, &no_fetch, "", "https://app.example/x");
    bound.bound_host = Some("app.example");
    assert!(!cookie_origin_is_allowed(&bound, &reject_host));
    assert!(cookie_origin_is_allowed(&bound, &accept_host));
}

/// PARITY: `_http_origin` rejects opaque/URL-like values (userinfo, paths,
/// bad ports) and accepts IPv6 with the effective default port.
#[test]
fn cookie_origin_rejects_malformed_origins() {
    let accept = accept_all as fn(&str, &str, &[String], bool) -> bool;
    let no_fetch: [&str; 0] = [];
    for bad in [
        "null",
        "https://user:pass@app.example",
        "https://app.example/path",
        "https://app.example:bad",
        "https://app.example:",
        "ftp://app.example",
        "https://app.example?x",
        "https://app.example#x",
    ] {
        let origin = [bad];
        let request = cookie_request(
            &origin,
            &no_fetch,
            "https://app.example",
            "https://app.example/x",
        );
        assert!(!cookie_origin_is_allowed(&request, &accept), "reject {bad}");
    }
    let origin = ["https://[::1]"];
    let request = cookie_request(&origin, &no_fetch, "https://[::1]", "https://[::1]/x");
    assert!(cookie_origin_is_allowed(&request, &accept));
}

#[test]
fn access_token_max_age_floors_at_sixty() {
    assert_eq!(access_token_max_age(1_000_900, 1_000_000), 900);
    assert_eq!(access_token_max_age(1_000_030, 1_000_000), 60);
    assert_eq!(access_token_max_age(999_000, 1_000_000), 60);
}

#[test]
fn unreachable_shape_is_503_with_provider_name() {
    assert_eq!(UNREACHABLE_STATUS, 503);
    assert_eq!(
        unreachable_detail("nous"),
        "Auth provider \"nous\" unreachable"
    );
}

/// PARITY: `scan_session_providers` — hint goes first, first hit wins,
/// unreachable remembers without aborting, all-reject is `None`,
/// unreachable-only is `Err`.
#[test]
fn scan_hint_first_hit_wins() {
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_providers();
    register_provider(
        Arc::new(StubProvider {
            name: "a",
            session: true,
        }),
        None,
    )
    .unwrap();
    register_provider(
        Arc::new(StubProvider {
            name: "b",
            session: true,
        }),
        None,
    )
    .unwrap();
    let seen: Mutex<Vec<String>> = Mutex::new(vec![]);
    let result = scan_session_providers(Some("b"), |p| {
        seen.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(p.name().to_string());
        if p.name() == "b" {
            ScanOutcome::Done(p.name().to_string())
        } else {
            ScanOutcome::Next
        }
    });
    assert_eq!(result.unwrap().as_deref(), Some("b"));
    assert_eq!(
        seen.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        vec!["b".to_string()],
        "hinted provider goes first; scan stops at first hit"
    );
    clear_providers();
}

#[test]
fn scan_unreachable_does_not_abort_the_chain() {
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_providers();
    register_provider(
        Arc::new(StubProvider {
            name: "down",
            session: true,
        }),
        None,
    )
    .unwrap();
    register_provider(
        Arc::new(StubProvider {
            name: "up",
            session: true,
        }),
        None,
    )
    .unwrap();
    // Unreachable first, hit second: the hit wins, no error.
    let result = scan_session_providers(None, |p| {
        if p.name() == "down" {
            ScanOutcome::Unreachable
        } else {
            ScanOutcome::Done("hit".to_string())
        }
    });
    assert_eq!(result.unwrap().as_deref(), Some("hit"));
    // All unreachable: Err carries the FIRST unreachable name.
    let result: Result<Option<String>, ProviderError> =
        scan_session_providers(None, |_| ScanOutcome::Unreachable);
    assert_eq!(result.unwrap_err().to_string(), "provider error: down");
    // All reject: None (caller forces re-login, not 503).
    let result: Result<Option<String>, ProviderError> =
        scan_session_providers(None, |_| ScanOutcome::Next);
    assert!(result.unwrap().is_none());
    // Stale hint leaves registration order intact.
    let mut order = vec![];
    let _: Result<Option<String>, ProviderError> = scan_session_providers(Some("ghost"), |p| {
        order.push(p.name().to_string());
        ScanOutcome::Next
    });
    assert_eq!(order, vec!["down".to_string(), "up".to_string()]);
    clear_providers();
}
