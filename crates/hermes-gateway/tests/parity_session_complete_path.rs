// Tier: unit — mirrors `tests/gateway/test_canonical_complete_path.py` (all
// three oracle cases) plus the source branches the oracle leaves unexercised:
// param validation, the host-cwd gate grammar, authorization ordering, the
// missing-policy arm, `@folder:` filtering and bare `@` hints.
//
// Executable check deferred to CI (RULES §0.1: no project execution in an agent
// session).

use std::collections::HashSet;
use std::fs;

use hermes_gateway::session_complete_path::{
    complete_path, terminal_uses_host_cwd, Refusal, SessionPolicy,
};
use serde_json::{json, Map, Value};

fn params(pairs: &[(&str, &str)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), json!(v)))
        .collect()
}

fn call(
    params: &Map<String, Value>,
    sessions: &[&str],
    authorized: bool,
    profile_id: &str,
    policy: Option<&SessionPolicy>,
) -> Result<Value, Refusal> {
    let ids: HashSet<String> = sessions.iter().map(|s| (*s).to_string()).collect();
    complete_path(params, &ids, authorized, profile_id, policy)
}

fn texts(result: &Value) -> Vec<String> {
    result["items"]
        .as_array()
        .expect("items array")
        .iter()
        .map(|item| item["text"].as_str().expect("item text").to_string())
        .collect()
}

fn local_policy(cwd: &std::path::Path) -> SessionPolicy {
    SessionPolicy {
        cwd: cwd.to_string_lossy().to_string(),
        terminal: json!({"TERMINAL_ENV": "local"}),
    }
}

// Oracle: test_complete_path_lists_the_session_folder.
#[test]
fn lists_the_session_folder_not_the_daemon_folder() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let project = tmp.path().join("project");
    let daemon = tmp.path().join("daemon");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&daemon).unwrap();
    fs::write(project.join("project-notes.md"), "x").unwrap();
    fs::write(daemon.join("daemon-notes.md"), "x").unwrap();
    let policy = local_policy(&project);

    // The client-supplied cwd is deliberately wrong: the root is the policy cwd.
    let p = params(&[
        ("word", "@file:"),
        ("session_id", "s"),
        ("cwd", "/client/claim"),
    ]);
    let result = call(&p, &["s"], true, "/homes/owner", Some(&policy)).unwrap();
    let items = texts(&result);
    assert!(
        items.contains(&"@file:project-notes.md".to_string()),
        "{items:?}"
    );
    assert!(
        !items.iter().any(|t| t.contains("daemon-notes.md")),
        "{items:?}"
    );
    // Item shape mirrors `_item(text, meta, display)` upstream.
    let first = &result["items"][0];
    assert_eq!(first["display"].as_str(), Some("project-notes.md"));
    assert_eq!(first["meta"].as_str(), Some(""));
}

// Oracle: test_complete_path_lists_nothing_for_a_remote_backend_or_without_a_session.
#[test]
fn lists_nothing_without_a_word_or_a_session() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let policy = local_policy(tmp.path());
    let no_session = params(&[("word", "@file:")]);
    assert_eq!(
        call(&no_session, &[], true, "/homes/owner", Some(&policy)).unwrap(),
        json!({"items": []})
    );

    let no_word = params(&[("session_id", "s")]);
    assert_eq!(
        call(&no_word, &["s"], true, "/homes/owner", Some(&policy)).unwrap(),
        json!({"items": []})
    );

    let empty = params(&[]);
    assert_eq!(
        call(&empty, &[], true, "/homes/owner", Some(&policy)).unwrap(),
        json!({"items": []})
    );
}

// Oracle: test_complete_path_refuses_a_session_it_does_not_serve.
#[test]
fn refuses_a_session_it_does_not_serve() {
    let p = params(&[("word", "@file:"), ("session_id", "other")]);
    let refusal = call(&p, &["s"], true, "/homes/owner", None).unwrap_err();
    assert_eq!(refusal, Refusal::NotFound);
    assert_eq!(refusal.reason(), "not_found");
}

#[test]
fn remote_backend_and_missing_policy_list_nothing() {
    let tmp = tempfile::tempdir().expect("temp dir");
    fs::write(tmp.path().join("notes.md"), "x").unwrap();
    let p = params(&[("word", "@file:"), ("session_id", "s")]);

    let ssh = SessionPolicy {
        cwd: tmp.path().to_string_lossy().to_string(),
        terminal: json!({"TERMINAL_ENV": "ssh"}),
    };
    assert_eq!(
        call(&p, &["s"], true, "/homes/owner", Some(&ssh)).unwrap(),
        json!({"items": []})
    );
    assert_eq!(
        call(&p, &["s"], true, "/homes/owner", None).unwrap(),
        json!({"items": []})
    );

    let docker_plain = SessionPolicy {
        cwd: tmp.path().to_string_lossy().to_string(),
        terminal: json!({"TERMINAL_ENV": "docker"}),
    };
    assert_eq!(
        call(&p, &["s"], true, "/homes/owner", Some(&docker_plain)).unwrap(),
        json!({"items": []})
    );

    let docker_mounted = SessionPolicy {
        cwd: tmp.path().to_string_lossy().to_string(),
        terminal: json!({
            "TERMINAL_ENV": "docker",
            "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": "yes",
        }),
    };
    let items = texts(
        &call(&p, &["s"], true, "/homes/owner", Some(&docker_mounted)).unwrap(),
    );
    assert!(items.contains(&"@file:notes.md".to_string()), "{items:?}");
}

#[test]
fn host_cwd_gate_matches_upstream_grammar() {
    assert!(terminal_uses_host_cwd(&json!({}))); // `or 'local'`
    assert!(terminal_uses_host_cwd(
        &json!({"TERMINAL_ENV": "  LOCAL "})
    ));
    assert!(terminal_uses_host_cwd(
        &json!({"TERMINAL_ENV": "docker", "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": "ON"})
    ));
    assert!(terminal_uses_host_cwd(
        &json!({"TERMINAL_ENV": "docker", "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": true})
    ));
    assert!(!terminal_uses_host_cwd(
        &json!({"TERMINAL_ENV": "docker"})
    ));
    assert!(!terminal_uses_host_cwd(&json!({
        "TERMINAL_ENV": "modal",
        "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": "yes",
    })));
    assert!(!terminal_uses_host_cwd(
        &json!({"TERMINAL_ENV": "docker", "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": "0"})
    ));
}

#[test]
fn invalid_params_are_refused_before_any_read() {
    let mut extra = params(&[("word", "@file:"), ("session_id", "s")]);
    extra.insert("cwd_explicit".into(), json!("true"));
    assert_eq!(
        call(&extra, &["s"], true, "/homes/owner", None).unwrap_err(),
        Refusal::InvalidParams
    );

    let non_string = json!({"word": "@file:", "session_id": 7})
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(
        call(&non_string, &["s"], true, "/homes/owner", None).unwrap_err(),
        Refusal::InvalidParams
    );

    // `profile: null` is not a string either, upstream refuses it too.
    let null_profile = json!({"word": "@file:", "session_id": "s", "profile": null})
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(
        call(&null_profile, &["s"], true, "/homes/owner", None).unwrap_err(),
        Refusal::InvalidParams
    );
}

#[test]
fn authority_checks_run_after_the_session_lookup() {
    let missing = params(&[("word", "@file:"), ("session_id", "missing")]);
    assert_eq!(
        call(&missing, &["s"], false, "/homes/owner", None).unwrap_err(),
        Refusal::NotFound
    );

    let known = params(&[("word", "@file:"), ("session_id", "s")]);
    assert_eq!(
        call(&known, &["s"], false, "/homes/owner", None).unwrap_err(),
        Refusal::PermissionDenied
    );

    let foreign = params(&[
        ("word", "@file:"),
        ("session_id", "s"),
        ("profile", "other"),
    ]);
    assert_eq!(
        call(&foreign, &["s"], true, "/homes/current", None).unwrap_err(),
        Refusal::ProfileMismatch
    );

    let own = params(&[
        ("word", "@file:"),
        ("session_id", "s"),
        ("profile", "current"),
    ]);
    assert_eq!(
        call(&own, &["s"], true, "/homes/current", None).unwrap(),
        json!({"items": []})
    );
}

#[test]
fn folder_prefix_lists_only_directories_and_bare_at_offers_hints() {
    let tmp = tempfile::tempdir().expect("temp dir");
    fs::create_dir_all(tmp.path().join("docs")).unwrap();
    fs::write(tmp.path().join("notes.md"), "x").unwrap();
    let policy = local_policy(tmp.path());

    let folders = params(&[("word", "@folder:"), ("session_id", "s")]);
    let items = texts(
        &call(&folders, &["s"], true, "/homes/owner", Some(&policy)).unwrap(),
    );
    assert!(items.contains(&"@folder:docs/".to_string()), "{items:?}");
    assert!(
        !items.iter().any(|t| t.contains("notes.md")),
        "{items:?}"
    );

    let at = params(&[("word", "@"), ("session_id", "s")]);
    let hints = texts(&call(&at, &["s"], true, "/homes/owner", Some(&policy)).unwrap());
    assert!(hints.contains(&"@file:".to_string()), "{hints:?}");
    assert!(hints.contains(&"@folder:".to_string()), "{hints:?}");
}
