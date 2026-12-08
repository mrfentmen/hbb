//! Audit log for dashboard-auth events.
//!
//! PARITY: `hermes_cli/dashboard_auth/audit.py` @ a6d60ed (whole module,
//! lines 1-116). Profile-aware location: `$HERMES_HOME/logs/dashboard-auth.log`,
//! one JSON object per line. Token-like fields are stripped before
//! serialisation so refresh tokens / JWTs never reach disk. Field values are
//! bounded (256 chars, nested containers included) and the file rotates at
//! 5 MB with three numbered backups.
//!
//! Deliberately minimal dependency surface (hermes-constants + chrono only)
//! so it can be imported from middleware that loads early in startup.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use once_cell::sync::Lazy;
use serde_json::{json, Value};

use hermes_constants::get_hermes_home;

static WRITE_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

/// Field names that must never appear in the log raw. Any kwarg matching
/// these is silently dropped.
///
/// PARITY: `_REDACTED_FIELDS` (upstream lines 39-42).
const REDACTED_FIELDS: [&str; 9] = [
    "access_token",
    "refresh_token",
    "code",
    "code_verifier",
    "state",
    "ticket",
    "cookie",
    "Authorization",
    "authorization",
];

/// Longest string field kept verbatim; longer values are cut and marked.
///
/// PARITY: `_MAX_FIELD_LENGTH` / `_TRUNCATION_MARKER` (upstream lines 17-18).
const MAX_FIELD_LENGTH: usize = 256;
const TRUNCATION_MARKER: &str = "...[truncated]";

/// Size-based rotation matching the `agent.log` / `errors.log` convention:
/// 5 MB, three backups, stdlib `.1`/`.2`/`.3` naming.
///
/// PARITY: `_MAX_BYTES` / `_BACKUP_COUNT` (upstream lines 29-30).
const MAX_BYTES: usize = 5 * 1024 * 1024;
const BACKUP_COUNT: usize = 3;

/// Event types written to dashboard-auth.log. Values are the literal
/// `event` field on the JSON line.
///
/// PARITY: `AuditEvent` (upstream lines 45-66).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditEvent {
    LoginStart,
    LoginSuccess,
    LoginFailure,
    Logout,
    RefreshSuccess,
    RefreshFailure,
    Revoke,
    SessionVerifyFailure,
    SessionRejected,
    WsTicketMinted,
    WsTicketRejected,
    TokenAuthSuccess,
    TokenAuthFailure,
    /// A peer pass holder's control action forwarded by `/api/peer`.
    PeerControl,
    // RFC 8252 native-app (system-browser + loopback + PKCE) flow.
    NativeAuthorizeStart,
    NativeCodeIssued,
    NativeTokenSuccess,
    NativeTokenFailure,
}

impl AuditEvent {
    /// The literal `event` field value.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LoginStart => "login_start",
            Self::LoginSuccess => "login_success",
            Self::LoginFailure => "login_failure",
            Self::Logout => "logout",
            Self::RefreshSuccess => "refresh_success",
            Self::RefreshFailure => "refresh_failure",
            Self::Revoke => "revoke",
            Self::SessionVerifyFailure => "session_verify_failure",
            Self::SessionRejected => "session_rejected",
            Self::WsTicketMinted => "ws_ticket_minted",
            Self::WsTicketRejected => "ws_ticket_rejected",
            Self::TokenAuthSuccess => "token_auth_success",
            Self::TokenAuthFailure => "token_auth_failure",
            Self::PeerControl => "peer_control",
            Self::NativeAuthorizeStart => "native_authorize_start",
            Self::NativeCodeIssued => "native_code_issued",
            Self::NativeTokenSuccess => "native_token_success",
            Self::NativeTokenFailure => "native_token_failure",
        }
    }
}

/// `$HERMES_HOME/logs/dashboard-auth.log` — via `get_hermes_home()` so
/// profile overrides and the native-Windows `%LOCALAPPDATA%` fallback are
/// honored.
///
/// PARITY: `_resolve_log_path` (upstream lines 69-72).
pub fn resolve_log_path() -> PathBuf {
    get_hermes_home().join("logs").join("dashboard-auth.log")
}

/// Bound strings, including nested values; non-string scalars pass through.
///
/// PARITY: `_bounded_value` (upstream lines 75-85). Rust `Value` cannot hold a
/// non-JSON object, so the upstream `repr(value)` arm has no input here.
fn bounded_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), bounded_value(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(bounded_value).collect()),
        Value::String(text) if text.chars().count() > MAX_FIELD_LENGTH => {
            let keep = MAX_FIELD_LENGTH - TRUNCATION_MARKER.chars().count();
            let truncated: String = text.chars().take(keep).collect();
            Value::String(format!("{truncated}{TRUNCATION_MARKER}"))
        }
        other => other.clone(),
    }
}

/// Path of `dashboard-auth.log.<n>`.
fn rotated_path(path: &Path, suffix: usize) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("dashboard-auth.log");
    path.with_file_name(format!("{name}.{suffix}"))
}

/// Rotate once appending `pending_bytes` would reach the size cap. Caller
/// holds the write lock; rotation errors must not break the write path.
///
/// PARITY: `_rotate_if_needed` (upstream lines 88-104).
fn rotate_if_needed(path: &Path, pending_bytes: usize) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return; // missing/vanished mid-check; the append surfaces real errors
    };
    if metadata.len() as usize + pending_bytes < MAX_BYTES {
        return;
    }
    for i in (1..BACKUP_COUNT).rev() {
        let source = rotated_path(path, i);
        if source.exists() {
            let _ = std::fs::rename(&source, rotated_path(path, i + 1));
        }
    }
    let _ = std::fs::rename(path, rotated_path(path, 1));
}

/// Append one event to the audit log.
///
/// Token-like fields are dropped, values are bounded, the missing log
/// directory is created, and the file rotates at [`MAX_BYTES`]. Write
/// failures are logged at WARNING but never raise — auth must not fail
/// because the audit logger broke.
///
/// PARITY: `audit_log` (upstream lines 107-127). The timestamp is
/// timezone-aware UTC ISO-8601; the line is compact JSON
/// (`separators=(",", ":")`).
pub fn audit_log(event: AuditEvent, fields: &[(&str, Value)]) {
    let mut entry = serde_json::Map::new();
    entry.insert(
        "ts".to_string(),
        json!(Utc::now().format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()),
    );
    entry.insert("event".to_string(), json!(event.as_str()));
    for (key, value) in fields {
        if REDACTED_FIELDS.contains(key) {
            continue;
        }
        entry.insert((*key).to_string(), bounded_value(value));
    }
    let line = serde_json::to_string(&Value::Object(entry)).unwrap_or_default() + "\n";
    let path = resolve_log_path();
    let result = (|| -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rotate_if_needed(&path, line.len());
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(line.as_bytes())
    })();
    if let Err(error) = result {
        log::warn!("dashboard-auth audit log write failed: {error}");
    }
}
