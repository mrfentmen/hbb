//! Parity tests for gateway/session_clarify_lock.py @ a6d60ed, mirroring the
//! dispatcher paths in tests/gateway/test_clarify_lock_owner.py: each answer
//! locks one question, the newest answer wins before settlement, the last
//! lock settles the batch, and a later lock reports 'expired'.
//! The open-request table and entitlement rule are supplied as test seams —
//! production owns them in gateway/session_server_requests, not this row.

use std::cell::RefCell;

use serde_json::{json, Value};

use hermes_gateway::session_clarify_lock::{clarify_lock, ClarifyLockError};

/// Test stand-in for one open batch in session_server_requests._open.
struct Pending {
    qids: Vec<String>,
    locked: serde_json::Map<String, Value>,
    open: bool,
}

impl Pending {
    fn new(qids: &[&str]) -> Self {
        Self {
            qids: qids.iter().map(|q| q.to_string()).collect(),
            locked: serde_json::Map::new(),
            open: true,
        }
    }

    fn lock(
        &mut self,
        request_id: &str,
        question_id: &str,
        answer: Option<&str>,
        entitled: &dyn Fn(&str, &Value) -> bool,
    ) -> Result<Option<Vec<String>>, ()> {
        if !self.open || request_id != "srq-1" || !entitled("s", &json!({"method": "clarify"})) {
            return Ok(None);
        }
        if !self.qids.iter().any(|q| q == question_id) {
            return Err(());
        }
        // None is a skipped question, still present in 'locked'.
        self.locked.insert(
            question_id.to_string(),
            answer.map_or(Value::Null, |a| json!(a)),
        );
        let remaining: Vec<String> = self
            .qids
            .iter()
            .filter(|q| !self.locked.contains_key(q.as_str()))
            .cloned()
            .collect();
        if remaining.is_empty() {
            self.open = false;
        }
        Ok(Some(remaining))
    }
}

fn authority() -> Value {
    json!({"profile_id": "a"})
}

fn attached_owner(authority: &Value, actor: &str, session_id: &str, events: &Value) -> bool {
    authority == &json!({"profile_id": "a"})
        && actor == "owner"
        && session_id == "s"
        && events["method"] == json!("clarify")
}

#[test]
fn locks_answers_newest_wins_settles_then_expires() {
    let authority = authority();
    let table = RefCell::new(Pending::new(&["q0", "q1"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    let params = |qid: &str, answer: Value| json!({"request_id": "srq-1", "question_id": qid, "answer": answer});

    let first = clarify_lock(
        &params("q0", json!("blue")),
        &authority,
        "owner",
        &attached_owner,
        &lock_answer,
    )
    .unwrap();
    assert_eq!(first, json!({"status": "ok", "remaining": ["q1"]}));
    assert_eq!(table.borrow().locked["q0"], json!("blue"));

    // Revisit before the last lock: the newest answer wins.
    clarify_lock(
        &params("q0", json!("red")),
        &authority,
        "owner",
        &attached_owner,
        &lock_answer,
    )
    .unwrap();
    assert_eq!(table.borrow().locked["q0"], json!("red"));

    assert_eq!(
        clarify_lock(
            &params("zz", json!("x")),
            &authority,
            "owner",
            &attached_owner,
            &lock_answer,
        ),
        Err(ClarifyLockError::InvalidParams),
    );
    let last = clarify_lock(
        &params("q1", Value::Null),
        &authority,
        "owner",
        &attached_owner,
        &lock_answer,
    )
    .unwrap();
    assert_eq!(last, json!({"status": "ok", "remaining": []}));
    assert_eq!(table.borrow().locked["q1"], Value::Null);

    // The wait already ended: a status, not an error.
    assert_eq!(
        clarify_lock(
            &params("q1", json!("late")),
            &authority,
            "owner",
            &attached_owner,
            &lock_answer,
        )
        .unwrap(),
        json!({"status": "expired"}),
    );
}

#[test]
fn refuses_missing_or_empty_ids_before_locking() {
    let table = RefCell::new(Pending::new(&["q0"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    for params in [
        json!({"question_id": "q0", "answer": "x"}),
        json!({"request_id": "", "question_id": "q0"}),
        json!({"request_id": "srq-1"}),
        json!({"request_id": "srq-1", "question_id": ""}),
        json!({"request_id": 7, "question_id": "q0"}),
    ] {
        assert_eq!(
            clarify_lock(
                &params,
                &authority(),
                "owner",
                &attached_owner,
                &lock_answer
            ),
            Err(ClarifyLockError::InvalidParams),
        );
    }
    assert!(table.borrow().locked.is_empty());
}

#[test]
fn coerces_answers_like_json_dumps_ensure_ascii_false() {
    let cases = [
        (Value::Null, Value::Null),
        (json!(7), json!("7")),
        (json!(true), json!("true")),
        (json!(["red", "blue"]), json!("[\"red\", \"blue\"]")),
        (
            json!({"a": 1, "b": ["x", 2]}),
            json!("{\"a\": 1, \"b\": [\"x\", 2]}"),
        ),
        (json!({"k": "café"}), json!("{\"k\": \"café\"}")),
    ];
    for (answer, expected) in cases {
        let table = RefCell::new(Pending::new(&["q0"]));
        let lock_answer = |request_id: &str,
                           qid: &str,
                           answer: Option<&str>,
                           entitled: &dyn Fn(&str, &Value) -> bool| {
            table.borrow_mut().lock(request_id, qid, answer, entitled)
        };
        let params = json!({"request_id": "srq-1", "question_id": "q0", "answer": answer});
        clarify_lock(
            &params,
            &authority(),
            "owner",
            &attached_owner,
            &lock_answer,
        )
        .unwrap();
        assert_eq!(table.borrow().locked["q0"], expected, "answer {answer}");
    }

    // Absent answer is Python's params.get('answer', '') — an empty string,
    // not a skipped question.
    let table = RefCell::new(Pending::new(&["q0"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    let params = json!({"request_id": "srq-1", "question_id": "q0"});
    clarify_lock(
        &params,
        &authority(),
        "owner",
        &attached_owner,
        &lock_answer,
    )
    .unwrap();
    assert_eq!(table.borrow().locked["q0"], json!(""));

    // A string answer is never JSON-encoded, including non-ASCII.
    let table = RefCell::new(Pending::new(&["q0"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    let params = json!({"request_id": "srq-1", "question_id": "q0", "answer": "café"});
    clarify_lock(
        &params,
        &authority(),
        "owner",
        &attached_owner,
        &lock_answer,
    )
    .unwrap();
    assert_eq!(table.borrow().locked["q0"], json!("café"));
}

#[test]
fn entitlement_uses_authority_actor_session_and_request_events() {
    let seen: RefCell<Vec<(Value, String, String, Value)>> = RefCell::new(Vec::new());
    let auth = authority();
    let may_settle = |authority: &Value, actor: &str, session_id: &str, events: &Value| {
        seen.borrow_mut().push((
            authority.clone(),
            actor.to_string(),
            session_id.to_string(),
            events.clone(),
        ));
        true
    };
    let table = RefCell::new(Pending::new(&["q0"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    let params = json!({"request_id": "srq-1", "question_id": "q0", "answer": "red"});
    clarify_lock(&params, &auth, "owner", &may_settle, &lock_answer).unwrap();
    assert_eq!(
        seen.borrow().as_slice(),
        &[(
            auth.clone(),
            "owner".to_string(),
            "s".to_string(),
            json!({"method": "clarify"}),
        )],
    );

    // A viewer who is not entitled cannot settle the batch.
    let table = RefCell::new(Pending::new(&["q0"]));
    let lock_answer = |request_id: &str,
                       qid: &str,
                       answer: Option<&str>,
                       entitled: &dyn Fn(&str, &Value) -> bool| {
        table.borrow_mut().lock(request_id, qid, answer, entitled)
    };
    let refused = |_: &Value, _: &str, _: &str, _: &Value| false;
    assert_eq!(
        clarify_lock(&params, &auth, "someone-else", &refused, &lock_answer).unwrap(),
        json!({"status": "expired"}),
    );
    assert!(table.borrow().locked.is_empty());
}
