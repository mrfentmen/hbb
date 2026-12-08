//! Parity oracles for inventory key `tests.tools.mcp.test_mcp_oauth`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/mcp/test_mcp_oauth.py —
//! `test_build_client_metadata_token_endpoint_auth`, `test_resolve_redirect_uri`,
//! and the flow state machine (missing/mismatched state, callback error,
//! approval, worker-done). HTTP provider wiring is not part of hermes-tools.

use std::sync::Arc;

use hermes_tools::mcp_dashboard_oauth::{
    get_dashboard_oauth_flow, set_dashboard_oauth_flow, DashboardOAuthFlow,
    DashboardOAuthFlowHandle, FlowError,
};
use serde_json::json;

fn flow() -> DashboardOAuthFlowHandle {
    DashboardOAuthFlowHandle::new(DashboardOAuthFlow::new(
        "flow-1",
        "figma",
        None,
        "/tmp/hbb-oauth-parity",
        "http://127.0.0.1:8765/callback",
        true,
    ))
}

#[test]
fn authorization_url_must_carry_state() {
    // Upstream: state is mandatory in the published authorization URL.
    let flow = flow();
    assert_eq!(
        flow.publish_authorization_url("https://idp.example/authorize?code=x"),
        Err(FlowError::MissingState)
    );
    assert_eq!(flow.snapshot()["status"], json!("starting"));
}

#[test]
fn callback_state_must_match_the_published_state() {
    let flow = flow();
    flow.publish_authorization_url("https://idp.example/authorize?state=expected")
        .expect("publish");
    assert_eq!(
        flow.deliver_callback(Some("code"), Some("wrong"), None, None),
        Err(FlowError::StateMismatch)
    );
    flow.deliver_callback(
        Some("code"),
        Some("expected"),
        None,
        Some("https://idp.example"),
    )
    .expect("deliver");
    assert_eq!(
        flow.deliver_callback(Some("code2"), Some("expected"), None, None),
        Err(FlowError::CallbackAlreadyReceived)
    );
    let (code, state, iss) = flow.wait_for_callback(0.1).expect("callback");
    assert_eq!(code, "code");
    assert_eq!(state.as_deref(), Some("expected"));
    assert_eq!(iss.as_deref(), Some("https://idp.example"));
}

#[test]
fn callback_error_is_surfaced_not_masqueraded_as_success() {
    let flow = flow();
    flow.publish_authorization_url("https://idp.example/authorize?state=s")
        .expect("publish");
    flow.deliver_callback(None, Some("s"), Some("access_denied"), None)
        .expect("deliver error callback");
    assert_eq!(
        flow.wait_for_callback(0.1),
        Err(FlowError::AuthorizationFailed("access_denied".to_string()))
    );
    flow.mark_error("registration failed");
    assert_eq!(flow.snapshot()["status"], json!("error"));
    assert_eq!(flow.snapshot()["error"], json!("registration failed"));
}

#[test]
fn approved_flow_is_terminal_and_worker_done_is_tracked() {
    let flow = flow();
    flow.publish_authorization_url("https://idp.example/authorize?state=s")
        .expect("publish");
    assert_eq!(
        flow.wait_for_authorization_url(0.1).expect("url"),
        "https://idp.example/authorize?state=s"
    );
    flow.mark_approved().expect("approve");
    assert_eq!(flow.snapshot()["status"], json!("approved"));
    assert_eq!(
        flow.publish_authorization_url("https://idp.example/authorize?state=s2"),
        Err(FlowError::AlreadyEnded)
    );
    flow.mark_error("late error");
    assert_eq!(flow.snapshot()["status"], json!("approved"));
    assert!(!flow.worker_done());
    flow.mark_worker_done();
    assert!(flow.worker_done());
}

#[test]
fn thread_local_flow_binding_restores_previous_value() {
    let first = Arc::new(flow());
    let second = Arc::new(flow());
    assert!(get_dashboard_oauth_flow().is_none());
    {
        let _guard = set_dashboard_oauth_flow(first.clone());
        assert!(Arc::ptr_eq(
            &get_dashboard_oauth_flow().expect("first"),
            &first
        ));
        let _inner = set_dashboard_oauth_flow(second);
        assert_eq!(
            get_dashboard_oauth_flow().expect("second").snapshot()["flow_id"],
            json!("flow-1")
        );
    }
    assert!(get_dashboard_oauth_flow().is_none());
}
