//! Wire-level gateway edge tests (tasks 60, 84, 85, 89):
//! - a slow consumer must not block another authenticated client;
//! - a slow consumer that disconnects must be reaped and its pending
//!   approval denied (the transport's write-error cleanup path);
//! - an oversized frame is rejected on the wire and the connection
//!   remains usable;
//! - a bad bearer token never reaches `gateway.ready`, and a good
//!   connection can replay its session events from sequence 0.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_gateway::server::tcp;
use hermes_gateway::server::{AuthConfig, ServerCore, MAX_LINE};
use serde_json::{json, Value};

fn server() -> Arc<Mutex<ServerCore>> {
    Arc::new(Mutex::new(ServerCore::new(AuthConfig {
        token: Some("test-token-1".into()),
    })))
}

fn connect(addr: SocketAddr) -> (TcpStream, BufReader<TcpStream>) {
    let stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .expect("write timeout");
    let reader = BufReader::new(stream.try_clone().expect("clone socket"));
    (stream, reader)
}

fn read_value(reader: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    let n = reader.read_line(&mut line).expect("read frame");
    assert!(n > 0, "connection closed before a frame arrived");
    serde_json::from_str(line.trim()).expect("frame is JSON")
}

fn send(stream: &mut TcpStream, id: u64, method: &str, params: Value) {
    let request = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    });
    writeln!(stream, "{request}").expect("write request");
}

fn authenticate(stream: &mut TcpStream, reader: &mut BufReader<TcpStream>, token: &str) {
    writeln!(stream, "Bearer {token}").expect("write handshake");
    let ready = read_value(reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");
}

fn create_session(stream: &mut TcpStream, reader: &mut BufReader<TcpStream>) -> String {
    send(stream, 1, "session.create", json!({}));
    let created = read_value(reader);
    let sid = created["result"]["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    let ready = read_value(reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");
    sid
}

fn wait_for_no_sessions(server: &Arc<Mutex<ServerCore>>) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if server.lock().expect("server lock").session_count() == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        server.lock().expect("server lock").session_count(),
        0,
        "disconnected client leaked a session"
    );
}

#[test]
fn slow_consumer_does_not_block_other_clients() {
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let (mut slow, mut slow_reader) = connect(listener.local_addr);
    authenticate(&mut slow, &mut slow_reader, "test-token-1");
    let sid = create_session(&mut slow, &mut slow_reader);

    // The server writes this turn back to a client that never reads it.
    send(
        &mut slow,
        2,
        "prompt.submit",
        json!({"session_id": sid, "text": "x".repeat(8 * 1024 * 1024)}),
    );
    std::thread::sleep(Duration::from_millis(150));

    let (mut fast, mut fast_reader) = connect(listener.local_addr);
    authenticate(&mut fast, &mut fast_reader, "test-token-1");
    let started = Instant::now();
    send(&mut fast, 1, "ping", json!({}));
    let pong = read_value(&mut fast_reader);
    assert_eq!(pong["result"]["pong"], true);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "slow consumer stalled another connection"
    );

    drop(slow);
    drop(slow_reader);
    drop(fast);
    drop(fast_reader);
    wait_for_no_sessions(&server);
}

#[test]
fn slow_consumer_disconnect_reaps_session_and_pending_approval() {
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let (mut slow, mut slow_reader) = connect(listener.local_addr);
    authenticate(&mut slow, &mut slow_reader, "test-token-1");
    let sid = create_session(&mut slow, &mut slow_reader);

    assert!(
        server
            .lock()
            .expect("server lock")
            .raise_approval(&sid, "ap_cleanup"),
        "approval registered"
    );
    send(
        &mut slow,
        2,
        "prompt.submit",
        json!({"session_id": sid, "text": "x".repeat(8 * 1024 * 1024)}),
    );
    std::thread::sleep(Duration::from_millis(150));

    drop(slow);
    drop(slow_reader);
    wait_for_no_sessions(&server);
    assert!(
        !server
            .lock()
            .expect("server lock")
            .raise_approval(&sid, "ap_after_disconnect"),
        "reaped session cannot hold an approval"
    );
}

#[test]
fn oversized_frame_is_rejected_on_wire_and_connection_recovers() {
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let (mut stream, mut reader) = connect(listener.local_addr);
    authenticate(&mut stream, &mut reader, "test-token-1");

    let oversized = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_LINE + 1));
    writeln!(stream, "{oversized}").expect("write oversized frame");
    let error = read_value(&mut reader);
    assert_eq!(error["error"]["code"], -32600);
    assert!(error["error"]["message"]
        .as_str()
        .expect("message")
        .contains("rejected before buffering"));

    send(&mut stream, 2, "ping", json!({}));
    let pong = read_value(&mut reader);
    assert_eq!(pong["result"]["pong"], true, "connection stayed usable");
}

#[test]
fn auth_failure_is_fail_closed_and_replay_resumes() {
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");

    let (mut bad, mut bad_reader) = connect(listener.local_addr);
    writeln!(bad, "Bearer wrong-token").expect("write bad handshake");
    let denied = read_value(&mut bad_reader);
    assert_eq!(denied["error"]["message"], "unauthorized");
    assert!(
        denied.get("params").is_none(),
        "no ready frame after denial"
    );
    drop(bad);
    drop(bad_reader);

    let (mut good, mut good_reader) = connect(listener.local_addr);
    authenticate(&mut good, &mut good_reader, "test-token-1");
    let sid = create_session(&mut good, &mut good_reader);
    send(
        &mut good,
        2,
        "prompt.submit",
        json!({"session_id": sid, "text": "replay me"}),
    );
    for expected in [
        "started",
        "message.start",
        "message.delta",
        "message.complete",
    ] {
        let frame = read_value(&mut good_reader);
        let actual = frame["result"]["status"]
            .as_str()
            .or_else(|| frame["params"]["type"].as_str())
            .expect("frame kind");
        assert_eq!(actual, expected);
    }

    send(
        &mut good,
        3,
        "session.events.since",
        json!({"session_id": sid, "last_seen": 0}),
    );
    let replay = read_value(&mut good_reader);
    assert_eq!(replay["result"]["count"], 4);
    assert_eq!(replay["result"]["events"][0]["type"], "gateway.ready");
    assert_eq!(replay["result"]["events"][3]["type"], "message.complete");
    assert_eq!(replay["result"]["truncated"], false);
}
