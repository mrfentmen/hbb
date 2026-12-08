//! Parity tests for `cron/scheduler_tick.py` @ a6d60ed.
//!
//! Upstream contracts exercised here: `tests/cron/test_cron_tick_stale_yield.py`
//! (yield before lock, failed-tick signal), `tests/cron/test_idle_tick_config_skip.py`
//! (idle sweep), `tests/cron/test_due_scan_save_failure.py` (unwritable store),
//! `tests/cron/test_estop.py`, `tests/cron/test_parallel_pool.py`
//! (guard + sync/async counting), `tests/cron/test_retirement_dispatch.py`
//! (admission), `tests/cron/test_tick_without_gateway.py` (headless).
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};

use hermes_cron::scheduler_tick::{
    is_unwritable_errno, tick, CodeSkew, JobResult, LogLevel, StoreSite, TickFailure, TickOptions,
    TickRuntime, YieldLogState,
};

#[derive(Debug, Clone)]
struct Job {
    id: &'static str,
    recurring: bool,
}

fn job(id: &'static str, recurring: bool) -> Job {
    Job { id, recurring }
}

/// Recording runtime. Test double only: lives under `tests/`, never in
/// production. Every method maps to one upstream call site.
#[derive(Debug)]
struct Fake {
    runs_elsewhere: bool,
    admitted: bool,
    skew: Option<CodeSkew>,
    mono: f64,
    yield_log: YieldLogState,
    ensure_error: Option<i32>,
    lock_error: Option<i32>,
    paused: bool,
    can_dispatch: bool,
    due: Vec<Job>,
    dispatch_blocked: bool,
    advance_error: Option<i32>,
    workers: Option<usize>,
    skip_submit: &'static [&'static str],
    join_results: Vec<JobResult>,
    legacy_error: Option<String>,
    worktree_error: Option<String>,
    hms: &'static str,
    trace: RefCell<Vec<String>>,
    logs: RefCell<Vec<(LogLevel, String)>>,
    unwritable: RefCell<Vec<(String, StoreSite, Vec<String>)>>,
    done_handles: RefCell<Vec<String>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            runs_elsewhere: false,
            admitted: true,
            skew: None,
            mono: 100.0,
            yield_log: YieldLogState::default(),
            ensure_error: None,
            lock_error: None,
            paused: false,
            can_dispatch: true,
            due: Vec::new(),
            dispatch_blocked: false,
            advance_error: None,
            workers: Some(4),
            skip_submit: &[],
            join_results: Vec::new(),
            legacy_error: None,
            worktree_error: None,
            hms: "12:34:56",
            trace: RefCell::new(Vec::new()),
            logs: RefCell::new(Vec::new()),
            unwritable: RefCell::new(Vec::new()),
            done_handles: RefCell::new(Vec::new()),
        }
    }

    fn seen(&self, event: &str) -> bool {
        self.trace.borrow().iter().any(|item| item == event)
    }
}

fn assert_events(fake: &Fake, expected: &[&str]) {
    let trace = fake.trace.borrow();
    assert_eq!(trace.len(), expected.len(), "events: {trace:?}");
    for (actual, want) in trace.iter().zip(expected.iter()) {
        assert_eq!(actual.as_str(), *want, "events: {trace:?}");
    }
}

impl TickRuntime for Fake {
    type Job = Job;
    type Lock = &'static str;
    type JobHandle = String;

    fn runs_elsewhere(&self) -> bool {
        self.trace.borrow_mut().push("runs_elsewhere".to_owned());
        self.runs_elsewhere
    }

    fn admission_begin(&mut self) -> bool {
        self.trace.borrow_mut().push("admission_begin".to_owned());
        self.admitted
    }

    fn admission_end(&mut self) {
        self.trace.borrow_mut().push("admission_end".to_owned());
    }

    fn code_skew(&self) -> Option<CodeSkew> {
        self.trace.borrow_mut().push("code_skew".to_owned());
        self.skew.clone()
    }

    fn monotonic_now(&self) -> f64 {
        self.mono
    }

    fn yield_log_state(&mut self) -> &mut YieldLogState {
        &mut self.yield_log
    }

    fn log(&mut self, level: LogLevel, message: String) {
        self.trace.borrow_mut().push(format!("log:{level}"));
        self.logs.borrow_mut().push((level, message));
    }

    fn now_hms(&self) -> String {
        self.hms.to_owned()
    }

    fn tick_lock_paths(&self) -> (PathBuf, PathBuf) {
        let dir = PathBuf::from("/test-home/cron");
        let file = dir.join(".tick.lock");
        (dir, file)
    }

    fn ensure_cron_dir(&mut self, _dir: &Path) -> Result<(), io::Error> {
        self.trace.borrow_mut().push("ensure_dir".to_owned());
        match self.ensure_error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(()),
        }
    }

    fn acquire_tick_lock(&mut self, _file: &Path) -> Result<Self::Lock, io::Error> {
        self.trace.borrow_mut().push("acquire_lock".to_owned());
        match self.lock_error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok("fd"),
        }
    }

    fn release_tick_lock(&mut self, _lock: Self::Lock) {
        self.trace.borrow_mut().push("release_lock".to_owned());
    }

    fn note_unwritable(
        &mut self,
        _error: &io::Error,
        consequence: String,
        site: StoreSite,
        skipped: &[&Self::Job],
    ) {
        self.trace.borrow_mut().push("note_unwritable".to_owned());
        let ids = skipped.iter().map(|job| job.id.to_owned()).collect();
        self.unwritable.borrow_mut().push((consequence, site, ids));
    }

    fn sweep_mcp_orphans(&mut self) {
        self.trace.borrow_mut().push("sweep".to_owned());
    }

    fn is_paused(&mut self) -> bool {
        self.trace.borrow_mut().push("paused".to_owned());
        self.paused
    }

    fn can_dispatch(&self) -> bool {
        self.trace.borrow_mut().push("can_dispatch".to_owned());
        self.can_dispatch
    }

    fn reconcile_pending(&mut self, allow_connect: bool) {
        self.trace
            .borrow_mut()
            .push(format!("reconcile:{allow_connect}"));
    }

    fn drain_legacy_pending(&mut self) -> Result<(), String> {
        self.trace.borrow_mut().push("drain_legacy".to_owned());
        match &self.legacy_error {
            Some(message) => Err(message.clone()),
            None => Ok(()),
        }
    }

    fn reap_dead_owners(&mut self) {
        self.trace.borrow_mut().push("reap_dead".to_owned());
    }

    fn worktree_maintenance(&mut self) -> Result<(), String> {
        self.trace.borrow_mut().push("worktree".to_owned());
        match &self.worktree_error {
            Some(message) => Err(message.clone()),
            None => Ok(()),
        }
    }

    fn get_due_jobs(&mut self) -> Vec<Self::Job> {
        self.trace.borrow_mut().push("due".to_owned());
        self.due.clone()
    }

    fn sweep_stale_inflight(&mut self, due_jobs: &[Self::Job]) {
        self.trace
            .borrow_mut()
            .push(format!("sweep_stale:{}", due_jobs.len()));
    }

    fn refuse_agent_jobs_without_gateway(&mut self, due_jobs: Vec<Self::Job>) -> Vec<Self::Job> {
        self.trace.borrow_mut().push("refuse_agent".to_owned());
        due_jobs
            .into_iter()
            .filter(|job| job.id != "agent")
            .collect()
    }

    fn recheck_idle(&mut self) {
        self.trace.borrow_mut().push("recheck_idle".to_owned());
    }

    fn dispatch_blocked(&self, _due_jobs: &[Self::Job]) -> bool {
        self.trace.borrow_mut().push("dispatch_blocked".to_owned());
        self.dispatch_blocked
    }

    fn job_id(&self, job: &Self::Job) -> String {
        job.id.to_owned()
    }

    fn is_recurring(&self, job: &Self::Job) -> bool {
        job.recurring
    }

    fn advance_next_runs(&mut self, ids: &[String]) -> Result<(), io::Error> {
        self.trace
            .borrow_mut()
            .push(format!("advance:{}", ids.join(",")));
        match self.advance_error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(()),
        }
    }

    fn max_parallel_workers(&self) -> Option<usize> {
        self.workers
    }

    fn submit_job(
        &mut self,
        job: Self::Job,
        _max_workers: Option<usize>,
    ) -> Option<Self::JobHandle> {
        self.trace.borrow_mut().push(format!("submit:{}", job.id));
        if self.skip_submit.contains(&job.id) {
            self.trace.borrow_mut().push("guard_skip".to_owned());
            return None;
        }
        Some(job.id.to_owned())
    }

    fn join_jobs(&mut self, _handles: Vec<Self::JobHandle>) -> Vec<JobResult> {
        self.trace.borrow_mut().push("join".to_owned());
        self.join_results.clone()
    }

    fn sweep_orphans_when_all_done(&mut self, handles: Vec<Self::JobHandle>) {
        self.trace
            .borrow_mut()
            .push(format!("sweep_all_done:{}", handles.len()));
        *self.done_handles.borrow_mut() = handles;
    }
}

fn yielded(err: TickFailure, boot: &str, disk: &str) {
    match err {
        TickFailure::Yielded { boot_rev, disk_rev } => {
            assert_eq!((boot_rev.as_str(), disk_rev.as_str()), (boot, disk));
        }
        other => panic!("expected yield, got {other:?}"),
    }
}

#[test]
fn backend_running_elsewhere_owns_the_tick() {
    let mut fake = Fake::new();
    fake.runs_elsewhere = true;
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    assert!(fake.seen("runs_elsewhere"));
    assert!(!fake.seen("admission_begin"));
    assert!(!fake.seen("code_skew"));
    assert!(!fake.seen("acquire_lock"));
}

#[test]
fn unadmitted_tick_closes_the_admission_guard_without_scanning() {
    let mut fake = Fake::new();
    fake.admitted = false;
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    assert_events(
        &fake,
        &["runs_elsewhere", "admission_begin", "admission_end"],
    );
}

#[test]
fn skew_yields_before_the_lock_and_logs_once_per_episode() {
    let mut fake = Fake::new();
    fake.skew = Some(CodeSkew {
        boot_rev: "aaaa".to_owned(),
        disk_rev: "bbbb".to_owned(),
    });

    yielded(
        tick(&mut fake, TickOptions::default()).unwrap_err(),
        "aaaa",
        "bbbb",
    );
    yielded(
        tick(&mut fake, TickOptions::default()).unwrap_err(),
        "aaaa",
        "bbbb",
    );
    assert!(!fake.seen("ensure_dir"), "yield must precede the lock race");
    assert!(!fake.seen("acquire_lock"));
    {
        let logs = fake.logs.borrow();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].0, LogLevel::Error);
        assert!(logs[0]
            .1
            .contains("running stale code (boot=aaaa disk=bbbb)"));
        assert!(!logs[0].1.contains("%s"));
    }

    // A changed signature is a new episode: log immediately.
    fake.skew = Some(CodeSkew {
        boot_rev: "aaaa".to_owned(),
        disk_rev: "cccc".to_owned(),
    });
    yielded(
        tick(&mut fake, TickOptions::default()).unwrap_err(),
        "aaaa",
        "cccc",
    );
    assert_eq!(fake.logs.borrow().len(), 2);

    // Same signature after an hour: log again.
    fake.mono += hermes_cron::scheduler_tick::YIELD_LOG_INTERVAL_SECONDS;
    yielded(
        tick(&mut fake, TickOptions::default()).unwrap_err(),
        "aaaa",
        "cccc",
    );
    assert_eq!(fake.logs.borrow().len(), 3);
}

#[test]
fn unwritable_lock_degrades_and_still_sweeps() {
    let quota = if cfg!(target_os = "macos") { 69 } else { 122 };
    for code in [1, 13, 28, 30, quota] {
        assert!(is_unwritable_errno(code), "errno {code}");
        let mut fake = Fake::new();
        fake.lock_error = Some(code);
        assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
        assert!(fake.seen("sweep"));
        assert!(!fake.seen("due"));
        assert!(!fake.seen("release_lock"), "no lock was acquired");
        let reports = fake.unwritable.borrow();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].0, "tick lock unavailable");
        assert_eq!(reports[0].1, StoreSite::Lock);
        assert!(reports[0].2.is_empty());
    }
    assert!(!is_unwritable_errno(24)); // EMFILE stays a failed tick.
}

#[test]
fn other_lock_errors_and_ensure_dir_errors_are_not_degraded() {
    let mut fake = Fake::new();
    fake.lock_error = Some(24); // EMFILE
    match tick(&mut fake, TickOptions::default()).unwrap_err() {
        TickFailure::Io { site, error } => {
            assert_eq!(site, "tick lock");
            assert_eq!(error.raw_os_error(), Some(24));
        }
        other => panic!("expected I/O failure, got {other:?}"),
    }
    assert!(!fake.seen("sweep"));
    assert!(!fake.seen("due"));

    let mut fake = Fake::new();
    fake.ensure_error = Some(30);
    match tick(&mut fake, TickOptions::default()).unwrap_err() {
        TickFailure::Io { site, error } => {
            assert_eq!(site, "tick lock dir");
            assert_eq!(error.raw_os_error(), Some(30));
        }
        other => panic!("expected I/O failure, got {other:?}"),
    }
    assert!(!fake.seen("acquire_lock"));
}

#[test]
fn estop_skips_the_due_scan_under_the_lock() {
    let mut fake = Fake::new();
    fake.paused = true;
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    assert!(fake.seen("acquire_lock"));
    assert!(fake.seen("release_lock"));
    assert!(!fake.seen("due"));
    assert!(!fake.seen("reconcile:true"));
}

#[test]
fn drain_gate_skips_the_due_scan_with_a_debug_note() {
    let mut fake = Fake::new();
    fake.can_dispatch = false;
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    assert!(!fake.seen("due"));
    assert!(fake.seen("release_lock"));
    let logs = fake.logs.borrow();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].0, LogLevel::Debug);
    assert_eq!(
        logs[0].1,
        "Cron dispatch paused while gateway drains existing work"
    );
}

#[test]
fn headless_tick_refuses_agent_jobs_and_reconciles_without_connect() {
    let mut fake = Fake::new();
    fake.due = vec![job("agent", true), job("script", false)];
    let options = TickOptions {
        verbose: false,
        headless: true,
        sync: false,
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 1);
    assert_events(
        &fake,
        &[
            "runs_elsewhere",
            "admission_begin",
            "code_skew",
            "ensure_dir",
            "acquire_lock",
            "paused",
            "can_dispatch",
            "reconcile:false",
            "drain_legacy",
            "reap_dead",
            "worktree",
            "due",
            "sweep_stale:2",
            "refuse_agent",
            "dispatch_blocked",
            "advance:script",
            "submit:script",
            "sweep_all_done:1",
            "release_lock",
            "admission_end",
        ],
    );
    assert_eq!(*fake.done_handles.borrow(), vec!["script".to_owned()]);
}

#[test]
fn non_headless_tick_keeps_agent_jobs_and_allows_reconcile_connect() {
    let mut fake = Fake::new();
    fake.due = vec![job("agent", true), job("script", false)];
    let options = TickOptions {
        verbose: false,
        headless: false,
        sync: false,
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 2);
    assert!(fake.seen("reconcile:true"));
    assert!(!fake.seen("refuse_agent"));
    assert!(fake.seen("submit:agent"));
}

#[test]
fn housekeeping_failures_are_logged_and_do_not_stop_the_tick() {
    let mut fake = Fake::new();
    fake.legacy_error = Some("legacy boom".to_owned());
    fake.worktree_error = Some("gc nope".to_owned());
    let options = TickOptions {
        verbose: false,
        headless: false,
        sync: true,
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 0);
    assert!(fake.seen("reap_dead"));
    assert!(fake.seen("recheck_idle"));
    assert!(fake.seen("sweep"));
    let logs = fake.logs.borrow();
    assert!(logs
        .iter()
        .any(|(level, message)| *level == LogLevel::Warning
            && message == "Legacy Bot Chat pending drain failed: legacy boom"));
    assert!(logs.iter().any(|(level, message)| *level == LogLevel::Debug
        && message == "Worktree maintenance dispatch failed: gc nope"));
}

#[test]
fn idle_tick_reprobes_and_sweeps_without_config_or_dispatch() {
    let mut fake = Fake::new();
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    let logs = fake.logs.borrow();
    assert!(logs
        .iter()
        .any(|(level, message)| *level == LogLevel::Info && message == "12:34:56 - No jobs due"));
    drop(logs);
    assert!(fake.seen("recheck_idle"));
    assert!(fake.seen("sweep"));
    assert!(!fake
        .trace
        .borrow()
        .iter()
        .any(|event| event.starts_with("advance:")));
    assert!(!fake.seen("join"));
}

#[test]
fn dispatch_blocked_skips_advance_but_keeps_the_sweep() {
    let mut fake = Fake::new();
    fake.due = vec![job("due", true)];
    fake.dispatch_blocked = true;
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 0);
    assert!(fake.seen("sweep"));
    assert!(!fake.seen("advance:due"));
    assert!(!fake.seen("submit:due"));
}

#[test]
fn advance_failure_drops_only_recurring_jobs() {
    let mut fake = Fake::new();
    fake.due = vec![job("recurring", true), job("once", false)];
    fake.advance_error = Some(28); // ENOSPC
    fake.join_results = vec![JobResult::Ok];
    let options = TickOptions {
        verbose: false,
        ..TickOptions::default()
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 1);
    assert!(fake.seen("advance:recurring,once"));
    assert!(!fake.seen("submit:recurring"));
    assert!(fake.seen("submit:once"));
    let reports = fake.unwritable.borrow();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].0, "skipped 1 recurring job(s)");
    assert_eq!(reports[0].1, StoreSite::Advance);
    assert_eq!(reports[0].2, vec!["recurring".to_owned()]);
}

#[test]
fn advance_failure_with_only_recurring_jobs_returns_after_sweep() {
    let mut fake = Fake::new();
    fake.due = vec![job("rec", true), job("cur", true)];
    fake.advance_error = Some(28);
    let options = TickOptions {
        verbose: false,
        ..TickOptions::default()
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 0);
    assert!(fake.seen("sweep"));
    assert!(!fake.seen("submit:rec"));
    assert!(!fake.seen("submit:cur"));
    assert_eq!(fake.unwritable.borrow()[0].0, "skipped 2 recurring job(s)");
}

#[test]
fn sync_dispatch_counts_successes_logs_failures_and_sweeps_last() {
    let mut fake = Fake::new();
    fake.due = vec![job("first", true), job("running", true), job("last", false)];
    fake.skip_submit = &["running"];
    fake.join_results = vec![JobResult::Ok, JobResult::Failed("boom".to_owned())];
    let options = TickOptions {
        verbose: false,
        ..TickOptions::default()
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 1);
    assert!(fake.seen("guard_skip"));
    assert!(fake.seen("join"));
    assert!(!fake.seen("sweep_all_done:2"));
    let logs = fake.logs.borrow();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].0, LogLevel::Error);
    assert_eq!(logs[0].1, "Cron job future failed: boom");
    drop(logs);
    let trace = fake.trace.borrow();
    let sweep = trace.iter().position(|event| event == "sweep").unwrap();
    let release = trace
        .iter()
        .position(|event| event == "release_lock")
        .unwrap();
    assert!(sweep < release, "lock must outlive the post-tick sweep");
}

#[test]
fn async_dispatch_counts_optimistically_and_defers_the_sweep() {
    let mut fake = Fake::new();
    fake.due = vec![job("a", true), job("b", false)];
    let options = TickOptions {
        verbose: false,
        headless: false,
        sync: false,
    };
    assert_eq!(tick(&mut fake, options).unwrap(), 2);
    assert!(!fake.seen("join"));
    assert!(fake.seen("sweep_all_done:2"));
    assert_eq!(
        *fake.done_handles.borrow(),
        vec!["a".to_owned(), "b".to_owned()]
    );
}

#[test]
fn verbose_logs_name_due_count_and_worker_bound() {
    let mut fake = Fake::new();
    fake.due = vec![job("a", true), job("b", false)];
    fake.workers = Some(4);
    fake.join_results = vec![JobResult::Ok, JobResult::Ok];
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 2);
    let logs = fake.logs.borrow();
    assert!(logs
        .iter()
        .any(|(level, message)| *level == LogLevel::Info && message == "12:34:56 - 2 job(s) due"));
    assert!(logs.iter().any(|(level, message)| *level == LogLevel::Info
        && message == "Running 2 job(s) in parallel (max_workers=4)"));
    drop(logs);

    let mut fake = Fake::new();
    fake.due = vec![job("a", true)];
    fake.workers = None;
    fake.join_results = vec![JobResult::Ok];
    assert_eq!(tick(&mut fake, TickOptions::default()).unwrap(), 1);
    assert!(fake
        .logs
        .borrow()
        .iter()
        .any(|(_, message)| message == "Running 1 job(s) in parallel (max_workers=unbounded)"));
}
