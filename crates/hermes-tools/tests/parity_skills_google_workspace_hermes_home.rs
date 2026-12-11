//! Parity oracles for
//! `skills/productivity/google-workspace/scripts/_hermes_home.py` @ a6d60ed
//! (42 LOC, fallback arm).
//!
//! Upstream oracle: the importing scripts. `google_api.py:39-42` and
//! `gws_bridge.py:18-23` call `get_hermes_home()` for the token path;
//! `setup.py:43-46,378` calls `get_hermes_home()` and
//! `display_hermes_home()` for the profile-scoped token message. No upstream
//! test pins `_hermes_home` directly; these tests pin the observable
//! fallback contract (trimmed `HERMES_HOME` wins, else `~/.hermes`;
//! display shortens under-home paths to `~/...`).
//! The `hermes_constants`-first preference has no Rust analog by design
//! (see module docs); these tests pin the standalone contract.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::skills_google_workspace_hermes_home::{
    default_hermes_home, display_hermes_home, display_hermes_home_for, get_hermes_home,
    hermes_home_from_env,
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

#[test]
fn display_shortens_home_under_user_home() {
    // setup.py:378 prints `{display_hermes_home()}/google_token.json`.
    let user = Path::new("/tmp/fake-user");
    let home = user.join(".hermes");
    assert_eq!(display_hermes_home_for(&home, user), "~/.hermes");
    assert_eq!(
        display_hermes_home_for(&user.join(".hermes/profiles/coder"), user),
        "~/.hermes/profiles/coder"
    );
}

#[test]
fn display_outside_user_home_is_verbatim() {
    let user = Path::new("/tmp/fake-user");
    let outside = PathBuf::from("/opt/hermes-custom");
    assert_eq!(
        display_hermes_home_for(&outside, user),
        outside.to_string_lossy()
    );
}

#[test]
fn live_display_follows_live_home() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set("HERMES_HOME", "/opt/live-display-probe");
    assert_eq!(display_hermes_home(), "/opt/live-display-probe");
}
