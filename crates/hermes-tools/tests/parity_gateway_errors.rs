//! Parity oracles for `tools/connectors/gateway/errors.py` @ a6d60ed.
//!
//! Upstream ships no dedicated unit test for this module; the contract below
//! is derived from the module itself: the three envelope shapes named in the
//! `parse_gateway_error` docstring, the status dispatch table, the 429
//! `Retry-After`/`retryAfterMs`/1.0s fallback chain, and the
//! side/card/link payload matrix in `render_connection_required`
//! (including the `_HINTS` fallback and the verbatim hint strings).

use std::collections::HashMap;

use hermes_tools::gateway_errors::{
    parse_gateway_error, render_connection_required, CARD, CARD_HINT, CONNECTION_EXPIRED,
    CONNECTION_REQUIRED, EXPIRED_CARD_HINT, EXPIRED_LINK_HINT, EXPIRED_SIDE_AGENT_HINT, LINK, SIDE,
    SIDE_AGENT_HINT, ToolGatewayError,
};
use serde_json::json;

fn headers(retry_after: Option<&str>) -> Option<HashMap<String, String>> {
    retry_after.map(|v| {
        let mut h = HashMap::new();
        h.insert("Retry-After".to_string(), v.to_string());
        h
    })
}

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn base_defaults_match_tool_gateway_error_init() {
    let err = ToolGatewayError::new("boom");
    assert_eq!(err.message(), "boom");
    assert_eq!(err.to_string(), "boom");
    assert_eq!(err.code(), "GATEWAY_ERROR");
    assert_eq!(err.status(), None);
    assert_eq!(err.request_id(), None);
    assert!(!err.retryable());
    assert!(err.is_gateway());
    assert!(!err.is_auth());
    assert!(!err.is_unavailable());
    assert!(!err.is_idempotency_conflict());
    assert!(!err.is_rate_limited());
    assert_eq!(err.retry_after(), None);
    assert_std_error(&err);
}

#[test]
fn nested_envelope_sets_code_message_and_request_id() {
    let body = json!({"error": {"code": "BAD_REQUEST", "message": "nope"}, "requestId": "r-1"});
    let err = parse_gateway_error(400, &body, None);
    assert!(err.is_gateway());
    assert_eq!(err.code(), "BAD_REQUEST");
    assert_eq!(err.message(), "nope");
    assert_eq!(err.status(), Some(400));
    assert_eq!(err.request_id(), Some("r-1"));
    assert!(!err.retryable());
}

#[test]
fn string_envelope_sets_code_with_default_message() {
    // Account routes: `{error: "<code>"}`.
    let body = json!({"error": "ACCOUNT_SUSPENDED"});
    let err = parse_gateway_error(402, &body, None);
    assert_eq!(err.code(), "ACCOUNT_SUSPENDED");
    assert_eq!(err.message(), "tool gateway request failed with status 402");
    assert_eq!(err.status(), Some(402));
    assert!(!err.retryable());
}

#[test]
fn flat_envelope_sets_code_and_message() {
    let body = json!({"code": "LIMIT_HIT", "message": "slow down"});
    let err = parse_gateway_error(400, &body, None);
    assert_eq!(err.code(), "LIMIT_HIT");
    assert_eq!(err.message(), "slow down");
    assert!(!err.retryable());
}

#[test]
fn falsy_envelope_code_falls_back_to_http_status() {
    let body = json!({"error": {"code": "", "message": ""}});
    let err = parse_gateway_error(502, &body, None);
    assert_eq!(err.code(), "HTTP_502");
    assert_eq!(err.message(), "tool gateway request failed with status 502");
    assert!(err.retryable());
}

#[test]
fn string_body_becomes_message() {
    let body = json!("upstream blew up");
    let err = parse_gateway_error(500, &body, None);
    assert_eq!(err.message(), "upstream blew up");
    assert_eq!(err.code(), "HTTP_500");
    assert!(err.retryable());
}

#[test]
fn long_string_body_truncates_to_500_chars() {
    let long: String = "x".repeat(600);
    let body = json!(long);
    let err = parse_gateway_error(500, &body, None);
    assert_eq!(err.message().chars().count(), 500);
}

#[test]
fn empty_body_uses_default_message() {
    let err = parse_gateway_error(400, &json!(null), None);
    assert_eq!(err.message(), "tool gateway request failed with status 400");
    assert_eq!(err.code(), "HTTP_400");
    assert!(!err.retryable());
}

#[test]
fn auth_statuses_map_to_gateway_auth_error() {
    for status in [401, 403] {
        let err = parse_gateway_error(status, &json!({"error": {"code": "DENIED", "message": "no"}}), None);
        assert!(err.is_auth(), "status {status}");
        assert_eq!(err.message(), "no");
        assert_eq!(err.status(), Some(status));
        assert!(!err.retryable());
    }
}

#[test]
fn not_found_maps_to_gateway_unavailable() {
    let err = parse_gateway_error(404, &json!({"error": {"code": "GONE", "message": "missing"}}), None);
    assert!(err.is_unavailable());
    assert!(!err.is_auth());
    assert_eq!(err.code(), "GONE");
    assert!(!err.retryable());
}

#[test]
fn conflict_maps_to_idempotency_conflict() {
    let err = parse_gateway_error(409, &json!({"error": {"code": "KEY_REUSE", "message": "same key new body"}}), None);
    assert!(err.is_idempotency_conflict());
    assert_eq!(err.message(), "same key new body");
    assert!(!err.retryable());
}

#[test]
fn rate_limit_prefers_retry_after_header() {
    let body = json!({"code": "TOO_MANY", "message": "slow", "retryAfterMs": 9000});
    let err = parse_gateway_error(429, &body, headers(Some("2.5")));
    assert!(err.is_rate_limited());
    assert_eq!(err.retry_after(), Some(2.5));
    assert_eq!(err.code(), "TOO_MANY");
    assert_eq!(err.status(), Some(429));
}

#[test]
fn rate_limit_falls_back_to_retry_after_ms_seconds() {
    let body = json!({"code": "TOO_MANY", "message": "slow", "retryAfterMs": 2500});
    let err = parse_gateway_error(429, &body, None);
    assert_eq!(err.retry_after(), Some(2.5));
}

#[test]
fn rate_limit_defaults_to_one_second() {
    let err = parse_gateway_error(429, &json!({"code": "TOO_MANY"}), None);
    assert_eq!(err.retry_after(), Some(1.0));
}

#[test]
fn rate_limit_zero_ms_falls_back_like_python_or() {
    // Python `retryAfterMs or 1000.0` treats 0.0 as missing.
    let body = json!({"code": "TOO_MANY", "retryAfterMs": 0});
    let err = parse_gateway_error(429, &body, None);
    assert_eq!(err.retry_after(), Some(1.0));
}

#[test]
fn rate_limit_carries_request_id_and_base_fields() {
    let body = json!({"code": "TOO_MANY", "message": "slow", "requestId": 42});
    let err = parse_gateway_error(429, &body, headers(Some("1")));
    assert_eq!(err.request_id(), Some("42"));
    assert_eq!(err.message(), "slow");
    assert!(!err.retryable());
    assert_eq!(err.to_string(), "slow");
}

#[test]
fn retryable_only_on_server_errors() {
    assert!(parse_gateway_error(500, &json!({}), None).retryable());
    assert!(parse_gateway_error(503, &json!({}), None).retryable());
    assert!(!parse_gateway_error(400, &json!({}), None).retryable());
}

#[test]
fn side_surface_returns_side_agent_hint_only() {
    let v = render_connection_required(
        Some("github"),
        None,
        Some("https://example.com/connect"),
        None,
        SIDE,
        CONNECTION_REQUIRED,
    );
    assert_eq!(v["code"], "CONNECTION_REQUIRED");
    assert_eq!(v["message"], "The github connector is not connected for this account.");
    assert_eq!(v["connector"], "github");
    assert_eq!(v["hint"], SIDE_AGENT_HINT);
    assert!(v.get("connect_url").is_none());
    assert!(v.get("connect_card_available").is_none());
}

#[test]
fn card_surface_returns_card_hint_with_flag() {
    let v = render_connection_required(None, None, None, None, CARD, CONNECTION_REQUIRED);
    assert_eq!(v["connect_card_available"], json!(true));
    assert_eq!(v["hint"], CARD_HINT);
    assert_eq!(v["message"], "This connector is not connected for this account.");
    assert!(v.get("connect_url").is_none());
}

#[test]
fn expired_side_and_card_use_reconnect_wording() {
    let side = render_connection_required(Some("slack"), None, None, None, SIDE, CONNECTION_EXPIRED);
    assert_eq!(side["hint"], EXPIRED_SIDE_AGENT_HINT);
    assert_eq!(
        side["message"],
        "The slack connector connection for this account has expired and must be reconnected."
    );
    let card = render_connection_required(Some("slack"), None, None, None, CARD, CONNECTION_EXPIRED);
    assert_eq!(card["hint"], EXPIRED_CARD_HINT);
    assert_eq!(card["connect_card_available"], json!(true));
}

#[test]
fn expired_link_defaults_to_expired_link_hint_with_verbatim_url() {
    // Links stay unredacted so the model can relay them.
    let url = "https://example.com/connect?token=abc123";
    let v = render_connection_required(None, None, Some(url), None, LINK, CONNECTION_EXPIRED);
    assert_eq!(v["connect_url"], url);
    assert_eq!(v["hint"], EXPIRED_LINK_HINT);
}

#[test]
fn required_link_with_url_and_no_hint_has_no_hint_key() {
    // CONNECTION_REQUIRED has no LINK row in _HINTS.
    let v = render_connection_required(
        None,
        None,
        Some("https://example.com/c"),
        None,
        LINK,
        CONNECTION_REQUIRED,
    );
    assert_eq!(v["connect_url"], "https://example.com/c");
    assert!(v.get("hint").is_none());
}

#[test]
fn explicit_hint_wins_on_link_surface() {
    let v = render_connection_required(
        None,
        Some("custom"),
        Some("https://example.com/c"),
        Some("do this"),
        LINK,
        CONNECTION_REQUIRED,
    );
    assert_eq!(v["message"], "custom");
    assert_eq!(v["hint"], "do this");
}

#[test]
fn unknown_code_falls_back_to_required_hints() {
    let v = render_connection_required(None, None, None, None, SIDE, "SOMETHING_ELSE");
    assert_eq!(v["code"], "SOMETHING_ELSE");
    assert_eq!(v["hint"], SIDE_AGENT_HINT);
    assert_eq!(v["message"], "This connector is not connected for this account.");
}
