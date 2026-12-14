//! Parity oracles for inventory key `tests.tools.test_vision_tools`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_vision_tools.py —
//! `test_local_env_file_blocked_via_read_guard` and
//! `test_native_fast_path_local_env_file_blocked_via_read_guard`, plus the
//! URL scheme acceptance arm. Image download/LLM scoring is not in hermes-tools
//! (the vision backend row has no Rust production code); only the shared local
//! read guard contract is asserted here.

use hermes_tools::file_safety::{get_read_block_error, raise_if_read_blocked};
use hermes_tools::web::{LaterTools, WebError, WebFetch};

#[test]
fn local_env_file_is_blocked_before_any_image_read() {
    // Upstream: test_local_env_file_blocked_via_read_guard.
    for path in [
        "/tmp/project/.env",
        "/tmp/project/.env.local",
        "/tmp/project/.ENV",
        "/tmp/project/.envrc",
    ] {
        let error = get_read_block_error(path).unwrap_or_else(|| panic!("not blocked: {path}"));
        assert!(error.contains("Access denied"), "{error}");
        assert!(raise_if_read_blocked(path).is_err());
    }
    assert!(get_read_block_error("/tmp/project/example.png").is_none());
}

#[test]
fn only_http_and_https_urls_are_accepted_by_the_fetch_gate() {
    // Upstream: test_accepts_valid_http_and_https_urls /
    // test_rejects_malformed_and_non_string_inputs (URL-shape arm).
    let mut gated = LaterTools::from_env();
    gated.web_fetch = false;
    for url in ["file:///etc/passwd", "ftp://example/x", "not-a-url", ""] {
        assert!(matches!(
            WebFetch::fetch_with_gates(url, &gated),
            Err(WebError::InvalidScheme(_))
        ));
    }
    // With the gate off, even a valid URL is refused locally: no network call.
    assert!(matches!(
        WebFetch::fetch_with_gates("https://example.com/image.png", &gated),
        Err(WebError::Unavailable(_))
    ));
}
