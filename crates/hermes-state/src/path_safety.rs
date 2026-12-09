//! Shared path validation helpers for tool implementations (skills,
//! cron, credential files).
//!
//! PARITY: `utils/path_safety.py` @ a6d60ed (whole module). Upstream
//! lives in the `utils` package, whose Rust counterpart `hermes-utils`
//! is another lane's crate; the state crate is the owned home that
//! already carries persistence-adjacent path checks, so the port sits
//! here until the utils lane claims it.

use std::path::{Component, Path};

/// Error message if *path* does not resolve inside *root* (symlinks and
/// `..` followed), else `None`.
///
/// PARITY: `validate_within_dir` — both paths canonicalized (upstream
/// `resolve()`), the refusal formats the underlying error.
pub fn validate_within_dir(path: &Path, root: &Path) -> Option<String> {
    let resolved = resolve_like_python(path);
    let root = resolve_like_python(root);
    if resolved.starts_with(&root) {
        None
    } else {
        Some(format!(
            "Path escapes allowed directory: {path:?} is not under {root:?}"
        ))
    }
}

/// `Path.resolve()` semantics: canonicalize what exists (following
/// symlinks), and lexically absolutize the rest — Python's resolve is
/// non-strict, so a not-yet-created path inside the root still passes.
fn resolve_like_python(path: &Path) -> std::path::PathBuf {
    if let Ok(found) = std::fs::canonicalize(path) {
        return found;
    }
    // Walk up to the nearest existing ancestor, canonicalize it, then
    // append the remaining components with `.`/`..` collapsed lexically.
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = path;
    loop {
        if let Ok(found) = std::fs::canonicalize(cursor) {
            let mut out = found;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return lexical_clean(&out);
        }
        match (cursor.file_name(), cursor.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                cursor = parent;
            }
            _ => return lexical_clean(path),
        }
    }
}

fn lexical_clean(path: &Path) -> std::path::PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = std::path::PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Cheap pre-check for a literal `..` component before full resolution.
///
/// PARITY: `has_traversal_component` — `".." in Path(path_str).parts`;
/// on POSIX a `..` inside one component (`"a..b"`) is not a component.
pub fn has_traversal_component(path_str: &str) -> bool {
    Path::new(path_str)
        .components()
        .any(|component| component == Component::ParentDir)
}

/// True when *path_str* contains control characters or Unicode line
/// separators (NEL, LS, PS).
///
/// PARITY: `has_unsafe_path_chars` — newline-bearing paths are legal
/// POSIX names, but they corrupt line-delimited protocols (`MEDIA:`
/// tags) and forge log lines.
pub fn has_unsafe_path_chars(path_str: &str) -> bool {
    path_str
        .chars()
        .any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}' | '\u{85}' | '\u{2028}' | '\u{2029}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_dir_accepts_nested_and_root_itself() {
        let root = std::env::temp_dir();
        assert!(validate_within_dir(&root, &root).is_none());
        assert!(validate_within_dir(&root.join("sub/file"), &root.join("sub")).is_none());
    }

    #[test]
    fn within_dir_refuses_escape_and_missing() {
        let root = std::env::temp_dir();
        let outside = root.join("../outside-marker");
        let err = validate_within_dir(&outside, &root.join("sub"));
        assert!(err.expect("escape refuses").contains("Path escapes allowed directory"));
        // Python resolve() is non-strict: not-yet-created paths inside
        // the root pass; an escape through `..` still refuses.
        let missing = root.join("no-such-dir-xyz/file");
        assert!(validate_within_dir(&missing, &root).is_none());
        let err = validate_within_dir(&root.join("sub/../../outside-marker"), &root.join("sub"));
        assert!(err.expect("dotdot escape refuses").contains("Path escapes allowed directory"));
    }

    #[test]
    fn traversal_component_is_literal_parent_only() {
        assert!(has_traversal_component("../x"));
        assert!(has_traversal_component("a/../b"));
        assert!(!has_traversal_component("a..b/c"));
        assert!(!has_traversal_component("/abs/path"));
        assert!(!has_traversal_component(""));
    }

    #[test]
    fn unsafe_chars_cover_controls_and_line_separators() {
        assert!(has_unsafe_path_chars("a\nb"));
        assert!(has_unsafe_path_chars("a\rb"));
        assert!(has_unsafe_path_chars("a\u{7f}b"));
        assert!(has_unsafe_path_chars("a\u{85}b"));
        assert!(has_unsafe_path_chars("a\u{2028}b"));
        assert!(has_unsafe_path_chars("a\u{2029}b"));
        assert!(!has_unsafe_path_chars("normal/path-1.txt"));
        assert!(!has_unsafe_path_chars(""));
    }
}
