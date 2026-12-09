//! Upstream-derived parity tests for `terminal_backends.process_registry`
//! @ a6d60ed. Every spawn is a real local process with its own session.
//!
//! checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hermes_tools::terminal::process_registry::{
    format_uptime_short, output_tail, ProcessRegistry, ProcessSession, SpawnOptions,
};

fn sh(script: &str) -> Vec<String> {
    vec![
        String::from("/bin/sh"),
        String::from("-c"),
        script.to_owned(),
    ]
}

fn options(task_id: &str, session_key: &str) -> SpawnOptions {
    let mut options = SpawnOptions {
        task_id: task_id.to_owned(),
        session_key: session_key.to_owned(),
        ..SpawnOptions::default()
    };
    options
        .env
        .push((String::from("PATH"), String::from("/usr/bin:/bin")));
    options
}

fn spawn(registry: &ProcessRegistry, script: &str, options: SpawnOptions) -> Arc<ProcessSession> {
    let cwd: PathBuf = std::env::current_dir().expect("cwd");
    registry
        .spawn_local(&sh(script), &cwd, options)
        .expect("spawn")
}

#[test]
fn uptime_format_matches_upstream() {
    assert_eq!(format_uptime_short(0), "0s");
    assert_eq!(format_uptime_short(59), "59s");
    assert_eq!(format_uptime_short(60), "1m 0s");
    assert_eq!(format_uptime_short(3661), "1h 1m");
    assert_eq!(format_uptime_short(-5), "0s");
}

#[test]
fn output_tail_counts_characters_not_bytes() {
    assert_eq!(output_tail("hello 世界 🌍", 3), "界 🌍");
    assert_eq!(output_tail("abc", 0), "");
    assert_eq!(output_tail("abc", 10), "abc");
}

#[test]
fn empty_argv_and_unknown_id_are_typed() {
    let cwd = std::env::current_dir().expect("cwd");
    let registry = ProcessRegistry::new();
    assert!(registry
        .spawn_local(&[], &cwd, SpawnOptions::default())
        .is_err());
    let missing = registry.poll("proc_missing", false);
    assert_eq!(missing["status"].as_str(), Some("not_found"));
    assert_eq!(
        missing["error"].as_str(),
        Some("No process with ID proc_missing")
    );
}

#[test]
fn wait_reports_exit_code_and_completion_output() {
    let registry = ProcessRegistry::new();
    let session = spawn(&registry, "printf ready; exit 7", options("t-wait", ""));
    let result = registry.wait(session.id(), Some(Duration::from_secs(5)));

    assert_eq!(result["status"].as_str(), Some("exited"));
    assert_eq!(result["exit_code"].as_i64(), Some(7));
    assert_eq!(result["output"].as_str(), Some("ready"));
    assert_eq!(result["completion_reason"].as_str(), Some("exited"));
    let snapshot = session.snapshot();
    assert!(snapshot.exited);
    assert!(snapshot.exit_code.is_some());
    assert_eq!(registry.count_running(), 0);
}

#[test]
fn completion_output_carries_the_cut_marker() {
    let registry = ProcessRegistry::new();
    let mut opts = options("t-cut", "");
    opts.completion_output_chars = 4;
    let session = spawn(&registry, "printf 0123456789", opts);
    let result = registry.wait(session.id(), Some(Duration::from_secs(5)));

    assert_eq!(result["output"].as_str(), Some("6789"));
    assert_eq!(result["output_cut"].as_i64(), Some(6));
    assert_eq!(session.snapshot().total_output_chars, 10);
}

#[test]
fn late_output_is_dropped_after_exit() {
    let registry = ProcessRegistry::new();
    let session = spawn(&registry, "printf done", options("t-late", ""));
    let result = registry.wait(session.id(), Some(Duration::from_secs(5)));
    assert_eq!(result["status"].as_str(), Some("exited"));

    assert!(!session.append_output_if_running("late"));
    assert_eq!(session.snapshot().output_buffer, "done");
}

#[test]
fn timeout_keeps_partial_output_and_kill_reports_killed() {
    let registry = ProcessRegistry::new();
    let session = spawn(&registry, "printf tick; sleep 30", options("t-timeout", ""));
    let timed_out = registry.wait(session.id(), Some(Duration::from_secs(1)));

    assert_eq!(timed_out["status"].as_str(), Some("timeout"));
    assert_eq!(timed_out["process_running"].as_bool(), Some(true));
    assert!(timed_out["output"].as_str().unwrap_or("").contains("tick"));
    assert_eq!(registry.count_running(), 1);

    registry.set_notify_on_complete(session.id(), true);
    let killed = registry.kill_process(session.id(), "process.kill", true);
    assert_eq!(killed["status"].as_str(), Some("killed"));
    assert_eq!(killed["exit_code"].as_i64(), Some(-15));
    assert_eq!(killed["completion_reason"].as_str(), Some("killed"));
    assert_eq!(killed["termination_source"].as_str(), Some("process.kill"));
    assert!(registry.unread_completions_owned_by("t-timeout").is_empty());
}

#[test]
fn prefix_lookup_and_ownership_transfer() {
    let registry = ProcessRegistry::new();
    let session = spawn(&registry, "sleep 30", options("t-owner-a", "s1"));
    let id = session.id().to_owned();
    let prefix = &id[..10];
    assert_eq!(
        registry.get(prefix).map(|s| s.id().to_owned()),
        Some(id.clone())
    );

    assert!(registry.transfer_ownership(
        &id,
        "t-owner-a",
        "t-owner-b",
        "t-owner-b",
        "s2",
        "handed over",
    ));
    assert!(!registry.has_active_processes("t-owner-a"));
    assert!(registry.has_active_processes("t-owner-b"));
    assert_eq!(session.snapshot().handoff_note, "handed over");

    assert_eq!(
        registry.kill_process(&id, "process.kill", true)["status"].as_str(),
        Some("killed")
    );
    assert!(!registry.transfer_ownership(&id, "t-owner-b", "t-owner-c", "t-owner-c", "s3", "",));
}

#[test]
fn list_sessions_surfaces_session_scoped_entries() {
    let registry = ProcessRegistry::new();
    let own = spawn(&registry, "sleep 30", options("t-list-a", "shared"));
    let other = spawn(&registry, "sleep 30", options("t-list-b", "shared"));
    let entries = registry.list_sessions(Some("t-list-a"), Some("shared"));

    assert_eq!(entries.len(), 2);
    let flagged = entries
        .iter()
        .find(|entry| entry["session_id"] == other.id())
        .expect("other task surfaced");
    assert_eq!(flagged["session_scoped"].as_bool(), Some(true));
    assert!(entries
        .iter()
        .find(|entry| entry["session_id"] == own.id())
        .and_then(|entry| entry.get("session_scoped"))
        .is_none());

    registry.kill_all(None, &BTreeSet::new(), "kill_all", false);
    assert_eq!(registry.count_running(), 0);
}

#[test]
fn read_log_paginates_from_head_or_tail() {
    let registry = ProcessRegistry::new();
    let session = spawn(&registry, "printf 'a\\nb\\nc\\n'", options("t-log", ""));
    let result = registry.wait(session.id(), Some(Duration::from_secs(5)));
    assert_eq!(result["status"].as_str(), Some("exited"));

    let tail = registry.read_log(session.id(), None, 2);
    assert_eq!(tail["output"].as_str(), Some("b\nc"));
    assert_eq!(tail["total_lines"].as_i64(), Some(3));
    assert_eq!(tail["showing"].as_str(), Some("2 lines"));

    let head = registry.read_log(session.id(), Some(0), 2);
    assert_eq!(head["output"].as_str(), Some("a\nb"));
}

#[test]
fn kill_started_since_spares_the_baseline() {
    let registry = ProcessRegistry::new();
    let baseline_session = spawn(&registry, "sleep 30", options("t-baseline", ""));
    let baseline = registry.snapshot_running_ids("t-baseline");
    let new_session = spawn(&registry, "sleep 30", options("t-baseline", ""));

    let killed = registry.kill_started_since("t-baseline", &baseline, "agent_close");
    assert_eq!(killed, 1);
    assert_eq!(registry.snapshot_running_ids("t-baseline").len(), 1);
    assert!(registry.get(new_session.id()).unwrap().snapshot().exited);
    assert!(
        !registry
            .get(baseline_session.id())
            .unwrap()
            .snapshot()
            .exited
    );

    registry.kill_all(None, &BTreeSet::new(), "kill_all", false);
}
