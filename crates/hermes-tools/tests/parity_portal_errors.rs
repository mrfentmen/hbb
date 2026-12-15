//! Parity oracles for `tools/connectors/portal/errors.py` @ a6d60ed.
//! Upstream has no direct test for these markers; their observable contract is
//! in the callers: `validate_slug` (portal/client.py:51-53), the gateway-error
//! rewrite (portal/client.py:106-116), the transport failure
//! (portal/client.py:174-178), and
//! `tests/tools/test_connector_wire_identity.py:217-232`.

use hermes_tools::portal_errors::{PortalError, ToolGatewayErrorFields};

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn invalid_slug_is_a_value_error_not_a_gateway_error() {
    let err = PortalError::invalid_connector_slug("connector must be a slug");
    assert_eq!(err.message(), "connector must be a slug");
    assert_eq!(err.to_string(), "connector must be a slug");
    assert!(err.is_invalid_connector_slug());
    assert!(!err.is_portal_connector_unavailable());
    assert!(!err.is_portal_tools_unavailable());
    assert!(err.gateway_fields().is_none());
    assert_std_error(&err);
}

#[test]
fn connector_unavailable_uses_tool_gateway_error_defaults() {
    let err = PortalError::portal_connector_unavailable(
        "portal catalog unavailable",
        ToolGatewayErrorFields::default(),
    );
    assert_eq!(err.to_string(), "portal catalog unavailable");
    let fields = err.gateway_fields().expect("gateway-derived error");
    assert_eq!(fields.code, "GATEWAY_ERROR");
    assert_eq!(fields.status, None);
    assert_eq!(fields.request_id, None);
    assert!(!fields.retryable);
    assert!(err.is_portal_connector_unavailable());
    assert!(!err.is_portal_tools_unavailable());
    assert!(!err.is_invalid_connector_slug());
}

#[test]
fn tools_unavailable_keeps_code_status_and_request_id() {
    // test_connector_wire_identity.py:219-228: a bad tools body raises
    // PortalToolsUnavailable("portal tools unavailable", code="INVALID_RESPONSE",
    // status=200, request_id="bad-id") and the request id survives.
    let err = PortalError::portal_tools_unavailable(
        "portal tools unavailable",
        ToolGatewayErrorFields {
            code: "INVALID_RESPONSE".to_string(),
            status: Some(200),
            request_id: Some("bad-id".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(err.to_string(), "portal tools unavailable");
    let fields = err.gateway_fields().expect("gateway-derived error");
    assert_eq!(fields.code, "INVALID_RESPONSE");
    assert_eq!(fields.status, Some(200));
    assert_eq!(fields.request_id.as_deref(), Some("bad-id"));
    assert!(!fields.retryable);
    // PortalToolsUnavailable is caught by both except clauses upstream.
    assert!(err.is_portal_tools_unavailable());
    assert!(err.is_portal_connector_unavailable());
    assert!(!err.is_invalid_connector_slug());
}

#[test]
fn transport_unavailable_keeps_retryable_flag() {
    // portal/client.py:178: transport failure -> PortalConnectorUnavailable(
    // "portal connector metadata unavailable", code="TRANSPORT_ERROR",
    // retryable=True).
    let err = PortalError::portal_connector_unavailable(
        "portal connector metadata unavailable",
        ToolGatewayErrorFields {
            code: "TRANSPORT_ERROR".to_string(),
            retryable: true,
            ..Default::default()
        },
    );
    assert_eq!(err.to_string(), "portal connector metadata unavailable");
    let fields = err.gateway_fields().expect("gateway-derived error");
    assert_eq!(fields.code, "TRANSPORT_ERROR");
    assert!(fields.retryable);
    assert!(err.is_portal_connector_unavailable());
    assert!(!err.is_portal_tools_unavailable());
}
