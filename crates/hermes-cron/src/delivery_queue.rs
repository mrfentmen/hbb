//! Durable at-most-once handoff of a finished cron send to a live gateway.
//!
//! PARITY: `cron/delivery_queue.py` @ a6d60ed (whole module) and
//! `tests/cron/test_delivery_queue.py` /
//! `tests/cron/test_delivery_queue_retention_race.py`.
//!
//! A restart-safe cron worker runs outside the gateway and cannot own the
//! relay/E2EE adapters. It persists the send here; a gateway claims each row
//! once. A claim whose owner dies is fenced `unknown` and never replayed —
//! losing a send is safer than sending it twice. Terminal payloads are
//! redacted and bounded; a tombstone keeps the execution id idempotent after
//! retention removes the verbose row.
//!
//! Divergence: process liveness uses the host `(pid, start time)` fingerprint
//! directly (`/proc` on Linux, `ps -o lstart=` on other Unix); Windows has no
//! implementation here (CI covers macOS/Linux). Outcome write-back applies
//! the ledger row and the jobs.json job record, folding
//! `cron/delivery_outcome.py` into this module because that module has no
//! separate Rust port yet.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use hermes_logging::redact_sensitive_text;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

/// Terminal dispositions of a queued send (`_TERMINAL`).
pub const TERMINAL: [&str; 4] = ["delivered", "failed", "unknown", "suppressed"];
/// `MAX_TERMINAL_DELIVERIES` — bounded verbose terminal rows.
pub const MAX_TERMINAL_DELIVERIES: usize = 1000;
/// `DEFAULT_DELIVERY_WAIT_TIMEOUT_SECONDS`.
pub const DEFAULT_DELIVERY_WAIT_TIMEOUT_SECONDS: f64 = 300.0;

/// One row of `cron/deliveries.db`. `job` is populated by [`DeliveryQueue::claim_next`].
#[derive(Debug, Clone)]
pub struct Delivery {
    pub execution_id: String,
    pub job_json: String,
    pub content: String,
    pub for_failure: bool,
    pub status: String,
    pub owner_process_id: Option<String>,
    pub owner_pid: Option<i64>,
    pub owner_started_at: Option<i64>,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub error: Option<String>,
    /// Parsed `job_json`, only set on a claimed row.
    pub job: Option<Value>,
}

impl Delivery {
    /// Parse the persisted job (upstream `json.loads(result.pop("job_json"))`).
    pub fn job(&self) -> Result<Value, String> {
        serde_json::from_str(&self.job_json).map_err(|err| err.to_string())
    }

    fn tombstone(execution_id: &str, status: &str, finished_at: Option<String>) -> Self {
        Self {
            execution_id: execution_id.to_owned(),
            job_json: "{}".to_owned(),
            content: String::new(),
            for_failure: false,
            status: status.to_owned(),
            owner_process_id: None,
            owner_pid: None,
            owner_started_at: None,
            created_at: finished_at.clone().unwrap_or_default(),
            finished_at,
            error: None,
            job: None,
        }
    }
}

type Clock = Arc<dyn Fn() -> String + Send + Sync>;
type Liveness = Arc<dyn Fn(i32, Option<i64>) -> bool + Send + Sync>;
type SendFn = dyn Fn(&Value, &str, bool) -> Result<(), String>;
type DeliveringRow = (String, String, Option<String>, Option<i64>, Option<i64>);

/// The profile-local delivery queue. One instance owns one `deliveries.db`.
pub struct DeliveryQueue {
    path: PathBuf,
    process_id: String,
    max_terminal_deliveries: usize,
    busy_timeout_ms: u64,
    now: Clock,
    owner_is_live: Liveness,
    db_lock: Mutex<()>,
    active: Mutex<HashSet<String>>,
}

impl DeliveryQueue {
    /// Open a queue at an explicit path (upstream `DELIVERY_DB` test override).
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            process_id: uuid_hex(),
            max_terminal_deliveries: MAX_TERMINAL_DELIVERIES,
            busy_timeout_ms: 5000,
            now: Arc::new(|| Local::now().to_rfc3339()) as Clock,
            owner_is_live: Arc::new(owner_is_live) as Liveness,
            db_lock: Mutex::new(()),
            active: Mutex::new(HashSet::new()),
        }
    }

    /// The queue of `home`, or the active profile's home when `None`
    /// (`queue_path` at `:77-83`).
    pub fn for_home(home: Option<&Path>) -> Self {
        Self::new(queue_path(home))
    }

    pub fn with_process_id(mut self, process_id: &str) -> Self {
        self.process_id = process_id.to_owned();
        self
    }

    pub fn with_clock(mut self, now: Clock) -> Self {
        self.now = now;
        self
    }

    pub fn with_liveness(mut self, owner_is_live: Liveness) -> Self {
        self.owner_is_live = owner_is_live;
        self
    }

    pub fn with_max_terminal_deliveries(mut self, keep: usize) -> Self {
        self.max_terminal_deliveries = keep;
        self
    }

    pub fn with_busy_timeout_ms(mut self, millis: u64) -> Self {
        self.busy_timeout_ms = millis;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.active.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn connect(&self) -> Result<Connection, String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let conn = Connection::open(&self.path).map_err(|err| err.to_string())?;
        conn.busy_timeout(Duration::from_millis(self.busy_timeout_ms))
            .map_err(|err| err.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|err| err.to_string())?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(|err| err.to_string())?;
        initialize_schema(&conn)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }
        Ok(conn)
    }

    fn with_conn<T>(
        &self,
        immediate: bool,
        body: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let _guard = self.db_lock.lock().unwrap_or_else(|err| err.into_inner());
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

    /// Persist one idempotent request before the worker waits (`:165-203`).
    pub fn enqueue(
        &self,
        execution_id: &str,
        job: &Value,
        content: &str,
        for_failure: bool,
    ) -> Result<Delivery, String> {
        let execution_id = execution_id.to_owned();
        let job_json = canonical_json(job);
        let content = content.to_owned();
        self.with_conn(true, |conn| {
            let tombstone: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT terminal_status, finished_at FROM delivery_tombstones WHERE execution_id=?1",
                    [&execution_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            if let Some((status, finished_at)) = tombstone {
                return Ok(Delivery::tombstone(&execution_id, &status, finished_at));
            }
            conn.execute(
                "INSERT OR IGNORE INTO deliveries
                 (execution_id, job_json, content, for_failure, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', ?5)",
                params![
                    execution_id,
                    job_json,
                    content,
                    i32::from(for_failure),
                    (self.now)(),
                ],
            )
            .map_err(|err| err.to_string())?;
            find_row(conn, &execution_id)?.ok_or_else(|| "enqueued row vanished".to_owned())
        })
    }

    /// Delivery row or idempotency tombstone (`get_status`, `:206-225`).
    pub fn get_status(&self, execution_id: &str) -> Result<Option<Delivery>, String> {
        self.with_conn(false, |conn| {
            if let Some(row) = find_row(conn, execution_id)? {
                return Ok(Some(row));
            }
            let tombstone: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT terminal_status, finished_at FROM delivery_tombstones WHERE execution_id=?1",
                    [execution_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            Ok(tombstone.map(|(status, finished_at)| {
                Delivery::tombstone(execution_id, &status, finished_at)
            }))
        })
    }

    /// Atomically claim the oldest pending send (`claim_next`, `:228-254`).
    pub fn claim_next(&self) -> Result<Option<Delivery>, String> {
        self.with_conn(true, |conn| {
            let claimed: Option<String> = conn
                .query_row(
                    "SELECT execution_id FROM deliveries WHERE status='pending'
                     ORDER BY julianday(created_at), created_at, execution_id LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            let Some(execution_id) = claimed else {
                return Ok(None);
            };
            let changed = conn
                .execute(
                    "UPDATE deliveries SET status='delivering', owner_process_id=?1,
                     owner_pid=?2, owner_started_at=?3
                     WHERE execution_id=?4 AND status='pending'",
                    params![
                        self.process_id,
                        process::id() as i64,
                        process_start_time(process::id() as i32),
                        execution_id,
                    ],
                )
                .map_err(|err| err.to_string())?;
            if changed != 1 {
                return Ok(None);
            }
            let mut delivery =
                find_row(conn, &execution_id)?.ok_or_else(|| "claimed row vanished".to_owned())?;
            delivery.job =
                Some(serde_json::from_str(&delivery.job_json).map_err(|err| err.to_string())?);
            self.lock().insert(execution_id);
            Ok(Some(delivery))
        })
    }

    /// Terminalize a claimed row. Redacts the error (`_finish`, `:257-279`).
    pub fn finish(
        &self,
        execution_id: &str,
        error: Option<&str>,
        suppressed: bool,
    ) -> Result<bool, String> {
        let has_error = error.is_some_and(|err| !err.is_empty());
        let status = if has_error {
            "failed"
        } else if suppressed {
            "suppressed"
        } else {
            "delivered"
        };
        let safe_error = error
            .filter(|err| !err.is_empty())
            .map(|err| redact_sensitive_text(err, true, false, false, true));
        self.with_conn(false, |conn| {
            let changed = conn
                .execute(
                    "UPDATE deliveries SET status=?1, finished_at=?2, error=?3
                     WHERE execution_id=?4 AND status='delivering'
                       AND owner_process_id=?5 AND owner_pid=?6",
                    params![
                        status,
                        (self.now)(),
                        safe_error,
                        execution_id,
                        self.process_id,
                        process::id() as i64,
                    ],
                )
                .map_err(|err| err.to_string())?;
            prune_terminal(conn, self.max_terminal_deliveries)?;
            Ok(changed == 1)
        })
    }

    /// Redact terminal payloads and keep only bounded outcome metadata
    /// (`_prune_terminal_unlocked`, `:39-75`).
    pub fn prune_terminal(&self) -> Result<(), String> {
        self.with_conn(false, |conn| {
            prune_terminal(conn, self.max_terminal_deliveries)
        })
    }

    /// Fence dead owners as `unknown`; never replay an uncertain send
    /// (`recover_abandoned`, `:282-325`).
    pub fn recover_abandoned(&self) -> Result<usize, String> {
        let mut fenced: Vec<(Option<String>, String)> = Vec::new();
        self.with_conn(false, |conn| {
            let mut rows = conn
                .prepare(
                    "SELECT execution_id, job_json, owner_process_id, owner_pid, owner_started_at
                     FROM deliveries WHERE status='delivering'",
                )
                .map_err(|err| err.to_string())?;
            let delivering: Vec<DeliveringRow> = rows
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .map_err(|err| err.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|err| err.to_string())?;
            drop(rows);
            for (execution_id, job_json, owner, owner_pid, owner_started_at) in delivering {
                let same_process = owner.as_deref() == Some(self.process_id.as_str());
                if same_process && self.lock().contains(&execution_id) {
                    continue;
                }
                if !same_process
                    && owner_pid
                        .is_some_and(|pid| (self.owner_is_live)(pid as i32, owner_started_at))
                {
                    continue;
                }
                let error = if same_process {
                    "Gateway finished delivery but could not persist its outcome; send was not retried."
                } else {
                    "Gateway exited during delivery; send outcome is unknown and was not retried."
                };
                let changed = conn
                    .execute(
                        "UPDATE deliveries SET status='unknown', finished_at=?, error=?
                         WHERE execution_id=? AND status='delivering'",
                        params![(self.now)(), error, execution_id],
                    )
                    .map_err(|err| err.to_string())?;
                if changed != 0 {
                    // Read the job id before pruning redacts a terminal job_json.
                    let job: Value = serde_json::from_str(&job_json)
                        .map_err(|err| err.to_string())
                        .unwrap_or_else(|_| json!({}));
                    fenced.push((
                        job.get("id").and_then(Value::as_str).map(str::to_owned),
                        execution_id,
                    ));
                }
            }
            prune_terminal(conn, self.max_terminal_deliveries)?;
            Ok(())
        })?;
        for (job_id, execution_id) in &fenced {
            self.settle_quietly(job_id.as_deref(), execution_id);
        }
        Ok(fenced.len())
    }

    /// Deliver pending rows through `send`, terminalizing every claimed row
    /// (`drain`, `:328-356`).
    pub fn drain(&self, send: &SendFn, limit: usize) -> Result<usize, String> {
        self.recover_abandoned()?;
        let mut processed = 0;
        for _ in 0..limit {
            let Some(row) = self.claim_next()? else {
                break;
            };
            let job = row.job.clone().unwrap_or_else(|| json!({}));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                send(&job, &row.content, row.for_failure)
            }));
            let error = match result {
                Ok(Ok(())) => None,
                Ok(Err(err)) => Some(err),
                Err(_) => Some("Panic: send panicked".to_owned()),
            };
            let suppressed = job
                .get("_notification_all_targets_suppressed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let finished = self.finish(&row.execution_id, error.as_deref(), suppressed);
            self.lock().remove(&row.execution_id);
            let finished = finished?;
            if finished {
                self.settle_quietly(job.get("id").and_then(Value::as_str), &row.execution_id);
            }
            processed += 1;
        }
        Ok(processed)
    }

    /// Fence a delivery whose worker can no longer wait for confirmation
    /// (`_terminalize_wait_timeout`, `:359-400`). Returns an error string, or
    /// an empty string for a deferred/successful send.
    pub fn terminalize_wait_timeout(&self, execution_id: &str) -> Result<String, String> {
        let now = (self.now)();
        let uncertain_error = "timed out while gateway delivery was in progress; outcome is unknown and was not retried";
        let (status, error) = self.with_conn(false, |conn| {
            let status: Option<String> = conn
                .query_row(
                    "SELECT status FROM deliveries WHERE execution_id=?1",
                    [execution_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            if status.as_deref() == Some("pending") {
                log::warn!(
                    "Cron delivery {execution_id}: no live gateway within the wait budget; left queued for the next gateway"
                );
                return Ok((Some("pending".to_owned()), None));
            }
            conn.execute(
                "UPDATE deliveries SET status='unknown', finished_at=?, error=?
                 WHERE execution_id=? AND status='delivering'",
                params![now, uncertain_error, execution_id],
            )
            .map_err(|err| err.to_string())?;
            let row: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT status, error FROM deliveries WHERE execution_id=?1",
                    [execution_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            prune_terminal(conn, self.max_terminal_deliveries)?;
            Ok(row.map(|(status, error)| (Some(status), error)).unwrap_or_default())
        })?;
        let Some(status) = status else {
            return Ok("timed out waiting for live gateway delivery".to_owned());
        };
        if status == "pending" {
            return Ok(String::new());
        }
        if status == "delivered" || status == "suppressed" {
            return Ok(String::new());
        }
        Ok(error.unwrap_or_else(|| format!("delivery {status}")))
    }

    /// Queue a send and wait for a gateway's terminal at-most-once outcome
    /// (`enqueue_and_wait`, `:403-429`).
    pub fn enqueue_and_wait(
        &self,
        execution_id: &str,
        job: &Value,
        content: &str,
        for_failure: bool,
        timeout: Option<f64>,
    ) -> Result<Option<String>, String> {
        let queued = self.enqueue(execution_id, job, content, for_failure)?;
        if is_terminal(&queued.status) {
            return Ok(terminal_error(&queued));
        }
        let wait_timeout = timeout
            .unwrap_or(DEFAULT_DELIVERY_WAIT_TIMEOUT_SECONDS)
            .max(0.0);
        let deadline = Instant::now();
        loop {
            match self.get_status(execution_id)? {
                Some(row) if is_terminal(&row.status) => return Ok(terminal_error(&row)),
                _ => {}
            }
            let remaining = wait_timeout - deadline.elapsed().as_secs_f64();
            if remaining <= 0.0 {
                break;
            }
            thread::sleep(Duration::from_secs_f64(remaining.min(1.0)));
        }
        let error = self.terminalize_wait_timeout(execution_id)?;
        Ok(if error.is_empty() { None } else { Some(error) })
    }

    /// Best-effort write-back of a terminal outcome onto the run that queued
    /// it (`cron/delivery_outcome.py::settle_quietly`). Bookkeeping failures
    /// never undo a terminal at-most-once send.
    fn settle_quietly(&self, job_id: Option<&str>, execution_id: &str) {
        let Some(job_id) = job_id else {
            return;
        };
        let row = match self.get_status(execution_id) {
            Ok(Some(row)) if is_terminal(&row.status) => row,
            _ => return,
        };
        let outcome = match row.status.as_str() {
            "delivered" => "delivered",
            "suppressed" => "suppressed",
            _ => "failed",
        };
        let delivery_error = if row.status == "failed" || row.status == "unknown" {
            Some(
                row.error
                    .unwrap_or_else(|| format!("delivery {}", row.status)),
            )
        } else {
            None
        };
        let home = self.path.parent().unwrap_or_else(|| Path::new("."));
        if let Err(err) = settle_ledger(home, execution_id, outcome) {
            log::warn!("Cron delivery {execution_id}: outcome write-back failed: {err}");
        }
        if let Err(err) = settle_job_record(home, job_id, execution_id, delivery_error.as_deref()) {
            log::warn!("Cron delivery {execution_id}: outcome write-back failed: {err}");
        }
    }
}

/// `queue_path` — `home/cron/deliveries.db` (`:77-83`).
pub fn queue_path(home: Option<&Path>) -> PathBuf {
    let root = home.map(Path::to_path_buf).unwrap_or_else(default_home);
    let absolute = root.canonicalize().unwrap_or_else(|_| absolute_path(&root));
    absolute.join("cron").join("deliveries.db")
}

fn default_home() -> PathBuf {
    if let Some(home) = std::env::var_os("HERMES_HOME") {
        return PathBuf::from(home);
    }
    let user = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .unwrap_or_default();
    PathBuf::from(user).join(".hermes")
}

fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

const CREATE_DELIVERIES: &str = "CREATE TABLE IF NOT EXISTS deliveries (
     execution_id TEXT PRIMARY KEY,
     job_json TEXT NOT NULL,
     content TEXT NOT NULL,
     for_failure INTEGER NOT NULL DEFAULT 0,
     status TEXT NOT NULL CHECK(status IN
       ('pending','delivering','delivered','failed','unknown','suppressed')),
     owner_process_id TEXT,
     owner_pid INTEGER,
     owner_started_at INTEGER,
     created_at TEXT NOT NULL,
     finished_at TEXT,
     error TEXT
   )";

const CREATE_TOMBSTONES: &str = "CREATE TABLE IF NOT EXISTS delivery_tombstones (
     execution_id TEXT PRIMARY KEY,
     terminal_status TEXT NOT NULL CHECK(terminal_status IN
       ('delivered','failed','unknown','suppressed')),
     finished_at TEXT
   )";

fn initialize_schema(conn: &Connection) -> Result<(), String> {
    // SQLite cannot widen a CHECK in place. Recreate both tables atomically,
    // preserving claimed rows while admitting the `suppressed` disposition.
    for table in ["deliveries", "delivery_tombstones"] {
        let sql: Option<String> = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| err.to_string())?;
        if let Some(sql) = sql.filter(|sql| !sql.contains("'suppressed'")) {
            conn.execute_batch("SAVEPOINT notification_disposition")
                .map_err(|err| err.to_string())?;
            let migrated = (|| -> Result<(), rusqlite::Error> {
                conn.execute(&format!("ALTER TABLE {table} RENAME TO {table}_old"), [])?;
                conn.execute(&sql.replace("'unknown'", "'unknown','suppressed'"), [])?;
                conn.execute(
                    &format!("INSERT INTO {table} SELECT * FROM {table}_old"),
                    [],
                )?;
                conn.execute(&format!("DROP TABLE {table}_old"), [])?;
                Ok(())
            })();
            if let Err(err) = migrated {
                let _ = conn.execute_batch("ROLLBACK TO notification_disposition");
                let _ = conn.execute_batch("RELEASE notification_disposition");
                return Err(err.to_string());
            }
            conn.execute_batch("RELEASE notification_disposition")
                .map_err(|err| err.to_string())?;
        }
    }
    conn.execute_batch(CREATE_DELIVERIES)
        .map_err(|err| err.to_string())?;
    conn.execute_batch(CREATE_TOMBSTONES)
        .map_err(|err| err.to_string())?;
    if let Err(err) = conn.execute(
        "ALTER TABLE deliveries ADD COLUMN for_failure INTEGER NOT NULL DEFAULT 0",
        [],
    ) {
        if !err
            .to_string()
            .to_lowercase()
            .contains("duplicate column name")
        {
            return Err(err.to_string());
        }
    }
    Ok(())
}

fn find_row(conn: &Connection, execution_id: &str) -> Result<Option<Delivery>, String> {
    conn.query_row(
        "SELECT execution_id, job_json, content, for_failure, status, owner_process_id,
                owner_pid, owner_started_at, created_at, finished_at, error
         FROM deliveries WHERE execution_id=?1",
        [execution_id],
        |row| {
            Ok(Delivery {
                execution_id: row.get(0)?,
                job_json: row.get(1)?,
                content: row.get(2)?,
                for_failure: row.get::<_, i64>(3)? != 0,
                status: row.get(4)?,
                owner_process_id: row.get(5)?,
                owner_pid: row.get(6)?,
                owner_started_at: row.get(7)?,
                created_at: row.get(8)?,
                finished_at: row.get(9)?,
                error: row.get(10)?,
                job: None,
            })
        },
    )
    .optional()
    .map_err(|err| err.to_string())
}

fn prune_terminal(conn: &Connection, keep: usize) -> Result<(), String> {
    conn.execute(
        "UPDATE deliveries SET job_json='{}', content=''
         WHERE status IN ('delivered','failed','unknown','suppressed')
           AND (job_json != '{}' OR content != '')",
        [],
    )
    .map_err(|err| err.to_string())?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM deliveries WHERE status IN
             ('delivered','failed','unknown','suppressed')",
            [],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    let excess = count.saturating_sub(keep as i64);
    if excess > 0 {
        let order = "ORDER BY julianday(finished_at), finished_at,
                             julianday(created_at), created_at, execution_id";
        conn.execute(
            &format!(
                "INSERT OR IGNORE INTO delivery_tombstones
                 (execution_id, terminal_status, finished_at)
                 SELECT execution_id, status, finished_at FROM deliveries
                 WHERE status IN ('delivered','failed','unknown','suppressed')
                 {order} LIMIT ?1"
            ),
            [excess],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
            &format!(
                "DELETE FROM deliveries WHERE execution_id IN (
                   SELECT execution_id FROM deliveries
                   WHERE status IN ('delivered','failed','unknown','suppressed')
                   {order} LIMIT ?1
                 )"
            ),
            [excess],
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn canonical_json(value: &Value) -> String {
    fn sorted(value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut tree = BTreeMap::new();
                for (key, value) in map {
                    tree.insert(key.clone(), sorted(value));
                }
                Value::Object(tree.into_iter().collect())
            }
            Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sorted(value)).unwrap_or_else(|_| "{}".to_owned())
}

fn is_terminal(status: &str) -> bool {
    TERMINAL.contains(&status)
}

fn terminal_error(row: &Delivery) -> Option<String> {
    if row.status == "delivered" || row.status == "suppressed" {
        None
    } else {
        Some(
            row.error
                .clone()
                .unwrap_or_else(|| format!("delivery {}", row.status)),
        )
    }
}

fn settle_ledger(home: &Path, execution_id: &str, outcome: &str) -> Result<(), String> {
    let ledger = home.join("executions.db");
    if !ledger.exists() {
        return Ok(());
    }
    let conn = Connection::open(ledger).map_err(|err| err.to_string())?;
    conn.execute(
        "UPDATE executions SET delivery_outcome=?1
         WHERE id=?2 AND delivery_outcome='queued'
           AND status IN ('completed','failed','unknown')",
        params![outcome, execution_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn settle_job_record(
    home: &Path,
    job_id: &str,
    execution_id: &str,
    error: Option<&str>,
) -> Result<(), String> {
    let jobs_path = home.join("jobs.json");
    if !jobs_path.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(&jobs_path).map_err(|err| err.to_string())?;
    let mut jobs: Vec<Value> = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    let mut changed = false;
    for job in &mut jobs {
        if job.get("id").and_then(Value::as_str) != Some(job_id) {
            continue;
        }
        let latest = job
            .get("canonical_completions")
            .and_then(Value::as_array)
            .and_then(|items| items.last())
            .and_then(Value::as_str);
        if latest != Some(execution_id) {
            break;
        }
        let status = job.get("last_status").and_then(Value::as_str).unwrap_or("");
        let next_status = if status == "delivery_queued" {
            if error.is_some() {
                "delivery_failed"
            } else {
                "ok"
            }
        } else {
            status
        };
        let stored_error = error.map(|err| err.chars().take(2000).collect::<String>());
        if next_status == status
            && stored_error.as_deref() == job.get("last_delivery_error").and_then(Value::as_str)
        {
            break;
        }
        job["last_status"] = json!(next_status);
        job["last_delivery_error"] = match stored_error {
            Some(err) => json!(err),
            None => Value::Null,
        };
        changed = true;
        break;
    }
    if changed {
        let tmp = home.join(format!(".jobs.json.tmp-{}", process::id()));
        let mut file = File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(
            serde_json::to_string_pretty(&jobs)
                .map_err(|err| err.to_string())?
                .as_bytes(),
        )
        .map_err(|err| err.to_string())?;
        file.sync_all().map_err(|err| err.to_string())?;
        drop(file);
        fs::rename(&tmp, &jobs_path).map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Stable per-process fingerprint: `/proc/<pid>/stat` field 22 on Linux,
/// `ps -o lstart=` quantized to centiseconds elsewhere (upstream
/// `gateway/status.py::get_process_start_time`, `:168`).
fn process_start_time(pid: i32) -> Option<i64> {
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let tail = stat.rfind(')').map(|index| &stat[index + 1..])?;
        tail.split_whitespace().nth(19)?.parse().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let output = process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "lstart="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stamp = String::from_utf8(output.stdout).ok()?;
        let stamp = stamp.split_whitespace().collect::<Vec<_>>().join(" ");
        let parsed = chrono::NaiveDateTime::parse_from_str(&stamp, "%a %b %d %H:%M:%S %Y").ok()?;
        Some(parsed.timestamp_millis() / 10)
    }
}

/// `(pid, start time)` liveness with the upstream fail-safe: inability to
/// prove death never rewrites a row (`cron/executions.py:176-194`).
fn owner_is_live(pid: i32, started_at: Option<i64>) -> bool {
    if !pid_exists(pid) {
        return false;
    }
    let Some(started_at) = started_at else {
        return pid == process::id() as i32;
    };
    let Some(current) = process_start_time(pid) else {
        return true;
    };
    (current - started_at).abs() <= 200
}

#[cfg(unix)]
fn pid_exists(pid: i32) -> bool {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn __errno_location() -> *mut i32;
        #[cfg(target_os = "macos")]
        fn __error() -> *mut i32;
    }
    let result = unsafe { kill(pid, 0) };
    if result == 0 {
        return true;
    }
    let errno = unsafe {
        #[cfg(target_os = "linux")]
        {
            *__errno_location()
        }
        #[cfg(target_os = "macos")]
        {
            *__error()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            -1
        }
    };
    errno == 1 // EPERM: the process exists but belongs to another user.
}

#[cfg(not(unix))]
fn pid_exists(_pid: i32) -> bool {
    true // Fail closed on an unimplemented host: never rewrite a live row.
}

/// Opaque process id of this queue instance (upstream `uuid.uuid4().hex`).
fn uuid_hex() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{:016x}{:016x}{:08x}",
        nanos,
        process::id() as u128,
        rand_u32()
    )
}

fn rand_u32() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    COUNTER.fetch_add(seed | 1, Ordering::SeqCst)
}
