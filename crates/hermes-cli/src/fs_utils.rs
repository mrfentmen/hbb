//! Filesystem helpers shared across Hermes CLI subsystems.
//!
//! PARITY: `hermes_cli/fs_utils.py` @ a6d60ed (whole module).

use std::fs;
use std::io;
use std::path::Path;

/// Delete a tree, clearing read-only bits before retrying refused entries.
///
/// PARITY: `rmtree_force` (upstream lines 9-22). Windows refuses to delete
/// a tree containing read-only files — git clones store objects read-only —
/// raising `PermissionError` where POSIX unlinks them fine; the upstream
/// `onerror` hook chmods the file writable (`S_IWRITE`) and retries the
/// failed operation once.
///
/// Rust `remove_dir_all` has no per-entry retry hook. This walks the tree
/// bottom-up; on a permission error it clears the read-only bit on that
/// path (owner-write, `0o200`, the `S_IWRITE` equivalent) and retries the
/// removal once, mirroring the hook. Other errors propagate.
pub fn rmtree_force(path: &Path) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_dir() {
        return remove_with_retry(path);
    }
    let mut entries: Vec<_> = fs::read_dir(path)?.collect::<Result<_, _>>()?;
    // Deepest paths first so children go before their parents.
    entries.sort_by_key(|e| std::cmp::Reverse(e.path().components().count()));
    for entry in entries {
        rmtree_force(&entry.path())?;
    }
    remove_with_retry(path)
}

fn remove_with_retry(path: &Path) -> io::Result<()> {
    let remove = || {
        if fs::metadata(path).is_ok_and(|m| m.is_dir()) {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        }
    };
    match remove() {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            make_writable(path)?;
            remove()
        }
        Err(err) => Err(err),
    }
}

#[cfg(unix)]
fn make_writable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(perms.mode() | 0o200);
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
fn make_writable(path: &Path) -> io::Result<()> {
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_readonly(false);
    fs::set_permissions(path, perms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_nested_tree() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b/c");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("file.txt"), b"x").unwrap();
        rmtree_force(dir.path()).unwrap();
        assert!(!dir.path().exists());
    }

    #[test]
    fn removes_single_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("one.txt");
        fs::write(&file, b"x").unwrap();
        rmtree_force(&file).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn missing_path_errors() {
        let err = rmtree_force(Path::new("/nonexistent-hbb-path-xyz")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
