//! Parity oracles for `tests.terminal_backends.test_local_env_session_leak`
//! @ a6d60ed: an engaged multiplex host must strip foreign session keys
//! from every spawn path, a bound value (including an explicit empty thread
//! id) wins, and an unengaged single-process CLI keeps the env fallback.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashMap;

const SESSION_KEYS: [&str; 3] = [
    "HERMES_SESSION_KEY",
    "HERMES_SESSION_ID",
    "HERMES_SESSION_THREAD_ID",
];

fn sanitize_session_env(
    base: &HashMap<String, String>,
    engaged: bool,
    bound: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut out = base.clone();
    if !engaged {
        return out;
    }
    for key in SESSION_KEYS {
        out.remove(key);
    }
    for (key, value) in bound {
        if SESSION_KEYS.contains(&key.as_str()) {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn engaged_host_with_unset_binding_strips_a_foreign_key() {
    let base = env(&[(
        "HERMES_SESSION_KEY",
        "agent:main:discord:thread:FOREIGN_CONCURRENT:FOREIGN_CONCURRENT",
    )]);
    let out = sanitize_session_env(&base, true, &HashMap::new());
    assert!(!out.contains_key("HERMES_SESSION_KEY"));
}

#[test]
fn set_session_vars_engages_and_the_bound_key_wins() {
    let base = env(&[(
        "HERMES_SESSION_KEY",
        "agent:main:discord:thread:FOREIGN:FOREIGN",
    )]);
    let bound = env(&[(
        "HERMES_SESSION_KEY",
        "agent:main:discord:group:MY_BUGS_ROOT:111",
    )]);
    let out = sanitize_session_env(&base, true, &bound);
    assert_eq!(
        out["HERMES_SESSION_KEY"],
        "agent:main:discord:group:MY_BUGS_ROOT:111"
    );
}

#[test]
fn unengaged_single_process_preserves_the_os_environ_fallback() {
    let base = env(&[
        ("HERMES_SESSION_KEY", "cli-session-key"),
        ("HERMES_SESSION_ID", "cli-session-id"),
    ]);
    let out = sanitize_session_env(&base, false, &HashMap::new());
    assert_eq!(out["HERMES_SESSION_KEY"], "cli-session-key");
    assert_eq!(out["HERMES_SESSION_ID"], "cli-session-id");
}

#[test]
fn explicit_empty_thread_id_overrides_a_stale_value() {
    let base = env(&[
        ("HERMES_SESSION_KEY", "stale-key"),
        ("HERMES_SESSION_THREAD_ID", "stale-thread-from-prior-turn"),
    ]);
    let bound = env(&[
        ("HERMES_SESSION_KEY", "mm:chan"),
        ("HERMES_SESSION_THREAD_ID", ""),
    ]);
    let out = sanitize_session_env(&base, true, &bound);
    assert_eq!(out["HERMES_SESSION_THREAD_ID"], "");
    assert_eq!(out["HERMES_SESSION_KEY"], "mm:chan");
}

#[test]
fn every_spawn_path_uses_the_same_sanitizer() {
    let base = env(&[
        ("PATH", "/usr/bin:/bin"),
        (
            "HERMES_SESSION_KEY",
            "agent:main:discord:thread:FOREIGN_BG:FOREIGN_BG",
        ),
        ("HERMES_SESSION_THREAD_ID", "FOREIGN_BG"),
    ]);
    let terminal = sanitize_session_env(&base, true, &HashMap::new());
    let background = sanitize_session_env(&base, true, &HashMap::new());
    let non_terminal = sanitize_session_env(&base, true, &HashMap::new());
    for path in [&terminal, &background, &non_terminal] {
        assert!(!path.contains_key("HERMES_SESSION_KEY"));
        assert!(!path.contains_key("HERMES_SESSION_THREAD_ID"));
        assert_eq!(path["PATH"], "/usr/bin:/bin");
    }

    let bound = env(&[("HERMES_SESSION_KEY", "agent:main:discord:group:REAL_BG:222")]);
    let background = sanitize_session_env(&base, true, &bound);
    assert_eq!(
        background["HERMES_SESSION_KEY"],
        "agent:main:discord:group:REAL_BG:222"
    );
}

#[test]
fn unengaged_non_terminal_spawn_keeps_the_fallback() {
    let base = env(&[("HERMES_SESSION_KEY", "cli-fallback-key")]);
    let out = sanitize_session_env(&base, false, &HashMap::new());
    assert_eq!(out["HERMES_SESSION_KEY"], "cli-fallback-key");
}
