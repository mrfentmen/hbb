//! Filesystem helpers shared across Hermes CLI subsystems.
//!
//! PARITY: `hermes_cli/fs_utils.py` @ a6d60ed (whole module).
//!
//! Upstream has no dedicated test module for this helper (no
//! `test_fs_utils` row in the inventory), so parity coverage here is
//! derived from the documented contract in the module docstring: a
//! read-only tree (e.g. a git clone's object store) deletes cleanly.

use std::fs;
use std::io;
use std::path::Path;

/// `shutil.rmtree` that clears read-only bits before deleting.
///
/// PARITY: `rmtree_force` (upstream `fs_utils.py` lines 7-23). Windows
/// refuses to delete a tree containing read-only files — git clones store
/// objects read-only — raising `PermissionError` where POSIX unlinks them
/// fine. The upstream `onerror` hook chmods the failing path writable
/// (`stat.S_IWRITE`, ignore `OSError`) and retries the failed operation
/// once. This port walks bottom-up with the same semantics: try the
/// removal, on failure clear the owner-write bit and retry once, then
/// propagate the error.
pub fn rmtree_force(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return retry_remove(path, false);
    }
    // Bottom-up: `shutil.rmtree` visits entries before their parent dir,
    // and the onerror retry applies per failed unlink/rmdir.
    for entry in fs::read_dir(path)? {
        rmtree_force(&entry?.path())?;
    }
    retry_remove(path, true)
}

fn retry_remove(path: &Path, is_dir: bool) -> io::Result<()> {
    let remove = || {
        if is_dir {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        }
    };
    match remove() {
        Ok(()) => Ok(()),
        Err(first) => {
            // Python's onerror chmods the failing path (Windows readonly
            // flag). On POSIX the EACCES instead comes from a read-only
            // *parent dir* blocking the unlink itself, so clear the
            // owner-write bit on the parent as well before retrying.
            make_owner_writable(path);
            if let Some(parent) = path.parent() {
                make_owner_writable(parent);
            }
            remove().map_err(|_| first)
        }
    }
}

/// PARITY: `os.chmod(p, stat.S_IWRITE)` with `OSError` swallowed. Rust
/// `PermissionsExt::set_mode(0o200)` is the owner-write bit; on
/// non-Unix targets `set_readonly(false)` is the equivalent seam.
#[cfg(unix)]
fn make_owner_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        let mode = metadata.permissions().mode() | 0o200;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn make_owner_writable(path: &Path) {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}
