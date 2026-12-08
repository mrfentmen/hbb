//! Parity oracles for `tools/file_operations_native.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file; the observable contract is the
//! module docstring plus two caller rows:
//! `tests/tools/test_write_verification.py:59-65` (a mocked `sha256_of`
//! mismatch is a hard verification error — so the real `sha256_of` must
//! hash file bytes) and `tests/tools/test_file_operations.py:643+`
//! (`_atomic_write` umask-default new files, symlink-target writes).
//! Tier: `unit`.

use hermes_tools::file_operations_native::{atomic_write, probe, sha256_of, PROBE_SAMPLE_LEN};
use std::os::unix::fs::PermissionsExt;

fn dir() -> tempfile::TempDir {
    tempfile::TempDir::new().expect("tempdir")
}

// ── probe ──

#[test]
fn probe_missing_is_not_found() {
    let d = dir();
    let missing = d.path().join("nope.txt");
    assert_eq!(
        probe(&missing.to_string_lossy(), true),
        Some((false, None))
    );
}

#[test]
fn probe_directory_asks_shell() {
    let d = dir();
    assert_eq!(probe(&d.path().to_string_lossy(), true), None);
}

#[test]
fn probe_whole_file_and_bom() {
    let d = dir();
    let plain = d.path().join("plain.txt");
    std::fs::write(&plain, b"hello\n").unwrap();
    let (bom, body) = probe(&plain.to_string_lossy(), true).expect("native answer");
    assert!(!bom);
    assert_eq!(body.unwrap(), b"hello\n");

    let with_bom = d.path().join("bom.txt");
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend_from_slice(b"hi\n");
    std::fs::write(&with_bom, &bytes).unwrap();
    let (bom, body) = probe(&with_bom.to_string_lossy(), true).expect("native answer");
    assert!(bom);
    assert_eq!(body.unwrap(), bytes);
}

#[test]
fn probe_sample_is_first_4k() {
    let d = dir();
    let big = d.path().join("big.bin");
    let content = vec![b'x'; PROBE_SAMPLE_LEN * 3];
    std::fs::write(&big, &content).unwrap();
    let (bom, body) = probe(&big.to_string_lossy(), false).expect("native answer");
    assert!(!bom);
    assert_eq!(body.unwrap().len(), PROBE_SAMPLE_LEN);
}

// ── atomic_write ──

#[test]
fn atomic_write_new_file_and_mkdir() {
    let d = dir();
    let target = d.path().join("sub/dir/out.txt");
    assert_eq!(atomic_write(&target.to_string_lossy(), b"data\n"), None);
    assert_eq!(std::fs::read(&target).unwrap(), b"data\n");
    // No litter: the temp is renamed, never left behind.
    let litter: Vec<_> = std::fs::read_dir(d.path().join("sub/dir"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".hermes-tmp."))
        .collect();
    assert!(litter.is_empty());
}

#[test]
fn atomic_write_replaces_and_keeps_mode() {
    let d = dir();
    let target = d.path().join("keep.txt");
    std::fs::write(&target, b"old").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(atomic_write(&target.to_string_lossy(), b"new content"), None);
    assert_eq!(std::fs::read(&target).unwrap(), b"new content");
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
#[cfg(unix)]
fn atomic_write_goes_through_symlink() {
    let d = dir();
    let target = d.path().join("real.txt");
    std::fs::write(&target, b"v1").unwrap();
    let link = d.path().join("link.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(atomic_write(&link.to_string_lossy(), b"v2"), None);
    // The link survives; the target holds the new bytes.
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&target).unwrap(), b"v2");
}

#[test]
fn atomic_write_failure_reports_message() {
    // A regular file as the "parent" makes mkdir fail: error, not success.
    let d = dir();
    let blocker = d.path().join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let target = blocker.join("child.txt");
    let err = atomic_write(&target.to_string_lossy(), b"data").expect("error message");
    assert!(err.contains(&blocker.to_string_lossy().into_owned()));
}

// ── sha256_of ──

#[test]
fn sha256_known_vector_and_missing() {
    let d = dir();
    let f = d.path().join("abc.txt");
    std::fs::write(&f, b"abc").unwrap();
    assert_eq!(
        sha256_of(&f.to_string_lossy()).as_deref(),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert_eq!(
        sha256_of(&d.path().join("missing").to_string_lossy()),
        None
    );
    assert_eq!(sha256_of(&d.path().to_string_lossy()), None);
}
