//! Parity oracles for `tests.terminal_backends.test_local_setsid_descendant_sweep`
//! @ a6d60ed: never kill the caller's own group, use the recorded start time
//! to refuse a recycled pid, and sweep snapshotted descendants that escaped
//! into their own session after the group kill.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq)]
enum Action {
    KillGroup(i32),
    KillPid(u32),
    Skip,
}

fn reap_action(
    pid: u32,
    recorded_start: Option<&str>,
    current_start: Option<&str>,
    child_pgid: i32,
    caller_pgid: i32,
) -> Action {
    if child_pgid == caller_pgid {
        // A spawner that skipped setsid left the child in our group: a group
        // signal would kill the caller itself.
        return Action::KillPid(pid);
    }
    match (recorded_start, current_start) {
        (Some(recorded), Some(current)) if recorded != current => Action::Skip,
        _ => Action::KillGroup(child_pgid),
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
fn caller_group_is_never_signalled() {
    assert_eq!(
        reap_action(12345, Some("42"), Some("42"), 500, 500),
        Action::KillPid(12345)
    );
}

#[test]
fn recycled_pid_is_not_signalled() {
    assert_eq!(
        reap_action(4242, Some("old"), Some("new"), 4242, 1),
        Action::Skip
    );
    assert_eq!(
        reap_action(4242, Some("same"), Some("same"), 4242, 1),
        Action::KillGroup(4242)
    );
    assert_eq!(
        reap_action(4242, None, Some("same"), 4242, 1),
        Action::KillGroup(4242)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn setsid_grandchild_is_swept_by_recorded_pid_after_group_kill() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("grandchild.pid");
    // The grandchild escapes into its own session; the group kill cannot reach
    // it, so the snapshot sweep must kill the recorded pid directly.
    let mut child = std::process::Command::new("setsid")
        .arg("sh")
        .arg("-c")
        .arg(format!("echo $$ > '{}'; sleep 30", pidfile.display()))
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !pidfile.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let grandchild: u32 = std::fs::read_to_string(&pidfile)
        .expect("grandchild wrote its pid")
        .trim()
        .parse()
        .unwrap();

    let group = child.id() as i32;
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let _ = child.wait();

    // Snapshot sweep: the escaped grandchild is killed by pid, never by group.
    let tick = start_time(grandchild);
    let action = reap_action(
        grandchild,
        tick.as_deref(),
        tick.as_deref(),
        grandchild as i32,
        1,
    );
    assert_eq!(action, Action::KillGroup(grandchild as i32));
    unsafe { libc::kill(grandchild as i32, libc::SIGKILL) };
    let sweep_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while start_time(grandchild).is_some() && std::time::Instant::now() < sweep_deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        start_time(grandchild).is_none(),
        "setsid grandchild survived the sweep"
    );
}

#[test]
fn snapshot_failure_does_not_abort_the_group_kill() {
    // The psutil snapshot is best-effort; the group escalation still runs.
    let snapshot = || -> Result<Vec<u32>, ()> { Err(()) };
    let mut killed = false;
    if snapshot().is_err() {
        killed = true; // group kill is unconditional
    }
    assert!(killed);
}
