//! H10 gateway hardening pins (Hermes tasks 104 and 106).
//!
//! Tasks 101 (malformed frames), 102 (oversized payload), and 103 (unknown
//! method) are already pinned in `server_core.rs` and `transport_edges.rs`;
//! task 105 (abrupt-disconnect cleanup) and 108 (rapid reconnect) in
//! `server_core.rs` and `h25_probe_edges.rs`. This file adds only the two
//! behaviors with no committed pin.

use hermes_gateway::server::{AuthConfig, Outbound, ServerCore};
use serde_json::{json, Value};

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound parses"))
        .collect()
}

fn create_session(s: &mut ServerCore, title: &str) -> String {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "session.create",
        "params": {"title": title},
    });
    let v = parse(&s.handle_line(&request.to_string()));
    v[0]["result"]["session_id"]
        .as_str()
        .expect("session_id in create result")
        .to_string()
}

fn submit(s: &mut ServerCore, sid: &str, id: u32, text: &str) -> Vec<Value> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "prompt.submit",
        "params": {"session_id": sid, "text": text},
    });
    parse(&s.handle_line(&request.to_string()))
}

// Task 104: two live sessions never share event state. Every frame a submit
// emits carries its own session id, its payload holds only its own prompt
// text, and each session's seq counter is contiguous and independent.
#[test]
fn concurrent_sessions_keep_isolated_turn_state() {
    let mut s = ServerCore::new(AuthConfig::default());
    let alpha = create_session(&mut s, "alpha");
    let beta = create_session(&mut s, "beta");
    assert_ne!(alpha, beta, "distinct session ids");

    let alpha_frames = submit(&mut s, &alpha, 2, "alpha text");
    let beta_frames = submit(&mut s, &beta, 3, "beta text");

    let mut first_seqs = Vec::new();
    for (sid, other_text, frames) in [
        (&alpha, "beta text", &alpha_frames),
        (&beta, "alpha text", &beta_frames),
    ] {
        let events: Vec<&Value> = frames.iter().filter(|f| f["method"] == "event").collect();
        assert!(!events.is_empty(), "session {sid} emitted turn events");
        for event in &events {
            assert_eq!(
                event["params"]["session_id"],
                sid.as_str(),
                "event crossed session boundary: {event}"
            );
            assert!(
                !serde_json::to_string(event).unwrap().contains(other_text),
                "payload crossed session boundary: {event}"
            );
            if let Some(text) = event["params"]["payload"]["text"].as_str() {
                assert!(
                    text == "alpha text" || text == "beta text",
                    "unexpected payload text: {text}"
                );
            }
        }
        let seqs: Vec<u64> = events
            .iter()
            .map(|event| event["params"]["seq"].as_u64().expect("seq on event"))
            .collect();
        assert!(
            seqs.windows(2).all(|w| w[1] == w[0] + 1),
            "seq must be contiguous per session: {seqs:?}"
        );
        first_seqs.push(seqs[0]);
    }
    // Both sessions are fresh, so both counters start at the same offset.
    assert_eq!(first_seqs[0], first_seqs[1], "independent seq counters");
}

// Task 106: no error text carries a filesystem path or a credential. The
// token is installed deliberately so a leak would be visible.
#[test]
fn error_text_leaks_no_paths_or_credentials() {
    let secret = "integration-token-9f3a";
    let mut s = ServerCore::new(AuthConfig {
        token: Some(secret.into()),
    });
    let cases = [
        "{not json".to_string(),
        "42".to_string(),
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "session.resume",
            "params": {"session_id": "sess_missing"},
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "nope.missing", "params": {},
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "session.resume", "params": {},
        })
        .to_string(),
    ];

    for line in &cases {
        let v = parse(&s.handle_line(line));
        let message = v[0]["error"]["message"]
            .as_str()
            .unwrap_or_else(|| panic!("error message for {line}"));
        assert!(!message.contains(secret), "secret leaked: {message}");
        assert!(
            !message.contains("token") && !message.contains("Bearer"),
            "credential word leaked: {message}"
        );
        assert!(
            !message.contains('/') && !message.contains('\\') && !message.contains("Users"),
            "path-like text leaked: {message}"
        );
    }
}
