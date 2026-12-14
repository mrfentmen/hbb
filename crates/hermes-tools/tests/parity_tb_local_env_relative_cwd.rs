//! Rust parity for `tests.terminal_backends.test_local_env_relative_cwd` @ a6d60ed.
//!
//! Upstream `_resolve_local_initial_cwd` resolves a relative cwd against the
//! parent process directory. Rust binds that parent to a `Sandbox` root and
//! carries the result in `TerminalConfig`: the observable contract is the
//! same, a relative cwd resolves to an absolute directory and the child
//! command runs there.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_tools::guard::Sandbox;
use hermes_tools::terminal::{run, TerminalConfig};

fn config(root: &Path, cwd: PathBuf) -> TerminalConfig {
    let sandbox = Sandbox::new(root).expect("sandbox root");
    let mut config = TerminalConfig::new(sandbox, cwd);
    config.timeout = Duration::from_secs(5);
    config
}

#[test]
fn relative_initial_cwd_resolves_from_parent() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let project = tmp.path().join("hermes-agent");
    fs::create_dir(&project).expect("project dir");

    let sandbox = Sandbox::new(tmp.path()).expect("sandbox");
    assert_eq!(
        sandbox.resolve(Path::new("hermes-agent")).expect("resolve"),
        fs::canonicalize(&project).expect("canonical project")
    );
}

#[cfg(unix)]
#[test]
fn local_environment_keeps_existing_relative_child_cwd() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let project = tmp.path().join("hermes-agent");
    fs::create_dir(&project).expect("project dir");

    let config = config(tmp.path(), PathBuf::from("hermes-agent"));
    let argv = vec![String::from("/bin/pwd")];
    let output = run(&argv, &config).expect("pwd runs in resolved relative cwd");

    assert_eq!(output.code, Some(0));
    let seen = String::from_utf8(output.stdout).expect("utf8 pwd");
    assert_eq!(
        seen.trim(),
        fs::canonicalize(&project)
            .expect("canonical project")
            .to_string_lossy()
            .as_ref()
    );
}
