//! Parity for `plugins/platforms/buzz/buzz_cursors.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_buzz_adapter.py::TestChannelCursorPersistence`: a cursor file is
//! trusted only for the same identity and relay, unreadable files fall back to seeding, the
//! restored seen set keeps the newest 500 ids, saves are atomic, and a deferred write uses its own
//! snapshot and cannot move the file backwards. No network and no URL literals; all file I/O is in
//! a per-test temp dir. Executable checks deferred to CI.

use hermes_platforms::buzz_cursors::{
    cursor_mark, cursor_payload, load_cursors, save_cursors, ChannelCursor, CursorFile,
    CursorWriter, SEEN_CAP,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "buzz_cursors_{}_{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("test dir");
        Self { path }
    }

    fn file(&self) -> PathBuf {
        self.path.join("buzz").join("channel-cursors.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("fixture parent");
    }
    std::fs::write(path, content).expect("fixture file");
}

fn cursor_file(identity: &str, relay: &str, channels: Value) -> String {
    json!({"identity": identity, "relay": relay, "channels": channels}).to_string()
}

#[test]
fn a_cursor_file_is_trusted_only_for_the_same_identity_and_relay() {
    let dir = TempDir::new();
    let path = dir.file();
    let good = || cursor_file("id-a", "relay-a", json!({}));

    assert!(load_cursors(&path, "id-a", "relay-a").channels.is_empty());
    write_file(&path, "{ not json");
    assert!(load_cursors(&path, "id-a", "relay-a").channels.is_empty());
    write_file(&path, &cursor_file("other-id", "relay-a", json!({})));
    assert!(load_cursors(&path, "id-a", "relay-a").channels.is_empty());
    write_file(&path, &cursor_file("id-a", "other-relay", json!({})));
    assert!(load_cursors(&path, "id-a", "relay-a").channels.is_empty());
    write_file(&path, &good());
    assert_eq!(load_cursors(&path, "id-a", "relay-a").identity, "id-a");
}

#[test]
fn restored_entries_skip_malformed_rows_and_keep_the_newest_five_hundred() {
    let dir = TempDir::new();
    let path = dir.file();
    let seen: Vec<String> = (0..SEEN_CAP * 2).map(|i| format!("e{i}")).collect();
    write_file(
        &path,
        &cursor_file(
            "id-a",
            "relay-a",
            json!({
                "not-an-entry": 5,
                "bad-ts": {"last_ts": "not-a-number"},
                "chat": {"chat_type": "dm", "last_ts": "100", "seen": seen},
                "seed": {"last_ts": 7, "seen": "not-a-list"},
            }),
        ),
    );

    let loaded = load_cursors(&path, "id-a", "relay-a");
    assert_eq!(loaded.channels.len(), 2);
    let chat = &loaded.channels["chat"];
    assert_eq!(chat.chat_type, "dm");
    assert_eq!(chat.last_ts, 100);
    assert_eq!(chat.seen.len(), SEEN_CAP);
    assert_eq!(chat.seen[0], format!("e{SEEN_CAP}"));
    assert_eq!(chat.seen[SEEN_CAP - 1], format!("e{}", SEEN_CAP * 2 - 1));
    assert_eq!(loaded.channels["seed"].last_ts, 7);
    assert!(loaded.channels["seed"].seen.is_empty());
}

#[test]
fn payload_saves_atomically_and_round_trips() {
    let dir = TempDir::new();
    let path = dir.file();
    let mut channels = BTreeMap::new();
    channels.insert(
        "ch".to_string(),
        ChannelCursor {
            chat_type: String::new(),
            last_ts: 200,
            seen: vec!["e1".to_string(), "e2".to_string()],
        },
    );
    let payload = cursor_payload("id-a", "relay-a", &channels);
    assert_eq!(payload.channels["ch"].chat_type, "group");
    save_cursors(&path, &payload).expect("atomic save");

    let raw = std::fs::read_to_string(&path).expect("saved file");
    let saved: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(saved["identity"], "id-a");
    assert_eq!(saved["relay"], "relay-a");
    assert_eq!(saved["channels"]["ch"]["last_ts"], 200);
    assert_eq!(load_cursors(&path, "id-a", "relay-a"), payload);
}

#[test]
fn cursor_mark_pins_timestamp_size_and_the_last_seen_id() {
    let state = ChannelCursor {
        chat_type: "group".to_string(),
        last_ts: 100,
        seen: vec!["e1".to_string(), "e2".to_string()],
    };
    let before = cursor_mark(&state);
    assert_eq!(before.last_ts, 100);
    assert_eq!(before.seen_len, 2);
    assert_eq!(before.last_seen.as_deref(), Some("e2"));

    let mut changed = state.clone();
    changed.seen.push("e3".to_string());
    assert_eq!(cursor_mark(&changed).seen_len, 3);
    assert_ne!(cursor_mark(&changed), before);
    let later = ChannelCursor {
        chat_type: "dm".to_string(),
        last_ts: 300,
        seen: vec!["e3".to_string()],
    };
    assert_ne!(cursor_mark(&later), before);
}

#[test]
fn a_deferred_write_uses_its_snapshot_and_never_moves_backwards() {
    let mut channels = BTreeMap::new();
    channels.insert(
        "ch".to_string(),
        ChannelCursor {
            chat_type: "dm".to_string(),
            last_ts: 100,
            seen: vec!["e1".to_string()],
        },
    );
    let writer = CursorWriter::new(cursor_payload("id-a", "relay-a", &channels), 1);
    // Live state moves on after the snapshot was taken.
    channels.get_mut("ch").unwrap().seen.push("e2".to_string());
    let newer = CursorWriter::new(cursor_payload("id-a", "relay-a", &channels), 2);

    let mut written = 0;
    let mut saved: Vec<CursorFile> = Vec::new();
    assert!(newer.persist(&mut written, |p| saved.push(p.clone())));
    assert_eq!(written, 2);
    assert!(!writer.persist(&mut written, |p| saved.push(p.clone())));
    assert_eq!(written, 2);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].channels["ch"].seen, vec!["e1", "e2"]);
}
