//! Shared path validation helpers for tool implementations.
//!
//! PARITY: tools/path_security.py @ a6d60ed (34-line shim) forwards to
//! utils/path_safety.py @ a6d60ed (whole module): `validate_within_dir`,
//! `has_traversal_component`, `has_unsafe_path_chars`.

use std::path::Path;

/// Resolve a path like Python's `Path.resolve()`: follows symlinks and
/// normalizes `..` even when the final component doesn't exist yet (Rust's
/// `canonicalize` requires existence).
fn resolve(path: &Path) -> std::io::Result<std::path::PathBuf> {
    if let Ok(c) = path.canonicalize() {
        return Ok(c);
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    loop {
        match cur.canonicalize() {
            Ok(c) => {
                let mut resolved = c;
                for comp in missing.iter().rev() {
                    resolved.push(comp);
                }
                return Ok(resolved);
            }
            Err(_) => match cur.file_name() {
                Some(name) => {
                    missing.push(name.to_os_string());
                    match cur.parent() {
                        Some(p) => cur = p,
                        None => {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                "cannot resolve path",
                            ))
                        }
                    }
                }
                None => return Ok(path.to_path_buf()),
            },
        }
    }
}

// PARITY: `has_traversal_component` — cheap pre-check for a literal `..`
// path component before full resolution. `Path::components` normalizes, so
// the check matches on `Component::ParentDir` exactly (no substring false
// positives on `...` or `..b`). `"a/../b"` yields `[a, ParentDir, b]`
// lexically (no I/O) — `true`, matching `".." in Path.parts`.
pub fn has_traversal_component(path_str: &str) -> bool {
    use std::path::Component;
    Path::new(path_str)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

/// Ensure *path* resolves to a location within *root*. Returns an error
/// message string when validation fails, or None when safe.
/// PARITY: upstream returns `f"Path escapes allowed directory: {exc}"`.
pub fn validate_within_dir(path: &Path, root: &Path) -> Option<String> {
    match (resolve(path), resolve(root)) {
        (Ok(resolved), Ok(root_resolved)) => {
            if resolved.starts_with(&root_resolved) {
                None
            } else {
                Some(format!(
                    "Path escapes allowed directory: {} is not in the subpath of {}",
                    resolved.display(),
                    root_resolved.display()
                ))
            }
        }
        (Err(e), _) => Some(format!("Path escapes allowed directory: {e}")),
        (_, Err(e)) => Some(format!("Path escapes allowed directory: {e}")),
    }
}

/// True when *path_str* holds control chars or line separators.
/// PARITY: upstream `_UNSAFE_PATH_CHARS = re.compile(r"[\x00-\x1f\x7f\x85\u2028\u2029]")`;
/// NEL U+0085 plus LS/PS; newline-bearing names corrupt line-delimited protocols.
pub fn has_unsafe_path_chars(path_str: &str) -> bool {
    path_str.chars().any(|c| {
        matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}' | '\u{85}' | '\u{2028}' | '\u{2029}')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_within_dir() {
        let dir = std::env::temp_dir().join("hfs_path_test");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(validate_within_dir(&dir.join("a.txt"), &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_outside_dir() {
        let dir = std::env::temp_dir().join("hfs_path_test2");
        std::fs::create_dir_all(&dir).unwrap();
        let outside = std::env::temp_dir();
        let err = validate_within_dir(&outside, &dir);
        assert!(err.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
