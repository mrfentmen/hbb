//! Upstream-derived parity tests for `terminal_backends.modal` @ a6d60ed.
//!
//! checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_constants::{reset_hermes_home_override, set_hermes_home_override, OverrideToken};
use hermes_tools::terminal::modal::{
    as_text, bulk_download_command, bulk_upload_command, delete_direct_snapshot,
    get_snapshot_restore_candidate, quoted_mkdir_command, quoted_rm_command, resolve_modal_image,
    snapshot_store, stdin_chunks, store_direct_snapshot, unique_parent_dirs, update_snapshots,
    upload_command, ResolvedImage,
};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct HomeGuard {
    token: Option<OverrideToken>,
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            reset_hermes_home_override(token);
        }
    }
}

fn isolated_home(path: &Path) -> HomeGuard {
    HomeGuard {
        token: Some(set_hermes_home_override(Some(path))),
    }
}

#[test]
fn snapshot_store_is_profile_scoped() {
    let _lock = HOME_LOCK.lock().unwrap();
    let tmp = tempfile::tempdir().expect("temp home");
    let _home = isolated_home(tmp.path());
    assert_eq!(snapshot_store(), tmp.path().join("modal_snapshots.json"));
}

#[test]
fn restore_prefers_namespaced_snapshot_over_legacy_key() {
    let _lock = HOME_LOCK.lock().unwrap();
    let tmp = tempfile::tempdir().expect("temp home");
    let _home = isolated_home(tmp.path());

    update_snapshots(|data| {
        data.insert(String::from("t1"), json!("im-legacy"));
        data.insert(String::from("direct:t1"), json!("im-direct"));
    });
    assert_eq!(
        get_snapshot_restore_candidate("t1"),
        (Some(String::from("im-direct")), false)
    );

    delete_direct_snapshot("t1", Some("im-direct"));
    assert_eq!(
        get_snapshot_restore_candidate("t1"),
        (Some(String::from("im-legacy")), true)
    );
}

#[test]
fn storing_a_direct_snapshot_drops_the_legacy_entry() {
    let _lock = HOME_LOCK.lock().unwrap();
    let tmp = tempfile::tempdir().expect("temp home");
    let _home = isolated_home(tmp.path());

    update_snapshots(|data| {
        data.insert(String::from("t2"), json!("im-old"));
    });
    store_direct_snapshot("t2", "im-new");

    let raw = fs::read_to_string(snapshot_store()).expect("snapshot file");
    let data: serde_json::Value = serde_json::from_str(&raw).expect("snapshot json");
    assert!(data.get("t2").is_none());
    assert_eq!(data["direct:t2"].as_str(), Some("im-new"));
}

#[test]
fn deleting_a_snapshot_checks_the_id_before_dropping() {
    let _lock = HOME_LOCK.lock().unwrap();
    let tmp = tempfile::tempdir().expect("temp home");
    let _home = isolated_home(tmp.path());

    store_direct_snapshot("t3", "im-real");
    delete_direct_snapshot("t3", Some("im-other"));
    assert_eq!(
        get_snapshot_restore_candidate("t3"),
        (Some(String::from("im-real")), false)
    );

    delete_direct_snapshot("t3", None);
    assert_eq!(get_snapshot_restore_candidate("t3"), (None, false));
}

#[test]
fn corrupt_store_degrades_to_empty_then_recovers() {
    let _lock = HOME_LOCK.lock().unwrap();
    let tmp = tempfile::tempdir().expect("temp home");
    let _home = isolated_home(tmp.path());
    fs::create_dir_all(tmp.path()).expect("home dir");
    fs::write(snapshot_store(), b"\xef\xbb\xbfnot json").expect("corrupt store");

    assert_eq!(get_snapshot_restore_candidate("t4"), (None, false));
    store_direct_snapshot("t4", "im-good");
    assert_eq!(
        get_snapshot_restore_candidate("t4"),
        (Some(String::from("im-good")), false)
    );
}

#[test]
fn image_spec_resolution_matches_upstream_setup_commands() {
    assert_eq!(
        resolve_modal_image("im-abc"),
        ResolvedImage::Snapshot(String::from("im-abc"))
    );

    let plain = resolve_modal_image("python:3.11");
    let ResolvedImage::Registry {
        spec,
        setup_commands,
    } = plain
    else {
        panic!("registry spec expected");
    };
    assert_eq!(spec, "python:3.11");
    assert_eq!(setup_commands.len(), 1);
    assert!(setup_commands[0].contains("ensurepip"));
    assert!(!setup_commands[0].contains("apt-get"));

    let ubuntu = resolve_modal_image("UBUNTU:22.04");
    let ResolvedImage::Registry { setup_commands, .. } = ubuntu else {
        panic!("registry spec expected");
    };
    assert_eq!(setup_commands.len(), 2);
    assert!(setup_commands[0].contains("apt-get install -y -qq python3"));
    assert!(setup_commands[1].contains("ensurepip"));
}

#[test]
fn stdin_chunks_are_byte_exact() {
    let payload = b"abcdefghij";
    let chunks = stdin_chunks(payload, 4);
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].as_slice(), b"abcd");
    assert_eq!(chunks[1].as_slice(), b"efgh");
    assert_eq!(chunks[2].as_slice(), b"ij");
    let rejoined: Vec<u8> = chunks.concat();
    assert_eq!(rejoined.as_slice(), payload.as_slice());
    assert!(stdin_chunks(payload, 0).is_empty());
}

#[test]
fn as_text_replaces_invalid_utf8() {
    assert_eq!(as_text(b"hello"), "hello");
    assert_eq!(as_text(&[0xff, 0xfe]), "\u{fffd}\u{fffd}");
}

#[test]
fn remote_commands_quote_paths_and_deduplicate_parents() {
    let paths = vec![
        String::from("/root/.hermes/a b.txt"),
        String::from("/root/.hermes/c"),
    ];
    assert_eq!(
        quoted_rm_command(&paths),
        "rm -f '/root/.hermes/a b.txt' /root/.hermes/c"
    );
    assert_eq!(
        unique_parent_dirs(&paths),
        vec![String::from("/root/.hermes")]
    );
    assert_eq!(
        quoted_mkdir_command(&unique_parent_dirs(&paths)),
        "mkdir -p /root/.hermes"
    );
    assert_eq!(
        upload_command("/root/.hermes/a b.txt"),
        "mkdir -p /root/.hermes && base64 -d > '/root/.hermes/a b.txt'"
    );
    assert_eq!(
        bulk_upload_command(&paths),
        "mkdir -p /root/.hermes && base64 -d | tar xzf - -C /"
    );
    assert_eq!(
        bulk_download_command(),
        "tar cf - --exclude='*.sock' -C / root/.hermes"
    );
}
