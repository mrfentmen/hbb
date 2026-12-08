//! Rust parity tests for `utils/path_safety.py` @ a6d60ed. No dedicated
//! upstream test file at the pin; these cases pin containment, the literal
//! `..` pre-check, and the unsafe-character class.

use hermes_utils::path_safety::{
    has_traversal_component, has_unsafe_path_chars, validate_within_dir,
};
use std::fs;

#[test]
fn path_inside_root_is_allowed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("root");
    fs::create_dir_all(&root).expect("mkdir");
    assert_eq!(validate_within_dir(&root.join("a.txt"), &root), None);
}

#[test]
fn path_outside_root_is_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("root");
    fs::create_dir_all(&root).expect("mkdir");
    let error = validate_within_dir(temp.path(), &root).expect("escape error");
    assert!(error.starts_with("Path escapes allowed directory:"), "{error}");
}

#[test]
fn traversal_precheck_fires_only_on_a_literal_dotdot_component() {
    assert!(has_traversal_component("a/../b"));
    assert!(has_traversal_component(".."));
    assert!(has_traversal_component("/x/y/../z"));
    assert!(!has_traversal_component("a/b/c"));
    assert!(!has_traversal_component("a/.../b"));
    assert!(!has_traversal_component("a/..b"));
}

#[test]
fn unsafe_chars_cover_controls_and_unicode_line_separators() {
    for unsafe_path in [
        "a\0b",
        "a\nb",
        "a\u{7f}b",
        "a\u{85}b",
        "a\u{2028}b",
        "a\u{2029}b",
    ] {
        assert!(has_unsafe_path_chars(unsafe_path), "{unsafe_path:?}");
    }
    assert!(!has_unsafe_path_chars("a/b/c"));
    assert!(!has_unsafe_path_chars("café/path"));
}
