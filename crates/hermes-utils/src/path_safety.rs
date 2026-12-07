//! Shared path validation helpers for tool implementations.
//!
//! PARITY: utils/path_safety.py @ a6d60ed. The pinned tree has no dedicated
//! test file; these contracts are covered by derived parity tests.
//!
//! PORT SEAMS:
//! - `validate_within_dir` canonicalizes both paths (following symlinks, as
//!   `Path.resolve()` does) and returns an `Option<String>` error message.
//!   Python's exception text inside the message has no Rust counterpart, so
//!   the message names the failing path instead.

use std::path::{Component, Path};

/// Error message if `path` does not resolve inside `root`, else `None`.
pub fn validate_within_dir(path: &Path, root: &Path) -> Option<String> {
    let resolved_root = std::fs::canonicalize(root).ok()?;
    let resolved_path = match std::fs::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(error) => {
            return Some(format!(
                "Path escapes allowed directory: {error} ({})",
                path.display()
            ))
        }
    };
    if resolved_path.starts_with(&resolved_root) {
        None
    } else {
        Some(format!(
            "Path escapes allowed directory: {} is outside {}",
            path.display(),
            root.display()
        ))
    }
}

/// Cheap pre-check for a literal `..` component before full resolution.
pub fn has_traversal_component(path_str: &str) -> bool {
    Path::new(path_str)
        .components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// True when the path contains control characters or Unicode line separators.
pub fn has_unsafe_path_chars(path_str: &str) -> bool {
    path_str
        .chars()
        .any(|c| matches!(c as u32, 0..=0x1f | 0x7f | 0x85 | 0x2028 | 0x2029))
}
