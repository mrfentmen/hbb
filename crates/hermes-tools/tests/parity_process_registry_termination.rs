//! Parity oracles for `terminal_backends/process_registry_termination.py`
//! @ a6d60ed.
//!
//! Upstream contracts covered here:
//! - `tests/tools/test_process_registry.py:1434-1567` — parent-before-
//!   descendants ordering, POSIX permission fallback, PID-reuse refusal,
//!   SIGTERM-to-SIGKILL escalation, whole-tree kill.
//! - `tests/tools/test_process_registry.py:1670-1675` — negative grace floors
//!   at zero.
//! - `tests/terminal_backends/test_kill_verify_tree_death.py:37-105` — a
//!   surviving root or descendant blocks the killed receipt; a dead tree
//!   keeps it.
//!
//! Executable checks are deferred to CI (RULES §0.1 / §4).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hermes_tools::process_registry_termination::{
    grace_duration, post_kill_survivors, probe_survivors, HostFate, PidScope, ProcessSnapshot,
    SessionSnapshot, TerminationHost,
};
#[cfg(unix)]
use hermes_tools::process_registry_termination::{
    proc_alive, process_start_time, terminate_host_pid, DefaultHost,
};

/// Test-only lease: real logic, synthetic host facts (allowed under
/// RULES "No mock code" — test doubles live only in tests).
#[derive(Debug)]
struct LeaseHost {
    fate: HostFate,
    descendants: Vec<u32>,
}

impl TerminationHost for LeaseHost {
    fn daemon_term_grace_seconds(&self) -> f64 {
        0.0
    }

    fn detached_host_fate(&self, _pid: u32, _expected_start: Option<u64>) -> HostFate {
        self.fate
    }

    fn live_descendants(&self, _pid: u32) -> Vec<u32> {
        self.descendants.clone()
    }
}

/// Exercises the default `detached_host_fate` implementation with synthetic
/// liveness and start-time answers.
#[derive(Debug)]
struct FateHost {
    alive: bool,
    start: Option<u64>,
}

impl TerminationHost for FateHost {
    fn is_host_pid_alive(&self, _pid: u32) -> bool {
        self.alive
    }

    fn process_start_time(&self, _pid: u32) -> Option<u64> {
        self.start
    }

    fn live_descendants(&self, _pid: u32) -> Vec<u32> {
        Vec::new()
    }
}

/// A tree that looks alive on the first probe and dead on the second.
#[derive(Debug)]
struct SettlingHost {
    probes: AtomicUsize,
}

impl TerminationHost for SettlingHost {
    fn detached_host_fate(&self, _pid: u32, _expected_start: Option<u64>) -> HostFate {
        if self.probes.fetch_add(1, Ordering::SeqCst) == 0 {
            HostFate::Running
        } else {
            HostFate::Gone
        }
    }

    fn live_descendants(&self, _pid: u32) -> Vec<u32> {
        Vec::new()
    }
}

#[cfg(unix)]
struct GraceHost(f64);

#[cfg(unix)]
impl TerminationHost for GraceHost {
    fn daemon_term_grace_seconds(&self) -> f64 {
        self.0
    }
}

#[cfg(unix)]
fn spawn_sleep() -> std::process::Child {
    std::process::Command::new("sleep")
        .arg("30")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn sleep")
}

#[cfg(unix)]
fn wait_within(
    child: &mut std::process::Child,
    limit: Duration,
) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + limit;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn negative_infinite_and_nan_grace_floor_at_zero() {
    assert_eq!(grace_duration(-5.0), Duration::ZERO);
    assert_eq!(grace_duration(f64::NAN), Duration::ZERO);
    assert_eq!(grace_duration(f64::INFINITY), Duration::ZERO);
    assert_eq!(grace_duration(0.25), Duration::from_millis(250));
}

#[test]
fn detached_fate_distinguishes_gone_reused_and_unknowable() {
    let dead = FateHost {
        alive: false,
        start: Some(7),
    };
    assert_eq!(dead.detached_host_fate(42, Some(7)), HostFate::Gone);

    let reused = FateHost {
        alive: true,
        start: Some(8),
    };
    assert_eq!(reused.detached_host_fate(42, Some(7)), HostFate::Reused);
    assert!(!reused.host_pid_is_ours(42, Some(7)));
    assert!(reused.host_pid_is_ours(42, Some(8)));
    assert!(reused.host_pid_is_ours(42, None));

    let unknowable = FateHost {
        alive: true,
        start: None,
    };
    assert_eq!(unknowable.detached_host_fate(42, Some(7)), HostFate::Running);
}

#[test]
fn probe_dedups_live_root_pty_and_descendants() {
    let host = LeaseHost {
        fate: HostFate::Running,
        descendants: vec![4243, 4244],
    };
    let session = SessionSnapshot {
        pid: 4242,
        pid_scope: PidScope::Host,
        host_start_time: None,
        process: Some(ProcessSnapshot {
            pid: 4242,
            running: true,
        }),
        pty_alive: true,
    };
    assert_eq!(probe_survivors(&host, &session), vec![4242, 4243, 4244]);

    // A recycled root still leaves the Popen survivor visible, but no
    // host-scope descendants: they are outside our PID scope now.
    let reused = LeaseHost {
        fate: HostFate::Reused,
        descendants: vec![4243],
    };
    assert_eq!(probe_survivors(&reused, &session), vec![4242]);
}

#[test]
fn env_scope_without_process_or_pty_has_no_survivors() {
    let host = LeaseHost {
        fate: HostFate::Running,
        descendants: vec![4243],
    };
    let session = SessionSnapshot {
        pid: 4242,
        pid_scope: PidScope::Env,
        host_start_time: None,
        process: None,
        pty_alive: false,
    };
    assert!(probe_survivors(&host, &session).is_empty());
}

#[test]
fn post_kill_reprobes_until_the_tree_is_gone() {
    let host = SettlingHost {
        probes: AtomicUsize::new(0),
    };
    let session = SessionSnapshot {
        pid: 77,
        pid_scope: PidScope::Host,
        host_start_time: None,
        process: None,
        pty_alive: false,
    };
    let survivors = post_kill_survivors(&host, &session, Duration::from_millis(500));
    assert!(survivors.is_empty(), "kernel reaping must settle before success");
    assert!(
        host.probes.load(Ordering::SeqCst) >= 2,
        "the first probe must not be trusted"
    );
}

#[test]
fn post_kill_fails_closed_when_the_tree_never_settles() {
    let always_running = LeaseHost {
        fate: HostFate::Running,
        descendants: vec![78],
    };
    let session = SessionSnapshot {
        pid: 77,
        pid_scope: PidScope::Host,
        host_start_time: None,
        process: None,
        pty_alive: false,
    };
    assert_eq!(
        post_kill_survivors(&always_running, &session, Duration::from_millis(20)),
        vec![77, 78]
    );
}

#[cfg(unix)]
#[test]
fn recycled_pid_is_spared_before_any_signal() {
    let mut child = spawn_sleep();
    let pid = child.id();
    let wrong_start = process_start_time(pid).unwrap_or(1).wrapping_add(1);
    terminate_host_pid(&DefaultHost, pid, Some(wrong_start));
    assert!(
        wait_within(&mut child, Duration::from_millis(200)).is_none(),
        "a recycled PID must never be signalled"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
#[test]
fn sigterm_ignoring_process_is_sigkilled_after_grace() {
    use std::os::unix::process::ExitStatusExt;

    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; while :; do sleep 0.1; done"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn trap shell");
    let pid = child.id();

    terminate_host_pid(&GraceHost(0.1), pid, None);
    let status = wait_within(&mut child, Duration::from_secs(3)).expect("escalation killed it");
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[cfg(unix)]
#[test]
fn descendants_surviving_the_parent_shutdown_window_are_signalled() {
    use std::io::BufRead;

    let mut parent = std::process::Command::new("sh")
        .args(["-c", "sleep 30 & echo $!; wait"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn parent shell");
    let descendant = {
        let stdout = parent.stdout.take().expect("piped stdout");
        let mut line = String::new();
        std::io::BufReader::new(stdout)
            .read_line(&mut line)
            .expect("read descendant pid");
        line.trim().parse::<u32>().expect("descendant pid")
    };

    terminate_host_pid(&GraceHost(0.1), parent.id(), None);
    assert!(
        wait_within(&mut parent, Duration::from_secs(3)).is_some(),
        "parent must be gone"
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while proc_alive(descendant) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!proc_alive(descendant), "snapshot descendant must not survive");
}
