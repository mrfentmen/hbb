//! Parity tests for `cron/fire_claim_loss.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_fire_claim_loss_incident.py`. The jobs store,
//! fence, machine id and incident store are injected through the seams in the
//! module; executable check deferred to CI (RULES §0.1).

use std::cell::{Cell, RefCell};

use chrono::{DateTime, Utc};
use hermes_cron::fire_claim_loss::{
    adopt_fire_claim_owner, adopt_worker_fire_claim, record_discarded_result, ExecutionFinish,
    ADOPTION_LOST_ERROR, CANCELLED_STATUS, DISCARDED_RESULT_ERROR,
};
use serde_json::{json, Map, Value};

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-09-18T12:01:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn job(fields: Value) -> Map<String, Value> {
    fields.as_object().unwrap().clone()
}

#[test]
fn adoption_keeps_the_cas_token_and_moves_liveness() {
    let mut held = job(json!({
        "id": "abc",
        "fire_claim": {"at": "2026-09-18T11:00:00+00:00", "by": "gateway:1"}
    }));
    assert!(adopt_fire_claim_owner(
        &mut held,
        "gateway:1",
        "worker:2",
        now(),
        true
    ));
    let claim = &held["fire_claim"];
    assert_eq!(claim["by"], json!("gateway:1"), "CAS token unchanged");
    assert_eq!(claim["adopted_by"], json!("worker:2"));
    assert_eq!(claim["at"], json!(now().to_rfc3339()));
}

#[test]
fn adoption_fails_closed_on_stale_owner_or_missing_fence() {
    let mut stale = job(json!({
        "fire_claim": {"by": "other-gateway:9", "at": "2026-09-18T11:00:00+00:00"}
    }));
    assert!(!adopt_fire_claim_owner(
        &mut stale,
        "gateway:1",
        "worker:2",
        now(),
        true
    ));
    assert!(!stale["fire_claim"].contains_key("adopted_by"));

    let mut held = job(json!({"fire_claim": {"by": "gateway:1"}}));
    assert!(
        !adopt_fire_claim_owner(&mut held, "gateway:1", "worker:2", now(), false),
        "an unavailable fence never adopts"
    );
    assert!(!held["fire_claim"].contains_key("adopted_by"));

    let mut no_claim = job(json!({}));
    assert!(!adopt_fire_claim_owner(
        &mut no_claim,
        "gateway:1",
        "worker:2",
        now(),
        true
    ));
}

#[test]
fn worker_claim_without_a_dispatched_owner_needs_no_adoption() {
    let job = job(json!({"id": "abc"}));
    let finished = Cell::new(false);
    let admitted = adopt_worker_fire_claim(
        &job,
        "exec-1",
        || panic!("no claim means no adoption"),
        |_, _| finished.set(true),
    );
    assert!(admitted);
    assert!(!finished.get());
}

#[test]
fn worker_refuses_and_closes_when_the_claim_was_retaken() {
    let job = job(json!({
        "id": "abc",
        "fire_claim": {"by": "dead-gateway:1", "at": "2026-09-18T11:00:00+00:00"}
    }));
    let finished = RefCell::new(Vec::new());
    let admitted = adopt_worker_fire_claim(
        &job,
        "exec-1",
        || false,
        |execution_id, error| {
            finished
                .borrow_mut()
                .push((execution_id.to_owned(), error.to_owned()));
        },
    );
    assert!(!admitted);
    assert_eq!(
        finished.into_inner(),
        vec![("exec-1".to_owned(), ADOPTION_LOST_ERROR.to_owned())]
    );
}

#[test]
fn worker_adopts_a_live_dispatched_claim_without_closing_it() {
    let job = job(json!({"fire_claim": {"by": "gateway:1"}}));
    let finished = Cell::new(false);
    assert!(adopt_worker_fire_claim(
        &job,
        "exec-1",
        || true,
        |_, _| finished.set(true)
    ));
    assert!(!finished.get());
}

#[test]
fn discarded_result_opens_an_incident_unless_cancelled() {
    let mut incidents = Vec::new();
    record_discarded_result(
        "exec-1",
        |execution_id, error| {
            assert_eq!(execution_id, "exec-1");
            assert_eq!(error, DISCARDED_RESULT_ERROR);
            Some(ExecutionFinish {
                status: "failed".to_owned(),
            })
        },
        |error| incidents.push(error.to_owned()),
    );
    assert_eq!(incidents, vec![DISCARDED_RESULT_ERROR]);

    incidents.clear();
    record_discarded_result(
        "exec-1",
        |_, _| {
            Some(ExecutionFinish {
                status: CANCELLED_STATUS.to_owned(),
            })
        },
        |error| incidents.push(error.to_owned()),
    );
    assert!(incidents.is_empty(), "operator cancel is not a loss");

    record_discarded_result(
        "exec-1",
        |_, _| None,
        |error| incidents.push(error.to_owned()),
    );
    assert_eq!(incidents, vec![DISCARDED_RESULT_ERROR]);
}
