//! Terminal bookkeeping shared by cron scheduler execution paths.
//!
//! PARITY: `cron/scheduler_bookkeeping.py` @ a6d60ed. Upstream behavior tests:
//! `tests/cron/test_cron_jobs_error_redaction.py` (interrupted delivery error),
//! `tests/cron/test_cron_journal_terminal_exits.py` (a booked interrupted
//! exit leaves no journal to replay; a lost owner keeps it),
//! `tests/cron/test_fire_claim_lost_after_delivery.py` (authoritative claim
//! fence in `finish_completed_run`), `tests/cron/test_unreachable_retry.py`
//! and `tests/cron/test_scheduler_storage_retry.py` (bounded ladder flags).
//!
//! Upstream reaches the scheduler facade, jobs store, delivery queue, ledger,
//! incident store, config and redactor as module globals. This module takes
//! those services through [`BookkeepingBackend`], the caller resolves them
//! from the live profile scope. No default substitute is invented here:
//! journal paths and error sanitization are supplied by the owning process,
//! and the queue/ledger writes belong to the backend.
//!
//! Divergences (RULES §2, documented because the collaborators are not ported):
//! - `journal_path` (sha256 + `HERMES_HOME/cron/admissions`) is resolved by
//!   the backend; this module only unlinks the returned path.
//! - `sanitize_persisted_error` (the `agent.redact` service) is supplied by
//!   the backend; this module never guesses a redactor.
//! - `_BoundedCronSessionDB` proxies methods through [`call`] with a
//!   `FnOnce(&T) -> R` instead of Python's `__getattr__`: Rust methods are
//!   typed, so the caller names the operation it bounds.
//! - Python thread spawning for deferred finishes uses `std::thread` with the
//!   same `cron-finalize-{job_id}` name.

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use chrono::DateTime;
use serde_json::{Map, Value};
use thiserror::Error;

/// `EMPTY_RESPONSE_ERROR` (`cron/scheduler_bookkeeping.py:6`).
pub const EMPTY_RESPONSE_ERROR: &str =
    "Agent completed but produced empty response (model error, timeout, or misconfiguration)";

/// The ledger error booked by `finish_interrupted_run` (line 29).
pub const INTERRUPTED_ERROR: &str = "Interrupted by gateway shutdown before terminal completion.";
/// The ledger error booked when the fire-claim owner changed (line 99).
pub const OWNERSHIP_LOST_ERROR: &str = "Fire claim ownership lost before terminal completion.";
/// Upstream `_cron_cleanup_timeout_seconds()` default (`cron/scheduler.py:1381`).
pub const CRON_CLEANUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Mutable outcome of the save/compose/deliver phase (`scheduler.py::_RunDelivery`).
#[derive(Debug, Clone)]
pub struct RunDelivery {
    pub job: Map<String, Value>,
    pub success: bool,
    pub error: Option<String>,
    pub delivery_attempted: bool,
    pub delivery_error: Option<String>,
    pub should_deliver: bool,
    pub unresolved_origin: bool,
    pub blocked_config: bool,
    pub agent_declared: bool,
    pub incident_acked: bool,
    pub failure_incident_id: Option<String>,
    pub side_effect_ownership_lost: bool,
}

impl RunDelivery {
    pub fn new(job: Map<String, Value>, success: bool) -> Self {
        Self {
            job,
            success,
            error: None,
            delivery_attempted: false,
            delivery_error: None,
            should_deliver: false,
            unresolved_origin: false,
            blocked_config: false,
            agent_declared: false,
            incident_acked: false,
            failure_incident_id: None,
            side_effect_ownership_lost: false,
        }
    }
}

/// `fail_empty_response` (lines 9-15). A whitespace answer on a successful
/// run is a soft failure; a run already marked failed is never overwritten.
pub fn fail_empty_response(d: &mut RunDelivery, final_response: Option<&str>) {
    if d.success && final_response.unwrap_or("").trim().is_empty() {
        d.success = false;
        d.error = Some(EMPTY_RESPONSE_ERROR.to_owned());
    }
}

/// The six outcomes returned by `_classify_delivery_outcome` (lines 32-52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Failed,
    Queued,
    Suppressed,
    NotConfigured,
    Delivered,
    SuppressedAcked,
}

impl DeliveryOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Queued => "queued",
            Self::Suppressed => "suppressed",
            Self::NotConfigured => "not_configured",
            Self::Delivered => "delivered",
            Self::SuppressedAcked => "suppressed_acked",
        }
    }
}

impl fmt::Display for DeliveryOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Keyword arguments of `_classify_delivery_outcome` (lines 32-36).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeliveryClassification {
    pub delivery_error: Option<String>,
    pub should_deliver: bool,
    pub unresolved_origin: bool,
    pub normalized_deliver: String,
    pub incident_acked: bool,
    pub success: bool,
    pub delivery_queued: Option<String>,
    pub notification_suppressed: bool,
}

/// `_classify_delivery_outcome` (lines 32-52). The order is the contract: a
/// queued send wins over an acked incident, and a non-local lane is a delivery
/// even when the notice was later suppressed.
pub fn classify_delivery_outcome(input: &DeliveryClassification) -> DeliveryOutcome {
    if input
        .delivery_error
        .as_deref()
        .is_some_and(|e| !e.is_empty())
    {
        return DeliveryOutcome::Failed;
    }
    if input.should_deliver
        && input
            .delivery_queued
            .as_deref()
            .is_some_and(|q| !q.is_empty())
    {
        return DeliveryOutcome::Queued;
    }
    if input.notification_suppressed {
        return DeliveryOutcome::Suppressed;
    }
    if input.should_deliver && input.unresolved_origin {
        return DeliveryOutcome::NotConfigured;
    }
    if input.should_deliver && input.normalized_deliver != "local" {
        return DeliveryOutcome::Delivered;
    }
    if input.incident_acked && !input.success {
        return DeliveryOutcome::SuppressedAcked;
    }
    DeliveryOutcome::Suppressed
}

/// The `mark_job_run` keyword arguments built by `finish_completed_run`
/// (lines 65-92). A field set to `None`/`false` is not passed upstream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MarkJobRun {
    pub delivery_error: Option<String>,
    pub execution_id: Option<String>,
    pub model_unreachable: bool,
    pub storage_busy: bool,
    pub ladder_rung: bool,
    pub quota_hold_seconds: Option<f64>,
    pub recover_consumed_fire: bool,
    pub status: Option<String>,
    pub expected_fire_owner: Option<String>,
}

/// Terminal ledger write shared by the normal and receipt-recovery paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionOutcome {
    pub success: bool,
    pub error: Option<String>,
    pub delivery_outcome: Option<DeliveryOutcome>,
}

/// Execution statuses relevant to the recovery fence (`cron/executions.py:43`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Claimed,
    Running,
    Completed,
    Failed,
    Unknown,
    Cancelled,
    Missed,
}

impl ExecutionState {
    /// `FIRER_FINISHED_STATES` (`cron/executions.py:43`) — a live foreign firer
    /// owns `claimed`/`running`/`unknown`; only these three are terminal for it.
    pub fn firer_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Profile-scoped services `finish_completed_run` and `finish_interrupted_run`
/// read off the `cron.scheduler` facade at a6d60ed.
pub trait BookkeepingBackend {
    /// `cron.jobs_error_text.sanitize_persisted_error` — real redactor owned by
    /// the caller, never reimplemented here.
    fn sanitize_persisted_error(&mut self, error: &str) -> String;
    /// `cron.jobs.update_job(id, {"last_delivery_error": ...})`.
    fn update_job_delivery_error(&mut self, job_id: &str, error: &str) -> Result<(), String>;
    /// `cron.jobs.update_job(id, {"last_delivery_queued": None})`.
    fn clear_queued_delivery(&mut self, job_id: &str) -> Result<(), String>;
    /// `cron.jobs.self_removal_delivery_allowed` — the run removed its own
    /// record and no replacement took the id.
    fn self_removal_delivery_allowed(&self, job_id: &str) -> bool;
    /// `cron.jobs.mark_job_run`, owner-fenced.
    fn mark_job_run(
        &mut self,
        job_id: &str,
        success: bool,
        error: Option<&str>,
        options: &MarkJobRun,
    ) -> Result<bool, String>;
    /// `cron.scheduler_authority.journal_path(job_id, execution_id)`.
    fn journal_path(&self, job_id: &str, execution_id: &str) -> PathBuf;
    /// `cron.scheduler.finish_execution`.
    fn finish_execution(
        &mut self,
        execution_id: &str,
        outcome: ExecutionOutcome,
    ) -> Result<Option<ExecutionState>, String>;
    /// `cron.executions.recover_receipted_execution(..., job_id=job_id)`.
    fn recover_receipted_execution(
        &mut self,
        execution_id: &str,
        job_id: &str,
        outcome: ExecutionOutcome,
    ) -> Result<Option<ExecutionState>, String>;
    /// `cron.executions.get_execution`.
    fn get_execution(&self, execution_id: &str) -> Option<ExecutionState>;
    /// `cron.scheduler._mark_incident_alerted`, best effort.
    fn mark_incident_alerted(&mut self, incident_id: &str);
    /// `cron.delivery_outcome.settled_outcome`.
    fn settled_outcome(&self, execution_id: &str) -> Option<DeliveryOutcome>;
    /// `cron.delivery_outcome.settle_quietly`.
    fn settle_quietly(&mut self, job_id: &str, execution_id: &str);
}

fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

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

fn job_id(job: &Map<String, Value>) -> Result<String, String> {
    job.get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "cron job id missing".to_owned())
}

fn take_flag(job: &mut Map<String, Value>, key: &str) -> bool {
    let truthy = job.get(key).is_some_and(py_truthy);
    job.remove(key);
    truthy
}

/// `cron/scheduler_delivery.py:874-883`. Lists from MCP clients are joined,
/// not stringified as `['telegram']`; a falsy lane is `local`.
fn normalize_deliver_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "local".to_owned(),
        Some(Value::String(s)) if s.is_empty() => "local".to_owned(),
        Some(Value::Array(items)) => {
            let parts: Vec<String> = items
                .iter()
                .map(py_string)
                .map(|part| part.trim().to_owned())
                .filter(|part| !part.is_empty())
                .collect();
            if parts.is_empty() {
                "local".to_owned()
            } else {
                parts.join(",")
            }
        }
        Some(value) => py_string(value),
    }
}

/// `cron/scheduler_delivery.py:942-950`. The failure notice can ride a
/// different lane, so classification must read the lane it actually used.
fn delivery_lane_value(job: &Map<String, Value>, for_failure: bool) -> Value {
    let failure_lane = if for_failure {
        job.get("failure_deliver").filter(|value| {
            !matches!(value, Value::Null) && value.as_str().is_none_or(|s| !s.trim().is_empty())
        })
    } else {
        None
    };
    if let Some(value) = failure_lane {
        return value.clone();
    }
    job.get("deliver")
        .cloned()
        .unwrap_or_else(|| Value::String("local".to_owned()))
}

/// `cron/occurrences.py:9-19` — only aware instants carry an exact identity.
fn scheduled_instant(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|instant| instant.with_timezone(&chrono::Utc).to_rfc3339())
}

/// `cron/unreachable_retry.py:202-209` — a ladder re-run must not spend
/// another `repeat` slot.
fn is_retry_run(job: &Map<String, Value>) -> bool {
    let Some(scheduled) = job
        .get("_scheduled_instant")
        .and_then(|value| scheduled_instant(Some(value)))
    else {
        return false;
    };
    let parked = job
        .get("unreachable_retry")
        .and_then(|state| state.get("at"))
        .and_then(|value| scheduled_instant(Some(value)));
    parked == Some(scheduled)
}

/// `finish_interrupted_run` (lines 17-30). Shutdown already booked this run;
/// only the failed delivery error is added, without spending another fire.
pub fn finish_interrupted_run(
    backend: &mut dyn BookkeepingBackend,
    job: &Map<String, Value>,
    execution_id: &str,
    delivery_error: Option<&str>,
) -> Result<(), String> {
    if let Some(error) = delivery_error.filter(|error| !error.is_empty()) {
        let id = job_id(job)?;
        let sanitized = backend.sanitize_persisted_error(error);
        if let Err(exc) = backend.update_job_delivery_error(&id, &sanitized) {
            log::debug!(
                "Failed recording delivery_error for interrupted job {}: {}",
                id,
                exc
            );
        }
    }
    backend.finish_execution(
        execution_id,
        ExecutionOutcome {
            success: false,
            error: Some(INTERRUPTED_ERROR.to_owned()),
            delivery_outcome: None,
        },
    )?;
    Ok(())
}

/// `finish_completed_run` (lines 54-135). Owner-fenced job mark plus the
/// execution ledger row for a run that reached delivery. Returns `false`
/// only for a recovered receipt whose live foreign firer still owns the row.
pub fn finish_completed_run(
    backend: &mut dyn BookkeepingBackend,
    d: &mut RunDelivery,
    fire_owner: Option<&str>,
    execution_id: &str,
    recovered: bool,
) -> Result<bool, String> {
    let success = d.success;
    let error = d.error.clone();
    let delivery_error = d.delivery_error.clone();
    let should_deliver = d.should_deliver;
    let unresolved_origin = d.unresolved_origin;
    let blocked_config = d.blocked_config;
    let incident_acked = d.incident_acked;
    let failure_incident_id = d.failure_incident_id.clone();
    let job = &mut d.job;
    let id = job_id(job)?;

    if !should_deliver && job.get("last_delivery_queued").is_some_and(py_truthy) {
        backend.clear_queued_delivery(&id)?;
        job.insert("last_delivery_queued".to_owned(), Value::Null);
    }

    let mut options = MarkJobRun {
        delivery_error: delivery_error.clone(),
        ..Default::default()
    };
    let journal = backend.journal_path(&id, execution_id);
    if !job.get("no_agent").is_some_and(py_truthy) {
        options.execution_id = Some(execution_id.to_owned());
    }
    if !success && take_flag(job, "_model_unreachable") {
        options.model_unreachable = true;
    }
    if !success && take_flag(job, "_session_storage_busy") {
        options.storage_busy = true;
    }
    if is_retry_run(job) {
        options.ladder_rung = true;
    }
    let hold_seconds = if success {
        None
    } else {
        job.remove("_quota_hold_seconds")
            .and_then(|hold| hold.as_f64())
            .filter(|seconds| *seconds != 0.0)
    };
    if let Some(seconds) = hold_seconds {
        options.quota_hold_seconds = Some(seconds);
        options.recover_consumed_fire = job.get("_scheduled_instant").is_some_and(py_truthy);
    }
    if success
        && delivery_error.as_deref().is_none_or(str::is_empty)
        && should_deliver
        && job.get("last_delivery_queued").is_some_and(py_truthy)
    {
        options.status = Some("delivery_queued".to_owned());
    }
    if let Some(owner) = fire_owner {
        options.expected_fire_owner = Some(owner.to_owned());
    }
    if blocked_config {
        options.status = Some("blocked_config".to_owned());
    }

    let marked = backend.self_removal_delivery_allowed(&id)
        || backend.mark_job_run(&id, success, error.as_deref(), &options)?;
    if fire_owner.is_some() && !marked {
        backend.finish_execution(
            execution_id,
            ExecutionOutcome {
                success: false,
                error: Some(OWNERSHIP_LOST_ERROR.to_owned()),
                delivery_outcome: None,
            },
        )?;
        // Keep the admission journal: receipt recovery must be able to replay
        // the result the delivery already sent.
        return Ok(true);
    }

    let mut outcome = classify_delivery_outcome(&DeliveryClassification {
        delivery_error: delivery_error.clone(),
        should_deliver,
        unresolved_origin,
        normalized_deliver: normalize_deliver_value(Some(&delivery_lane_value(job, !success))),
        incident_acked,
        success,
        delivery_queued: job
            .get("last_delivery_queued")
            .filter(|value| py_truthy(value))
            .map(py_string),
        notification_suppressed: job
            .get("_notification_all_targets_suppressed")
            .is_some_and(py_truthy),
    });
    if outcome == DeliveryOutcome::Queued {
        // A drain that finished this send already has the real outcome.
        outcome = backend.settled_outcome(execution_id).unwrap_or(outcome);
    }
    if matches!(
        outcome,
        DeliveryOutcome::Delivered | DeliveryOutcome::NotConfigured
    ) && !success
    {
        if let Some(incident) = failure_incident_id
            .as_deref()
            .filter(|incident| !incident.is_empty())
        {
            backend.mark_incident_alerted(incident);
        }
    }

    let finished = if recovered {
        backend.recover_receipted_execution(
            execution_id,
            &id,
            ExecutionOutcome {
                success,
                error,
                delivery_outcome: Some(outcome),
            },
        )?
    } else {
        backend.finish_execution(
            execution_id,
            ExecutionOutcome {
                success,
                error,
                delivery_outcome: Some(outcome),
            },
        )?
    };
    if recovered
        && finished.is_none()
        && backend
            .get_execution(execution_id)
            .is_some_and(|current| !current.firer_finished())
    {
        return Ok(false);
    }
    if job.get("last_delivery_queued").is_some_and(py_truthy) {
        backend.settle_quietly(&id, execution_id);
    }
    match std::fs::remove_file(&journal) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("failed to unlink admission journal: {err}")),
    }
    Ok(true)
}

/// Session lifecycle value read by `sessions.lifecycle_statuses` (only a
/// positively recognized bad status downgrades; unknown values fail open).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleStatus {
    pub value: String,
}

/// The session row operations `end_and_release_cron_session` bounds.
pub trait CronSessions {
    fn lifecycle_statuses(&self, ids: &[&str]) -> HashMap<String, Option<LifecycleStatus>>;
    fn update_cwd(&mut self, session_id: &str, workdir: &str) -> Result<(), String>;
    fn end(&mut self, session_id: &str, reason: &str) -> Result<(), String>;
}

/// The SQLite session store closed at the end of a cron run.
pub trait CronSessionStore {
    fn close(&mut self) -> Result<(), String>;
}

/// `end_and_release_cron_session` (lines 230-269). Classify, stamp workdir,
/// end and close one finalized cron session row; the scheduler owns the row,
/// so the agent's redundant end-on-close is disarmed only after a real end.
pub fn end_and_release_cron_session<S: CronSessions, T: CronSessionStore>(
    sessions: &mut S,
    store: &mut T,
    end_on_close: &mut bool,
    job_id: &str,
    session_id: &str,
    workdir: Option<&str>,
) {
    let mut end_reason = "cron_complete";
    let lifecycle = sessions
        .lifecycle_statuses(&[session_id])
        .get(session_id)
        .and_then(|entry| entry.as_ref())
        .map(|status| status.value.clone());
    if let Some(value) =
        lifecycle.filter(|value| matches!(value.as_str(), "interrupted" | "error" | "empty"))
    {
        end_reason = "cron_incomplete_no_output";
        log::warn!(
            "Job '{}': session ended without a final assistant message (lifecycle={}) — booking run as {}",
            job_id,
            value,
            end_reason
        );
    }
    if let Some(workdir) = workdir.filter(|workdir| !workdir.is_empty()) {
        if let Err(exc) = sessions.update_cwd(session_id, workdir) {
            log::debug!(
                "Job '{}': failed to stamp workdir on session row: {}",
                job_id,
                exc
            );
        }
    }
    match sessions.end(session_id, end_reason) {
        Ok(()) => *end_on_close = false,
        Err(exc) => log::debug!("Job '{}': failed to end session: {}", job_id, exc),
    }
    if let Err(exc) = store.close() {
        log::debug!(
            "Job '{}': failed to close SQLite session store: {}",
            job_id,
            exc
        );
    }
}

/// `FinalizationLatch` (lines 138-147): one run's cleanup timeout state,
/// shared by every proxy made with `beside`.
#[derive(Default)]
pub struct FinalizationLatch {
    disabled: bool,
    in_flight: usize,
    after_settle: Vec<Box<dyn FnOnce() + Send>>,
}

/// Failure modes of a bounded cleanup call (lines 195-227).
#[derive(Debug, Error)]
pub enum FinalizationError {
    #[error("session finalization disabled after prior cleanup failure ({0})")]
    Disabled(String),
    #[error("session finalization method {0} failed")]
    Failed(String),
    #[error("session finalization method {0} timed out")]
    Timeout(String),
}

fn lock_latch(latch: &Mutex<FinalizationLatch>) -> std::sync::MutexGuard<'_, FinalizationLatch> {
    latch
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `_BoundedCronSessionDB` (lines 149-228). A damaged connection leaks at
/// most one worker: after the first failure or timeout every later call
/// fails immediately, and a finish queued behind a timed-out call runs when
/// the abandoned call finally returns.
pub struct BoundedCronSessionDB<T> {
    session_db: Arc<T>,
    job_id: String,
    latch: Arc<Mutex<FinalizationLatch>>,
    timeout: Duration,
}

impl<T> BoundedCronSessionDB<T> {
    pub fn new(session_db: Arc<T>, job_id: impl Into<String>, timeout: Duration) -> Self {
        Self {
            session_db,
            job_id: job_id.into(),
            latch: Arc::new(Mutex::new(FinalizationLatch::default())),
            timeout,
        }
    }

    /// A proxy over another store under the same timeout and latch.
    pub fn beside<U>(&self, target: Arc<U>) -> BoundedCronSessionDB<U> {
        BoundedCronSessionDB {
            session_db: target,
            job_id: self.job_id.clone(),
            latch: Arc::clone(&self.latch),
            timeout: self.timeout,
        }
    }

    pub fn disabled(&self) -> bool {
        lock_latch(&self.latch).disabled
    }

    pub fn in_flight(&self) -> usize {
        lock_latch(&self.latch).in_flight
    }

    fn settle(&self) {
        let pending = {
            let mut latch = lock_latch(&self.latch);
            latch.in_flight = latch.in_flight.saturating_sub(1);
            if latch.disabled && latch.in_flight == 0 {
                std::mem::take(&mut latch.after_settle)
            } else {
                Vec::new()
            }
        };
        for finish in pending {
            finish();
        }
    }

    /// Bound one named session-store method. The closure runs on a daemon
    /// worker so a hung connection cannot wedge the cron id forever.
    pub fn call<F, R>(&self, name: &str, call: F) -> Result<R, FinalizationError>
    where
        T: Sync + Send + 'static,
        F: FnOnce(&T) -> R + Send + 'static,
        R: Send + 'static,
    {
        {
            let mut latch = lock_latch(&self.latch);
            if latch.disabled {
                return Err(FinalizationError::Disabled(name.to_owned()));
            }
            latch.in_flight += 1;
        }
        let (tx, rx) = mpsc::channel::<Result<R, Box<dyn Any + Send>>>();
        let session = Arc::clone(&self.session_db);
        let latch = Arc::clone(&self.latch);
        let worker = thread::Builder::new()
            .name(format!("cron-cleanup-{}", self.job_id))
            .spawn(move || {
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&session)));
                let pending = {
                    let mut latch = lock_latch(&latch);
                    latch.in_flight = latch.in_flight.saturating_sub(1);
                    if latch.disabled && latch.in_flight == 0 {
                        std::mem::take(&mut latch.after_settle)
                    } else {
                        Vec::new()
                    }
                };
                let _ = tx.send(outcome);
                for finish in pending {
                    finish();
                }
            });
        if worker.is_err() {
            self.settle();
            return Err(FinalizationError::Failed(name.to_owned()));
        }
        match rx.recv_timeout(self.timeout) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(payload)) => std::panic::resume_unwind(payload),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock_latch(&self.latch).disabled = true;
                Err(FinalizationError::Timeout(name.to_owned()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(FinalizationError::Failed(name.to_owned()))
            }
        }
    }

    /// `defer_until_settled` (lines 163-179). False when nothing timed out;
    /// otherwise run `finish` once the abandoned call returns, off-thread.
    pub fn defer_until_settled<F>(&self, finish: F) -> Result<bool, FinalizationError>
    where
        F: FnOnce() + Send + 'static,
    {
        {
            let mut latch = lock_latch(&self.latch);
            if !latch.disabled {
                return Ok(false);
            }
            if latch.in_flight > 0 {
                latch.after_settle.push(Box::new(finish));
                return Ok(true);
            }
        }
        thread::Builder::new()
            .name(format!("cron-finalize-{}", self.job_id))
            .spawn(finish)
            .map_err(|_| FinalizationError::Failed("cron-finalize".to_owned()))?;
        Ok(true)
    }
}
