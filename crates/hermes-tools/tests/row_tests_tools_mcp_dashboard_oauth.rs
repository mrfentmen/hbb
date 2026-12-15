//! Row parity for `tests.tools.mcp.test_mcp_dashboard_oauth` @ a6d60ed
//! (300 lines): the hosted-dashboard bridge for MCP OAuth browser callbacks.
//!
//! Upstream cases mirrored here against the real
//! [`DashboardOAuthFlowHandle`](hermes_tools::mcp_dashboard_oauth::DashboardOAuthFlowHandle):
//! publish exposes the authorization URL and the snapshot shape; RFC 9207
//! `iss` survives the callback bridge; one concurrent callback wins; a
//! failure marked before any redirect reaches the waiter and is never
//! clobbered (a delivered callback likewise survives a late `mark_error`);
//! empty exception text stays diagnosable.
//!
//! Seams with no Rust production surface in this crate (not asserted here):
//! the MCP SDK helpers (`_build_client_metadata`, `_configure_callback_port`,
//! `_make_callback_waiter`, `_make_redirect_handler`), `HermesTokenStorage`
//! snapshot/restore, the preregistered-loopback-listener case, and the
//! `MCPServerTask` connect-ladder parking case (no `mcp.oauth` / `mcp.client`
//! modules exist here). The re-mint-on-publish-after-end arm of current
//! upstream `publish_authorization_url` is likewise not ported: this crate
//! keeps the older ended-flow rejection pinned by
//! `parity_mcp_dashboard_oauth::double_publish_after_end_is_rejected`.

use std::sync::{Arc, Barrier};

use hermes_tools::mcp_dashboard_oauth::{
    exception_message, DashboardOAuthFlow, DashboardOAuthFlowHandle, FlowError,
};

fn flow(flow_id: &str) -> DashboardOAuthFlowHandle {
    DashboardOAuthFlowHandle::new(DashboardOAuthFlow::new(
        flow_id,
        "asana",
        None,
        "/tmp/hermes-test",
        &format!("https://agent.example/mcp/oauth/callback/{flow_id}"),
        false,
    ))
}

#[test]
fn dashboard_flow_exposes_authorization_url_and_accepts_callback() {
    let flow = flow("flow-retry");
    flow.publish_authorization_url("https://idp.example/authorize?state=s1")
        .unwrap();
    assert_eq!(
        flow.snapshot(),
        serde_json::json!({
            "flow_id": "flow-retry",
            "server_name": "asana",
            "status": "authorization_required",
            "authorization_url": "https://idp.example/authorize?state=s1",
            "error": null,
        })
    );
    flow.deliver_callback(Some("code-1"), Some("s1"), None, None)
        .unwrap();
    assert_eq!(
        flow.wait_for_callback(5.0).unwrap(),
        ("code-1".to_string(), Some("s1".to_string()), None)
    );
}

#[test]
fn dashboard_flow_preserves_rfc9207_iss() {
    // Upstream: mcp 2.x rejects an authorization response that omits `iss`
    // when the server advertised support (Cloudflare, Resend).
    let flow = flow("flow-iss");
    flow.publish_authorization_url("https://idp.example/authorize?state=s1")
        .unwrap();
    flow.deliver_callback(
        Some("code-1"),
        Some("s1"),
        None,
        Some("https://mcp.cloudflare.com"),
    )
    .unwrap();
    assert_eq!(
        flow.wait_for_callback(5.0).unwrap(),
        (
            "code-1".to_string(),
            Some("s1".to_string()),
            Some("https://mcp.cloudflare.com".to_string())
        )
    );
}

#[test]
fn dashboard_flow_accepts_only_one_concurrent_callback() {
    let flow = Arc::new(flow("flow-race"));
    flow.publish_authorization_url("https://idp.example/authorize?state=state")
        .unwrap();
    let start = Arc::new(Barrier::new(3));
    let outcomes = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let workers: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|code| {
            let (flow, start, outcomes) = (Arc::clone(&flow), Arc::clone(&start), Arc::clone(&outcomes));
            std::thread::spawn(move || {
                start.wait();
                let accepted = flow
                    .deliver_callback(Some(code), Some("state"), None, None)
                    .is_ok();
                outcomes
                    .lock()
                    .unwrap()
                    .push(if accepted { "accepted".to_string() } else { "rejected".to_string() });
            })
        })
        .collect();
    start.wait();
    for worker in workers {
        worker.join().unwrap();
    }
    let mut outcomes = outcomes.lock().unwrap().clone();
    outcomes.sort();
    assert_eq!(outcomes, ["accepted", "rejected"]);
    // The race loser sees the already-received refusal.
    assert_eq!(
        flow.deliver_callback(Some("three"), Some("state"), None, None),
        Err(FlowError::CallbackAlreadyReceived)
    );
}

#[test]
fn first_mark_error_reaches_waiter_and_is_never_clobbered() {
    let flow = flow("flow-err");
    flow.mark_error("OAuth cancelled by user");
    assert_eq!(flow.snapshot()["error"], "OAuth cancelled by user");
    assert_eq!(
        flow.wait_for_callback(5.0),
        Err(FlowError::AuthorizationFailed(
            "OAuth cancelled by user".to_string()
        ))
    );
    // The worker's follow-on mark_error (from the waiter's own failure)
    // must not overwrite the cause the dashboard polls.
    flow.mark_error("OAuth authorization failed: OAuth cancelled by user");
    assert_eq!(flow.snapshot()["error"], "OAuth cancelled by user");

    // A delivered callback likewise survives a late mark_error.
    let delivered = flow("flow-late");
    delivered
        .publish_authorization_url("https://idp.example/authorize?state=s9")
        .unwrap();
    delivered
        .deliver_callback(Some("code-9"), Some("s9"), None, None)
        .unwrap();
    delivered.mark_error("worker crashed after the browser redirected");
    let (code, state, _iss) = delivered.wait_for_callback(5.0).unwrap();
    assert_eq!((code.as_str(), state.as_deref()), ("code-9", Some("s9")));
}

#[test]
fn empty_exception_text_stays_diagnosable() {
    assert_eq!(exception_message("", "RuntimeError"), "RuntimeError");
    assert_eq!(exception_message("boom", "RuntimeError"), "boom");

    let flow = flow("flow-empty");
    flow.mark_error("");
    assert!(flow.snapshot()["error"]
        .as_str()
        .is_some_and(|error| !error.is_empty()));
    assert_eq!(
        flow.wait_for_callback(5.0),
        Err(FlowError::AuthorizationFailed(
            "MCP OAuth flow failed before the callback was received (empty error message)".to_string()
        ))
    );
}
