//! Parity: tests/persistence_sqlite/core/test_dedupe_migration_contention.py @ a6d60ed.
//!
//! Upstream contract (module docstring): the v25 dedupe migration must degrade
//! gracefully on a contended DB — a write failure mid-migration returns
//! gracefully (no raise); rows migrated before the failure stay migrated,
//! unmigrated rows stay readable, and a later run completes the remainder.
//!
//! The upstream tests inject contention with a cursor proxy that fails UPDATEs
//! after N successes. Rusqlite has no cursor proxy, so contention is injected
//! with real SQLite TEMP triggers that ABORT the 3rd+ migration UPDATE with
//! 'database is locked' — a genuine SqliteFailure through the real write path,
//! not a stub.

use hermes_state::crud::NewSession;
use hermes_state::state::SessionDB;

fn legacy_db(n_rows: usize) -> (tempfile::TempDir, SessionDB) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let db = SessionDB::open(Some(path), false).expect("open");
    for i in 0..n_rows {
        let id = format!("sess-{}", i);
        db.create_session(&id, "test", &NewSession::default())
            .expect("create session");
        let conn = db.writer_conn();
        conn.execute(
            "UPDATE sessions SET system_prompt = ?, system_prompt_hash = NULL WHERE id = ?",
            rusqlite::params![format!("legacy prompt {}", i), id],
        )
        .expect("regress to pre-v25 shape");
    }
    let conn = db.writer_conn();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE id LIKE 'sess-%'",
            [],
            |r| r.get(0),
        )
        .expect("count fixture rows");
    assert_eq!(count, n_rows as i64, "fixture created all rows");
    (dir, db)
}

/// Fail the 3rd+ UPDATE on sessions with a real SQLITE_ABORT ('database is
/// locked'), mirroring upstream's _FailAfterN(fail_after=2) proxy.
fn install_fail_after_two(conn: &rusqlite::Connection) {
    conn.execute_batch(
        "CREATE TEMP TABLE dedupe_progress(n INTEGER); \
         INSERT INTO dedupe_progress VALUES (0); \
         CREATE TEMP TRIGGER dedupe_fail BEFORE UPDATE ON sessions \
           WHEN (SELECT n FROM dedupe_progress) >= 2 \
           BEGIN SELECT RAISE(ABORT, 'database is locked'); END; \
         CREATE TEMP TRIGGER dedupe_inc AFTER UPDATE ON sessions \
           BEGIN UPDATE dedupe_progress SET n = n + 1; END;",
    )
    .expect("install contention triggers");
}

fn uninstall_contention(conn: &rusqlite::Connection) {
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS dedupe_fail; \
         DROP TRIGGER IF EXISTS dedupe_inc; \
         DROP TABLE IF EXISTS dedupe_progress;",
    )
    .expect("remove contention triggers");
}

fn legacy_rows(conn: &rusqlite::Connection) -> Vec<(String, Option<String>, Option<String>)> {
    let mut stmt = conn
        .prepare(
            "SELECT id, system_prompt, system_prompt_hash FROM sessions \
             WHERE id LIKE 'sess-%' ORDER BY id",
        )
        .expect("prepare rows");
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("query rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect rows")
}

// Upstream: test_mid_loop_lock_error_returns_instead_of_raising.
#[test]
fn mid_loop_lock_error_returns_instead_of_raising() {
    let (_dir, db) = legacy_db(5);
    let conn = db.writer_conn();
    install_fail_after_two(&conn);
    // Must NOT raise even though the 3rd UPDATE hits "database is locked".
    let conn_ref: &rusqlite::Connection = &conn;
    db.dedupe_legacy_system_prompts(conn_ref);

    let rows = legacy_rows(&conn);
    let migrated: Vec<_> = rows.iter().filter(|(_, p, _)| p.is_none()).collect();
    let legacy: Vec<_> = rows.iter().filter(|(_, p, _)| p.is_some()).collect();
    assert!(!migrated.is_empty(), "no rows migrated before the lock");
    assert!(!legacy.is_empty(), "expected unmigrated remainder");
    assert!(
        migrated
            .iter()
            .all(|(_, _, h)| h.as_deref().is_some_and(|h| !h.is_empty())),
        "migrated rows carry a hash"
    );
    assert!(
        legacy
            .iter()
            .all(|(_, p, _)| p.as_deref().is_some_and(|p| p.starts_with("legacy prompt"))),
        "legacy rows keep their readable prompt"
    );
    db.close();
}

// Upstream: test_later_run_completes_the_remainder.
#[test]
fn later_run_completes_the_remainder() {
    let (_dir, db) = legacy_db(5);
    let conn = db.writer_conn();
    install_fail_after_two(&conn);
    let conn_ref: &rusqlite::Connection = &conn;
    db.dedupe_legacy_system_prompts(conn_ref);
    uninstall_contention(&conn);
    // Second run with no failures finishes the job.
    db.dedupe_legacy_system_prompts(conn_ref);
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE id LIKE 'sess-%' AND system_prompt IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .expect("count remaining");
    assert_eq!(remaining, 0, "second run migrates the remainder");
    db.close();
}
