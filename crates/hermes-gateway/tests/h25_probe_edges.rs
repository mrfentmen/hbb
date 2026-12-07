//! H25 gateway probe wave two (tasks 251-254).
//!
//! Real TCP against the gateway server core, fixture-driven:
//! - 251: error-code paths (`-32700`, `-32600`, `-32601`, `4000`, `4001`,
//!   `-32001`) plus the recorded-but-unwired `4064`/`5035` fixture codes.
//! - 252: reconnect replay ordering from a watermark, no duplicates, stable
//!   epoch, and full replay from zero.
//! - 253: capability exchange is identical on the first connection and
//!   after reconnect, using `handshake.json` as the recorded expectation.
//! - 254: per-method request/response latency printed for the evidence
//!   record; no threshold is asserted (CI load varies), only that every
//!   sampled call returned a result.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_gateway::server::tcp;
use hermes_gateway::server::{AuthConfig, ServerCore};
use serde_json::{json, Value};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/fixtures/gateway")
        .join(name);
    serde_json::from_str(
        &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}")),
    )
    .expect("fixture json")
}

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

fn exchange(stream: &mut TcpStream, reader: &mut BufReader<TcpStream>, request: Value) -> Value {
    writeln!(stream, "{request}").expect("write request");
    read_value(reader)
}

fn timed_exchange(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    request: Value,
) -> (Value, u128) {
    let started = Instant::now();
    let response = exchange(stream, reader, request);
    (response, started.elapsed().as_micros())
}

fn authenticate(stream: &mut TcpStream, reader: &mut BufReader<TcpStream>) -> Value {
    writeln!(stream, "Bearer test-token-1").expect("write handshake");
    let ready = read_value(reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");
    ready
}

fn create_session(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    params: Value,
) -> (String, Value) {
    let created = exchange(
        stream,
        reader,
        json!({"jsonrpc": "2.0", "id": 10, "method": "session.create", "params": params}),
    );
    let sid = created["result"]["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    let ready = read_value(reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");
    (sid, ready)
}

fn capability_results(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    handshake: &Value,
) -> (Value, Value) {
    let cases = handshake["cases"].as_array().expect("handshake cases");
    let gateway_case = cases
        .iter()
        .find(|case| case["name"] == "gateway.capabilities")
        .expect("gateway capabilities case");
    let client_case = cases
        .iter()
        .find(|case| case["name"] == "client.capabilities")
        .expect("client capabilities case");

    let gateway = exchange(stream, reader, gateway_case["request"].clone());
    assert_eq!(gateway["result"], gateway_case["result"]);
    let client = exchange(stream, reader, client_case["request"].clone());
    assert_eq!(client["result"], client_case["result"]);
    (gateway, client)
}

#[test]
fn recorded_error_codes_are_probed_or_blocked() {
    // Task 251. The fixture records 4064/5035, but this build has no
    // profile/config backend or retiring mode to emit them; those stay
    // blocked and named in the evidence doc, never claimed as passed.
    let errors = fixture("error.json");
    let frames = errors["error_frames"].as_array().expect("error frames");
    let recorded: Vec<i64> = frames
        .iter()
        .filter_map(|frame| frame["error"]["code"].as_i64())
        .collect();
    for code in [-32601, 4000, 4064, 5035] {
        assert!(recorded.contains(&code), "recorded code {code} missing");
    }
    let unknown_message = frames
        .iter()
        .find(|frame| frame["error"]["code"] == -32601)
        .expect("unknown-method fixture frame")["error"]["message"]
        .as_str()
        .expect("unknown-method message");

    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");

    // -32001: bad bearer is rejected at the handshake, fail-closed.
    let (mut bad, mut bad_reader) = connect(listener.local_addr);
    writeln!(bad, "Bearer wrong-token").expect("write bad handshake");
    let denied = read_value(&mut bad_reader);
    assert_eq!(denied["error"]["code"], -32001);
    assert_eq!(denied["error"]["message"], "unauthorized");
    drop(bad);
    drop(bad_reader);

    let (mut stream, mut reader) = connect(listener.local_addr);
    authenticate(&mut stream, &mut reader);

    // -32700: malformed JSON.
    writeln!(stream, "{{not json").expect("write malformed frame");
    assert_eq!(read_value(&mut reader)["error"]["code"], -32700);

    // -32600: valid JSON that is not a request object.
    writeln!(stream, "42").expect("write non-object frame");
    assert_eq!(read_value(&mut reader)["error"]["code"], -32600);

    // -32601: unknown method, exact recorded contract text.
    let unknown = exchange(
        &mut stream,
        &mut reader,
        json!({"jsonrpc": "2.0", "id": 44, "method": "fixture.missing"}),
    );
    assert_eq!(unknown["error"]["code"], -32601);
    assert_eq!(unknown["error"]["message"], unknown_message);

    // 4000: params fail the contract schema.
    let contract = exchange(
        &mut stream,
        &mut reader,
        json!({"jsonrpc": "2.0", "id": 45, "method": "session.history", "params": {}}),
    );
    assert_eq!(contract["error"]["code"], 4000);

    // 4001: unknown session id.
    let missing = exchange(
        &mut stream,
        &mut reader,
        json!({"jsonrpc": "2.0", "id": 46, "method": "session.resume", "params": {"session_id": "sess_missing"}}),
    );
    assert_eq!(missing["error"]["code"], 4001);
}

#[test]
fn reconnect_replays_in_order_without_duplicates() {
    // Task 252.
    let fixture = fixture("h25_reconnect.json");
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");

    let (mut stream, mut reader) = connect(listener.local_addr);
    authenticate(&mut stream, &mut reader);
    let (sid, ready) = create_session(&mut stream, &mut reader, fixture["session"].clone());
    let expected_events = fixture["events"].as_array().expect("events");
    assert_eq!(ready["params"]["seq"], expected_events[0]["seq"]);
    assert_eq!(ready["params"]["type"], expected_events[0]["type"]);
    let epoch = ready["params"]["payload"]["replay_epoch"]
        .as_str()
        .expect("replay epoch")
        .to_string();

    let receipt = exchange(
        &mut stream,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "prompt.submit",
            "params": {"session_id": sid, "text": fixture["prompt"]["text"]},
        }),
    );
    assert_eq!(receipt["result"]["status"], "started");
    // The create-time ready frame above is event 1; the prompt stream
    // supplies the remaining three.
    for expected in &expected_events[1..] {
        let event = read_value(&mut reader);
        assert_eq!(event["params"]["seq"], expected["seq"]);
        assert_eq!(event["params"]["type"], expected["type"]);
    }

    // Persistent session: reconnect attaches to the same in-process core.
    drop(stream);
    drop(reader);
    std::thread::sleep(Duration::from_millis(100));

    let (mut stream, mut reader) = connect(listener.local_addr);
    authenticate(&mut stream, &mut reader);
    let reconnect = fixture["reconnect"].clone();
    let replay = exchange(
        &mut stream,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "session.events.since",
            "params": {
                "session_id": sid,
                "last_seen": reconnect["last_seen"],
                "replay_epoch": epoch,
            },
        }),
    );
    let result = &replay["result"];
    for key in reconnect["required_result_keys"].as_array().expect("keys") {
        assert!(
            result.get(key.as_str().expect("key")).is_some(),
            "missing {key}"
        );
    }
    assert_eq!(
        result["count"],
        reconnect["expected_seq"].as_array().unwrap().len()
    );
    assert_eq!(result["latest_seq"], reconnect["latest_seq"]);
    assert_eq!(result["truncated"], reconnect["truncated"]);
    assert_eq!(result["epoch"], epoch);

    let events = result["events"].as_array().expect("events");
    let seqs: Vec<u64> = events
        .iter()
        .map(|event| event["seq"].as_u64().expect("seq"))
        .collect();
    let expected_seqs: Vec<u64> = reconnect["expected_seq"]
        .as_array()
        .expect("expected seq")
        .iter()
        .map(|seq| seq.as_u64().expect("seq"))
        .collect();
    assert_eq!(seqs, expected_seqs);
    let types: Vec<&str> = events
        .iter()
        .map(|event| event["type"].as_str().expect("type"))
        .collect();
    let expected_types: Vec<&str> = reconnect["expected_types"]
        .as_array()
        .expect("expected types")
        .iter()
        .map(|kind| kind.as_str().expect("type"))
        .collect();
    assert_eq!(types, expected_types);
    for pair in events.windows(2) {
        assert!(
            pair[0]["seq"].as_u64() < pair[1]["seq"].as_u64(),
            "replay went backwards or duplicated a seq"
        );
    }

    // Full replay from zero returns the whole bounded ring in order.
    let full = exchange(
        &mut stream,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "session.events.since",
            "params": {"session_id": sid, "last_seen": 0},
        }),
    );
    assert_eq!(full["result"]["count"], 4);
    assert_eq!(full["result"]["truncated"], false);
    let full_seqs: Vec<u64> = full["result"]["events"]
        .as_array()
        .expect("full events")
        .iter()
        .map(|event| event["seq"].as_u64().expect("seq"))
        .collect();
    assert_eq!(full_seqs, vec![1, 2, 3, 4]);
}

#[test]
fn capabilities_are_identical_after_reconnect() {
    // Task 253: the capability exchange is request-driven; the probe
    // reissues both calls on a fresh connection and pins identical results.
    let handshake = fixture("handshake.json");
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");

    let (mut first_stream, mut first_reader) = connect(listener.local_addr);
    authenticate(&mut first_stream, &mut first_reader);
    let (first_gateway, first_client) =
        capability_results(&mut first_stream, &mut first_reader, &handshake);
    drop(first_stream);
    drop(first_reader);

    let (mut second_stream, mut second_reader) = connect(listener.local_addr);
    authenticate(&mut second_stream, &mut second_reader);
    let (second_gateway, second_client) =
        capability_results(&mut second_stream, &mut second_reader, &handshake);

    assert_eq!(first_gateway, second_gateway);
    assert_eq!(first_client, second_client);
}

#[test]
fn per_method_latency_is_recorded() {
    // Task 254: one loopback sample per implemented method. The printed
    // table is the evidence; timings are machine/load dependent and are
    // deliberately not asserted. Every sample must return a result.
    let server = server();
    let listener = tcp::serve(&server, "127.0.0.1:0").expect("bind");
    let (mut stream, mut reader) = connect(listener.local_addr);
    authenticate(&mut stream, &mut reader);

    let (created, us) = timed_exchange(
        &mut stream,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "session.create",
            "params": {"title": "h25-latency", "close_on_disconnect": false},
        }),
    );
    assert!(created.get("result").is_some(), "session.create: {created}");
    println!("H25_LATENCY session.create {us}us");
    let sid = created["result"]["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    let ready = read_value(&mut reader);
    assert_eq!(ready["params"]["type"], "gateway.ready");
    assert!(
        server
            .lock()
            .expect("server lock")
            .raise_approval(&sid, "ap_h25_latency"),
        "approval registered"
    );

    let cases = [
        (
            "ping",
            json!({"jsonrpc": "2.0", "id": 101, "method": "ping", "params": {}}),
        ),
        (
            "gateway.capabilities",
            json!({"jsonrpc": "2.0", "id": 102, "method": "gateway.capabilities", "params": {}}),
        ),
        (
            "client.capabilities",
            json!({"jsonrpc": "2.0", "id": 103, "method": "client.capabilities", "params": {}}),
        ),
        (
            "session.list",
            json!({"jsonrpc": "2.0", "id": 104, "method": "session.list"}),
        ),
        (
            "session.history",
            json!({"jsonrpc": "2.0", "id": 105, "method": "session.history", "params": {"session_id": sid}}),
        ),
        (
            "session.resume",
            json!({"jsonrpc": "2.0", "id": 106, "method": "session.resume", "params": {"session_id": sid}}),
        ),
        (
            "session.events.since",
            json!({"jsonrpc": "2.0", "id": 107, "method": "session.events.since", "params": {"session_id": sid, "last_seen": 0}}),
        ),
        (
            "approval.pending",
            json!({"jsonrpc": "2.0", "id": 108, "method": "approval.pending", "params": {"session_id": sid}}),
        ),
        (
            "approval.respond",
            json!({"jsonrpc": "2.0", "id": 109, "method": "approval.respond", "params": {"session_id": sid, "choice": "deny"}}),
        ),
        (
            "clarify.lock",
            json!({"jsonrpc": "2.0", "id": 110, "method": "clarify.lock", "params": {"request_id": "none", "question_id": "q1", "answer": "a"}}),
        ),
        (
            "session.interrupt",
            json!({"jsonrpc": "2.0", "id": 111, "method": "session.interrupt", "params": {"session_id": sid}}),
        ),
    ];
    for (method, request) in cases {
        let (response, us) = timed_exchange(&mut stream, &mut reader, request);
        assert!(response.get("result").is_some(), "{method}: {response}");
        match method {
            "session.list" => assert!(
                response["result"]["sessions"]
                    .as_array()
                    .expect("sessions")
                    .iter()
                    .any(|row| row["id"] == sid),
                "session.list omitted {sid}: {response}"
            ),
            "session.resume" => {
                assert_eq!(response["result"]["session_id"], sid)
            }
            "session.history" => assert_eq!(response["result"]["count"], 0),
            "approval.pending" => {
                let approvals = response["result"]["approvals"]
                    .as_array()
                    .expect("approvals");
                assert_eq!(approvals.len(), 1, "{response}");
                assert_eq!(approvals[0]["request_id"], "ap_h25_latency");
                let choices = approvals[0]["choices"].as_array().unwrap();
                assert_eq!(choices.len(), 4);
                assert_eq!(choices.last().unwrap(), "deny");
            }
            "approval.respond" => assert_eq!(response["result"]["resolved"], 1),
            "clarify.lock" => assert_eq!(response["result"]["status"], "expired"),
            "session.interrupt" => {
                assert_eq!(response["result"]["status"], "not_interrupted")
            }
            _ => {}
        }
        println!("H25_LATENCY {method} {us}us");
    }

    let (prompt, us) = timed_exchange(
        &mut stream,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 112,
            "method": "prompt.submit",
            "params": {"session_id": sid, "text": "h25 latency probe"},
        }),
    );
    assert_eq!(prompt["result"]["status"], "started", "{prompt}");
    println!("H25_LATENCY prompt.submit {us}us");
    for _ in 0..3 {
        let event = read_value(&mut reader);
        assert!(
            event["params"]["type"].as_str().is_some(),
            "stream frame missing type: {event}"
        );
    }
}
