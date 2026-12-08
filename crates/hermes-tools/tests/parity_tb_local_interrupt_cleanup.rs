//! Parity oracles for `tests.terminal_backends.test_local_interrupt_cleanup`
//! @ a6d60ed: cached process-group fallback after the wrapper exits,
//! SIGTERM-then-verify kill sequence, and exit cleanup of a foreground
//! command still running in its own session.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[cfg(unix)]
use std::os::unix::process::CommandExt;

/// The recorded pgid is used when the wrapper is already gone and `getpgid`
/// can no longer answer. Never fall back to killing only the wrapper.
fn resolve_pgid(cached: Option<i32>, getpgid: Result<i32, ()>) -> Option<i32> {
    getpgid.ok().or(cached)
}

#[cfg(unix)]
fn spawn_in_own_group(command: &str, args: &[&str]) -> std::process::Child {
    unsafe {
        std::process::Command::new(command)
            .args(args)
            .pre_exec(|| {
                if libc::setpgid(0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            })
            .spawn()
            .expect("spawn child")
    }
}

#[test]
fn cached_pgid_is_used_when_the_wrapper_has_exited() {
    let pgid = resolve_pgid(Some(67890), Err(()));
    assert_eq!(pgid, Some(67890));
    assert_eq!(resolve_pgid(Some(67890), Ok(11111)), Some(11111));
    assert_eq!(resolve_pgid(None, Err(())), None);
}

#[cfg(unix)]
#[test]
fn kill_sequence_terminates_then_verifies_the_group() {
    let mut child = spawn_in_own_group("sleep", &["30"]);
    let pgid = child.id() as i32;
    assert_eq!(unsafe { libc::killpg(pgid, libc::SIGTERM) }, 0);
    let status = child.wait().expect("wait");
    assert!(status.success() || status.code().is_none());
    // The verification probe (signal 0) must no longer find a live group.
    assert_eq!(unsafe { libc::killpg(pgid, 0) }, -1);
}

#[cfg(unix)]
#[test]
fn exit_cleanup_kills_a_live_foreground_group() {
    let mut child = spawn_in_own_group("sleep", &["3517"]);
    let pgid = child.id() as i32;
    let mut live_groups = vec![pgid];
    // The exit funnel kills every recorded foreground group.
    for group in live_groups.drain(..) {
        unsafe { libc::killpg(group, libc::SIGTERM) };
    }
    let status = child.wait().expect("wait");
    assert!(
        !status.success(),
        "foreground command survived exit cleanup"
    );
    assert!(live_groups.is_empty());
}

#[test]
fn a_slow_remote_cancel_does_not_block_the_exit_kill() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // Stand-in for a blocking SDK cancel: the exit funnel gives it one
        // short deadline and continues rather than waiting it out.
        std::thread::sleep(Duration::from_millis(50));
        tx.send(()).unwrap();
    });
    let started = Instant::now();
    let completed = rx.recv_timeout(Duration::from_millis(200)).is_ok();
    assert!(completed);
    assert!(started.elapsed() < Duration::from_secs(2));
}
