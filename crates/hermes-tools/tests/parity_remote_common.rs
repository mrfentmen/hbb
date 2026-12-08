//! Parity oracles for `terminal_backends/remote_common.py` @ a6d60ed.
//!
//! Tier: unit + real local subprocess. Upstream tests for this module are
//! `tests/tools/test_env_passthrough.py` (case-variant credential filtering)
//! and `tests/hermes_cli/test_terminal_backend_docker_probe.py` (patched
//! `run_capture`); Rust cannot monkeypatch modules, so the equivalent seams
//! are explicit [`PassthroughSources`] fields and a real child process for
//! `run_capture`. Unported subsystem reads (env_passthrough, secret_scope,
//! pm) are supplied by those seams and documented in the module.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/remote_common.rs"]
mod remote_common;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hermes_constants::{reset_hermes_home_override, set_hermes_home_override};
use remote_common::{
    bash_argv, client_env_with, ensure_lazy_dep, is_global_env, is_hermes_internal_secret,
    is_provider_env_blocklisted, load_hermes_env_vars, prepend_unset, resolve_passthrough_env,
    run_capture, set_pm_ensure_hook, shlex_quote, EnsureLazyDepError, PassthroughSources,
    RunCaptureError,
};

/// Python's env monkeypatches are process-global: serialize every test that
/// reads, sets or removes an environment variable.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn val<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str)
}

struct EnvGuard {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl EnvGuard {
    fn new() -> Self {
        Self {
            _guard: ENV_LOCK.lock().unwrap(),
            saved: Vec::new(),
        }
    }

    fn set(mut self, key: &'static str, value: &str) -> Self {
        self.saved.push((key, std::env::var_os(key)));
        std::env::set_var(key, value);
        self
    }

    fn unset(mut self, key: &'static str) -> Self {
        self.saved.push((key, std::env::var_os(key)));
        std::env::remove_var(key);
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(v) => std::env::set_var(key, v.as_os_str()),
                None => std::env::remove_var(key),
            }
        }
    }
}

// ── bash_argv / shlex_quote / prepend_unset ───────────────────────────────

#[test]
fn bash_argv_login_and_non_login() {
    let plain = bash_argv("echo hi", false);
    assert_eq!(plain.len(), 3);
    assert_eq!(plain[0], "bash");
    assert_eq!(plain[1], "-c");
    assert_eq!(plain[2], "echo hi");

    let login = bash_argv("echo hi", true);
    assert_eq!(login.len(), 4);
    assert_eq!(login[0], "bash");
    assert_eq!(login[1], "-l");
    assert_eq!(login[2], "-c");
    assert_eq!(login[3], "echo hi");
}

#[test]
fn shlex_quote_matches_python_quoting() {
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(shlex_quote("A_B-1.2/@%+=:,./"), "A_B-1.2/@%+=:,./");
    assert_eq!(shlex_quote("two words"), "'two words'");
    assert_eq!(shlex_quote("it's"), "'it'\"'\"'s'");
}

#[test]
fn prepend_unset_sorts_and_quotes_names() {
    assert_eq!(prepend_unset("echo ok", []), "echo ok");
    assert_eq!(
        prepend_unset("cmd", ["ZED", "ALPHA"]),
        "unset ALPHA ZED 2>/dev/null || true\ncmd"
    );
    assert_eq!(
        prepend_unset("cmd", ["two words"]),
        "unset 'two words' 2>/dev/null || true\ncmd"
    );
}

// ── client_env_with ───────────────────────────────────────────────────────

#[test]
fn client_env_inherits_process_env_or_returns_none() {
    assert!(client_env_with(&BTreeMap::new()).is_none());

    let mut values = BTreeMap::new();
    values.insert("PARITY_FORWARDED".to_string(), "value".to_string());
    let env = client_env_with(&values).expect("forwarded values produce an env");
    assert_eq!(val(&env, "PARITY_FORWARDED"), Some("value"));
    assert!(env.len() >= std::env::vars().count());
}

// ── secret policy predicates ──────────────────────────────────────────────

#[test]
fn internal_secret_names_are_dynamic_only() {
    for name in [
        "hermes_model_api_key",
        "HERMES_DELEGATION_API_KEY",
        "AUXILIARY_TASK_API_KEY",
        "auxiliary_task_base_url",
        "HERMES_CUSTOM_ABC_API_KEY",
        "hermes_provider_x_api_key",
        "GATEWAY_RELAY_X_SECRET",
        "gateway_relay_x_token",
        "HERMES_BRIDGED_OWNER",
    ] {
        assert!(is_hermes_internal_secret(name), "{name}");
    }
    for name in [
        "MY_OWN_KEY",
        "GATEWAY_RELAY_URL",
        "HERMES_CUSTOM_ABC_BASE_URL",
        "AUXILIARY_TASK_URL",
    ] {
        assert!(!is_hermes_internal_secret(name), "{name}");
    }
}

#[test]
fn provider_blocklist_is_case_folded_and_extendable() {
    assert!(is_provider_env_blocklisted("OPENAI_API_KEY", None));
    assert!(is_provider_env_blocklisted("openai_api_key", None));
    assert!(!is_provider_env_blocklisted("MY_OWN_KEY", None));

    let mut registered = BTreeSet::new();
    registered.insert("CUSTOM_ENDPOINT_TOKEN".to_string());
    assert!(is_provider_env_blocklisted("custom_endpoint_token", Some(&registered)));
    assert!(!is_provider_env_blocklisted("OTHER_TOKEN", Some(&registered)));
}

#[test]
fn global_env_table_covers_runtime_names() {
    for name in [
        "PATH",
        "HOME",
        "TERMINAL_ENV",
        "HERMES_KANBAN_DB",
        "hermes_home",
    ] {
        assert!(is_global_env(name), "{name}");
    }
    assert!(!is_global_env("MY_SECRET"));
}

// ── resolve_passthrough_env ───────────────────────────────────────────────

#[test]
fn implicit_passthrough_filters_credentials_and_internal_secrets() {
    let _env = EnvGuard::new()
        .set("MY_OWN_KEY", "own-value")
        .set("OPENAI_API_KEY", "credential-value")
        .set("AUXILIARY_X_API_KEY", "internal-value");
    let sources = PassthroughSources {
        passthrough_keys: [
            "openai_api_key",
            "AUXILIARY_X_API_KEY",
            "MY_OWN_KEY",
            "PARITY_ABSENT_KEY",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
        ..PassthroughSources::default()
    };

    let (exec, unset) = resolve_passthrough_env(&[], &sources, &BTreeMap::new);
    assert_eq!(val(&exec, "MY_OWN_KEY"), Some("own-value"));
    assert!(!exec.contains_key("openai_api_key"));
    assert!(!exec.contains_key("AUXILIARY_X_API_KEY"));
    assert!(unset.is_empty(), "non-multiplex has no unset names");
}

#[test]
fn explicit_forward_bypasses_both_filters() {
    let _env = EnvGuard::new()
        .set("OPENAI_API_KEY", "operator-value")
        .set("AUXILIARY_X_API_KEY", "operator-aux");
    let explicit = [
        "OPENAI_API_KEY".to_string(),
        "AUXILIARY_X_API_KEY".to_string(),
    ];
    let (exec, _) =
        resolve_passthrough_env(&explicit, &PassthroughSources::default(), &BTreeMap::new);
    assert_eq!(val(&exec, "OPENAI_API_KEY"), Some("operator-value"));
    assert_eq!(val(&exec, "AUXILIARY_X_API_KEY"), Some("operator-aux"));
}

#[test]
fn process_env_wins_but_empty_value_falls_back_to_dotenv() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let _env = EnvGuard::new()
        .set("PARITY_A", "from-process")
        .set("PARITY_B", "");
    let loader = || {
        CALLS.fetch_add(1, Ordering::Relaxed);
        BTreeMap::from([("PARITY_B".to_string(), "from-dotenv".to_string())])
    };

    let explicit = ["PARITY_A".to_string(), "PARITY_B".to_string()];
    let (exec, _) = resolve_passthrough_env(&explicit, &PassthroughSources::default(), &loader);
    assert_eq!(val(&exec, "PARITY_A"), Some("from-process"));
    assert_eq!(val(&exec, "PARITY_B"), Some("from-dotenv"));
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);

    let (exec, _) = resolve_passthrough_env(&[], &PassthroughSources::default(), &loader);
    assert!(exec.is_empty());
    assert_eq!(CALLS.load(Ordering::Relaxed), 1, "loader skipped");
}

#[test]
fn multiplex_unset_only_scoped_shell_names() {
    let _env = EnvGuard::new()
        .unset("PARITY_SCOPED_MISSING")
        .unset("PATH");
    let sources = PassthroughSources {
        multiplex_active: true,
        passthrough_keys: [
            "PARITY_SCOPED_MISSING",
            "PATH",
            "bad-name",
            "9BAD",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
        ..PassthroughSources::default()
    };

    let (exec, unset) = resolve_passthrough_env(&[], &sources, &BTreeMap::new);
    assert!(exec.is_empty());
    assert_eq!(unset, BTreeSet::from(["PARITY_SCOPED_MISSING".to_string()]));
}

#[test]
fn scope_resolver_can_supply_or_withhold_a_value() {
    let _env = EnvGuard::new().set("PARITY_SCOPED", "process-value");
    let sources = PassthroughSources {
        resolve_value: Some(Arc::new(|name: &str, fallback: Option<&str>| {
            assert_eq!(name, "PARITY_SCOPED");
            assert_eq!(fallback, Some("process-value"));
            Some("scope-value".to_string())
        })),
        ..PassthroughSources::default()
    };
    let explicit = ["PARITY_SCOPED".to_string()];
    let (exec, unset) = resolve_passthrough_env(&explicit, &sources, &BTreeMap::new);
    assert_eq!(val(&exec, "PARITY_SCOPED"), Some("scope-value"));
    assert!(unset.is_empty());

    let scoped = PassthroughSources {
        multiplex_active: true,
        resolve_value: Some(Arc::new(|_name: &str, _fallback: Option<&str>| None)),
        ..PassthroughSources::default()
    };
    let (exec, unset) = resolve_passthrough_env(&explicit, &scoped, &BTreeMap::new);
    assert!(exec.is_empty());
    assert!(unset.contains("PARITY_SCOPED"));
}

// ── load_hermes_env_vars ──────────────────────────────────────────────────

#[test]
fn hermes_env_vars_parse_and_fail_open() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join(".env"),
        "# comment\n\
         export PARITY_ONE=one\n\
         PARITY_TWO='two words'\n\
         PARITY_THREE=\"say \\\"hi\\\"\"\n\
         PARITY_FOUR=plain # trailing comment\n\
         PARITY_EMPTY=\n\
         NO_ASSIGNMENT\n",
    )
    .expect("write .env");
    let token = set_hermes_home_override(Some(dir.path()));
    let env = load_hermes_env_vars();
    reset_hermes_home_override(token);

    assert_eq!(val(&env, "PARITY_ONE"), Some("one"));
    assert_eq!(val(&env, "PARITY_TWO"), Some("two words"));
    assert_eq!(val(&env, "PARITY_THREE"), Some("say \"hi\""));
    assert_eq!(val(&env, "PARITY_FOUR"), Some("plain"));
    assert_eq!(val(&env, "PARITY_EMPTY"), Some(""));
    assert!(!env.contains_key("NO_ASSIGNMENT"));

    let token = set_hermes_home_override(Some(dir.path().join("absent")));
    let missing = load_hermes_env_vars();
    reset_hermes_home_override(token);
    assert!(missing.is_empty());
}

// ── run_capture (real local child process) ────────────────────────────────

#[cfg(unix)]
fn sh_cmd(body: &str) -> Vec<String> {
    vec!["/bin/sh".to_string(), "-c".to_string(), body.to_string()]
}

#[cfg(unix)]
#[test]
fn run_capture_collects_both_streams_with_replacement_decoding() {
    let _env = EnvGuard::new();
    let out = run_capture(
        &sh_cmd("printf 'hello'; printf 'oops' >&2"),
        Duration::from_secs(5),
        false,
        None,
    )
    .expect("capture");
    assert_eq!(out.stdout, "hello");
    assert_eq!(out.stderr, "oops");
    assert_eq!(out.returncode, Some(0));
}

#[cfg(unix)]
#[test]
fn run_capture_closes_stdin() {
    let _env = EnvGuard::new();
    let out = run_capture(&sh_cmd("cat"), Duration::from_secs(5), false, None).expect("capture");
    assert_eq!(out.stdout, "");
    assert_eq!(out.returncode, Some(0));
}

#[cfg(unix)]
#[test]
fn run_capture_replaces_environment_when_given() {
    let _env = EnvGuard::new();
    let mut env = BTreeMap::new();
    env.insert("PARITY_CHILD".to_string(), "child-value".to_string());
    let out = run_capture(
        &sh_cmd("printf '%s|%s' \"$PARITY_CHILD\" \"${HOME-unset}\""),
        Duration::from_secs(5),
        false,
        Some(&env),
    )
    .expect("capture");
    assert_eq!(out.stdout, "child-value|unset");
}

#[cfg(unix)]
#[test]
fn run_capture_check_and_exit_code() {
    let _env = EnvGuard::new();
    let cmd = sh_cmd("exit 7");
    let out = run_capture(&cmd, Duration::from_secs(5), false, None).expect("capture");
    assert_eq!(out.returncode, Some(7));
    assert!(matches!(
        run_capture(&cmd, Duration::from_secs(5), true, None),
        Err(RunCaptureError::NonZeroExit(7))
    ));
}

#[cfg(unix)]
#[test]
fn run_capture_timeout_and_spawn_failure() {
    let _env = EnvGuard::new();
    let err = run_capture(
        &sh_cmd("sleep 5"),
        Duration::from_millis(150),
        false,
        None,
    )
    .expect_err("timeout");
    assert!(matches!(&err, RunCaptureError::Timeout), "{err}");

    let missing = ["parity-no-such-binary-7f3a".to_string()];
    assert!(matches!(
        run_capture(&missing, Duration::from_secs(5), false, None),
        Err(RunCaptureError::Io(_))
    ));
    assert!(matches!(
        run_capture(&[], Duration::from_secs(5), false, None),
        Err(RunCaptureError::EmptyCommand)
    ));
}

// ── ensure_lazy_dep ───────────────────────────────────────────────────────

static PM_HOOK_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn ensure_lazy_dep_fails_closed_without_pm() {
    let _lock = PM_HOOK_LOCK.lock().unwrap();
    set_pm_ensure_hook(None);
    let err = ensure_lazy_dep("image.fal").expect_err("pm is unavailable");
    assert!(matches!(err, EnsureLazyDepError::ImportError(_)));
    set_pm_ensure_hook(None);
}

#[test]
fn ensure_lazy_dep_uses_installed_hook() {
    let _lock = PM_HOOK_LOCK.lock().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&seen);
    let hook: Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync> = Arc::new(move |extra| {
        calls.lock().unwrap().push(extra.to_string());
        Err("install failed".to_string())
    });
    set_pm_ensure_hook(Some(hook));

    let err = ensure_lazy_dep("image.fal").expect_err("hook error");
    assert_eq!(err.to_string(), "install failed");
    assert_eq!(*seen.lock().unwrap(), ["image.fal".to_string()]);
    set_pm_ensure_hook(None);
}
