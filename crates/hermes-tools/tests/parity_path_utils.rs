//! Parity oracles for `terminal_backends/path_utils.py` @ a6d60ed.
//!
//! Mirrors `TestSanitizeTaskIdForPath` in upstream
//! `tests/terminal_backends/test_base_environment.py`.

use std::fs;

use tempfile::TempDir;

// `src/lib.rs` is owned by OpenCode-2 (module declarations route through that
// lane), so this test includes the source directly instead of editing it.
#[path = "../src/path_utils.rs"]
mod path_utils;

use path_utils::{sanitize_task_id_for_path, SANDBOX_DIR_MAX_LEN};

#[test]
fn docker_unsafe_characters_are_replaced() {
    let out = sanitize_task_id_for_path("session:agent:main:telegram:dm:12345");
    assert!(!out.contains(':'));
    assert!(!out.contains('/'));
    assert!(!out.contains('\\'));
}

#[test]
fn safe_ids_pass_through_verbatim() {
    for value in ["default", "task-01.abc_def", "astropy__astropy-12907"] {
        assert_eq!(sanitize_task_id_for_path(value), value);
    }
}

#[test]
fn deterministic_and_collision_free_for_distinct_inputs() {
    assert_eq!(
        sanitize_task_id_for_path("a:b"),
        sanitize_task_id_for_path("a:b")
    );
    // Substitution alone is not injective — the digest must disambiguate.
    assert_ne!(
        sanitize_task_id_for_path("a:b"),
        sanitize_task_id_for_path("a_b")
    );
    assert_ne!(
        sanitize_task_id_for_path("!!!"),
        sanitize_task_id_for_path("@@@")
    );
}

#[test]
fn empty_and_traversal_inputs_are_neutralized() {
    assert_eq!(sanitize_task_id_for_path(""), "default");
    for value in [".", "..", "../../etc", "..\\..\\escape"] {
        let out = sanitize_task_id_for_path(value);
        assert_ne!(out, ".");
        assert_ne!(out, "..");
        assert!(!out.contains('/'));
        assert!(!out.contains('\\'));
    }
}

#[test]
fn oversized_input_truncates_with_unique_digest() {
    let long_a = "a".repeat(300) + ":1";
    let long_b = "a".repeat(300) + ":2";
    let out_a = sanitize_task_id_for_path(&long_a);
    let out_b = sanitize_task_id_for_path(&long_b);
    assert!(out_a.chars().count() <= SANDBOX_DIR_MAX_LEN);
    assert!(!out_a.contains(':'));
    assert_ne!(out_a, out_b);
}

#[test]
fn rewritten_names_pin_upstream_sha256_prefix() {
    // hexdigest()[:12] of `a:b`; plain substitution would return `a_b`.
    assert_eq!(sanitize_task_id_for_path("a:b"), "a_b-6783a31eabf6");
    assert_eq!(sanitize_task_id_for_path("a_b"), "a_b");
    // One non-ASCII code point becomes one '_', then the stem strips it.
    assert_eq!(sanitize_task_id_for_path("café"), "caf-850f7dc43910");
}

#[test]
fn pass_through_rejects_dot_dirs_and_trailing_dot_or_space() {
    for value in [".", "..", "task.", "task "] {
        let out = sanitize_task_id_for_path(value);
        assert_ne!(out, value);
        assert!(!out.ends_with('.'));
        assert!(!out.ends_with(' '));
    }
    assert_eq!(sanitize_task_id_for_path(&"a".repeat(128)), "a".repeat(128));
    let long = "a".repeat(129);
    let out = sanitize_task_id_for_path(&long);
    assert_ne!(out, long);
    assert_eq!(out.chars().count(), SANDBOX_DIR_MAX_LEN);
}

#[test]
fn sanitized_dir_is_creatable() {
    let tmp = TempDir::new().expect("tmp dir");
    let target = tmp.path().join("docker").join(sanitize_task_id_for_path(
        "session:agent:main:telegram:dm:12345",
    ));
    fs::create_dir_all(&target).expect("create sandbox dir");
    assert!(target.is_dir());
}
