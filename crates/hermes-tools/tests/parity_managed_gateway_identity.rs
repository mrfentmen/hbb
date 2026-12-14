//! Parity oracles for `tools/managed_gateway_identity.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_connector_wire_identity.py`: User-Agent always,
//! correlation ids only with send consent, fresh request id per attempt, the
//! gateway request id on every outcome line, and `connection_not_found`
//! staying at DEBUG.

use std::collections::BTreeMap;

use hermes_tools::managed_gateway_identity::{
    build_user_agent, connector_headers, conversation_id, correlation_headers,
    execution_surface, format_connector_outcome, is_expected_miss, is_truthy_value,
    log_connector_outcome, os_family_label, platform_name, request_surface_for_platform,
    response_request_id, response_request_id_btree, send_consented, CallRef,
    ConnectorOutcomeLevel, REQUEST_ID_HEADER, SESSION_HEADER, TOOL_CALL_HEADER, TURN_HEADER,
};

fn call(turn: Option<&str>, tool: Option<&str>) -> CallRef {
    CallRef::new(turn, tool)
}

#[test]
fn user_agent_names_surface_and_os() {
    // test_user_agent_names_the_session_surface: (bound, surface) pairs.
    for (bound, surface) in [
        ("cli", "cli"),
        ("tui", "tui"),
        ("desktop", "desktop"),
        ("telegram", "gateway"),
        ("api_server", "api"),
    ] {
        let agent = build_user_agent("1.2.3", surface, "linux");
        let (product, rest) = agent.split_once(' ').expect("product + rest");
        assert!(product.starts_with("hermes-agent/") && product.len() > "hermes-agent/".len());
        assert!(rest.starts_with(&format!("({surface}; ")) && rest.ends_with(')'));
    }
    // Unknown platform normalizes through the surface table.
    assert_eq!(request_surface_for_platform("telegram"), "gateway");
    assert_eq!(request_surface_for_platform("api_server"), "api");
    assert_eq!(request_surface_for_platform(""), "other");
    assert_eq!(request_surface_for_platform("unknown"), "other");
    assert_eq!(execution_surface("tui"), "tui");
}

#[test]
fn os_family_mapping_matches_upstream_table() {
    assert_eq!(os_family_label("darwin"), "macos");
    assert_eq!(os_family_label("linux"), "linux");
    assert_eq!(os_family_label("win32"), "windows");
    assert_eq!(os_family_label("freebsd"), "unknown");
    assert_eq!(os_family_label(""), "unknown");
    let agent = build_user_agent("9.9.9", "cli", "darwin");
    assert!(agent.ends_with("(cli; macos)"));
}

#[test]
fn platform_name_prefers_turn_then_session_then_cron_or_cli() {
    assert_eq!(
        platform_name(Some("telegram"), Some("desktop"), ""),
        "telegram"
    );
    assert_eq!(
        platform_name(None, Some("  Desktop "), ""),
        "desktop"
    );
    assert_eq!(platform_name(None, None, "1"), "cron");
    assert_eq!(platform_name(None, None, "true"), "cron");
    assert_eq!(platform_name(None, None, ""), "cli");
    assert_eq!(platform_name(Some(""), Some(""), "0"), "cli");
    // is_truthy_value uses the shared {"1","true","yes","on"} set.
    assert!(is_truthy_value("YES"));
    assert!(is_truthy_value(" on "));
    assert!(!is_truthy_value("enabled"));
    assert!(!is_truthy_value(""));
}

#[test]
fn correlation_ids_go_only_with_send_consent() {
    // send=false -> {} (no User-Agent here; connector_headers adds it).
    let empty = correlation_headers(false, Some("root"), Some(&call(Some("t"), Some("c"))), "id-1");
    assert!(empty.is_empty());
    // send=true -> request id plus non-empty ids.
    let headers = correlation_headers(
        true,
        Some("root-session"),
        Some(&call(Some("turn-1"), Some("call-1"))),
        "id-1",
    );
    assert_eq!(headers[SESSION_HEADER], "root-session");
    assert_eq!(headers[TURN_HEADER], "turn-1");
    assert_eq!(headers[TOOL_CALL_HEADER], "call-1");
    assert_eq!(headers[REQUEST_ID_HEADER], "id-1");
    // One id per HTTP attempt: the caller mints a fresh id each call.
    let second = correlation_headers(
        true,
        Some("root-session"),
        Some(&call(Some("turn-1"), Some("call-1"))),
        "id-2",
    );
    assert_ne!(headers[REQUEST_ID_HEADER], second[REQUEST_ID_HEADER]);
}

#[test]
fn absent_fields_are_not_sent() {
    let headers = correlation_headers(true, None, Some(&call(None, Some("call-9"))), "r");
    assert!(!headers.contains_key(SESSION_HEADER));
    assert!(!headers.contains_key(TURN_HEADER));
    assert_eq!(headers[TOOL_CALL_HEADER], "call-9");
    let headers = correlation_headers(true, None, None, "r");
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[REQUEST_ID_HEADER], "r");
}

#[test]
fn connector_headers_always_carry_user_agent() {
    let ua = build_user_agent("1.0.0", "cli", "linux");
    let with_consent = connector_headers(&ua, true, Some("root"), Some(&call(None, None)), "a");
    assert_eq!(with_consent["User-Agent"], ua);
    assert_eq!(with_consent[REQUEST_ID_HEADER], "a");
    let without_consent = connector_headers(&ua, false, Some("root"), Some(&call(Some("t"), Some("c"))), "b");
    assert_eq!(without_consent.len(), 1);
    assert_eq!(without_consent["User-Agent"], ua);
}

#[test]
fn conversation_id_prefers_portal_context() {
    assert_eq!(
        conversation_id(Some("root-session"), "env-session").as_deref(),
        Some("root-session")
    );
    assert_eq!(
        conversation_id(None, "env-session").as_deref(),
        Some("env-session")
    );
    assert_eq!(conversation_id(None, ""), None);
    assert_eq!(conversation_id(Some(""), "").as_deref(), None);
}

#[test]
fn send_consent_requires_enabled_and_send() {
    assert!(send_consented(true, true));
    assert!(!send_consented(true, false));
    assert!(!send_consented(false, true));
}

#[test]
fn response_request_id_reads_both_spellings() {
    assert_eq!(
        response_request_id([("x-request-id", "gw-req-1")].into_iter()),
        Some("gw-req-1".to_string())
    );
    assert_eq!(
        response_request_id([("X-Request-Id", "alt-1")].into_iter()),
        Some("alt-1".to_string())
    );
    // Lowercase wins when both exist.
    assert_eq!(
        response_request_id([("x-request-id", "low"), ("X-Request-Id", "high")].into_iter()),
        Some("low".to_string())
    );
    assert_eq!(response_request_id([("other", "x")].into_iter()), None);
    assert_eq!(response_request_id([("x-request-id", "")].into_iter()), None);
    // Map conveniences agree.
    let mut btree = BTreeMap::new();
    btree.insert("x-request-id".to_string(), "ok-id".to_string());
    assert_eq!(response_request_id_btree(&btree).as_deref(), Some("ok-id"));
}

#[test]
fn gateway_outcome_lines_match_wire_identity_oracles() {
    // test_gateway_request_id_is_logged_on_failure_and_success.
    let (level, msg) = format_connector_outcome(
        "connectors.schemas",
        Some(200),
        None,
        Some("ok-id"),
        Some(&call(None, Some("call-9"))),
    );
    assert_eq!(level, ConnectorOutcomeLevel::Debug);
    assert_eq!(
        msg,
        "connector connectors.schemas 200 - request_id=ok-id dispatch=call-9"
    );
    let (level, msg) = format_connector_outcome(
        "connectors.schemas",
        Some(403),
        Some("TOOL_NOT_ALLOWED"),
        Some("bad-id"),
        Some(&call(None, Some("call-9"))),
    );
    assert_eq!(level, ConnectorOutcomeLevel::Warning);
    assert_eq!(
        msg,
        "connector connectors.schemas 403 TOOL_NOT_ALLOWED request_id=bad-id dispatch=call-9"
    );
}

#[test]
fn not_yet_created_account_stays_debug() {
    assert!(is_expected_miss("connection_not_found"));
    assert!(!is_expected_miss("TOOL_NOT_ALLOWED"));
    let (level, msg) = format_connector_outcome(
        "connectors.accounts",
        Some(404),
        Some("connection_not_found"),
        Some("gw-req-1"),
        None,
    );
    assert_eq!(level, ConnectorOutcomeLevel::Debug);
    assert!(msg.contains("connectors.accounts 404"));
}

#[test]
fn failed_body_inside_200_is_a_warning_with_request_id() {
    // A 200 whose body failed carries a code, so the line is a failure.
    let (level, msg) = format_connector_outcome(
        "connectors.execute",
        Some(200),
        Some("CONNECTION_REQUIRED"),
        Some("exec-id"),
        Some(&call(None, Some("call-3"))),
    );
    assert_eq!(level, ConnectorOutcomeLevel::Warning);
    assert_eq!(
        msg,
        "connector connectors.execute 200 CONNECTION_REQUIRED request_id=exec-id dispatch=call-3"
    );
    // 304 refresh has no code: success at DEBUG with dispatch=-.
    let (level, msg) = format_connector_outcome(
        "portal.connectors.tools",
        Some(304),
        None,
        Some("same-id"),
        None,
    );
    assert_eq!(level, ConnectorOutcomeLevel::Debug);
    assert_eq!(
        msg,
        "connector portal.connectors.tools 304 - request_id=same-id dispatch=-"
    );
    // Transport failure has no status.
    let (level, msg) = format_connector_outcome(
        "connectors.schemas",
        None,
        Some("TRANSPORT_ERROR"),
        None,
        Some(&call(None, Some("call-3"))),
    );
    assert_eq!(level, ConnectorOutcomeLevel::Warning);
    assert!(msg.contains("transport"));
    assert!(msg.contains("request_id=-"));
}

#[test]
fn outcome_helper_logs_without_panicking() {
    // Exercises the log:: wrapper (no secrets in the line); output goes to
    // the test logger and is not asserted here.
    log_connector_outcome("connectors.schemas", Some(200), None, Some("ok"), None);
    log_connector_outcome("connectors.schemas", Some(500), Some("BOOM"), Some("r"), None);
}
