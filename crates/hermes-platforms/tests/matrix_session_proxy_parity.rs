//! Parity for `plugins/platforms/matrix/session_proxy.py` @ `a6d60ed`.
//!
//! Cases from `tests/gateway/test_matrix_socks_fallback_proxy_secret.py`:
//! a SOCKS `MATRIX_PROXY` is ignored without `aiohttp_socks`, so an error from
//! the `trust_env` session must be redacted against the environment proxy.
//! Checks deferred — agent execution disabled (RULES §0.1).

use hermes_platforms::matrix_session_proxy::{is_socks_proxy, matrix_redaction_proxy};

#[test]
fn socks_proxy_without_connector_falls_back_to_env_proxy() {
    let env = "http://bob:MatrixQzxPassword#x@127.0.0.1:1";
    assert_eq!(
        matrix_redaction_proxy(Some("socks5://127.0.0.1:1080"), false, Some(env)).as_deref(),
        Some(env)
    );
}

#[test]
fn socks_proxy_with_connector_is_the_one_the_session_dials() {
    let socks = "socks5://127.0.0.1:1080";
    assert_eq!(
        matrix_redaction_proxy(Some(socks), true, Some("http://127.0.0.1:1")).as_deref(),
        Some(socks)
    );
}

#[test]
fn socks_scheme_is_case_insensitive() {
    assert!(is_socks_proxy("socks5://127.0.0.1:1080"));
    assert!(is_socks_proxy("SOCKS5://127.0.0.1:1080"));
    assert!(!is_socks_proxy("http://127.0.0.1:1"));
    assert!(!is_socks_proxy(""));
}

#[test]
fn http_proxy_is_used_even_without_a_socks_connector() {
    let http = "http://127.0.0.1:8080";
    assert_eq!(
        matrix_redaction_proxy(Some(http), false, Some("http://127.0.0.1:1")).as_deref(),
        Some(http)
    );
    assert_eq!(
        matrix_redaction_proxy(Some(""), false, Some(http)).as_deref(),
        Some(http)
    );
}

#[test]
fn no_configured_proxy_uses_the_environment_proxy_or_nothing() {
    let env = "http://127.0.0.1:1";
    assert_eq!(
        matrix_redaction_proxy(None, false, Some(env)).as_deref(),
        Some(env)
    );
    assert_eq!(matrix_redaction_proxy(None, true, None), None);
}
