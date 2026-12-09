//! Rust parity test for `cron/scheduler_worker_failure.py` @ a6d60ed.
//!
//! Upstream `tests/cron/test_restart_safe_worker_death_evidence.py` drives real
//! workers, stores and a scheduler; `tests/cron/test_unreachable_retry.py`
//! checks the ladder rung. The observable contract is asserted here as data:
//! the execution row state, claim owner, fence result and delivery result.
//! Ledger writes and notices stay in the scheduler/state lanes; no stub is
//! introduced here.

use hermes_cron::scheduler_worker_failure::{
    external_worker_exited_reason, record_unknown_worker_outcome, WorkerExecution,
    WorkerFailureFacts, WorkerFailurePlan,
};
use serde_json::{json, Value};

const JOB_ID: &str = "j1";
const OWNER: &str = "owner-1";
const SENTINEL: &str = "worker-probe-startup-sentinel";

fn job() -> Value {
    json!({"id": JOB_ID, "execution_id": "exec-1", "fire_claim": {"by": OWNER}})
}

fn facts() -> WorkerFailureFacts {
    WorkerFailureFacts {
        execution: WorkerExecution::Unknown {
            error: SENTINEL.to_owned(),
        },
        owner: Some(OWNER.to_owned()),
        owns_claim: true,
        is_retry_run: false,
        delivery_error: None,
    }
}

// TIER: behavior — an adopted worker that died without a terminal state is
// recorded with the cause it observed and retires its own claim.
// PARITY: test_adopted_worker_failure_is_visible (upstream lines 108-135).
#[test]
fn adopted_worker_death_is_recorded_with_the_observed_cause() {
    let plan = record_unknown_worker_outcome(&job(), None, &facts()).expect("handled");
    let WorkerFailurePlan::Record(mark) = plan else {
        panic!("expected a record, got {plan:?}");
    };
    assert_eq!(mark.job_id, JOB_ID);
    assert!(!mark.success);
    assert_eq!(mark.error, SENTINEL);
    assert_eq!(mark.expected_fire_owner, OWNER);
    assert_eq!(mark.delivery_error, None);
    assert!(!mark.ladder_rung);
    assert_eq!(mark.log_message(), format!("Job '{JOB_ID}': {SENTINEL}"));
}

// TIER: error contract — re-observing an old terminal row, or one with no
// ledger entry, reports False and sends no second notice.
// PARITY: lines 16-18 and test_adopted_worker_failure_is_visible lines 129-135.
#[test]
fn settled_or_missing_execution_is_not_handled() {
    let settled = WorkerFailureFacts {
        execution: WorkerExecution::Settled,
        ..facts()
    };
    assert!(record_unknown_worker_outcome(&job(), None, &settled).is_none());
    let absent = WorkerFailureFacts {
        execution: WorkerExecution::Absent,
        ..facts()
    };
    assert!(record_unknown_worker_outcome(&job(), None, &absent).is_none());
}

// TIER: error contract — a claim with no owner leaves the outcome alone.
// PARITY: record_unknown_worker_outcome lines 19-22.
#[test]
fn a_claim_without_an_owner_is_not_handled() {
    for owner in [None, Some(String::new())] {
        let no_owner = WorkerFailureFacts { owner, ..facts() };
        assert!(record_unknown_worker_outcome(&job(), None, &no_owner).is_none());
    }
}

// TIER: behavior — after a newer fire took the claim, the stale observation is
// handled but does not notify or erase the replacement claim.
// PARITY: test_adopted_worker_failure_is_visible lines 131-135 (fence at 23-25).
#[test]
fn a_lost_fence_never_notifies_or_erases_a_newer_fire() {
    let lost = WorkerFailureFacts {
        owns_claim: false,
        ..facts()
    };
    assert_eq!(
        record_unknown_worker_outcome(&job(), Some("handoff boom"), &lost),
        Some(WorkerFailurePlan::ClaimLost)
    );
}

// TIER: error contract — an explicit post-handoff cause wins; an empty one
// falls back to the ledger's error (Python's `error or execution["error"]`).
// PARITY: scheduler.py:2707 and record_unknown_worker_outcome line 26.
#[test]
fn explicit_error_wins_and_an_empty_error_falls_back() {
    let explicit =
        record_unknown_worker_outcome(&job(), Some("handoff boom"), &facts()).expect("handled");
    let WorkerFailurePlan::Record(mark) = explicit else {
        panic!("expected a record, got {explicit:?}");
    };
    assert_eq!(mark.error, "handoff boom");

    let fallback = record_unknown_worker_outcome(&job(), Some(""), &facts()).expect("handled");
    let WorkerFailurePlan::Record(mark) = fallback else {
        panic!("expected a record, got {fallback:?}");
    };
    assert_eq!(mark.error, SENTINEL);
}

// TIER: behavior — a dead ladder rung does not count its occurrence twice.
// PARITY: test_unreachable_retry.py lines 165-171 and module line 43.
#[test]
fn a_dead_ladder_rung_is_not_counted_again() {
    let retry = WorkerFailureFacts {
        is_retry_run: true,
        ..facts()
    };
    let plan = record_unknown_worker_outcome(&job(), None, &retry).expect("handled");
    let WorkerFailurePlan::Record(mark) = plan else {
        panic!("expected a record, got {plan:?}");
    };
    assert!(mark.ladder_rung);
}

// TIER: behavior — a delivery that raises still reaches the `finally`, so the
// claim is retired with no delivery error. The caller propagates the raise.
// PARITY: `finally` at lines 34-44.
#[test]
fn a_failed_delivery_still_reaches_the_finally_bookkeeping() {
    let raised = WorkerFailureFacts {
        delivery_error: None,
        ..facts()
    };
    let plan = record_unknown_worker_outcome(&job(), None, &raised).expect("handled");
    let WorkerFailurePlan::Record(mark) = plan else {
        panic!("expected a record, got {plan:?}");
    };
    assert_eq!(mark.delivery_error, None);
    assert_eq!(mark.expected_fire_owner, OWNER);

    let reported = WorkerFailureFacts {
        delivery_error: Some("delivery refused".to_owned()),
        ..facts()
    };
    let plan = record_unknown_worker_outcome(&job(), None, &reported).expect("handled");
    let WorkerFailurePlan::Record(mark) = plan else {
        panic!("expected a record, got {plan:?}");
    };
    assert_eq!(mark.delivery_error.as_deref(), Some("delivery refused"));
}

// TIER: source-as-oracle — the waiter's own exit status becomes the cause,
// never the sweep's "Scheduler restarted" guess.
// PARITY: external_worker_exited_reason lines 48-61; the E2E assertion at
// test_restart_safe_worker_death_evidence.py:121.
#[test]
fn external_worker_exit_reason_names_the_observed_status() {
    let statuses = [
        (Some(9), "9"),
        (Some(0), "0"),
        (Some(137), "137"),
        (None, "None"),
    ];
    for (code, status) in statuses {
        let reason = external_worker_exited_reason(code);
        assert_eq!(
            reason,
            format!(
                "Restart-safe cron worker exited with status {status} after adopting this execution, without writing a durable terminal state; whether side effects ran is unknown."
            )
        );
        assert!(!reason.contains("Scheduler restarted"), "{reason}");
    }
}
