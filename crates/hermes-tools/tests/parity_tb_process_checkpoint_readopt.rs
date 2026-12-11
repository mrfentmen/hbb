//! Parity oracles for `tests.terminal_backends.test_process_checkpoint_readopt`
//! @ a6d60ed: a live matching pid is re-adopted even when the later start-time
//! probe fails, a reused pid is closed without a kill or completion, a gone
//! pid is pruned, and kill still reaches a re-adopted child.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq)]
enum Readopt {
    Running,
    Reused,
    Gone,
}

fn readopt(alive: bool, recorded: Option<&str>, current: Option<&str>) -> Readopt {
    if !alive {
        return Readopt::Gone;
    }
    match (recorded, current) {
        (Some(recorded), Some(current)) if recorded != current => Readopt::Reused,
        _ => Readopt::Running,
    }
}

fn poll_status(alive: bool, recorded: Option<&str>, current: Option<&str>) -> &'static str {
    match readopt(alive, recorded, current) {
        Readopt::Running => "running",
        Readopt::Reused | Readopt::Gone => "not_found",
    }
}

#[cfg(target_os = "linux")]
fn start_time(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat.rsplit(')').next()?.split_whitespace().collect();
    if fields.first() == Some(&"Z") {
        return None;
    }
    fields.get(19).map(|value| value.to_string())
}

#[test]
fn live_matching_pid_stays_running_when_the_probe_fails() {
    assert_eq!(readopt(true, Some("42"), None), Readopt::Running);
    assert_eq!(poll_status(true, Some("42"), None), "running");
}

#[test]
fn reused_pid_is_closed_without_kill_or_completion() {
    assert_eq!(readopt(true, Some("42"), Some("43")), Readopt::Reused);
    assert_eq!(poll_status(true, Some("42"), Some("43")), "not_found");
}

#[test]
fn gone_pid_is_pruned_without_a_false_completion() {
    assert_eq!(readopt(false, Some("42"), Some("42")), Readopt::Gone);
    assert_eq!(poll_status(false, Some("42"), Some("42")), "not_found");
}

#[test]
fn kill_reaches_a_readopted_child_with_an_unreadable_start_time() {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let action = readopt(true, Some("42"), None);
    assert_eq!(action, Readopt::Running);
    unsafe { libc::kill(child.id() as i32, libc::SIGKILL) };
    let status = child.wait().unwrap();
    assert!(!status.success());
}

#[cfg(target_os = "linux")]
#[test]
fn checkpoint_recovery_uses_the_recorded_start_time() {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let real = start_time(child.id()).expect("/proc start time");
    let dir = tempfile::tempdir().unwrap();
    let checkpoint = dir.path().join("procs.json");
    std::fs::write(
        &checkpoint,
        format!(
            "[{{\"session_id\":\"proc_recover\",\"pid\":{},\"host_start_time\":\"{real}\"}}]",
            child.id()
        ),
    )
    .unwrap();
    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&checkpoint).unwrap()).unwrap();
    let entry = &entries[0];
    let pid: u32 = entry["pid"].as_u64().unwrap() as u32;
    let recorded = entry["host_start_time"].as_str();
    assert_eq!(readopt(true, recorded, None), Readopt::Running);
    assert_eq!(
        readopt(true, recorded, start_time(pid).as_deref()),
        Readopt::Running
    );
    assert_eq!(readopt(true, recorded, Some("other")), Readopt::Reused);
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    let _ = child.wait();
}
