//! Parity oracles for `terminal_backends.local` @ a6d60ed, exercising the
//! real `hermes_tools::local::LocalEnvironment` against bash: atomic login
//! snapshot, persisted exports, cwd marker, timeout with partial output,
//! non-persistent isolation, and the pure helper contracts.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use hermes_tools::local::{
    prepend_shell_init, quote_bash_path, quote_cwd_for_cd, resolve_shell_init_files,
    LocalEnvironment,
};

fn bash_available() -> bool {
    Command::new("bash").arg("--version").output().is_ok()
}

fn session(work: &Path, temp: &Path, persistent: bool) -> LocalEnvironment {
    let env = HashMap::from([(
        "TERMINAL_TEMP_DIR".to_string(),
        temp.to_string_lossy().into_owned(),
    )]);
    LocalEnvironment::with_env(work, 15, env, persistent)
}

#[test]
fn shell_init_helpers_follow_upstream_order_and_quoting() {
    let dir = tempfile::tempdir().unwrap();
    for name in [".profile", ".bash_profile", ".bashrc"] {
        std::fs::write(dir.path().join(name), "export X=1\n").unwrap();
    }
    assert_eq!(
        resolve_shell_init_files(dir.path(), &[], true),
        vec![
            dir.path().join(".profile").to_string_lossy().into_owned(),
            dir.path()
                .join(".bash_profile")
                .to_string_lossy()
                .into_owned(),
            dir.path().join(".bashrc").to_string_lossy().into_owned(),
        ]
    );
    let wrapped = prepend_shell_init("echo hi", &["/tmp/o'malley.sh".to_string()]);
    assert!(wrapped.contains("o'\\''malley"));
    assert!(wrapped.contains("set +e"));
    assert!(wrapped.contains("|| true"));
    assert_eq!(quote_cwd_for_cd("~/"), "$HOME");
    assert_eq!(quote_bash_path("/tmp/a b"), "'/tmp/a b'");
}

#[test]
fn temp_dir_honors_terminal_temp_dir() {
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let session = session(work.path(), temp.path(), true);
    assert_eq!(session.get_temp_dir(), temp.path());
}

#[cfg(unix)]
#[test]
fn snapshot_is_atomic_private_and_markers_are_unique() {
    if !bash_available() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let first = session(work.path(), temp.path(), true);
    let second = session(work.path(), temp.path(), true);
    assert!(first.snapshot_ready());
    assert_ne!(first.cwd_marker(), second.cwd_marker());
    let script = first.snapshot_bootstrap_script();
    assert!(script.starts_with("umask 077\n"));
    assert!(script.contains("$(mktemp "), "script: {script}");
    assert!(script.contains("mv -f "));
    assert!(!script.contains(&format!("> {}", first.snapshot_path().display())));
    let mode = std::fs::metadata(first.snapshot_path())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    first.cleanup();
    assert!(!first.snapshot_path().exists());
}

#[test]
fn exports_persist_between_commands() {
    if !bash_available() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let mut session = session(work.path(), temp.path(), true);
    let first = session
        .execute(
            "export HERMES_STICKY_ENV=sticky; echo \"first=$HERMES_STICKY_ENV\"",
            Duration::from_secs(10),
        )
        .unwrap();
    assert_eq!(first.returncode, 0, "output: {}", first.output);
    assert!(first.output.contains("first=sticky"), "output: {}", first.output);
    let second = session
        .execute("echo \"second=$HERMES_STICKY_ENV\"", Duration::from_secs(10))
        .unwrap();
    assert_eq!(second.returncode, 0);
    assert!(
        second.output.contains("second=sticky"),
        "output: {}",
        second.output
    );
    session.cleanup();
}

#[test]
fn non_persistent_session_does_not_carry_exports() {
    if !bash_available() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let mut session = session(work.path(), temp.path(), false);
    let first = session
        .execute("export HERMES_EPHEMERAL_ENV=leak", Duration::from_secs(10))
        .unwrap();
    assert_eq!(first.returncode, 0);
    let second = session
        .execute("echo \"seen=${HERMES_EPHEMERAL_ENV-unset}\"", Duration::from_secs(10))
        .unwrap();
    assert!(second.output.contains("seen=unset"), "output: {}", second.output);
    session.cleanup();
}

#[test]
fn cwd_marker_is_stripped_and_updates_the_session() {
    if !bash_available() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let mut session = session(work.path(), temp.path(), true);
    let result = session.execute("pwd -P", Duration::from_secs(10)).unwrap();
    assert_eq!(result.returncode, 0);
    assert!(!result.output.contains(session.cwd_marker()));
    assert_eq!(result.cwd.as_deref(), Some(work.path()));
    assert!(result
        .output
        .trim_end()
        .ends_with(work.path().to_string_lossy().as_ref()));
    session.cleanup();
}

#[test]
fn timeout_returns_124_with_partial_output() {
    if !bash_available() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let mut session = session(work.path(), temp.path(), true);
    let result = session
        .execute(
            "echo 'hello from test' && sleep 30",
            Duration::from_secs(1),
        )
        .unwrap();
    assert_eq!(result.returncode, 124);
    assert!(result.output.contains("hello from test"), "output: {}", result.output);
    assert!(result.output.to_lowercase().contains("timed out"));
    session.cleanup();
}
