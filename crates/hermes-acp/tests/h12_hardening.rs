//! H12 ACP hardening integration tests (tasks 121–123).
//!
//! Wire-level coverage through the public [`Server::handle_line`] surface,
//! following the `tests/server_core.rs` / `tests/h27_probe_edges.rs`
//! pattern (raw JSON-RPC lines in, parsed wire values out). The
//! `src/server/mod.rs` unit tests pin the same behaviors in-process;
//! these tests pin them again at the transport boundary:
//! - 121: a second `initialize` renegotiates in place — same frozen
//!   capability table, updated version, live sessions survive and prompt.
//! - 122: `session/load` with a missing session id is `-32602`; an empty
//!   or unknown id parses but answers a `null` result, never an error.
//! - 123: `session/prompt` after `close_session` refuses as a result
//!   (`stop_reason: "refusal"`), and `session/load` answers `null`.

use hermes_acp::server::Server;
use hermes_acp::Outbound;
use serde_json::{json, Value};

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound json"))
        .collect()
}

fn init(server: &mut Server, version: u32, id: u64) -> Vec<Value> {
    parse(&server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"initialize","params":{{"protocolVersion":{version},"clientCapabilities":{{}},"clientInfo":{{"name":"h12","version":"1"}}}}}}"#,
    )))
}

fn new_session(server: &mut Server, id: u64) -> String {
    parse(&server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"session/new","params":{{"cwd":"/tmp/h12","mcpServers":[]}}}}"#,
    )))[0]["result"]["sessionId"]
        .as_str()
        .expect("minted session id")
        .to_string()
}

#[test]
fn h121_capability_renegotiation_keeps_sessions() {
    let mut server = Server::new();
    let v = init(&mut server, 1, 1);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0]["result"]["protocolVersion"], 1);
    assert_eq!(v[0]["result"]["agentCapabilities"]["loadSession"], true);
    let sid = new_session(&mut server, 2);

    // Renegotiation: a second initialize re-answers the same frozen
    // capability table at the new version; sessions survive.
    let v = init(&mut server, 2, 3);
    assert_eq!(v.len(), 1, "renegotiation answers exactly once");
    assert_eq!(v[0]["id"], 3);
    assert_eq!(v[0]["result"]["protocolVersion"], 2);
    assert_eq!(v[0]["result"]["agentCapabilities"]["loadSession"], true);
    assert_eq!(
        v[0]["result"]["agentCapabilities"]["promptCapabilities"]["image"],
        true
    );
    assert_eq!(
        v[0]["result"]["agentCapabilities"]["sessionCapabilities"],
        json!({"fork": {}, "list": {}, "resume": {}})
    );
    assert_eq!(v[0]["result"]["authMethods"], json!([]));
    assert_eq!(server.protocol_version(), 2);
    assert_eq!(server.session_count(), 1);

    // The pre-renegotiation session still prompts (update + response).
    let v = parse(&server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"hi"}}]}}}}"#,
    )));
    assert_eq!(v.len(), 2, "one update plus one response");
    assert_eq!(v[0]["method"], "session/update");
    assert_eq!(v[0]["params"]["sessionId"], sid);
    assert_eq!(v[1]["id"], 4);
    assert_eq!(v[1]["result"]["stopReason"], "end_turn");
}

#[test]
fn h122_session_load_missing_session_id_is_32602() {
    let mut server = Server::new();
    init(&mut server, 1, 1);

    // No params object at all: typed invalid-params, never a null result.
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":2,"method":"session/load","params":{}}"#,
    );
    let v = parse(&out);
    assert_eq!(v[0]["id"], 2);
    assert_eq!(v[0]["error"]["code"], -32602);

    // Present-but-wrong shape (no sessionId): same typed error.
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":3,"method":"session/load","params":{"cwd":"/"}}"#,
    );
    let v = parse(&out);
    assert_eq!(v[0]["error"]["code"], -32602);

    // Empty id parses but names no live session: null result, no error.
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":4,"method":"session/load","params":{"sessionId":""}}"#,
    );
    let v = parse(&out);
    assert_eq!(v[0]["result"], Value::Null);
    assert!(v[0].get("error").is_none());

    // Unknown id: same frozen null-result behavior (acp-contract.md:39).
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":5,"method":"session/load","params":{"sessionId":"ghost"}}"#,
    );
    let v = parse(&out);
    assert_eq!(v[0]["result"], Value::Null);
    assert!(v[0].get("error").is_none());
}

#[test]
fn h123_prompt_after_session_close_refuses() {
    let mut server = Server::new();
    init(&mut server, 1, 1);
    let sid = new_session(&mut server, 2);

    server.close_session(&sid);
    assert_eq!(server.session_count(), 0);
    server.close_session(&sid);
    assert_eq!(server.session_count(), 0, "close is idempotent");

    // Prompt on the freed id refuses as a result, not an error.
    let v = parse(&server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"hi"}}]}}}}"#,
    )));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0]["result"]["stopReason"], "refusal");
    assert!(v[0].get("error").is_none());

    // Load on the freed id answers null — no leaked state.
    let v = parse(&server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"session/load","params":{{"sessionId":"{sid}"}}}}"#,
    )));
    assert_eq!(v[0]["result"], Value::Null);

    // The registry is reusable after the close.
    let sid2 = new_session(&mut server, 5);
    assert!(!sid2.is_empty());
    assert_eq!(server.session_count(), 1);
}
