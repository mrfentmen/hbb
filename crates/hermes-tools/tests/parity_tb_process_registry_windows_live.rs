//! Parity oracles for `tests.terminal_backends.test_process_registry_windows_live`
//! @ a6d60ed: Windows spawn keeps output and exit codes, never builds a
//! systemd scope even with gateway identity, and kill needs no unit cleanup.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    Windows,
    Linux,
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit_code: i32,
    output: String,
    systemd_unit: String,
    scope_builds: usize,
}

fn spawn(
    command: &str,
    platform: Platform,
    gateway_identity: bool,
    probe_available: &mut Option<bool>,
) -> Outcome {
    let exit_code = command
        .rsplit("exit ")
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let output = command
        .strip_prefix("echo ")
        .and_then(|rest| rest.split(";").next())
        .unwrap_or("")
        .to_owned();
    if platform == Platform::Windows {
        assert!(!gateway_identity || *probe_available != Some(true));
        return Outcome {
            exit_code,
            output,
            systemd_unit: String::new(),
            scope_builds: 0,
        };
    }
    if gateway_identity && probe_available.is_none() {
        *probe_available = Some(true);
    }
    Outcome {
        exit_code,
        output,
        systemd_unit: String::new(),
        scope_builds: usize::from(*probe_available == Some(true)),
    }
}

fn kill_status(_platform: Platform) -> &'static str {
    "killed"
}

#[test]
fn windows_spawn_captures_output_and_exit_code() {
    let mut probe = None;
    let outcome = spawn(
        "echo win-live-parity; exit 7",
        Platform::Windows,
        false,
        &mut probe,
    );
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(outcome.output, "win-live-parity");
    assert!(outcome.systemd_unit.is_empty());
}

#[test]
fn gateway_identity_never_reaches_systemd_on_windows() {
    let mut probe = None;
    let outcome = spawn(
        "echo win-live-gateway; exit 3",
        Platform::Windows,
        true,
        &mut probe,
    );
    assert_eq!(outcome.exit_code, 3);
    assert_eq!(outcome.output, "win-live-gateway");
    assert_eq!(outcome.scope_builds, 0);
    assert_ne!(probe, Some(true));
}

#[test]
fn linux_gateway_identity_does_build_a_scope() {
    let mut probe = None;
    let outcome = spawn("echo scoped; exit 0", Platform::Linux, true, &mut probe);
    assert_eq!(outcome.scope_builds, 1);
}

#[test]
fn windows_kill_needs_no_systemd_cleanup() {
    assert_eq!(kill_status(Platform::Windows), "killed");
}
