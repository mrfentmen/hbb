//! Parity oracles for
//! `optional-skills/mcp/mcp-oauth-remote-gateway/scripts/diagnose-oauth-mcp.py`
//! @ a6d60ed (178 lines). Upstream ships no test file; cases derive from the
//! upstream code as oracle, one assertion per numbered branch.

use hermes_tools::diagnose_oauth_mcp::{
    body_prefix, classify_initialize, decide_branch, discovery_url, initialize_body,
    is_initialize_ok, is_session_expired, merge_refreshed_token, minutes_until_expiry,
    parse_refresh_response, parse_token_endpoint, refresh_form_fields, resolve_mcp_url,
    resource_for_refresh, stored_access_token, stored_refresh_token, tokens_dir, Branch,
    DiagnoseError, MCP_PROTOCOL_VERSION, USER_AGENT,
};
use serde_json::json;

#[test]
fn user_agent_matches_upstream() {
    assert_eq!(USER_AGENT, "python-httpx/0.27");
}

#[test]
fn initialize_body_matches_upstream_payload() {
    let body = initialize_body();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 1);
    assert_eq!(body["method"], "initialize");
    assert_eq!(body["params"]["protocolVersion"], "2025-06-18");
    assert_eq!(MCP_PROTOCOL_VERSION, "2025-06-18");
    assert_eq!(body["params"]["capabilities"], json!({}));
    assert_eq!(body["params"]["clientInfo"]["name"], "hermes-diag");
    assert_eq!(body["params"]["clientInfo"]["version"], "1.0");
}

#[test]
fn initialize_ok_needs_200_plus_marker() {
    assert!(is_initialize_ok(200, r#"{"serverInfo":{}}"#));
    assert!(is_initialize_ok(200, r#"{"id":1,"result":{}}"#));
    assert!(!is_initialize_ok(200, r#"{"id":1,"error":{"code":-32002}}"#));
    assert!(!is_initialize_ok(401, r#"{"serverInfo":{}}"#));
}

#[test]
fn session_expired_matches_all_three_signals() {
    assert!(is_session_expired("code -32002 gone", None));
    assert!(is_session_expired("Session expired, re-auth", None));
    assert!(is_session_expired("unauthorized", Some("Bearer error=\"invalid_token\"")));
    assert!(!is_session_expired("unauthorized", Some("Bearer error=\"invalid_request\"")));
    assert!(!is_session_expired("plain 401", None));
}

#[test]
fn classify_initialize_sniffs_first_400_bytes() {
    let mut body = br#"{"id":1,"result":{"serverInfo":{}}}"#.to_vec();
    body.extend(vec![b'x'; 1000]);
    let (ok, expired) = classify_initialize(200, None, &body);
    assert!(ok);
    assert!(!expired);
    let prefix = body_prefix(&body);
    assert!(prefix.len() <= 400);
    let (ok, expired) = classify_initialize(401, None, b"Session expired");
    assert!(!ok);
    assert!(expired);
}

#[test]
fn url_resolution_prefers_flag_then_resource() {
    assert_eq!(
        resolve_mcp_url(Some("https://m.example/mcp"), Some("https://t.example/mcp")),
        Some("https://m.example/mcp".to_string())
    );
    assert_eq!(
        resolve_mcp_url(None, Some("https://t.example/mcp")),
        Some("https://t.example/mcp".to_string())
    );
    assert_eq!(
        resolve_mcp_url(Some(""), Some("https://t.example/mcp")),
        Some("https://t.example/mcp".to_string())
    );
    assert_eq!(resolve_mcp_url(None, None), None);
    assert_eq!(resolve_mcp_url(None, Some("")), None);
    assert_eq!(
        resource_for_refresh(Some("https://t.example/mcp"), "https://m.example/mcp"),
        "https://t.example/mcp"
    );
    assert_eq!(
        resource_for_refresh(None, "https://m.example/mcp"),
        "https://m.example/mcp"
    );
}

#[test]
fn discovery_url_uses_host_root() {
    assert_eq!(
        discovery_url("https://m.example/some/mcp"),
        Some("https://m.example/.well-known/oauth-authorization-server".to_string())
    );
    assert_eq!(
        discovery_url("http://localhost:8000/mcp"),
        Some("http://localhost:8000/.well-known/oauth-authorization-server".to_string())
    );
    assert_eq!(discovery_url("not-a-url"), None);
    assert_eq!(discovery_url("https://"), None);
    let meta = json!({"token_endpoint": "https://auth.example/token"});
    assert_eq!(
        parse_token_endpoint(&meta),
        Some("https://auth.example/token".to_string())
    );
    assert_eq!(parse_token_endpoint(&json!({})), None);
}

#[test]
fn refresh_form_and_response_shape() {
    assert_eq!(
        refresh_form_fields(),
        ["grant_type", "refresh_token", "client_id", "resource"]
    );
    let raw = br#"{"access_token":"new-at","scope":"read","expires_in":3600,"refresh_token":"new-rt"}"#;
    let (ok, _json) = parse_refresh_response(raw).unwrap();
    assert_eq!(ok.access_token_len, 6);
    assert_eq!(ok.scope.as_deref(), Some("read"));
    assert_eq!(ok.expires_in, Some(3600.0));
    assert!(ok.rotated_refresh);
    let raw = br#"{"access_token":"abc","token_type":"Bearer"}"#;
    let (ok, _) = parse_refresh_response(raw).unwrap();
    assert!(!ok.rotated_refresh);
    assert_eq!(ok.expires_in, None);
    assert!(matches!(
        parse_refresh_response(br#"{"nope":1}"#),
        Err(DiagnoseError::NoRefreshedToken)
    ));
    assert!(matches!(
        parse_refresh_response(b"not json"),
        Err(DiagnoseError::NoRefreshedToken)
    ));
}

#[test]
fn minutes_until_expiry_rounds_like_upstream() {
    assert_eq!(minutes_until_expiry(1_700_000_000.0 + 3600.0, 1_700_000_000.0), 60);
    assert_eq!(minutes_until_expiry(1_700_000_000.0 + 90.0, 1_700_000_000.0), 2);
    assert_eq!(minutes_until_expiry(1_700_000_000.0 - 600.0, 1_700_000_000.0), -10);
}

#[test]
fn token_accessors_follow_upstream_indexing() {
    let tok = json!({"access_token": "at", "refresh_token": "rt", "resource": "https://m/x"});
    assert_eq!(stored_access_token(&tok), Ok("at"));
    assert_eq!(stored_refresh_token(&tok), Some("rt".to_string()));
    assert!(matches!(
        stored_access_token(&json!({})),
        Err(DiagnoseError::NoAccessToken)
    ));
    assert_eq!(stored_refresh_token(&json!({})), None);
}

#[test]
fn merge_preserves_unknown_keys_and_rotates_only_when_present() {
    let stored = json!({
        "access_token": "old", "refresh_token": "old-rt", "resource": "https://m/x",
        "custom": "keep", "expires_in": 100, "scope": "old-scope",
    });
    let refresh = json!({"access_token": "new", "expires_in": 7200.0, "scope": "new-scope"});
    let merged = merge_refreshed_token(&stored, &refresh, 1_000_000.0);
    assert_eq!(merged["access_token"], "new");
    assert_eq!(merged["token_type"], "Bearer");
    assert_eq!(merged["expires_in"], 7200.0);
    assert_eq!(merged["scope"], "new-scope");
    assert_eq!(merged["expires_at"], 1_007_200.0);
    assert_eq!(merged["refresh_token"], "old-rt");
    assert_eq!(merged["custom"], "keep");
    assert_eq!(merged["resource"], "https://m/x");
    let rotated = json!({"access_token": "n2", "refresh_token": "new-rt"});
    let merged = merge_refreshed_token(&stored, &rotated, 1_000_000.0);
    assert_eq!(merged["refresh_token"], "new-rt");
    // No expires_in anywhere: stored field absent, expires_at falls back to 3600.
    let merged = merge_refreshed_token(&json!({}), &json!({"access_token": "x"}), 500.0);
    assert_eq!(merged["expires_at"], 4_100.0);
}

#[test]
fn branches_cover_every_upstream_exit() {
    assert_eq!(
        decide_branch(true, true, None, None, None),
        Branch::TokenOk
    );
    assert_eq!(
        decide_branch(false, false, None, None, None),
        Branch::RefreshDead
    );
    assert_eq!(
        decide_branch(false, true, Some(400), None, None),
        Branch::RefreshDead
    );
    assert_eq!(
        decide_branch(false, true, None, None, None),
        Branch::RefreshDead
    );
    assert_eq!(
        decide_branch(false, true, Some(200), Some(true), Some(false)),
        Branch::RefreshFixed
    );
    assert_eq!(
        decide_branch(false, true, Some(200), Some(false), Some(true)),
        Branch::SessionRevoked
    );
    assert_eq!(
        decide_branch(false, true, Some(200), Some(false), Some(false)),
        Branch::Unknown
    );
    assert_eq!(Branch::TokenOk.label(), "TOKEN_OK");
    assert_eq!(Branch::RefreshFixed.label(), "REFRESH_FIXED");
    assert_eq!(Branch::SessionRevoked.label(), "SESSION_REVOKED");
    assert_eq!(Branch::RefreshDead.label(), "REFRESH_DEAD");
    assert_eq!(Branch::Unknown.label(), "UNKNOWN");
}

#[test]
fn tokens_dir_and_atomic_write_round_trip() {
    let tmp = std::env::temp_dir().join(format!("hermes_diag_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let token = hermes_constants::home::set_hermes_home_override(Some(&tmp));
    assert_eq!(tokens_dir(), tmp.join("mcp-tokens"));
    hermes_constants::home::reset_hermes_home_override(token);

    let dir = tmp.join("tokens");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("srv.json");
    let value = json!({"access_token": "abc", "custom": 1});
    hermes_tools::diagnose_oauth_mcp::write_token_atomic(&path, &value).unwrap();
    let back: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, value);
    assert!(!path.with_extension("json.tmp").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
