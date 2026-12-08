//! Parity oracles for `skills/productivity/google-workspace/scripts/_secure_storage.py`
//! @ a6d60ed (35 lines) via `tests/skills/test_google_workspace_setup_permissions.py`.

use std::path::Path;

use hermes_tools::skills_gws_secure_storage::{tmp_path_for, write_private_json};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

fn tmp_siblings(path: &Path) -> Vec<std::path::PathBuf> {
    let parent = path.parent().unwrap();
    let stem = path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .rsplit_once('.')
        .map(|(s, _)| s.to_string())
        .unwrap_or_else(|| path.file_name().unwrap().to_string_lossy().into_owned());
    let prefix = format!("{stem}.tmp.");
    std::fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&prefix))
        })
        .collect()
}

#[test]
fn creates_owner_only_token_with_pretty_json() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("nested").join("google_token.json");
    let payload = serde_json::json!({"token": "new", "refresh_token": "refresh"});

    write_private_json(&target, &payload).unwrap();

    let text = std::fs::read_to_string(&target).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        payload
    );
    // json.dump(indent=2) shape: 2-space indent.
    assert!(text.contains("\n  \"token\""));
    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(tmp_siblings(&target).is_empty());
}

#[test]
fn repairs_existing_loose_permissions() {
    // test_auth_code_exchange_repairs_existing_token_permissions.
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("google_token.json");
    std::fs::write(&target, b"{\"token\": \"old\"}").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();

    write_private_json(&target, &serde_json::json!({"token": "new"})).unwrap();

    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(value["token"], "new");
    assert!(tmp_siblings(&target).is_empty());
}

#[test]
fn failed_write_preserves_existing_target_and_cleans_temp() {
    // Upstream injects a dump failure mid-write and asserts the original file
    // survives with no temp siblings left. Rust serializes `Value` in memory
    // (infallible), so this exercises the same cleanup path through a rename
    // failure instead: renaming a file over an existing directory fails, the
    // directory and its child survive, and no temp siblings remain.
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("google_token.json");
    std::fs::create_dir(&target).unwrap();
    let sentinel = target.join("child.txt");
    std::fs::write(&sentinel, b"keep").unwrap();

    let err = write_private_json(&target, &serde_json::json!({"token": "new"}))
        .expect_err("rename over a directory must fail");
    assert!(!err.to_string().is_empty());

    assert!(target.is_dir());
    assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "keep");
    assert!(tmp_siblings(&target).is_empty());
}

#[test]
fn temp_name_mirrors_with_suffix_pid_and_hex() {
    let path = Path::new("/tmp/xxx/google_token.json");
    let tmp = tmp_path_for(path, 123, "abcdef01");
    assert_eq!(
        tmp.file_name().unwrap().to_string_lossy(),
        "google_token.tmp.123.abcdef01"
    );
    // Suffix-less names still gain the marker (Python with_suffix appends).
    let bare = Path::new("/tmp/xxx/token");
    let tmp_bare = tmp_path_for(bare, 7, "00000000");
    assert_eq!(
        tmp_bare.file_name().unwrap().to_string_lossy(),
        "token.tmp.7.00000000"
    );
}
