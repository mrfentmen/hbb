//! `hbb sessions list` / `hbb sessions show <id>` (R1 tasks 9–10,
//! SPEC §9.2 and §19 test 5).
//!
//! Both commands read a COPY of the profile's `state.db`, opened
//! read-only. The live file is never opened: the copy (plus its `-wal`
//! sidecar when present) goes to a temp file that is removed when the
//! command finishes, so a running gateway or agent is never locked,
//! checkpointed, or modified by a read. No session content (prompts,
//! messages) is printed — `list` shows the five SPEC columns
//! (id, title, model, updated, message count) and `show` shows the
//! session's stable scalar columns.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{TimeZone, Utc};
use hermes_state::rich::RichListParams;
use hermes_state::state::SessionDB;

use crate::config_cmd::resolve_contract_home;
use crate::exit::HbbError;

static COPY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A temp copy of a profile's `state.db`, removed on drop.
struct StateCopy {
    path: PathBuf,
}

impl StateCopy {
    /// Copy `<home>/state.db` (and its `-wal` sidecar when present) to a
    /// temp file. A missing `state.db` is an error naming the path.
    fn copy_from(home: &std::path::Path) -> Result<Self, HbbError> {
        let source = home.join("state.db");
        if !source.is_file() {
            return Err(HbbError::Failed(format!(
                "no state.db found at {}; run a session first, or copy a state.db into {}",
                source.display(),
                home.display()
            )));
        }
        let id = COPY_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("hbb-state-copy-{}-{id}.db", std::process::id()));
        std::fs::copy(&source, &path)
            .map_err(|err| HbbError::Failed(format!("cannot copy state.db for reading: {err}")))?;
        // A WAL-mode live DB keeps recent rows in `-wal`; copy it too so
        // the copy sees them. `-shm` is rebuilt by SQLite on open.
        let wal = source.with_extension("db-wal");
        if wal.is_file() {
            let _ = std::fs::copy(&wal, path.with_extension("db-wal"));
        }
        Ok(StateCopy { path })
    }

    /// Open the copy read-only (URI `mode=ro`: no schema init, no write
    /// lock, no checkpoint).
    fn open(&self) -> Result<SessionDB, HbbError> {
        SessionDB::open(Some(self.path.clone()), true)
            .map_err(|err| HbbError::Failed(format!("cannot open state.db copy: {err}")))
    }
}

impl Drop for StateCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("db-wal"));
    }
}

/// Format an epoch timestamp as UTC, or `"?"` when it is missing or out
/// of range.
fn utc(ts: Option<f64>) -> String {
    utc_format(ts, "%Y-%m-%d %H:%M:%S")
}

/// Format an epoch timestamp as UTC to the minute, for table columns.
fn utc_min(ts: Option<f64>) -> String {
    utc_format(ts, "%Y-%m-%d %H:%M")
}

fn utc_format(ts: Option<f64>, format: &str) -> String {
    match ts {
        Some(ts) if ts.is_finite() => Utc
            .timestamp_opt(ts as i64, 0)
            .single()
            .map(|d| d.format(format).to_string())
            .unwrap_or_else(|| "?".to_string()),
        _ => "?".to_string(),
    }
}

/// Shorten a column value to `width` characters, with `...` when cut.
fn truncate(value: &str, width: usize) -> String {
    if value.chars().count() <= width {
        value.to_string()
    } else {
        let mut short: String = value.chars().take(width.saturating_sub(3)).collect();
        short.push_str("...");
        short
    }
}

fn str_field(row: &serde_json::Value, key: &str) -> Option<String> {
    row.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn num_field(row: &serde_json::Value, key: &str) -> Option<f64> {
    row.get(key).and_then(|v| v.as_f64())
}

/// Implement `hbb sessions list`: one row per session with the SPEC §9.2
/// columns id, title, model, updated time, and message count.
pub fn cmd_list(profile: Option<&str>) -> Result<(), HbbError> {
    let home = resolve_contract_home(profile)?;
    let copy = StateCopy::copy_from(&home.profile.path)?;
    let db = copy.open()?;
    let rows = db
        .list_sessions_rich(&RichListParams::default())
        .map_err(|err| HbbError::Failed(format!("cannot list sessions: {err}")))?;
    if rows.is_empty() {
        println!("No sessions found.");
        return Ok(());
    }
    println!(
        "{:<36}  {:<40}  {:<24}  {:<19}  {:>5}",
        "ID", "TITLE", "MODEL", "UPDATED (UTC)", "MSGS"
    );
    for row in &rows {
        let id = str_field(row, "id").unwrap_or_default();
        let title = str_field(row, "title").unwrap_or_else(|| "(untitled)".to_string());
        let model = str_field(row, "model").unwrap_or_else(|| "-".to_string());
        let updated = num_field(row, "last_active")
            .or_else(|| num_field(row, "started_at"))
            .map(|ts| utc_min(Some(ts)))
            .unwrap_or_else(|| "?".to_string());
        let msgs = num_field(row, "message_count").unwrap_or(0.0) as i64;
        println!(
            "{:<36}  {:<40}  {:<24}  {:<19}  {:>5}",
            truncate(&id, 36),
            truncate(&title, 40),
            truncate(&model, 24),
            updated,
            msgs
        );
    }
    Ok(())
}

/// Implement `hbb sessions show <id>`: the session's stable columns, in
/// a fixed order. An exact id wins; otherwise a unique id prefix
/// resolves. Unknown or ambiguous ids are an error.
pub fn cmd_show(profile: Option<&str>, id: &str) -> Result<(), HbbError> {
    let home = resolve_contract_home(profile)?;
    let copy = StateCopy::copy_from(&home.profile.path)?;
    let db = copy.open()?;
    let row = match db
        .get_session(id)
        .map_err(|err| HbbError::Failed(format!("cannot read session: {err}")))?
    {
        Some(row) => row,
        None => match db
            .resolve_session_id(id)
            .map_err(|err| HbbError::Failed(format!("cannot read session: {err}")))?
        {
            Some(resolved) => db
                .get_session(&resolved)
                .map_err(|err| HbbError::Failed(format!("cannot read session: {err}")))?
                .ok_or_else(|| HbbError::Failed(format!("no session matches '{id}'")))?,
            None => {
                return Err(HbbError::Failed(format!(
                    "no session matches '{id}' (unknown id or ambiguous prefix)"
                )));
            }
        },
    };
    print_session(&row);
    Ok(())
}

/// Print a session row as `key: value` lines in a fixed order. Only
/// scalar columns are shown: prompts, message bodies, and config blobs
/// are never printed.
fn print_session(row: &hermes_state::crud::SessionRow) {
    println!("id: {}", row.id);
    println!("title: {}", row.title.as_deref().unwrap_or("-"));
    println!("source: {}", row.source);
    println!("model: {}", row.model.as_deref().unwrap_or("-"));
    println!("profile: {}", row.profile_name.as_deref().unwrap_or("-"));
    println!("started: {}", utc(Some(row.started_at)));
    println!(
        "ended: {}",
        row.ended_at
            .map(|ts| utc(Some(ts)))
            .unwrap_or_else(|| "-".to_string())
    );
    println!("end_reason: {}", row.end_reason.as_deref().unwrap_or("-"));
    println!("messages: {}", row.message_count);
    println!("tool_calls: {}", row.tool_call_count);
    println!("cwd: {}", row.cwd.as_deref().unwrap_or("-"));
    println!("git_branch: {}", row.git_branch.as_deref().unwrap_or("-"));
    println!("archived: {}", row.archived);
}
