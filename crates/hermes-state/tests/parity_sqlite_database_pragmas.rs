//! Parity oracles for `sqlite_support.apply_database_pragmas` +
//! the `apply_wal_with_fallback` connection setup, mirroring upstream
//! tests/persistence_sqlite/core/test_database_pragmas.py @ a6d60ed
//! (TestApplyWalProbe, TestApplyDatabasePragmas,
//! TestPerformancePragmasEndToEnd).
//!
//! Runtime adaptation (documented, not weakened): the bundled SQLite here is
//! in the WAL-reset vulnerable window, so `apply_wal_with_fallback` keeps a
//! fresh file on DELETE where the upstream fixture forces a fixed SQLite and
//! expects WAL. The gate itself is unit-covered by
//! `wal_reset_vulnerability_truth_table_matches_upstream`; below asserts the
//! gate-consistent outcome on this runtime plus the config-pragma contracts
//! that are runtime-independent. Rust `SessionDB` has no WAL per-thread
//! reader (`_get_read_conn`); the E2E asserts writer + read-only attach,
//! which are the connection types this port owns.

use hermes_state::state::SessionDB;
use hermes_state::wal::{
    apply_database_pragmas, apply_wal_with_fallback, is_sqlite_wal_reset_vulnerable,
    on_disk_journal_mode, sqlite_version_info,
};
use rusqlite::Connection;

struct TestHome {
    _dir: tempfile::TempDir,
    token: Option<hermes_constants::OverrideToken>,
}

impl Drop for TestHome {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            hermes_constants::reset_hermes_home_override(token);
        }
    }
}

fn home_with_config(config_text: Option<&str>) -> TestHome {
    let dir = tempfile::tempdir().expect("tempdir");
    if let Some(text) = config_text {
        std::fs::write(dir.path().join("config.yaml"), text).expect("write config.yaml");
    }
    let token = hermes_constants::set_hermes_home_override(Some(dir.path()));
    TestHome {
        _dir: dir,
        token: Some(token),
    }
}

fn db_path(home: &TestHome, name: &str) -> std::path::PathBuf {
    home._dir.path().join(name)
}

fn read_perf(conn: &Connection) -> (i64, i64, i64) {
    (
        conn.query_row("PRAGMA cache_size", [], |r| r.get(0))
            .expect("cache_size"),
        conn.query_row("PRAGMA mmap_size", [], |r| r.get(0))
            .expect("mmap_size"),
        conn.query_row("PRAGMA temp_store", [], |r| r.get(0))
            .expect("temp_store"),
    )
}

#[test]
fn honors_wal_autocheckpoint_from_config() {
    let home = home_with_config(Some("database:\n  wal_autocheckpoint: 250\n"));
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    conn.execute_batch("PRAGMA journal_mode=WAL").expect("wal");
    apply_database_pragmas(&conn, "test.db");
    let v: i64 = conn
        .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
        .expect("read autocheckpoint");
    assert_eq!(v, 250);
}

#[test]
fn honors_journal_size_limit_from_config() {
    let home = home_with_config(Some("database:\n  journal_size_limit: 10485760\n"));
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    conn.execute_batch("PRAGMA journal_mode=WAL").expect("wal");
    apply_database_pragmas(&conn, "test.db");
    let v: i64 = conn
        .query_row("PRAGMA journal_size_limit", [], |r| r.get(0))
        .expect("read size limit");
    assert_eq!(v, 10485760);
}

#[test]
fn noop_when_database_section_missing() {
    let home = home_with_config(None);
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    conn.execute_batch("PRAGMA journal_mode=DELETE")
        .expect("delete");
    apply_database_pragmas(&conn, "test.db");
    assert_eq!(
        on_disk_journal_mode(&conn).as_deref(),
        Some("delete")
    );
}

#[test]
fn never_touches_journal_mode() {
    // journal_mode is owned by apply_wal_with_fallback: a database:
    // journal_mode entry must not cause a second, unguarded mode switch.
    let home = home_with_config(Some("database:\n  journal_mode: delete\n"));
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    conn.execute_batch("PRAGMA journal_mode=WAL").expect("wal");
    apply_database_pragmas(&conn, "test.db");
    assert_eq!(on_disk_journal_mode(&conn).as_deref(), Some("wal"));
}

#[test]
fn ignores_non_integer_values() {
    let home = home_with_config(Some("database:\n  wal_autocheckpoint: lots\n"));
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    conn.execute_batch("PRAGMA journal_mode=WAL").expect("wal");
    let before: i64 = conn
        .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
        .expect("read before");
    apply_database_pragmas(&conn, "test.db");
    let after: i64 = conn
        .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
        .expect("read after");
    assert_eq!(after, before);
}

#[test]
fn ignores_non_integer_performance_values() {
    let home = home_with_config(Some(
        "database:\n  cache_size: big\n  mmap_size: [256]\n  temp_store: ram please\n",
    ));
    let conn = Connection::open(db_path(&home, "pragmas.db")).expect("open");
    let before = read_perf(&conn);
    apply_database_pragmas(&conn, "test.db");
    assert_eq!(read_perf(&conn), before);
}

#[test]
fn configured_pragmas_reach_writer_and_read_only() {
    // E2E guard for config-gated cache_size / mmap_size / temp_store: they
    // must reach every connection type this port owns (writer, read-only
    // cross-profile attach). There is no WAL per-thread reader in Rust
    // SessionDB, so that upstream leg has no counterpart here.
    // NOTE: SQLite's compiled-in cache_size default is already -2000, so
    // the configured -16000 discriminates a reverted prod change.
    let home = home_with_config(Some(
        "database:\n  cache_size: -16000\n  temp_store: 2\n  mmap_size: 1048576\n",
    ));
    let path = db_path(&home, "state.db");
    let expected = (-16000, 1048576, 2);
    let db = SessionDB::open(Some(path.clone()), false).expect("open writer");
    {
        let conn = db.writer_conn();
        assert_eq!(read_perf(&conn), expected);
    }
    db.close();

    let ro = SessionDB::open(Some(path.clone()), true).expect("open read-only");
    {
        let conn = ro.writer_conn();
        assert_eq!(read_perf(&conn), expected);
    }
    ro.close();
}

#[test]
fn defaults_unchanged_without_config() {
    let baseline_conn =
        Connection::open_in_memory().expect("baseline");
    let defaults = read_perf(&baseline_conn);
    drop(baseline_conn);

    let home = home_with_config(None);
    let path = db_path(&home, "state.db");
    let db = SessionDB::open(Some(path.clone()), false).expect("open writer");
    {
        let conn = db.writer_conn();
        assert_eq!(read_perf(&conn), defaults);
    }
    db.close();

    let ro = SessionDB::open(Some(path), true).expect("open read-only");
    {
        let conn = ro.writer_conn();
        assert_eq!(read_perf(&conn), defaults);
    }
    ro.close();
}

#[test]
fn apply_wal_concurrent_connects_no_eio() {
    // 20 threads x 5 connect cycles must not see disk I/O error.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("concurrent.db");
    let errors: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..20 {
            let path = path.clone();
            let errors = &errors;
            scope.spawn(move || {
                for _ in 0..5 {
                    match Connection::open(&path) {
                        Ok(conn) => {
                            if let Err(e) =
                                apply_wal_with_fallback(&conn, "state.db", false)
                            {
                                if e.0.to_ascii_lowercase().contains("disk i/o error") {
                                    errors.lock().unwrap().push(e.0);
                                }
                            }
                        }
                        Err(e) => {
                            if e.to_string().to_ascii_lowercase().contains("disk i/o error") {
                                errors.lock().unwrap().push(e.to_string());
                            }
                        }
                    }
                }
            });
        }
    });
    let errors = errors.lock().unwrap();
    assert!(errors.is_empty(), "disk I/O errors: {:?}", *errors);
}

#[test]
fn fresh_connection_follows_wal_reset_gate() {
    // Adaptation of TestApplyWalProbe.test_sets_wal_on_fresh_connection:
    // upstream forces a fixed SQLite and expects "wal". This runtime's
    // linked SQLite decides: vulnerable keeps DELETE, fixed sets WAL.
    // Either way the returned mode matches the on-disk header.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fresh.db");
    let conn = Connection::open(&path).expect("open");
    let mode = apply_wal_with_fallback(&conn, "state.db", false).expect("apply");
    if is_sqlite_wal_reset_vulnerable(&sqlite_version_info()) {
        assert_eq!(mode, "delete");
    } else {
        assert_eq!(mode, "wal");
    }
    assert_eq!(on_disk_journal_mode(&conn).as_deref(), Some(mode.as_str()));
}
