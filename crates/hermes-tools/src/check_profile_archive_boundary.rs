//! Profile export archive boundary check, ported from
//! `scripts/ci/check_profile_archive_boundary.py` @ a6d60ed.
//!
//! Blocking, executable policy at the CI and image publication boundaries:
//! reject profile export archives anywhere in the checkout. Checks the
//! filesystem rather than Git's index so a generated archive cannot enter a
//! build after checkout (`.gitignore`/`git add -f` bypass rationale from the
//! upstream docstring).

use std::path::{Path, PathBuf};

/// Archive suffixes treated as profile exports (matched case-insensitively).
pub const PROFILE_ARCHIVE_SUFFIXES: [&str; 2] = [".tar.gz", ".tgz"];

/// Directory names never descended into, mirroring the upstream `os.walk`
/// filter.
pub const SKIPPED_DIRS: [&str; 5] =
    [".git", ".venv", "venv", "node_modules", "__pycache__"];

/// Stdout when no archive is found (mirrors `main`).
pub const NO_ARCHIVES_MESSAGE: &str = "No profile export archives detected in the checkout.";
/// First stdout line when archives are found (mirrors `main`).
pub const FORBIDDEN_HEADER: &str =
    "::error::profile export archives are forbidden in source and Docker build contexts";
/// Closing stdout line when archives are found (mirrors `main`).
pub const REMEDIATION_MESSAGE: &str = "Move the archive outside the checkout or pass an explicit external output path to the profile export command.";

#[derive(Debug, thiserror::Error)]
pub enum ProfileArchiveBoundaryError {
    /// Root is not a directory (upstream `ValueError`).
    #[error("repository root is not a directory: {0}")]
    NotADirectory(String),
    /// A directory under the root could not be listed.
    #[error("failed to read directory {path}: {source}")]
    UnreadableDirectory {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// Case-insensitive archive-suffix match on a file or directory name.
pub fn is_profile_archive_name(name: &str) -> bool {
    let folded = name.to_lowercase();
    PROFILE_ARCHIVE_SUFFIXES
        .iter()
        .any(|suffix| folded.ends_with(suffix))
}

/// Return profile archive paths anywhere under `root`, relative to `root`.
///
/// Skips [`SKIPPED_DIRS`], never follows symlinks, and records directory
/// names that carry an archive suffix (upstream checks `dirnames` as well as
/// `filenames`). Sorted by POSIX-path casefold like upstream.
pub fn find_forbidden_profile_archives(
    root: &Path,
) -> Result<Vec<PathBuf>, ProfileArchiveBoundaryError> {
    if !root.is_dir() {
        return Err(ProfileArchiveBoundaryError::NotADirectory(
            root.display().to_string(),
        ));
    }
    let mut offenders: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|source| {
            ProfileArchiveBoundaryError::UnreadableDirectory {
                path: dir.display().to_string(),
                source,
            }
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| {
                ProfileArchiveBoundaryError::UnreadableDirectory {
                    path: dir.display().to_string(),
                    source,
                }
            })?;
            let file_type = entry.file_type().map_err(|source| {
                ProfileArchiveBoundaryError::UnreadableDirectory {
                    path: entry.path().display().to_string(),
                    source,
                }
            })?;
            let name = entry.file_name();
            let name: &str = &name.to_string_lossy();
            if file_type.is_dir() {
                if SKIPPED_DIRS.contains(&name) {
                    continue;
                }
                let full = entry.path();
                if is_profile_archive_name(name) {
                    offenders.push(relativize(root, &full));
                }
                stack.push(full);
            } else if is_profile_archive_name(name) {
                offenders.push(relativize(root, &entry.path()));
            }
        }
    }
    offenders.sort_by(|a, b| posix_key(a).cmp(&posix_key(b)));
    Ok(offenders)
}

/// Render the exact stdout `main` prints for an offender list.
pub fn report_for_offenders(offenders: &[PathBuf]) -> String {
    if offenders.is_empty() {
        return format!("{NO_ARCHIVES_MESSAGE}\n");
    }
    let mut out = String::from(FORBIDDEN_HEADER);
    out.push('\n');
    for path in offenders {
        out.push_str("  ");
        out.push_str(&posix_display(path));
        out.push('\n');
    }
    out.push_str(REMEDIATION_MESSAGE);
    out.push('\n');
    out
}

fn posix_key(path: &Path) -> String {
    posix_display(path).to_lowercase()
}

fn posix_display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn relativize(root: &Path, full: &Path) -> PathBuf {
    full.strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| full.to_path_buf())
}
