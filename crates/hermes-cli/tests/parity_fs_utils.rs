//! Rust parity tests for `hermes_cli.fs_utils` @ a6d60ed.
//!
//! // PARITY: hermes_cli/fs_utils.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the documented
//! read-only-tree removal contract.

use std::fs;

use hermes_cli::rmtree_force;

// TIER: mock — removes a whole tree, including a read-only file.
#[test]
fn mock_rmtree_force_removes_readonly_tree() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("tree");
    fs::create_dir_all(target.join("nested")).unwrap();
    fs::write(target.join("nested/file.txt"), "content").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            target.join("nested/file.txt"),
            fs::Permissions::from_mode(0o444),
        )
        .unwrap();
    }
    rmtree_force(&target).unwrap();
    assert!(!target.exists());
}

// TIER: mock — a missing path is an error, as shutil.rmtree raises.
#[test]
fn mock_rmtree_force_missing_path_errors() {
    let dir = tempfile::tempdir().unwrap();
    assert!(rmtree_force(&dir.path().join("missing")).is_err());
}
