//! Per-job durable KV notepad (cursors, watermarks) carried across cron
//! wake-ups, stored in a profile-local SQLite DB next to the executions
//! ledger.
//!
//! PARITY: `cron/notepad.py` @ a6d60ed and `tests/cron/test_notepad.py`.
//! The caps are a documented contract: 16 KB UTF-8 per value, 128 characters
//! per key, 64 KB key+value per job. An oversized write raises before touching
//! the store — the notepad is injected into every prompt, so a partial write
//! would be prompt-injected on the next run.
//!
//! Path resolution happens at transaction time: each `Notepad` handle owns
//! its DB path, so a multiplexed tick cannot write a secondary profile's rows
//! into the launch profile's DB (upstream's `NOTEPAD_FILE` override is the
//! test-time equivalent of [`Notepad::new`]).
//!
//! Divergence: the upstream CLI handler (`hermes cron notepad <job> set/get/
//! delete/list`) lives in the CLI lane; this module owns the store and the
//! prompt section the scheduler injects.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use chrono::SecondsFormat;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// `MAX_VALUE_BYTES` — 16 KB UTF-8 per value (`cron/notepad.py:26`).
pub const MAX_VALUE_BYTES: usize = 16 * 1024;
/// `MAX_KEY_CHARS` — Python `len()` counts characters, not bytes (`:27`).
pub const MAX_KEY_CHARS: usize = 128;
/// `MAX_JOB_TOTAL_BYTES` — 64 KB of key+value bytes per job (`:28`).
pub const MAX_JOB_TOTAL_BYTES: usize = 64 * 1024;

// Upstream's module-level `threading.RLock`: one writer at a time across all
// handles in this process, with SQLite busy timeout covering other processes.
static DB_LOCK: Mutex<()> = Mutex::new(());

/// One persisted notepad entry (`cron_notepad` row).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub job_id: String,
    pub key: String,
    pub value: String,
    pub updated_at: String,
}

/// A profile's notepad store. Each instance points at one `notepad.db`.
pub struct Notepad {
    path: PathBuf,
    max_job_total_bytes: usize,
}

impl Notepad {
    /// Upstream `NOTEPAD_FILE` override: open an explicit DB path.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_job_total_bytes: MAX_JOB_TOTAL_BYTES,
        }
    }

    /// `get_hermes_home().resolve() / "cron" / "notepad.db"` at call time.
    pub fn for_home(home: &Path) -> Self {
        Self::new(notepad_file(home))
    }

    /// Resolve the current profile's home (`HERMES_HOME`, else
    /// `HOME/.hermes`) on every call, never at import time.
    pub fn for_current_home() -> Self {
        let home = std::env::var_os("HERMES_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(|home| PathBuf::from(home).join(".hermes"))
            })
            .unwrap_or_else(|| PathBuf::from(".hermes"));
        Self::for_home(&home)
    }

    /// The cap knob, for parity tests that shrink it like upstream monkeypatch.
    pub fn with_max_job_total_bytes(mut self, bytes: usize) -> Self {
        self.max_job_total_bytes = bytes;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connect(&self) -> Result<Connection, String> {
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let conn = Connection::open(&self.path).map_err(|err| err.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|err| err.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|err| err.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS cron_notepad (
                 job_id TEXT NOT NULL,
                 key TEXT NOT NULL,
                 value TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 PRIMARY KEY (job_id, key)
             )",
        )
        .map_err(|err| err.to_string())?;
        Ok(conn)
    }

    fn with_conn<T>(
        &self,
        immediate: bool,
        body: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let _guard = DB_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let conn = self.connect()?;
        conn.execute_batch(if immediate {
            "BEGIN IMMEDIATE"
        } else {
            "BEGIN"
        })
        .map_err(|err| err.to_string())?;
        let result = body(&conn);
        if result.is_ok() {
            conn.execute_batch("COMMIT")
                .map_err(|err| err.to_string())?;
        } else {
            let _ = conn.execute_batch("ROLLBACK");
        }
        conn.close().map_err(|(_, err)| err.to_string())?;
        result
    }

    /// `set_note`: upsert one key, refusing writes past either cap.
    pub fn set_note(&self, job_id: &str, key: &str, value: &str) -> Result<Note, String> {
        validate(job_id, key, value)?;
        let now = chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false);
        self.with_conn(true, |conn| {
            // SQLite LENGTH(CAST(... AS BLOB)) counts UTF-8 bytes, matching
            // Python's `len(value.encode("utf-8"))` in the cap check.
            let other_bytes: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(LENGTH(CAST(key AS BLOB)) \
                     + LENGTH(CAST(value AS BLOB))), 0) \
                     FROM cron_notepad WHERE job_id=?1 AND key<>?2",
                    params![job_id, key],
                    |row| row.get(0),
                )
                .map_err(|err| err.to_string())?;
            let entry_bytes = key.len() + value.len();
            if other_bytes.max(0) as usize + entry_bytes > self.max_job_total_bytes {
                return Err(format!(
                    "notepad full: job '{job_id}' would exceed \
                     {} bytes total; delete unused keys first",
                    self.max_job_total_bytes
                ));
            }
            conn.execute(
                "INSERT INTO cron_notepad (job_id, key, value, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(job_id, key) \
                 DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
                params![job_id, key, value, now],
            )
            .map_err(|err| err.to_string())?;
            Ok(Note {
                job_id: job_id.to_owned(),
                key: key.to_owned(),
                value: value.to_owned(),
                updated_at: now.clone(),
            })
        })
    }

    /// `get_note`: `None` for a missing key, like SQL `OptionalExtension`.
    pub fn get_note(&self, job_id: &str, key: &str) -> Result<Option<String>, String> {
        self.with_conn(false, |conn| {
            conn.query_row(
                "SELECT value FROM cron_notepad WHERE job_id=?1 AND key=?2",
                params![job_id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| err.to_string())
        })
    }

    /// `delete_note`: true when a row was actually removed.
    pub fn delete_note(&self, job_id: &str, key: &str) -> Result<bool, String> {
        self.with_conn(true, |conn| {
            let deleted = conn
                .execute(
                    "DELETE FROM cron_notepad WHERE job_id=?1 AND key=?2",
                    params![job_id, key],
                )
                .map_err(|err| err.to_string())?;
            Ok(deleted > 0)
        })
    }

    /// `list_notes`: every entry for one job, sorted by key.
    pub fn list_notes(&self, job_id: &str) -> Result<Vec<Note>, String> {
        self.with_conn(false, |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT job_id, key, value, updated_at FROM cron_notepad \
                     WHERE job_id=?1 ORDER BY key",
                )
                .map_err(|err| err.to_string())?;
            let rows = stmt
                .query_map(params![job_id], |row| {
                    Ok(Note {
                        job_id: row.get(0)?,
                        key: row.get(1)?,
                        value: row.get(2)?,
                        updated_at: row.get(3)?,
                    })
                })
                .map_err(|err| err.to_string())?;
            let mut notes = Vec::new();
            for row in rows {
                notes.push(row.map_err(|err| err.to_string())?);
            }
            Ok(notes)
        })
    }

    /// `clear_notepad`: delete all of a job's keys. A job that never used the
    /// notepad leaves no DB file behind (`remove_job` calls this blindly).
    pub fn clear_notepad(&self, job_id: &str) -> Result<usize, String> {
        if !self.path.exists() {
            return Ok(0);
        }
        self.with_conn(true, |conn| {
            conn.execute("DELETE FROM cron_notepad WHERE job_id=?1", params![job_id])
                .map_err(|err| err.to_string())
        })
    }

    /// `render_notepad_section`: empty notepads produce an empty string so
    /// jobs that never use the feature get a byte-identical prompt. Any read
    /// failure fails open to the same empty section.
    pub fn render_notepad_section(&self, job_id: &str) -> String {
        let notes = match self.list_notes(job_id) {
            Ok(notes) if !notes.is_empty() => notes,
            _ => return String::new(),
        };
        let body = notes
            .iter()
            .map(|note| format!("- {}: {}", note.key, note.value))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            concat!(
                "## Job notepad (persistent across runs)\n",
                "This durable scratchpad survives between scheduled runs of this job. Update it via the CLI, e.g.:\n",
                "`hermes cron notepad {job_id} set <key> <value>` (also: get/delete/list; ",
                "`hermes cron notepad {job_id} delete <key>` removes an entry).\n\n",
                "{body}\n\n",
            ),
            job_id = job_id,
            body = body
        )
    }
}

/// The DB path under one Hermes home (`cron/notepad.db`).
pub fn notepad_file(home: &Path) -> PathBuf {
    home.join("cron").join("notepad.db")
}

fn validate(job_id: &str, key: &str, value: &str) -> Result<(), String> {
    if job_id.is_empty() {
        return Err("job_id must be non-empty".to_owned());
    }
    if key.is_empty() {
        return Err("key must be non-empty".to_owned());
    }
    if key.chars().count() > MAX_KEY_CHARS {
        return Err(format!("key too long (max {MAX_KEY_CHARS} characters)"));
    }
    if value.len() > MAX_VALUE_BYTES {
        return Err(format!(
            "value too large (max {MAX_VALUE_BYTES} bytes per key)"
        ));
    }
    Ok(())
}

// Module-level conveniences: production callers use the current profile's
// store; the handle methods above are the injection point for tests and for
// multiplexed ticks that bind a specific profile's home.

/// Upsert one key in the current profile's notepad.
pub fn set_note(job_id: &str, key: &str, value: &str) -> Result<Note, String> {
    Notepad::for_current_home().set_note(job_id, key, value)
}

/// Read one key from the current profile's notepad.
pub fn get_note(job_id: &str, key: &str) -> Result<Option<String>, String> {
    Notepad::for_current_home().get_note(job_id, key)
}

/// Delete one key from the current profile's notepad.
pub fn delete_note(job_id: &str, key: &str) -> Result<bool, String> {
    Notepad::for_current_home().delete_note(job_id, key)
}

/// List one job's notes in the current profile's notepad.
pub fn list_notes(job_id: &str) -> Result<Vec<Note>, String> {
    Notepad::for_current_home().list_notes(job_id)
}

/// Clear one job's notes in the current profile's notepad.
pub fn clear_notepad(job_id: &str) -> Result<usize, String> {
    Notepad::for_current_home().clear_notepad(job_id)
}

/// Render the prompt section for one job in the current profile's notepad.
pub fn render_notepad_section(job_id: &str) -> String {
    Notepad::for_current_home().render_notepad_section(job_id)
}
