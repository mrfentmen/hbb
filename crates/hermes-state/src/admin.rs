//! Physical file administration for SQLite session stores.
//!
//! PARITY: `persistence/sqlite/admin/_backup.py` + `_doctor.py` (the
//! `BackupAdmin` / `DoctorAdmin` halves of `SQLiteStoreAdmin`) @ a6d60ed —
//! `backup_to`, `preflight_backup`, `verify_file`, `restore_from` (epoch
//! floor), `session_row_counts`, the runtime-ledger probes, `integrity_check`,
//! `journal_mode`, `change_stamp`, `session_row_count`, `opens_cleanly`,
//! `has_structural_damage`, `write_health_reason`, `stats`.
//!
//! Intentional divergences (no gateway/registry in this crate):
//! * Snapshots use `VACUUM INTO`, not the `sqlite3.backup()` step loop:
//!   `rusqlite`'s `backup` module is off (its Cargo feature cannot be enabled
//!   without editing `Cargo.toml`, which is frozen) and `VACUUM INTO` reads a
//!   WAL store into one complete image the same way. A locked source still
//!   fails closed with no destination left behind, but there is no
//!   busy-deadline retry loop, no off-main-thread step, and no
//!   WAL-recovery polling: one attempt, fail fast.
//! * `restore_from` publishes by checkpoint + in-place copy, not by
//!   `backup()`-into-the-live-inode: equivalent for a store no other process
//!   holds, which is all this crate can prove. There is no
//!   `exclusive_maintenance` reservation (gateway ownership lives outside
//!   `hermes-state`).
//! * Holder scans (`foreign_holders`, `holder_count`, `live_writer_holds`,
//!   `held_refusal`, `exclusive_repair_guard`), `set_journal_mode`,
//!   `repair_schema`, and the held-store snapshot branch of
//!   `write_health_reason` are absent: they need `lsof`/proc scans and the FTS
//!   repair ladder, which do not exist in this crate yet. `write_health_reason`
//!   answers the quiet-store probe only.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Error as RusqliteError, ErrorCode, OpenFlags, OptionalExtension};

// ── errors ────────────────────────────────────────────────────────────────

/// Typed admin failure. Read probes that must never raise return `Option` /
/// `String` verdicts instead; only handle misuse (`read_only` writes) and
/// unreadable epoch floors surface as `Err`.
#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    /// Caller or store-state refusal carrying the human reason.
    #[error("{0}")]
    Permanent(String),
}

/// What `StoreAdmin::write_health_reason` answers when it skipped the probe.
// PARITY: persistence/core/admin.py WRITE_PROBE_SKIPPED @ a6d60ed.
pub const WRITE_PROBE_SKIPPED: &str = "state.db write-health probe skipped: store is held by a live writer and larger than 1 GB (run 'hermes doctor --fix' to probe it)";

/// Above this size `PRAGMA integrity_check` is replaced by the header+schema probe.
// PARITY: _backup.py DEFAULT_INTEGRITY_CHECK_MAX_BYTES @ a6d60ed.
pub const DEFAULT_INTEGRITY_CHECK_MAX_BYTES: u64 = 2 << 30;

// ── verdict shapes ────────────────────────────────────────────────────────

/// Tri-state file verdict. `valid` is `None` when the file could not be read
/// right now (locked or held): callers must not restore over a `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVerdict {
    pub valid: Option<bool>,
    pub message: String,
    pub size: Option<u64>,
}

/// Published emergency snapshot (or the fresh-install notice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightBackup {
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub message: Option<String>,
}

/// Best-effort read-only stats snapshot of the file; zeros when unreadable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateStats {
    pub sessions: i64,
    pub messages: i64,
    pub page_count: i64,
    pub page_size: i64,
    pub file_bytes: u64,
}

// ── handle ────────────────────────────────────────────────────────────────

/// One `state.db` path, opened for reading only unless `read_only` is false.
// PARITY: _base.py AdminFile @ a6d60ed.
pub struct StoreAdmin {
    db_path: PathBuf,
    read_only: bool,
}

impl StoreAdmin {
    /// Bind to one `state.db` file.
    pub fn new(db_path: impl Into<PathBuf>, read_only: bool) -> Self {
        Self {
            db_path: db_path.into(),
            read_only,
        }
    }

    /// Borrow the bound path.
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Whether this handle refuses writes.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn require_writable(&self, operation: &str) -> Result<(), AdminError> {
        if self.read_only {
            return Err(AdminError::Permanent(format!(
                "{operation} needs a writable store admin for {}",
                self.db_path.display()
            )));
        }
        Ok(())
    }

    // ── backup_to ────────────────────────────────────────────────────

    /// WAL-safe snapshot of the file into `dst`; `false`, with `dst`
    /// removed, when no consistent snapshot can be made.
    // PARITY: _backup.py BackupAdmin.backup_to @ a6d60ed (VACUUM INTO in
    // place of the backup() step loop; see module docs).
    pub fn backup_to(&self, dst: &Path, _timeout_seconds: f64) -> bool {
        let src = &self.db_path;
        if !src.is_file() {
            return false;
        }
        if let Some(parent) = dst.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        // VACUUM INTO refuses an existing target on some builds, so start
        // from a missing path; anything left behind on failure is removed.
        let _ = std::fs::remove_file(dst);
        let conn = match Connection::open(src) {
            Ok(conn) => conn,
            Err(_) => return false,
        };
        // No implicit busy wait: a locked source fails this attempt closed.
        let _ = conn.busy_timeout(Duration::from_millis(0));
        let sql = format!("VACUUM INTO '{}'", escape_literal(&dst_string(dst)));
        if conn.execute_batch(&sql).is_err() {
            let _ = std::fs::remove_file(dst);
            return false;
        }
        // Owner-only snapshot databases (session + tool state).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(md) = std::fs::metadata(dst) {
                let mut perms = md.permissions();
                perms.set_mode(0o600);
                let _ = std::fs::set_permissions(dst, perms);
            }
        }
        true
    }

    // ── preflight_backup ─────────────────────────────────────────────

    /// Publish an emergency snapshot beside the file; never prune recovery
    /// files when the copy itself fails.
    // PARITY: _backup.py BackupAdmin.preflight_backup @ a6d60ed.
    pub fn preflight_backup(&self) -> Result<PreflightBackup, AdminError> {
        const PREFIX: &str = "state.db.pre-update-emergency-";
        let source = &self.db_path;
        let home = source.parent().unwrap_or_else(|| Path::new("."));
        if !source.exists() {
            return Ok(PreflightBackup {
                path: None,
                bytes: 0,
                message: Some("state.db not found (fresh install?)".to_string()),
            });
        }
        reclaim_abandoned_staging(home, PREFIX);
        let stamp = emergency_stamp();
        let destination = home.join(format!("{PREFIX}{stamp}.bak"));
        let staged = home.join(format!("{PREFIX}{stamp}.partial"));
        let published = (|| -> Result<u64, String> {
            if !self.backup_to(&staged, 10.0) {
                return Err(
                    "SQLite safe copy failed; previous emergency snapshots were retained"
                        .to_string(),
                );
            }
            let ok = open_rw(&staged)
                .and_then(|c| {
                    c.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
                })
                .map(|v| v == "ok")
                .unwrap_or(false);
            if !ok {
                return Err("SQLite snapshot integrity check failed".to_string());
            }
            let size = std::fs::metadata(&staged).map(|m| m.len()).unwrap_or(0);
            std::fs::rename(&staged, &destination)
                .map_err(|e| format!("could not publish emergency snapshot: {e}"))?;
            Ok(size)
        })();
        // A copy stopped mid-write must not leave staging (or its journal).
        let _ = std::fs::remove_file(&staged);
        let _ = std::fs::remove_file(staged.with_extension("partial-journal"));
        let size = published.map_err(AdminError::Permanent)?;
        // Keep the two newest snapshots; warn (never fail) on prune errors.
        let mut snaps: Vec<PathBuf> = read_bak_snapshots(home, PREFIX);
        snaps.sort();
        for old in snaps.iter().rev().skip(2) {
            if let Err(e) = std::fs::remove_file(old) {
                log::warn!("Could not prune emergency snapshot {}: {e}", old.display());
            }
        }
        Ok(PreflightBackup {
            path: Some(destination),
            bytes: size,
            message: None,
        })
    }

    // ── verify_file ──────────────────────────────────────────────────

    /// `{valid, message, size}` for the SQLite file at `path`: existence +
    /// minimum size, header magic, then `integrity_check` — or the cheap
    /// header+schema probe above `max_bytes` (`0` disables the cap).
    // PARITY: _backup.py verify_sqlite_integrity @ a6d60ed.
    pub fn verify_file(path: &Path, max_bytes: u64) -> FileVerdict {
        let done = |message: String, valid: Option<bool>, size: Option<u64>| FileVerdict {
            valid,
            message,
            size,
        };
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return done(format!("not found: {}", path.display()), Some(false), None);
            }
            Err(e) => {
                return done(format!("cannot stat: {e}"), Some(false), None);
            }
        };
        let size = meta.len();
        let wal_may_serve = wal_sidecar_nonempty(path);
        if size < 100 {
            // SQLite minimum viable size (header + 1 page).
            if !wal_may_serve {
                return done(
                    format!("too small ({size} bytes) to be a valid SQLite database"),
                    Some(false),
                    Some(size),
                );
            }
            // A short main file may still serve pages through its WAL.
            return Self::verify_via_wal(path, size, &format!("main file only {size} bytes"));
        }
        match read_header_magic(path) {
            HeaderMagic::Ok => {}
            HeaderMagic::Unreadable => {
                return Self::verify_via_wal(path, size, "cannot read header");
            }
            HeaderMagic::Bad(hex) => {
                if !wal_may_serve {
                    return done(
                        format!("missing SQLite header magic (got {hex:?})"),
                        Some(false),
                        Some(size),
                    );
                }
                return Self::verify_via_wal(
                    path,
                    size,
                    &format!("main header damaged (got {hex:?})"),
                );
            }
        }
        if max_bytes > 0 && size > max_bytes {
            return Self::schema_probe(path, size, "");
        }
        Self::integrity_probe(path, size, "")
    }

    fn verify_via_wal(path: &Path, size: u64, note: &str) -> FileVerdict {
        // A stale or torn WAL opens as an EMPTY database whose integrity
        // check passes; only pages SQLite can see prove the WAL serves.
        let geometry: Result<(i64, i64), RusqliteError> = (|| {
            let conn = open_ro(path, 1000)?;
            let page_count: i64 =
                conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
            Ok((page_count, page_size))
        })();
        match geometry {
            Err(e) => FileVerdict {
                valid: verdict_for_error(&e),
                message: format!("{note}, read through its WAL; page probe failed: {e}"),
                size: Some(size),
            },
            Ok((0, _)) => FileVerdict {
                valid: Some(false),
                message: format!(
                    "{raw}; its -wal holds no page SQLite can read",
                    raw = raw_verdict_for(path, size)
                ),
                size: Some(size),
            },
            Ok((pages, psize)) => {
                let scanned = size.max((pages.max(0) as u64).saturating_mul(psize.max(0) as u64));
                Self::integrity_probe(path, scanned, &format!("{note}, read through its WAL; "))
            }
        }
    }

    fn schema_probe(path: &Path, size: u64, note: &str) -> FileVerdict {
        let probe: Result<(), RusqliteError> = (|| {
            let conn = open_ro(path, 1000)?;
            conn.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0))?;
            conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                r.get::<_, i64>(0)
            })?;
            Ok(())
        })();
        match probe {
            Ok(()) => FileVerdict {
                valid: Some(true),
                message: format!(
                    "{note}size {size:,} bytes exceeds cap; skipped PRAGMA integrity_check (header + schema probe passed)"
                ),
                size: Some(size),
            },
            Err(e) => FileVerdict {
                valid: verdict_for_error(&e),
                message: format!("{note}schema probe failed: {e}"),
                size: Some(size),
            },
        }
    }

    fn integrity_probe(path: &Path, _scanned: u64, note: &str) -> FileVerdict {
        let size = std::fs::metadata(path).map(|m| m.len());
        let conn = match open_ro(path, 1000) {
            Ok(conn) => conn,
            Err(e) => {
                return FileVerdict {
                    valid: verdict_for_error(&e),
                    message: format!("{note}cannot open database: {e}"),
                    size,
                };
            }
        };
        let rows: Result<Vec<String>, RusqliteError> = (|| {
            let mut stmt = conn.prepare("PRAGMA integrity_check")?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })();
        match rows {
            Err(e) => FileVerdict {
                valid: verdict_for_error(&e),
                message: format!("{note}integrity check error: {e}"),
                size,
            },
            Ok(rows) if rows.iter().any(|r| r.to_lowercase() != "ok") => FileVerdict {
                valid: Some(false),
                message: format!(
                    "{note}integrity check failed: {}",
                    rows.iter().take(5).cloned().collect::<Vec<_>>().join("; ")
                ),
                size,
            },
            Ok(_) => FileVerdict {
                valid: Some(true),
                message: format!("{note}integrity check passed"),
                size,
            },
        }
    }

    // ── restore_from ─────────────────────────────────────────────────

    /// Restore the snapshot pages into the bound file, staging the
    /// destination's runtime-epoch floor into a copy first so a crash window
    /// can never reuse an older worker epoch. Never modifies the snapshot.
    /// `Ok(false)` (file untouched) when the snapshot fails the integrity
    /// policy or the destination epoch cannot be proven.
    // PARITY: _backup.py BackupAdmin.restore_from @ a6d60ed minus the
    // gateway maintenance reservation (see module docs).
    pub fn restore_from(&self, snapshot: &Path) -> Result<bool, AdminError> {
        self.require_writable("restore_from")?;
        let src = snapshot;
        let dst = &self.db_path;
        let check = Self::verify_file(src, DEFAULT_INTEGRITY_CHECK_MAX_BYTES);
        if check.valid != Some(true) {
            log::error!(
                "Refusing SQLite restore from {}: {}",
                src.display(),
                check.message
            );
            return Ok(false);
        }
        let floor = match Self::read_epoch(dst) {
            Ok(epoch) => epoch,
            Err(e) => {
                log::error!("{e}");
                return Ok(false);
            }
        };
        let published;
        let stage_dir;
        if is_state_db_name(dst) && floor > Self::read_epoch(src).unwrap_or(0) {
            stage_dir = staged_restore_dir(dst)?;
            let prepared = stage_dir.join("state.db");
            if !vacuum_into(src, &prepared) {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return Err(AdminError::Permanent(
                    "Unable to stage a restore with a safe runtime epoch".to_string(),
                ));
            }
            stamp_epoch_floor(&prepared, floor)?;
            // Carry the snapshot's file mode onto the staged image.
            #[cfg(unix)]
            if let Ok(md) = std::fs::metadata(src) {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = std::fs::metadata(&prepared)
                    .map(|m| m.permissions())
                    .unwrap_or_else(|_| md.permissions());
                perms.set_mode(md.permissions().mode());
                let _ = std::fs::set_permissions(&prepared, perms);
            }
            published = prepared;
        } else {
            // Borrowed staging not needed; publish straight from `src`
            // (never written to below).
            published = src.to_path_buf();
            stage_dir = PathBuf::new();
        }
        let done = publish_snapshot(&published, dst, src);
        if !stage_dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&stage_dir);
        }
        Ok(done)
    }

    /// The file's `runtime_epoch` on a `mode=ro` connection, `0` when the
    /// file or the row is absent; an unreadable epoch is `Err` pointing at
    /// transcript salvage.
    // PARITY: _backup.py BackupAdmin.restore_epoch_floor @ a6d60ed.
    pub fn restore_epoch_floor(&self) -> Result<i64, AdminError> {
        Self::read_epoch(&self.db_path)
    }

    fn read_epoch(path: &Path) -> Result<i64, AdminError> {
        if !path.exists() {
            return Ok(0);
        }
        let conn = open_ro(path, 1000).map_err(|e| {
            AdminError::Permanent(format!(
                "Cannot read the canonical runtime epoch at {}; refusing in-place restore. Use transcript salvage into a separate output.",
                path.display()
            ))
        })?;
        // Map ANY error below to the salvage-pointing refusal: the floor is
        // unprovable on a file SQLite cannot read.
        let has_table: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE name='runtime_epoch'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(|_| {
                AdminError::Permanent(format!(
                    "Cannot read the canonical runtime epoch at {}; refusing in-place restore. Use transcript salvage into a separate output.",
                    path.display()
                ))
            })?
            .unwrap_or(false);
        if !has_table {
            return Ok(0);
        }
        conn.query_row(
            "SELECT epoch FROM runtime_epoch WHERE singleton=1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(|_| {
            AdminError::Permanent(format!(
                "Cannot read the canonical runtime epoch at {}; refusing in-place restore. Use transcript salvage into a separate output.",
                path.display()
            ))
        })
        .map(|v| v.unwrap_or(0))
    }

    // ── session_row_counts ───────────────────────────────────────────

    /// `(sessions, messages)` stored in the file. `None` means "unknown": a
    /// missing file, a database that is not a session store, or one that
    /// cannot be read. Never read `None` as "zero rows".
    // PARITY: _backup.py BackupAdmin.session_row_counts @ a6d60ed.
    pub fn session_row_counts(&self) -> Option<(i64, i64)> {
        let path = &self.db_path;
        if !path.is_file() {
            return None;
        }
        let conn = open_ro(path, 1000).ok()?;
        let sessions: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .ok()?;
        let messages: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .ok()?;
        Some((sessions, messages))
    }

    // ── runtime-ledger probes ────────────────────────────────────────

    /// Whether the file at `path` holds any runtime ledger row; `false`
    /// when missing or unreadable (nothing an older release would trip on).
    // PARITY: _backup.py BackupAdmin.has_runtime_ledger_rows @ a6d60ed.
    pub fn has_runtime_ledger_rows(path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        let Ok(conn) = open_ro(path, 5000) else {
            return false;
        };
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_admissions) OR EXISTS(SELECT 1 FROM worker_executions)",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    }

    /// Whether the file at `path` holds a `session_admissions` table, read
    /// on one `mode=ro` connection; an unreadable file raises the store error.
    // PARITY: _backup.py BackupAdmin.has_runtime_ledger_table @ a6d60ed.
    pub fn has_runtime_ledger_table(path: &Path) -> Result<bool, AdminError> {
        let conn = open_ro(path, 1000)
            .map_err(|e| AdminError::Permanent(format!("{e}")))?;
        conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE name='session_admissions'",
            [],
            |_| Ok(true),
        )
        .optional()
        .map(|v| v.unwrap_or(false))
        .map_err(|e| AdminError::Permanent(format!("{e}")))
    }

    // ── doctor: integrity_check ──────────────────────────────────────

    /// `"ok"`, `"absent"`, or the first `quick_check` complaint. Never raises.
    /// `deadline_s` bounds the scan coarsely (no SQLite progress abort is
    /// wired; see module docs): `Some(0)` answers incomplete at once.
    // PARITY: _doctor.py DoctorAdmin.integrity_check @ a6d60ed.
    pub fn integrity_check(&self, deadline_s: Option<f64>) -> String {
        let path = &self.db_path;
        if !path.exists() {
            return "absent".to_string();
        }
        if let Some(limit) = deadline_s {
            if limit <= 0.0 {
                return format!("check-incomplete: exceeded {}s", fmt_limit(limit));
            }
        }
        let started = SystemTime::now();
        let verdict = (|| -> String {
            let conn = match open_rw(path) {
                Ok(conn) => conn,
                Err(e) => return format!("check-failed: {e}"),
            };
            let mut stmt = match conn.prepare("PRAGMA quick_check(1)") {
                Ok(stmt) => stmt,
                Err(e) => return format!("check-failed: {e}"),
            };
            let mut rows = match stmt.query_map([], |r| r.get::<_, String>(0)) {
                Ok(rows) => rows,
                Err(e) => return format!("check-failed: {e}"),
            };
            match rows.next() {
                None => "check-failed: no result".to_string(),
                Some(Err(e)) => format!("check-failed: {e}"),
                Some(Ok(first)) => first,
            }
        })();
        if let Some(limit) = deadline_s {
            if started.elapsed().map(|d| d.as_secs_f64() > limit).unwrap_or(false) {
                return format!("check-incomplete: exceeded {}s", fmt_limit(limit));
            }
        }
        verdict
    }

    // ── doctor: journal_mode ─────────────────────────────────────────

    /// On-disk journal mode via one short-lived `PRAGMA journal_mode` read;
    /// `None` when undeterminable. Never raises.
    // PARITY: _doctor.py DoctorAdmin.journal_mode @ a6d60ed.
    pub fn journal_mode(&self) -> Option<String> {
        // Never create the file as a side effect of a read probe.
        if !self.db_path.is_file() {
            return None;
        }
        let conn = open_rw(&self.db_path).ok()?;
        conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .ok()
            .map(|m| m.to_lowercase())
    }

    // ── doctor: change_stamp ─────────────────────────────────────────

    /// Newest `st_mtime_ns` of the file and its `-wal`; `None` when neither
    /// can be stat'ed.
    // PARITY: _doctor.py DoctorAdmin.change_stamp @ a6d60ed.
    pub fn change_stamp(&self) -> Option<u64> {
        newest_mtime_ns(&[self.db_path.clone(), wal_sidecar(&self.db_path)])
    }

    // ── doctor: session_row_count ────────────────────────────────────

    /// `COUNT(*)` of every session row on one `mode=ro` connection; a failed
    /// read raises the store error carrying SQLite's message.
    // PARITY: _doctor.py DoctorAdmin.session_row_count @ a6d60ed.
    pub fn session_row_count(&self) -> Result<i64, AdminError> {
        let conn = open_ro(&self.db_path, 1000)
            .map_err(|e| AdminError::Permanent(format!("{e}")))?;
        conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))
            .map_err(|e| AdminError::Permanent(format!("{e}")))
    }

    // ── doctor: opens_cleanly ────────────────────────────────────────

    /// `None` when the file opens and passes the integrity, read, and
    /// rolled-back write probes; else the reason.
    // PARITY: _state/repair.py _db_opens_cleanly @ a6d60ed (quiet-store path;
    // no CJK retirement ladder: this crate never creates the retired index).
    pub fn opens_cleanly(&self) -> Option<String> {
        // Never create the file as a side effect of a read probe.
        if !self.db_path.is_file() {
            return Some(format!("not found: {}", self.db_path.display()));
        }
        let conn = match open_rw(&self.db_path) {
            Ok(conn) => conn,
            Err(e) => return Some(e.to_string()),
        };
        // The first statement that trips a malformed-schema parse.
        if let Err(e) = conn.query_row("PRAGMA journal_mode", [], |r| {
            r.get::<_, String>(0)
        }) {
            return Some(e.to_string());
        }
        let problems: Vec<String> = match (|| -> Result<Vec<String>, RusqliteError> {
            let mut stmt = conn.prepare("PRAGMA integrity_check")?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })() {
            Ok(rows) => rows
                .into_iter()
                .filter(|r| r.to_lowercase() != "ok")
                .take(3)
                .collect(),
            Err(e) => return Some(e.to_string()),
        };
        if !problems.is_empty() {
            return Some(problems.join("; "));
        }
        match conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| {
            r.get::<_, i64>(0)
        }) {
            Ok(_) => {}
            Err(e) if is_schema_not_built(&e.to_string()) => return None,
            Err(e) => return Some(e.to_string()),
        }
        // FTS5 read probe: MATCH '""' parses, scans zero rows, and exercises
        // the shadow tables. Absent FTS = not built yet = benign.
        for fts in ["messages_fts", "messages_fts_trigram"] {
            if !table_exists(&conn, fts) {
                continue;
            }
            let sql = format!("SELECT 1 FROM {fts} WHERE {fts} MATCH '\"\"' LIMIT 1");
            match conn.query_row(&sql, [], |r| r.get::<_, i64>(0)).optional() {
                Ok(_) => {}
                Err(e) => {
                    let msg = e.to_string();
                    if !is_fts_unavailable(&msg) {
                        return Some(format!("fts5 read probe failed on {fts}: {msg}"));
                    }
                }
            }
        }
        // FTS write probe: drive a row through the triggers, always rolled back.
        let probe = format!("_hermes_fts_health_probe_{}", nanos_now());
        let write: Result<(), RusqliteError> = (|| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute(
                "INSERT INTO sessions (id, source, started_at) VALUES (?, ?, ?)",
                rusqlite::params![probe, "_health_probe", unix_now()],
            )?;
            conn.execute(
                "INSERT INTO messages (session_id, role, content, timestamp) VALUES (?, ?, ?, ?)",
                rusqlite::params![probe, "user", "_fts_health_probe", unix_now()],
            )?;
            for fts in ["messages_fts", "messages_fts_trigram"] {
                if !table_exists(&conn, fts) {
                    continue;
                }
                let flush = format!("INSERT INTO {fts}({fts}) VALUES('flush')");
                if let Err(e) = conn.execute_batch(&flush) {
                    if !is_fts_unavailable(&e.to_string()) {
                        return Err(e);
                    }
                }
            }
            Ok(())
        })();
        let _ = conn.execute_batch("ROLLBACK");
        match write {
            Ok(()) => None,
            Err(e) => {
                if is_schema_not_built(&e.to_string()) {
                    None
                } else {
                    Some(format!("fts5 write probe failed: {e}"))
                }
            }
        }
    }

    // ── doctor: has_structural_damage ────────────────────────────────

    /// `true` when `integrity_check` names damage outside the FTS shadow
    /// tables. A check that raises corruption (a torn page under the walk)
    /// is structural too; cannot-open / locked stays `false`.
    // PARITY: _state/repair.py state_db_has_structural_damage @ a6d60ed.
    pub fn has_structural_damage(&self) -> bool {
        let conn = match open_ro(&self.db_path, 1000) {
            Ok(conn) => conn,
            Err(_) => return false,
        };
        let master: Vec<(i64, String)> = match (|| -> Result<Vec<(i64, String)>, RusqliteError> {
            let mut stmt =
                conn.prepare("SELECT rootpage, name FROM sqlite_master WHERE rootpage > 0")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })() {
            Ok(rows) => rows,
            Err(e) => return damage_on_raise(&e),
        };
        let lines: Vec<String> = match (|| -> Result<Vec<String>, RusqliteError> {
            let mut stmt = conn.prepare("PRAGMA integrity_check")?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })() {
            Ok(rows) => rows,
            Err(e) => return damage_on_raise(&e),
        };
        let name_by_rootpage: std::collections::HashMap<i64, &str> =
            master.iter().map(|(rp, n)| (*rp, n.as_str())).collect();
        for line in lines.iter().flat_map(|l| l.splitlines()) {
            if line.starts_with("Freelist") {
                return true;
            }
            if let Some(tree) = parse_tree_id(line) {
                if let Some(name) = name_by_rootpage.get(&tree) {
                    if !name.is_empty() && !is_fts_object(name) {
                        return true;
                    }
                }
            }
            if let Some(index) = parse_missing_index(line) {
                if !is_fts_object(&index) {
                    return true;
                }
            }
        }
        false
    }

    // ── doctor: write_health_reason ──────────────────────────────────

    /// FTS/write-health probe of a quiet store (`opens_cleanly`); the held
    /// branch needs the cross-process holder scan and is out of scope (the
    /// store this crate opens is single-process, so it probes in place).
    // PARITY: _doctor.py DoctorAdmin.write_health_reason @ a6d60ed, quiet path.
    pub fn write_health_reason(&self, _should_fix: bool) -> Option<String> {
        self.opens_cleanly()
    }

    // ── doctor: stats ────────────────────────────────────────────────

    /// Best-effort, strictly read-only stats snapshot; zeros when unreadable.
    // PARITY: _state/dbfile.py collect_state_db_stats @ a6d60ed (core counts).
    pub fn stats(&self) -> StateStats {
        let mut stats = StateStats::default();
        stats.file_bytes = std::fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let Ok(conn) = open_ro(&self.db_path, 1000) else {
            return stats;
        };
        stats.sessions = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap_or(0);
        stats.messages = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap_or(0);
        stats.page_count = conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .unwrap_or(0);
        stats.page_size = conn
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .unwrap_or(0);
        stats
    }
}

// ── connection helpers ────────────────────────────────────────────────────

fn open_ro(path: &Path, timeout_ms: u64) -> Result<Connection, RusqliteError> {
    let uri = format!("file:{}?mode=ro", path.display());
    let conn = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    conn.busy_timeout(Duration::from_millis(timeout_ms))?;
    Ok(conn)
}

fn open_rw(path: &Path) -> Result<Connection, RusqliteError> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(0))?;
    Ok(conn)
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE name=?",
        rusqlite::params![name],
        |_| Ok(true),
    )
    .optional()
    .map(|v| v.unwrap_or(false))
    .unwrap_or(false)
}

/// Quote a path for `VACUUM INTO '<path>'`.
fn escape_literal(s: &str) -> String {
    s.replace('\'', "''")
}

fn dst_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Copy `src` into `dst` as one complete image; `false` (no `dst` left
/// behind) on any failure.
fn vacuum_into(src: &Path, dst: &Path) -> bool {
    if let Some(parent) = dst.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let _ = std::fs::remove_file(dst);
    let conn = match Connection::open(src) {
        Ok(conn) => conn,
        Err(_) => return false,
    };
    let _ = conn.busy_timeout(Duration::from_millis(0));
    let sql = format!("VACUUM INTO '{}'", escape_literal(&dst_string(dst)));
    if conn.execute_batch(&sql).is_err() {
        let _ = std::fs::remove_file(dst);
        return false;
    }
    true
}

// ── emergency snapshots ───────────────────────────────────────────────────

fn emergency_stamp() -> String {
    let now = chrono::Utc::now();
    format!(
        "{}-{:06}Z-{}",
        now.format("%Y-%m-%dT%H-%M-%S"),
        now.timestamp_subsec_micros(),
        std::process::id()
    )
}

/// Staging older than a live pre-flight removed: over two hours old.
fn reclaim_abandoned_staging(home: &Path, prefix: &str) {
    let horizon = SystemTime::now()
        .checked_sub(Duration::from_secs(2 * 3600))
        .unwrap_or(UNIX_EPOCH);
    let Ok(entries) = std::fs::read_dir(home) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(prefix) || !name.contains(".partial") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t < horizon)
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn read_bak_snapshots(home: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy().starts_with(prefix)
                    && p.extension().and_then(|x| x.to_str()) == Some("bak")
            })
        })
        .collect()
}

// ── restore publication ───────────────────────────────────────────────────

fn is_state_db_name(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "state.db")
}

fn staged_restore_dir(dst: &Path) -> Result<PathBuf, AdminError> {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let dir = parent.join(format!(
        ".restore-epoch-{}-{}",
        std::process::id(),
        nanos_now()
    ));
    std::fs::create_dir_all(&dir)
        .map_err(|e| AdminError::Permanent(format!("cannot stage restore: {e}")))?;
    Ok(dir)
}

fn stamp_epoch_floor(prepared: &Path, floor: i64) -> Result<(), AdminError> {
    let conn =
        Connection::open(prepared).map_err(|e| AdminError::Permanent(format!("{e}")))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS runtime_epoch (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            epoch INTEGER NOT NULL CHECK (epoch > 0), instance_id TEXT NOT NULL)",
    )
    .map_err(|e| AdminError::Permanent(format!("{e}")))?;
    conn.execute(
        "INSERT INTO runtime_epoch VALUES(1, ?, 'offline-restore')
            ON CONFLICT(singleton) DO UPDATE SET epoch=excluded.epoch,
            instance_id=excluded.instance_id",
        rusqlite::params![floor],
    )
    .map_err(|e| AdminError::Permanent(format!("{e}")))?;
    Ok(())
}

/// Write the prepared image into the live file: checkpoint first so no deep
/// WAL shadows the restored pages, then copy in place (same inode), then
/// carry the snapshot's file mode over.
fn publish_snapshot(published: &Path, dst: &Path, src: &Path) -> bool {
    if let Ok(conn) = Connection::open(dst) {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    }
    let _ = std::fs::remove_file(wal_sidecar(dst));
    let _ = std::fs::remove_file(shm_sidecar(dst));
    if std::fs::copy(published, dst).is_err() {
        return false;
    }
    #[cfg(unix)]
    if let Ok(src_md) = std::fs::metadata(src) {
        use std::os::unix::fs::PermissionsExt;
        let mode = src_md.permissions().mode();
        if let Ok(dst_md) = std::fs::metadata(dst) {
            let mut perms = dst_md.permissions();
            perms.set_mode(mode);
            let _ = std::fs::set_permissions(dst, perms);
        }
    }
    true
}

// ── header / sidecar probes ───────────────────────────────────────────────

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

enum HeaderMagic {
    Ok,
    Unreadable,
    Bad(String),
}

fn read_header_magic(path: &Path) -> HeaderMagic {
    use std::io::Read;
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return HeaderMagic::Unreadable,
    };
    let mut head = [0u8; 16];
    match file.read_exact(&mut head) {
        Ok(()) => {}
        Err(_) => return HeaderMagic::Unreadable,
    }
    if &head == SQLITE_HEADER {
        HeaderMagic::Ok
    } else {
        HeaderMagic::Bad(hex16(&head))
    }
}

fn hex16(head: &[u8; 16]) -> String {
    head.iter().map(|b| format!("{b:02x}")).collect()
}

fn wal_sidecar(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}-wal", path.display()))
}

fn shm_sidecar(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}-shm", path.display()))
}

fn wal_sidecar_nonempty(path: &Path) -> bool {
    match std::fs::metadata(wal_sidecar(path)) {
        Ok(m) => m.len() > 0,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        // Cannot stat the sidecar: not proof it is empty; let SQLite decide.
        Err(_) => true,
    }
}

fn raw_verdict_for(path: &Path, size: u64) -> String {
    if size < 100 {
        return format!("too small ({size} bytes) to be a valid SQLite database");
    }
    match read_header_magic(path) {
        HeaderMagic::Bad(hex) => format!("missing SQLite header magic (got {hex:?})"),
        _ => "unreadable header".to_string(),
    }
}

fn probe_verdict(code: ErrorCode) -> Option<bool> {
    match code {
        ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt => Some(false),
        _ => None,
    }
}

fn damage_on_raise(err: &RusqliteError) -> bool {
    match err {
        RusqliteError::SqliteFailure(e, _) => matches!(
            e.code,
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
        ),
        _ => false,
    }
}

fn sqlite_code(err: &RusqliteError) -> Option<ErrorCode> {
    match err {
        RusqliteError::SqliteFailure(e, _) => Some(e.code),
        _ => None,
    }
}

// ── text helpers ──────────────────────────────────────────────────────────

/// `no such table/column`: FTS5 / core tables not created yet (brand new
/// file mid-init).
fn is_schema_not_built(msg: &str) -> bool {
    let lower = msg.to_lowercase();
    lower.contains("no such table") || lower.contains("no such column")
}

/// Builds without fts5/trigram report "no such module/tokenizer"; that is a
/// missing build, not corruption.
fn is_fts_unavailable(msg: &str) -> bool {
    crate::schema::is_fts5_unavailable_error(msg) || is_schema_not_built(msg)
}

/// Hermes-owned FTS5 objects: the virtual tables and their shadow b-trees.
fn is_fts_object(name: &str) -> bool {
    const SUFFIXES: [&str; 7] = [
        "_data",
        "_idx",
        "_content",
        "_docsize",
        "_config",
        "_segdir",
        "_segments",
    ];
    for base in ["messages_fts", "messages_fts_trigram", "messages_fts_cjk"] {
        if name == base {
            return true;
        }
        if let Some(rest) = name.strip_prefix(base) {
            if SUFFIXES.contains(&rest) {
                return true;
            }
        }
    }
    false
}

fn parse_tree_id(line: &str) -> Option<i64> {
    // `\bTree (\d+)\b`
    let mut search = line;
    while let Some(idx) = search.find("Tree ") {
        let rest = &search[idx + 5..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            if let Ok(id) = digits.parse() {
                return Some(id);
            }
        }
        search = rest;
    }
    None
}

fn parse_missing_index(line: &str) -> Option<String> {
    // `missing from index (\S+)`
    const NEEDLE: &str = "missing from index ";
    let idx = line.find(NEEDLE)?;
    let token: String = line[idx + NEEDLE.len()..]
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect();
    if token.is_empty() {
        None
    } else {
        Some(token.trim_matches(|c| c == ',' || c == ';' || c == ':').to_string())
    }
}

fn newest_mtime_ns(paths: &[PathBuf]) -> Option<u64> {
    paths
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

fn nanos_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn fmt_limit(limit: f64) -> String {
    if limit.fract() == 0.0 && limit.abs() < 1e15 {
        let whole = limit as i64;
        format!("{whole}")
    } else {
        format!("{limit:g}")
    }
}

// Truthful verdict from the typed SQLite error: only the accusing codes
// (`NOTADB`/`CORRUPT`) report bad bytes; anything else proves nothing.
fn verdict_for_error(err: &RusqliteError) -> Option<bool> {
    match sqlite_code(err) {
        Some(code) => probe_verdict(code),
        None => None,
    }
}
