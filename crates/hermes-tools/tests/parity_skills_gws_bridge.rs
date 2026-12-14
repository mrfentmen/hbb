//! Parity oracles for `skills/productivity/google-workspace/scripts/gws_bridge.py`
//! @ a6d60ed. Upstream oracles: `tests/skills/test_google_workspace_api.py`
//! (`bridge_module` fixture, `test_bridge_returns_valid_token`,
//! `test_bridge_main_injects_token_env`) and
//! `tests/skills/test_google_workspace_setup_permissions.py`
//! (`test_gws_bridge_refresh_writes_token_owner_only`).

use chrono::{TimeZone, Utc};
use hermes_tools::skills_gws_bridge::{
    build_gws_command, extract_access_token, get_valid_token_at, hermes_token_path,
    is_expiry_reached, load_token_file, missing_fields_message, missing_refresh_fields,
    normalize_authorized_user_payload, parse_refresh_response, refresh_expiry_isoformat,
    refresh_form_fields, token_path_for_home, write_private_token_json, GOOGLE_TOKEN_FILE,
    GOOGLE_WORKSPACE_CLI_TOKEN_ENV, GWS_BINARY, NO_TOKEN_MESSAGE, REAUTH_HINT, RERUN_SETUP_HINT,
    USAGE,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;

fn token_obj(token: &str, expiry: Option<&str>) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("token".to_string(), Value::String(token.to_string()));
    m.insert(
        "refresh_token".to_string(),
        Value::String("1//refresh".to_string()),
    );
    m.insert(
        "client_id".to_string(),
        Value::String("123.apps.googleusercontent.com".to_string()),
    );
    m.insert(
        "client_secret".to_string(),
        Value::String("secret".to_string()),
    );
    m.insert(
        "token_uri".to_string(),
        Value::String("https://oauth2.googleapis.com/token".to_string()),
    );
    if let Some(e) = expiry {
        m.insert("expiry".to_string(), Value::String(e.to_string()));
    }
    Value::Object(m)
}

#[test]
fn normalize_adds_authorized_user_type() {
    let out = normalize_authorized_user_payload(&json!({"token": "x"}));
    assert_eq!(out.get("type").and_then(Value::as_str), Some("authorized_user"));
}

#[test]
fn normalize_keeps_existing_type() {
    let out = normalize_authorized_user_payload(&json!({"type": "service_account"}));
    assert_eq!(
        out.get("type").and_then(Value::as_str),
        Some("service_account")
    );
}

#[test]
fn missing_fields_lists_all_required_names() {
    let data = token_obj("t", None);
    let map = data.as_object().expect("object");
    assert!(missing_refresh_fields(map).is_empty());

    let mut partial = serde_json::Map::new();
    partial.insert("client_id".to_string(), json!("id"));
    let missing = missing_refresh_fields(&partial);
    assert_eq!(missing, vec!["client_secret", "refresh_token", "token_uri"]);
    assert_eq!(
        missing_fields_message(&missing),
        "ERROR: google_token.json is missing required fields: client_secret, refresh_token, token_uri"
    );
    assert!(REAUTH_HINT.contains("re-authenticate"));
    assert!(RERUN_SETUP_HINT.contains("setup.py"));
}

#[test]
fn token_path_joins_home() {
    let home = Path::new("/tmp/hermes-home");
    assert_eq!(
        token_path_for_home(home),
        home.join(GOOGLE_TOKEN_FILE)
    );
    assert!(hermes_token_path().ends_with(GOOGLE_TOKEN_FILE));
}

#[test]
fn expiry_future_is_not_reached_and_past_is() {
    let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
    let future = "2026-06-01T13:00:00+00:00";
    let past = "2026-06-01T11:59:59+00:00";
    assert!(!is_expiry_reached(future, now));
    assert!(is_expiry_reached(past, now));
    assert!(is_expiry_reached("not-a-date", now));
    assert!(!is_expiry_reached("", now));
}

#[test]
fn refresh_expiry_format_matches_python_isoformat() {
    let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
    let stamp = refresh_expiry_isoformat(now, 3600);
    assert!(stamp.ends_with("+00:00"), "got {stamp}");
    assert!(stamp.starts_with("2026-06-01T13:00:00"));
}

#[test]
fn parse_refresh_response_needs_both_fields() {
    let (token, secs) =
        parse_refresh_response(br#"{"access_token": "ya29.new", "expires_in": 3600}"#)
            .expect("valid reply");
    assert_eq!(token, "ya29.new");
    assert_eq!(secs, 3600);
    assert!(parse_refresh_response(br#"{"expires_in": 1}"#).is_err());
    assert!(parse_refresh_response(br#"{"access_token": "x"}"#).is_err());
    assert!(parse_refresh_response(b"not json").is_err());
}

#[test]
fn refresh_form_carries_token_and_grant_type() {
    let form = refresh_form_fields("id", "secret", "refresh");
    let get = |k: &str| form.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    assert_eq!(get("client_id").as_deref(), Some("id"));
    assert_eq!(get("refresh_token").as_deref(), Some("refresh"));
    assert_eq!(get("grant_type").as_deref(), Some("refresh_token"));
}

#[test]
fn build_gws_command_prefixes_binary() {
    let args = vec!["gmail".to_string(), "+triage".to_string()];
    assert_eq!(
        build_gws_command(&args),
        vec!["gws".to_string(), "gmail".to_string(), "+triage".to_string()]
    );
    assert_eq!(GWS_BINARY, "gws");
    assert_eq!(GOOGLE_WORKSPACE_CLI_TOKEN_ENV, "GOOGLE_WORKSPACE_CLI_TOKEN");
    assert_eq!(USAGE, "Usage: gws_bridge.py <gws args...>");
}

#[test]
fn valid_token_returns_without_refresh() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("google_token.json");
    let future = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    std::fs::write(&path, serde_json::to_string(&token_obj("ya29.valid", Some(&future))).expect("json"))
        .expect("write");
    let token = get_valid_token_at(&path).expect("valid token");
    assert_eq!(token, "ya29.valid");
}

#[test]
fn missing_token_file_reports_setup_hint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = get_valid_token_at(&dir.path().join("google_token.json")).expect_err("must fail");
    assert_eq!(err.to_string(), NO_TOKEN_MESSAGE);
}

#[test]
fn extract_token_rejects_empty_object() {
    assert!(extract_access_token(&json!({})).is_err());
    assert_eq!(
        extract_access_token(&json!({"token": "ya29.x"})).expect("token"),
        "ya29.x"
    );
    assert!(load_token_file(Path::new("/nonexistent-hbb-gws-bridge/token.json")).is_err());
}

/// One-shot loopback token endpoint: real HTTP to 127.0.0.1, no live network.
fn serve_one_refresh(reply_body: &'static str, status: u16) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buf = vec![0u8; 8192];
        let _ = stream.read(&mut buf);
        let reason = if status == 200 { "OK" } else { "Bad Request" };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply_body}",
            reply_body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    (format!("http://{addr}/token"), handle)
}

/// Real refresh round-trip against the loopback endpoint.
#[test]
fn refresh_round_trip_persists_new_token() {
    let dir = tempfile::tempdir().expect("tempdir");
    let token_file = dir.path().join("google_token.json");
    let (uri, server) =
        serve_one_refresh(r#"{"access_token": "ya29.new", "expires_in": 3600}"#, 200);

    let mut data = token_obj("ya29.old", None);
    data.as_object_mut()
        .expect("object")
        .insert("token_uri".to_string(), Value::String(uri));
    // Seed loose permissions first: the refresh write must repair them to 0600.
    write_private_token_json(&token_file, &data).expect("seed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o644))
            .expect("chmod");
    }
    hermes_tools::skills_gws_bridge::refresh_token_at(&token_file, &mut data)
        .expect("refresh");
    server.join().expect("server");

    assert_eq!(
        data.get("token").and_then(Value::as_str),
        Some("ya29.new")
    );
    assert_eq!(
        data.get("type").and_then(Value::as_str),
        Some("authorized_user")
    );
    let saved: Value = serde_json::from_str(
        &std::fs::read_to_string(&token_file).expect("read back"),
    )
    .expect("json");
    assert_eq!(saved.get("token").and_then(Value::as_str), Some("ya29.new"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&token_file).expect("meta").permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn refresh_rejects_missing_fields_without_network() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut data = json!({"client_id": "id"});
    let err = hermes_tools::skills_gws_bridge::refresh_token_at(
        &dir.path().join("google_token.json"),
        &mut data,
    )
    .expect_err("must fail");
    assert!(err.to_string().contains("missing required fields"));
}
