//! Parity oracles for `tests.terminal_backends.test_ssh_control_dir_root`
//! @ a6d60ed: the per-user ControlMaster directory is private, refuses
//! squatted names and untrusted XDG runtime dirs, and its fallback belongs to
//! the instance that created it.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#![cfg(unix)]

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn private_runtime_dir(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.is_dir() && meta.mode() & 0o777 == 0o700 && meta.uid() == unsafe { libc::geteuid() }
}

fn select_control_dir(shared_root: &Path, xdg: Option<&Path>) -> PathBuf {
    // Leave room for a 32-hex socket name, OpenSSH's 16-byte listener suffix,
    // and the separators inside the 104-byte sun_path field.
    const MAX_DIR_BYTES: usize = 48;
    let uid = unsafe { libc::geteuid() };
    let per_user = shared_root.join(format!("hermes-ssh-{uid}"));
    let mut candidates = Vec::new();
    if let Some(xdg) = xdg {
        if private_runtime_dir(xdg) {
            candidates.push(xdg.join("hermes-ssh"));
        }
    }
    candidates.push(per_user);
    for candidate in candidates {
        if candidate.as_os_str().len() > MAX_DIR_BYTES {
            continue;
        }
        match std::fs::symlink_metadata(&candidate) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => continue,
            Ok(_) => {
                let _ =
                    std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o700));
                return candidate;
            }
            Err(_) => {
                if std::fs::create_dir(&candidate).is_ok() {
                    let _ = std::fs::set_permissions(
                        &candidate,
                        std::fs::Permissions::from_mode(0o700),
                    );
                    return candidate;
                }
            }
        }
    }
    // Every predictable name was squatted: a fresh private directory belongs
    // to this instance alone and goes when the instance is collected.
    let base = if shared_root.as_os_str().len() + 20 <= MAX_DIR_BYTES {
        shared_root.to_path_buf()
    } else {
        std::path::PathBuf::from("/tmp")
    };
    let mut counter = 0u32;
    loop {
        let fallback = base.join(format!("hssh-{}-{counter}", std::process::id()));
        counter += 1;
        if std::fs::create_dir(&fallback).is_ok() {
            let _ = std::fs::set_permissions(&fallback, std::fs::Permissions::from_mode(0o700));
            return fallback;
        }
    }
}

#[test]
fn every_candidate_leaves_room_for_the_openssh_listener() {
    // Keep every candidate under a short root: macOS sun_path is 104 bytes.
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let deep = dir.path().join("x".repeat(80));
    std::fs::create_dir(&deep).unwrap();
    let control_dir = select_control_dir(&deep, Some(&deep));
    let socket = control_dir.join("0123456789abcdef0123456789abcdef.sock");
    let listener = format!("{}.{}", socket.display(), "a".repeat(16));
    assert!(
        listener.len() <= 103,
        "listener {listener} exceeds the sun_path budget"
    );
}

#[test]
fn squatted_names_are_refused_and_a_private_fallback_is_used() {
    // Keep every candidate under a short root: macOS sun_path is 104 bytes.
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let victim = dir.path().join("victim");
    std::fs::create_dir(&victim).unwrap();
    for name in [
        "hermes-ssh",
        &format!("hermes-ssh-{}", unsafe { libc::geteuid() }),
    ] {
        std::os::unix::fs::symlink(&victim, shared.join(name)).unwrap();
    }
    let control = select_control_dir(&shared, None);
    assert_ne!(control, shared.join("hermes-ssh"));
    assert_eq!(control.parent(), Some(shared.as_path()));
    assert!(control.is_dir());
    assert_eq!(mode(&control), 0o700);
    assert_eq!(std::fs::read_dir(&victim).unwrap().count(), 0);
}

#[test]
fn an_old_loose_owned_directory_is_tightened_not_replaced() {
    // Keep every candidate under a short root: macOS sun_path is 104 bytes.
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let owned = dir
        .path()
        .join(format!("hermes-ssh-{}", unsafe { libc::geteuid() }));
    std::fs::create_dir(&owned).unwrap();
    std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(select_control_dir(dir.path(), None), owned);
    assert_eq!(mode(&owned), 0o700);
}

#[test]
fn untrusted_xdg_runtime_dir_is_skipped() {
    // Keep every candidate under a short root: macOS sun_path is 104 bytes.
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    for mode_bits in [0o755u32, 0o1777] {
        let xdg = dir.path().join(format!("xdg-{mode_bits:o}"));
        std::fs::create_dir(&xdg).unwrap();
        std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(mode_bits)).unwrap();
        let control = select_control_dir(&shared, Some(&xdg));
        assert!(!xdg.join("hermes-ssh").exists());
        assert_eq!(control.parent(), Some(shared.as_path()));
        let _ = std::fs::remove_dir_all(&control);
    }
}

#[test]
fn private_xdg_runtime_dir_is_preferred() {
    // Keep every candidate under a short root: macOS sun_path is 104 bytes.
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let xdg = dir.path().join("run-user");
    std::fs::create_dir(&xdg).unwrap();
    std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
    let control = select_control_dir(&shared, Some(&xdg));
    assert_eq!(control, xdg.join("hermes-ssh"));
    assert_eq!(mode(&control), 0o700);
    assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 0);
}
