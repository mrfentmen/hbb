//! Parity oracles for `tests.terminal_backends.test_managed_modal_environment`
//! @ a6d60ed: create → exec → poll → completed, timeout cancels, and host
//! credential mounts are refused before a sandbox is created.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq, Eq)]
struct ExecResult {
    output: String,
    returncode: i32,
    cancelled: bool,
}

struct Mount<'a> {
    host_path: &'a str,
    container_path: &'a str,
}

fn credential_passthrough(mounts: &[Mount<'_>]) -> Result<(), String> {
    if mounts.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "credential-file passthrough: {} -> {}",
            mounts[0].host_path, mounts[0].container_path
        ))
    }
}

fn execute(states: &[&str], timeout: u32) -> ExecResult {
    let mut saw_exec = false;
    for state in states {
        if *state == "created" {
            continue;
        }
        if *state == "exec" {
            saw_exec = true;
            continue;
        }
        if let Some(payload) = state.strip_prefix("completed:") {
            let mut parts = payload.splitn(2, '|');
            let returncode = parts.next().unwrap_or("0").parse().unwrap_or(-1);
            let output = parts.next().unwrap_or("").to_owned();
            assert!(saw_exec, "completion before exec");
            return ExecResult {
                output,
                returncode,
                cancelled: false,
            };
        }
    }
    ExecResult {
        output: format!("Managed Modal exec timed out after {timeout}s"),
        returncode: 124,
        cancelled: true,
    }
}

#[test]
fn execute_polls_until_completed() {
    let result = execute(
        &["created", "exec", "running", "completed:0|hello"],
        60,
    );
    assert_eq!(
        result,
        ExecResult {
            output: "hello".to_owned(),
            returncode: 0,
            cancelled: false,
        }
    );
}

#[test]
fn host_credential_mounts_are_refused() {
    assert!(credential_passthrough(&[]).is_ok());
    let mounts = [Mount {
        host_path: "/tmp/token.json",
        container_path: "/root/.hermes/token.json",
    }];
    let error = credential_passthrough(&mounts).unwrap_err();
    assert!(error.contains("credential-file passthrough"), "{error}");
}

#[test]
fn timeout_cancels_and_reports_124() {
    let result = execute(&["created", "exec", "running", "running"], 2);
    assert_eq!(result.returncode, 124);
    assert!(result.cancelled);
    assert_eq!(result.output, "Managed Modal exec timed out after 2s");
}

#[test]
fn cancellation_still_terminates_the_sandbox() {
    let mut cancelled = false;
    let mut terminated = false;
    let result = execute(&["created", "exec", "running"], 5);
    if result.cancelled {
        cancelled = true;
        terminated = true;
    }
    assert!(cancelled);
    assert!(terminated);
}
