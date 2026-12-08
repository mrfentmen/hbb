//! Parity oracles for `skills/research/grounded-citations/scripts/_hermes_home.py`
//! @ a6d60ed (23 LOC, fallback arm).
//!
//! Upstream oracle: `tests/skills/test_grounded_citations_skill.py`
//! (`test_cli_ledger_path_defaults_under_hermes_home` pins `HERMES_HOME` env
//! override; `resolve_ledger_path` falls back to `get_hermes_home()`).
//! The `hermes_constants`-first preference has no Rust analog by design
//! (see module docs); these tests pin the standalone contract.

use std::path::PathBuf;
use std::sync::Mutex;

use hermes_tools::skills_grounded_citations_hermes_home::{
    default_hermes_home, get_hermes_home, hermes_home_from_env,
};

/// Env-mutating tests share one process: serialize them. Workspace protocol
/// runs `--test-threads=1`; the lock keeps a bare `cargo test -p` from flaking.
static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    key: &'static str,
    old: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, old }
    }

    fn remove(key: &'static str) -> Self {
        let old = std::env::var(key).ok();
        std::env::remove_var(key);
        Self { key, old }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.old {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

#[test]
fn env_override_wins_verbatim() {
    let home = PathBuf::from("/tmp/fake-user");
    assert_eq!(
        hermes_home_from_env(Some("/tmp/custom-hermes"), &home),
        PathBuf::from("/tmp/custom-hermes")
    );
}

#[test]
fn env_override_is_trimmed() {
    let home = PathBuf::from("/tmp/fake-user");
    assert_eq!(
        hermes_home_from_env(Some("  /tmp/custom-hermes  \n"), &home),
        PathBuf::from("/tmp/custom-hermes")
    );
}

#[test]
fn empty_and_whitespace_env_fall_back_to_dot_hermes() {
    let home = PathBuf::from("/tmp/fake-user");
    let expected = PathBuf::from("/tmp/fake-user/.hermes");
    assert_eq!(hermes_home_from_env(None, &home), expected);
    assert_eq!(hermes_home_from_env(Some(""), &home), expected);
    assert_eq!(hermes_home_from_env(Some("   \t\n "), &home), expected);
}

#[test]
fn default_home_ends_with_dot_hermes() {
    let def = default_hermes_home();
    assert!(
        def.ends_with(".hermes"),
        "default must be ~/.hermes, got {def:?}"
    );
}

#[test]
fn live_env_override_is_trimmed() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set("HERMES_HOME", "  /tmp/live-trimmed  ");
    assert_eq!(get_hermes_home(), PathBuf::from("/tmp/live-trimmed"));
}

#[test]
fn live_empty_env_falls_back_to_dot_hermes() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set("HERMES_HOME", "   ");
    let got = get_hermes_home();
    assert!(
        got.ends_with(".hermes"),
        "whitespace-only HERMES_HOME must fall back, got {got:?}"
    );
}

#[test]
fn live_unset_env_falls_back_to_dot_hermes() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::remove("HERMES_HOME");
    let got = get_hermes_home();
    assert!(
        got.ends_with(".hermes"),
        "unset HERMES_HOME must fall back to ~/.hermes, got {got:?}"
    );
    assert_eq!(got, default_hermes_home());
}
