//! Job-level visibility for a recovered, acknowledged worker death.
//!
//! PARITY: `cron/scheduler_worker_failure.py` @ a6d60ed (whole module, lines
//! 1-61). Upstream behavior tests:
//! `tests/cron/test_restart_safe_worker_death_evidence.py` (a dead adopted
//! worker retires its claim and notifies once; re-observing an old row cannot
//! erase a newer fire) and `tests/cron/test_unreachable_retry.py` (a dead
//! ladder rung must not count again).
//!
//! Seams (RULES §2): upstream calls the scheduler's execution ledger, claim
//! fence, secret-scope installer, crash-delivery helper and `mark_job_run`.
//! Those live in the scheduler/state lanes; here their fresh results arrive as
//! [`WorkerFailureFacts`] data. This module owns the decision: which outcome
//! is uncertain, whether the fence still owns the fire, and exactly what the
//! `finally` bookkeeping must record. The caller performs the delivery inside
//! the fire scope and logs [`MarkJobRun::log_message`]. It may call this pure
//! function once with `delivery_error: None` to learn whether a record is due,
//! then again with the delivery result.

use serde_json::Value;

/// Python `str()` for the JSON scalar a job id can be.
fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The row `scheduler.get_execution(str(job["execution_id"]))` observes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerExecution {
    /// No row: nothing to report.
    Absent,
    /// A row in any state other than `unknown`: a terminal outcome exists.
    Settled,
    /// The recovered `unknown` row and the error it carries.
    Unknown { error: String },
}

/// Fresh results upstream resolves around the claim fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerFailureFacts {
    pub execution: WorkerExecution,
    /// `str(claim.get("by") or "")` from the job's `fire_claim`, `None` when
    /// empty. The caller reads the claim; this module never mutates it.
    pub owner: Option<String>,
    /// `with fire_claim_fence(job["id"], expected_owner=owner) as owns_claim`.
    pub owns_claim: bool,
    /// `cron.unreachable_retry.is_retry_run(job)`.
    pub is_retry_run: bool,
    /// The first value of `scheduler._deliver_crash_failure`. When that helper
    /// raises, the caller still supplies `None` here: upstream's `finally`
    /// books the run before the exception propagates.
    pub delivery_error: Option<String>,
}

/// The `scheduler.mark_job_run` call upstream makes in the `finally` after a
/// won fence. `success` is always false: the run's side effects are unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkJobRun {
    pub job_id: String,
    pub success: bool,
    pub error: String,
    pub delivery_error: Option<String>,
    pub expected_fire_owner: String,
    /// A ladder re-run's occurrence already counted toward `repeat`.
    pub ladder_rung: bool,
}

impl MarkJobRun {
    /// `scheduler.logger.error("Job '%s': %s", job["id"], error)` (line 27).
    pub fn log_message(&self) -> String {
        format!("Job '{}': {}", self.job_id, self.error)
    }
}

/// What the caller must do for this observation. `None` is upstream's `False`
/// (no unknown row, or no claim owner); both variants are upstream's `True`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerFailurePlan {
    /// The fence belongs to a newer fire: no log, notice or bookkeeping.
    ClaimLost,
    /// Log, deliver in the installed fire scope, then book in the `finally`.
    Record(MarkJobRun),
}

/// `record_unknown_worker_outcome` (lines 4-45). `error` is the explicit
/// cause from a post-handoff failure; an empty value falls back to the
/// ledger's `execution["error"]`, matching upstream's `error or ...`.
pub fn record_unknown_worker_outcome(
    job: &Value,
    error: Option<&str>,
    facts: &WorkerFailureFacts,
) -> Option<WorkerFailurePlan> {
    let WorkerExecution::Unknown {
        error: ledger_error,
    } = &facts.execution
    else {
        return None;
    };
    let owner = facts.owner.as_deref().filter(|owner| !owner.is_empty())?;
    let job_id = job
        .get("id")
        .map(py_string)
        .unwrap_or_else(|| "None".to_owned());
    if !facts.owns_claim {
        return Some(WorkerFailurePlan::ClaimLost);
    }
    let error = error
        .filter(|error| !error.is_empty())
        .unwrap_or(ledger_error)
        .to_owned();
    Some(WorkerFailurePlan::Record(MarkJobRun {
        job_id,
        success: false,
        error,
        delivery_error: facts.delivery_error.clone(),
        expected_fire_owner: owner.to_owned(),
        ladder_rung: facts.is_retry_run,
    }))
}

/// `external_worker_exited_reason` (lines 48-61): name the cause this waiter
/// observed rather than the dead-owner sweep's "Scheduler restarted" guess.
/// The run stays `unknown`; only the cause becomes truthful (#128509).
pub fn external_worker_exited_reason(returncode: Option<i32>) -> String {
    let status = returncode.map_or_else(|| "None".to_owned(), |code| code.to_string());
    format!(
        "Restart-safe cron worker exited with status {status} after adopting this execution, without writing a durable terminal state; whether side effects ran is unknown."
    )
}
