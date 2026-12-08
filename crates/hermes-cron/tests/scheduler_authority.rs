//! Parity tests for `cron/scheduler_authority.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_canonical_cron.py`,
//! `tests/cron/test_canonical_receipt_bookkeeping.py`,
//! `tests/cron/test_cron_recover_pause.py`, `tests/cron/test_cron_refusal_text.py`,
//! `tests/cron/test_canonical_completion_retention.py`, `tests/cron/test_tick_without_gateway.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_cron::scheduler_authority::{
    apply_agent_failure_marker, cron_failure_marker_error, failure_result, journal_path,
    lift_pause, pause_identity, replayable_completions, run_canonical_job, should_lift_pause,
    AdmissionParams, CronExecutionUnknown, LiftDeps, Op, PauseDeps, PauseRecord, ReconcileDeps,
    ResumeError, RpcFailure, RunContext, RunDeps, RunResult, EMPTY_RESPONSE_ERROR,
    FIRER_FINISHED_STATES, MISSING_ADMISSION_ERROR, UNKNOWN_REASON,
};
use serde_json::{json, Map, Value};

fn home() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn journal(home: &Path, job_id: &str, fire: &str) -> PathBuf {
    journal_path(home, job_id, fire)
}

fn seed_journal(home: &Path, job_id: &str, fire: &str, record: Value) -> PathBuf {
    let path = journal(home, job_id, fire);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    path
}

fn params(job_id: &str, fire: &str) -> Value {
    json!({"job_id": job_id, "request_id": fire, "extra_prompt": null})
}

fn saved(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn map(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn journal_name_is_the_upstream_sha256_of_json_dumps_pair() {
    let dir = home();
    assert_eq!(
        journal(dir.path(), "job", "fire").file_name().unwrap().to_str().unwrap(),
        "63314a4f0131fb27b03b880ed32ee269e4c332042e8c51c71508645e78f4695f.json"
    );
}

#[test]
fn journal_name_escapes_non_ascii_like_ensure_ascii_json_dumps() {
    let dir = home();
    // "jöb" is serialized as the ASCII literal `j\u00f6b` before hashing.
    assert_eq!(
        journal(dir.path(), "jöb", "fire").file_name().unwrap().to_str().unwrap(),
        "e02e56216d5263f9f0276ec1ec98105000068505c5cd98b7f7440a8a1192ded5.json"
    );
}

#[test]
fn journal_root_is_under_the_injected_home() {
    let dir = home();
    let path = journal(dir.path(), "job", "fire");
    assert_eq!(path.parent().unwrap(), dir.path().join("cron").join("admissions"));
    assert_eq!(path.extension().unwrap().to_str().unwrap(), "json");
}

#[test]
fn only_completions_with_a_live_journal_are_replayable() {
    let dir = home();
    seed_journal(dir.path(), "job", "pending", json!({}));
    seed_journal(dir.path(), "job", "run-3", json!({}));
    assert_eq!(
        replayable_completions(dir.path(), "job", ["pending", "run-1", "run-3"]),
        vec!["pending".to_owned(), "run-3".to_owned()]
    );
    // A journal from another job does not make this fire's tombstone replayable.
    seed_journal(dir.path(), "other", "run-1", json!({}));
    assert_eq!(replayable_completions(dir.path(), "job", ["run-1"]), Vec::<String>::new());
}

#[test]
fn pause_identity_names_the_paused_at_and_reason_only() {
    assert_eq!(
        pause_identity(Some(&map(json!({
            "paused_at": "2026-12-08T10:00:00Z",
            "paused_reason": "operator hold",
            "other": "ignored"
        })))),
        PauseRecord::Identity(serde_json::from_value(json!({
            "paused_at": "2026-12-08T10:00:00Z",
            "reason": "operator hold"
        }))
        .unwrap())
    );
    assert_eq!(pause_identity(None), PauseRecord::Flag(true));
    assert_eq!(pause_identity(Some(&Map::new())), PauseRecord::Flag(true));
}

#[test]
fn only_the_exact_recorded_pause_is_lifted() {
    let pause: PauseRecord = serde_json::from_value(json!({
        "paused_at": "t1", "reason": "unknown receipt"
    }))
    .unwrap();
    let matching = map(json!({
        "state": "paused", "paused_at": "t1", "paused_reason": "unknown receipt"
    }));
    assert!(should_lift_pause(&pause, Some(&matching)));
    let operator = map(json!({
        "state": "paused", "paused_at": "t1", "paused_reason": "operator hold"
    }));
    assert!(!should_lift_pause(&pause, Some(&operator)));
    let resumed = map(json!({"state": "scheduled"}));
    assert!(!should_lift_pause(&pause, Some(&resumed)));
    assert!(!should_lift_pause(&pause, None));
    assert!(!should_lift_pause(&PauseRecord::Flag(true), Some(&matching)));
}

#[test]
fn resume_refusal_keeps_the_pause_without_erroring() {
    let pause: PauseRecord =
        serde_json::from_value(json!({"paused_at": "t", "reason": "r"})).unwrap();
    let get_job =
        |_id: &str| Some(map(json!({"state": "paused", "paused_at": "t", "paused_reason": "r"})));
    let mut resume = |_id: &str| Err(ResumeError::ValueError);
    let mut deps = LiftDeps { get_job: &get_job, resume_job: &mut resume };
    assert!(!lift_pause("job", &pause, &mut deps));
}

#[test]
fn pause_for_unknown_records_the_exact_pause_on_the_journal() {
    let dir = home();
    // utf-8-sig on disk is accepted, like upstream `read_text(encoding='utf-8-sig')`.
    let path = journal(dir.path(), "job", "fire");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        format!("\u{feff}{}", json!({"params": params("job", "fire"), "receipt": null})),
    )
    .unwrap();
    let mut pause = |id: &str, reason: &str| {
        assert_eq!((id, reason), ("job", UNKNOWN_REASON));
        Some(map(json!({"paused_at": "t", "paused_reason": "unknown receipt"})))
    };
    let mut deps = PauseDeps { pause_job: &mut pause };
    hermes_cron::scheduler_authority::pause_for_unknown(
        dir.path(),
        "job",
        "fire",
        UNKNOWN_REASON,
        &mut deps,
    )
    .unwrap();
    assert_eq!(
        saved(&path)["pause_recorded"],
        json!({"paused_at": "t", "reason": "unknown receipt"})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "admission journals are private");
    }
}

#[test]
fn a_falsy_pause_or_missing_journal_writes_nothing() {
    let dir = home();
    let mut pause = |_id: &str, _reason: &str| Some(Map::new());
    let mut deps = PauseDeps { pause_job: &mut pause };
    hermes_cron::scheduler_authority::pause_for_unknown(dir.path(), "job", "fire", "r", &mut deps)
        .unwrap();
    assert!(!journal(dir.path(), "job", "fire").exists());
}

#[test]
fn failure_verdicts_match_the_ordinary_tail() {
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]\nchild task failed"),
        Some("child task failed".to_owned())
    );
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]  \r\n\r\n  evidence  \n"),
        Some("evidence".to_owned())
    );
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]"),
        Some("Cron agent reported failure.".to_owned())
    );
    assert_eq!(cron_failure_marker_error("prefix [CRON_FAILURE]"), None);
    assert_eq!(cron_failure_marker_error(""), None);
    let job = map(json!({}));
    assert_eq!(
        apply_agent_failure_marker(&job, true, None, "[CRON_FAILURE]\nboom"),
        (false, Some("boom".to_owned()), true)
    );
    assert_eq!(
        apply_agent_failure_marker(&job, true, Some("keep".to_owned()), "answer"),
        (true, Some("keep".to_owned()), false)
    );
    let script = map(json!({"no_agent": true}));
    assert_eq!(
        apply_agent_failure_marker(&script, true, None, "[CRON_FAILURE]"),
        (true, None, false)
    );
}

#[test]
fn canonical_submit_observes_to_a_terminal_receipt() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(Vec::new());
    let mut answers = vec![
        Ok(json!({"session_id": "s", "admission_id": "a"})),
        Ok(json!({
            "status": "terminal",
            "result": [true, "document", "answer", null],
            "job_flags": {"model": "new"}
        })),
    ]
    .into_iter();
    let mut call = |op: Op, _data: &Value| {
        calls.borrow_mut().push(op);
        answers.next().unwrap()
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touched = RefCell::new(Vec::new());
    let touch = |id: &str| touched.borrow_mut().push(id.to_owned());
    let new_id = || "generated".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: false,
        execution_id: None,
        extra_prompt: None,
    };
    let result = run_canonical_job(&mut job, &ctx, &mut deps).unwrap();
    assert_eq!(*calls.borrow(), vec![Op::Submit, Op::Status]);
    assert_eq!(result, [json!(true), json!("document"), json!("answer"), Value::Null]);
    assert_eq!(job["execution_id"], "generated");
    assert_eq!(job["model"], "new");
    assert!(touched.borrow().is_empty());
    let path = journal(dir.path(), "job", "generated");
    assert_eq!(saved(&path)["params"], params("job", "generated"));
    assert_eq!(saved(&path)["receipt"]["session_id"], "s");
}

#[test]
fn a_lost_gateway_reply_with_no_admission_books_a_refusal() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(Vec::new());
    let mut answers = vec![
        Err(RpcFailure::gateway("GatewayRPCError", "Gateway disconnected")),
        Ok(json!({"status": "missing"})),
    ]
    .into_iter();
    let mut call = |op: Op, _data: &Value| {
        calls.borrow_mut().push(op);
        answers.next().unwrap()
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: false,
        on_owner_loop: false,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    let result = run_canonical_job(&mut job, &ctx, &mut deps).unwrap();
    assert_eq!(*calls.borrow(), vec![Op::Submit, Op::Recover]);
    let expected = failure_result("job", "GatewayRPCError: Gateway disconnected");
    assert_eq!(result, expected);
    let record = saved(&journal(dir.path(), "job", "fire"));
    assert_eq!(record["refusal"], serde_json::to_value(expected).unwrap());
    assert_eq!(record["job"]["id"], "job");
}

#[test]
fn a_lost_reply_with_a_recovered_admission_uses_that_receipt() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(Vec::new());
    let mut answers = vec![
        Err(RpcFailure::gateway("GatewayRPCError", "lost ack")),
        Ok(json!({"status": "queued", "session_id": "s2", "admission_id": "a2"})),
        Ok(json!({"status": "terminal", "result": [true, "doc", "answer", null]})),
    ]
    .into_iter();
    let mut call = |op: Op, _data: &Value| {
        calls.borrow_mut().push(op);
        answers.next().unwrap()
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: false,
        on_owner_loop: false,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    assert_eq!(
        run_canonical_job(&mut job, &ctx, &mut deps).unwrap(),
        [json!(true), json!("doc"), json!("answer"), Value::Null]
    );
    assert_eq!(*calls.borrow(), vec![Op::Submit, Op::Recover, Op::Status]);
    assert_eq!(saved(&journal(dir.path(), "job", "fire"))["receipt"]["admission_id"], "a2");
}

#[test]
fn an_identity_conflict_is_a_failure_before_any_observation() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "other"), "receipt": null
    }));
    let before = fs::read(&path).unwrap();
    let calls = RefCell::new(0);
    let mut call = |_op: Op, _data: &Value| {
        *calls.borrow_mut() += 1;
        Ok(Value::Null)
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: false,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    let result = run_canonical_job(&mut job, &ctx, &mut deps).unwrap();
    assert!(result[0].as_bool() == Some(false));
    assert_eq!(result[3], json!("CronExecutionUnknown: cron admission identity conflict"));
    assert_eq!(*calls.borrow(), 0);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn running_on_the_owner_loop_is_refused_before_the_journal_is_written() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(0);
    let mut call = |_op: Op, _data: &Value| {
        *calls.borrow_mut() += 1;
        Ok(Value::Null)
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: true,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    let result = run_canonical_job(&mut job, &ctx, &mut deps).unwrap();
    assert_eq!(
        result[3],
        json!("RuntimeError: cron synchronous execution must run off the owner event loop")
    );
    assert_eq!(*calls.borrow(), 0);
    assert!(!journal(dir.path(), "job", "fire").exists());
}

#[test]
fn an_unknown_receipt_is_never_booked_as_failed() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(Vec::new());
    let mut answers = vec![
        Ok(json!({"session_id": "s", "admission_id": "a"})),
        Ok(json!({"status": "unknown"})),
    ]
    .into_iter();
    let mut call = |op: Op, _data: &Value| {
        calls.borrow_mut().push(op);
        answers.next().unwrap()
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: false,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    let err = run_canonical_job(&mut job, &ctx, &mut deps).unwrap_err();
    let cause = "CronExecutionUnknown: unknown_execution: cron admission was not replayed";
    assert_eq!(
        err,
        CronExecutionUnknown::Unverified {
            journal: journal(dir.path(), "job", "fire"),
            cause: cause.to_owned(),
        }
    );
    assert_eq!(*calls.borrow(), vec![Op::Submit, Op::Status]);
}

#[test]
fn cancel_progress_and_backoff_follow_the_owner_poll_contract() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let calls = RefCell::new(Vec::new());
    let sleeps = RefCell::new(Vec::new());
    let touched = RefCell::new(Vec::new());
    let mut answers = vec![
        Ok(json!({"session_id": "s", "admission_id": "a"})),
        Ok(json!({"status": "queued", "progress_at": "p1"})),
        Ok(json!({"status": "queued", "progress_at": "p1"})),
        Ok(json!({"status": "terminal", "result": [true, "doc", "answer", null]})),
    ]
    .into_iter();
    let mut call = |op: Op, _data: &Value| {
        calls.borrow_mut().push(op);
        answers.next().unwrap()
    };
    let cancel = || true;
    let sleep = |d: Duration| sleeps.borrow_mut().push(d);
    let touch = |id: &str| touched.borrow_mut().push(id.to_owned());
    let new_id = || "never".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: false,
        execution_id: Some("fire".to_owned()),
        extra_prompt: None,
    };
    assert!(run_canonical_job(&mut job, &ctx, &mut deps).is_ok());
    assert_eq!(
        *calls.borrow(),
        vec![Op::Submit, Op::Cancel, Op::Status, Op::Cancel, Op::Status, Op::Cancel, Op::Status]
    );
    assert_eq!(*touched.borrow(), vec!["fire".to_owned()]);
    assert_eq!(*sleeps.borrow(), vec![Duration::from_millis(100), Duration::from_millis(200)]);
}

#[test]
fn a_direct_retry_reuses_the_generated_fire_identity() {
    let dir = home();
    let mut job = map(json!({"id": "job"}));
    let mut seen = Vec::new();
    let mut answers = vec![
        Ok(json!({"session_id": "s", "admission_id": "a"})),
        Ok(json!({"status": "unknown"})),
        Ok(json!({"session_id": "s", "admission_id": "a"})),
        Ok(json!({"status": "terminal", "result": [true, "doc", "answer", null]})),
    ]
    .into_iter();
    let mut call = |op: Op, data: &Value| {
        if op == Op::Submit {
            seen.push(data["request_id"].as_str().unwrap().to_owned());
        }
        answers.next().unwrap()
    };
    let cancel = || false;
    let sleep = |_d: Duration| {};
    let touch = |_id: &str| {};
    let new_id = || "generated-once".to_owned();
    let mut deps = RunDeps {
        call: &mut call,
        cancel: &cancel,
        sleep: &sleep,
        touch_progress: &touch,
        new_id: &new_id,
    };
    let ctx = RunContext {
        home: dir.path(),
        owner_present: true,
        on_owner_loop: false,
        execution_id: None,
        extra_prompt: None,
    };
    assert!(run_canonical_job(&mut job, &ctx, &mut deps).is_err());
    assert!(run_canonical_job(&mut job, &ctx, &mut deps).is_ok());
    assert_eq!(seen, vec!["generated-once".to_owned(), "generated-once".to_owned()]);
    assert_eq!(job["execution_id"], "generated-once");
}

fn reconcile_deps<'a>(
    owner_present: bool,
    allow_connect: bool,
    live: &'a (dyn Fn(&str, &str) -> bool + 'a),
    get_execution: &'a (dyn Fn(&str) -> Option<Map<String, Value>> + 'a),
    get_job: &'a (dyn Fn(&str) -> Option<Map<String, Value>> + 'a),
    pause_job: &'a mut (dyn FnMut(&str, &str) -> Option<Map<String, Value>> + 'a),
    resume_job: &'a mut (dyn FnMut(&str) -> Result<(), ResumeError> + 'a),
    recover: &'a mut (dyn FnMut(&AdmissionParams) -> Result<Value, RpcFailure> + 'a),
    finish: &'a mut (dyn FnMut(&str, &RunResult, &Map<String, Value>) -> bool + 'a),
    warn: &'a mut (dyn FnMut(&Path, &str) + 'a),
) -> ReconcileDeps<'a> {
    ReconcileDeps {
        owner_present,
        allow_connect,
        execution_owner_live: live,
        get_execution,
        get_job,
        pause_job,
        resume_job,
        recover,
        finish,
        warn,
    }
}

#[test]
fn a_live_firer_and_a_finished_execution_are_never_replayed() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let live = |_fire: &str, _job: &str| true;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |_id: &str, _r: &str| None;
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| -> Result<Value, RpcFailure> { panic!("no recover") };
    let mut finish = |_id: &str, _r: &RunResult, _j: &Map<String, Value>| panic!("no finish");
    let mut warn = |_p: &Path, _m: &str| panic!("no warn");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert!(path.exists());

    // A terminal row booked by the dead firer retires the journal without side effects.
    assert!(FIRER_FINISHED_STATES.contains(&"completed"));
    let dead = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| Some(map(json!({"job_id": "job", "status": "completed"})));
    let mut deps = reconcile_deps(
        false, true, &dead, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert!(!path.exists());
}

#[test]
fn headless_recovery_leaves_the_journal_for_a_live_owner() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |_id: &str, _r: &str| -> Option<Map<String, Value>> { panic!("no pause") };
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| -> Result<Value, RpcFailure> { panic!("no connect") };
    let mut finish = |_id: &str, _r: &RunResult, _j: &Map<String, Value>| panic!("no finish");
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, false, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert!(path.exists());
}

#[test]
fn missing_admission_is_a_failed_run_not_a_pause() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let booked = RefCell::new(None);
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |id: &str| (id == "job").then(|| map(json!({"id": "job", "state": "scheduled"})));
    let mut pause = |_id: &str, _r: &str| -> Option<Map<String, Value>> { panic!("never pause") };
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| Ok(json!({"status": "missing"}));
    let mut finish = |_id: &str, result: &RunResult, job: &Map<String, Value>| {
        *booked.borrow_mut() = Some((result.clone(), job.clone()));
        // `finish_completed_run` retires the journal after booking the terminal outcome.
        fs::remove_file(&path).unwrap();
        true
    };
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    let (result, job) = booked.borrow().clone().unwrap();
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        serde_json::to_value(failure_result("job", MISSING_ADMISSION_ERROR)).unwrap()
    );
    assert_eq!(job["execution_id"], "fire");
    assert_eq!(job["state"], "scheduled");
    assert!(!path.exists());
}

#[test]
fn a_missing_admission_for_a_deleted_job_only_retires_the_journal() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |_id: &str, _r: &str| None;
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| Ok(json!({"status": "missing"}));
    let mut finish = |_id: &str, _r: &RunResult, _j: &Map<String, Value>| panic!("no finish");
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert!(!path.exists());
}

#[test]
fn unknown_receipt_pauses_once_and_keeps_the_evidence() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let pauses = RefCell::new(Vec::new());
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |id: &str, reason: &str| {
        pauses.borrow_mut().push((id.to_owned(), reason.to_owned()));
        Some(map(json!({"paused_at": "t", "paused_reason": "unknown receipt"})))
    };
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| Ok(json!({"status": "unknown"}));
    let mut finish = |_id: &str, _r: &RunResult, _j: &Map<String, Value>| panic!("no finish");
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert_eq!(*pauses.borrow(), vec![("job".to_owned(), UNKNOWN_REASON.to_owned())]);
    assert_eq!(
        saved(&path)["pause_recorded"],
        json!({"paused_at": "t", "reason": "unknown receipt"})
    );
    // A second tick sees the recorded pause and never calls pause_job again.
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert_eq!(pauses.borrow().len(), 1);
}

#[test]
fn a_terminal_receipt_books_the_result_and_lifts_its_own_pause() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"),
        "receipt": null,
        "pause_recorded": {"paused_at": "t", "reason": UNKNOWN_REASON}
    }));
    let booked = RefCell::new(None);
    let resumed = RefCell::new(Vec::new());
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |id: &str| {
        (id == "job").then(|| {
            map(json!({
                "id": "job",
                "state": "paused",
                "paused_at": "t",
                "paused_reason": UNKNOWN_REASON
            }))
        })
    };
    let mut pause = |_id: &str, _r: &str| -> Option<Map<String, Value>> { panic!("no pause") };
    let mut resume = |id: &str| {
        resumed.borrow_mut().push(id.to_owned());
        Ok(())
    };
    let mut recover = |_p: &AdmissionParams| {
        Ok(json!({
            "status": "terminal",
            "result": [true, "doc", "answer", null],
            "job": {"id": "job", "state": "paused"},
            "job_flags": {"model": "new"}
        }))
    };
    let mut finish = |id: &str, result: &RunResult, job: &Map<String, Value>| {
        *booked.borrow_mut() = Some((id.to_owned(), result.clone(), job.clone()));
        fs::remove_file(&path).unwrap();
        true
    };
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    let (id, result, job) = booked.borrow().clone().unwrap();
    assert_eq!(id, "fire");
    assert_eq!(serde_json::to_value(&result).unwrap(), json!([true, "doc", "answer", null]));
    assert_eq!(job["execution_id"], "fire");
    assert_eq!(job["model"], "new");
    assert_eq!(*resumed.borrow(), vec!["job".to_owned()]);
    assert!(!path.exists()); // the finish seam retired the journal after booking
}

#[test]
fn a_recovered_blank_or_declared_failure_is_booked_failed() {
    for (answer, error) in [
        ("  \n", EMPTY_RESPONSE_ERROR),
        ("[CRON_FAILURE]\nchild task failed", "child task failed"),
    ] {
        let dir = home();
        seed_journal(dir.path(), "job", "fire", json!({
            "params": params("job", "fire"), "receipt": null
        }));
        let booked = RefCell::new(None);
        let live = |_a: &str, _b: &str| false;
        let execution = |_fire: &str| None;
        let get_job = |_id: &str| None;
        let mut pause = |_id: &str, _r: &str| None;
        let mut resume = |_id: &str| Ok(());
        let answer = answer.to_owned();
        let mut recover = move |_p: &AdmissionParams| {
            Ok(json!({
                "status": "terminal",
                "result": [true, "doc", answer, null],
                "job": {"id": "job"}
            }))
        };
        let mut finish = |_id: &str, result: &RunResult, _j: &Map<String, Value>| {
            *booked.borrow_mut() = Some(result.clone());
            true
        };
        let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
        let mut deps = reconcile_deps(
            false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
            &mut finish, &mut warn,
        );
        hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
        let result = booked.borrow().clone().unwrap();
        assert_eq!(result[0], json!(false), "answer: {answer:?}");
        assert_eq!(result[3], json!(error), "answer: {answer:?}");
    }
}

#[test]
fn a_saved_refusal_is_booked_without_contacting_the_owner() {
    let dir = home();
    let refusal = failure_result("job", "GatewayRPCError: invalid_workdir");
    let path = seed_journal(dir.path(), "job", "fire", json!({
        "params": params("job", "fire"),
        "receipt": null,
        "refusal": refusal,
        "job": {"id": "job", "state": "scheduled"}
    }));
    let booked = RefCell::new(None);
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |_id: &str, _r: &str| None;
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| -> Result<Value, RpcFailure> { panic!("no recover") };
    let mut finish = |_id: &str, result: &RunResult, _j: &Map<String, Value>| {
        *booked.borrow_mut() = Some(result.clone());
        fs::remove_file(&path).unwrap();
        true
    };
    let mut warn = |_p: &Path, m: &str| panic!("warn: {m}");
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert_eq!(
        serde_json::to_value(booked.borrow().as_ref().unwrap()).unwrap(),
        serde_json::to_value(refusal).unwrap()
    );
    assert!(!path.exists());
}

#[test]
fn a_journal_with_mismatched_identity_is_warned_and_left_alone() {
    let dir = home();
    let path = seed_journal(dir.path(), "job", "fire.json", json!({
        "params": params("job", "fire"), "receipt": null
    }));
    let before = fs::read(&path).unwrap();
    let live = |_a: &str, _b: &str| false;
    let execution = |_fire: &str| None;
    let get_job = |_id: &str| None;
    let mut pause = |_id: &str, _r: &str| None;
    let mut resume = |_id: &str| Ok(());
    let mut recover = |_p: &AdmissionParams| -> Result<Value, RpcFailure> { panic!("no recover") };
    let mut finish = |_id: &str, _r: &RunResult, _j: &Map<String, Value>| panic!("no finish");
    let warnings = RefCell::new(Vec::new());
    let mut warn = |p: &Path, m: &str| warnings.borrow_mut().push((p.to_path_buf(), m.to_owned()));
    let mut deps = reconcile_deps(
        false, true, &live, &execution, &get_job, &mut pause, &mut resume, &mut recover,
        &mut finish, &mut warn,
    );
    hermes_cron::scheduler_authority::reconcile_pending(dir.path(), &mut deps);
    assert_eq!(warnings.borrow().len(), 1);
    assert_eq!(warnings.borrow()[0].0, path);
    assert_eq!(warnings.borrow()[0].1, "cron journal identity conflict");
    assert_eq!(fs::read(&path).unwrap(), before);
}
