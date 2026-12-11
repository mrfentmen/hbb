//! Parity oracles for `tests.terminal_backends.test_docker_environment`
//! @ a6d60ed. Covers env-name filtering, Docker label sanitizing,
//! persistent sandbox directory naming, shm-size detection and reuse
//! fingerprint stability (incl. volatile temp skills copies).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn normalize_env_dict(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .filter(|(key, _)| {
            let mut chars = key.chars();
            matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn sanitize_label_value(value: Option<&str>) -> String {
    let mut out: String = value
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out.push_str("unknown");
    }
    out.truncate(63);
    out
}

fn sandbox_dir_name(value: Option<&str>) -> String {
    let raw = value.unwrap_or("");
    let safe = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    let mut out = safe.trim_matches(|c| c == '.' || c == '_').to_string();
    if out.is_empty() || out == ".." || out == "." {
        out.push_str("default");
    }
    out.truncate(128);
    if out.is_empty() {
        out.push_str("default");
    }
    out
}

fn extra_args_set_shm_size(args: Option<&[&str]>) -> bool {
    args.unwrap_or_default()
        .iter()
        .any(|arg| *arg == "--shm-size" || arg.starts_with("--shm-size="))
}

fn fingerprint(image: &str, mounts: &[&str], hermes_home: &str) -> u64 {
    let mut stable_mounts: Vec<&str> = mounts
        .iter()
        .copied()
        .filter(|spec| !spec.contains("hermes-skills-safe-"))
        .collect();
    stable_mounts.sort();
    let mut hasher = DefaultHasher::new();
    image.hash(&mut hasher);
    stable_mounts.hash(&mut hasher);
    hermes_home.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn normalize_env_dict_filters_invalid_variable_names() {
    let result = normalize_env_dict(&[
        ("VALID_KEY", "ok"),
        ("123bad", "rejected"),
        ("", "rejected"),
        ("also valid", "rejected"),
        ("GOOD", "ok"),
    ]);
    assert_eq!(
        result,
        vec![
            ("VALID_KEY".to_string(), "ok".to_string()),
            ("GOOD".to_string(), "ok".to_string())
        ]
    );
}

#[test]
fn label_values_are_queryable_tokens() {
    assert_eq!(
        sanitize_label_value(Some("plain-name_1.0")),
        "plain-name_1.0"
    );
    assert_eq!(sanitize_label_value(Some("with/slash")), "with_slash");
    assert_eq!(sanitize_label_value(Some("with:colon")), "with_colon");
    assert_eq!(sanitize_label_value(Some("emoji-😀-here")), "emoji-_-here");
    assert_eq!(sanitize_label_value(Some("")), "unknown");
    assert_eq!(sanitize_label_value(None), "unknown");
    assert_eq!(sanitize_label_value(Some(&"x".repeat(100))).len(), 63);
}

#[test]
fn sandbox_dir_names_are_mountable_and_collision_safe() {
    for name in ["default", "bench-env", "astropy__astropy-12907", "v1.2.3_x"] {
        assert_eq!(sandbox_dir_name(Some(name)), name);
    }
    for value in [
        "session:agent:main:telegram:dm:8439114563",
        "task/with:weird*chars",
        "..\\..\\escape",
        "../../etc",
    ] {
        let name = sandbox_dir_name(Some(value));
        assert!(
            !name.contains(':') && !name.contains('/') && !name.contains('\\'),
            "{name}"
        );
    }
    assert!(sandbox_dir_name(Some(&format!("session:{}", "x:".repeat(500)))).len() <= 128);
    for value in [None, Some(""), Some("."), Some(".."), Some("  ")] {
        let name = sandbox_dir_name(value);
        assert!(!name.is_empty() && name != "." && name != "..");
        assert!(!name.contains(':') && !name.contains('/') && !name.contains('\\'));
    }
    assert_ne!(
        sandbox_dir_name(Some("session:agent:telegram:dm:111")),
        sandbox_dir_name(Some("session:agent:telegram:dm:222"))
    );
}

#[test]
fn shm_size_detection_matches_docker_shorthand() {
    assert!(extra_args_set_shm_size(Some(&["--shm-size", "2g"])));
    assert!(extra_args_set_shm_size(Some(&["--shm-size=2g"])));
    assert!(!extra_args_set_shm_size(Some(&["--memory", "512m"])));
    assert!(!extra_args_set_shm_size(Some(&[])));
    assert!(!extra_args_set_shm_size(None));
}

#[test]
fn reuse_fingerprint_tracks_immutable_config_only() {
    let base = fingerprint(
        "python:3.11",
        &["-v", "volume-a:/workspace"],
        "/profiles/alpha",
    );
    assert_eq!(
        base,
        fingerprint(
            "python:3.11",
            &["-v", "volume-a:/workspace"],
            "/profiles/alpha"
        )
    );
    assert_ne!(
        base,
        fingerprint(
            "python:3.12",
            &["-v", "volume-a:/workspace"],
            "/profiles/alpha"
        )
    );
    assert_ne!(
        base,
        fingerprint(
            "python:3.11",
            &["-v", "volume-b:/workspace"],
            "/profiles/alpha"
        )
    );
    assert_ne!(
        base,
        fingerprint(
            "python:3.11",
            &["-v", "volume-a:/workspace"],
            "/profiles/beta"
        )
    );

    let process_a = fingerprint(
        "python:3.11",
        &[
            "-v",
            "/tmp/hermes-skills-safe-a1b2c3:/root/.hermes/skills:ro",
            "-v",
            "/data:/data:ro",
        ],
        "/profiles/alpha",
    );
    let process_b = fingerprint(
        "python:3.11",
        &[
            "-v",
            "/tmp/hermes-skills-safe-d4e5f6:/root/.hermes/skills:ro",
            "-v",
            "/data:/data:ro",
        ],
        "/profiles/alpha",
    );
    assert_eq!(process_a, process_b);
    assert_ne!(
        process_a,
        fingerprint(
            "python:3.11",
            &[
                "-v",
                "/tmp/hermes-skills-safe-a1b2c3:/root/.hermes/skills:ro",
                "-v",
                "/other-data:/data:ro",
            ],
            "/profiles/alpha"
        )
    );
}
