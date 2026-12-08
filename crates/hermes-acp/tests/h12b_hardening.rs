//! H12 ACP hardening, batch b (tasks 124-126).
//!
//! - 124: tool-call notifications keep yield order on the wire.
//! - 125: a permission-request timeout defaults to deny.
//! - 126: transcripts and fixtures carry no credentials.

use hermes_acp::Outbound;
use hermes_acp::server::Server;
use hermes_acp::server::permission::Decision;
use hermes_acp::server::permission::PermissionReply;
use hermes_acp::server::permission::terminal_tool_update;
use hermes_acp::server::turn::TurnContext;
use hermes_acp::server::turn::TurnEvent;
use hermes_acp::server::turn::TurnStream;
use hermes_acp::types::PromptParams;
use hermes_acp::types::RequestPermissionParams;
use hermes_acp::types::ToolCallStatus;
use hermes_acp::types::ToolKind;
use serde_json::Value;

const FIXTURE_DIR: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../verification/fixtures/acp");

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound json"))
        .collect()
}

fn init(server: &mut Server) {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"h12b","version":"1"}}}"#,
    );
    assert_eq!(out.len(), 1);
}

fn new_session(server: &mut Server) -> String {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp/h12b","mcpServers":[]}}"#,
    );
    parse(&out)[0]["result"]["sessionId"]
        .as_str()
        .expect("minted session id")
        .to_string()
}

fn kind(name: &str) -> ToolKind {
    serde_json::from_value(Value::String(name.into())).expect("tool kind")
}

fn status(name: &str) -> ToolCallStatus {
    serde_json::from_value(Value::String(name.into())).expect("tool status")
}

#[test]
fn tool_call_notifications_preserve_yield_order() {
    // Task 124: interleaved tools hit the wire in yield order, each
    // open before its updates, terminal status last per tool.
    let mut server = Server::new();
    init(&mut server);
    let sid = new_session(&mut server);

    let events = vec![
        TurnEvent::ToolCall {
            id: "t1".into(),
            title: "read file".into(),
            kind: kind("read"),
        },
        TurnEvent::ToolCallUpdate {
            id: "t1".into(),
            status: status("in_progress"),
            fields: Vec::new(),
        },
        TurnEvent::ToolCall {
            id: "t2".into(),
            title: "run tests".into(),
            kind: kind("execute"),
        },
        TurnEvent::ToolCallUpdate {
            id: "t1".into(),
            status: status("completed"),
            fields: Vec::new(),
        },
        TurnEvent::ToolCallUpdate {
            id: "t2".into(),
            status: status("failed"),
            fields: Vec::new(),
        },
    ];
    server.set_turn_handler(Box::new(ScriptedTurn { events }));
    let params: PromptParams = serde_json::from_value(serde_json::json!({
        "sessionId": sid,
        "prompt": [],
    }))
    .unwrap();
    let out = server.prompt_turn(&params, &TurnContext::new());
    let notes = parse(
        &out.notifications
            .iter()
            .map(|n| Outbound::Notification(n.clone()))
            .collect::<Vec<_>>(),
    );

    assert_eq!(notes.len(), 5, "one wire update per event");
    let tags: Vec<&str> = notes
        .iter()
        .map(|n| n["params"]["update"]["sessionUpdate"].as_str().unwrap())
        .collect();
    assert_eq!(
        tags,
        vec![
            "tool_call",
            "tool_call_update",
            "tool_call",
            "tool_call_update",
            "tool_call_update",
        ]
    );
    let ids: Vec<&str> = notes
        .iter()
        .map(|n| n["params"]["update"]["toolCallId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["t1", "t1", "t2", "t1", "t2"]);
    let statuses: Vec<&str> = notes
        .iter()
        .map(|n| n["params"]["update"]["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        statuses,
        vec!["pending", "in_progress", "pending", "completed", "failed"]
    );
    for n in &notes {
        assert_eq!(n["method"], "session/update");
        assert_eq!(n["params"]["sessionId"], sid);
    }
    // Each open precedes its own updates on the wire.
    assert_eq!(ids.iter().position(|i| *i == "t1"), Some(0));
    assert_eq!(ids.iter().position(|i| *i == "t2"), Some(2));
    assert!(ids.iter().rposition(|i| *i == "t1").unwrap() > 0);
    assert!(ids.iter().rposition(|i| *i == "t2").unwrap() > 2);
    let result: Value = serde_json::from_value(out.response.result).unwrap();
    assert_eq!(result["stopReason"], "end_turn");
}

#[test]
fn permission_timeout_defaults_to_deny() {
    // Task 125: a timeout is its own verdict but still fail-closed:
    // never an allow, bubble ends failed.
    let path = format!("{FIXTURE_DIR}/permission-denied.json");
    let raw = std::fs::read_to_string(&path).expect("permission fixture");
    let doc: Value = serde_json::from_str(&raw).expect("fixture json");
    let raw_params = doc["steps"][0]["request"]["params"].clone();
    let params: RequestPermissionParams =
        serde_json::from_value(raw_params).unwrap();

    assert_eq!(
        hermes_acp::server::PERMISSION_TIMEOUT_SECS,
        60.0,
        "timeout bound stays at the upstream default"
    );
    let server = Server::new();
    let timeout =
        server.permission_decide(&PermissionReply::Timeout, &params.options);
    assert_eq!(timeout, Decision::Timeout, "timeout verdict");
    assert!(!timeout.is_allow(), "timeout must not allow");
    let bubble = terminal_tool_update(&params.tool_call, &timeout);
    let rendered = serde_json::to_value(&bubble).unwrap();
    assert_eq!(rendered["status"], "failed");
    // The silent sibling (EOF/disconnect) denies outright.
    assert_eq!(
        server.permission_decide(&PermissionReply::NoReply, &params.options),
        Decision::Deny,
    );
}

#[test]
fn transcripts_and_fixtures_carry_no_credentials() {
    // Task 126: static audit. Committed ACP fixtures plus one live
    // turn transcript match none of the secret shapes the permission
    // redactor covers (kv pairs, bearer, token formats).
    let kv = regex::Regex::new(
        r#"(?i)\b(api[_-]?key|secret|token|passwd|password|auth[_-]?token|access[_-]?key)\s*([:=])\s*("[^"]*"|'[^']*'|\S+)"#,
    )
    .unwrap();
    let bearer =
        regex::Regex::new(r#"(?i)\bBearer\s+[A-Za-z0-9\-._~+/=]+"#).unwrap();
    let token = regex::Regex::new(
        r#"\b(AKIA[0-9A-Z]{16}|gh[po]_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,})\b"#,
    )
    .unwrap();
    let names = [
        "ide-client-session.json",
        "permission-denied.json",
        "h27_cancel_close.json",
        "h27_permission_matrix.json",
        "h27_tool_notifications.json",
    ];
    for name in names {
        let path = format!("{FIXTURE_DIR}/{name}");
        let text = std::fs::read_to_string(&path).expect("fixture text");
        assert!(!kv.is_match(&text), "credential assignment in {name}");
        assert!(!bearer.is_match(&text), "bearer token in {name}");
        assert!(!token.is_match(&text), "token-shaped secret in {name}");
    }

    // The live transcript path: one benign turn serializes clean.
    let mut server = Server::new();
    init(&mut server);
    let sid = new_session(&mut server);
    let params: PromptParams = serde_json::from_value(serde_json::json!({
        "sessionId": sid,
        "prompt": [{"type": "text", "text": "ping"}],
    }))
    .unwrap();
    let out = server.prompt_turn(&params, &TurnContext::new());
    let mut transcript = String::new();
    for n in &out.notifications {
        transcript.push_str(&Outbound::Notification(n.clone()).to_line());
    }
    transcript.push_str(&Outbound::Response(out.response).to_line());
    assert!(!kv.is_match(&transcript));
    assert!(!bearer.is_match(&transcript));
    assert!(!token.is_match(&transcript));
}

struct ScriptedTurn {
    events: Vec<TurnEvent>,
}

impl TurnStream for ScriptedTurn {
    fn run(
        &mut self,
        _ctx: &TurnContext,
        _params: &PromptParams,
        yield_event: &mut dyn FnMut(TurnEvent),
    ) {
        for event in self.events.drain(..) {
            yield_event(event);
        }
    }
}
