//! Parity tests for `cron/scheduler_bookkeeping.py` @ a6d60ed.
//!
//! Upstream behavior comes from `test_fire_claim_lost_after_delivery.py`
//! (authoritative owner fence), `test_cron_journal_terminal_exits.py`
//! (interrupted exits), `test_cron_jobs_error_redaction.py` (delivery-error
//! scrubbing), `test_unreachable_retry.py` / `test_scheduler_storage_retry.py`
//! (bounded re-run flags), plus `_classify_delivery_outcome` and the bound
//! session finalizer. The backend below is a test double: production callers
//! supply the real jobs store, ledger, delivery queue and redactor.
//! Executable check deferred to CI (RULES §0.1).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use hermes_cron::scheduler_bookkeeping::{
    classify_delivery_outcome, end_and_release_cron_session, fail_empty_response,
    finish_completed_run, finish_interrupted_run, BookkeepingBackend, BoundedCronSessionDB,
    CronSessionStore, CronSessions, DeliveryClassification, DeliveryOutcome, ExecutionOutcome,
    ExecutionState, FinalizationError, LifecycleStatus, MarkJobRun, RunDelivery,
    CRON_CLEANUP_TIMEOUT, EMPTY_RESPONSE_ERROR, INTERRUPTED_ERROR, OWNERSHIP_LOST_ERROR,
};
use serde_json::{json, Map, Value};

struct MarkCall {
    job_id: String,
    success: bool,
    error: Option<String>,
    options: MarkJobRun,
}

#[derive(Default)]
struct Backend {
    sanitized: Vec<String>,
    delivery_errors: Vec<String>,
    cleared: usize,
    removal_allowed: bool,
    marks: Vec<MarkCall>,
    mark_result: bool,
    journal: PathBuf,
    outcomes: Vec<ExecutionOutcome>,
    finish_result: Option<ExecutionState>,
    recovered_result: Option<Option<ExecutionState>>,
    current: Option<ExecutionState>,
    incidents: Vec<String>,
    settled: Option<DeliveryOutcome>,
    settle_quietly: Vec<(String, String)>,
}

impl Backend {
    fn new() -> Self {
        Self {
            mark_result: true,
            ..Default::default()
        }
    }
}

impl BookkeepingBackend for Backend {
    fn sanitize_persisted_error(&mut self, error: &str) -> String {
        let clean = if error.contains("sk-") {
            "[REDACTED]".to_owned()
        } else {
            error.to_owned()
        };
        self.sanitized.push(clean.clone());
        clean
    }

    fn update_job_delivery_error(&mut self, _job_id: &str, error: &str) -> Result<(), String> {
        self.delivery_errors.push(error.to_owned());
        Ok(())
    }

    fn clear_queued_delivery(&mut self, _job_id: &str) -> Result<(), String> {
        self.cleared += 1;
        Ok(())
    }

    fn self_removal_delivery_allowed(&self, _job_id: &str) -> bool {
        self.removal_allowed
    }

    fn mark_job_run(
        &mut self,
        job_id: &str,
        success: bool,
        error: Option<&str>,
        options: &MarkJobRun,
    ) -> Result<bool, String> {
        self.marks.push(MarkCall {
            job_id: job_id.to_owned(),
            success,
            error: error.map(str::to_owned),
            options: options.clone(),
        });
        Ok(self.mark_result)
    }

    fn journal_path(&self, _job_id: &str, _execution_id: &str) -> PathBuf {
        self.journal.clone()
    }

    fn finish_execution(
        &mut self,
        _execution_id: &str,
        outcome: ExecutionOutcome,
    ) -> Result<Option<ExecutionState>, String> {
        self.outcomes.push(outcome);
        Ok(self.finish_result)
    }

    fn recover_receipted_execution(
        &mut self,
        _execution_id: &str,
        _job_id: &str,
        outcome: ExecutionOutcome,
    ) -> Result<Option<ExecutionState>, String> {
        self.outcomes.push(outcome);
        Ok(self.recovered_result.unwrap_or(None))
    }

    fn get_execution(&self, _execution_id: &str) -> Option<ExecutionState> {
        self.current
    }

    fn mark_incident_alerted(&mut self, incident_id: &str) {
        self.incidents.push(incident_id.to_owned());
    }

    fn settled_outcome(&self, _execution_id: &str) -> Option<DeliveryOutcome> {
        self.settled
    }

    fn settle_quietly(&mut self, job_id: &str, execution_id: &str) {
        self.settle_quietly
            .push((job_id.to_owned(), execution_id.to_owned()));
    }
}

fn job(fields: Value) -> Map<String, Value> {
    fields.as_object().unwrap().clone()
}

fn journal_in(dir: &tempfile::TempDir) -> PathBuf {
    let path = dir.path().join("admission.json");
    std::fs::write(&path, "{\"receipt\":true}").unwrap();
    path
}

#[test]
fn empty_response_is_a_soft_failure_and_never_turns_a_failure_green() {
    let mut blank = RunDelivery::new(job(json!({"id": "j"})), true);
    fail_empty_response(&mut blank, Some(" \n\t "));
    assert!(!blank.success);
    assert_eq!(blank.error.as_deref(), Some(EMPTY_RESPONSE_ERROR));

    let mut answered = RunDelivery::new(job(json!({"id": "j"})), true);
    fail_empty_response(&mut answered, Some("the report"));
    assert!(answered.success);
    assert_eq!(answered.error, None);

    let mut failed = RunDelivery::new(job(json!({"id": "j"})), false);
    fail_empty_response(&mut failed, None);
    assert!(!failed.success);
    assert_eq!(failed.error, None);
}

#[test]
fn delivery_outcome_priority_matches_upstream_classifier() {
    let base = DeliveryClassification {
        success: true,
        ..Default::default()
    };
    let mut input = base.clone();
    input.delivery_error = Some("send refused".to_owned());
    input.should_deliver = true;
    input.delivery_queued = Some("queued".to_owned());
    assert_eq!(classify_delivery_outcome(&input), DeliveryOutcome::Failed);

    let mut input = base.clone();
    input.should_deliver = true;
    input.delivery_queued = Some("queued".to_owned());
    assert_eq!(classify_delivery_outcome(&input), DeliveryOutcome::Queued);

    let mut input = base.clone();
    input.notification_suppressed = true;
    assert_eq!(
        classify_delivery_outcome(&input),
        DeliveryOutcome::Suppressed
    );

    let mut input = base.clone();
    input.should_deliver = true;
    input.unresolved_origin = true;
    assert_eq!(
        classify_delivery_outcome(&input),
        DeliveryOutcome::NotConfigured
    );

    let mut input = base.clone();
    input.should_deliver = true;
    input.normalized_deliver = "telegram".to_owned();
    assert_eq!(
        classify_delivery_outcome(&input),
        DeliveryOutcome::Delivered
    );

    let mut input = base;
    input.incident_acked = true;
    input.success = false;
    assert_eq!(
        classify_delivery_outcome(&input),
        DeliveryOutcome::SuppressedAcked
    );
    input.success = true;
    assert_eq!(
        classify_delivery_outcome(&input),
        DeliveryOutcome::Suppressed
    );
}

#[test]
fn transient_flags_consume_once_and_book_the_retry_options() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(
        job(json!({
            "id": "job-1",
            "_model_unreachable": true,
            "_session_storage_busy": true,
            "_quota_hold_seconds": 30.0,
            "_scheduled_instant": "2026-09-18T12:06:00Z",
            "unreachable_retry": {"at": "2026-09-18T12:06:00Z"}
        })),
        false,
    );
    d.error = Some("offline".to_owned());
    let mut backend = Backend::new();
    backend.journal = journal.clone();
    backend.finish_result = Some(ExecutionState::Failed);

    let finished = finish_completed_run(&mut backend, &mut d, Some("fire-owner"), "exec-1", false);
    assert!(finished.unwrap());

    assert_eq!(backend.marks.len(), 1);
    let mark = &backend.marks[0];
    assert_eq!(mark.job_id, "job-1");
    assert!(!mark.success);
    assert_eq!(mark.error.as_deref(), Some("offline"));
    assert_eq!(mark.options.execution_id.as_deref(), Some("exec-1"));
    assert_eq!(mark.options.delivery_error, None);
    assert!(mark.options.model_unreachable);
    assert!(mark.options.storage_busy);
    assert!(mark.options.ladder_rung);
    assert_eq!(mark.options.quota_hold_seconds, Some(30.0));
    assert!(mark.options.recover_consumed_fire);
    assert_eq!(
        mark.options.expected_fire_owner.as_deref(),
        Some("fire-owner")
    );
    assert_eq!(mark.options.status, None);

    for flag in [
        "_model_unreachable",
        "_session_storage_busy",
        "_quota_hold_seconds",
    ] {
        assert!(!d.job.contains_key(flag), "{flag} must be consumed once");
    }
    assert_eq!(backend.outcomes.len(), 1);
    assert_eq!(
        backend.outcomes[0].delivery_outcome,
        Some(DeliveryOutcome::Suppressed)
    );
    assert_eq!(backend.outcomes[0].error.as_deref(), Some("offline"));
    assert!(
        !journal.exists(),
        "terminal bookkeeping unlinks the journal"
    );
}

#[test]
fn lost_fire_claim_keeps_the_delivered_result_and_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(job(json!({"id": "job-1"})), true);
    let mut backend = Backend::new();
    backend.journal = journal.clone();
    backend.mark_result = false;

    let finished = finish_completed_run(&mut backend, &mut d, Some("old-owner"), "exec-2", false);
    assert!(finished.unwrap());

    assert_eq!(backend.outcomes.len(), 1);
    assert!(!backend.outcomes[0].success);
    assert_eq!(
        backend.outcomes[0].error.as_deref(),
        Some(OWNERSHIP_LOST_ERROR)
    );
    assert_eq!(backend.outcomes[0].delivery_outcome, None);
    assert!(journal.exists(), "receipt recovery still needs the journal");
}

#[test]
fn queued_send_settles_with_the_drain_outcome_and_alerts_a_failed_incident() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(
        job(json!({
            "id": "job-1",
            "deliver": "telegram",
            "last_delivery_queued": "2026-09-18T12:00:00Z"
        })),
        false,
    );
    d.error = Some("turn failed".to_owned());
    d.should_deliver = true;
    d.failure_incident_id = Some("incident-1".to_owned());
    let mut backend = Backend::new();
    backend.journal = journal;
    backend.settled = Some(DeliveryOutcome::Delivered);

    assert!(finish_completed_run(&mut backend, &mut d, None, "exec-3", false).unwrap());

    assert_eq!(backend.marks[0].options.status, None);
    assert_eq!(
        backend.marks[0].options.execution_id,
        Some("exec-3".to_owned())
    );
    assert_eq!(
        backend.outcomes[0].delivery_outcome,
        Some(DeliveryOutcome::Delivered),
        "the drain's outcome wins over `queued`"
    );
    assert_eq!(backend.incidents, vec!["incident-1".to_owned()]);
    assert_eq!(
        backend.settle_quietly,
        vec![("job-1".to_owned(), "exec-3".to_owned())]
    );
    assert_eq!(backend.cleared, 0);
}

#[test]
fn queued_flag_is_cleared_without_a_delivery_and_blocked_config_wins() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(
        job(json!({
            "id": "job-1",
            "no_agent": true,
            "last_delivery_queued": "2026-09-18T12:00:00Z"
        })),
        true,
    );
    d.blocked_config = true;
    let mut backend = Backend::new();
    backend.journal = journal;

    assert!(finish_completed_run(&mut backend, &mut d, None, "exec-4", false).unwrap());

    assert_eq!(backend.cleared, 1);
    assert_eq!(d.job["last_delivery_queued"], Value::Null);
    assert_eq!(
        backend.marks[0].options.execution_id, None,
        "no_agent has no model run"
    );
    assert_eq!(
        backend.marks[0].options.status.as_deref(),
        Some("blocked_config")
    );
    assert_eq!(
        backend.outcomes[0].delivery_outcome,
        Some(DeliveryOutcome::Suppressed)
    );
    assert!(backend.settle_quietly.is_empty());
}

#[test]
fn recovery_yields_to_a_live_foreign_firer() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(job(json!({"id": "job-1"})), true);
    let mut backend = Backend::new();
    backend.journal = journal.clone();
    backend.current = Some(ExecutionState::Running);

    assert!(!finish_completed_run(&mut backend, &mut d, None, "exec-5", true).unwrap());

    assert_eq!(backend.outcomes.len(), 1);
    assert_eq!(
        backend.outcomes[0].delivery_outcome,
        Some(DeliveryOutcome::Suppressed)
    );
    assert!(journal.exists(), "the live owner still owns settlement");
    assert!(backend.settle_quietly.is_empty());
}

#[test]
fn self_removal_skips_the_mark_but_still_finishes_the_execution() {
    let dir = tempfile::tempdir().unwrap();
    let journal = journal_in(&dir);
    let mut d = RunDelivery::new(job(json!({"id": "job-1"})), true);
    let mut backend = Backend::new();
    backend.journal = journal;
    backend.removal_allowed = true;

    assert!(finish_completed_run(&mut backend, &mut d, None, "exec-6", false).unwrap());

    assert!(backend.marks.is_empty());
    assert_eq!(backend.outcomes.len(), 1);
}

#[test]
fn interrupted_run_records_a_sanitized_delivery_error_without_a_new_fire() {
    let job = job(json!({"id": "job-1"}));
    let mut backend = Backend::new();
    finish_interrupted_run(&mut backend, &job, "exec-7", Some("provider key sk-secret")).unwrap();

    assert_eq!(backend.sanitized, vec!["[REDACTED]"]);
    assert_eq!(backend.delivery_errors, vec!["[REDACTED]"]);
    assert_eq!(backend.outcomes.len(), 1);
    assert!(!backend.outcomes[0].success);
    assert_eq!(
        backend.outcomes[0].error.as_deref(),
        Some(INTERRUPTED_ERROR)
    );
    assert_eq!(backend.outcomes[0].delivery_outcome, None);

    let mut quiet = Backend::new();
    finish_interrupted_run(&mut quiet, &job, "exec-8", None).unwrap();
    assert!(quiet.delivery_errors.is_empty());
    assert_eq!(quiet.outcomes.len(), 1);
}

#[derive(Default)]
struct Sessions {
    statuses: HashMap<String, Option<LifecycleStatus>>,
    cwd: Vec<String>,
    ended: Vec<String>,
    fail_end: bool,
}

impl CronSessions for Sessions {
    fn lifecycle_statuses(&self, ids: &[&str]) -> HashMap<String, Option<LifecycleStatus>> {
        ids.iter()
            .filter_map(|id| {
                self.statuses
                    .get(*id)
                    .cloned()
                    .map(|status| ((*id).to_owned(), status))
            })
            .collect()
    }

    fn update_cwd(&mut self, session_id: &str, workdir: &str) -> Result<(), String> {
        self.cwd.push(format!("{session_id}:{workdir}"));
        Ok(())
    }

    fn end(&mut self, session_id: &str, reason: &str) -> Result<(), String> {
        if self.fail_end {
            return Err("store closed".to_owned());
        }
        self.ended.push(format!("{session_id}:{reason}"));
        Ok(())
    }
}

#[derive(Default)]
struct Store {
    closed: bool,
}

impl CronSessionStore for Store {
    fn close(&mut self) -> Result<(), String> {
        self.closed = true;
        Ok(())
    }
}

#[test]
fn session_finalization_downgrades_only_known_bad_lifecycles() {
    let mut statuses = HashMap::new();
    statuses.insert(
        "s1".to_owned(),
        Some(LifecycleStatus {
            value: "empty".to_owned(),
        }),
    );
    statuses.insert(
        "s2".to_owned(),
        Some(LifecycleStatus {
            value: "probe-failed".to_owned(),
        }),
    );
    let mut sessions = Sessions {
        statuses,
        ..Default::default()
    };
    let mut store = Store::default();
    let mut end_on_close = true;

    end_and_release_cron_session(
        &mut sessions,
        &mut store,
        &mut end_on_close,
        "job-1",
        "s1",
        Some("/work/job-1"),
    );
    assert_eq!(sessions.ended, vec!["s1:cron_incomplete_no_output"]);
    assert_eq!(sessions.cwd, vec!["s1:/work/job-1"]);
    assert!(
        !end_on_close,
        "the scheduler owns the only row finalization"
    );
    assert!(store.closed);

    end_and_release_cron_session(
        &mut sessions,
        &mut store,
        &mut end_on_close,
        "job-2",
        "s2",
        None,
    );
    end_and_release_cron_session(
        &mut sessions,
        &mut store,
        &mut end_on_close,
        "job-3",
        "missing",
        None,
    );
    assert_eq!(sessions.ended[1], "s2:cron_complete");
    assert_eq!(sessions.ended[2], "missing:cron_complete");
    assert_eq!(sessions.cwd.len(), 1);
}

#[test]
fn failed_end_does_not_disarm_the_agents_own_finalization() {
    let mut sessions = Sessions {
        fail_end: true,
        ..Default::default()
    };
    let mut store = Store::default();
    let mut end_on_close = true;
    end_and_release_cron_session(
        &mut sessions,
        &mut store,
        &mut end_on_close,
        "job-1",
        "s1",
        None,
    );
    assert!(end_on_close);
    assert!(store.closed);
}

#[test]
fn bounded_session_call_succeeds_when_the_store_is_healthy() {
    let db = BoundedCronSessionDB::new(Arc::new(7u32), "job-healthy", CRON_CLEANUP_TIMEOUT);
    assert_eq!(
        db.call("lifecycle_statuses", |value| *value + 1).unwrap(),
        8
    );
    assert!(!db.disabled());
    assert_eq!(db.in_flight(), 0);
    assert!(!db.defer_until_settled(|| {}).unwrap());
}

#[test]
fn bounded_session_timeout_disables_beside_proxies_and_defers_finish() {
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (result_tx, result_rx) = mpsc::channel::<Result<u32, FinalizationError>>();
    let db = Arc::new(BoundedCronSessionDB::new(
        Arc::new(41u32),
        "job-bound",
        Duration::from_millis(150),
    ));
    let worker_db = Arc::clone(&db);
    let _worker = thread::spawn(move || {
        let result = worker_db.call("end", move |_value| {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            41u32
        });
        result_tx.send(result).unwrap();
    });

    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let (finished_tx, finished_rx) = mpsc::channel::<()>();
    assert!(!db.defer_until_settled(|| {}).unwrap());

    assert!(matches!(
        result_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        Err(FinalizationError::Timeout(_))
    ));
    assert!(db.disabled());
    assert_eq!(db.in_flight(), 1);
    assert!(db
        .defer_until_settled(move || finished_tx.send(()).unwrap())
        .unwrap());

    let beside = db.beside(Arc::new("other-store".to_owned()));
    assert!(matches!(
        beside.call("end", |_value| 1u32),
        Err(FinalizationError::Disabled(_))
    ));

    release_tx.send(()).unwrap();
    finished_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(db.in_flight(), 0);
    assert!(matches!(
        db.call("end", |_value| 0u32),
        Err(FinalizationError::Disabled(_))
    ));
}
