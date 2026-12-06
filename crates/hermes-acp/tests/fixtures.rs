//! Committed ACP fixture round-trip tests
//! (`verification/fixtures/acp/`, tasks 78–79 Rust half):
//! deserialize each fixture's messages into typed values and re-serialize,
//! requiring the wire names and field order to be preserved exactly.

use hermes_acp::method;
use hermes_acp::*;
use serde_json::Value;

/// One fixture file's message stream as raw JSON values.
fn fixture_messages(name: &str) -> Vec<Value> {
    let path = format!("../../verification/fixtures/acp/{name}");
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let doc: Value = serde_json::from_str(&raw).unwrap();
    let steps = doc["steps"].as_array().expect("fixture steps array");
    let mut out = Vec::new();
    for step in steps {
        if let Some(r) = step.get("request") {
            out.push(r.clone());
        }
        if let Some(ns) = step.get("notifications").and_then(Value::as_array) {
            out.extend(ns.iter().cloned());
        }
        if let Some(r) = step.get("client_reply") {
            out.push(r.clone());
        }
        if let Some(r) = step.get("response") {
            out.push(r.clone());
        }
    }
    out
}

/// Round trip one raw wire message through its typed form.
fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(raw: &Value) -> T {
    let typed: T =
        serde_json::from_value(raw.clone()).unwrap_or_else(|e| panic!("deserialize {raw}: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(
        serde_json::to_string(&back).unwrap(),
        serde_json::to_string(raw).unwrap(),
        "round trip changed the wire shape"
    );
    typed
}

#[test]
fn ide_client_session_fixture_round_trips() {
    let messages = fixture_messages("ide-client-session.json");

    // Step 1: initialize.
    let req: Request = round_trip(&messages[0]);
    assert_eq!(req.method, method::INITIALIZE);
    let params: InitializeParams = round_trip(&req.params);
    assert_eq!(params.protocol_version, 1);
    assert_eq!(params.client_info.name, "local-acp-probe");

    let resp: Response = round_trip(&messages[1]);
    assert_eq!(resp.id, RequestId::Number(1));
    let result: InitializeResult = round_trip(&resp.result);
    let caps = result.agent_capabilities.expect("agentCapabilities");
    assert!(caps.load_session);
    assert!(caps.prompt_capabilities.as_ref().expect("prompt").image);
    assert!(caps.session_capabilities.is_some());
    assert_eq!(
        result.agent_info.as_ref().expect("agentInfo").name,
        "hermes-agent"
    );

    // Step 2: session/new.
    let req: Request = round_trip(&messages[2]);
    assert_eq!(req.method, method::SESSION_NEW);
    let params: NewSessionParams = round_trip(&req.params);
    assert_eq!(params.cwd, "/home/dev/project");
    assert!(params.mcp_servers.is_empty());

    let resp: Response = round_trip(&messages[3]);
    let result: NewSessionResult = round_trip(&resp.result);
    assert_eq!(result.session_id, "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77");
    let modes = result.modes.as_ref().expect("modes");
    assert_eq!(modes.current_mode_id, "default");
    assert_eq!(modes.available_modes.len(), 3);
    let models = result.models.as_ref().expect("models");
    assert_eq!(models.available_models[0].model_id, "fixture-model");

    // Step 3: session/prompt with text+image blocks, one session/update
    // notification, then the prompt response.
    let req: Request = round_trip(&messages[4]);
    assert_eq!(req.method, method::SESSION_PROMPT);
    let params: PromptParams = round_trip(&req.params);
    assert_eq!(params.prompt.len(), 2);
    assert!(matches!(params.prompt[0], ContentBlock::Text { .. }));
    assert!(matches!(params.prompt[1], ContentBlock::Image { .. }));

    let notif: Notification = round_trip(&messages[5]);
    assert_eq!(notif.method, method::SESSION_UPDATE);
    let update: SessionUpdateParams = round_trip(&notif.params);
    assert!(matches!(
        update.update.tag,
        SessionUpdateTag::Known(KnownSessionUpdateTag::AgentMessageChunk)
    ));
    assert!(matches!(
        update.update.content.as_ref().expect("content"),
        UpdateContent::Block(ContentBlock::Text { .. })
    ));

    let resp: Response = round_trip(&messages[6]);
    let result: PromptResult = round_trip(&resp.result);
    assert!(matches!(result.stop_reason, StopReason::EndTurn));
    let usage = result.usage.expect("usage");
    assert_eq!(
        (usage.input_tokens, usage.output_tokens, usage.total_tokens),
        (10, 5, 15)
    );

    assert_eq!(messages.len(), 7, "fixture message families covered");
}

#[test]
fn permission_denied_fixture_round_trips() {
    let messages = fixture_messages("permission-denied.json");

    // Agent -> client permission request.
    let req: Request = round_trip(&messages[0]);
    assert_eq!(req.method, method::REQUEST_PERMISSION);
    assert_eq!(req.id, RequestId::Number(42));
    let params: RequestPermissionParams = round_trip(&req.params);
    assert_eq!(params.session_id, "s1");
    assert!(matches!(
        params.tool_call.tag,
        SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate)
    ));
    assert_eq!(
        params.tool_call.tool_call_id.as_deref(),
        Some("perm-check-7")
    );
    assert!(matches!(
        params.tool_call.kind,
        Some(ToolKind::Known(KnownToolKind::Execute))
    ));
    assert!(matches!(
        params.tool_call.status,
        Some(ToolCallStatus::Known(KnownToolCallStatus::Pending))
    ));
    let option_ids: Vec<&str> = params
        .options
        .iter()
        .map(|o| o.option_id.as_str())
        .collect();
    assert_eq!(
        option_ids,
        vec![
            "allow_once",
            "allow_session",
            "allow_always",
            "deny",
            "deny_always"
        ]
    );
    // allow_session rides kind allow_always (ACP has no session kind,
    // permissions.py:43-45).
    let allow_session = &params.options[1];
    assert!(matches!(
        allow_session.kind,
        PermissionOptionKind::AllowAlways
    ));

    // Client reply: deny.
    let reply: Response = round_trip(&messages[1]);
    assert_eq!(reply.id, RequestId::Number(42));
    let result: RequestPermissionResult = round_trip(&reply.result);
    assert!(matches!(
        result.outcome.outcome,
        PermissionOutcomeKind::Selected
    ));
    assert_eq!(result.outcome.option_id.as_deref(), Some("deny"));

    assert_eq!(messages.len(), 2, "fixture message families covered");
}
