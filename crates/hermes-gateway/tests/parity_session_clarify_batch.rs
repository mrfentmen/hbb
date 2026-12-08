//! Parity for `gateway/session_clarify_batch.py` @ a6d60ed.
//!
//! Drives the owner's real `clarify.lock` dispatcher against a real
//! `ask_clarify_batch` wait, mirroring
//! `tests/gateway/test_clarify_lock_owner.py::test_clarify_lock_answers_the_owner_batch_request`:
//! two questions, a revisitable answer, an unknown id, a skipped answer, the
//! withdrawal frame, and a late lock.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use hermes_gateway::server::{AuthConfig, Outbound, ServerCore};
use serde_json::{json, Value};

fn questions() -> Vec<Value> {
    vec![
        json!({
            "qid": "q0", "question": "colour?", "choices": ["red", "blue"],
            "multi_select": false, "not_on_wire": "dropped",
        }),
        json!({"qid": "q1", "question": "size?", "choices": null, "multi_select": false}),
    ]
}

fn start_batch(
    server: &ServerCore,
    timeout: Duration,
    cancelled: Arc<AtomicBool>,
) -> (
    std::thread::JoinHandle<Value>,
    mpsc::Receiver<Value>,
    String,
) {
    let registry = server.clarify_registry();
    let (tx, rx) = mpsc::channel();
    let questions = questions();
    let sid = "sess_00000001".to_string();
    let ask_sid = sid.clone();
    let handle = std::thread::spawn(move || {
        registry.ask_clarify_batch(
            &ask_sid,
            &questions,
            |frame| {
                tx.send(frame).unwrap();
            },
            Some(timeout),
            &cancelled,
        )
    });
    (handle, rx, sid)
}

fn next_frame(rx: &mpsc::Receiver<Value>) -> Value {
    rx.recv_timeout(Duration::from_secs(3))
        .expect("viewer frame emitted")
}

fn lock(server: &mut ServerCore, id: u64, request_id: &str, qid: &str, answer: Value) -> Outbound {
    let line = json!({
        "jsonrpc": "2.0", "id": id, "method": "clarify.lock",
        "params": {"request_id": request_id, "question_id": qid, "answer": answer},
    })
    .to_string();
    let mut out = server.handle_line(&line);
    assert_eq!(out.len(), 1);
    out.pop().unwrap()
}

fn result(frame: Outbound) -> Value {
    match frame {
        Outbound::Response { result, .. } => result,
        other => panic!("expected response, got {other:?}"),
    }
}

fn new_server() -> ServerCore {
    let mut server = ServerCore::new(AuthConfig::default());
    server.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"session.create","params":{}}"#);
    server
}

#[test]
fn owner_locks_resolve_the_batch_asked_by_ask_clarify_batch() {
    let mut server = new_server();
    let (handle, rx, sid) = start_batch(
        &server,
        Duration::from_secs(5),
        Arc::new(AtomicBool::new(false)),
    );

    let request = next_frame(&rx);
    assert_eq!(request["method"], "clarify");
    let request_id = request["id"]
        .as_str()
        .expect("server request id is a string")
        .to_string();
    assert!(request_id.starts_with("srq-"), "{request_id}");
    assert_eq!(request["params"]["session_id"], sid);
    assert_eq!(request["params"]["questions"][0]["qid"], "q0");
    assert_eq!(request["params"]["questions"][1]["question"], "size?");
    assert!(
        request["params"]["questions"][0]
            .get("not_on_wire")
            .is_none(),
        "only _QUESTION_KEYS go on the wire: {request}"
    );
    assert!(
        request["params"]["questions"][1].get("choices").is_none(),
        "a None choice is omitted: {request}"
    );

    let first = result(lock(&mut server, 2, &request_id, "q0", json!("blue")));
    assert_eq!(first, json!({"status": "ok", "remaining": ["q1"]}));

    // Revisit before the last lock: the newer answer wins, remaining holds.
    let revisit = result(lock(&mut server, 3, &request_id, "q0", json!("red")));
    assert_eq!(revisit["remaining"], json!(["q1"]));

    let unknown = lock(&mut server, 4, &request_id, "zz", json!("x"));
    match unknown {
        Outbound::Error { message, .. } => assert_eq!(message, "invalid_params"),
        other => panic!("unknown question must be invalid_params: {other:?}"),
    }

    let last = result(lock(&mut server, 5, &request_id, "q1", Value::Null));
    assert_eq!(last, json!({"status": "ok", "remaining": []}));

    let answer = handle.join().expect("owner waiter did not panic");
    assert_eq!(
        answer,
        json!({"answers": {"q0": "red", "q1": null}, "outcome": "submitted"})
    );

    let cancel = next_frame(&rx);
    assert_eq!(cancel["method"], "event");
    assert_eq!(cancel["params"]["type"], "request.cancel");
    assert_eq!(
        cancel["params"]["payload"],
        json!({"id": request_id, "method": "clarify", "reason": "resolved"})
    );
    assert!(
        !cancel.to_string().contains("red"),
        "withdrawal carries no answer: {cancel}"
    );

    // Settled: the same lock from any late viewer is expired.
    let late = result(lock(&mut server, 6, &request_id, "q1", json!("late")));
    assert_eq!(late["status"], "expired");
}

#[test]
fn timeout_and_interrupt_deny_without_dropping_locked_answers() {
    let mut server = new_server();
    let (handle, rx, _) = start_batch(
        &server,
        Duration::from_millis(400),
        Arc::new(AtomicBool::new(false)),
    );
    let request = next_frame(&rx);
    let request_id = request["id"].as_str().unwrap().to_string();
    result(lock(&mut server, 2, &request_id, "q0", json!("red")));
    let timed_out = handle.join().expect("owner waiter did not panic");
    assert_eq!(
        timed_out,
        json!({"answers": {"q0": "red"}, "outcome": "timed_out"})
    );
    let cancel = next_frame(&rx);
    assert_eq!(cancel["params"]["payload"]["reason"], "timeout");

    let cancelled = Arc::new(AtomicBool::new(true));
    let (handle, rx, _) = start_batch(&server, Duration::from_secs(5), cancelled);
    next_frame(&rx);
    let interrupted = handle.join().expect("owner waiter did not panic");
    assert_eq!(interrupted, json!({"answers": {}, "outcome": "cancelled"}));
    let cancel = next_frame(&rx);
    assert_eq!(cancel["params"]["payload"]["reason"], "interrupted");
}
