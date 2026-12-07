//! Filesystem helpers shared across Hermes CLI subsystems.
//!
//! PARITY: hermes_cli/fs_utils.py @ a6d60ed (`rmtree_force`).

use std::fs;
use std::io;
use std::path::Path;

#[cfg(windows)]
use std::os::windows::fs::PermissionsExt;

/// `shutil.rmtree` that clears read-only bits before deleting.
///
/// Windows refuses to delete a tree with read-only files (git object stores),
/// so the helper clears the write bit recursively and then removes the tree.
/// POSIX unlinks read-only files directly, as upstream's `onerror` does only
/// on failure.
pub fn rmtree_force(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    clear_readonly(path)?;
    fs::remove_dir_all(path)
}

#[cfg(windows)]
fn clear_readonly(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        for entry in fs::read_dir(path)? {
            clear_readonly(&entry?.path())?;
        }
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o666))
}
