//! H27 second ACP probe wave (tasks 271-274).
//!
//! Fixture-driven probes over the real ACP state machine:
//! - 271: cancel notification, mid-stream cancel, close, close idempotence,
//!   load-after-close null, prompt-after-close refusal.
//! - 272: tool-call open/update notification order and wire fields.
//! - 273: permission decision matrix, including every fail-closed default.
//! - 274: a recorded loopback-free latency sample for initialize/new/prompt.

use std::time::Instant;

use hermes_acp::server::permission::{terminal_tool_update, Decision, Grant, PermissionReply};
use hermes_acp::server::turn::{TurnContext, TurnEvent, TurnStream};
use hermes_acp::server::Server;
use hermes_acp::types::{
    PromptParams, RequestPermissionParams, RequestPermissionResult, ToolCallStatus, ToolKind,
};
use hermes_acp::Outbound;
use serde_json::{json, Value};

const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../verification/fixtures/acp"
);

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURE_DIR}/{name}.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {path}: {e}"));
    serde_json::from_str(&text).expect("fixture json")
}

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound json"))
        .collect()
}

fn init(server: &mut Server) {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"h27","version":"1"}}}"#,
    );
    assert_eq!(out.len(), 1);
}

fn new_session(server: &mut Server) -> String {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp/h27","mcpServers":[]}}"#,
    );
    parse(&out)[0]["result"]["sessionId"]
        .as_str()
        .expect("minted session id")
        .to_string()
}

#[test]
fn cancel_and_close_paths_are_fixture_bounded() {
    // Task 271.
    let f = fixture("h27_cancel_close");
    let mut server = Server::new();
    init(&mut server);
    let sid = new_session(&mut server);

    // A cancel notification is accepted and produces no output on the sync
    // surface; the transport owns the turn flag.
    let mut cancel = f["cancel"]["notification"].clone();
    cancel["params"]["sessionId"] = json!(sid);
    assert!(
        server
            .handle_line(&serde_json::to_string(&cancel).unwrap())
            .is_empty(),
        "cancel notification must not produce a response"
    );

    // Mid-stream cancel: two chunks, then stop with the cancelled reason.
    let params: PromptParams =
        serde_json::from_value(json!({"sessionId": sid, "prompt": []})).unwrap();
    let ctx = TurnContext::new();
    let cancel_handle = ctx.clone();
    server.set_turn_handler(Box::new(SlowStream {
        cancel_handle,
        chunks: f["cancel"]["chunks"].as_u64().unwrap() as usize,
        cancel_after: f["cancel"]["cancel_after"].as_u64().unwrap() as usize,
    }));
    let out = server.prompt_turn(&params, &ctx);
    assert_eq!(
        out.notifications.len(),
        f["cancel"]["expected_notifications"].as_u64().unwrap() as usize
    );
    let result: Value = serde_json::from_value(out.response.result).unwrap();
    assert_eq!(result["stopReason"], f["cancel"]["stop_reason"]);

    // Close frees the registry and is idempotent.
    server.close_session(&sid);
    assert_eq!(
        server.session_count(),
        f["close"]["expected_session_count"].as_u64().unwrap() as usize
    );
    server.close_session(&sid);
    assert_eq!(server.session_count(), 0, "close is idempotent");

    // Load after close answers a null result.
    let load = server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"session/load","params":{{"sessionId":"{sid}","cwd":"/tmp/h27","mcpServers":[]}}}}"#
    ));
    assert_eq!(parse(&load)[0]["result"], f["close"]["load_result"]);

    // Prompt after close refuses, as a result rather than an error.
    let prompt = server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[]}}}}"#
    ));
    let v = parse(&prompt);
    assert_eq!(
        v[0]["result"]["stopReason"],
        f["close"]["prompt_stop_reason"]
    );
    assert!(v[0].get("error").is_none());
}

#[test]
fn tool_call_notifications_have_fixture_shapes() {
    // Task 272.
    let f = fixture("h27_tool_notifications");
    let mut server = Server::new();
    init(&mut server);
    let sid = new_session(&mut server);

    let mut events = Vec::new();
    for event in f["events"].as_array().expect("events") {
        match event["type"].as_str().expect("type") {
            "tool_call" => events.push(TurnEvent::ToolCall {
                id: event["id"].as_str().unwrap().into(),
                title: event["title"].as_str().unwrap().into(),
                kind: serde_json::from_value::<ToolKind>(event["kind"].clone()).unwrap(),
            }),
            "tool_call_update" => events.push(TurnEvent::ToolCallUpdate {
                id: event["id"].as_str().unwrap().into(),
                status: serde_json::from_value::<ToolCallStatus>(event["status"].clone()).unwrap(),
                fields: Vec::new(),
            }),
            other => panic!("unknown event type {other}"),
        }
    }

    server.set_turn_handler(Box::new(ScriptedTurn { events }));
    let params: PromptParams =
        serde_json::from_value(json!({"sessionId": sid, "prompt": []})).unwrap();
    let out = server.prompt_turn(&params, &TurnContext::new());
    let notifications = parse(
        &out.notifications
            .iter()
            .map(|n| Outbound::Notification(n.clone()))
            .collect::<Vec<_>>(),
    );
    assert_eq!(notifications.len(), 3);
    for (actual, expected) in notifications.iter().zip(f["events"].as_array().unwrap()) {
        let update = &actual["params"]["update"];
        assert_eq!(actual["method"], "session/update");
        assert_eq!(actual["params"]["sessionId"], sid);
        for (key, value) in expected["expected"].as_object().expect("expected shape") {
            assert_eq!(&update[key], value, "field {key}");
        }
    }
}

#[test]
fn permission_denial_matrix_is_fixture_bounded() {
    // Task 273.
    let denied = fixture("permission-denied");
    let request = denied["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == "permission-request")
        .expect("permission step");
    let params: RequestPermissionParams =
        serde_json::from_value(request["request"]["params"].clone()).unwrap();
    let f = fixture("h27_permission_matrix");
    let server = Server::new();

    for case in f["cases"].as_array().expect("cases") {
        let reply = match case["reply_kind"].as_str() {
            Some("no_reply") => PermissionReply::NoReply,
            Some("timeout") => PermissionReply::Timeout,
            _ => PermissionReply::Responded(
                serde_json::from_value::<RequestPermissionResult>(
                    json!({"outcome": case["reply"].clone()}),
                )
                .expect("reply shape"),
            ),
        };
        let decision = server.permission_decide(&reply, &params.options);
        assert_eq!(
            decision_label(&decision),
            case["decision"],
            "{}",
            case["name"]
        );
        let bubble = terminal_tool_update(&params.tool_call, &decision);
        let status = serde_json::to_value(bubble.status.expect("terminal status")).unwrap();
        assert_eq!(status, case["terminal"], "{}", case["name"]);
    }
}

#[test]
fn acp_core_latency_is_recorded() {
    // Task 274: loopback-free state-machine sample. Record, no threshold.
    let mut server = Server::new();
    let init_line = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"h27","version":"1"}}}"#;
    let start = Instant::now();
    for _ in 0..1_000 {
        let _ = server.handle_line(init_line);
    }
    let init_ns = start.elapsed().as_nanos() as f64 / 1_000.0;

    let start = Instant::now();
    let mut sid = String::new();
    for _ in 0..1_000 {
        let out = server.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp/h27","mcpServers":[]}}"#,
        );
        sid = parse(&out)[0]["result"]["sessionId"]
            .as_str()
            .expect("session id")
            .to_string();
    }
    let new_ns = start.elapsed().as_nanos() as f64 / 1_000.0;

    let prompt = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"ping"}}]}}}}"#
    );
    let start = Instant::now();
    for _ in 0..1_000 {
        let out = server.handle_line(&prompt);
        assert_eq!(out.len(), 2, "one update plus one response");
    }
    let prompt_ns = start.elapsed().as_nanos() as f64 / 1_000.0;

    println!(
        "acp latency: initialize={init_ns:.0} ns/op, session/new={new_ns:.0} ns/op, prompt.echo={prompt_ns:.0} ns/op"
    );
    assert!(init_ns > 0.0 && new_ns > 0.0 && prompt_ns > 0.0);
}

fn decision_label(decision: &Decision) -> String {
    match decision {
        Decision::Deny => "deny".into(),
        Decision::Timeout => "timeout".into(),
        Decision::Allow(Grant::Once) => "allow:once".into(),
        Decision::Allow(Grant::Session) => "allow:session".into(),
        Decision::Allow(Grant::Always) => "allow:always".into(),
    }
}

struct SlowStream {
    cancel_handle: TurnContext,
    chunks: usize,
    cancel_after: usize,
}

impl TurnStream for SlowStream {
    fn run(
        &mut self,
        ctx: &TurnContext,
        _params: &PromptParams,
        yield_event: &mut dyn FnMut(TurnEvent),
    ) {
        for i in 0..self.chunks {
            if ctx.cancelled() {
                return;
            }
            if i >= self.cancel_after {
                self.cancel_handle.cancel();
            }
            yield_event(TurnEvent::MessageChunk(format!("chunk {i}")));
        }
    }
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
