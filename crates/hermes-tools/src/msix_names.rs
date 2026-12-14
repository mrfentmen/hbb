//! Keep the Windows payload free of file names MakeAppx refuses to pack.
//!
//! PARITY: `scripts/bundles/msix_names.py` @ `a6d60ed` (59 LOC).
//!
//! Upstream ships the bundled payload only inside an MSIX. Microsoft reserves
//! the OPC content-types stream name `[Content_Types].xml` for the package
//! itself, and MakeAppx fails the whole pack with `0x8007007b` when a payload
//! file of that name sits anywhere in the layout, not only at the root.
//!
//! Chosen Rust name: `msix_names` (leaf name of the upstream module; no
//! collision in `crates/hermes-tools/src/`).
//!
//! DOCUMENTED DIVERGENCES:
//! - `os.walk` listing errors are ignored (upstream `onerror=None`); removal
//!   (`shutil.rmtree`) errors propagate as [`MsixNamesError::Io`].
//! - Symlink-to-directory entries are treated as files and never descended
//!   into, matching `os.walk(followlinks=False)` (listed, not followed).
//! - Name folding uses Rust `str::to_lowercase` (Unicode); upstream
//!   `str.lower()` agrees on the ASCII names this module cares about.
//! - Offending paths use `/` joins (upstream `Path.as_posix()`).
//! - Visit order is filesystem-dependent like `os.walk`; callers that assert
//!   on the removed set sort first.
//! - A missing/non-directory root yields an empty vec (upstream `os.walk`
//!   yields nothing for a missing root).

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Lowercased reserved file names (upstream `RESERVED_NAMES`).
pub const RESERVED_NAMES: &[&str] = &["[content_types].xml"];

/// Trees no runtime code reads that may carry a reserved name
/// (upstream `DEAD_TREES`).
pub const DEAD_TREES: &[&[&str]] = &[&["docx", "templates", "default-docx-template"]];

/// Upstream `InstallError.package` for this module.
pub const MSIX_PACKAGE: &str = "msix";

/// Upstream cause prefix before the sorted offending list.
pub const MSIX_RESERVED_CAUSE_PREFIX: &str =
    "MSIX reserves [Content_Types].xml; MakeAppx cannot pack";

/// Upstream `InstallError.remedy` for this module.
pub const MSIX_RESERVED_REMEDY: &str =
    "drop the tree in DEAD_TREES if no runtime code reads it";

/// Typed failure for [`drop_msix_reserved_names`].
///
/// `Reserved` mirrors `pm.package.InstallError(package, cause, remedy)` with
/// the sorted offending list attached for tests; `Io` surfaces a removal
/// failure (upstream lets the `OSError` escape).
#[derive(Debug, thiserror::Error)]
pub enum MsixNamesError {
    /// A reserved name sits outside every dead tree; staging must stop.
    #[error("{package}: {cause} — {remedy}")]
    Reserved {
        package: String,
        cause: String,
        remedy: String,
        offending: Vec<String>,
    },
    /// Recursive removal failed.
    #[error("msix: filesystem error: {0}")]
    Io(#[from] std::io::Error),
}

impl MsixNamesError {
    /// Build the reserved-name failure from an unsorted offending list.
    pub fn reserved(mut offending: Vec<String>) -> Self {
        offending.sort();
        let cause = if offending.is_empty() {
            MSIX_RESERVED_CAUSE_PREFIX.to_string()
        } else {
            format!("{} {}", MSIX_RESERVED_CAUSE_PREFIX, offending.join(", "))
        };
        Self::Reserved {
            package: MSIX_PACKAGE.to_string(),
            cause,
            remedy: MSIX_RESERVED_REMEDY.to_string(),
            offending,
        }
    }

    /// Sorted offending paths (`relative/name` with `/`), if reserved.
    pub fn offending(&self) -> Option<&[String]> {
        match self {
            Self::Reserved { offending, .. } => Some(offending),
            Self::Io(_) => None,
        }
    }

    /// Upstream `InstallError.package`.
    pub fn package(&self) -> Option<&str> {
        match self {
            Self::Reserved { package, .. } => Some(package),
            Self::Io(_) => None,
        }
    }

    /// Upstream `InstallError.cause`.
    pub fn cause(&self) -> Option<&str> {
        match self {
            Self::Reserved { cause, .. } => Some(cause),
            Self::Io(_) => None,
        }
    }

    /// Upstream `InstallError.remedy`.
    pub fn remedy(&self) -> Option<&str> {
        match self {
            Self::Reserved { remedy, .. } => Some(remedy),
            Self::Io(_) => None,
        }
    }
}

/// Whether a file name is reserved (case-insensitive).
pub fn is_reserved_name(name: &str) -> bool {
    let lowered = name.to_lowercase();
    RESERVED_NAMES.contains(&lowered.as_str())
}

/// Leading path through the `DEAD_TREES` entry containing `parts`.
///
/// Case-insensitive contiguous match like upstream `_dead_tree`; the
/// returned path preserves the original component case.
pub fn dead_tree<S: AsRef<str>>(parts: &[S]) -> Option<PathBuf> {
    let folded: Vec<String> = parts.iter().map(|p| p.as_ref().to_lowercase()).collect();
    for tree in DEAD_TREES {
        if tree.len() > folded.len() {
            continue;
        }
        for start in 0..=(folded.len() - tree.len()) {
            let matches = folded[start..start + tree.len()]
                .iter()
                .zip(tree.iter())
                .all(|(got, want)| got.as_str() == *want);
            if matches {
                let mut out = PathBuf::new();
                for part in &parts[..start + tree.len()] {
                    out.push(part.as_ref());
                }
                return Some(out);
            }
        }
    }
    None
}

/// Relative path parts (normal components only) for dead-tree matching.
fn relative_parts(dir: &Path, root: &Path) -> Vec<String> {
    let relative = dir.strip_prefix(root).unwrap_or_else(|_| Path::new(""));
    relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// `relative/name` with `/` separators (upstream `Path.as_posix()`).
fn posix_join(relative: &Path, name: &str) -> String {
    let mut parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.push(name.to_string());
    parts.join("/")
}

fn visit(
    dir: &Path,
    root: &Path,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
    offending: &mut Vec<String>,
) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut filenames: Vec<String> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let is_symlink = entry
            .file_type()
            .map(|file_type| file_type.is_symlink())
            .unwrap_or(false);
        let path = entry.path();
        if !is_symlink && path.is_dir() {
            subdirs.push(path);
        } else if let Some(name) = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        {
            filenames.push(name);
        }
    }

    let reserved: Vec<String> = filenames
        .into_iter()
        .filter(|name| is_reserved_name(name))
        .collect();
    if !reserved.is_empty() {
        let relative = dir
            .strip_prefix(root)
            .unwrap_or_else(|_| Path::new(""))
            .to_path_buf();
        let parts = relative_parts(dir, root);
        if let Some(tree) = dead_tree(&parts) {
            if !removed_set.contains(&tree) {
                std::fs::remove_dir_all(root.join(&tree))?;
                removed_set.insert(tree.clone());
                removed.push(tree);
            }
            // Current dir (or its ancestor) is gone; do not descend.
            return Ok(());
        }
        for name in reserved {
            offending.push(posix_join(&relative, &name));
        }
    }

    for subdir in subdirs {
        // A sibling removal may have deleted this dir already; missing dirs
        // are skipped like `os.walk` scandir errors.
        visit(&subdir, root, removed, removed_set, offending)?;
    }
    Ok(())
}

/// Remove dead trees holding reserved names and return them (relative to
/// `root`); raise naming every other reserved-name file.
///
/// Mirrors `drop_msix_reserved_names`: one entry per removed dead tree, in
/// visit order. A missing root yields an empty vec.
pub fn drop_msix_reserved_names(root: &Path) -> Result<Vec<PathBuf>, MsixNamesError> {
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut removed: Vec<PathBuf> = Vec::new();
    let mut removed_set: HashSet<PathBuf> = HashSet::new();
    let mut offending: Vec<String> = Vec::new();
    visit(root, root, &mut removed, &mut removed_set, &mut offending)?;
    if !offending.is_empty() {
        return Err(MsixNamesError::reserved(offending));
    }
    Ok(removed)
}
