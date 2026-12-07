//! Rust parity tests for `utils.spill_safety` @ a6d60ed.
//!
//! // PARITY: utils/spill_safety.py @ a6d60ed
//! // PARITY: tests/utils/test_spill_safety.py @ a6d60ed

use std::fs;
use std::io::Write;

use hermes_utils::{
    ensure_owned_private_dir, ensure_spill_dir, open_exclusive, write_text_exclusive,
};

// TIER: unit — normal writes are byte-identical to Path.write_text.
// PARITY: tests/utils/test_spill_safety.py::test_write_creates_file_with_content @ a6d60ed
#[test]
fn unit_write_text_exclusive_creates_content() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("spill.txt");
    write_text_exclusive(&target, "hello\n", true, false).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "hello\n");
}

// TIER: unit — exclusive create refuses an existing file without overwrite.
// PARITY: tests/utils/test_spill_safety.py::test_exclusive_create_fails_on_existing @ a6d60ed
#[test]
fn unit_exclusive_create_refuses_existing() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("spill.txt");
    fs::write(&target, "first").unwrap();
    assert!(write_text_exclusive(&target, "second", true, false).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "first");
}

// TIER: unit — overwrite replaces a regular file, refuses a directory.
// PARITY: tests/utils/test_spill_safety.py::test_overwrite_replaces_regular_file @ a6d60ed
#[test]
fn unit_overwrite_replaces_file_and_refuses_directory() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("spill.txt");
    fs::write(&target, "raw").unwrap();
    write_text_exclusive(&target, "redacted", true, true).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "redacted");

    let as_dir = dir.path().join("spill-dir");
    fs::create_dir(&as_dir).unwrap();
    assert!(write_text_exclusive(&as_dir, "x", true, true).is_err());
    assert!(as_dir.is_dir());
}

// TIER: mock — streaming writes through the exclusive handle.
// PARITY: tests/utils/test_spill_safety.py::test_open_exclusive_streaming_write @ a6d60ed
#[test]
fn mock_open_exclusive_streaming_write() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("spill.log");
    let mut file = open_exclusive(&target, true, false).unwrap();
    file.write_all(b"chunk1").unwrap();
    file.write_all(b"chunk2").unwrap();
    drop(file);
    assert_eq!(fs::read_to_string(&target).unwrap(), "chunk1chunk2");
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    fn mode(path: &std::path::Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode()
    }

    fn create_dir_with_mode(path: &std::path::Path, bits: u32) {
        fs::create_dir(path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
    }

    // TIER: unit — private file 0600 and private dir 0700 (tightened on reuse).
    // PARITY: tests/utils/test_spill_safety.py::test_private_file_is_0600 @ a6d60ed
    #[test]
    fn unit_private_modes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("spill.txt");
        write_text_exclusive(&file, "secret", true, false).unwrap();
        assert_eq!(mode(&file) & 0o777, 0o600);

        let spill_dir = dir.path().join("spills");
        create_dir_with_mode(&spill_dir, 0o755);
        ensure_spill_dir(&spill_dir, true, false).unwrap();
        assert_eq!(mode(&spill_dir) & 0o777, 0o700);
    }

    // TIER: mock — planted symlink refuses write and never touches its target.
    // PARITY: tests/utils/test_spill_safety.py::test_refuses_planted_symlink @ a6d60ed
    #[test]
    fn mock_planted_symlink_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "original").unwrap();
        let target = dir.path().join("spill.txt");
        symlink(&victim, &target).unwrap();
        assert!(write_text_exclusive(&target, "attacker-controlled", true, false).is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
        assert!(fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    // TIER: mock — dangling symlink fails, its missing target is not created.
    // PARITY: tests/utils/test_spill_safety.py::test_refuses_dangling_symlink @ a6d60ed
    #[test]
    fn mock_dangling_symlink_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("spill.txt");
        let missing = dir.path().join("does-not-exist.txt");
        symlink(&missing, &target).unwrap();
        assert!(write_text_exclusive(&target, "x", true, false).is_err());
        assert!(!missing.exists());
    }

    // TIER: mock — overwrite removes the link, not its target.
    // PARITY: tests/utils/test_spill_safety.py::test_overwrite_removes_symlink_not_its_target @ a6d60ed
    #[test]
    fn mock_overwrite_removes_link_not_target() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "original").unwrap();
        let target = dir.path().join("spill.txt");
        symlink(&victim, &target).unwrap();
        write_text_exclusive(&target, "redacted copy", true, true).unwrap();
        assert!(!fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "redacted copy");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
    }

    // TIER: mock — symlinked spill directory leaf is refused.
    // PARITY: tests/utils/test_spill_safety.py::test_ensure_spill_dir_refuses_symlinked_leaf @ a6d60ed
    #[test]
    fn mock_symlinked_spill_dir_refused() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim-dir");
        fs::create_dir(&victim).unwrap();
        let link = dir.path().join("spills");
        symlink(&victim, &link).unwrap();
        assert!(ensure_spill_dir(&link, true, false).is_err());
    }

    // TIER: mock — shared temp dir adopted only when owned by this user.
    // PARITY: utils/spill_safety.py::ensure_owned_private_dir @ a6d60ed
    #[test]
    fn mock_owned_private_dir_tightens_own_mode() {
        let base = tempfile::tempdir().unwrap();
        let target = base.path().join("owned");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ensure_owned_private_dir(&target).unwrap(), target);
        assert_eq!(mode(&target) & 0o777, 0o700);
    }
}
