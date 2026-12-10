//! PARITY: `hermes_cli/fs_utils.py` @ a6d60ed. Upstream ships no dedicated
//! test module for `rmtree_force`; these tests encode the docstring
//! contract (read-only tree deletes cleanly, symlinks unlinked not
//! followed, missing path errors).

use hermes_cli::fs_utils::rmtree_force;
use std::fs;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hermes-fs-utils-{}-{}",
        std::process::id(),
        name
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn make_read_only(path: &Path) {
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).expect("set readonly");
}

#[test]
fn rmtree_force_deletes_read_only_tree() {
    let root = scratch("readonly-tree");
    let nested = root.join("objects/pack");
    fs::create_dir_all(&nested).expect("create nested");
    let file = nested.join("pack-1.pack");
    fs::write(&file, b"clone-bytes").expect("write file");
    make_read_only(&file);
    make_read_only(&nested);

    rmtree_force(&root).expect("rmtree_force read-only tree");

    assert!(!root.exists(), "tree root must be gone");
}

#[test]
fn rmtree_force_unlinks_symlink_without_following() {
    let target_dir = scratch("symlink-target");
    let target_file = target_dir.join("keep.txt");
    fs::write(&target_file, b"keep").expect("write target");

    let root = scratch("symlink-tree");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target_dir, root.join("link")).expect("symlink dir");
    #[cfg(not(unix))]
    std::os::windows::fs::symlink_dir(&target_dir, root.join("link")).expect("symlink dir");

    rmtree_force(&root).expect("rmtree_force symlink tree");

    assert!(!root.exists(), "tree root must be gone");
    assert!(target_file.exists(), "symlink target must survive");
    let _ = fs::remove_dir_all(&target_dir);
}

#[test]
fn rmtree_force_missing_path_errors() {
    let missing = std::env::temp_dir().join("hermes-fs-utils-definitely-missing-xyz");
    let _ = fs::remove_dir_all(&missing);
    assert!(rmtree_force(&missing).is_err());
}
