//! Fire-claim loss (`cron/fire_claim_loss.py` @ a6d60ed). Upstream behavior
//! test: `tests/cron/test_fire_claim_loss_incident.py`.
//!
//! A restart-safe worker outlives the dispatching gateway. Adoption moves
//! liveness to `fire_claim.adopted_by` while `by` — the CAS token every
//! heartbeat, fence and owner-fenced write uses — stays unchanged. A claim a
//! replacement gateway already re-took fails the CAS and is never adopted
//! back: at-most-once wins.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - The jobs store, fire fence, machine id and cancellation/incident stores
//!   belong to other lanes. The caller passes the fence verdict, machine id and
//!   closures; the CAS mutation and the loss/cancel decision are real here.
//! - `now` and machine id are injected instead of read from process globals.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// Error carried by a claim lost before the worker started (`:53`).
pub const ADOPTION_LOST_ERROR: &str = "Fire claim ownership lost before the worker started.";
/// Error carried by a finished run whose result was discarded (`:65`).
pub const DISCARDED_RESULT_ERROR: &str = "Fire claim ownership lost; stale result was discarded.";
/// The status `finish_lost_execution` returns for an operator cancel
/// (`cancellation.py:196-199`).
pub const CANCELLED_STATUS: &str = "cancelled";

/// The slice of a finished execution the loss decision reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionFinish {
    pub status: String,
}

fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_none_or(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}

/// `adopt_fire_claim_owner` (`:23-37`). `fence_acquired` stands in for
/// `_under_fire_fence`; a failed fence fails closed.
pub fn adopt_fire_claim_owner(
    job: &mut Map<String, Value>,
    expected_owner: &str,
    machine_id: &str,
    now: DateTime<Utc>,
    fence_acquired: bool,
) -> bool {
    if !fence_acquired {
        return false;
    }
    let Some(claim) = job.get_mut("fire_claim").and_then(Value::as_object_mut) else {
        return false;
    };
    if claim.get("by").and_then(Value::as_str) != Some(expected_owner) {
        return false;
    }
    claim.insert("at".to_owned(), Value::String(now.to_rfc3339()));
    claim.insert(
        "adopted_by".to_owned(),
        Value::String(machine_id.to_owned()),
    );
    true
}

/// `adopt_worker_fire_claim` (`:40-54`). `adopt` is the caller's fenced
/// `adopt_fire_claim_owner` + save; `finish_lost` closes the execution when the
/// claim moved. A job without a claim has nothing to adopt.
pub fn adopt_worker_fire_claim(
    job: &Map<String, Value>,
    execution_id: &str,
    adopt: impl FnOnce() -> bool,
    finish_lost: impl FnOnce(&str, &str),
) -> bool {
    let gateway_owner = job
        .get("fire_claim")
        .and_then(Value::as_object)
        .and_then(|claim| claim.get("by"))
        .filter(|value| truthy(value))
        .map(py_string)
        .unwrap_or_default();
    if gateway_owner.is_empty() || adopt() {
        return true;
    }
    log::error!(
        "Cron external worker refused execution {execution_id}: fire claim ownership could not be adopted from {gateway_owner}"
    );
    finish_lost(execution_id, ADOPTION_LOST_ERROR);
    false
}

/// `record_discarded_result` (`:57-68`). An operator cancel that dropped the
/// claim is not a loss; every other outcome opens an incident.
pub fn record_discarded_result(
    execution_id: &str,
    finish_lost: impl FnOnce(&str, &str) -> Option<ExecutionFinish>,
    upsert_incident: impl FnOnce(&str),
) {
    let finished = finish_lost(execution_id, DISCARDED_RESULT_ERROR);
    if finished.as_ref().map(|record| record.status.as_str()) != Some(CANCELLED_STATUS) {
        upsert_incident(DISCARDED_RESULT_ERROR);
    }
}
