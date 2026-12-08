//! Rust parity tests for `hermes_cli/fs_utils.py` @ a6d60ed. No dedicated
//! upstream test file at the pin; these cases pin recursive removal and the
//! read-only retry the helper exists for.

use hermes_cli::fs_utils::rmtree_force;
use std::fs;
use tempfile::tempdir;

#[test]
fn removes_a_nested_tree() {
    let temp = tempdir().expect("tempdir");
    let root = temp.path().join("tree");
    let nested = root.join("nested");
    fs::create_dir_all(&nested).expect("mkdir");
    fs::write(nested.join("blob"), "blob").expect("write");

    rmtree_force(&root).expect("remove");
    assert!(!root.exists());
}

#[cfg(unix)]
#[test]
fn clears_read_only_bits_before_removing() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().expect("tempdir");
    let root = temp.path().join("readonly");
    let nested = root.join("nested");
    fs::create_dir_all(&nested).expect("mkdir");
    let file = nested.join("blob");
    fs::write(&file, "blob").expect("write");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).expect("file mode");
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o555)).expect("dir mode");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).expect("root mode");

    rmtree_force(&root).expect("remove");
    assert!(!root.exists());
}

#[test]
fn missing_path_reports_an_error() {
    let temp = tempdir().expect("tempdir");
    assert!(rmtree_force(&temp.path().join("absent")).is_err());
}
