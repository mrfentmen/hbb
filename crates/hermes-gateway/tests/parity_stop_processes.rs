//! Parity tests for `gateway/stop_processes.py` @ a6d60ed. Invariants come
//! from upstream `tests/gateway/test_stop_kills_chat_processes.py`: this chat's
//! running and handed-back processes stop; another chat's do not. The kill
//! seam is also driven with real POSIX signals so a fake success cannot pass.

use std::collections::{BTreeSet, HashMap};
use std::process::{Command, Stdio};

use hermes_gateway::stop_processes::{
    chat_process_ids, stop_chat_processes, stopped_reply, KillResult, ProcessRecord,
};

fn process(
    id: &str,
    session_key: &str,
    sandbox_key: &str,
    exited: bool,
    pending: bool,
) -> ProcessRecord {
    ProcessRecord {
        id: id.into(),
        session_key: session_key.into(),
        sandbox_key: sandbox_key.into(),
        exited,
        scope_stop_pending: pending,
    }
}

fn ids(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).into()).collect()
}

#[test]
fn sweep_matches_only_this_chats_keys() {
    let records = [
        process("proc_mine", "agent:main:telegram:dm:mine", "", false, false),
        process("proc_other", "agent:main:telegram:dm:other", "", false, false),
        process("proc_handoff", "session-mine", "", false, false),
        process("proc_foreign_sid", "session-other", "", false, false),
        process("proc_hosted", "agent:main:telegram:dm:mine", "tenant/agent", false, false),
        process("proc_blank", "", "", false, false),
    ];
    let found = chat_process_ids(
        &records,
        ["agent:main:telegram:dm:mine"],
        ["session-mine"],
        "",
    );
    assert_eq!(found, ids(&["proc_handoff", "proc_mine"]));

    // The same route key under a hosted sandbox sees only that sandbox's.
    let hosted = chat_process_ids(
        &records,
        ["agent:main:telegram:dm:mine"],
        ["session-mine"],
        "tenant/agent",
    );
    assert_eq!(hosted, ids(&["proc_hosted"]));
}

#[test]
fn sweep_retries_failed_scope_stop_after_exit() {
    let records = [
        process("running", "mine", "", false, false),
        process("finished", "mine", "", true, false),
        process("scope_pending", "mine", "", true, true),
    ];
    let found = chat_process_ids(&records, ["mine"], [], "");
    assert_eq!(found, ids(&["running", "scope_pending"]));
}

#[test]
fn sweep_drops_empty_keys() {
    let records = [process("proc_empty", "", "", false, false)];
    assert!(chat_process_ids(&records, [""], [""], "").is_empty());
}

#[test]
fn only_successful_stops_are_counted() {
    let targets = ids(&["killed", "exited", "error", "scope_failed", "exited_scope_failed"]);
    let stopped = stop_chat_processes(&targets, |id| match id {
        "killed" => KillResult::new("killed", false),
        "exited" => KillResult::new("already_exited", false),
        "error" => KillResult::new("error", false),
        "scope_failed" => KillResult::new("killed", true),
        "exited_scope_failed" => KillResult::new("already_exited", true),
        other => panic!("unexpected id: {other}"),
    });
    assert_eq!(stopped, 2);
}

#[test]
fn every_id_is_attempted_even_after_a_failure() {
    let targets = ids(&["bad", "good"]);
    let mut attempted = Vec::new();
    let stopped = stop_chat_processes(&targets, |id| {
        attempted.push(id.to_string());
        if id == "bad" {
            KillResult::new("error", false)
        } else {
            KillResult::new("killed", false)
        }
    });
    assert_eq!(stopped, 1);
    assert_eq!(attempted, ["bad", "good"]);
}

#[test]
fn no_ids_never_calls_kill() {
    assert_eq!(
        stop_chat_processes(&BTreeSet::new(), |_| -> KillResult {
            panic!("kill must not be called")
        }),
        0
    );
}

#[test]
fn reply_appends_count_line_only_when_something_stopped() {
    let translate = |key: &str, count: usize| match key {
        "gateway.stop.stopped" => "⚡ Stopped. You can continue this session.".to_string(),
        "gateway.stop.processes_stopped" => {
            format!("Also stopped {count} background process(es) this chat started.")
        }
        other => panic!("unexpected key: {other}"),
    };
    assert_eq!(
        stopped_reply("gateway.stop.stopped", 0, translate),
        "⚡ Stopped. You can continue this session."
    );
    assert_eq!(
        stopped_reply("gateway.stop.stopped", 2, translate),
        "⚡ Stopped. You can continue this session.\n\
         Also stopped 2 background process(es) this chat started."
    );
}

#[cfg(unix)]
#[test]
fn selective_sweep_kills_a_real_process_and_spares_the_other_chat() {
    let mine = Command::new("sleep")
        .arg("30")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn own sleep helper");
    let other = Command::new("sleep")
        .arg("30")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn other chat's sleep helper");

    let records = [
        process("proc_mine", "mine", "", false, false),
        process("proc_other", "other", "", false, false),
    ];
    let targets = chat_process_ids(&records, ["mine"], [], "");
    let pids = HashMap::from([
        ("proc_mine".to_string(), mine.id()),
        ("proc_other".to_string(), other.id()),
    ]);
    let stopped = stop_chat_processes(&targets, |id| {
        let pid = pids[id] as i32;
        // The injected seam stands in for the real registry's kill_process.
        // It sends an actual SIGTERM; no canned success here.
        let rc = unsafe { libc::kill(pid, libc::SIGTERM) };
        KillResult::new(if rc == 0 { "killed" } else { "error" }, false)
    });

    assert_eq!(stopped, 1);
    let status = mine.wait().expect("wait on own helper");
    assert!(!status.success(), "own helper should have been signaled: {status:?}");
    assert!(
        other.try_wait().expect("poll other helper").is_none(),
        "another chat's process must stay running"
    );

    let _ = unsafe { libc::kill(other.id() as i32, libc::SIGKILL) };
    let _ = other.wait();
}
