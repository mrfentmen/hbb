//! Gateway server core tests (tasks 58/59 + fixture round-trip).
//!
//! - Task 58: a real-client attach over real TCP (localhost, ephemeral
//!   port) — connect, bearer-auth, ping, session create, prompt stream.
//! - Task 59: malformed JSON, oversized line rejection before buffering,
//!   unknown method -32601.
//! - Fixture pass: every `verification/fixtures/gateway/*.json` case is
//!   replayed through the state machine and the wire shapes asserted.
//! - Task 56: approval EOF ⇒ deny (fail-closed).
//! - Task 57: reconnect replay from a sequence id.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex};

use hermes_gateway::server::tcp;
use hermes_gateway::server::{AuthConfig, Outbound, ServerCore, TurnHandler, MAX_LINE};
use serde_json::{json, Value};

#[allow(dead_code)]
fn server() -> Arc<Mutex<ServerCore>> {
    Arc::new(Mutex::new(ServerCore::new(AuthConfig {
        token: Some("test-token-1".into()),
    })))
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/fixtures/gateway")
        .join(name);
    serde_json::from_str(
        &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}")),
    )
    .expect("fixture json")
}

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound parses"))
        .collect()
}

// ---------------------------------------------------------------------
// Task 59: malformed + oversized + unknown-method
// ---------------------------------------------------------------------

#[test]
fn malformed_json_is_parse_error_32700() {
    let mut s = ServerCore::new(AuthConfig::default());
    let v = parse(&s.handle_line("{not json"));
    assert_eq!(v[0]["error"]["code"], -32700);
}

#[test]
fn oversized_line_rejected_before_buffering() {
    let mut s = ServerCore::new(AuthConfig::default());
    let big = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_LINE + 1));
    let v = parse(&s.handle_line(&big));
    assert_eq!(v[0]["error"]["code"], -32600);
    assert!(v[0]["error"]["message"]
        .as_str()
        .unwrap()
        .contains("rejected before buffering"));
}

#[test]
fn unknown_method_is_32601_with_contract_message() {
    let mut s = ServerCore::new(AuthConfig::default());
    let fixture = fixture("unknown_method.json");
    let request = serde_json::to_string(&fixture["request"]).unwrap();
    let v = parse(&s.handle_line(&request));
    assert_eq!(v[0]["error"]["code"], -32601);
    assert_eq!(
        v[0]["error"]["message"],
        fixture["response"]["error"]["message"]
    );
    // id survives the rejection.
    assert_eq!(v[0]["id"], fixture["request"]["id"]);
}

#[test]
fn non_object_message_is_invalid_request() {
    let mut s = ServerCore::new(AuthConfig::default());
    let v = parse(&s.handle_line("42"));
    assert_eq!(v[0]["error"]["code"], -32600);
}

#[test]
fn typed_contract_violation_and_session_not_found_codes() {
    let mut s = ServerCore::new(AuthConfig::default());
    // Missing required session_id: typed 4000 (CONTRACT_VIOLATION).
    let v =
        parse(&s.handle_line(r#"{"jsonrpc":"2.0","id":61,"method":"session.resume","params":{}}"#));
    assert_eq!(v[0]["error"]["code"], 4000);
    assert_eq!(v[0]["error"]["message"], "session_id required");
    // Unknown session id: typed 4001 (SESSION_NOT_FOUND).
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":62,"method":"session.resume","params":{"session_id":"sess_missing"}}"#,
    ));
    assert_eq!(v[0]["error"]["code"], 4001);
    assert_eq!(v[0]["error"]["message"], "session not found");
}

// ---------------------------------------------------------------------
// Fixture round-trip: handshake.json + session.json + prompt.json shapes
// ---------------------------------------------------------------------

#[test]
fn fixture_handshake_shapes_round_trip() {
    let mut s = ServerCore::new(AuthConfig::default());
    let fixture = fixture("handshake.json");
    for case in fixture["cases"].as_array().unwrap() {
        let (Some(request), Some(expected)) = (case.get("request"), case.get("result")) else {
            continue;
        };
        let v = parse(&s.handle_line(&serde_json::to_string(request).unwrap()));
        assert_eq!(v[0]["id"], request["id"], "{}", case["name"]);
        assert_eq!(v[0]["result"], *expected, "{}", case["name"]);
    }
}

#[test]
fn fixture_session_create_shape_round_trips() {
    let mut s = ServerCore::new(AuthConfig::default());
    let fixture = fixture("session.json");
    let create = &fixture["cases"][0];
    let v = parse(&s.handle_line(&serde_json::to_string(&create["request"]).unwrap()));
    assert_eq!(v[0]["id"], create["request"]["id"]);
    // Required result fields (SessionCreateResult).
    for field in [
        "session_id",
        "stored_session_id",
        "message_count",
        "messages",
        "info",
    ] {
        assert!(v[0]["result"].get(field).is_some(), "missing {field}");
    }
    assert_eq!(v[0]["result"]["message_count"], 0);
    assert_eq!(v[0]["result"]["messages"], json!([]));
    // gateway.ready event follows (session-authority ready frame).
    assert_eq!(v[1]["method"], "event");
    assert_eq!(v[1]["params"]["type"], "gateway.ready");
    assert!(v[1]["params"]["payload"]["replay_epoch"].is_string());
}

#[test]
fn history_export_preserves_order_and_session_fixture_shapes() {
    struct FixtureAnswer;
    impl TurnHandler for FixtureAnswer {
        fn run_turn(&mut self, _session_id: &str, _prompt: &str) -> String {
            "fixture answer".into()
        }
    }

    let fixture = fixture("session.json");
    let names: Vec<&str> = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "session.create",
            "session.resume",
            "session.list",
            "session.history"
        ]
    );

    let mut s = ServerCore::new(AuthConfig::default());
    s.set_turn_handler(Box::new(FixtureAnswer));
    let create = &fixture["cases"][0]["request"];
    let v = parse(&s.handle_line(&serde_json::to_string(create).unwrap()));
    let sid = v[0]["result"]["session_id"].as_str().unwrap().to_string();
    assert_eq!(sid, "sess_00000001");

    let prompt = json!({
        "jsonrpc": "2.0", "id": 20, "method": "prompt.submit",
        "params": {"session_id": sid, "text": "fixture question"}
    });
    s.handle_line(&serde_json::to_string(&prompt).unwrap());

    // History is insertion order, row ids ascend, prompt then answer.
    let history = json!({
        "jsonrpc": "2.0", "id": 21, "method": "session.history",
        "params": {"session_id": sid}
    });
    let v = parse(&s.handle_line(&serde_json::to_string(&history).unwrap()));
    assert_eq!(v[0]["result"]["count"], 2);
    assert_eq!(v[0]["result"]["messages"][0]["role"], "user");
    assert_eq!(v[0]["result"]["messages"][0]["text"], "fixture question");
    assert_eq!(v[0]["result"]["messages"][0]["row_id"], 1);
    assert_eq!(v[0]["result"]["messages"][1]["role"], "assistant");
    assert_eq!(v[0]["result"]["messages"][1]["text"], "fixture answer");
    assert_eq!(v[0]["result"]["messages"][1]["row_id"], 2);

    // Resume returns the same order/count for the live session.
    let resume = json!({
        "jsonrpc": "2.0", "id": 22, "method": "session.resume",
        "params": {"session_id": sid}
    });
    let v = parse(&s.handle_line(&serde_json::to_string(&resume).unwrap()));
    assert_eq!(v[0]["result"]["session_id"], sid);
    assert_eq!(v[0]["result"]["message_count"], 2);
    assert_eq!(v[0]["result"]["messages"][0]["row_id"], 1);
    assert_eq!(v[0]["result"]["messages"][1]["row_id"], 2);

    // List carries metadata + last reply preview, never prompt content.
    let v = parse(&s.handle_line(r#"{"jsonrpc":"2.0","id":23,"method":"session.list"}"#));
    let row = &v[0]["result"]["sessions"][0];
    assert_eq!(row["id"], sid);
    assert_eq!(row["message_count"], 2);
    assert_eq!(row["preview"], "fixture answer");
    assert!(row.get("text").is_none(), "list row must not expose text");
    assert!(
        row.get("messages").is_none(),
        "list row must not expose messages"
    );
}

#[test]
fn fixture_stream_and_error_files_load() {
    let stream = fixture("stream.json");
    let frames = stream["frames"].as_array().expect("stream frames");
    assert_eq!(frames.len(), 8);
    assert_eq!(frames[0]["params"]["type"], "gateway.ready");
    for (i, frame) in frames.iter().skip(1).enumerate() {
        assert_eq!(frame["method"], "event");
        assert_eq!(frame["params"]["seq"], (i + 1) as u64);
        assert!(frame["params"]["session_id"].as_str().is_some());
        assert!(frame["params"]["type"].as_str().is_some());
    }

    let error = fixture("error.json");
    let errs = error["error_frames"].as_array().expect("error frames");
    assert_eq!(errs.len(), 6);
    let codes: Vec<i64> = errs
        .iter()
        .filter_map(|f| f["error"]["code"].as_i64())
        .collect();
    assert_eq!(codes, [-32601, 4000, 4064, 5035]);
    assert_eq!(
        error["reconnect"]["request"]["method"],
        "session.events.since"
    );
    assert_eq!(error["limits"]["_REPLAY_BUFFER_MAX"], 512);
}

#[test]
fn fixture_prompt_admission_shape_round_trips() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(
        r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{"title":"fixture"}}"#,
    );
    let fixture = fixture("prompt.json");
    let case = &fixture["cases"][0];
    let mut request = case["request"].clone();
    request["params"]["session_id"] = json!("sess_00000001");
    let v = parse(&s.handle_line(&serde_json::to_string(&request).unwrap()));
    let receipt = &v[0]["result"];
    for field in [
        "admission_id",
        "ref",
        "sequence",
        "status",
        "outcome",
        "authority_epoch",
        "execution_generation",
    ] {
        assert!(receipt.get(field).is_some(), "missing {field}");
    }
    assert_eq!(receipt["status"], "started");
    assert_eq!(receipt["authority_epoch"], 1);
    assert_eq!(receipt["ref"]["session_id"], "sess_00000001");
    // Stream frames carry the per-session seq (ready frame from create took 1).
    assert_eq!(v[1]["method"], "event");
    assert_eq!(v[1]["params"]["seq"], 2);
    assert_eq!(v[2]["params"]["seq"], 3);
    assert_eq!(v[3]["method"], "event");
    assert_eq!(v[3]["params"]["type"], "message.complete");
}

#[test]
fn fixture_interrupt_shape() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    let fixture = fixture("prompt.json");
    let interrupt = fixture["cases"][3]["request"].clone();
    let mut request = interrupt;
    request["params"]["session_id"] = json!("sess_00000001");
    let v = parse(&s.handle_line(&serde_json::to_string(&request).unwrap()));
    assert_eq!(v[0]["result"]["status"], "not_interrupted");
}

#[test]
fn fixture_approval_choices_end_with_deny() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    assert!(s.raise_approval("sess_00000001", "ap_fixture0001"));
    let fixture = fixture("approval.json");
    let case = &fixture["cases"][0];
    let mut request = case["request"].clone();
    request["params"]["session_id"] = json!("sess_00000001");
    let v = parse(&s.handle_line(&serde_json::to_string(&request).unwrap()));
    let choices = v[0]["result"]["approvals"][0]["choices"]
        .as_array()
        .unwrap();
    assert_eq!(choices.last().unwrap(), "deny");
    // Respond once resolves 1.
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":33,"method":"approval.respond","params":{"session_id":"sess_00000001","choice":"once","request_id":"ap_fixture0001"}}"#,
    ));
    assert_eq!(v[0]["result"]["resolved"], 1);
}

#[test]
fn fixture_clarify_lock_shapes() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    assert!(s.raise_clarify("sess_00000001", "cl_fixture0001", &["q1", "q2"]));
    let fixture = fixture("clarify.json");
    let v = parse(&s.handle_line(&serde_json::to_string(&fixture["cases"][0]["request"]).unwrap()));
    assert_eq!(v[0]["result"]["status"], "ok");
    assert_eq!(v[0]["result"]["remaining"], json!(["q2"]));
    // Resolving lock.
    let v = parse(&s.handle_line(&serde_json::to_string(&fixture["cases"][1]["request"]).unwrap()));
    assert_eq!(v[0]["result"]["remaining"], json!([]));
    // Expired after resolution: status, not error.
    let v = parse(&s.handle_line(&serde_json::to_string(&fixture["cases"][2]["request"]).unwrap()));
    assert_eq!(v[0]["result"]["status"], "expired");
}

#[test]
fn fixture_error_and_reconnect_shapes() {
    let mut s = ServerCore::new(AuthConfig::default());
    // -32601 typed error (error.json frame 3).
    let v = parse(&s.handle_line(r#"{"jsonrpc":"2.0","id":44,"method":"fixture.missing"}"#));
    assert_eq!(v[0]["error"]["code"], -32601);
    assert_eq!(
        v[0]["error"]["message"],
        "unknown method: fixture.missing — not available on this Hermes backend"
    );
    // Reconnect result shape (SessionEventsSinceResult required fields).
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":48,"method":"session.events.since","params":{"session_id":"sess_00000001","last_seen":0,"replay_epoch":"x"}}"#,
    ));
    for field in [
        "events",
        "latest_seq",
        "truncated",
        "count",
        "epoch",
        "open_requests",
    ] {
        assert!(v[0]["result"].get(field).is_some(), "missing {field}");
    }
    assert_eq!(v[0]["result"]["epoch"], s.replay_epoch());
}

// ---------------------------------------------------------------------
// Task 57: reconnect replay from a sequence id
// ---------------------------------------------------------------------

#[test]
fn reconnect_replays_from_sequence_id() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    s.handle_line(
        r#"{"jsonrpc":"2.0","id":20,"method":"prompt.submit","params":{"session_id":"sess_00000001","text":"fixture turn"}}"#,
    );
    // Watermark at 3 (ready=1, start=2, delta=3): replay must return seq 4 only.
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":30,"method":"session.events.since","params":{"session_id":"sess_00000001","last_seen":3}}"#,
    ));
    assert_eq!(v[0]["result"]["count"], 1);
    assert_eq!(v[0]["result"]["events"][0]["seq"], 4);
    assert_eq!(v[0]["result"]["events"][0]["type"], "message.complete");
    assert_eq!(v[0]["result"]["truncated"], false);
    assert_eq!(v[0]["result"]["epoch"], s.replay_epoch());
    // Full replay from 0 returns all four.
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":31,"method":"session.events.since","params":{"session_id":"sess_00000001","last_seen":0}}"#,
    ));
    assert_eq!(v[0]["result"]["count"], 4);
}

#[test]
fn replay_ring_evicts_fifo_and_reports_truncation() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    let cap = hermes_gateway::server::REPLAY_BUFFER_MAX;
    // Frozen contract §45: the ring is 512 frames, not more.
    assert_eq!(cap, 512, "upstream event_replay.py:29-37");
    for i in 0..(cap + 5) {
        let _ = s.session_event_for_test("sess_00000001", "notice", json!({"n": i}));
    }
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":30,"method":"session.events.since","params":{"session_id":"sess_00000001","last_seen":0}}"#,
    ));
    assert_eq!(v[0]["result"]["truncated"], true, "seq 0 predates eviction");
    assert_eq!(v[0]["result"]["count"], cap);
}

// ---------------------------------------------------------------------
// Task 56: approval EOF => deny
// ---------------------------------------------------------------------

#[test]
fn approval_eof_deny_is_fail_closed() {
    let mut s = ServerCore::new(AuthConfig::default());
    s.handle_line(r#"{"jsonrpc":"2.0","id":10,"method":"session.create","params":{}}"#);
    assert!(s.raise_approval("sess_00000001", "ap_1"));
    // EOF/disconnect: deny_pending resolves the card as a denial.
    assert_eq!(s.deny_pending("sess_00000001"), 1);
    // And the registry no longer holds it.
    let v = parse(&s.handle_line(
        r#"{"jsonrpc":"2.0","id":30,"method":"approval.pending","params":{"session_id":"sess_00000001"}}"#,
    ));
    assert_eq!(v[0]["result"]["approvals"], json!([]));
}

// ---------------------------------------------------------------------
// Task 58: real-client attach over real TCP (localhost, ephemeral port)
// ---------------------------------------------------------------------

fn read_value(reader: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read line");
    serde_json::from_str(line.trim()).expect("wire frame parses")
}

#[test]
fn real_tcp_attach_handshake_prompt_and_disconnect_reap() {
    let server = Arc::new(Mutex::new(ServerCore::new(AuthConfig {
        token: Some("test-token-1".into()),
    })));
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let addr = listener.local_addr;

    // Wrong token: connection refused (fail-closed).
    let wrong = TcpStream::connect(addr).expect("connect");
    let mut wrong_reader = BufReader::new(wrong);
    writeln!(wrong_reader.get_mut(), r#"Bearer wrong-token"#).unwrap();
    let v = read_value(&mut wrong_reader);
    assert_eq!(v["error"]["message"], "unauthorized");

    // Right token: handshake ok, ping, session create, prompt stream.
    let mut stream = TcpStream::connect(addr).expect("connect");
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    writeln!(stream, "Bearer test-token-1").unwrap();
    let ready = read_value(&mut reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");

    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{}}}}"#
    )
    .unwrap();
    let v = read_value(&mut reader);
    assert_eq!(v["result"]["pong"], true);

    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":2,"method":"session.create","params":{{"title":"tcp"}}}}"#
    )
    .unwrap();
    let v = read_value(&mut reader);
    assert_eq!(v["id"], 2);
    let sid = v["result"]["session_id"].as_str().unwrap().to_string();
    let ready = read_value(&mut reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");

    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":3,"method":"prompt.submit","params":{{"session_id":"{sid}","text":"hello over tcp"}}}}"#
    )
    .unwrap();
    let receipt = read_value(&mut reader);
    assert_eq!(receipt["result"]["status"], "started");
    let start = read_value(&mut reader);
    assert_eq!(start["params"]["type"], "message.start");
    let delta = read_value(&mut reader);
    assert_eq!(delta["params"]["payload"]["text"], "hello over tcp");
    let complete = read_value(&mut reader);
    assert_eq!(complete["params"]["type"], "message.complete");

    // Unknown method over the wire: -32601.
    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":4,"method":"nope.missing"}}"#
    )
    .unwrap();
    let v = read_value(&mut reader);
    assert_eq!(v["error"]["code"], -32601);

    // Disconnect: close_on_disconnect session is reaped (no leaked state).
    drop(stream);
    drop(reader);
    std::thread::sleep(std::time::Duration::from_millis(150));
    let count = server.lock().expect("lock").session_count();
    assert_eq!(count, 0, "close_on_disconnect session must be reaped");
}

#[test]
fn tcp_auth_missing_token_fails_closed() {
    // Server with NO token configured: every connection is rejected.
    let server = Arc::new(Mutex::new(ServerCore::new(AuthConfig { token: None })));
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let mut stream = TcpStream::connect(listener.local_addr).expect("connect");
    writeln!(stream, "Bearer anything").unwrap();
    let mut reader = BufReader::new(stream);
    let v = read_value(&mut reader);
    assert_eq!(v["error"]["message"], "unauthorized");
}
