//! Rust parity tests for `utils.path_safety` @ a6d60ed.
//!
//! PARITY: `utils/path_safety.py` @ a6d60ed (whole module).
//!
//! The pinned tree has no dedicated test file for this module; these
//! cases are derived from its contract and make no oracle claim beyond
//! the documented behavior (symlinks/`..` followed, literal-`..`
//! pre-check, control/line-separator class).

use hermes_utils::path_safety::{
    has_traversal_component, has_unsafe_path_chars, validate_within_dir,
};
use std::path::Path;

#[cfg(unix)]
fn symlink_or_skip(link: &Path, target: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

// TIER: unit — paths inside the root validate clean (existing and
// not-yet-existing tails alike).
#[test]
fn unit_inside_root_is_clean() {
    let root = Path::new("/tmp/hermes_path_safety_root/sub");
    assert_eq!(
        validate_within_dir(Path::new("/tmp/hermes_path_safety_root/sub/file.txt"), root),
        None
    );
    assert_eq!(
        validate_within_dir(Path::new("/tmp/hermes_path_safety_root/sub"), root),
        None
    );
    assert_eq!(
        validate_within_dir(
            Path::new("/tmp/hermes_path_safety_root/sub/deep/new/file.txt"),
            root
        ),
        None
    );
}

// TIER: unit — `..` escape is reported with the upstream message prefix.
#[test]
fn unit_dotdot_escape_is_reported() {
    let root = Path::new("/tmp/hermes_path_safety_root/sub");
    let err = validate_within_dir(
        Path::new("/tmp/hermes_path_safety_root/sub/../secret"),
        root,
    )
    .expect("escape must be reported");
    assert!(err.starts_with("Path escapes allowed directory: "), "{err}");
    // Sibling whose name merely shares the root's prefix string.
    assert!(
        validate_within_dir(Path::new("/tmp/hermes_path_safety_root/sub2/file"), root).is_some()
    );
}

// TIER: unit — a symlinked child pointing outside the root is an escape
// (full resolution, not lexical).
#[cfg(unix)]
#[test]
fn unit_symlink_escape_is_reported() {
    let base = std::env::temp_dir().join(format!("hermes_path_safety_{}", std::process::id()));
    let root = base.join("root");
    let outside = base.join("outside");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&root).expect("root");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::write(outside.join("secret.txt"), "x").expect("secret");
    if !symlink_or_skip(&root.join("link"), &outside) {
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    let err = validate_within_dir(&root.join("link/secret.txt"), &root)
        .expect("symlink escape must be reported");
    assert!(err.starts_with("Path escapes allowed directory: "), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

// TIER: unit — literal `..` component pre-check.
#[test]
fn unit_traversal_component_precheck() {
    assert!(has_traversal_component(".."));
    assert!(has_traversal_component("a/../../b"));
    assert!(has_traversal_component("../secret"));
    assert!(!has_traversal_component(".../x"));
    assert!(!has_traversal_component("a/b..c/d"));
    assert!(!has_traversal_component(""));
    assert!(!has_traversal_component("a/b/c"));
}

// TIER: unit — unsafe character class: C0, DEL, NEL, LS, PS; ordinary
// path characters (including space and multibyte text) are clean.
#[test]
fn unit_unsafe_path_chars_class() {
    assert!(has_unsafe_path_chars("a\tb"));
    assert!(has_unsafe_path_chars("a\u{0}b"));
    assert!(has_unsafe_path_chars("a\u{1f}b"));
    assert!(has_unsafe_path_chars("a\u{7f}b"));
    assert!(has_unsafe_path_chars("a\u{85}b"));
    assert!(has_unsafe_path_chars("a\u{2028}b"));
    assert!(has_unsafe_path_chars("a\u{2029}b"));
    assert!(!has_unsafe_path_chars("/home/user/project file-1.txt"));
    assert!(!has_unsafe_path_chars("caf\u{e9}/na\u{ef}ve"));
    assert!(!has_unsafe_path_chars(""));
}
