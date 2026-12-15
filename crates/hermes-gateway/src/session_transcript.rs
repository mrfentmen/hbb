//! SessionStore transcript I/O: SQLite-style append with a per-session retry queue, compression-reroute
//! following, spool corruption recovery, and rewrite/rewind/load.
//!
//! PARITY: `gateway/session_transcript.py` @ a6d60ed (whole module, 732 LOC).
//!
//! TRANSLATION NOTES: the upstream module is a mixin bound onto the gateway's
//! `SessionStore`, and calls three siblings (`persistence.*`,
//! `gateway.shutdown_flush`, `gateway.session`) that are separate ledger rows.
//! Those seams are explicit here: [`TranscriptPersistence`] is implemented by
//! the owning store, and [`TranscriptState`] owns the queue/counters this mixin
//! kept on `self`. The logic, constants, fallbacks and error classification are
//! ported; the SQLite/JSONL writes use the real filesystem. Route persistence
//! (`_save`) and the cross-process turn lease belong to the owning store and
//! are not reimplemented here.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// An OpenAI-format message dict. PARITY: `dict[str, Any]` in upstream.
pub type TranscriptMessage = serde_json::Map<String, Value>;
/// A `SessionDB.append_message` row. PARITY: `transcript_append_kwargs` result.
pub type MessageRow = serde_json::Map<String, Value>;

/// Upstream `_MAX_PENDING_PER_SESSION`.
pub const MAX_PENDING_PER_SESSION: usize = 200;
/// Upstream `_FTS_REBUILD_COOLDOWN_SECONDS`.
pub const FTS_REBUILD_COOLDOWN_SECONDS: u64 = 300;
/// Upstream `_TRANSCRIPT_APPEND_FAILURE_ESCALATION_THRESHOLD`.
pub const TRANSCRIPT_APPEND_FAILURE_ESCALATION_THRESHOLD: usize = 3;
/// Upstream `gateway.shutdown_flush.TRANSCRIPT_CAP_DROP_REASON`.
pub const TRANSCRIPT_CAP_DROP_REASON: &str = "transcript_cap_drop";

const ASSISTANT_ONLY_KEYS: &[&str] = &[
    "reasoning",
    "reasoning_content",
    "reasoning_details",
    "codex_reasoning_items",
    "codex_message_items",
];
const BOUND_TEXT_KEYS: &[&str] = &[
    "role",
    "tool_name",
    "tool_call_id",
    "reasoning",
    "reasoning_content",
    "platform_message_id",
];
static SPOOL_SEQ: AtomicU64 = AtomicU64::new(0);

/// PARITY: `TranscriptReadError(session_id)` — a failed canonical read must
/// never masquerade as an empty transcript (#100788).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptReadError {
    pub session_id: String,
}

impl TranscriptReadError {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
        }
    }
}

impl fmt::Display for TranscriptReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "transcript read failed for session {}", self.session_id)
    }
}

impl std::error::Error for TranscriptReadError {}

/// Failure classes the append drain reacts to. `Other` covers transient
/// database/lock errors; `RowRejected` is a value sqlite can never bind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppendError {
    StoreReplaced(String),
    StoreQuarantined(String),
    CompressionClosed { session_id: String, tip: String },
    SearchIndexCorrupt(String),
    RowRejected(String),
    Other(String),
}

impl AppendError {
    pub fn message(&self) -> &str {
        match self {
            Self::StoreReplaced(m)
            | Self::StoreQuarantined(m)
            | Self::SearchIndexCorrupt(m)
            | Self::RowRejected(m)
            | Self::Other(m) => m,
            Self::CompressionClosed { session_id, .. } => session_id,
        }
    }
}

impl fmt::Display for AppendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoreReplaced(m) => write!(f, "StoreReplaced: {m}"),
            Self::StoreQuarantined(m) => write!(f, "StoreQuarantined: {m}"),
            Self::CompressionClosed { session_id, tip } => {
                write!(f, "CompressionClosed: {session_id} -> {tip}")
            }
            Self::SearchIndexCorrupt(m) => write!(f, "SearchIndexCorrupt: {m}"),
            Self::RowRejected(m) => write!(f, "RowRejected: {m}"),
            Self::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for AppendError {}

/// Errors from the persistence reads/mutations behind this module. The caller
/// maps its own store exceptions onto these; this module only distinguishes
/// "retryable failure" from "lease rejected".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceError {
    Read,
    Write,
    LeaseRejected,
}

/// PARITY: `RewindTargetUnavailable` vs the replay-policy `ValueError` (which
/// must propagate so /retry can explain why the carrier is unsafe).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RewindError {
    TargetUnavailable,
    UnretryableCarrier(String),
    Other(String),
}

/// PARITY: `ReplaceMode.PRESERVE_EXISTING_ARCHIVE` / `DESTRUCTIVE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceMode {
    PreserveExistingArchive,
    Destructive,
}

/// PARITY: `SessionDB` session row fields this module reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub session_id: String,
    pub parent_session_id: Option<String>,
    pub ended_at: Option<String>,
    pub is_compression_child: bool,
}

/// PARITY: `ReplaceResult.rows` fields stamped back onto the caller's messages.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredRow {
    pub message_uid: Option<String>,
    pub tool_call_uids: Option<Value>,
    pub tool_call_uid: Option<String>,
    pub timestamp: Value,
    pub id: i64,
    pub db_row_snapshot: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplaceOutcome {
    pub rows: Vec<StoredRow>,
}

/// PARITY: `rewind_user_turn` outcome dict.
#[derive(Debug, Clone, PartialEq)]
pub struct RewindOutcome {
    pub rewound_count: usize,
    pub turns_undone: usize,
    pub live_text: String,
    pub live_view: TranscriptMessage,
}

/// PARITY: `SessionEntry.session_id` for the routes this module repoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry {
    pub session_id: String,
}

/// Seam for the owning `SessionStore`'s persistence handle. Every method is
/// real work delegated to the store; there is no fallback implementation.
pub trait TranscriptPersistence {
    fn has_store(&self, session_id: &str) -> bool;
    fn append_message(&mut self, session_id: &str, row: &MessageRow) -> Result<(), AppendError>;
    fn has_platform_message_id(
        &self,
        session_id: &str,
        platform_message_id: &str,
    ) -> Result<bool, PersistenceError>;
    fn latest_conversation_role(
        &self,
        session_id: &str,
    ) -> Result<Option<String>, PersistenceError>;
    fn read_conversation(
        &self,
        session_id: &str,
        repair_alternation: bool,
    ) -> Result<Vec<TranscriptMessage>, PersistenceError>;
    fn lineage_tip(&self, session_id: &str) -> Result<Option<String>, PersistenceError>;
    fn get_session(&self, session_id: &str) -> Result<Option<SessionRow>, PersistenceError>;
    fn active_watermark(&self, session_id: &str) -> Result<Option<i64>, PersistenceError>;
    fn has_gateway_input_owner(
        &self,
        session_id: &str,
        owner: &str,
    ) -> Result<bool, PersistenceError>;
    fn gateway_input_owner_row(
        &self,
        session_id: &str,
        owner: &str,
    ) -> Result<Option<i64>, PersistenceError>;
    fn replace_transcript(
        &mut self,
        session_id: &str,
        messages: &[TranscriptMessage],
        mode: ReplaceMode,
        reject_active_turn_lease: bool,
    ) -> Result<ReplaceOutcome, PersistenceError>;
    fn rewind_user_turn(
        &mut self,
        session_id: &str,
        n: i64,
        require_retryable: bool,
        require_composite: bool,
    ) -> Result<RewindOutcome, RewindError>;
    fn retain_refused_turn_for_display(
        &mut self,
        session_id: &str,
        notice: &str,
        boundary_row_id: Option<i64>,
    ) -> Result<bool, PersistenceError>;
    fn full_text_search(&self) -> bool;
    fn rebuild_search_index(&mut self) -> Result<usize, PersistenceError>;
}

/// Python truthiness for a JSON scalar/container (upstream uses the value in
/// a boolean context, e.g. `platform_message_id or message_id`).
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Bool(true) => true,
        Value::Number(n) => n.as_f64().is_none_or(|v| v != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `json.dumps(value, default=str)` shape for a value sqlite cannot bind.
fn py_dumps(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| s.clone()),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(py_dumps)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!(
                    "{}: {}",
                    serde_json::to_string(k).unwrap_or_else(|_| k.clone()),
                    py_dumps(v)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// PARITY: `_bindable_text` (upstream lines 50-59). A dict/list/bool bound
/// straight to a TEXT column makes sqlite reject the whole row.
fn bindable_text(value: Value) -> Value {
    match value {
        Value::Null | Value::String(_) => value,
        Value::Number(n) if n.is_i64() || n.is_f64() => Value::Number(n),
        // Python ints outside sqlite's signed 64-bit range raise OverflowError.
        Value::Number(n) if n.as_u64().is_some_and(|v| v <= i64::MAX as u64) => value,
        other => Value::String(py_dumps(&other)),
    }
}

/// PARITY: `transcript_append_kwargs` (upstream lines 62-93). A spooled
/// message is arbitrary JSON, so fields are listed rather than splatted.
/// `fallback_ts` applies only to a message with no timestamp at all (a
/// truthiness test would rewrite epoch 0).
pub fn transcript_append_kwargs(
    session_id: &str,
    message: &TranscriptMessage,
    fallback_ts: Option<Value>,
) -> MessageRow {
    let role = message
        .get("role")
        .cloned()
        .unwrap_or(Value::String("unknown".to_owned()));
    let is_assistant = role.as_str() == Some("assistant");
    let platform_id = message
        .get("platform_message_id")
        .filter(|v| py_truthy(v))
        .or_else(|| message.get("message_id"))
        .cloned()
        .unwrap_or(Value::Null);
    let timestamp = match message.get("timestamp") {
        None | Some(Value::Null) => fallback_ts.unwrap_or(Value::Null),
        Some(value) => value.clone(),
    };
    let api_content = match message.get("api_content") {
        Some(Value::String(s)) => Value::String(s.clone()),
        _ => Value::Null,
    };

    let mut kwargs = MessageRow::new();
    kwargs.insert("session_id".to_owned(), Value::String(session_id.to_owned()));
    kwargs.insert("role".to_owned(), role);
    kwargs.insert(
        "content".to_owned(),
        message.get("content").cloned().unwrap_or(Value::Null),
    );
    for key in ["tool_name", "tool_calls", "tool_call_id"] {
        kwargs.insert(
            key.to_owned(),
            message.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    for key in ASSISTANT_ONLY_KEYS {
        kwargs.insert(
            (*key).to_owned(),
            if is_assistant {
                message.get(*key).cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            },
        );
    }
    kwargs.insert("platform_message_id".to_owned(), platform_id);
    kwargs.insert(
        "observed".to_owned(),
        Value::Bool(message.get("observed").is_some_and(py_truthy)),
    );
    kwargs.insert("timestamp".to_owned(), timestamp);
    kwargs.insert("api_content".to_owned(), api_content);
    kwargs.insert(
        "display_kind".to_owned(),
        message.get("display_kind").cloned().unwrap_or(Value::Null),
    );
    kwargs.insert(
        "display_metadata".to_owned(),
        message
            .get("display_metadata")
            .cloned()
            .unwrap_or(Value::Null),
    );
    for key in BOUND_TEXT_KEYS {
        let value = kwargs.get(*key).cloned().unwrap_or(Value::Null);
        kwargs.insert((*key).to_owned(), bindable_text(value));
    }
    kwargs
}

/// PARITY: `SessionStore._is_fts_corruption_error` (upstream lines 456-470).
/// A bare `database disk image is malformed` is structural damage: only an
/// error naming `messages_fts` or a scoped `SearchIndexCorrupt` may authorize
/// the one-shot rebuild (#97940).
pub fn is_fts_corruption_error(error: &AppendError) -> bool {
    matches!(error, AppendError::SearchIndexCorrupt(_))
        || error.message().to_lowercase().contains("messages_fts")
}

/// PARITY: the string-provenance half of `_is_fts_corruption_error`.
pub fn is_fts_corruption_message(message: &str) -> bool {
    message.to_lowercase().contains("messages_fts")
}

/// PARITY: `gateway.shutdown_flush.spool_dropped_transcript_message`
/// (upstream lines 146-161). One uniquely named private JSON payload per
/// evicted/stalled message under `<HERMES_HOME>/pending_messages/`.
pub fn spool_dropped_transcript_message(
    session_id: &str,
    message: &TranscriptMessage,
) -> Option<PathBuf> {
    let dir = hermes_constants::get_hermes_home().join("pending_messages");
    let result = (|| -> std::io::Result<PathBuf> {
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let seq = SPOOL_SEQ.fetch_add(1, Ordering::Relaxed);
        let final_path = dir.join(format!(
            "pending-{ts:020}-{seq:012}-{}.json",
            std::process::id()
        ));
        let payload = json!({
            "session_key": session_id,
            "reason": TRANSCRIPT_CAP_DROP_REASON,
            "ts": ts,
            "seq": seq,
            "data": {"session_id": session_id, "message": message},
        });
        let tmp = dir.join(format!(
            ".pending-{ts:020}-{seq:012}-{}.tmp",
            std::process::id()
        ));
        {
            let mut file = fs::File::create(&tmp)?;
            use std::io::Write;
            file.write_all(serde_json::to_string(&payload).unwrap_or_default().as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&tmp, &final_path)?;
        Ok(final_path)
    })();
    result.map_err(|error| {
        log::debug!("Failed to spool cap-dropped transcript message for {session_id}: {error}");
        error
    }).ok()
}

fn json_number(value: Option<&Value>) -> f64 {
    value
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// PARITY: `gateway.shutdown_flush.drain_transcript_spool` (upstream lines
/// 164-217). Replays this session's spooled rows in `(ts, seq, filename)`
/// order; a rejected row is quarantined, any other failure keeps the rest on
/// disk. Returns `(replayed, remaining)`.
pub fn drain_transcript_spool<F>(
    session_id: &str,
    mut replay: F,
    db_known_failing: bool,
) -> (usize, usize)
where
    F: FnMut(&TranscriptMessage) -> Result<(), AppendError>,
{
    let dir = hermes_constants::get_hermes_home().join("pending_messages");
    let Ok(entries) = fs::read_dir(&dir) else {
        return (0, 0);
    };
    let mut ordered: Vec<(f64, f64, String, PathBuf, TranscriptMessage)> = Vec::new();
    for item in entries.flatten() {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("pending-") || !name.ends_with(".json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if payload.get("reason").and_then(Value::as_str) != Some(TRANSCRIPT_CAP_DROP_REASON)
            || payload.get("session_key").and_then(Value::as_str) != Some(session_id)
        {
            continue;
        }
        let Some(message) = payload
            .get("data")
            .and_then(|data| data.get("message"))
            .and_then(Value::as_object)
        else {
            log::warn!("Removing structurally invalid transcript spool file {}", path.display());
            let _ = fs::remove_file(&path);
            continue;
        };
        ordered.push((
            json_number(payload.get("ts")),
            json_number(payload.get("seq")),
            name.to_owned(),
            path,
            message.clone(),
        ));
    }
    ordered.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));

    let mut replayed = 0usize;
    for (index, (_ts, _seq, _name, path, message)) in ordered.iter().enumerate() {
        match replay(message) {
            Ok(()) => {
                if fs::remove_file(path).is_err() {
                    log::error!(
                        "Spooled transcript row for {session_id} was written, but {} could not be deleted; delete it by hand, or the next start writes that row again",
                        path.display()
                    );
                }
                replayed += 1;
            }
            Err(AppendError::RowRejected(reason)) => {
                let target = path.with_file_name(format!("{}.bad", path.display()));
                if fs::rename(path, &target).is_ok() {
                    log::warn!(
                        "Spooled transcript row for {session_id} was rejected ({reason}); moved it to {}",
                        target.display()
                    );
                } else {
                    log::error!(
                        "Spooled transcript row for {session_id} was rejected ({reason}) and could not be quarantined"
                    );
                }
            }
            Err(error) => {
                let message = format!(
                    "Replay of spooled transcript message {} for {session_id} failed; keeping spool file for retry: {error}",
                    path.display()
                );
                if db_known_failing {
                    log::debug!("{message}");
                } else {
                    log::warn!("{message}");
                }
                return (replayed, ordered.len() - index);
            }
        }
    }
    (replayed, 0)
}

/// PARITY: `session_rescue.divert_session_transcript_jsonl` (upstream lines
/// 10-23). Backup when state.db was replaced under a live process.
pub fn divert_session_transcript_jsonl(
    session_id: &str,
    messages: &[TranscriptMessage],
) -> Option<PathBuf> {
    if session_id.trim().is_empty() || messages.is_empty() {
        return None;
    }
    let dir = hermes_constants::get_hermes_home().join("sessions");
    if fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let path = dir.join(format!("{session_id}.jsonl"));
    use std::io::Write;
    let result = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| {
            for message in messages {
                writeln!(file, "{}", serde_json::to_string(message).unwrap_or_default())?;
            }
            Ok(())
        });
    result.ok().map(|_| path)
}

/// PARITY: `agent.checkpoints.undo_hint.undo_span_start` (upstream lines
/// 45-57). The undone user row's stamp, or the newest kept row's when later.
pub fn undo_span_start(
    target_timestamp: Option<&Value>,
    kept_history: &[TranscriptMessage],
) -> Option<f64> {
    let mut start = parse_epoch(target_timestamp);
    for message in kept_history {
        if is_compaction_summary_message(message) {
            continue;
        }
        if let Some(when) = parse_epoch(message.get("timestamp")) {
            start = Some(match start {
                None => when,
                Some(current) => current.max(when),
            });
        }
    }
    start
}

fn parse_epoch(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= 4_200_000_000.0),
        Some(Value::String(text)) => {
            let text = text.trim();
            if let Ok(epoch) = text.parse::<f64>() {
                return (epoch > 0.0 && epoch <= 4_200_000_000.0).then_some(epoch);
            }
            parse_iso_epoch(text)
        }
        _ => None,
    }
}

/// `datetime.fromisoformat(...).timestamp()` for the stamp shapes Hermes
/// persists (offset `Z`, `+HH:MM`, or naive UTC).
fn parse_iso_epoch(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.len() < 19 {
        return None;
    }
    let date = &text[..10];
    let time = &text[11..19];
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let rest = &text[19..];
    let fraction: f64 = if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        format!("0.{digits}").parse().ok()?
    } else {
        0.0
    };
    let offset = if let Some(offset) = rest.strip_prefix('Z') {
        if !offset.is_empty() {
            return None;
        }
        0i64
    } else if rest.is_empty() {
        0
    } else if rest.len() >= 6 && (rest.starts_with('+') || rest.starts_with('-')) {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let hours: i64 = rest[1..3].parse().ok()?;
        let minutes: i64 = rest[4..6].parse().ok()?;
        if rest.as_bytes()[3] != b':' || hours > 23 || minutes > 59 {
            return None;
        }
        sign * (hours * 3600 + minutes * 60)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    Some(days as f64 * 86_400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0
        + second as f64 + fraction - offset as f64)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn is_compaction_summary_message(message: &TranscriptMessage) -> bool {
    if let Some(Value::Object(metadata)) = message.get("display_metadata") {
        if metadata.keys().any(|key| key.contains("summar") || key == "compaction") {
            return true;
        }
    }
    matches!(message.get("display_kind").and_then(Value::as_str), Some("compaction"))
        || match message.get("content").and_then(Value::as_str) {
            Some(content) => content.contains("## Summary") || content.contains("Summary:"),
            None => false,
        }
}

/// PARITY: `_MAX_PENDING_PER_SESSION`, failure counters, reroute map, spool
/// bookkeeping and the FTS cooldown stamp kept on `SessionStore`.
#[derive(Debug)]
pub struct TranscriptState {
    pub dirty: HashMap<String, VecDeque<TranscriptMessage>>,
    pub append_failures: HashMap<String, usize>,
    pub reroutes: HashMap<String, String>,
    pub spooled_drop_sessions: HashSet<String>,
    pub owner_hints: HashMap<String, String>,
    pub max_pending: usize,
    pub fts_cooldown: Duration,
    pub failure_escalation_threshold: usize,
    pub last_fts_attempt: Option<Instant>,
}

impl Default for TranscriptState {
    fn default() -> Self {
        Self {
            dirty: HashMap::new(),
            append_failures: HashMap::new(),
            reroutes: HashMap::new(),
            spooled_drop_sessions: HashSet::new(),
            owner_hints: HashMap::new(),
            max_pending: MAX_PENDING_PER_SESSION,
            fts_cooldown: Duration::from_secs(FTS_REBUILD_COOLDOWN_SECONDS),
            failure_escalation_threshold: TRANSCRIPT_APPEND_FAILURE_ESCALATION_THRESHOLD,
            last_fts_attempt: None,
        }
    }
}

impl TranscriptState {
    /// PARITY: `_follow_reroutes` (upstream lines 170-177) — cycle-guarded.
    fn follow_reroutes(&self, session_id: &str) -> String {
        let mut current = session_id.to_owned();
        let mut seen = HashSet::new();
        while let Some(next) = self.reroutes.get(&current) {
            if !seen.insert(current.clone()) {
                break;
            }
            current = next.clone();
        }
        current
    }

    /// PARITY: `_enqueue_transcript_message` (upstream lines 179-200). The
    /// oldest message past the cap is spooled, never silently discarded.
    fn enqueue(&mut self, session_id: &str, message: TranscriptMessage) {
        let evicted = {
            let pending = self.dirty.entry(session_id.to_owned()).or_default();
            pending.push_back(message);
            (pending.len() > self.max_pending).then(|| pending.pop_front()).flatten()
        };
        if let Some(evicted) = evicted {
            match spool_dropped_transcript_message(session_id, &evicted) {
                Some(path) => {
                    self.spooled_drop_sessions.insert(session_id.to_owned());
                    log::warn!(
                        "Session DB transcript pending queue full for {session_id} (cap={}); spooled oldest message to {} for replay after DB recovery",
                        self.max_pending,
                        path.display()
                    );
                }
                None => log::warn!(
                    "Session DB transcript pending queue full for {session_id} (cap={}); dropping oldest message to make room (on-disk spool unavailable)",
                    self.max_pending
                ),
            }
        }
    }

    /// PARITY: `_ack_head` in `_append_to_transcript_serialized` (lines
    /// 286-294). True when the queue drained.
    fn ack_head(&mut self, queue_session_id: &str, head: &TranscriptMessage) -> bool {
        let empty = if let Some(pending) = self.dirty.get_mut(queue_session_id) {
            if pending.front() == Some(head) {
                pending.pop_front();
            }
            pending.is_empty()
        } else {
            true
        };
        if empty {
            self.dirty.remove(queue_session_id);
            self.append_failures.remove(queue_session_id);
        }
        empty
    }

    /// PARITY: `_spool_stalled_backlog` (upstream lines 380-399).
    fn spool_stalled_backlog(&mut self, session_id: &str, queue_session_id: &str) -> usize {
        let Some(pending) = self.dirty.get_mut(queue_session_id) else {
            return 0;
        };
        let backlog: Vec<TranscriptMessage> = pending.iter().cloned().collect();
        let mut spooled = 0usize;
        for message in &backlog {
            if spool_dropped_transcript_message(session_id, message).is_none() {
                break;
            }
            spooled += 1;
        }
        if spooled > 0 {
            self.spooled_drop_sessions.insert(session_id.to_owned());
            let pending = self
                .dirty
                .get_mut(queue_session_id)
                .expect("queue existed above");
            for _ in 0..spooled {
                pending.pop_front();
            }
            if pending.is_empty() {
                self.dirty.remove(queue_session_id);
            }
        }
        spooled
    }

    /// PARITY: `_migrate_transcript_queue_to_child` (upstream lines
    /// 242-263). Older parent backlog precedes messages already on the child.
    fn migrate_queue_to_child(
        &mut self,
        session_id: &str,
        queue_session_id: &str,
        child_id: &str,
        msg: &TranscriptMessage,
    ) {
        let mut pending = self
            .dirty
            .remove(queue_session_id)
            .unwrap_or_default();
        if pending.front() == Some(msg) {
            pending.pop_front();
        }
        if !pending.is_empty() {
            let child_pending = self
                .dirty
                .remove(child_id)
                .unwrap_or_default();
            pending.extend(child_pending);
            self.dirty.insert(child_id.to_owned(), pending);
        }
        let previous = self.append_failures.remove(queue_session_id).unwrap_or(0);
        if previous > 0 {
            let current = self.append_failures.get(child_id).copied().unwrap_or(0);
            self.append_failures
                .insert(child_id.to_owned(), previous.max(current));
        }
        self.reroutes
            .insert(session_id.to_owned(), child_id.to_owned());
        self.owner_hints.remove(child_id);
    }
}

/// PARITY: `SessionTranscriptMixin` bound onto the gateway `SessionStore`.
pub struct TranscriptStore<P> {
    pub state: TranscriptState,
    pub entries: HashMap<String, RouteEntry>,
    pub persistence: Option<P>,
}

impl<P: TranscriptPersistence> TranscriptStore<P> {
    pub fn new(persistence: Option<P>) -> Self {
        Self {
            state: TranscriptState::default(),
            entries: HashMap::new(),
            persistence,
        }
    }

    fn persistence_for(&self, session_id: &str) -> Option<&P> {
        self.persistence
            .as_ref()
            .filter(|store| store.has_store(session_id))
    }

    /// PARITY: `_compression_tip_for_session_id` (upstream lines 110-120).
    pub fn compression_tip_for_session_id(&self, session_id: Option<&str>) -> Option<String> {
        let session_id = session_id?;
        let store = self.persistence_for(session_id)?;
        match store.lineage_tip(session_id) {
            Ok(Some(tip)) => Some(tip),
            Ok(None) | Err(_) => Some(session_id.to_owned()),
        }
    }

    /// PARITY: `_heal_compression_tip_locked` (upstream lines 122-134).
    fn heal_compression_tip_locked(
        &self,
        entry: &mut RouteEntry,
        original_session_id: &str,
        canonical_session_id: &str,
    ) -> bool {
        if original_session_id.is_empty()
            || canonical_session_id.is_empty()
            || entry.session_id != original_session_id
            || canonical_session_id == original_session_id
        {
            return false;
        }
        log::info!(
            "SessionStore healed compressed session mapping: {} -> {}",
            entry.session_id,
            canonical_session_id
        );
        entry.session_id = canonical_session_id.to_owned();
        true
    }

    /// PARITY: `advance_compression_session` (upstream lines 136-154).
    /// `None` means the route moved after the caller's snapshot — fail closed.
    pub fn advance_compression_session(
        &mut self,
        session_key: &str,
        expected_session_id: &str,
        target_session_id: &str,
    ) -> Option<RouteEntry> {
        if session_key.is_empty()
            || expected_session_id.is_empty()
            || target_session_id.is_empty()
        {
            return None;
        }
        let entry = self.entries.get_mut(session_key)?;
        if entry.session_id == target_session_id {
            return Some(entry.clone());
        }
        if !self.heal_compression_tip_locked(entry, expected_session_id, target_session_id) {
            return None;
        }
        // Upstream `_save()` persists routing bookkeeping in the owning store.
        Some(entry.clone())
    }

    /// PARITY: `append_to_transcript` (upstream lines 160-169). A session with
    /// no usable store is NOT skipped: it queues and counts like any other
    /// failed append so an unopenable state.db escalates and spools.
    pub fn append_to_transcript(
        &mut self,
        session_id: &str,
        message: TranscriptMessage,
        skip_db: bool,
    ) {
        if skip_db {
            return;
        }
        let routed = self.state.follow_reroutes(session_id);
        self.append_to_transcript_serialized(&routed, message);
    }

    fn append_message_raw(
        &mut self,
        session_id: &str,
        message: &TranscriptMessage,
    ) -> Result<(), AppendError> {
        let Some(store) = self.persistence.as_mut() else {
            return Err(AppendError::Other(format!(
                "no owning session store for {session_id}; deferring transcript write"
            )));
        };
        if !store.has_store(session_id) {
            return Err(AppendError::Other(format!(
                "no owning session store for {session_id}; deferring transcript write"
            )));
        }
        let row = transcript_append_kwargs(session_id, message, None);
        store.append_message(session_id, &row)
    }

    /// PARITY: `_live_compression_child` (upstream lines 229-240). The
    /// parent's owner handle resolves the tip; a by-id lookup would hit the
    /// ambient store before the child id is published.
    fn live_compression_child(&self, session_id: &str) -> Option<String> {
        let store = self.persistence_for(session_id)?;
        let tip = store.lineage_tip(session_id).ok().flatten()?;
        if tip == session_id {
            return None;
        }
        let row = store.get_session(&tip).ok().flatten()?;
        if row.ended_at.is_none() {
            Some(tip)
        } else {
            None
        }
    }

    /// PARITY: `_divert_transcript_after_db_replaced` (upstream lines
    /// 202-228). A replaced/quarantined handle cannot accept retries.
    fn divert_after_db_replaced(
        &mut self,
        session_id: &str,
        queue_session_id: &str,
        error: &AppendError,
    ) {
        log::error!(
            "Session DB refused further writes on this handle for {session_id} ({error}); stopping SQLite writes and diverting pending transcripts to the on-disk fallback"
        );
        let remaining = self
            .state
            .dirty
            .remove(queue_session_id)
            .unwrap_or_default();
        self.state.append_failures.remove(session_id);
        for message in &remaining {
            if spool_dropped_transcript_message(session_id, message).is_none() {
                log::warn!("pending fallback failed for replaced state.db transcript on {session_id}");
            }
        }
        let messages: Vec<TranscriptMessage> = remaining.into_iter().collect();
        if let Some(path) = divert_session_transcript_jsonl(session_id, &messages) {
            log::debug!("Diverted replaced state.db transcript to {}", path.display());
        } else {
            log::warn!("JSONL divert failed for replaced state.db transcript on {session_id}");
        }
    }

    /// PARITY: `_drain_spooled_drops` (upstream lines 401-433).
    fn drain_spooled(&mut self, session_id: &str) -> Result<(), AppendError> {
        if !self.state.spooled_drop_sessions.contains(session_id) {
            return Ok(());
        }
        let known_failing = self
            .state
            .append_failures
            .get(session_id)
            .copied()
            .unwrap_or(0)
            > 0;
        let (_replayed, remaining) = drain_transcript_spool(
            session_id,
            |message| self.append_message_raw(session_id, message),
            known_failing,
        );
        if remaining == 0 {
            self.state.spooled_drop_sessions.remove(session_id);
            Ok(())
        } else {
            Err(AppendError::Other(format!(
                "older spooled transcript rows for {session_id} still pending"
            )))
        }
    }

    /// PARITY: `_rebuild_fts_once` (upstream lines 472-498). The cooldown
    /// starts only when a store with FTS exists and an attempt is made.
    pub fn rebuild_fts_once(&mut self) -> bool {
        self.rebuild_fts_once_at(Instant::now())
    }

    pub fn rebuild_fts_once_at(&mut self, now: Instant) -> bool {
        if let Some(last) = self.state.last_fts_attempt {
            if now
                .checked_duration_since(last)
                .is_some_and(|elapsed| elapsed < self.state.fts_cooldown)
            {
                return false;
            }
        }
        let Some(store) = self.persistence.as_mut() else {
            return false;
        };
        if !store.full_text_search() {
            return false;
        }
        self.state.last_fts_attempt = Some(now);
        match store.rebuild_search_index() {
            Ok(rebuilt) => {
                if rebuilt > 0 {
                    log::warn!("Rebuilt {rebuilt} Session DB FTS index(es) after append corruption");
                }
                rebuilt > 0
            }
            Err(error) => {
                log::warn!("Session DB FTS rebuild failed: {error:?}");
                false
            }
        }
    }

    /// PARITY: `_append_to_transcript_serialized` (upstream lines 274-378).
    fn append_to_transcript_serialized(&mut self, session_id: &str, message: TranscriptMessage) {
        self.state.enqueue(session_id, message);
        let mut queue_session_id = session_id.to_owned();
        let mut active_session_id = session_id.to_owned();

        loop {
            let Some(msg) = self
                .state
                .dirty
                .get(&queue_session_id)
                .and_then(|pending| pending.front())
                .cloned()
            else {
                return;
            };

            let spool_exc = self.drain_spooled(&active_session_id).err();
            let outcome = match &spool_exc {
                Some(error) => Err(error.clone()),
                None => self.append_message_raw(&active_session_id, &msg),
            };

            match outcome {
                Ok(()) => {
                    let queue_empty = self.state.ack_head(&queue_session_id, &msg);
                    if queue_empty {
                        return;
                    }
                    continue;
                }
                Err(mut error) => {
                    if matches!(
                        error,
                        AppendError::StoreReplaced(_) | AppendError::StoreQuarantined(_)
                    ) {
                        self.divert_after_db_replaced(
                            &active_session_id,
                            &queue_session_id,
                            &error,
                        );
                        return;
                    }
                    if matches!(error, AppendError::CompressionClosed { .. }) {
                        if let Some(child_id) = self.live_compression_child(&active_session_id) {
                            match self.append_message_raw(&child_id, &msg) {
                                Ok(()) => {
                                    self.state.migrate_queue_to_child(
                                        &active_session_id,
                                        &queue_session_id,
                                        &child_id,
                                        &msg,
                                    );
                                    self.publish_transcript_reroute(&active_session_id, &child_id);
                                    queue_session_id = child_id.clone();
                                    active_session_id = child_id;
                                    if self
                                        .state
                                        .dirty
                                        .get(&queue_session_id)
                                        .is_none_or(|pending| pending.is_empty())
                                    {
                                        return;
                                    }
                                    continue;
                                }
                                Err(retry_error) => error = retry_error,
                            }
                        } else {
                            self.state.ack_head(&queue_session_id, &msg);
                            log::error!(
                                "Session DB transcript append rejected for compression-ended {active_session_id} with no unique live child; not retrying"
                            );
                            return;
                        }
                    }
                    if is_fts_corruption_error(&error) && self.rebuild_fts_once() {
                        if spool_exc.is_some() {
                            continue; // repair: replay the older spool before msg
                        }
                        match self.append_message_raw(&active_session_id, &msg) {
                            Ok(()) => {
                                self.state.ack_head(&queue_session_id, &msg);
                                continue;
                            }
                            Err(retry_error) => error = retry_error,
                        }
                    }
                    let failures = self
                        .state
                        .append_failures
                        .entry(active_session_id.clone())
                        .or_insert(0);
                    *failures += 1;
                    let failures = *failures;
                    let pending = self
                        .state
                        .dirty
                        .get(&queue_session_id)
                        .map_or(0, VecDeque::len);
                    if failures >= self.state.failure_escalation_threshold {
                        let spooled =
                            self.state.spool_stalled_backlog(&active_session_id, &queue_session_id);
                        log::error!(
                            "Session DB transcript append failed for {active_session_id} (failure_count={failures}, pending={pending}, spooled_to_disk={spooled}); session is stalled and needs operator attention: {error}"
                        );
                    } else {
                        log::warn!(
                            "Session DB transcript append failed for {active_session_id} (failure_count={failures}, pending={pending}); will retry: {error}"
                        );
                    }
                    return;
                }
            }
        }
    }

    /// PARITY: `_publish_transcript_reroute` (upstream lines 265-272).
    fn publish_transcript_reroute(&mut self, session_id: &str, child_id: &str) {
        for entry in self.entries.values_mut() {
            if entry.session_id == session_id {
                entry.session_id = child_id.to_owned();
            }
        }
        self.state.owner_hints.remove(child_id);
    }

    /// PARITY: `mark_spooled_drop_sessions` (upstream lines 435-441).
    pub fn mark_spooled_drop_sessions(&mut self, session_ids: &[String]) {
        if session_ids.is_empty() {
            return;
        }
        for session_id in session_ids {
            self.state.spooled_drop_sessions.insert(session_id.clone());
        }
    }

    /// PARITY: `_clear_dirty_transcript` (upstream lines 500-504).
    pub fn clear_dirty_transcript(&mut self, session_id: &str) {
        self.state.dirty.remove(session_id);
        self.state.append_failures.remove(session_id);
    }

    /// PARITY: `has_platform_message_id` (upstream lines 506-519).
    pub fn has_platform_message_id(&self, session_id: &str, platform_message_id: &str) -> bool {
        let Some(store) = self.persistence_for(session_id) else {
            return false;
        };
        store
            .has_platform_message_id(session_id, platform_message_id)
            .unwrap_or_else(|error| {
                log::debug!("has_platform_message_id lookup failed: {error:?}");
                false
            })
    }

    /// PARITY: `transcript_tail_role` (upstream lines 521-532).
    pub fn transcript_tail_role(&self, session_id: &str) -> Option<String> {
        let routed = self.state.follow_reroutes(session_id);
        let tip = self.compression_tip_for_session_id(Some(&routed))?;
        let store = self.persistence_for(&tip)?;
        store.latest_conversation_role(&tip).ok().flatten()
    }

    /// PARITY: `load_transcript` (upstream lines 651-674). Empty history is
    /// valid data; a failed canonical read must raise, never start from `[]`.
    pub fn load_transcript(
        &self,
        session_id: &str,
    ) -> Result<Vec<TranscriptMessage>, TranscriptReadError> {
        let routed = self.state.follow_reroutes(session_id);
        let Some(store) = self.persistence_for(&routed) else {
            return Ok(Vec::new());
        };
        let canonical = match store.lineage_tip(&routed) {
            Ok(Some(tip)) if !tip.is_empty() => tip,
            _ => routed.clone(),
        };
        let Some(store) = self.persistence_for(&canonical) else {
            return Ok(Vec::new());
        };
        match store.read_conversation(&canonical, true) {
            Ok(messages) => Ok(messages),
            Err(error) => {
                log::error!(
                    "Transcript read failed for session {canonical}; refusing to treat the conversation as empty: {error:?}"
                );
                Err(TranscriptReadError::new(canonical))
            }
        }
    }

    /// PARITY: `rewrite_transcript` (upstream lines 534-578). Destructive by
    /// default (deletes archived rows); `active_only` preserves them.
    pub fn rewrite_transcript(
        &mut self,
        session_id: &str,
        messages: &mut [TranscriptMessage],
        active_only: bool,
        reject_active_turn_lease: bool,
    ) -> bool {
        let Some(store) = self.persistence.as_mut() else {
            return true;
        };
        let mode = if active_only {
            ReplaceMode::PreserveExistingArchive
        } else {
            ReplaceMode::Destructive
        };
        let snapshot: Vec<TranscriptMessage> = messages.to_vec();
        let outcome = store.replace_transcript(session_id, &snapshot, mode, reject_active_turn_lease);
        let replaced = match outcome {
            Ok(replaced) => replaced,
            Err(error) => {
                log::debug!("Failed to rewrite transcript in DB: {error:?}");
                return false;
            }
        };
        for (message, row) in messages.iter_mut().zip(replaced.rows) {
            message.insert(
                "message_uid".to_owned(),
                row.message_uid
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            if let Some(uids) = row.tool_call_uids {
                message.insert("_tool_call_uids".to_owned(), uids);
            }
            if let Some(uid) = row.tool_call_uid {
                message.insert("_tool_call_uid".to_owned(), Value::String(uid));
            }
            message.insert("timestamp".to_owned(), row.timestamp);
            message.insert("_row_id".to_owned(), json!(row.id));
            if let Some(snapshot) = row.db_row_snapshot {
                message.insert("_db_row_snapshot".to_owned(), snapshot);
            }
        }
        self.clear_dirty_transcript(session_id);
        true
    }

    /// PARITY: `is_published_compression_child` (upstream lines 580-605).
    pub fn is_published_compression_child(
        &self,
        parent_session_id: &str,
        child_session_id: &str,
    ) -> bool {
        if parent_session_id.is_empty() || child_session_id.is_empty() {
            return false;
        }
        let Some(store) = self.persistence_for(parent_session_id) else {
            return false;
        };
        let Ok(Some(child)) = store.get_session(child_session_id) else {
            return false;
        };
        if child.parent_session_id.as_deref() != Some(parent_session_id)
            || !child.is_compression_child
        {
            return false;
        }
        matches!(store.active_watermark(child_session_id), Ok(Some(_)))
    }

    /// PARITY: `persist_rotated_compression_child` (upstream lines 607-612).
    pub fn persist_rotated_compression_child(
        &mut self,
        parent_session_id: &str,
        child_session_id: &str,
        messages: &mut [TranscriptMessage],
    ) -> bool {
        if self.is_published_compression_child(parent_session_id, child_session_id) {
            return true;
        }
        self.rewrite_transcript(child_session_id, messages, false, false)
    }

    /// PARITY: `has_input_owner` (upstream lines 614-635). Any read failure
    /// becomes a `TranscriptReadError` so callers refuse the input.
    pub fn has_input_owner(&self, session_id: &str, owner: &str) -> Result<bool, TranscriptReadError> {
        let current = self.state.follow_reroutes(session_id);
        let Some(store) = self.persistence_for(&current) else {
            return Err(TranscriptReadError::new(session_id));
        };
        let outcome = (|| -> Result<bool, PersistenceError> {
            let tip = store.lineage_tip(&current)?.unwrap_or(current.clone());
            let mut current = tip;
            let mut seen = HashSet::new();
            while !current.is_empty() && seen.insert(current.clone()) {
                if store.has_gateway_input_owner(&current, owner)? {
                    return Ok(true);
                }
                let Some(row) = store.get_session(&current)? else {
                    break;
                };
                if !row.is_compression_child {
                    break;
                }
                match row.parent_session_id {
                    Some(parent) => current = parent,
                    None => break,
                }
            }
            Ok(false)
        })();
        outcome.map_err(|_| TranscriptReadError::new(session_id))
    }

    /// PARITY: `live_input_row` (upstream lines 637-649).
    pub fn live_input_row(&self, session_id: &str, owner: &str) -> Option<(String, i64)> {
        let current = self.state.follow_reroutes(session_id);
        let store = self.persistence_for(&current)?;
        let current = store
            .lineage_tip(&current)
            .ok()
            .flatten()
            .filter(|tip| !tip.is_empty())
            .unwrap_or(current);
        let row_id = store.gateway_input_owner_row(&current, owner).ok()??;
        Some((current, row_id))
    }

    /// PARITY: `retain_refused_turn_for_display` (upstream lines 676-700).
    pub fn retain_refused_turn_for_display(
        &mut self,
        session_id: &str,
        notice: &str,
        boundary_row_id: Option<i64>,
    ) -> Option<Value> {
        let Some(store) = self.persistence.as_mut() else {
            return None;
        };
        let retained = store
            .retain_refused_turn_for_display(session_id, notice, boundary_row_id)
            .ok()?;
        if !retained {
            return None;
        }
        self.clear_dirty_transcript(session_id);
        Some(json!({"retained": true}))
    }

    /// PARITY: `rewind_session` (upstream lines 702-732). `n` clamps to the
    /// oldest user turn; a replay-policy `ValueError` propagates.
    pub fn rewind_session(
        &mut self,
        session_id: &str,
        n: i64,
        require_retryable_composite: bool,
    ) -> Result<Option<Value>, RewindError> {
        let Some(store) = self.persistence.as_mut() else {
            return Ok(None);
        };
        let outcome = store.rewind_user_turn(
            session_id,
            -n.max(1),
            require_retryable_composite,
            require_retryable_composite,
        );
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(RewindError::UnretryableCarrier(reason)) => {
                return Err(RewindError::UnretryableCarrier(reason))
            }
            Err(error) => {
                log::debug!("rewind_session: rewind failed: {error:?}");
                return Ok(None);
            }
        };
        self.clear_dirty_transcript(session_id);
        Ok(Some(json!({
            "rewound_count": outcome.rewound_count,
            "turns_undone": outcome.turns_undone,
            "target_text": outcome.live_text,
            "undo_since": undo_span_start(
                outcome.live_view.get("timestamp"),
                &[],
            ),
        })))
    }
}
