//! Rust parity tests for `agent/redact_hermes_home.py` @ a6d60ed.
//!
//! Oracle: `tests/tools/test_hosted_host_disclosure.py` lines 109–128 — a
//! local `config.yaml` under the active Hermes home is a secret file and a
//! sibling one is not; a hosted read judges the sandbox path as written and
//! never resolves it on this host.
//!
//! TIER: unit — filesystem-backed home resolution and lexical hosted paths.
//! PARITY: `agent/redact_hermes_home.py::_is_under_hermes_home` @ a6d60ed.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_agent::redact_hermes_home::is_under_hermes_home;
use parking_lot::Mutex;
use tempfile::TempDir;

// HERMES_HOME is process-global; every test that sets it holds this lock.
static ENV_MUTEX: Mutex<()> = Mutex::new(());

struct HomeEnv(Option<OsString>);

impl HomeEnv {
    fn set(path: &Path) -> Self {
        let previous = std::env::var_os("HERMES_HOME");
        unsafe { std::env::set_var("HERMES_HOME", path) };
        Self(previous)
    }
}

impl Drop for HomeEnv {
    fn drop(&mut self) {
        match &self.0 {
            Some(value) => unsafe { std::env::set_var("HERMES_HOME", value) },
            None => unsafe { std::env::remove_var("HERMES_HOME") },
        }
    }
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn local_config_under_active_home_is_recognized() {
    let _lock = ENV_MUTEX.lock();
    let td = TempDir::new().expect("tempdir");
    // Hosted paths are judged as written, so use the physical temp path: on
    // macOS TempDir can sit behind a symlink that a resolved home would drop.
    let tmp = fs::canonicalize(td.path()).expect("canonical tempdir");
    let home = tmp.join("hermes");
    fs::create_dir_all(&home).expect("home");
    let _env = HomeEnv::set(&home);

    assert!(is_under_hermes_home(&path_str(&home.join("config.yaml")), false));
    assert!(is_under_hermes_home(
        &path_str(&home.join("nested/config.yaml")),
        false
    ));
    assert!(!is_under_hermes_home(
        &path_str(&tmp.join("elsewhere/config.yaml")),
        false
    ));
    // A component boundary, not a raw string prefix of the home directory.
    assert!(!is_under_hermes_home(
        &path_str(&tmp.join("hermes-other/config.yaml")),
        false
    ));
}

#[test]
fn active_profile_home_and_root_are_both_recognized() {
    let _lock = ENV_MUTEX.lock();
    let td = TempDir::new().expect("tempdir");
    let tmp = fs::canonicalize(td.path()).expect("canonical tempdir");
    let root = tmp.join("root");
    let active = root.join("profiles").join("coder");
    fs::create_dir_all(&active).expect("profile home");
    let _env = HomeEnv::set(&active);

    assert!(is_under_hermes_home(
        &path_str(&active.join("config.yaml")),
        false
    ));
    assert!(is_under_hermes_home(
        &path_str(&root.join("config.yaml")),
        false
    ));
    assert!(!is_under_hermes_home(
        &path_str(&tmp.join("elsewhere/config.yaml")),
        false
    ));
}

#[test]
fn hosted_paths_are_normpathed_lexically() {
    let _lock = ENV_MUTEX.lock();
    let td = TempDir::new().expect("tempdir");
    let tmp = fs::canonicalize(td.path()).expect("canonical tempdir");
    let home = tmp.join("hermes");
    fs::create_dir_all(&home).expect("home");
    let _env = HomeEnv::set(&home);

    // `..` is resolved as text; no stat of a sandbox directory on this host.
    assert!(is_under_hermes_home(
        &path_str(&home.join("app/../config.yaml")),
        true
    ));
    assert!(!is_under_hermes_home(
        &path_str(&home.join("../elsewhere/config.yaml")),
        true
    ));
    // A relative sandbox path cannot sit under an absolute home.
    assert!(!is_under_hermes_home("config.yaml", true));
}

#[cfg(unix)]
#[test]
fn hosted_judges_as_written_while_local_resolves_the_symlink() {
    let _lock = ENV_MUTEX.lock();
    let td = TempDir::new().expect("tempdir");
    let tmp = fs::canonicalize(td.path()).expect("canonical tempdir");
    let home = tmp.join("hermes");
    let outside = tmp.join("outside");
    fs::create_dir_all(&home).expect("home");
    fs::create_dir_all(&outside).expect("outside");
    let _env = HomeEnv::set(&home);

    std::os::unix::fs::symlink(&outside, home.join("link")).expect("symlink");
    let in_sandbox = path_str(&home.join("link/config.yaml"));

    // The sandbox path is under the Hermes home as written.
    assert!(is_under_hermes_home(&in_sandbox, true));
    // On this host the same path leaves the home through the link.
    assert!(!is_under_hermes_home(&in_sandbox, false));
}

#[test]
fn resolve_errors_return_false() {
    let _lock = ENV_MUTEX.lock();
    let td = TempDir::new().expect("tempdir");
    let tmp = fs::canonicalize(td.path()).expect("canonical tempdir");
    let home = tmp.join("hermes");
    fs::create_dir_all(&home).expect("home");
    let _env = HomeEnv::set(&home);

    // Python's realpath raises ValueError on an embedded NUL; the guard
    // returns false rather than propagating it into the command scan.
    let mut invalid = path_str(&home.join("config.yaml"));
    invalid.push('\0');
    assert!(!is_under_hermes_home(&invalid, false));
}
