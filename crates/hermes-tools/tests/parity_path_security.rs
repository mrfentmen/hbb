//! Parity tests for `tools/path_security.py` @ a6d60ed (shim to
//! `utils/path_safety.py` @ a6d60ed).
//!
//! Oracle: source-as-oracle (`utils/path_safety.py`, 30 LOC; no dedicated
//! upstream test file). Callers pin behaviour: `tools/tts_tool.py` uses
//! `has_unsafe_path_chars` + `has_traversal_component`;
//! `tools/skills_tool_plugin.py` and `tools/skill_manager_tool.py` use
//! `has_traversal_component` + `validate_within_dir`.

use hermes_tools::path_security::{
    has_traversal_component, has_unsafe_path_chars, validate_within_dir,
};

/// Cheap pre-check fires on a literal `..` component only.
#[test]
fn traversal_precheck_fires_only_on_dotdot() {
    assert!(has_traversal_component("a/../b"));
    assert!(has_traversal_component(".."));
    assert!(has_traversal_component("/x/y/../z"));
    assert!(has_traversal_component("../a"));
    assert!(!has_traversal_component("a/b/c"));
    assert!(!has_traversal_component("a/.../b"));
    assert!(!has_traversal_component("a/..b"));
    assert!(!has_traversal_component(""));
}

/// Containment: inside → None; outside → upstream message prefix.
#[test]
fn validate_within_dir_matches_upstream_contract() {
    let dir = std::env::temp_dir().join("hps_parity_check");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(validate_within_dir(&dir.join("a.txt"), &dir), None);
    let err = validate_within_dir(std::env::temp_dir().as_path(), &dir).unwrap();
    assert!(
        err.starts_with("Path escapes allowed directory: "),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Unsafe chars: upstream `[\x00-\x1f\x7f\x85\u2028\u2029]`.
#[test]
fn unsafe_path_chars_matches_upstream_class() {
    assert!(has_unsafe_path_chars("a\nb"));
    assert!(has_unsafe_path_chars("a\tb"));
    assert!(has_unsafe_path_chars("a\x00b"));
    assert!(has_unsafe_path_chars("a\x1fb"));
    assert!(has_unsafe_path_chars("a\x7fb"));
    assert!(has_unsafe_path_chars("a\u{85}b"));
    assert!(has_unsafe_path_chars("a\u{2028}b"));
    assert!(has_unsafe_path_chars("a\u{2029}b"));
    assert!(!has_unsafe_path_chars("normal/path-1.2_x.txt"));
    assert!(!has_unsafe_path_chars(""));
    assert!(!has_unsafe_path_chars("café résumé — path"));
}
