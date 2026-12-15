//! Parity tests for `terminal_backends.process_registry_checkpoint` @ a6d60ed.
//!
//! Upstream contracts covered: atomic checkpoint writes with inline-credential
//! redaction, worker handoff preservation under the file lock, hosted-writer
//! no-op, and PID-safe recovery (running / reused / gone, log-backed adoption,
//! watcher re-enqueue, unreaped systemd scope retention). Real temp files are
//! used; only the three `ProcessRegistry` seams are scripted.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use hermes_tools::process_registry_checkpoint::{
    adoptable_log, CheckpointEnv, CheckpointPolicy, HostFate, ProcessCheckpoint,
};
use serde_json::{json, Value};

#[derive(Default)]
struct ScriptedPolicy {
    starts: RefCell<HashMap<u64, i64>>,
    fates: RefCell<HashMap<u64, HostFate>>,
    stops: RefCell<Vec<String>>,
    stop_results: RefCell<HashMap<String, bool>>,
}

impl ScriptedPolicy {
    fn with_start(self, pid: u64, start: i64) -> Self {
        self.starts.borrow_mut().insert(pid, start);
        self
    }

    fn with_fate(self, pid: u64, fate: HostFate) -> Self {
        self.fates.borrow_mut().insert(pid, fate);
        self
    }

    fn with_stop(self, unit: &str, ok: bool) -> Self {
        self.stop_results.borrow_mut().insert(unit.to_string(), ok);
        self
    }
}

impl CheckpointPolicy for ScriptedPolicy {
    fn safe_host_start_time(&self, pid: u64) -> Option<i64> {
        self.starts.borrow().get(&pid).copied()
    }

    fn detached_host_fate(&self, pid: Option<u64>, _expected_start: Option<i64>) -> HostFate {
        pid.and_then(|pid| self.fates.borrow().get(&pid).copied())
            .unwrap_or(HostFate::Gone)
    }

    fn stop_systemd_unit(&self, unit: &str) -> bool {
        self.stops.borrow_mut().push(unit.to_string());
        self.stop_results
            .borrow()
            .get(unit)
            .copied()
            .unwrap_or(true)
    }
}

fn env_for(dir: &Path, hosted: bool) -> CheckpointEnv {
    CheckpointEnv {
        path: dir.join("processes.json"),
        output_dir: dir.join("logs/process-output"),
        hosted,
        owner_pid: 4242,
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn ids(rows: &[Value]) -> HashSet<String> {
    rows.iter()
        .map(|row| row["session_id"].as_str().unwrap().to_string())
        .collect()
}

fn rows(value: &Value) -> Vec<Value> {
    value.as_array().unwrap().clone()
}

#[test]
fn write_redacts_backfills_and_keeps_only_live_worker_handoffs() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path(), false);
    std::fs::create_dir_all(&env.output_dir).unwrap();
    let worker_log = env.output_dir.join("proc_worker.log");
    let dead_log = env.output_dir.join("proc_dead.log");
    let exited_log = env.output_dir.join("proc_exited.log");
    for log in [&worker_log, &dead_log, &exited_log] {
        std::fs::write(log, b"serving\n").unwrap();
    }
    std::fs::write(exited_log.with_extension("exit"), b"0\n").unwrap();
    let on_disk = json!([
        {"session_id": "proc_worker", "output_log": worker_log.to_str().unwrap(), "pid": 700, "host_start_time": 100},
        {"session_id": "proc_dead", "output_log": dead_log.to_str().unwrap(), "pid": 900, "host_start_time": 100},
        {"session_id": "proc_exited", "output_log": exited_log.to_str().unwrap(), "pid": 800},
        {"session_id": "proc_finished", "command": "done", "pid": 555}
    ]);
    std::fs::write(&env.path, serde_json::to_string(&on_disk).unwrap()).unwrap();

    let policy = ScriptedPolicy::default()
        .with_start(111, 100)
        .with_fate(700, HostFate::Running)
        .with_fate(900, HostFate::Gone);
    let mut checkpoint = ProcessCheckpoint::new(env);
    checkpoint.track_running(json!({
        "id": "proc_owner",
        "command": "curl -H 'Authorization: Bearer sk-secret1234567890' http://x",
        "pid": 111,
        "pid_scope": "host",
        "host_start_time": null,
        "task_id": "t1",
        "exited": false,
    }));
    checkpoint.track_running(json!({"session_id": "proc_gone_local", "exited": true}));
    checkpoint.track_running(json!({"session_id": "proc_sandbox", "sandbox_key": "agent-a"}));
    checkpoint.mark_finished("proc_finished");

    let extra = json!([
        {"session_id": "proc_owner", "command": "duplicate"},
        {"session_id": "proc_extra", "command": "extra"}
    ]);
    checkpoint
        .write(&policy, extra.as_array().unwrap())
        .unwrap();
    let written = read_json(&checkpoint_path(dir.path()));
    let written = rows(&written);
    assert_eq!(
        ids(&written),
        HashSet::from([
            "proc_owner".to_string(),
            "proc_worker".to_string(),
            "proc_exited".to_string(),
            "proc_extra".to_string(),
        ])
    );
    let owner = written
        .iter()
        .find(|row| row["session_id"].as_str() == Some("proc_owner"))
        .unwrap();
    assert_eq!(
        owner["command"].as_str(),
        Some("curl -H 'Authorization: Bearer [REDACTED]' http://x")
    );
    assert_eq!(owner["host_start_time"].as_i64(), Some(100));
    assert_eq!(owner["owner_pid"].as_u64(), Some(4242));
    assert_eq!(owner["owner_task_id"].as_str(), Some("t1"));
    assert_eq!(owner["output_log"].as_str(), Some(""));
    assert!(
        owner.get("exited").is_none(),
        "only checkpoint fields persist"
    );
    assert!(!serde_json::to_string(&written)
        .unwrap()
        .contains("sk-secret1234567890"));
    assert!(dir.path().join("processes.json.lock").exists());
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|entry| entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".tmp_"))
            .count(),
        0,
        "atomic write leaves no temp file"
    );
}

fn checkpoint_path(dir: &Path) -> std::path::PathBuf {
    dir.join("processes.json")
}

#[test]
fn hosted_writer_never_locks_or_rewrites_the_host_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path(), true);
    std::fs::write(&env.path, b"unchanged").unwrap();
    let mut checkpoint = ProcessCheckpoint::new(env);
    checkpoint.track_running(json!({"session_id": "local", "command": "work"}));
    checkpoint.write(&ScriptedPolicy::default(), &[]).unwrap();
    assert_eq!(
        std::fs::read_to_string(checkpoint_path(dir.path())).unwrap(),
        "unchanged"
    );
    assert!(!dir.path().join("processes.json.lock").exists());
}

#[test]
fn recovery_adopts_live_and_log_backed_sessions_and_skips_bad_fates() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path(), false);
    std::fs::create_dir_all(&env.output_dir).unwrap();
    let log = env.output_dir.join("proc_logged.log");
    std::fs::write(&log, b"still running\n").unwrap();
    let on_disk = json!([
        {"session_id": "live", "command": "server", "pid": 101, "host_start_time": 10, "task_id": "task-live",
         "watcher_interval": 5, "watcher_platform": "telegram", "watcher_chat_id": "c1",
         "session_key": "key-1", "parent_session_id": "parent-1", "notify_on_complete": true},
        {"session_id": "reused", "pid": 102, "host_start_time": 20, "systemd_unit": "reused.scope"},
        {"session_id": "sandbox", "pid": 103, "pid_scope": "sandbox"},
        {"session_id": "nopid", "command": "no pid"},
        {"session_id": "stuck", "pid": 104, "systemd_unit": "stuck.scope"},
        {"session_id": "reaped", "pid": 105, "systemd_unit": "ok.scope"},
        {"session_id": "logged", "pid": 106, "output_log": log.to_str().unwrap(), "host_start_time": 0}
    ]);
    std::fs::write(&env.path, serde_json::to_string(&on_disk).unwrap()).unwrap();

    let policy = ScriptedPolicy::default()
        .with_fate(101, HostFate::Running)
        .with_fate(102, HostFate::Reused)
        .with_fate(104, HostFate::Gone)
        .with_fate(105, HostFate::Gone)
        .with_fate(106, HostFate::Gone)
        .with_stop("stuck.scope", false)
        .with_stop("ok.scope", true);
    let mut checkpoint = ProcessCheckpoint::new(env);
    let recovered = checkpoint.recover(&policy).unwrap();

    let recovered_ids: Vec<&str> = recovered.iter().map(|session| session.id()).collect();
    assert_eq!(recovered_ids, vec!["live", "logged"]);
    let live = &recovered[0];
    assert_eq!(live.entry["detached"].as_bool(), Some(true));
    assert_eq!(live.entry["owner_task_id"].as_str(), Some("task-live"));
    assert_eq!(live.entry["command"].as_str(), Some("server"));
    assert_eq!(
        live.watcher_payload(),
        Some(json!({
            "session_id": "live",
            "check_interval": 5,
            "session_key": "key-1",
            "platform": "telegram",
            "chat_id": "c1",
            "user_id": "",
            "user_name": "",
            "thread_id": "",
            "message_id": "",
            "notify_on_complete": true,
            "parent_session_id": "parent-1",
        }))
    );
    assert!(!live.needs_log_reader());
    assert!(recovered[1].needs_log_reader());
    assert_eq!(recovered[1].entry["output_log"].as_str(), log.to_str());
    assert_eq!(recovered[1].watcher_payload(), None);
    assert_eq!(
        *policy.stops.borrow(),
        vec!["stuck.scope".to_string(), "ok.scope".to_string()],
        "a reused PID is never signalled or reaped"
    );

    let rewritten = read_json(&checkpoint_path(dir.path()));
    assert_eq!(
        ids(&rows(&rewritten)),
        HashSet::from([
            "live".to_string(),
            "logged".to_string(),
            "stuck".to_string(),
        ]),
        "unreaped scope stays for the next startup"
    );
}

#[test]
fn recovery_is_a_noop_for_missing_corrupt_or_already_tracked_entries() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path(), false);
    let policy = ScriptedPolicy::default().with_fate(202, HostFate::Running);
    let mut checkpoint = ProcessCheckpoint::new(env);
    assert!(checkpoint.recover(&policy).unwrap().is_empty());
    assert!(!checkpoint_path(dir.path()).exists());

    std::fs::write(checkpoint_path(dir.path()), b"{ not json").unwrap();
    assert!(checkpoint.recover(&policy).unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(checkpoint_path(dir.path())).unwrap(),
        "{ not json"
    );

    let entry = json!([{"session_id": "tracked", "pid": 202, "command": "already here"}]);
    std::fs::write(
        checkpoint_path(dir.path()),
        format!("\u{feff}{}", serde_json::to_string(&entry).unwrap()),
    )
    .unwrap();
    checkpoint.track_running(json!({"session_id": "tracked", "command": "already here"}));
    assert!(checkpoint.recover(&policy).unwrap().is_empty());
    assert_eq!(rows(&read_json(&checkpoint_path(dir.path()))).len(), 1);

    assert_eq!(
        adoptable_log(
            Some("/elsewhere/proc.log"),
            &dir.path().join("logs/process-output")
        ),
        None
    );
    assert_eq!(
        adoptable_log(Some("proc.txt"), &dir.path().join("logs/process-output")),
        None
    );
}
