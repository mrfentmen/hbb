//! Rust parity tests for the `utils` package facade @ a6d60ed.
//!
//! // PARITY: utils/__init__.py @ a6d60ed
//!
//! The Python facade is a docstring plus re-exports. The Rust equivalent is
//! the `hermes_utils` crate root: these tests call the re-exported names, so
//! a broken re-export is a compile or behavior failure.

// TIER: unit — env and proxy names are published at the package root.
// PARITY: utils/__init__.py (env imports and __all__) @ a6d60ed
#[test]
fn unit_facade_publishes_env_surface() {
    assert!(hermes_utils::is_truthy_value(Some("yes"), None, false));
    assert_eq!(hermes_utils::TRUTHY_STRINGS, ["1", "true", "yes", "on"]);
    assert_eq!(
        hermes_utils::sanitize_no_proxy_entries("[::1]"),
        "::1"
    );
    assert_eq!(
        hermes_utils::normalize_proxy_url(Some("socks://127.0.0.1:1")),
        Some("socks5://127.0.0.1:1".to_string())
    );
}

// TIER: unit — text names are published at the package root.
// PARITY: utils/__init__.py @ a6d60ed (facade extension in the Rust port)
#[test]
fn unit_facade_publishes_text_surface() {
    assert_eq!(hermes_utils::strip_ansi("\x1b[0mx"), "x");
    assert_eq!(hermes_utils::sanitize_display_text("\x00x"), "x");
    assert_eq!(hermes_utils::strip_unicode_tags("x\u{E0041}"), "x");
    assert_eq!(
        hermes_utils::strip_tool_metadata_text("x\u{202E}"),
        "x"
    );
}

// TIER: unit — existing file/url/json names stay published through the facade.
// PARITY: utils/__init__.py (files/urls imports and __all__) @ a6d60ed
#[test]
fn unit_facade_keeps_existing_surface() {
    assert_eq!(
        hermes_utils::base_url_hostname("https://api.openai.com/v1"),
        "api.openai.com"
    );
    assert!(hermes_utils::base_url_host_matches(
        "https://api.openai.com/v1",
        "openai.com"
    ));
    assert_eq!(
        hermes_utils::read_json_or_empty(std::path::Path::new(
            "/definitely/missing/hbb-facade.json",
        )),
        serde_json::json!({})
    );
}
