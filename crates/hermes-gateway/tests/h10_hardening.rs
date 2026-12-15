//! H10 gateway hardening pins (Hermes tasks 104, 106, 107).
//!
//! Tasks 101 (malformed frames), 102 (oversized payload), and 103 (unknown
//! method) are already pinned in `server_core.rs` and `transport_edges.rs`;
//! task 105 (abrupt-disconnect cleanup) and 108 (rapid reconnect) in
//! `server_core.rs` and `h25_probe_edges.rs`. This file pins the remaining
//! three: concurrent-session isolation (104), error-text leak audit (106),
//! and auth-token expiry mid-session (107).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_gateway::server::tcp;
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

// Task 104: sessions live concurrently with isolated state. Four threads
// share one core, each minting a session and submitting on it; every frame
// still carries its own session id, payloads never cross sessions, each
// session's history holds only its own turn, and seq counters stay
// contiguous and independent.
#[test]
fn concurrent_sessions_keep_isolated_turn_state() {
    let server = Arc::new(Mutex::new(ServerCore::new(AuthConfig::default())));
    let handles: Vec<_> = (0..4u32)
        .map(|i| {
            let server = Arc::clone(&server);
            std::thread::spawn(move || {
                let text = format!("prompt from worker {i}");
                let sid = {
                    let mut s = server.lock().expect("lock");
                    create_session(&mut s, &format!("worker-{i}"))
                };
                let frames = {
                    let mut s = server.lock().expect("lock");
                    submit(&mut s, &sid, 10 + i, &text)
                };
                (sid, text, frames)
            })
        })
        .collect();
    let mut turns = Vec::new();
    for handle in handles {
        turns.push(handle.join().expect("worker"));
    }

    let sids: Vec<&str> = turns.iter().map(|(sid, _, _)| sid.as_str()).collect();
    let mut distinct = sids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 4, "one session per worker");

    let mut first_seqs = Vec::new();
    for (sid, text, frames) in &turns {
        let events: Vec<&Value> = frames.iter().filter(|f| f["method"] == "event").collect();
        assert!(!events.is_empty(), "session {sid} emitted turn events");
        for event in &events {
            assert_eq!(
                event["params"]["session_id"],
                sid.as_str(),
                "event crossed session boundary: {event}"
            );
            for (_, other, _) in &turns {
                if other != text {
                    assert!(
                        !serde_json::to_string(event).unwrap().contains(other),
                        "payload crossed session boundary: {event}"
                    );
                }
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
    // Every session minted its own counter (ready=1, turn=2,3,4), so all
    // first turn seqs match despite the threads interleaving.
    assert!(
        first_seqs.iter().all(|seq| *seq == first_seqs[0]),
        "independent seq counters: {first_seqs:?}"
    );

    // Histories hold only the owning session's turn (echo handler).
    let mut s = server.lock().expect("lock");
    for (sid, text, _) in &turns {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 90,
            "method": "session.history",
            "params": {"session_id": sid},
        });
        let v = parse(&s.handle_line(&request.to_string()));
        assert_eq!(v[0]["result"]["count"], 2, "one turn in {sid}");
        assert_eq!(v[0]["result"]["messages"][0]["text"], text.as_str());
        assert_eq!(v[0]["result"]["messages"][1]["text"], text.as_str());
    }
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
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "session.history", "params": {},
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "prompt.submit",
            "params": {"session_id": "sess_missing"},
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "approval.respond",
            "params": {"session_id": "sess_missing", "choice": "once"},
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "session.interrupt",
            "params": {"session_id": "sess_missing"},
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

// Task 107: rotating the bearer token denies the old credential, and
// expiring it (`None`) denies everything — fail-closed either way.
#[test]
fn rotated_token_denies_old_bearer_and_expiry_denies_all() {
    let mut s = ServerCore::new(AuthConfig {
        token: Some("tok-first".into()),
    });
    assert!(s.authorize_bearer(Some("Bearer tok-first")));
    s.rotate_token(Some("tok-second".into()));
    assert!(
        !s.authorize_bearer(Some("Bearer tok-first")),
        "old bearer must fail after rotation"
    );
    assert!(s.authorize_bearer(Some("Bearer tok-second")));
    s.rotate_token(None);
    assert!(
        !s.authorize_bearer(Some("Bearer tok-second")),
        "expired token denies all"
    );
}

fn read_wire(reader: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read frame");
    serde_json::from_str(line.trim()).expect("wire frame parses")
}

// Task 107 (wire): a connection authenticated before rotation is denied on
// its next frame after the token changes; the session (created with
// `close_on_disconnect: false`) survives the drop and resumes under the
// new token with its turn history intact.
#[test]
fn expired_token_mid_session_denies_next_frame_and_reauth_resumes() {
    let server = Arc::new(Mutex::new(ServerCore::new(AuthConfig {
        token: Some("wire-tok-1".into()),
    })));
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");

    let mut stream = TcpStream::connect(listener.local_addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone socket"));
    writeln!(stream, "Bearer wire-tok-1").expect("handshake");
    assert_eq!(read_wire(&mut reader)["params"]["type"], "gateway.ready");

    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":1,"method":"session.create","params":{{"close_on_disconnect":false}}}}"#
    )
    .expect("create");
    let created = read_wire(&mut reader);
    let sid = created["result"]["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    assert_eq!(read_wire(&mut reader)["params"]["type"], "gateway.ready");

    let submit = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"prompt.submit","params":{{"session_id":"{sid}","text":"survive me"}}}}"#
    );
    writeln!(stream, "{submit}").expect("submit");
    assert_eq!(read_wire(&mut reader)["result"]["status"], "started");
    for _ in 0..3 {
        read_wire(&mut reader);
    }

    // Rotate server-side: the next frame on this connection fails closed
    // before any dispatch or state change.
    server
        .lock()
        .expect("lock")
        .rotate_token(Some("wire-tok-2".into()));
    writeln!(
        stream,
        r#"{{"jsonrpc":"2.0","id":3,"method":"ping","params":{{}}}}"#
    )
    .expect("ping after rotation");
    let denied = read_wire(&mut reader);
    assert_eq!(denied["error"]["code"], -32001);
    assert_eq!(denied["error"]["message"], "unauthorized");
    drop(stream);
    drop(reader);

    // Re-auth under the new token: the session and its turn survived.
    let mut stream = TcpStream::connect(listener.local_addr).expect("reconnect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone socket"));
    writeln!(stream, "Bearer wire-tok-2").expect("handshake");
    assert_eq!(read_wire(&mut reader)["params"]["type"], "gateway.ready");
    let history = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"session.history","params":{{"session_id":"{sid}"}}}}"#
    );
    writeln!(stream, "{history}").expect("history");
    let history = read_wire(&mut reader);
    assert_eq!(history["result"]["count"], 2);
    assert_eq!(history["result"]["messages"][0]["text"], "survive me");
    assert_eq!(history["result"]["messages"][1]["text"], "survive me");
}
