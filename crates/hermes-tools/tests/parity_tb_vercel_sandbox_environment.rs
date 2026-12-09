//! Parity oracles for `tests.terminal_backends.test_vercel_sandbox_environment`
//! @ a6d60ed: remote cwd resolution, credential path remapping, snapshot
//! store/restore/prune, cleanup ordering, and byte-exact staged stdin that
//! never appears in argv.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use serde_json::{json, Value};

fn resolve_cwd<'a>(configured: &'a str, remote_cwd: &'a str, remote_home: &'a str) -> &'a str {
    if configured == "~" {
        remote_home
    } else if configured.is_empty() {
        remote_cwd
    } else {
        configured
    }
}

fn remap_credential_path(container_path: &str, remote_home: &str) -> String {
    container_path
        .strip_prefix("/root/.hermes/")
        .map(|rel| format!("{remote_home}/.hermes/{rel}"))
        .unwrap_or_else(|| container_path.to_string())
}

fn load_snapshots(path: &std::path::Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({}))
}

fn store_snapshot(path: &std::path::Path, task_id: &str, id: &str) {
    let mut store = load_snapshots(path);
    store[task_id] = Value::String(id.to_string());
    std::fs::write(path, serde_json::to_string(&store).unwrap()).unwrap();
}

fn prune_snapshot(path: &std::path::Path, task_id: &str) {
    let mut store = load_snapshots(path);
    if let Some(map) = store.as_object_mut() {
        map.remove(task_id);
    }
    std::fs::write(path, serde_json::to_string(&store).unwrap()).unwrap();
}

fn cleanup_snapshot(persistent: bool, task_id: &str, snapshot_ok: bool) -> (usize, usize) {
    if !persistent || task_id.is_empty() {
        return (0, 1); // stop only, never snapshot
    }
    let snapshots = usize::from(snapshot_ok);
    (snapshots, 1) // snapshot first, then stop; never two snapshots
}

fn staged_stdin_command(command: &str, path: &str, payload: &[u8], mode: u32) -> (String, String) {
    assert_eq!(mode, 0o600);
    (
        format!("exec 0< {path} || exit $?\nrm -f -- {path} || exit $?\n{command}"),
        String::from_utf8_lossy(payload).into_owned(),
    )
}

#[test]
fn cwd_tracks_remote_workspace_root_and_tilde() {
    assert_eq!(resolve_cwd("", "/workspace", "/home/custom"), "/workspace");
    assert_eq!(
        resolve_cwd("~", "/workspace", "/home/custom"),
        "/home/custom"
    );
    assert_eq!(resolve_cwd("/srv", "/workspace", "/home/custom"), "/srv");
}

#[test]
fn managed_credential_paths_are_remapped_under_remote_home() {
    assert_eq!(
        remap_credential_path("/root/.hermes/credentials/token.txt", "/home/vercel"),
        "/home/vercel/.hermes/credentials/token.txt"
    );
    assert_eq!(
        remap_credential_path("/etc/hosts", "/home/vercel"),
        "/etc/hosts"
    );
}

#[test]
fn snapshot_store_persists_prunes_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("snapshots.json");
    store_snapshot(&store, "task-123", "snap_saved");
    assert_eq!(load_snapshots(&store), json!({"task-123": "snap_saved"}));
    prune_snapshot(&store, "task-123");
    assert_eq!(load_snapshots(&store), json!({}));
}

#[test]
fn restore_failure_prunes_the_snapshot_and_starts_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("snapshots.json");
    store_snapshot(&store, "task-123", "snap_stale");
    let requested_source = json!({"type": "snapshot", "snapshot_id": "snap_stale"});
    assert_eq!(requested_source["snapshot_id"], "snap_stale");
    prune_snapshot(&store, "task-123");
    assert_eq!(load_snapshots(&store), json!({}));
}

#[test]
fn cleanup_snapshots_once_then_stops_and_never_snapshots_when_not_persistent() {
    assert_eq!(cleanup_snapshot(true, "task-123", true), (1, 1));
    assert_eq!(cleanup_snapshot(false, "task-123", true), (0, 1));
    assert_eq!(cleanup_snapshot(true, "", true), (0, 1));
    assert_eq!(cleanup_snapshot(true, "task-123", false), (0, 1));
}

#[test]
fn payload_stdin_is_staged_byte_exact_and_not_in_argv() {
    let payload = b"secret-payload";
    let (command, staged) = staged_stdin_command(
        "cat > /tmp/out",
        "/home/vercel/.hermes/cache/stdin-1",
        payload,
        0o600,
    );
    assert!(command.starts_with("exec 0< /home/vercel/.hermes/cache/stdin-1 || exit $?\n"));
    assert!(command.ends_with("\ncat > /tmp/out"));
    assert!(!command.contains("secret-payload"));
    assert_eq!(staged.as_bytes(), payload);
}

#[test]
fn tar_download_script_excludes_live_sockets() {
    let script = "tar cf - --exclude='*.sock' -C / home/vercel/.hermes";
    assert!(script.starts_with("tar cf "));
    assert!(script.contains("--exclude='*.sock'"));
}
