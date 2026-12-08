//! Parity oracles for the doctor half of `SQLiteStoreAdmin`, mirroring
//! upstream `tests/persistence_sqlite/admin/test_doctor_parity.py` @ a6d60ed:
//! quiet-file probes, `opens_cleanly`, structural damage, `integrity_check`,
//! `journal_mode`, `change_stamp`, `session_row_count`, and the quiet
//! `write_health_reason`.
//!
//! Not covered (documented, out of scope for this crate): held-file probes
//! (need a child process holding a read transaction), the exclusive repair
//! guard, `set_journal_mode`, `repair_schema`, the startup-watchdog lease,
//! and the over-limit snapshot skip — all need cross-process holder scans,
//! the FTS repair ladder, or the watchdog, none of which exist in
//! `hermes-state`. Checks deferred to CI (agent execution disabled).

use std::path::{Path, PathBuf};

use hermes_state::admin::{StoreAdmin, WRITE_PROBE_SKIPPED};
use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::state::SessionDB;
use rusqlite::OptionalExtension;
use serde_json::json;

fn admin(path: &Path) -> StoreAdmin {
    StoreAdmin::new(path, true)
}

fn seed(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    let db = SessionDB::open(Some(path.to_path_buf()), false).expect("open");
    db.create_session("s1", "cli", &NewSession::default())
        .expect("create");
    for i in 0..6 {
        db.append_message(
            "s1",
            &MessageInput {
                role: "user".to_string(),
                content: Some(json!(format!("hello {i}"))),
                ..Default::default()
            },
            None,
        )
        .expect("append");
    }
    drop(db);
}

fn exec(path: &Path, sql: &str) {
    let conn = rusqlite::Connection::open(path).expect("raw open");
    conn.execute_batch(sql).expect("raw sql");
}

fn fts_present(path: &Path) -> bool {
    let conn = rusqlite::Connection::open(path).expect("raw open");
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE name='messages_fts_data'",
        [],
        |_| Ok(true),
    )
    .optional()
    .expect("query")
    .unwrap_or(false)
}

fn dump_canonical(path: &Path) -> (Vec<(String, String)>, Vec<(String, String, String)>) {
    let conn = rusqlite::Connection::open(path).expect("dump open");
    let mut sessions = conn
        .prepare("SELECT id, source FROM sessions ORDER BY id")
        .expect("prep")
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows");
    sessions.sort();
    let mut messages = conn
        .prepare("SELECT session_id, role, content FROM messages ORDER BY session_id, id")
        .expect("prep")
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2).unwrap_or_default(),
            ))
        })
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows");
    messages.sort();
    (sessions, messages)
}

fn tear_sessions_btree(path: &Path) {
    let (page_size, root): (i64, i64) = {
        let conn = rusqlite::Connection::open(path).expect("raw");
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .expect("ps");
        let root: i64 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE name='sessions'",
                [],
                |r| r.get(0),
            )
            .expect("root");
        (page_size, root)
    };
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .expect("open rw");
    use std::io::{Seek, SeekFrom, Write};
    file.seek(SeekFrom::Start((root - 1) as u64 * page_size as u64 + 8))
        .expect("seek");
    file.write_all(&[0xffu8; 16]).expect("tear");
}

fn corrupt_fts_index_data(path: &Path) {
    assert!(
        fts_present(path),
        "bundled SQLite must build FTS5 for this probe"
    );
    exec(path, "UPDATE messages_fts_data SET block = X'DEADBEEFDEADBEEF'");
}

fn newest_mtime(path: &Path) -> Option<u64> {
    use std::time::UNIX_EPOCH;
    [path.to_path_buf(), PathBuf::from(format!("{}-wal", path.display()))]
        .iter()
        .filter_map(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|d| d.as_nanos() as u64)
        })
        .max()
}

// ── quiet-file probes ─────────────────────────────────────────────────────

#[test]
fn probes_on_a_quiet_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    let stats = admin(&path).stats();
    assert_eq!(stats.sessions, 1);
    assert_eq!(stats.messages, 6);
    assert!(stats.page_count > 0 && stats.page_size > 0 && stats.file_bytes > 0);
    assert_eq!(admin(&path).session_row_count().expect("count"), 1);
    assert_eq!(admin(&path).integrity_check(None), "ok");
    let mode = admin(&path).journal_mode().expect("mode");
    assert!(mode == "wal" || mode == "delete", "unexpected: {mode}");
    assert_eq!(admin(&path).change_stamp(), newest_mtime(&path));
    // A missing file answers the absents, never raises.
    let missing = dir.path().join("missing").join("state.db");
    assert_eq!(admin(&missing).change_stamp(), None);
    assert_eq!(admin(&missing).integrity_check(None), "absent");
}

#[test]
fn opens_cleanly_and_no_structural_damage_on_a_quiet_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    assert_eq!(admin(&path).opens_cleanly(), None);
    assert!(!admin(&path).has_structural_damage());
    assert_eq!(admin(&path).write_health_reason(false), None);
    assert_eq!(admin(&path).write_health_reason(true), None);
}

// ── damage ────────────────────────────────────────────────────────────────

#[test]
fn opens_cleanly_and_structural_damage() {
    for damage in [false, true] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.db");
        seed(&path);
        if damage {
            tear_sessions_btree(&path);
        }
        let opens = admin(&path).opens_cleanly();
        let structural = admin(&path).has_structural_damage();
        let integrity = admin(&path).integrity_check(None);
        if !damage {
            assert_eq!(opens, None);
            assert!(!structural);
            assert_eq!(integrity, "ok");
            continue;
        }
        // The tear must trip the walk or the open probe.
        assert!(
            opens.is_some() || integrity != "ok",
            "torn page passed every probe"
        );
        if integrity != "ok" {
            assert!(structural, "named damage must be structural");
        }
    }
}

#[test]
fn corrupt_fts_shadow_blocks_fail_the_write_probe_not_the_walk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    let before = dump_canonical(&path);
    corrupt_fts_index_data(&path);
    // Reads and the walk pass; the rolled-back write probe refuses.
    let opens = admin(&path).opens_cleanly();
    assert!(opens.is_some(), "fts damage must fail the write probe");
    assert!(
        !admin(&path).has_structural_damage(),
        "fts-only damage is not structural"
    );
    assert_eq!(admin(&path).write_health_reason(false), opens);
    assert_eq!(admin(&path).write_health_reason(true), opens);
    assert_eq!(dump_canonical(&path), before);
}

// ── integrity_check ───────────────────────────────────────────────────────

#[test]
fn integrity_check_of_a_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    assert_eq!(admin(&home.join("state.db")).integrity_check(None), "absent");
    assert!(std::fs::read_dir(&home).expect("ls").next().is_none());
}

#[test]
fn integrity_check_deadlines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    assert_eq!(admin(&path).integrity_check(None), "ok");
    assert_eq!(admin(&path).integrity_check(Some(60.0)), "ok");
    assert!(admin(&path)
        .integrity_check(Some(0.0))
        .starts_with("check-incomplete"));

    tear_sessions_btree(&path);
    let verdict = admin(&path).integrity_check(None);
    assert_ne!(verdict, "ok");
    assert!(admin(&path)
        .integrity_check(Some(0.0))
        .starts_with("check-incomplete"));
}

// ── journal_mode ──────────────────────────────────────────────────────────

#[test]
fn journal_mode_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    for mode in ["wal", "delete"] {
        exec(&path, &format!("PRAGMA journal_mode={mode}"));
        assert_eq!(admin(&path).journal_mode().as_deref(), Some(mode));
    }
    // A missing file has no mode to report, and never raises.
    assert_eq!(
        admin(&dir.path().join("nope.db")).journal_mode(),
        None
    );
}

// ── session_row_count ─────────────────────────────────────────────────────

#[test]
fn session_row_count_matches_and_raises_the_doctor_message() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    seed(&path);
    assert_eq!(admin(&path).session_row_count().expect("count"), 1);

    let garbage = dir.path().join("garbage.db");
    std::fs::write(&garbage, b"not a database".repeat(512)).expect("garbage");
    let err = admin(&garbage).session_row_count().expect_err("must raise");
    assert!(
        err.to_string().contains("not a database"),
        "unexpected: {err}"
    );
}

// ── contract ──────────────────────────────────────────────────────────────

#[test]
fn the_doctor_answers_with_the_admin_contracts_skip_notice() {
    assert_eq!(
        WRITE_PROBE_SKIPPED,
        "state.db write-health probe skipped: store is held by a live writer and larger than 1 GB (run 'hermes doctor --fix' to probe it)"
    );
}
