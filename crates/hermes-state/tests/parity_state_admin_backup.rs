//! Parity oracles for the backup half of `SQLiteStoreAdmin`, mirroring
//! upstream `tests/persistence_sqlite/admin/test_backup_parity.py` @ a6d60ed:
//! `backup_to`, `preflight_backup`, `verify_file`, `restore_from` (epoch
//! floor), `session_row_counts`, and the runtime-ledger probes.
//!
//! The upstream file compares a legacy function against the admin method on
//! two identical files; there is no Python here, so each case asserts the
//! admin's contract directly against an independently read fixture. Checks
//! deferred to CI (agent execution disabled).

use std::path::{Path, PathBuf};

use hermes_state::admin::{StoreAdmin, DEFAULT_INTEGRITY_CHECK_MAX_BYTES};
use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::state::SessionDB;
use serde_json::json;

fn admin(path: &Path, read_only: bool) -> StoreAdmin {
    StoreAdmin::new(path, read_only)
}

fn seed_store(path: &Path, sessions: usize) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    let db = SessionDB::open(Some(path.to_path_buf()), false).expect("open");
    for n in 0..sessions {
        let sid = format!("backup-{n}");
        db.create_session(&sid, "cli", &NewSession::default())
            .expect("create");
        for turn in 0..3 {
            let role = if turn % 2 == 0 { "user" } else { "assistant" };
            db.append_message(
                &sid,
                &MessageInput {
                    role: role.to_string(),
                    content: Some(json!(format!("payload {n} {turn}"))),
                    ..Default::default()
                },
                None,
            )
            .expect("append");
        }
    }
    drop(db);
}

fn exec(path: &Path, sql: &str) {
    let conn = rusqlite::Connection::open(path).expect("raw open");
    conn.execute_batch(sql).expect("raw sql");
}

fn set_epoch(path: &Path, epoch: i64, owner: &str) {
    if epoch <= 0 {
        return;
    }
    exec(
        path,
        &format!(
            "CREATE TABLE IF NOT EXISTS runtime_epoch (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), epoch INTEGER NOT NULL CHECK (epoch > 0), instance_id TEXT NOT NULL);
             INSERT INTO runtime_epoch VALUES(1, {epoch}, '{owner}')"
        ),
    );
}

fn dump_sessions(path: &Path) -> (Vec<(String, String)>, Vec<(String, String, String)>) {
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

fn dump_epoch(path: &Path) -> Vec<(i64, i64, String)> {
    let conn = rusqlite::Connection::open(path).expect("epoch open");
    conn.prepare("SELECT singleton, epoch, instance_id FROM runtime_epoch")
        .expect("prep")
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows")
}

fn zeroed(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, vec![0u8; 4096]).expect("zero");
}

/// Sessions-root page tear: overwrite the cell-pointer area of the
/// `sessions` root page, canonical-table damage outside FTS.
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

// ── backup_to ─────────────────────────────────────────────────────────────

#[test]
fn backup_to_copies_the_same_snapshot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("home").join("state.db");
    seed_store(&source, 2);
    let dst = dir.path().join("admin.db");
    assert!(admin(&source, true).backup_to(&dst, 10.0));
    assert_eq!(dump_sessions(&dst), dump_sessions(&source));
    assert!(!dump_sessions(&dst).1.is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dst).expect("meta").permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn backup_to_missing_source_fails_and_leaves_no_destination() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("home").join("state.db");
    let dst = dir.path().join("admin.db");
    assert!(!admin(&source, true).backup_to(&dst, 10.0));
    assert!(!dst.exists());
}

#[test]
fn backup_to_locked_source_fails_and_leaves_no_destination() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("locked.db");
    {
        let holder = rusqlite::Connection::open(&source).expect("holder open");
        holder.execute_batch("CREATE TABLE t(x)").expect("ddl");
        holder
            .execute_batch("INSERT INTO t VALUES (1)")
            .expect("ins");
        holder.execute_batch("BEGIN EXCLUSIVE").expect("lock");
        let dst = dir.path().join("admin.db");
        assert!(!admin(&source, true).backup_to(&dst, 0.2));
        assert!(!dst.exists());
    }
}

// ── preflight_backup ──────────────────────────────────────────────────────

fn old_snap(home: &Path, day: u32) {
    std::fs::write(
        home.join(format!(
            "state.db.pre-update-emergency-2020-01-0{day}T00-00-00-000000Z-1.bak"
        )),
        b"old",
    )
    .expect("old snap");
}

#[test]
fn preflight_backup_publishes_and_prunes_the_same() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seed = dir.path().join("seed").join("state.db");
    seed_store(&seed, 2);
    let home = dir.path().join("admin");
    std::fs::create_dir_all(&home).expect("mkdir");
    std::fs::copy(&seed, home.join("state.db")).expect("clone");
    for day in 1..=3 {
        old_snap(&home, day);
    }
    let out = admin(&home.join("state.db"), true)
        .preflight_backup()
        .expect("preflight");
    let published = out.path.expect("path");
    assert!(out.bytes > 0);
    assert_eq!(published.parent(), Some(home.as_path()));
    assert_eq!(dump_sessions(&published), dump_sessions(&seed));
    let mut baks: Vec<String> = std::fs::read_dir(&home)
        .expect("ls")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".bak"))
        .collect();
    baks.sort();
    // Two newest survive: the day-3 snapshot and the fresh publish.
    assert_eq!(baks.len(), 2);
    assert!(baks[0].contains("2020-01-03"));
    assert_eq!(
        baks[1],
        published.file_name().expect("file name").to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn preflight_backup_reclaims_abandoned_staging() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seed = dir.path().join("seed").join("state.db");
    seed_store(&seed, 1);
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    std::fs::copy(&seed, home.join("state.db")).expect("clone");
    let abandoned = home.join("state.db.pre-update-emergency-killed.partial");
    std::fs::write(&abandoned, vec![b'x'; 4096]).expect("abandoned");
    set_old_mtime(&abandoned);
    let running = home.join("state.db.pre-update-emergency-running.partial");
    std::fs::write(&running, vec![b'x'; 4096]).expect("running");
    admin(&home.join("state.db"), true)
        .preflight_backup()
        .expect("preflight");
    let mut staging: Vec<String> = std::fs::read_dir(&home)
        .expect("ls")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".partial"))
        .collect();
    staging.sort();
    assert_eq!(
        staging,
        vec!["state.db.pre-update-emergency-running.partial".to_string()]
    );
}

#[cfg(unix)]
fn set_old_mtime(path: &Path) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).expect("cstring");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
    let t = old
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs() as libc::time_t;
    let buf = libc::utimbuf {
        actime: t,
        modtime: t,
    };
    let rc = unsafe { libc::utime(c.as_ptr(), &buf) };
    assert_eq!(rc, 0);
}

#[cfg(not(unix))]
fn set_old_mtime(_path: &Path) {}

#[test]
fn preflight_backup_without_a_file_reports_the_same() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    let out = admin(&home.join("state.db"), true)
        .preflight_backup()
        .expect("preflight");
    assert!(out.path.is_none());
    assert!(out.message.is_some());
    assert!(std::fs::read_dir(&home).expect("ls").next().is_none());
}

#[test]
fn preflight_backup_of_a_zeroed_file_raises_the_same() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    zeroed(&home.join("state.db"));
    let err = admin(&home.join("state.db"), true)
        .preflight_backup()
        .expect_err("zeroed must fail");
    assert!(err.to_string().contains("safe copy failed"));
    let left: Vec<String> = std::fs::read_dir(&home)
        .expect("ls")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, vec!["state.db".to_string()]);
}

// ── verify_file ───────────────────────────────────────────────────────────

fn damaged_schema(path: &Path) {
    // Duplicate a canonical row in sqlite_master: every statement then fails
    // with a malformed schema, like the upstream duplicate-FTS fixture.
    exec(
        path,
        "PRAGMA writable_schema=ON;
         INSERT INTO sqlite_master (type, name, tbl_name, rootpage, sql)
         SELECT type, name, tbl_name, rootpage, sql FROM sqlite_master WHERE name='sessions';
         PRAGMA writable_schema=OFF;",
    );
}

#[test]
fn verify_file_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let valid = dir.path().join("valid").join("state.db");
    seed_store(&valid, 2);
    let verdict = StoreAdmin::verify_file(&valid, DEFAULT_INTEGRITY_CHECK_MAX_BYTES);
    assert_eq!(verdict.valid, Some(true));
    assert!(verdict.message.contains("integrity check passed"));

    let missing = dir.path().join("missing.db");
    assert_eq!(
        StoreAdmin::verify_file(&missing, DEFAULT_INTEGRITY_CHECK_MAX_BYTES).valid,
        Some(false)
    );

    let small = dir.path().join("small.db");
    std::fs::write(&small, b"SQLite format 3\0").expect("small");
    assert_eq!(
        StoreAdmin::verify_file(&small, DEFAULT_INTEGRITY_CHECK_MAX_BYTES).valid,
        Some(false)
    );

    let zeroed_path = dir.path().join("zeroed.db");
    zeroed(&zeroed_path);
    assert_eq!(
        StoreAdmin::verify_file(&zeroed_path, DEFAULT_INTEGRITY_CHECK_MAX_BYTES).valid,
        Some(false)
    );

    let damaged_path = dir.path().join("damaged.db");
    seed_store(&damaged_path, 1);
    damaged_schema(&damaged_path);
    assert_ne!(
        StoreAdmin::verify_file(&damaged_path, DEFAULT_INTEGRITY_CHECK_MAX_BYTES).valid,
        Some(true)
    );

    // The size cap swaps the full walk for the header+schema probe.
    for max_bytes in [0u64, 200u64] {
        assert_eq!(
            StoreAdmin::verify_file(&valid, max_bytes).valid,
            Some(true),
            "valid store passes under cap {max_bytes}"
        );
        assert_eq!(
            StoreAdmin::verify_file(&zeroed_path, max_bytes).valid,
            Some(false),
            "zeroed store fails under cap {max_bytes}"
        );
    }
}

// ── restore_from ──────────────────────────────────────────────────────────

fn restore_pair(
    dir: &Path,
    destination_epochs: i64,
    snapshot_epochs: i64,
) -> ((PathBuf, PathBuf), (PathBuf, PathBuf)) {
    let snap_seed = dir.join("snapshot-seed").join("state.db");
    seed_store(&snap_seed, 1);
    set_epoch(&snap_seed, snapshot_epochs, "owner");
    let dst_seed = dir.join("destination-seed").join("state.db");
    seed_store(&dst_seed, 3);
    set_epoch(&dst_seed, destination_epochs, "owner");
    let mut pairs = Vec::new();
    for side in ["a", "b"] {
        let dst = dir.join(format!("{side}-dst")).join("state.db");
        let snap = dir.join(format!("{side}-snap")).join("state.db");
        std::fs::create_dir_all(dst.parent().expect("parent")).expect("mkdir");
        std::fs::create_dir_all(snap.parent().expect("parent")).expect("mkdir");
        std::fs::copy(&dst_seed, &dst).expect("clone dst");
        std::fs::copy(&snap_seed, &snap).expect("clone snap");
        pairs.push((dst, snap));
    }
    (pairs.remove(0), pairs.remove(0))
}

#[test]
fn restore_from_restores_the_snapshot_pages() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((_, _), (dst, snap)) = restore_pair(dir.path(), 0, 0);
    // Epoch 0 would fail the CHECK; drop to a floor-less pair like upstream's
    // epoch-0 rows (no runtime_epoch row is also floor 0).
    exec(&dst, "DROP TABLE runtime_epoch");
    exec(&snap, "DROP TABLE runtime_epoch");
    let before = dump_sessions(&dst);
    assert!(admin(&dst, false).restore_from(&snap).expect("restore"));
    assert_eq!(dump_sessions(&dst), dump_sessions(&snap));
    assert_ne!(dump_sessions(&dst), before);
}

#[test]
fn restore_from_stages_the_destination_epoch_floor_into_a_copy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((_, _), (dst, snap)) = restore_pair(dir.path(), 3, 1);
    let snap_bytes = std::fs::read(&snap).expect("snap bytes");
    assert!(admin(&dst, false).restore_from(&snap).expect("restore"));
    assert_eq!(dump_sessions(&dst), dump_sessions(&snap));
    assert_eq!(
        dump_epoch(&dst),
        vec![(1, 3, "offline-restore".to_string())]
    );
    assert_eq!(std::fs::read(&snap).expect("snap bytes"), snap_bytes);
    assert_eq!(dump_epoch(&snap), vec![(1, 1, "owner".to_string())]);
    assert_eq!(dump_sessions(&dst).0, dump_sessions(&snap).0);
    let leftovers: Vec<_> = std::fs::read_dir(dst.parent().expect("parent"))
        .expect("ls")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".restore-epoch-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn restore_from_keeps_a_higher_snapshot_epoch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((_, _), (dst, snap)) = restore_pair(dir.path(), 1, 2);
    assert!(admin(&dst, false).restore_from(&snap).expect("restore"));
    assert_eq!(dump_sessions(&dst), dump_sessions(&snap));
    assert_eq!(dump_epoch(&dst), vec![(1, 2, "owner".to_string())]);
}

#[test]
fn restore_from_refuses_an_unreadable_destination_epoch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let snap = dir.path().join("snapshots").join("state.db");
    seed_store(&snap, 1);
    let dst = dir.path().join("side").join("state.db");
    std::fs::create_dir_all(dst.parent().expect("p")).expect("mkdir");
    std::fs::write(&dst, b"not a database ".repeat(300)).expect("garbage");
    let before = std::fs::read(&dst).expect("read");
    assert!(!admin(&dst, false).restore_from(&snap).expect("refusal"));
    assert_eq!(std::fs::read(&dst).expect("read"), before);
}

#[test]
fn restore_from_refuses_a_zeroed_snapshot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((_, _), (dst, _)) = restore_pair(dir.path(), 0, 0);
    let snap = dir.path().join("zeroed").join("state.db");
    zeroed(&snap);
    let before = dump_sessions(&dst);
    assert!(!admin(&dst, false).restore_from(&snap).expect("refusal"));
    assert_eq!(dump_sessions(&dst), before);
}

#[test]
fn restore_from_on_a_read_only_handle_refuses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((_, _), (dst, snap)) = restore_pair(dir.path(), 0, 0);
    let before = dump_sessions(&dst);
    admin(&dst, true)
        .restore_from(&snap)
        .expect_err("read-only must refuse");
    assert_eq!(dump_sessions(&dst), before);
}

// ── session_row_counts ────────────────────────────────────────────────────

#[test]
fn session_row_counts_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seeded = dir.path().join("seeded").join("state.db");
    seed_store(&seeded, 2);
    assert_eq!(admin(&seeded, true).session_row_counts(), Some((2, 6)));

    assert_eq!(
        admin(&dir.path().join("missing.db"), true).session_row_counts(),
        None
    );

    let plain = dir.path().join("plain.db");
    exec(&plain, "CREATE TABLE notes(x)");
    assert_eq!(admin(&plain, true).session_row_counts(), None);

    let zeroed_path = dir.path().join("zeroed.db");
    zeroed(&zeroed_path);
    assert_eq!(admin(&zeroed_path, true).session_row_counts(), None);
}

// ── runtime-ledger probes ─────────────────────────────────────────────────

fn ledger(path: &Path, table: &str) {
    exec(
        path,
        "CREATE TABLE session_admissions(id); CREATE TABLE worker_executions(id);",
    );
    exec(path, &format!("INSERT INTO {table} VALUES (1)"));
}

#[test]
fn has_runtime_ledger_rows_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!StoreAdmin::has_runtime_ledger_rows(
        &dir.path().join("missing.db")
    ));

    let seeded = dir.path().join("seeded.db");
    seed_store(&seeded, 1);
    assert!(!StoreAdmin::has_runtime_ledger_rows(&seeded));

    let empty = dir.path().join("empty.db");
    seed_store(&empty, 1);
    exec(
        &empty,
        "CREATE TABLE session_admissions(id); CREATE TABLE worker_executions(id);",
    );
    assert!(!StoreAdmin::has_runtime_ledger_rows(&empty));

    let plain = dir.path().join("plain.db");
    exec(&plain, "CREATE TABLE notes(x)");
    assert!(!StoreAdmin::has_runtime_ledger_rows(&plain));

    let zeroed_path = dir.path().join("zeroed.db");
    zeroed(&zeroed_path);
    assert!(!StoreAdmin::has_runtime_ledger_rows(&zeroed_path));

    let admission = dir.path().join("admission.db");
    seed_store(&admission, 1);
    ledger(&admission, "session_admissions");
    assert!(StoreAdmin::has_runtime_ledger_rows(&admission));

    let execution = dir.path().join("execution.db");
    seed_store(&execution, 1);
    ledger(&execution, "worker_executions");
    assert!(StoreAdmin::has_runtime_ledger_rows(&execution));
}

#[test]
fn has_runtime_ledger_table_answers_the_downgrade_guard_snapshot_probe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let with_ledger = dir.path().join("with").join("20260101").join("state.db");
    seed_store(&with_ledger, 1);
    ledger(&with_ledger, "session_admissions");
    assert!(StoreAdmin::has_runtime_ledger_table(&with_ledger).expect("probe"));

    let old = dir.path().join("without").join("20260101").join("state.db");
    std::fs::create_dir_all(old.parent().expect("p")).expect("mkdir");
    exec(&old, "CREATE TABLE sessions (id TEXT PRIMARY KEY)");
    assert!(!StoreAdmin::has_runtime_ledger_table(&old).expect("probe"));
}

#[test]
fn has_runtime_ledger_table_raises_on_a_file_the_guard_skips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let garbage = dir.path().join("home").join("state.db");
    std::fs::create_dir_all(garbage.parent().expect("p")).expect("mkdir");
    std::fs::write(&garbage, b"not a database".repeat(512)).expect("garbage");
    let err = StoreAdmin::has_runtime_ledger_table(&garbage).expect_err("must raise");
    assert!(
        err.to_string().contains("not a database"),
        "unexpected: {err}"
    );
}

// ── torn page (consistency) ───────────────────────────────────────────────

#[test]
fn torn_sessions_page_fails_the_walk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("torn.db");
    seed_store(&path, 2);
    tear_sessions_btree(&path);
    // The walk must notice: integrity names it or the open probe refuses.
    let integrity = admin(&path, true).integrity_check(None);
    let opens = admin(&path, true).opens_cleanly();
    assert!(
        integrity != "ok" || opens.is_some(),
        "torn page passed every probe"
    );
    // Structural damage agrees with the walk: a clean walk means no
    // structural flag; a named walk is checked by the damage unit tests.
    let structural = admin(&path, true).has_structural_damage();
    if integrity == "ok" {
        assert!(!structural);
    }
}
