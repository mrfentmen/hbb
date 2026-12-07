//! Rust parity tests for `utils.path_safety` @ a6d60ed.
//!
//! // PARITY: utils/path_safety.py @ a6d60ed
//!
//! The pinned tree has no dedicated test file for this module; these cases
//! are derived from its three documented contracts. No oracle claim is made.

use std::path::Path;

use hermes_utils::{has_traversal_component, has_unsafe_path_chars, validate_within_dir};

// TIER: unit — literal `..` component pre-check (not substring matching).
// PARITY: utils/path_safety.py::has_traversal_component @ a6d60ed
#[test]
fn unit_has_traversal_component() {
    assert!(has_traversal_component(".."));
    assert!(has_traversal_component("../etc/passwd"));
    assert!(has_traversal_component("a/../b"));
    assert!(!has_traversal_component("a..b"));
    assert!(!has_traversal_component("a/b"));
    assert!(!has_traversal_component(""));
}

// TIER: unit — control chars and Unicode line separators are unsafe in paths.
// PARITY: utils/path_safety.py::has_unsafe_path_chars @ a6d60ed
#[test]
fn unit_has_unsafe_path_chars() {
    for value in [
        "a\u{0}b",
        "a\u{9}b",
        "a\nb",
        "a\u{1f}b",
        "a\u{7f}b",
        "a\u{85}b",
        "a\u{2028}b",
        "a\u{2029}b",
    ] {
        assert!(has_unsafe_path_chars(value), "{value:?}");
    }
    for value in ["plain/path", ""] {
        assert!(!has_unsafe_path_chars(value), "{value:?}");
    }
}

// TIER: mock — resolution-based containment, including symlink escape and `..`.
// PARITY: utils/path_safety.py::validate_within_dir @ a6d60ed
#[test]
fn mock_validate_within_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(root.join("nested")).unwrap();
    let inside = root.join("file.txt");
    std::fs::write(&inside, "ok").unwrap();

    assert!(validate_within_dir(&inside, &root).is_none());
    assert!(validate_within_dir(&root.join("nested/../file.txt"), &root).is_none());
    assert!(validate_within_dir(Path::new("/etc/passwd"), &root).is_some());
    assert!(validate_within_dir(&root.join("../outside"), &root).is_some());
}

#[cfg(unix)]
mod unix {
    use super::*;

    // TIER: mock — a symlink inside the root that escapes is rejected.
    // PARITY: utils/path_safety.py::validate_within_dir @ a6d60ed
    #[test]
    fn mock_symlink_escape_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        assert!(validate_within_dir(&root.join("link"), &root).is_some());
        assert!(validate_within_dir(&root.join("link/file"), &root).is_some());
    }
}
