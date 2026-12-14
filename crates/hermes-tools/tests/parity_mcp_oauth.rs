//! Parity oracles for `tools/mcp_oauth.py` shim → `tools/mcp/oauth.py` @ a6d60ed.
//! The shim forwards everything; these pin the portable pure core.

use hermes_tools::mcp_oauth::{
    humanize_oauth_registration_error, is_figma_remote_mcp, is_skip_token, is_valid_cimd_url,
    login_connect_timeout, parse_redirect_query, refresh_lock_path, resolve_redirect_uri,
    safe_filename, token_request_user_agent, CIMD_CLIENT_METADATA_URL, CIMD_PORTS,
    CIMD_REDIRECT_HOSTS, FIGMA_DCR_CLIENT_NAME, FIGMA_DEFAULT_SCOPE, REFRESH_FENCE_TIMEOUT_SECONDS,
    USER_SKIPPED_SENTINEL,
};

#[test]
fn shim_target_constants_match_upstream() {
    assert_eq!(hermes_tools::mcp_oauth::SHIM_TARGET, "tools.mcp.oauth");
    assert_eq!(
        CIMD_CLIENT_METADATA_URL,
        "https://nousresearch.github.io/hermes-agent/docs/oauth/client-metadata.json"
    );
    assert_eq!(CIMD_PORTS, &[27890, 27891, 27892, 27893, 27894]);
    assert_eq!(CIMD_REDIRECT_HOSTS, &["127.0.0.1", "localhost"]);
    assert_eq!(REFRESH_FENCE_TIMEOUT_SECONDS, 60.0);
    assert_eq!(USER_SKIPPED_SENTINEL, "__hermes_user_skipped__");
    assert_eq!(FIGMA_DCR_CLIENT_NAME, "Claude Code");
    assert_eq!(FIGMA_DEFAULT_SCOPE, "mcp:connect");
}

#[test]
fn safe_filename_sanitizes_and_falls_back() {
    // oauth.py:231-233 `re.sub(r"[^\w\-]", "_", name).strip("_")[:128] or "default"`.
    assert_eq!(safe_filename("my server!"), "my_server");
    assert_eq!(safe_filename("a/b\\c"), "a_b_c");
    assert_eq!(safe_filename("___"), "default");
    assert_eq!(safe_filename(""), "default");
    assert_eq!(safe_filename(&"x".repeat(200)).len(), 128);
}

#[test]
fn redirect_query_keeps_first_values_and_decodes() {
    // oauth.py:670-674; blank values read as missing like `parse_qs`.
    let q = parse_redirect_query("code=ab%20c&state=a+b&iss=https%3A%2F%2Fidp.example%2F");
    assert_eq!(q.code.as_deref(), Some("ab c"));
    assert_eq!(q.state.as_deref(), Some("a b"));
    assert_eq!(q.iss.as_deref(), Some("https://idp.example/"));
    assert_eq!(q.error, None);
    let q = parse_redirect_query("?code=&error=access_denied");
    assert_eq!(q.code, None);
    assert_eq!(q.error.as_deref(), Some("access_denied"));
    let q = parse_redirect_query("code=first&code=second");
    assert_eq!(q.code.as_deref(), Some("first"));
}

#[test]
fn skip_tokens_exit_oauth_without_auth() {
    // test_mcp_oauth.py:986 — `skip`/`QUIT` set the sentinel.
    for token in ["skip", "QUIT", "cancel", "s", "n", "no", "q", "quit"] {
        assert!(is_skip_token(token), "{token}");
    }
    assert!(!is_skip_token("code=abc"));
    assert!(!is_skip_token(""));
}

#[test]
fn resolve_redirect_uri_proxy_and_loopback() {
    // test_mcp_oauth.py:883-895.
    assert_eq!(
        resolve_redirect_uri(Some("https://oauth.example.ts.net/callback"), None, 1234),
        "https://oauth.example.ts.net/callback"
    );
    assert_eq!(
        resolve_redirect_uri(None, None, 1234),
        "http://127.0.0.1:1234/callback"
    );
    assert_eq!(
        resolve_redirect_uri(None, Some("localhost"), 1234),
        "http://localhost:1234/callback"
    );
}

#[test]
fn user_agent_stripped_or_absent() {
    // test_mcp_oauth_user_agent.py:64-79.
    assert_eq!(
        token_request_user_agent(Some("My-MCP-Client/1.0")).as_deref(),
        Some("My-MCP-Client/1.0")
    );
    assert_eq!(
        token_request_user_agent(Some("  UA/2 ")).as_deref(),
        Some("UA/2")
    );
    for ua in [None, Some(""), Some("   ")] {
        assert_eq!(token_request_user_agent(ua), None);
    }
}

#[test]
fn login_timeout_defaults_and_headroom() {
    // oauth.py:1089-1101: default `oauth.timeout` 300 s + 15 s headroom.
    assert_eq!(login_connect_timeout(None, None), 315.0);
    assert_eq!(login_connect_timeout(Some(10.0), None), 315.0);
    assert_eq!(login_connect_timeout(None, Some(60.0)), 75.0);
    assert_eq!(login_connect_timeout(Some(500.0), Some(60.0)), 500.0);
}

#[test]
fn cimd_url_requirements_enforced() {
    // test_mcp_cimd.py:128-142.
    assert!(is_valid_cimd_url(CIMD_CLIENT_METADATA_URL));
    for bad in [
        "http://example.com/cimd.json",
        "https://example.com/",
        "https://example.com/cimd.json#frag",
        "https://user:pw@example.com/cimd.json",
        "https://example.com/./cimd.json",
        "https://example.com/../cimd.json",
    ] {
        assert!(!is_valid_cimd_url(bad), "{bad}");
    }
}

#[test]
fn figma_remote_detected_by_url_or_name() {
    // oauth.py:1154-1161.
    assert!(is_figma_remote_mcp(
        Some("figma"),
        Some("https://mcp.figma.com/mcp")
    ));
    assert!(is_figma_remote_mcp(None, Some("https://figma.com/mcp")));
    assert!(!is_figma_remote_mcp(
        Some("linear"),
        Some("https://mcp.linear.app/mcp")
    ));
}

#[test]
fn humanize_registration_errors_with_guidance() {
    // test_mcp_oauth.py:1097-1131.
    let msg = humanize_oauth_registration_error(
        "gmail",
        "Registration failed: 404 <html>Error 404 (Not Found)!!1</html>",
        Some("https://gmailmcp.googleapis.com/mcp/v1"),
    )
    .expect("404 registration");
    assert!(msg.contains("does not support automatic client registration"));
    assert!(msg.contains("hermes mcp login gmail"));
    assert!(
        humanize_oauth_registration_error(
            "srv",
            "HTTP 404: no such tool",
            Some("https://example.com/mcp")
        )
        .is_none()
    );
    assert!(
        humanize_oauth_registration_error(
            "linear",
            "HTTP 403: insufficient_scope",
            Some("https://mcp.linear.app/mcp")
        )
        .is_none()
    );
    let figma = humanize_oauth_registration_error(
        "figma",
        "HTTP 403: Forbidden",
        Some("https://mcp.figma.com/mcp"),
    )
    .expect("figma 403");
    assert!(figma.contains("allowlisted"));
}

#[test]
fn refresh_lock_is_a_sibling_sidecar() {
    // oauth.py:76-77.
    assert_eq!(
        refresh_lock_path("/h/mcp-tokens/srv.json"),
        "/h/mcp-tokens/srv.json.refresh.lock"
    );
}
