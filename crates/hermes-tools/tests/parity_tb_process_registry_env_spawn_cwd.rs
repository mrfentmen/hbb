//! Rust parity for `tests.terminal_backends.test_process_registry_env_spawn_cwd`
//! @ a6d60ed: a launch bound to a terminal environment runs its command in the
//! requested cwd, not the backend's default cwd.
//!
//! Divergence: Rust has no `ProcessRegistry::spawn_via_env` seam. The cwd
//! contract is tested through the production `terminal::run` path, which is
//! where the requested cwd reaches the child. Registry-only behavior stays
//! blocked until that API is ported.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::fs;
use std::time::Duration;

use hermes_tools::guard::Sandbox;
use hermes_tools::terminal::{run, TerminalConfig};

#[cfg(unix)]
#[test]
fn spawn_runs_command_in_requested_cwd() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let default_dir = tmp.path().join("env-default");
    let workdir = tmp.path().join("requested");
    fs::create_dir(&default_dir).expect("default dir");
    fs::create_dir(&workdir).expect("workdir");

    let canonical_workdir = fs::canonicalize(&workdir).expect("canonical workdir");
    let sandbox = Sandbox::new(tmp.path()).expect("sandbox");
    let mut config = TerminalConfig::new(sandbox, canonical_workdir.clone());
    config.timeout = Duration::from_secs(5);

    let argv = vec![String::from("/bin/pwd"), String::from("-P")];
    let output = run(&argv, &config).expect("pwd runs");

    assert_eq!(output.code, Some(0));
    let seen = String::from_utf8(output.stdout).expect("utf8 pwd");
    let seen = seen.trim();
    assert_eq!(seen, canonical_workdir.to_string_lossy().as_ref());
    assert_ne!(
        seen,
        fs::canonicalize(&default_dir)
            .expect("canonical default")
            .to_string_lossy()
            .as_ref()
    );
}
