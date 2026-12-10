//! Shared path validation helpers for tool implementations (skills, cron,
//! credential files).
//!
//! PARITY: `utils/path_safety.py` @ a6d60ed (whole module, 30 lines).
//!
//! `Path.resolve()` in Python resolves symlinks and `..` without requiring
//! the path to exist; the Rust equivalent here canonicalizes via
//! `std::fs::canonicalize` where possible and falls back to a lexical
//! normalization of the absolute path for not-yet-existing tails. The
//! error message shape matches upstream (`Path escapes allowed directory:
//! {exc}`); the `{exc}` payload is the io error's display, where Python's
//! `relative_to` ValueError text differs — documented divergence, callers
//! key on the prefix.

use std::path::{Component, Path};

/// Error message if *path* does not resolve inside *root* (symlinks and
/// `..` followed).
///
/// PARITY: `validate_within_dir` (upstream lines 8-14).
pub fn validate_within_dir(path: &Path, root: &Path) -> Option<String> {
    let resolved_path = resolve(path);
    let resolved_root = resolve(root);
    match resolved_path.strip_prefix(&resolved_root) {
        Ok(_) => None,
        Err(exc) => Some(format!("Path escapes allowed directory: {exc}")),
    }
}

/// Cheap pre-check for a literal `..` component before full resolution.
///
/// PARITY: `has_traversal_component` (upstream lines 17-19). Only a whole
/// `..` path component counts (`...` and `a/../b` first form: `..` alone
/// yes, `...` no); string containment inside a component does not.
pub fn has_traversal_component(path_str: &str) -> bool {
    Path::new(path_str)
        .components()
        .any(|component| component == Component::ParentDir)
}

/// True when *path_str* contains control characters or line separators.
///
/// PARITY: `has_unsafe_path_chars` (upstream lines 21-30). The class is
/// C0 controls, DEL, NEL (U+0085), LS (U+2028) and PS (U+2029): newline-
/// bearing paths are legal POSIX names, but they corrupt line-delimited
/// protocols (MEDIA: tags) and forge log lines.
pub fn has_unsafe_path_chars(path_str: &str) -> bool {
    path_str.chars().any(|c| {
        matches!(
            c,
            '\u{0}'..='\u{1f}' | '\u{7f}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    })
}

/// Resolve *path* like Python's `Path.resolve()`: symlinks followed, `.` /
/// `..` normalized, relative paths anchored at the current directory.
///
/// Canonicalize covers the existing prefix; the non-existing tail is
/// normalized lexically on top of it. A path whose existing prefix cannot
/// be canonicalized (permission error) resolves lexically from the
/// absolute form.
fn resolve(path: &Path) -> std::path::PathBuf {
    let absolute = absolute_lexical(path);
    // Longest existing ancestor canonicalizes; re-append the tail.
    let mut ancestor = absolute.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(ancestor) {
            Ok(canonical) => {
                let mut resolved = canonical;
                for component in tail.iter().rev() {
                    // Tail components are plain names (ParentDir/CurDir were
                    // folded by absolute_lexical), so push is safe.
                    resolved.push(component);
                }
                return resolved;
            }
            Err(_) => match ancestor.parent() {
                Some(parent) => {
                    if let Some(name) = ancestor.file_name() {
                        tail.push(name.to_os_string());
                    }
                    ancestor = parent;
                }
                None => return absolute,
            },
        }
    }
}

/// Lexical absolute form: join the current directory for relative paths,
/// fold `.` and `..` components without touching the filesystem.
fn absolute_lexical(path: &Path) -> std::path::PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("/"))
            .join(path)
    };
    let mut out = std::path::PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push("/");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_component_only_for_literal_parent_dir() {
        assert!(has_traversal_component("../x"));
        assert!(has_traversal_component("a/../b"));
        assert!(!has_traversal_component(".../x"));
        assert!(!has_traversal_component("a/..b/c"));
        assert!(!has_traversal_component("a/b"));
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
        assert!(!has_unsafe_path_chars("with space/and-dash_name"));
    }
}
