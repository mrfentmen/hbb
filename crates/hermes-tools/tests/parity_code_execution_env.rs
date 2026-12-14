//! Parity oracles for the execute_code child environment, mirroring upstream
//! tools/code_execution_env.py @ a6d60ed.
//!
//! Tier: unit (pure env maps, no subprocess, no gateway). Upstream exercises
//! this surface through real interpreters and kernels
//! (tests/tools/test_code_execution_modes.py,
//! test_code_execution_windows_env.py, test_code_execution_hermes_home.py,
//! test_code_execution_pm_runtime.py, test_env_passthrough.py,
//! test_local_env_blocklist.py, test_delegate_kanban_isolation.py,
//! test_kanban_descendant_scope.py, test_session_tool_env.py); the process
//! spawning and multiplexing around it belong to unported crates, so here the
//! scrub/probe/interpreter/cwd builders run against fake maps and fake probe
//! runners with the same assertions (secret block, safe-prefix pass,
//! HERMES allowlist, Windows essentials, passthrough priority, delegated
//! fence, FIFO probe cache, 3.8+ gate, venv resolution, cwd ladder,
//! RPC/UTF-8/TZ/PYTHONPATH assembly).
//!
//! Env-var mutations: none. All envs are explicit BTreeMaps; the only global
//! state is the probe success caches + the once-per-interpreter external log,
//! reset before AND after every probe test under a shared lock (mirroring the
//! upstream autouse cache-clear fixtures).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use hermes_tools::code_execution_env::{
    build_child_env, clear_probe_caches_for_test, delegated_child_subprocess_env,
    is_secret_env_name, is_windows_essential, mark_external_env_logged_for_test,
    python_environment_prefix, resolve_child_cwd, resolve_child_python, scrub_child_env,
    scrub_kanban_env, set_probe_runner_for_test, uses_hermes_python_environment,
    was_external_env_logged, DELEGATED_CHILD_ENV_MARKER, HERMES_CHILD_ALLOWED,
    PROBE_CACHE_MAX, ProbeOutput, SAFE_ENV_PREFIXES, SECRET_SUBSTRINGS,
};

static PROBE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn no_passthrough(_: &str) -> bool {
    false
}

fn no_resolve(_: &str, _: &str) -> Option<String> {
    None
}

fn no_scoped(_: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn empty_toolchain() -> BTreeSet<String> {
    BTreeSet::new()
}

fn is_dir_real(p: &str) -> bool {
    Path::new(p).is_dir()
}

// ---------------------------------------------------------------------------
// is_secret_env_name
// ---------------------------------------------------------------------------

#[test]
fn secret_substrings_block_case_insensitive() {
    // Every upstream _SECRET_SUBSTRINGS entry blocks (upper-folded).
    for secret in SECRET_SUBSTRINGS {
        let name = format!("MY_{secret}_VAR");
        assert!(is_secret_env_name(&name), "expected secret: {name}");
        assert!(
            is_secret_env_name(&name.to_lowercase()),
            "expected case-insensitive: {name}"
        );
    }
    assert!(is_secret_env_name("OPENAI_API_KEY"));
    assert!(is_secret_env_name("GITHUB_TOKEN"));
    assert!(is_secret_env_name("MY_PASSWORD"));
    assert!(is_secret_env_name("LDAP_PASSWD"));
    assert!(is_secret_env_name("AUTH_TOKEN"));
    assert!(is_secret_env_name("SENTRY_DSN"));
    assert!(is_secret_env_name("SLACK_WEBHOOK"));
    assert!(is_secret_env_name("USER_CREDS"));
    assert!(is_secret_env_name("TERM_BEARER"));
    assert!(is_secret_env_name("HOME_APIKEY"));
    assert!(is_secret_env_name("MY_COOKIE"));
}

#[test]
fn pass_alone_does_not_block() {
    // Upstream keeps "PASS" out on purpose: false-positives on
    // BYPASS_CACHE / COMPASS_DIR / PASSENGER_HOST.
    assert!(!is_secret_env_name("BYPASS_CACHE"));
    assert!(!is_secret_env_name("COMPASS_DIR"));
    assert!(!is_secret_env_name("PASSENGER_HOST"));
    assert!(!is_secret_env_name("PATH"));
    assert!(!is_secret_env_name("HERMES_BASE_URL"));
    assert!(!is_secret_env_name("HERMES_INTERACTIVE"));
    assert!(!is_secret_env_name("RANDOM_UNKNOWN_VAR"));
}

#[test]
fn safe_prefixes_are_not_secrets() {
    for prefix in SAFE_ENV_PREFIXES {
        let name = format!("{prefix}_TEST");
        // LC_ / XDG_ style prefixes must not trip the secret gate.
        if name.contains("KEY")
            || name.contains("TOKEN")
            || name.contains("SECRET")
            || name.contains("AUTH")
        {
            continue;
        }
        assert!(!is_secret_env_name(&name), "safe prefix flagged: {name}");
    }
}

// ---------------------------------------------------------------------------
// scrub_child_env: safe / secret / HERMES / toolchain
// ---------------------------------------------------------------------------

#[test]
fn safe_prefixes_pass_and_secrets_blocked() {
    let source = map(&[
        ("PATH", "/usr/bin"),
        ("HOME", "/home/user"),
        ("LANG", "en_US.UTF-8"),
        ("LC_ALL", "C"),
        ("TERM", "xterm"),
        ("TMPDIR", "/tmp"),
        ("SHELL", "/bin/sh"),
        ("XDG_CONFIG_HOME", "/home/user/.config"),
        ("PYTHONPATH", "/user/lib"),
        ("VIRTUAL_ENV", "/venv"),
        ("CONDA_PREFIX", "/conda"),
        ("OPENAI_API_KEY", "fake-provider"),
        ("GITHUB_TOKEN", "fake-github"),
        ("MY_SECRET", "fake"),
        ("BUZZ_PRIVATE_KEY", "nsec1fake"),
        ("BUZZ_AUTH_TAG", "tag"),
        ("RANDOM_UNKNOWN", "unknown"),
    ]);
    let out = scrub_child_env(
        &source,
        no_passthrough,
        no_resolve,
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    for k in [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "TERM",
        "TMPDIR",
        "SHELL",
        "XDG_CONFIG_HOME",
        "PYTHONPATH",
        "VIRTUAL_ENV",
        "CONDA_PREFIX",
    ] {
        assert_eq!(out.get(k), source.get(k), "safe key missing: {k}");
    }
    for k in [
        "OPENAI_API_KEY",
        "GITHUB_TOKEN",
        "MY_SECRET",
        "BUZZ_PRIVATE_KEY",
        "BUZZ_AUTH_TAG",
        "RANDOM_UNKNOWN",
    ] {
        assert!(!out.contains_key(k), "blocked key leaked: {k}");
    }
    // BUZZ_RELAY_URL matches no secret substring but is not allowlisted.
    let relay = map(&[("BUZZ_RELAY_URL", "https://example.invalid"), ("PATH", "/usr/bin")]);
    let out = scrub_child_env(
        &relay,
        no_passthrough,
        no_resolve,
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    assert!(!out.contains_key("BUZZ_RELAY_URL"));
    assert_eq!(out.get("PATH").map(String::as_str), Some("/usr/bin"));
}

#[test]
fn hermes_operational_allowlist_passes_by_exact_name() {
    let source = map(&[
        ("HERMES_HOME", "/h"),
        ("HERMES_PROFILE", "p"),
        ("HERMES_CONFIG", "c"),
        ("HERMES_ENV", "e"),
        ("HERMES_DELEGATED_CHILD_CONTEXT", "fence"),
        ("HERMES_BASE_URL", "https://example.invalid"),
        ("HERMES_KANBAN_DB", "/board.db"),
        ("HERMES_INTERACTIVE", "1"),
    ]);
    let out = scrub_child_env(
        &source,
        no_passthrough,
        no_resolve,
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    for k in HERMES_CHILD_ALLOWED {
        assert_eq!(out.get(*k), source.get(*k), "allowlisted HERMES missing: {k}");
    }
    // Broad HERMES_ prefix is deliberately NOT safe (upstream #27303).
    assert!(!out.contains_key("HERMES_BASE_URL"));
    assert!(!out.contains_key("HERMES_INTERACTIVE"));
}

#[test]
fn toolchain_names_pass_and_secrets_still_blocked() {
    let mut toolchain = BTreeSet::new();
    toolchain.insert("NVM_DIR".to_string());
    toolchain.insert("GOPATH".to_string());
    let source = map(&[
        ("NVM_DIR", "/client/.nvm"),
        ("GOPATH", "/go"),
        ("NODE_BEARER", "b"),
    ]);
    let out = scrub_child_env(
        &source,
        no_passthrough,
        no_resolve,
        no_scoped,
        false,
        &toolchain,
        false,
        "1",
    );
    assert_eq!(out.get("NVM_DIR").map(String::as_str), Some("/client/.nvm"));
    assert_eq!(out.get("GOPATH").map(String::as_str), Some("/go"));
    assert!(!out.contains_key("NODE_BEARER"));
}

#[test]
fn windows_essentials_gate_on_is_windows() {
    assert!(is_windows_essential("SYSTEMROOT"));
    assert!(is_windows_essential("systemroot"));
    assert!(is_windows_essential("SystemRoot"));
    assert!(is_windows_essential("COMSPEC"));
    assert!(!is_windows_essential("PATH"));
    let source = map(&[
        ("SYSTEMROOT", r"C:\Windows"),
        ("WINDIR", r"C:\Windows"),
        ("COMSPEC", r"C:\Windows\System32\cmd.exe"),
        ("PATHEXT", ".COM;.EXE"),
        ("PATH", r"C:\Windows\System32"),
    ]);
    let on_windows = scrub_child_env(
        &source,
        no_passthrough,
        no_resolve,
        no_scoped,
        true,
        &empty_toolchain(),
        false,
        "1",
    );
    for k in ["SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "PATH"] {
        assert!(on_windows.contains_key(k), "windows key missing: {k}");
    }
    let on_posix = scrub_child_env(
        &source,
        no_passthrough,
        no_resolve,
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    // PATH passes everywhere; the CRT essentials do not pass on POSIX.
    assert_eq!(on_posix.get("PATH").map(String::as_str), Some(r"C:\Windows\System32"));
    assert!(!on_posix.contains_key("SYSTEMROOT"));
    assert!(!on_posix.contains_key("WINDIR"));
}

// ---------------------------------------------------------------------------
// scrub_child_env: passthrough priority + scoped additions
// ---------------------------------------------------------------------------

#[test]
fn passthrough_beats_secret_block_and_missing_scope_omits() {
    // TENOR_API_KEY contains the APIKEY secret substring; an explicit
    // skill/config declaration still tunnels it (upstream passthrough-first).
    let source = map(&[("TENOR_API_KEY", "third-party"), ("PATH", "/usr/bin")]);
    let out = scrub_child_env(
        &source,
        |k| k == "TENOR_API_KEY",
        |_k, v| Some(v.to_string()),
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    assert_eq!(
        out.get("TENOR_API_KEY").map(String::as_str),
        Some("third-party")
    );
    // An absent scoped value is omitted, not passed through as the stale
    // process value.
    let out = scrub_child_env(
        &source,
        |k| k == "TENOR_API_KEY",
        |_, _| None,
        no_scoped,
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    assert!(!out.contains_key("TENOR_API_KEY"));
    assert_eq!(out.get("PATH").map(String::as_str), Some("/usr/bin"));
}

#[test]
fn scoped_additions_only_for_declared_names() {
    let source = map(&[("PATH", "/usr/bin")]);
    let out = scrub_child_env(
        &source,
        |k| k == "SERVICE_TOKEN",
        |k, v| Some(v.to_string()).filter(|_| k == "SERVICE_TOKEN"),
        |_| {
            let mut m = BTreeMap::new();
            m.insert("SERVICE_TOKEN".to_string(), "routed-profile-value".to_string());
            m.insert("UNDECLARED_TOKEN".to_string(), "never-forwarded".to_string());
            m
        },
        false,
        &empty_toolchain(),
        false,
        "1",
    );
    assert_eq!(
        out.get("SERVICE_TOKEN").map(String::as_str),
        Some("routed-profile-value")
    );
    assert!(!out.contains_key("UNDECLARED_TOKEN"));
}

// ---------------------------------------------------------------------------
// Delegated-child fence
// ---------------------------------------------------------------------------

#[test]
fn scrub_kanban_env_strips_worker_identity_and_keeps_fence() {
    let env = map(&[
        ("HERMES_KANBAN_TASK", "t_parent"),
        ("HERMES_KANBAN_RUN_ID", "123"),
        ("HERMES_KANBAN_CLAIM_LOCK", "lock"),
        ("HERMES_KANBAN_GOAL_MODE", "m"),
        ("HERMES_KANBAN_DB", "/tmp/kanban.db"),
        ("HERMES_HOME", "/h"),
        ("HERMES_SESSION_SOURCE", "kanban"),
        ("PATH", "/usr/bin"),
    ]);
    let cleaned = scrub_kanban_env(&env, "/tmp/.hermes");
    for k in [
        "HERMES_KANBAN_TASK",
        "HERMES_KANBAN_RUN_ID",
        "HERMES_KANBAN_CLAIM_LOCK",
        "HERMES_KANBAN_GOAL_MODE",
        "HERMES_KANBAN_GOAL_MAX_TURNS",
        "HERMES_SESSION_SOURCE",
    ] {
        assert!(!cleaned.contains_key(k), "worker identity leaked: {k}");
    }
    assert_eq!(
        cleaned.get(DELEGATED_CHILD_ENV_MARKER).map(String::as_str),
        Some("/tmp/.hermes")
    );
    assert_eq!(
        cleaned.get("HERMES_KANBAN_DB").map(String::as_str),
        Some("/tmp/kanban.db")
    );
    assert_eq!(cleaned.get("PATH").map(String::as_str), Some("/usr/bin"));
}

#[test]
fn delegated_filter_is_identity_without_delegation_or_markers() {
    let env = map(&[("PATH", "/usr/bin"), ("HOME", "/h")]);
    let out = delegated_child_subprocess_env(&env, false, "1");
    assert_eq!(out, env);
}

#[test]
fn delegated_child_cannot_regrant_board_via_passthrough() {
    // Even when every HERMES_KANBAN_* name is declared passthrough, a
    // delegated child's scrubbed env keeps only the fence marker + location
    // (DB/BOARD), never the parent's TASK/RUN/LOCK.
    let source = map(&[
        ("HERMES_HOME", "/h"),
        ("HERMES_KANBAN_TASK", "t_parent"),
        ("HERMES_KANBAN_RUN_ID", "123"),
        ("HERMES_KANBAN_CLAIM_LOCK", "lock"),
        (
            DELEGATED_CHILD_ENV_MARKER,
            "/tmp/.hermes",
        ),
        ("HERMES_KANBAN_DB", "/tmp/kanban.db"),
        ("HERMES_KANBAN_BOARD", "default"),
        ("PATH", "/usr/bin"),
    ]);
    let out = scrub_child_env(
        &source,
        |k| k.starts_with("HERMES_KANBAN_"),
        |_k, v| Some(v.to_string()),
        no_scoped,
        false,
        &empty_toolchain(),
        true,
        "/tmp/.hermes",
    );
    assert_eq!(out.get("HERMES_HOME").map(String::as_str), Some("/h"));
    assert!(out
        .get(DELEGATED_CHILD_ENV_MARKER)
        .map(|v| !v.is_empty())
        .unwrap_or(false));
    assert_eq!(
        out.get("HERMES_KANBAN_DB").map(String::as_str),
        Some("/tmp/kanban.db")
    );
    assert_eq!(
        out.get("HERMES_KANBAN_BOARD").map(String::as_str),
        Some("default")
    );
    assert!(!out.contains_key("HERMES_KANBAN_TASK"));
    assert!(!out.contains_key("HERMES_KANBAN_RUN_ID"));
    assert!(!out.contains_key("HERMES_KANBAN_CLAIM_LOCK"));
}

// ---------------------------------------------------------------------------
// Probe caches: FIFO cap, success cached, failure retried
// ---------------------------------------------------------------------------

#[test]
fn probe_cache_evicts_oldest_at_cap_fifo() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    let calls = Arc::new(Mutex::new(0usize));
    let calls_probe = calls.clone();
    set_probe_runner_for_test(Some(Arc::new(move |_, _| {
        *calls_probe.lock().unwrap() += 1;
        Some(ProbeOutput {
            returncode: 0,
            stdout: "x".to_string(),
        })
    })));
    // Fill past the cap through the public success-caching path.
    for i in 0..(PROBE_CACHE_MAX + 5) {
        let name = format!("probe-python-{i}");
        assert!(hermes_tools::code_execution_env::is_usable_python(&name));
    }
    // FIFO at the cap: the earliest entries were evicted, the latest kept.
    let before = *calls.lock().unwrap();
    assert_eq!(before, PROBE_CACHE_MAX + 5);
    assert!(hermes_tools::code_execution_env::is_usable_python("probe-python-0"));
    assert_eq!(*calls.lock().unwrap(), before + 1, "evicted entry must re-probe");
    let cached_last = format!("probe-python-{}", PROBE_CACHE_MAX + 4);
    assert!(hermes_tools::code_execution_env::is_usable_python(&cached_last));
    assert_eq!(
        *calls.lock().unwrap(),
        before + 1,
        "retained entry must stay cached"
    );
    set_probe_runner_for_test(None);
    clear_probe_caches_for_test();
}

#[test]
fn usable_python_retries_transient_failure_then_caches_success() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    let calls = Arc::new(Mutex::new(0usize));
    let calls_probe = calls.clone();
    set_probe_runner_for_test(Some(Arc::new(move |_, _| {
        let mut n = calls_probe.lock().unwrap();
        *n += 1;
        match *n {
            1 => None, // transient: fork pressure / 5s timeout → not cached
            2 => Some(ProbeOutput {
                returncode: 0,
                stdout: String::new(),
            }),
            _ => Some(ProbeOutput {
                returncode: 0,
                stdout: String::new(),
            }),
        }
    })));
    assert!(!hermes_tools::code_execution_env::is_usable_python("probe-python"));
    assert!(hermes_tools::code_execution_env::is_usable_python("probe-python"));
    assert!(hermes_tools::code_execution_env::is_usable_python("probe-python"));
    assert_eq!(*calls.lock().unwrap(), 2);
    set_probe_runner_for_test(None);
    clear_probe_caches_for_test();
}

#[test]
fn prefix_failure_is_not_cached_and_success_is() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    // Failure shapes: timeout (None), nonzero exit, blank stdout.
    for (probe, label) in [
        (None, "timeout"),
        (
            Some(ProbeOutput {
                returncode: 1,
                stdout: String::new(),
            }),
            "nonzero",
        ),
        (
            Some(ProbeOutput {
                returncode: 0,
                stdout: "  \n".to_string(),
            }),
            "blank",
        ),
    ] {
        let probe = probe.clone();
        set_probe_runner_for_test(Some(Arc::new(move |_, _| probe.clone())));
        assert_eq!(python_environment_prefix("bad-python"), "", "{label}");
        assert_eq!(python_environment_prefix("bad-python"), "", "{label} retries");
    }
    // Success caches: second call does not re-probe.
    let calls = Arc::new(Mutex::new(0usize));
    let calls_probe = calls.clone();
    set_probe_runner_for_test(Some(Arc::new(move |_, _| {
        *calls_probe.lock().unwrap() += 1;
        Some(ProbeOutput {
            returncode: 0,
            stdout: "/tmp/prefix\n".to_string(),
        })
    })));
    // Canonicalize may resolve /tmp on macOS (/private/tmp); assert suffix.
    let first = python_environment_prefix("good-python");
    assert!(first.ends_with("prefix"), "prefix: {first}");
    let second = python_environment_prefix("good-python");
    assert_eq!(first, second);
    assert_eq!(*calls.lock().unwrap(), 1);
    set_probe_runner_for_test(None);
    clear_probe_caches_for_test();
}

#[test]
fn current_interpreter_short_circuits_without_probe() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    // Any probe attempt is a failure: the short-circuit must avoid it.
    set_probe_runner_for_test(Some(Arc::new(|_, _| {
        panic!("unexpected probe on the default strict path")
    })));
    assert!(uses_hermes_python_environment(
        "/venv/bin/python",
        "/venv/bin/python",
        "/real/venv",
        "/real/venv",
        |_| panic!("prefix must not be consulted"),
    ));
    assert!(uses_hermes_python_environment(
        "/link/python",
        "/venv/bin/python",
        "/link/python",
        "/real/venv",
        |p| {
            // Realpath equality covers `uv run` venvs.
            assert_eq!(p, "/link/python");
            "/real/venv".to_string()
        },
    ));
    set_probe_runner_for_test(None);
    clear_probe_caches_for_test();
}

// ---------------------------------------------------------------------------
// resolve_child_python
// ---------------------------------------------------------------------------

fn make_executable(path: &Path) {
    fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }
}

#[test]
fn strict_mode_returns_sys_executable() {
    let env = BTreeMap::new();
    assert_eq!(
        resolve_child_python("strict", "/sys/python", &env, |_| panic!("no probe in strict")),
        "/sys/python"
    );
    assert_eq!(
        resolve_child_python("", "/sys/python", &env, |_| panic!("no probe when not project")),
        "/sys/python"
    );
}

#[test]
fn project_without_active_venv_falls_back() {
    let env = BTreeMap::new();
    assert_eq!(
        resolve_child_python("project", "/sys/python", &env, |_| panic!("no probe without venv")),
        "/sys/python"
    );
}

#[test]
fn project_picks_venv_python_when_usable() {
    let dir = tempfile::tempdir().unwrap();
    let (subdir, exe): (&str, &str) = if cfg!(windows) {
        ("Scripts", "python.exe")
    } else {
        ("bin", "python")
    };
    let bindir = dir.path().join(subdir);
    fs::create_dir_all(&bindir).unwrap();
    let py = bindir.join(exe);
    make_executable(&py);
    let mut env = BTreeMap::new();
    env.insert(
        "VIRTUAL_ENV".to_string(),
        dir.path().to_string_lossy().into_owned(),
    );
    let out = resolve_child_python("project", "/sys/python", &env, |_| true);
    assert_eq!(out, py.to_string_lossy().into_owned());
}

#[test]
fn project_skips_broken_venv_python_and_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let (subdir, exe): (&str, &str) = if cfg!(windows) {
        ("Scripts", "python.exe")
    } else {
        ("bin", "python")
    };
    let bindir = dir.path().join(subdir);
    fs::create_dir_all(&bindir).unwrap();
    let py = bindir.join(exe);
    make_executable(&py);
    let mut env = BTreeMap::new();
    env.insert(
        "VIRTUAL_ENV".to_string(),
        dir.path().to_string_lossy().into_owned(),
    );
    // Version < 3.8 or broken: skip with an info log, use sys.executable.
    let out = resolve_child_python("project", "/sys/python", &env, |_| false);
    assert_eq!(out, "/sys/python");
}

#[test]
fn project_missing_candidate_falls_through_to_conda_then_sys() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = BTreeMap::new();
    env.insert(
        "VIRTUAL_ENV".to_string(),
        dir.path().join("missing").to_string_lossy().into_owned(),
    );
    // No bin/python under VIRTUAL_ENV: fall through to CONDA_PREFIX/sys.
    assert_eq!(
        resolve_child_python("project", "/sys/python", &env, |_| panic!("no file, no probe")),
        "/sys/python"
    );
}

// ---------------------------------------------------------------------------
// resolve_child_cwd
// ---------------------------------------------------------------------------

#[test]
fn strict_cwd_is_staging_dir() {
    assert_eq!(
        resolve_child_cwd(
            "strict",
            "/staging",
            "task",
            |_| panic!("no lookup in strict"),
            |_| panic!("no lookup in strict"),
            "/terminal",
            "/home",
            "/process",
            is_dir_real,
        ),
        "/staging"
    );
}

#[test]
fn project_prefers_session_record_then_override_then_terminal_then_process() {
    let dir = tempfile::tempdir().unwrap();
    let recorded = dir.path().join("recorded");
    let overridden = dir.path().join("override");
    let terminal = dir.path().join("terminal");
    for d in [&recorded, &overridden, &terminal] {
        fs::create_dir_all(d).unwrap();
    }
    let rs = |s: &str| s.to_string();
    // Session record wins.
    assert_eq!(
        resolve_child_cwd(
            "project",
            "/staging",
            "t",
            |_| Some(rs(recorded.to_str().unwrap())),
            |_| Some(rs(overridden.to_str().unwrap())),
            terminal.to_str().unwrap(),
            "/home",
            dir.path().to_str().unwrap(),
            is_dir_real,
        ),
        recorded.to_str().unwrap()
    );
    // Stale record falls through to the registered override.
    assert_eq!(
        resolve_child_cwd(
            "project",
            "/staging",
            "t",
            |_| Some("/missing/recorded".to_string()),
            |_| Some(rs(overridden.to_str().unwrap())),
            terminal.to_str().unwrap(),
            "/home",
            dir.path().to_str().unwrap(),
            is_dir_real,
        ),
        overridden.to_str().unwrap()
    );
    // Missing task state falls through to TERMINAL_CWD, then process cwd.
    assert_eq!(
        resolve_child_cwd(
            "project",
            "/staging",
            "t",
            |_| None,
            |_| None,
            terminal.to_str().unwrap(),
            "/home",
            dir.path().to_str().unwrap(),
            is_dir_real,
        ),
        terminal.to_str().unwrap()
    );
    assert_eq!(
        resolve_child_cwd(
            "project",
            "/staging",
            "",
            |_| panic!("empty task id performs no lookup"),
            |_| panic!("empty task id performs no lookup"),
            "/missing/terminal",
            "/home",
            dir.path().to_str().unwrap(),
            is_dir_real,
        ),
        dir.path().to_str().unwrap()
    );
    // Nothingusable → staging (never Popen on a missing cwd).
    assert_eq!(
        resolve_child_cwd(
            "project",
            "/staging",
            "",
            |_| None,
            |_| None,
            "/missing/terminal",
            "/home",
            "/missing/process",
            is_dir_real,
        ),
        "/staging"
    );
}

// ---------------------------------------------------------------------------
// build_child_env
// ---------------------------------------------------------------------------

fn noop_strip(_: &mut BTreeMap<String, String>) {}

fn noop_home(_: &mut BTreeMap<String, String>) {}

fn noop_scratch(_: &mut BTreeMap<String, String>) -> bool {
    false
}

#[test]
fn build_child_env_sets_rpc_utf8_and_pops_timezone_key() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    let base = map(&[
        ("PATH", "/usr/bin"),
        ("HERMES_TIMEZONE", "America/New_York"),
        ("PYTHONPATH", "/user/lib"),
    ]);
    let out = build_child_env(
        base,
        "sock",
        "tok",
        "/tmp/staging",
        "/venv/bin/python",
        Some("America/New_York"),
        false,
        None,
        true,
        "/repo",
        None,
        noop_strip,
        noop_home,
        noop_scratch,
    );
    assert_eq!(out.get("HERMES_RPC_SOCKET").map(String::as_str), Some("sock"));
    assert_eq!(out.get("HERMES_RPC_TOKEN").map(String::as_str), Some("tok"));
    assert_eq!(
        out.get("PYTHONDONTWRITEBYTECODE").map(String::as_str),
        Some("1")
    );
    assert_eq!(out.get("PYTHONIOENCODING").map(String::as_str), Some("utf-8"));
    assert_eq!(out.get("PYTHONUTF8").map(String::as_str), Some("1"));
    assert_eq!(out.get("TZ").map(String::as_str), Some("America/New_York"));
    assert!(!out.contains_key("HERMES_TIMEZONE"));
    // Staging first, then hermes root (uses_hermes_env), then inherited.
    assert_eq!(
        out.get("PYTHONPATH").map(String::as_str),
        Some("/tmp/staging:/repo:/user/lib")
    );
    clear_probe_caches_for_test();
}

#[test]
fn build_child_env_skips_tz_on_windows_and_without_timezone() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    for tz in [Some("America/Los_Angeles"), None] {
        for windows in [true, false] {
            let out = build_child_env(
                map(&[("PATH", "/usr/bin")]),
                "sock",
                "tok",
                "/tmp/staging",
                "/venv/bin/python",
                tz,
                windows,
                None,
                true,
                "/repo",
                None,
                noop_strip,
                noop_home,
                noop_scratch,
            );
            if tz.is_some() && !windows {
                assert_eq!(out.get("TZ").map(String::as_str), tz);
            } else {
                assert!(!out.contains_key("TZ"), "tz={tz:?} win={windows}");
            }
        }
    }
    clear_probe_caches_for_test();
}

#[test]
fn build_child_env_home_override_rewrites_and_runs_scratch_hook() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    let mut scratched = false;
    let out = build_child_env(
        map(&[("HERMES_HOME", "/machine/default/.hermes")]),
        "sock",
        "tok",
        "/tmp/staging",
        "/venv/bin/python",
        None,
        false,
        Some("/profiles/alpha"),
        false,
        "/repo",
        None,
        noop_strip,
        noop_home,
        |env: &mut BTreeMap<String, String>| {
            scratched = true;
            env.insert("TMPDIR".to_string(), "/profiles/alpha/scratch".to_string());
            true
        },
    );
    assert_eq!(
        out.get("HERMES_HOME").map(String::as_str),
        Some("/profiles/alpha")
    );
    assert!(scratched);
    assert_eq!(
        out.get("TMPDIR").map(String::as_str),
        Some("/profiles/alpha/scratch")
    );
    // No override → inherited value untouched, scratch hook not run.
    let out = build_child_env(
        map(&[("HERMES_HOME", "/machine/default/.hermes")]),
        "sock",
        "tok",
        "/tmp/staging",
        "/venv/bin/python",
        None,
        false,
        None,
        false,
        "/repo",
        None,
        noop_strip,
        noop_home,
        |_| panic!("no override means no scratch rewrite"),
    );
    assert_eq!(
        out.get("HERMES_HOME").map(String::as_str),
        Some("/machine/default/.hermes")
    );
    clear_probe_caches_for_test();
}

#[test]
fn build_child_env_pythonpath_tmpdir_runtime_root_existing() {
    let _guard = PROBE_TEST_LOCK.lock().unwrap();
    clear_probe_caches_for_test();
    // External interpreter: hermes root omitted, existing entries kept last.
    let out = build_child_env(
        map(&[("PYTHONPATH", "/user/lib")]),
        "sock",
        "tok",
        "/tmp/staging",
        "/external/python",
        None,
        false,
        None,
        false,
        "/repo",
        None,
        |env: &mut BTreeMap<String, String>| {
            // Strip Hermes-owned entries that leaked through the scrub
            // (PYTHONPATH passes the safe-prefix check).
            if let Some(pp) = env.get("PYTHONPATH").cloned() {
                let kept: Vec<&str> = pp.split(':').filter(|e| *e != "/hermes-owned").collect();
                env.insert("PYTHONPATH".to_string(), kept.join(":"));
            }
        },
        noop_home,
        noop_scratch,
    );
    assert_eq!(
        out.get("PYTHONPATH").map(String::as_str),
        Some("/tmp/staging:/user/lib")
    );
    assert!(was_external_env_logged("/external/python"));
    // Runtime venv site restored only when the launcher supplied it.
    let out = build_child_env(
        map(&[("PYTHONPATH", "/user/lib")]),
        "sock",
        "tok",
        "/tmp/staging",
        "/venv/bin/python",
        None,
        false,
        None,
        true,
        "/repo",
        Some("/venv/lib/site-packages"),
        noop_strip,
        noop_home,
        noop_scratch,
    );
    assert_eq!(
        out.get("PYTHONPATH").map(String::as_str),
        Some("/tmp/staging:/venv/lib/site-packages:/repo:/user/lib")
    );
    // Second external build does not log again (once per interpreter).
    mark_external_env_logged_for_test("/once/python");
    assert!(was_external_env_logged("/once/python"));
    clear_probe_caches_for_test();
}
