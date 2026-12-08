//! Shared path validation helpers for tool implementations (skills, cron,
//! credential files).
//!
//! PARITY: `utils/path_safety.py` @ a6d60ed (whole module).

use std::path::{Component, Path, PathBuf};

/// Resolve like Python's `Path.resolve(strict=False)`: follow symlinks and
/// normalize `..` even when the final component does not exist yet.
fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    if let Ok(canonical) = path.canonicalize() {
        return Ok(canonical);
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path;
    loop {
        match current.canonicalize() {
            Ok(canonical) => {
                let mut resolved = canonical;
                for component in missing.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(_) => match current.file_name() {
                Some(name) => {
                    missing.push(name.to_os_string());
                    match current.parent() {
                        Some(parent) => current = parent,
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

/// Error message if `path` does not resolve inside `root` (symlinks and `..`
/// followed).
pub fn validate_within_dir(path: &Path, root: &Path) -> Option<String> {
    match (resolve(path), resolve(root)) {
        (Ok(resolved), Ok(root_resolved)) => {
            if resolved.starts_with(&root_resolved) {
                None
            } else {
                Some(format!(
                    "Path escapes allowed directory: {} is outside {}",
                    resolved.display(),
                    root_resolved.display()
                ))
            }
        }
        (Err(error), _) | (_, Err(error)) => {
            Some(format!("Path escapes allowed directory: {error}"))
        }
    }
}

/// Cheap pre-check for a literal `..` component before full resolution.
pub fn has_traversal_component(path_str: &str) -> bool {
    Path::new(path_str)
        .components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// True when `path_str` contains control characters or line separators. Such
/// paths are legal POSIX names but corrupt line-delimited protocols and forge
/// log lines.
pub fn has_unsafe_path_chars(path_str: &str) -> bool {
    path_str.chars().any(|character| {
        matches!(
            character,
            '\u{0000}'..='\u{001f}' | '\u{007f}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
        )
    })
}
