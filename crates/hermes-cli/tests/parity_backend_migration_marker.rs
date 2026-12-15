//! Rust parity tests for `hermes_cli.backend_migration_marker` @ a6d60ed.
//!
//! // PARITY: hermes_cli/backend_migration_marker.py @ a6d60ed
//! // PARITY: tests/hermes_cli/test_backend_migration_marker.py @ a6d60ed

use hermes_cli::backend_retired_by_migration;

// TIER: unit — manifest state decides whether the retired backend stays down.
#[test]
fn unit_manifest_state_decides_retirement() {
    let dir = tempfile::tempdir().unwrap();
    for (state, retired) in [
        ("done", true),
        ("running", true),
        ("failed", true),
        ("rolled_back", false),
        ("restored", false),
    ] {
        std::fs::write(
            dir.path().join("backend_migration.json"),
            format!("{{\"state\": \"{state}\", \"step\": \"x\"}}"),
        )
        .unwrap();
        assert_eq!(
            backend_retired_by_migration(dir.path()),
            retired,
            "state {state}"
        );
    }
}

// TIER: unit — no manifest changes nothing.
#[test]
fn unit_no_manifest_is_false() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!backend_retired_by_migration(dir.path()));
}

// TIER: unit — unreadable, corrupt or incomplete manifests fail closed.
#[test]
fn unit_unreadable_manifest_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    for content in ["{not json", "[]", "{\"step\": \"write_config\"}"] {
        std::fs::write(dir.path().join("backend_migration.json"), content).unwrap();
        assert!(
            backend_retired_by_migration(dir.path()),
            "content {content}"
        );
    }
}
