//! Parity oracles for `tools/mcp/oauth_device.py` @ a6d60ed (236 lines).
//! Upstream has no dedicated unit-test file (missing-test gap); the e2e
//! oracle `tests/e2e/core/providers/test_oauth_device_flow.py` pins the
//! poll cadence. Cases below derive from the upstream code as oracle.

use hermes_tools::mcp_oauth_device::{
    aggregate_discovery_errors, bind_client_issuer, check_device_grant,
    check_issuer_binding, classify_poll, device_prompt, device_registration_metadata,
    extract_poll_error, has_local_client_id, is_token_success_status,
    issuer_root_matches, next_interval_after_slow_down, next_interval_after_timeout,
    normalize_root, optional_positive_seconds, parse_device_metadata_document,
    parse_payload, poll_failure_message, poll_window_secs, positive_seconds,
    registration_endpoint, require_device_field, required_positive_seconds,
    resolved_device_port, resolved_device_port_from_config, select_auth_servers,
    should_expire_before_approval, validate_device_token, validate_verification_uri,
    DeviceError, PollStep, DEVICE_GRANT, DEFAULT_DEVICE_INTERVAL_SECONDS,
    DEFAULT_DEVICE_TIMEOUT_SECONDS, DEFAULT_RESOLVED_PORT,
};
use serde_json::json;

#[test]
fn device_grant_and_defaults_match_upstream() {
    assert_eq!(DEVICE_GRANT, "urn:ietf:params:oauth:grant-type:device_code");
    assert_eq!(DEFAULT_DEVICE_INTERVAL_SECONDS, 5.0);
    assert_eq!(DEFAULT_DEVICE_TIMEOUT_SECONDS, 300.0);
    assert_eq!(DEFAULT_RESOLVED_PORT, 8420);
}

#[test]
fn payload_accepts_object_inside_2xx() {
    let v = parse_payload(200, r#"{"a":1}"#, "Device authorization").unwrap();
    assert_eq!(v, json!({"a": 1}));
    let v = parse_payload(201, r#"{"a":1}"#, "OAuth metadata").unwrap();
    assert_eq!(v, json!({"a": 1}));
}

#[test]
fn payload_rejects_bad_json_shape_and_http() {
    // `_payload`: invalid JSON first, even on an error status.
    assert_eq!(
        parse_payload(200, "not json", "OAuth metadata"),
        Err(DeviceError::InvalidJson("OAuth metadata".to_string()))
    );
    // Non-object JSON.
    assert_eq!(
        parse_payload(200, "[1,2]", "OAuth metadata"),
        Err(DeviceError::ExpectedObject("OAuth metadata".to_string()))
    );
    // Descriptions redacted: only the status survives.
    assert_eq!(
        parse_payload(500, r#"{"secret":"x"}"#, "Client registration"),
        Err(DeviceError::RequestFailed(
            "Client registration".to_string(),
            500
        ))
    );
    assert_eq!(
        parse_payload(404, r#"{}"#, "OAuth metadata"),
        Err(DeviceError::RequestFailed(
            "OAuth metadata".to_string(),
            404
        ))
    );
}

#[test]
fn positive_seconds_accepts_numbers_and_numeric_strings() {
    assert_eq!(positive_seconds(&json!(5), "interval").unwrap(), 5.0);
    assert_eq!(positive_seconds(&json!(2.5), "interval").unwrap(), 2.5);
    assert_eq!(positive_seconds(&json!("3"), "interval").unwrap(), 3.0);
    // Zero, negative, NaN/infinite and non-numeric all invalid.
    for v in [json!(0), json!(0.0), json!(-1), json!("nope"), json!(true)] {
        assert_eq!(
            positive_seconds(&v, "interval"),
            Err(DeviceError::InvalidField("interval".to_string())),
            "value {v}"
        );
    }
    // Missing optional falls back to the upstream default.
    assert_eq!(
        optional_positive_seconds(&json!({}), "interval", 5.0).unwrap(),
        5.0
    );
    assert_eq!(
        optional_positive_seconds(&json!({"interval": 7}), "interval", 5.0).unwrap(),
        7.0
    );
    // Missing required reads as invalid fields (the upstream KeyError arm).
    assert_eq!(
        required_positive_seconds(&json!({}), "expires_in"),
        Err(DeviceError::InvalidFields)
    );
}

#[test]
fn required_device_fields_reject_missing_empty_and_nonstrings() {
    let doc = json!({
        "device_code": "dc",
        "user_code": "UC-1",
        "verification_uri": "https://idp.example/activate"
    });
    assert_eq!(require_device_field(&doc, "device_code").unwrap(), "dc");
    for key in ["device_code", "user_code", "verification_uri"] {
        assert_eq!(
            require_device_field(&json!({}), key),
            Err(DeviceError::MissingField(key.to_string()))
        );
        let empty = {
            let mut map = serde_json::Map::new();
            map.insert(key.to_string(), serde_json::Value::String(String::new()));
            serde_json::Value::Object(map)
        };
        assert_eq!(
            require_device_field(&empty, key),
            Err(DeviceError::MissingField(key.to_string()))
        );
        let num = {
            let mut map = serde_json::Map::new();
            map.insert(key.to_string(), json!(42));
            serde_json::Value::Object(map)
        };
        assert_eq!(
            require_device_field(&num, key),
            Err(DeviceError::MissingField(key.to_string()))
        );
    }
}

#[test]
fn verification_uri_needs_http_url() {
    validate_verification_uri("https://idp.example/activate").unwrap();
    validate_verification_uri("http://localhost:8080/x").unwrap();
    for bad in ["", "not-a-url", "ftp://idp.example/x", "https://", "https:// "] {
        assert_eq!(
            validate_verification_uri(bad),
            Err(DeviceError::InvalidFields),
            "uri {bad}"
        );
    }
}

#[test]
fn device_metadata_requires_endpoint_and_grant() {
    let doc = json!({
        "issuer": "https://auth.example/",
        "device_authorization_endpoint": "https://auth.example/device",
        "token_endpoint": "https://auth.example/token",
        "grant_types_supported": ["urn:ietf:params:oauth:grant-type:device_code", "refresh_token"]
    });
    let meta = parse_device_metadata_document(&doc).unwrap();
    assert_eq!(meta.device_authorization_endpoint, "https://auth.example/device");
    assert_eq!(meta.issuer, "https://auth.example/");
    check_device_grant(meta.grant_types_supported.as_deref()).unwrap();

    // Missing endpoint.
    assert_eq!(
        parse_device_metadata_document(&json!({"issuer": "https://a.example/"})),
        Err(DeviceError::NoDeviceAuthorization)
    );
    // Grant allowlist without the device grant.
    assert_eq!(
        check_device_grant(Some(&["authorization_code".to_string()])),
        Err(DeviceError::DeviceGrantUnsupported)
    );
    // Absent allowlist imposes nothing.
    check_device_grant(None).unwrap();
}

#[test]
fn issuer_binding_uses_root_slash_normalization() {
    // Google trailing-slash quirk from the upstream comment.
    assert_eq!(normalize_root("https://accounts.google.com/"), "https://accounts.google.com");
    assert_eq!(issuer_root_matches(Some("https://accounts.google.com/"), "https://accounts.google.com"), Some(true));
    assert_eq!(issuer_root_matches(Some("https://accounts.google.com"), "https://accounts.google.com/"), Some(true));
    assert_eq!(issuer_root_matches(Some("https://a.example"), "https://b.example"), Some(false));
    assert_eq!(issuer_root_matches(None, "https://a.example"), None);
    assert_eq!(issuer_root_matches(Some(""), "https://a.example"), None);
    check_issuer_binding(Some("https://a.example/"), "https://a.example").unwrap();
    assert_eq!(
        check_issuer_binding(Some("https://a.example"), "https://b.example"),
        Err(DeviceError::IssuerMismatch(
            "https://b.example".to_string(),
            "https://a.example".to_string()
        ))
    );
    // SEP-2352 binding: advertised server wins, else the issuer.
    assert_eq!(bind_client_issuer(Some("https://a.example/p"), "https://a.example"), "https://a.example/p");
    assert_eq!(bind_client_issuer(None, "https://a.example"), "https://a.example");
    assert_eq!(bind_client_issuer(Some(""), "https://a.example"), "https://a.example");
}

#[test]
fn discovery_server_selection_and_error_join() {
    assert_eq!(select_auth_servers(None), vec![None]);
    let one = ["https://a.example".to_string()];
    assert_eq!(
        select_auth_servers(Some(&one[..])),
        vec![Some("https://a.example".to_string())]
    );
    let empty: &[String] = &[];
    assert!(select_auth_servers(Some(empty)).is_empty());

    // One failure re-raises itself.
    let single = vec![(Some("https://a.example".to_string()), DeviceError::NoMetadata)];
    assert_eq!(aggregate_discovery_errors(&single), DeviceError::NoMetadata);
    // Several join as "url: error; url: error".
    let multi = vec![
        (Some("https://a.example".to_string()), DeviceError::NoMetadata),
        (None, DeviceError::DeviceGrantUnsupported),
    ];
    let err = aggregate_discovery_errors(&multi);
    let msg = err.to_string();
    assert!(msg.starts_with("No advertised authorization server supports device login: "));
    assert!(msg.contains("https://a.example: No OAuth authorization server metadata found"));
    assert!(msg.contains("None: Server does not advertise the device_code grant"));
}

#[test]
fn registration_metadata_pins_device_grants() {
    let meta = device_registration_metadata(&json!({"client_name": "hermes"}));
    assert_eq!(
        meta.get("grant_types").unwrap(),
        &json!([DEVICE_GRANT, "refresh_token"])
    );
    assert_eq!(meta.get("response_types").unwrap(), &json!([]));
    assert_eq!(meta.get("client_name").unwrap(), "hermes");

    assert!(has_local_client_id(&json!({"client_id": "abc"})));
    assert!(!has_local_client_id(&json!({})));
    assert!(!has_local_client_id(&json!({"client_id": ""})));
    assert_eq!(
        registration_endpoint(None),
        Err(DeviceError::NoRegistrationEndpoint)
    );
    assert_eq!(
        registration_endpoint(Some("https://a.example/register")).unwrap(),
        "https://a.example/register"
    );
}

#[test]
fn resolved_port_defaults_when_unconfigured() {
    assert_eq!(resolved_device_port(None), 8420);
    assert_eq!(resolved_device_port(Some(9999)), 9999);
    assert_eq!(resolved_device_port_from_config(&json!({})), 8420);
    assert_eq!(resolved_device_port_from_config(&json!({"redirect_port": 9123})), 9123);
}

#[test]
fn poll_window_and_expiry_match_upstream() {
    // `min(expires_in, timeout)`.
    assert_eq!(poll_window_secs(60.0, 300.0), 60.0);
    assert_eq!(poll_window_secs(600.0, 300.0), 300.0);
    // `remaining <= interval` expires.
    assert!(should_expire_before_approval(1.0, 5.0));
    assert!(should_expire_before_approval(5.0, 5.0));
    assert!(!should_expire_before_approval(5.1, 5.0));
    // Backoff arms.
    assert_eq!(next_interval_after_timeout(5.0), 10.0);
    assert_eq!(next_interval_after_slow_down(1.0), 6.0);
    // Prompt text is exact.
    assert_eq!(
        device_prompt("https://idp.example/activate", "UC-1"),
        "\n  MCP OAuth: open https://idp.example/activate on any device.\n  Code: UC-1\n  Waiting for approval...\n"
    );
}

#[test]
fn poll_classification_matches_rfc8628_arms() {
    assert!(is_token_success_status(200));
    assert!(is_token_success_status(201));
    assert!(!is_token_success_status(400));
    // Error extraction swallows bad JSON / non-objects.
    assert_eq!(extract_poll_error(r#"{"error":"authorization_pending"}"#).as_deref(), Some("authorization_pending"));
    assert_eq!(extract_poll_error("not json"), None);
    assert_eq!(extract_poll_error("[1]"), None);
    assert_eq!(extract_poll_error(r#"{"error":42}"#), None);
    // Pending / slow_down keep polling.
    assert_eq!(classify_poll(400, Some("authorization_pending")), PollStep::Pending);
    assert_eq!(classify_poll(400, Some("slow_down")), PollStep::SlowDown);
    // allowlisted errors pass through, everything else is HTTP status.
    assert_eq!(
        classify_poll(400, Some("access_denied")),
        PollStep::Failed("Device authorization failed: access_denied".to_string())
    );
    assert_eq!(
        classify_poll(400, Some("expired_token")),
        PollStep::Failed("Device authorization failed: expired_token".to_string())
    );
    assert_eq!(
        classify_poll(400, Some("weird")),
        PollStep::Failed("Device authorization failed: HTTP 400".to_string())
    );
    assert_eq!(
        classify_poll(400, None),
        PollStep::Failed("Device authorization failed: HTTP 400".to_string())
    );
    assert_eq!(
        poll_failure_message(500, None),
        "Device authorization failed: HTTP 500"
    );
}

#[test]
fn device_token_needs_access_token_and_defaults_scope() {
    let ok = validate_device_token(
        &json!({"access_token": "at", "scope": "a b"}),
        Some("default"),
    )
    .unwrap();
    assert_eq!(ok.access_token, "at");
    assert_eq!(ok.scope.as_deref(), Some("a b"));
    // Missing scope falls back to the client metadata scope.
    let ok = validate_device_token(&json!({"access_token": "at"}), Some("fallback")).unwrap();
    assert_eq!(ok.scope.as_deref(), Some("fallback"));
    let ok = validate_device_token(&json!({"access_token": "at", "scope": null}), None).unwrap();
    assert_eq!(ok.scope, None);
    // Empty access token is missing.
    assert_eq!(
        validate_device_token(&json!({"access_token": ""}), None),
        Err(DeviceError::MissingAccessToken)
    );
    assert_eq!(
        validate_device_token(&json!({}), None),
        Err(DeviceError::MissingAccessToken)
    );
}
