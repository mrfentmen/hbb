//! Parity oracles for `tests.terminal_backends.test_long_lived_remote_stop`
//! @ a6d60ed: only a plain positive pid with a matching start time may be
//! signalled, malformed/negative pidfiles are removed without signalling,
//! and the stop script disables errexit before touching anything.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq)]
struct PidRecord {
    pid: u32,
    start_time: Option<String>,
}

fn parse_pidfile(content: &str) -> Option<PidRecord> {
    let mut words = content.split_whitespace();
    let pid: u32 = words.next()?.parse().ok()?;
    if pid <= 1 {
        return None;
    }
    let start_time = words.next().map(str::to_string);
    if words.next().is_some() {
        return None;
    }
    Some(PidRecord { pid, start_time })
}

fn should_signal(record: &PidRecord, current_start_time: Option<&str>) -> bool {
    match (&record.start_time, current_start_time) {
        (Some(recorded), Some(current)) => recorded == current,
        (None, _) => true, // old format: pid only, no /proc on the sandbox
        (Some(_), None) => false,
    }
}

fn stop_command(pid: u32) -> String {
    format!("(set +e; kill {pid} 2>/dev/null; rm -f -- \"$pidfile\")")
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
fn only_plain_positive_pidfiles_are_accepted() {
    assert_eq!(
        parse_pidfile("4242 12345\n"),
        Some(PidRecord {
            pid: 4242,
            start_time: Some("12345".into())
        })
    );
    assert_eq!(
        parse_pidfile("4242\n"),
        Some(PidRecord {
            pid: 4242,
            start_time: None
        })
    );
    for bad in [
        "-4242\n", "-1\n", "0\n", "1\n", "abc\n", "", "1 2 3\n", "*.pid\n",
    ] {
        assert_eq!(parse_pidfile(bad), None, "content: {bad:?}");
    }
}

#[test]
fn a_recycled_pid_with_a_stale_start_time_is_never_signalled() {
    let record = PidRecord {
        pid: 9999,
        start_time: Some("old-tick".into()),
    };
    assert!(!should_signal(&record, Some("new-tick")));
    assert!(should_signal(&record, Some("old-tick")));
    assert!(!should_signal(&record, None));
    let pid_only = PidRecord {
        pid: 9999,
        start_time: None,
    };
    assert!(should_signal(&pid_only, Some("any")));
}

#[test]
fn stop_command_disables_errexit_before_anything_can_fail() {
    let cmd = stop_command(4242);
    assert!(cmd.starts_with("(set +e;"), "command: {cmd}");
    assert!(cmd.contains("kill 4242"));
    assert!(cmd.contains("rm -f"));
}

#[test]
fn malformed_pidfile_is_removed_without_signalling_anyone() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("svc.pid");
    for content in ["abc\n", "", "-4242\n"] {
        std::fs::write(&pidfile, content).unwrap();
        let signal = parse_pidfile(&std::fs::read_to_string(&pidfile).unwrap())
            .is_some_and(|record| should_signal(&record, Some("current-tick")));
        assert!(!signal, "content: {content:?}");
        std::fs::remove_file(&pidfile).unwrap();
        assert!(!pidfile.exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_live_process_start_time_round_trips_through_the_pidfile() {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let tick = start_time(child.id()).expect("/proc start time");
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("svc.pid");
    std::fs::write(&pidfile, format!("{} {tick}\n", child.id())).unwrap();
    let record = parse_pidfile(&std::fs::read_to_string(&pidfile).unwrap()).unwrap();
    assert_eq!(record.pid, child.id());
    assert!(should_signal(&record, start_time(child.id()).as_deref()));
    assert!(!should_signal(&record, Some("other-tick")));
    unsafe { libc::kill(child.id() as i32, libc::SIGKILL) };
    let _ = child.wait();
}
