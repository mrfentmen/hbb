//! Rust parity coverage for `cron/scheduler_session_cleanup.py` at pin
//! `a6d60ed`, with cases drawn from `tests/cron/test_suppressed_session_lifecycle.py`
//! and `tests/cron/test_cleanup_timeout.py`. Executable checks deferred to CI.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local, TimeZone};
use hermes_cron::scheduler_session_cleanup::{
    end_suppressed_cron_session, finish_cron_run, CronAgent, CronSessionFinalizer,
    CronSessionStore, CronSessions, FinishCronRun, OwnerExecution, RunScope, SessionWriteError,
    SharedAgent, WorkerFuture,
};

fn fixed_now() -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 12, 8, 9, 5, 0)
        .single()
        .expect("fixed local time")
}

#[derive(Debug, Default)]
struct RecordingSessions {
    calls: Mutex<Vec<String>>,
    title_error: Option<SessionWriteError>,
    lineage: Option<String>,
    end_error: bool,
}

impl CronSessions for RecordingSessions {
    fn end(&self, session_id: &str, reason: &str) -> Result<(), SessionWriteError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("end:{session_id}:{reason}"));
        if self.end_error {
            return Err(SessionWriteError::Other("broken store".to_owned()));
        }
        Ok(())
    }

    fn set_title(&self, session_id: &str, title: &str) -> Result<(), SessionWriteError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("title:{session_id}:{title}"));
        match self.title_error.clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn update_cwd(&self, session_id: &str, cwd: &str) -> Result<(), SessionWriteError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("cwd:{session_id}:{cwd}"));
        Ok(())
    }

    fn next_title_in_lineage(&self, _base: &str) -> Option<String> {
        self.lineage.clone()
    }
}

#[derive(Debug, Default)]
struct Store {
    sessions: RecordingSessions,
}

impl CronSessionStore for Store {
    fn sessions(&self) -> &dyn CronSessions {
        &self.sessions
    }
}

#[derive(Debug, Default)]
struct RecordingFinalizer {
    calls: Mutex<Vec<(String, String, String, Option<String>)>>,
}

impl CronSessionFinalizer for RecordingFinalizer {
    fn finalize(
        &self,
        _session_db: &dyn CronSessionStore,
        job_id: &str,
        job_name: &str,
        session_id: &str,
        workdir: Option<&str>,
    ) {
        self.calls.lock().unwrap().push((
            job_id.to_owned(),
            job_name.to_owned(),
            session_id.to_owned(),
            workdir.map(ToOwned::to_owned),
        ));
    }
}

#[derive(Debug, Default)]
struct RecordingAgent {
    closed: AtomicUsize,
}

impl CronAgent for RecordingAgent {
    fn close(&self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Default)]
struct TestScope {
    workdir: Option<String>,
    exits: AtomicUsize,
}

impl RunScope for TestScope {
    fn exit(&self) {
        self.exits.fetch_add(1, Ordering::SeqCst);
    }

    fn workdir(&self) -> Option<&str> {
        self.workdir.as_deref()
    }
}

#[derive(Default)]
struct ManualFuture {
    done: AtomicBool,
    callback: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl ManualFuture {
    fn complete(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(callback) = self.callback.lock().unwrap().take() {
            callback();
        }
    }
}

impl WorkerFuture for ManualFuture {
    fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    fn add_done_callback(&mut self, callback: Box<dyn FnOnce() + Send + 'static>) {
        if self.is_done() {
            callback();
            return;
        }
        *self.callback.lock().unwrap() = Some(callback);
    }
}

fn agent() -> SharedAgent {
    Arc::new(RecordingAgent::default())
}

#[test]
fn suppressed_cleanup_ends_before_cosmetics_and_never_closes_the_lent_store() {
    let store = Store::default();
    end_suppressed_cron_session(
        &store,
        "suppressed",
        "  nightly   report  ",
        "cleanup-session",
        Some(" /tmp/job "),
        fixed_now,
    );
    let calls = store.sessions.calls.lock().unwrap();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0], "end:cleanup-session:cron_suppressed");
    assert_eq!(
        calls[1],
        "title:cleanup-session:nightly report · Dec 08 09:05"
    );
    assert_eq!(calls[2], "cwd:cleanup-session:/tmp/job");
}

#[test]
fn nameless_job_uses_id_title_and_long_name_is_capped_at_sixty_chars() {
    let store = Store::default();
    end_suppressed_cron_session(&store, "job-42", "   ", "cleanup-session", None, fixed_now);
    let calls = store.sessions.calls.lock().unwrap();
    assert_eq!(calls[1], "title:cleanup-session:cron job-42 · Dec 08 09:05");
    drop(calls);

    let long_store = Store::default();
    let long_name = "a".repeat(80);
    end_suppressed_cron_session(
        &long_store,
        "job-42",
        &long_name,
        "cleanup-session",
        None,
        fixed_now,
    );
    let calls = long_store.sessions.calls.lock().unwrap();
    assert_eq!(
        calls[1],
        format!("title:cleanup-session:{} · Dec 08 09:05", "a".repeat(60))
    );
}

#[test]
fn suppressed_cleanup_contains_cosmetic_failures_after_the_lifecycle_write() {
    let store = Store {
        sessions: RecordingSessions {
            title_error: Some(SessionWriteError::Other("stalled title".to_owned())),
            ..RecordingSessions::default()
        },
    };
    end_suppressed_cron_session(
        &store,
        "suppressed",
        "nightly",
        "cleanup-session",
        Some("/tmp/job"),
        fixed_now,
    );
    let calls = store.sessions.calls.lock().unwrap();
    assert_eq!(
        calls,
        vec![
            "end:cleanup-session:cron_suppressed",
            "title:cleanup-session:nightly · Dec 08 09:05",
        ]
    );
}

#[test]
fn duplicate_title_retries_through_lineage_before_cwd() {
    let store = Store {
        sessions: RecordingSessions {
            title_error: Some(SessionWriteError::DuplicateTitle),
            lineage: Some("nightly #2".to_owned()),
            ..RecordingSessions::default()
        },
    };
    end_suppressed_cron_session(
        &store,
        "suppressed",
        "nightly",
        "cleanup-session",
        Some("/tmp/job"),
        fixed_now,
    );
    let calls = store.sessions.calls.lock().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0], "end:cleanup-session:cron_suppressed");
    assert_eq!(calls[2], "title:cleanup-session:nightly #2");
    assert_eq!(calls[3], "cwd:cleanup-session:/tmp/job");
}

#[test]
fn finish_finalizes_and_tears_down_without_a_worker() {
    let store = Arc::new(Store::default());
    let finalizer = Arc::new(RecordingFinalizer::default());
    let agent = agent();
    let scope = TestScope {
        workdir: Some("/scope/workdir".to_owned()),
        ..TestScope::default()
    };

    finish_cron_run(FinishCronRun {
        job_id: "job-1",
        job_name: "nightly",
        session_id: "cron_job-1",
        job_workdir: Some("/job/workdir"),
        owner_execution: None,
        scope: Some(&scope),
        session_db: Some(store.clone()),
        agent: Some(Arc::clone(&agent)),
        worker_future: None,
        defer_agent_teardown: None,
        finalizer: finalizer.clone(),
        now: fixed_now,
    });

    assert_eq!(scope.exits.load(Ordering::SeqCst), 1);
    let calls = finalizer.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "job-1");
    assert_eq!(calls[0].3.as_deref(), Some("/scope/workdir"));
    assert!(store.sessions.calls.lock().unwrap().is_empty());
    assert_eq!(agent.closed.load(Ordering::SeqCst), 1);
}

#[test]
fn finish_ends_only_the_lent_owner_when_no_session_db_exists() {
    let store = Arc::new(Store::default());
    let owner = OwnerExecution {
        persistence: store.clone(),
    };
    let finalizer = Arc::new(RecordingFinalizer::default());
    let agent = agent();

    finish_cron_run(FinishCronRun {
        job_id: "job-2",
        job_name: "suppressed",
        session_id: "cleanup-session",
        job_workdir: Some("/job/workdir"),
        owner_execution: Some(&owner),
        scope: None,
        session_db: None,
        agent: Some(Arc::clone(&agent)),
        worker_future: None,
        defer_agent_teardown: None,
        finalizer: finalizer.clone(),
        now: fixed_now,
    });

    assert_eq!(
        store.sessions.calls.lock().unwrap()[0],
        "end:cleanup-session:cron_suppressed"
    );
    assert!(finalizer.calls.lock().unwrap().is_empty());
    assert_eq!(agent.closed.load(Ordering::SeqCst), 1);
}

#[test]
fn finish_defers_end_and_teardown_to_a_live_worker() {
    let store = Arc::new(Store::default());
    let finalizer = Arc::new(RecordingFinalizer::default());
    let agent = agent();
    let scope = TestScope::default();
    let mut future = ManualFuture::default();

    finish_cron_run(FinishCronRun {
        job_id: "job-3",
        job_name: "detached",
        session_id: "cron_job-3",
        job_workdir: None,
        owner_execution: None,
        scope: Some(&scope),
        session_db: Some(store.clone()),
        agent: Some(Arc::clone(&agent)),
        worker_future: Some(&mut future),
        defer_agent_teardown: None,
        finalizer: finalizer.clone(),
        now: fixed_now,
    });

    assert_eq!(scope.exits.load(Ordering::SeqCst), 1);
    assert!(finalizer.calls.lock().unwrap().is_empty());
    assert_eq!(agent.closed.load(Ordering::SeqCst), 0);
    assert!(store.sessions.calls.lock().unwrap().is_empty());

    future.complete();
    assert_eq!(finalizer.calls.lock().unwrap().len(), 1);
    assert_eq!(agent.closed.load(Ordering::SeqCst), 1);
}

#[test]
fn finish_appends_agent_when_delivery_defers_teardown() {
    let finalizer = Arc::new(RecordingFinalizer::default());
    let agent = agent();
    let mut deferred: Vec<SharedAgent> = Vec::new();

    finish_cron_run(FinishCronRun {
        job_id: "job-4",
        job_name: "delivery",
        session_id: "cron_job-4",
        job_workdir: None,
        owner_execution: None,
        scope: None,
        session_db: None,
        agent: Some(Arc::clone(&agent)),
        worker_future: None,
        defer_agent_teardown: Some(&mut deferred),
        finalizer: finalizer.clone(),
        now: fixed_now,
    });

    assert_eq!(deferred.len(), 1);
    assert_eq!(agent.closed.load(Ordering::SeqCst), 0);
    deferred[0].close();
    assert_eq!(agent.closed.load(Ordering::SeqCst), 1);
}
