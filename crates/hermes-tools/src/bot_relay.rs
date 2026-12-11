//! Bot Mode cross-connection relay — connections ARE the peer set.
//!
//! PARITY: `tools/bot_relay.py` @ a6d60ed (34 LOC shim, status missing) which
//! forwards to `bots/relay.py` @ a6d60ed (671 LOC). This module ports the
//! target `bots.relay` behavior; the leaf name `bot_relay` follows the
//! inventory key `tools.bot_relay`.
//!
//! Gateway-side half of the relay: plain file plumbing under
//! `<root>/bot_relay/` — `roster.json` (union roster of agents on OTHER
//! connections), `outbox/` (envelopes queued by `message_agent`), `claimed/`
//! (drained envelopes replayed until their reply lands), `replies/` (one JSON
//! per envelope). Public helpers never raise on corrupt input, except
//! `enqueue_envelope` → `EnvelopeRefusedError` when the target is definitively
//! offline (fail fast instead of queueing a DM nobody will drain) and
//! `write_reply` → `Err` on a malformed envelope id.
//!
//! DOCUMENTED SEAMS (same names as in module docs):
//! - `bot_mode.turn_wait_seconds` / `bot_mode.envelope_ttl_seconds` config:
//!   upstream reads `hermes_cli.config` lazily at call time; `hermes-tools`
//!   cannot import the CLI crate, so `turn_wait_seconds()` and
//!   `envelope_ttl_seconds()` return the upstream fallbacks
//!   (`TURN_WAIT_SECONDS_FALLBACK` / `DEFAULT_ENVELOPE_TTL_SECONDS`). The CLI
//!   overlay lives above this crate.
//! - `classify_agent_error`: upstream `write_reply` classifies `error` via
//!   `bots.failure_reasons` (full provider taxonomy). This crate keeps a
//!   minimal subset (429/rate-limit → `provider_rate_limit`, else `unknown`);
//!   the closed vocabulary lives in `bots.failure_reasons` / the future
//!   `bot_failure_reasons` port. Explicit `reason` is always kept verbatim.
//! - `waiter_command`: upstream resolves the runner via
//!   `bots.dm_delivery.runner_script()` and the interpreter via
//!   `sys.executable`. The caller supplies `runner_script` here; the
//!   interpreter is `python3`. Roster fields ride as argv (never source text).
//! - `delivery_env` / session-env stripping / `_hermes_cli` / multiplex
//!   secret-scope overlays: these need `gateway.session_context`,
//!   `terminal_backends.local.served_profile_child_env`, `agent.secret_scope`
//!   and `hermes_cli._startup_fast`, none of which belong in `hermes-tools`.
//!   They are omitted; the recipient-turn author helpers that are pure
//!   (`bot_author_id`, `delivery_turn_author`, `relaying_principal_author`,
//!   `DeliveryAuthor`) are ported.
//! - File whitespace: upstream writes compact/sorted JSON; this crate writes
//!   via `atomic_json_write` (mode 0o600). Only the roundtrip is pinned, never
//!   the bytes.
//! - Envelope ids: upstream `uuid4().hex`; this crate hashes
//!   (time-nanos, pid, counter) with SHA-256 and keeps 32 hex chars — same
//!   shape (`^[0-9a-f]{32}$`), unique per call, no new dependency.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hermes_utils::atomic::atomic_json_write;
use hermes_utils::files::unlink_files_older_than;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const RELAY_DIR_NAME: &str = "bot_relay";
pub const ROSTER_FILE: &str = "roster.json";
pub const OUTBOX_DIR: &str = "outbox";
pub const CLAIMED_DIR: &str = "claimed";
pub const REPLIES_DIR: &str = "replies";
pub const LOCKS_DIR: &str = "locks";

pub const TURN_WAIT_SECONDS_FALLBACK: u64 = 120;
pub const DEFAULT_ENVELOPE_TTL_SECONDS: i64 = 900;
pub const TURN_ATTEMPT_TIMEOUT_SECONDS: u64 = 600;
pub const TURN_MAX_ATTEMPTS: u64 = 2;
pub const DESKTOP_DELIVER_SETTLEMENT_MARGIN_SECONDS: u64 = 180;
pub const DESKTOP_DELIVER_TIMEOUT_SECONDS: u64 = TURN_WAIT_SECONDS_FALLBACK
    + TURN_ATTEMPT_TIMEOUT_SECONDS * TURN_MAX_ATTEMPTS
    + DESKTOP_DELIVER_SETTLEMENT_MARGIN_SECONDS;
pub const REOFFER_AFTER_SECONDS: u64 =
    DESKTOP_DELIVER_TIMEOUT_SECONDS + 60;
pub const REPLY_WAIT_SECONDS: u64 =
    REOFFER_AFTER_SECONDS + DESKTOP_DELIVER_TIMEOUT_SECONDS + 60;
pub const STALE_AFTER_SECONDS: f64 = 6.0 * 3600.0;
pub const ROSTER_FRESH_SECONDS: f64 = 600.0;

/// Stable refusal codes carried alongside relay errors.
pub const RUNTIME_OFFLINE: &str = "runtime_offline";
pub const QUEUED_EXPIRED: &str = "queued_expired";
pub const DELIVERY_TIMEOUT: &str = "delivery_timeout";
pub const TARGET_BUSY: &str = "target_busy";
pub const UNKNOWN: &str = "unknown";
/// Minimal local classifier code (subset of `bots.failure_reasons`).
pub const PROVIDER_RATE_LIMIT: &str = "provider_rate_limit";

// ── handles ────────────────────────────────────────────────────────────────

/// Upstream `_HANDLE_RE = ^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$`.
pub fn is_valid_handle(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 {
        return false;
    }
    if !b[0].is_ascii_alphanumeric() {
        return false;
    }
    b.iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

/// Upstream envelope-id shape `^[0-9a-f]{32}$`.
pub fn is_valid_envelope_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 32
        && b.iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

/// Upstream `re.sub(r"[^a-z0-9_-]+", "-", name.lower()).strip("-")`.
fn slugify(value: &str) -> String {
    let lower = value.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut last_dash = true;
    for ch in lower.chars() {
        if matches!(ch, 'a'..='z' | '0'..='9' | '_' | '-') {
            out.push(ch);
            last_dash = ch == '-';
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// Upstream `re.sub(r"[^a-z0-9_-]+", "", name.lower())`.
fn collapsed(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|ch| matches!(ch, 'a'..='z' | '0'..='9' | '_' | '-'))
        .collect()
}

fn is_alias_form(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || !b[0].is_ascii_lowercase() && !b[0].is_ascii_digit() {
        return false;
    }
    b.iter()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

fn reserved_alias(s: &str) -> bool {
    matches!(s, "all" | "everyone" | "user" | "default" | "hermes")
}

/// Lower-cased mention forms of a friendly name, mirroring the Desktop's
/// `mentionNameForms`: slugified and collapsed. Reserved tokens dropped.
pub fn alias_forms(value: &str) -> HashSet<String> {
    let name = value.trim().to_lowercase();
    let mut out = HashSet::new();
    for form in [slugify(&name), collapsed(&name)] {
        if !form.is_empty() && is_alias_form(&form) && !reserved_alias(&form) {
            out.insert(form);
        }
    }
    out
}

// ── roster ─────────────────────────────────────────────────────────────────

/// Validated, minimal roster row. Rows come from the Desktop over RPC —
/// treated as untrusted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterRow {
    pub profile: String,
    pub handle: String,
    pub connection_id: String,
    pub connection_label: String,
    pub title: String,
    pub description: String,
    pub online: Option<bool>,
}

/// Upstream `_normalize_roster_row`.
pub fn normalize_roster_row(row: &Value) -> Option<RosterRow> {
    let obj = row.as_object()?;
    let get_str = |key: &str| -> String {
        obj.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let profile = get_str("profile");
    let raw_handle = get_str("handle");
    let bare = raw_handle.trim_start_matches('@').trim().to_string();
    let handle = if bare.is_empty() {
        if profile == "default" {
            "hermes".to_string()
        } else {
            profile.clone()
        }
    } else {
        bare
    };
    let connection_id = get_str("connection_id");
    if profile.is_empty() || connection_id.is_empty() {
        return None;
    }
    if !(is_valid_handle(&handle)
        && is_valid_handle(&profile)
        && is_valid_handle(&connection_id))
    {
        return None;
    }
    let connection_label = truncate_chars(get_str("connection_label").as_str(), 80);
    let title = truncate_chars(get_str("title").as_str(), 120);
    let collapsed_desc = get_str("description")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let description = truncate_chars(collapsed_desc.as_str(), 160);
    let online = obj.get("online").and_then(|v| v.as_bool());
    Some(RosterRow {
        profile,
        handle,
        connection_id,
        connection_label,
        title,
        description,
        online,
    })
}

fn roster_row_to_value(row: &RosterRow) -> Value {
    let mut v = json!({
        "profile": row.profile,
        "handle": row.handle,
        "connection_id": row.connection_id,
        "connection_label": row.connection_label,
        "title": row.title,
        "description": row.description,
    });
    if let Some(online) = row.online {
        v["online"] = json!(online);
    }
    v
}

pub fn relay_root(root: &Path) -> PathBuf {
    root.join(RELAY_DIR_NAME)
}

/// Create `outbox/`, `claimed/`, `replies/` under the relay root. Best-effort
/// (mirrors `save_all` in `mcp_schema_cache`); callers verify via reads.
pub fn ensure_dirs(root: &Path) -> PathBuf {
    let base = relay_root(root);
    for sub in [OUTBOX_DIR, CLAIMED_DIR, REPLIES_DIR] {
        let _ = fs::create_dir_all(base.join(sub));
    }
    base
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn mtime_secs(path: &Path) -> Option<f64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs_f64())
}

fn read_json_value(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    serde_json::from_str(stripped).ok()
}

fn atomic_write(path: &Path, value: &Value) {
    let _ = atomic_json_write(path, value, 0, Some(0o600), false);
}

/// Atomically persist the Desktop-pushed remote roster. Returns validated
/// row count (deduplicated by `(connection_id, profile)`, sorted).
pub fn write_remote_roster(root: &Path, rows: &[Value]) -> usize {
    let base = ensure_dirs(root);
    let mut by_key: BTreeMap<(String, String), RosterRow> = BTreeMap::new();
    for row in rows {
        if let Some(norm) = normalize_roster_row(row) {
            by_key
                .entry((norm.connection_id.clone(), norm.profile.clone()))
                .or_insert(norm);
        }
    }
    let cleaned: Vec<RosterRow> = by_key.into_values().collect();
    let agents: Vec<Value> = cleaned.iter().map(roster_row_to_value).collect();
    atomic_write(
        &base.join(ROSTER_FILE),
        &json!({"agents": agents, "updated_at": now_secs()}),
    );
    cleaned.len()
}

/// The current remote roster (possibly empty). Never raises.
pub fn read_remote_roster(root: &Path) -> Vec<RosterRow> {
    let raw = match read_json_value(&relay_root(root).join(ROSTER_FILE)) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let Some(agents) = raw.get("agents").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    agents
        .iter()
        .filter_map(normalize_roster_row)
        .collect()
}

// ── resolution ─────────────────────────────────────────────────────────────

/// Lower-cased routing ids of a roster row.
pub fn target_ids(row: &RosterRow) -> HashSet<String> {
    HashSet::from([row.handle.to_lowercase(), row.profile.to_lowercase()])
}

/// Every lower-cased bare form addressing `row`: routing ids plus the Bot Mode
/// title's mention slugs.
pub fn target_aliases(row: &RosterRow) -> HashSet<String> {
    let mut out = target_ids(row);
    for form in alias_forms(&row.title) {
        out.insert(form);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveOutcome {
    Found(RosterRow),
    Ambiguous,
    Missing,
}

/// Matched row for a bare handle/profile/title slug (unique across
/// connections) or `<handle|profile|title-slug>@<connection-id>`;
/// `Ambiguous` for a bare form on several connections; `Missing` otherwise.
/// An exact handle/profile match beats a title slug.
pub fn resolve_remote_target(raw_target: &str, roster: &[RosterRow]) -> ResolveOutcome {
    let s = raw_target.trim().trim_start_matches('@');
    if s.is_empty() {
        return ResolveOutcome::Missing;
    }
    let (want_raw, conn_raw, has_at) = match s.find('@') {
        Some(idx) => (&s[..idx], &s[idx + 1..], true),
        None => (s, "", false),
    };
    let want = want_raw.trim();
    let conn = conn_raw.trim();
    if want.is_empty() || (has_at && conn.is_empty()) {
        return ResolveOutcome::Missing;
    }
    let want = want.to_lowercase();
    let conn = conn.to_lowercase();
    let rows: Vec<&RosterRow> = roster
        .iter()
        .filter(|r| conn.is_empty() || r.connection_id.to_lowercase() == conn)
        .collect();
    let mut matches: Vec<&RosterRow> = rows
        .iter()
        .filter(|r| target_ids(r).contains(&want))
        .copied()
        .collect();
    if matches.is_empty() {
        matches = rows
            .iter()
            .filter(|r| target_aliases(r).contains(&want))
            .copied()
            .collect();
    }
    match matches.len() {
        0 => ResolveOutcome::Missing,
        1 => ResolveOutcome::Found(matches[0].clone()),
        _ => ResolveOutcome::Ambiguous,
    }
}

/// The Bot Mode title's slug form (`"CoS Bot"` → `cos-bot`); "" when empty,
/// reserved, or not a valid handle.
pub fn title_slug(row: &RosterRow) -> String {
    let slug = slugify(&row.title);
    if slug.is_empty() {
        return String::new();
    }
    if alias_forms(&row.title).contains(&slug) {
        slug
    } else {
        String::new()
    }
}

/// One unambiguous target string per row, shortest first: the bare handle
/// when no other remote row and no LOCAL profile answers to it; else the
/// title slug under the same test; else `handle@connection`.
pub fn remote_target_forms(
    roster: &[RosterRow],
    local_taken: &HashSet<String>,
) -> Vec<String> {
    let taken: HashSet<String> = local_taken.iter().map(|s| s.to_lowercase()).collect();
    let mut id_claims: HashMap<String, usize> = HashMap::new();
    let mut alias_claims: HashMap<String, usize> = HashMap::new();
    for row in roster {
        for form in target_ids(row) {
            *id_claims.entry(form).or_insert(0) += 1;
        }
        for form in target_aliases(row) {
            *alias_claims.entry(form).or_insert(0) += 1;
        }
    }
    roster
        .iter()
        .map(|row| {
            for (candidate, claims) in [
                (row.handle.clone(), &id_claims),
                (title_slug(row), &alias_claims),
            ] {
                if candidate.is_empty() {
                    continue;
                }
                let lower = candidate.to_lowercase();
                if !taken.contains(&lower) && claims.get(&lower) == Some(&1) {
                    return candidate;
                }
            }
            format!("{}@{}", row.handle, row.connection_id)
        })
        .collect()
}

const SENDER_PREFIX: &str = "Message from \u{1f916} ";

/// Rewrite a relayed DM's `Message from … (@handle):` stamp so the handle is
/// the form THIS gateway can reply to. A relayed `@hermes` is another
/// machine's default — left bare, a reply lands on the recipient's own
/// default (#103731).
pub fn qualify_sender_stamp(
    message: &str,
    from_handle: &str,
    from_connection: &str,
    roster: &[RosterRow],
    local_taken: &HashSet<String>,
) -> String {
    let handle = from_handle.trim().trim_start_matches('@').trim();
    let conn = from_connection.trim();
    if !message.starts_with(SENDER_PREFIX)
        || conn.is_empty()
        || !is_valid_handle(handle)
        || !is_valid_handle(conn)
    {
        return message.to_string();
    }
    let Some(at) = message.find(" (@") else {
        return message.to_string();
    };
    let group1 = &message[..at + 3];
    let after = &message[at + 3..];
    let Some(close) = after.find("): ") else {
        return message.to_string();
    };
    let rest = &after[close + 3..];
    let forms = remote_target_forms(roster, local_taken);
    let mut by_key: HashMap<(String, String), String> = HashMap::new();
    for (row, form) in roster.iter().zip(forms.iter()) {
        by_key.insert(
            (
                row.connection_id.to_lowercase(),
                row.handle.to_lowercase(),
            ),
            form.clone(),
        );
    }
    let form = by_key
        .get(&(conn.to_lowercase(), handle.to_lowercase()))
        .cloned()
        .unwrap_or_else(|| format!("{handle}@{conn}"));
    format!("{group1}{form}): {rest}")
}

// ── envelopes ──────────────────────────────────────────────────────────────

/// `enqueue_envelope` refusal (nothing written); `reason` is the stable
/// machine code, the message is human text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvelopeRefusedError {
    pub reason: String,
    pub message: String,
}

impl EnvelopeRefusedError {
    pub fn new(reason: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            message: message.into(),
        }
    }

    pub fn runtime_offline(message: impl Into<String>) -> Self {
        Self::new(RUNTIME_OFFLINE, message)
    }
}

impl std::fmt::Display for EnvelopeRefusedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EnvelopeRefusedError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub id: String,
    pub created_at: i64,
    pub canonical_delivery_v1: bool,
    pub from_profile: String,
    pub from_handle: String,
    pub target_connection: String,
    pub target_profile: String,
    pub target_handle: String,
    pub message: String,
}

impl Envelope {
    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "created_at": self.created_at,
            "canonical_delivery_v1": self.canonical_delivery_v1,
            "from_profile": self.from_profile,
            "from_handle": self.from_handle,
            "target_connection": self.target_connection,
            "target_profile": self.target_profile,
            "target_handle": self.target_handle,
            "message": self.message,
        })
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            id: obj.get("id")?.as_str()?.to_string(),
            created_at: obj
                .get("created_at")
                .and_then(|n| n.as_i64().or_else(|| n.as_u64().map(|u| u as i64)))
                .unwrap_or(0),
            canonical_delivery_v1: obj
                .get("canonical_delivery_v1")
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            from_profile: obj
                .get("from_profile")?
                .as_str()?
                .to_string(),
            from_handle: obj.get("from_handle")?.as_str()?.to_string(),
            target_connection: obj.get("target_connection")?.as_str()?.to_string(),
            target_profile: obj.get("target_profile")?.as_str()?.to_string(),
            target_handle: obj.get("target_handle")?.as_str()?.to_string(),
            message: obj.get("message")?.as_str()?.to_string(),
        })
    }
}

static ENVELOPE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_envelope_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ctr = ENVELOPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let mut h = Sha256::new();
    h.update(nanos.to_le_bytes());
    h.update(pid.to_le_bytes());
    h.update(ctr.to_le_bytes());
    let digest = h.finalize();
    let mut s = String::with_capacity(32);
    for b in digest.iter().take(16) {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Configured drain TTL (`bot_mode.envelope_ttl_seconds`); seam returns the
/// upstream fallback (CLI overlay lives above this crate). `0`/negative
/// disables expiry.
pub fn envelope_ttl_seconds() -> i64 {
    DEFAULT_ENVELOPE_TTL_SECONDS
}

/// Wait budget for a queued delivery turn (config seam; fallback).
pub fn turn_wait_seconds() -> f64 {
    TURN_WAIT_SECONDS_FALLBACK as f64
}

/// Tri-state liveness: True / False / None (unknown → callers fail open).
/// Offline = explicit `online: false` or ABSENT from a *fresh* roster.
pub fn target_liveness(root: &Path, target: &RosterRow) -> Option<bool> {
    let roster_path = relay_root(root).join(ROSTER_FILE);
    let age = now_secs_f64() - mtime_secs(&roster_path)?;
    let roster = if age <= ROSTER_FRESH_SECONDS {
        read_remote_roster(root)
    } else {
        Vec::new()
    };
    if roster.is_empty() {
        return None;
    }
    let row = roster.iter().find(|r| {
        r.connection_id == target.connection_id && r.profile == target.profile
    });
    let row = match row {
        Some(r) => r,
        None => return Some(false),
    };
    match row {
        r if r.online == Some(false) => Some(false),
        r if r.online == Some(true) => Some(true),
        _ => None,
    }
}

/// Queue a cross-connection DM for the Desktop relay. Raises
/// `EnvelopeRefusedError` (`runtime_offline`) without writing when the target
/// is definitively offline; unknown liveness enqueues (fail open).
pub fn enqueue_envelope(
    root: &Path,
    target: &RosterRow,
    message: &str,
    sender_profile: &str,
    sender_handle: &str,
) -> Result<Envelope, EnvelopeRefusedError> {
    if target_liveness(root, target) == Some(false) {
        let handle = if target.handle.is_empty() {
            if target.profile.is_empty() {
                "?"
            } else {
                target.profile.as_str()
            }
        } else {
            target.handle.as_str()
        };
        let conn = if target.connection_label.is_empty() {
            if target.connection_id.is_empty() {
                "?"
            } else {
                target.connection_id.as_str()
            }
        } else {
            target.connection_label.as_str()
        };
        return Err(EnvelopeRefusedError::runtime_offline(format!(
            "@{handle} on {conn} is offline right now — the message was NOT queued. \
             Try again once that machine reconnects to the Desktop."
        )));
    }
    let base = ensure_dirs(root);
    let envelope = Envelope {
        id: new_envelope_id(),
        created_at: now_secs(),
        canonical_delivery_v1: true,
        from_profile: sender_profile.to_string(),
        from_handle: sender_handle.to_string(),
        target_connection: target.connection_id.clone(),
        target_profile: target.profile.clone(),
        target_handle: target.handle.clone(),
        message: message.to_string(),
    };
    atomic_write(
        &base.join(OUTBOX_DIR).join(format!("{}.json", envelope.id)),
        &envelope.to_value(),
    );
    Ok(envelope)
}

fn cmp_queued(a: &(f64, String), b: &(f64, String)) -> std::cmp::Ordering {
    a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
}

fn queued_at(path: &Path) -> (f64, String) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    match mtime_secs(path) {
        Some(t) => (t, name),
        None => (0.0, name),
    }
}

fn glob_json(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if path.is_file() {
            out.push(path);
        }
    }
    out
}

/// Minimal subset of `bots.failure_reasons.classify_agent_error` for reply
/// bookkeeping (explicit `reason` always wins; full taxonomy omitted, see
/// module docs).
fn classify_agent_error(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if lower.contains("429") || lower.contains("rate limit") || lower.contains("rate_limit") {
        PROVIDER_RATE_LIMIT
    } else {
        UNKNOWN
    }
}

/// Persist the relayed reply (or delivery error). Idempotent by envelope id —
/// the first settled reply stands. `reason` is classified from `error` when
/// omitted.
pub fn write_reply(
    root: &Path,
    envelope_id: &str,
    reply: &str,
    error: &str,
    reason: &str,
) -> Result<PathBuf, String> {
    let base = ensure_dirs(root);
    if !is_valid_envelope_id(envelope_id.trim()) {
        return Err(format!("invalid envelope id: {envelope_id:?}"));
    }
    let safe = envelope_id.trim().to_string();
    let path = base.join(REPLIES_DIR).join(format!("{safe}.json"));
    if path.exists() {
        return Ok(path);
    }
    let code = if reason.is_empty() && !error.is_empty() {
        classify_agent_error(error).to_string()
    } else {
        reason.to_string()
    };
    atomic_write(
        &path,
        &json!({
            "id": safe,
            "at": now_secs(),
            "reply": reply,
            "error": error,
            "reason": code,
        }),
    );
    Ok(path)
}

fn expire_if_stale(root: &Path, path: &Path, ttl: f64, now: f64) -> bool {
    let Some(env) = read_json_value(path) else {
        return false;
    };
    if !env.is_object() {
        return false;
    }
    let created = env
        .get("created_at")
        .and_then(|n| n.as_i64().map(|v| v as f64).or_else(|| n.as_u64().map(|v| v as f64)))
        .unwrap_or_else(|| mtime_secs(path).unwrap_or(now));
    if now - created <= ttl {
        return false;
    }
    let id = env
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let target_handle = env
        .get("target_handle")
        .and_then(|v| v.as_str())
        .unwrap_or("?");
    let target_conn = env
        .get("target_connection")
        .and_then(|v| v.as_str())
        .unwrap_or("?");
    if !id.is_empty() {
        let ttl_int = ttl as i64;
        let _ = write_reply(
            root,
            &id,
            "",
            &format!(
                "queued message to @{target_handle} on {target_conn} expired after \
                 {ttl_int}s waiting for the Desktop to drain it — it was NOT delivered. \
                 Resend once the Desktop reconnects."
            ),
            QUEUED_EXPIRED,
        );
    }
    true
}

/// Drain the outbox (rename → claimed/ so a second drain can't double-deliver).
/// TTL-expired envelopes get a `queued_expired` reply and are removed instead.
/// Oldest first: the claim IS the delivery order.
pub fn claim_pending_envelopes(root: &Path) -> Vec<Envelope> {
    claim_pending_envelopes_with_ttl(root, envelope_ttl_seconds())
}

/// `claim_pending_envelopes` with an explicit drain TTL. `0`/negative disables
/// expiry. Test seam for the `bot_mode.envelope_ttl_seconds` overlay that
/// lives above this crate.
pub fn claim_pending_envelopes_with_ttl(root: &Path, ttl_secs: i64) -> Vec<Envelope> {
    let base = ensure_dirs(root);
    sweep_stale(&base, None);
    let ttl = ttl_secs as f64;
    let now = now_secs_f64();
    let mut out: Vec<((f64, String), Envelope)> = Vec::new();
    let mut paths = glob_json(&base.join(OUTBOX_DIR));
    paths.sort_by(|a, b| cmp_queued(&queued_at(a), &queued_at(b)));
    for path in paths {
        if ttl > 0.0 && expire_if_stale(root, &path, ttl, now) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let order = queued_at(&path);
        let Some(name) = path.file_name().map(|n| n.to_owned()) else {
            continue;
        };
        let claimed = base.join(CLAIMED_DIR).join(&name);
        if fs::rename(&path, &claimed).is_err() {
            continue;
        }
        let Some(value) = read_json_value(&claimed) else {
            continue;
        };
        let Some(envelope) = Envelope::from_value(&value) else {
            continue;
        };
        out.push((order, envelope));
    }
    let seen: HashSet<String> = out.iter().map(|(_, e)| e.id.clone()).collect();
    out.extend(replay_unanswered(root, &base, &seen, now));
    out.sort_by(|a, b| cmp_queued(&a.0, &b.0));
    out.into_iter().map(|(_, e)| e).collect()
}

fn replay_unanswered(
    root: &Path,
    base: &Path,
    seen: &HashSet<String>,
    now: f64,
) -> Vec<((f64, String), Envelope)> {
    let mut out = Vec::new();
    let mut paths = glob_json(&base.join(CLAIMED_DIR));
    paths.sort_by(|a, b| cmp_queued(&queued_at(a), &queued_at(b)));
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if base.join(REPLIES_DIR).join(name).exists() {
            continue;
        }
        let Some(value) = read_json_value(&path) else {
            continue;
        };
        let Some(envelope) = Envelope::from_value(&value) else {
            continue;
        };
        if seen.contains(&envelope.id) {
            continue;
        }
        let label = format!(
            "@{} on {}",
            envelope.target_handle, envelope.target_connection
        );
        if !envelope.canonical_delivery_v1 {
            settle_pre_upgrade_claim(root, &path, &envelope.id, &label, now);
            continue;
        }
        let created = if envelope.created_at != 0 {
            envelope.created_at as f64
        } else {
            mtime_secs(&path).unwrap_or(now)
        };
        if now - created > REPLY_WAIT_SECONDS as f64 {
            let _ = write_reply(
                root,
                &envelope.id,
                "",
                &format!(
                    "no reply from {label} within {}s of sending — the Desktop picked \
                     the message up but never reported a delivery. It will not be retried; \
                     resend if it matters.",
                    REPLY_WAIT_SECONDS
                ),
                DELIVERY_TIMEOUT,
            );
            continue;
        }
        out.push((queued_at(&path), envelope));
    }
    out
}

fn settle_pre_upgrade_claim(
    root: &Path,
    path: &Path,
    env_id: &str,
    label: &str,
    now: f64,
) {
    let claimed_at = mtime_secs(path).unwrap_or(now);
    if now - claimed_at < REOFFER_AFTER_SECONDS as f64 {
        return;
    }
    let _ = write_reply(
        root,
        env_id,
        "",
        &format!(
            "the message to {label} was picked up before this gateway was upgraded and its \
             delivery was never reported — it may or may not have been delivered. It will \
             not be retried; check with the recipient before resending."
        ),
        UNKNOWN,
    );
}

fn sweep_stale(base: &Path, now: Option<f64>) -> u64 {
    [CLAIMED_DIR, REPLIES_DIR, OUTBOX_DIR]
        .iter()
        .map(|sub| unlink_files_older_than(&base.join(sub), "*.json", STALE_AFTER_SECONDS, now))
        .sum()
}

/// Hourly sweep of stale relay artifacts (DM plaintext). `max_age_hours` is
/// accepted for `cleanup_*_cache` signature parity and ignored.
pub fn cleanup_bot_relay_artifacts() -> u64 {
    cleanup_bot_relay_artifacts_in(&default_relay_base())
}

/// Sweep a test root's relay dir. Test seam: the no-arg entry above uses the
/// process home and cannot be pointed at a temp dir.
pub fn cleanup_bot_relay_artifacts_at(root: &Path) -> u64 {
    cleanup_bot_relay_artifacts_in(&relay_root(root))
}

fn default_relay_base() -> PathBuf {
    let home = hermes_constants::home::get_process_hermes_home();
    hermes_root_for_home(&home).join(RELAY_DIR_NAME)
}

/// Root `~/.hermes` for both the default profile and named profiles.
pub fn hermes_root_for_home(home: &Path) -> PathBuf {
    if home.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("profiles") {
        if let Some(grand) = home.parent().and_then(|p| p.parent()) {
            return grand.to_path_buf();
        }
    }
    home.to_path_buf()
}

fn cleanup_bot_relay_artifacts_in(base: &Path) -> u64 {
    if !base.is_dir() {
        return 0;
    }
    [CLAIMED_DIR, REPLIES_DIR, OUTBOX_DIR]
        .iter()
        .map(|sub| {
            unlink_files_older_than(&base.join(sub), "*.json", STALE_AFTER_SECONDS, None)
        })
        .sum()
}

// ── waiter ─────────────────────────────────────────────────────────────────

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&c))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Shell command that blocks until the reply file appears, then prints it.
/// Roster fields ride as argv (quoted), never as source text. The caller
/// supplies the `bots/dm_delivery.py` runner script path.
pub fn waiter_command(
    root: &Path,
    envelope_id: &str,
    target_handle: &str,
    target_connection: &str,
    runner_script: &str,
) -> String {
    let reply_path = relay_root(root)
        .join(REPLIES_DIR)
        .join(format!("{envelope_id}.json"));
    let label = format!("@{target_handle} on {target_connection}");
    let mut argv = vec![
        "python3".to_string(),
        runner_script.to_string(),
        "--wait-reply".to_string(),
        reply_path.to_string_lossy().into_owned(),
        label,
        REPLY_WAIT_SECONDS.to_string(),
    ];
    if cfg!(windows) {
        argv = argv.iter().map(|p| p.replace('\\', "/")).collect();
    }
    argv.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" ")
}

// ── turn author ────────────────────────────────────────────────────────────

/// `bot:<profile>` for a bot on the recipient's own install,
/// `bot:<origin>/<profile>` for one on another install.
pub fn bot_author_id(profile: &str, origin: &str) -> String {
    let origin = origin.trim();
    if origin.is_empty() {
        format!("bot:{profile}")
    } else {
        format!("bot:{origin}/{profile}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnAuthor {
    pub id: String,
    pub name: String,
    pub is_bot: bool,
}

/// The author of a relayed DM's recipient turn. None when the envelope names
/// no sender. A relayed DM always comes from another gateway, so the id
/// carries the Desktop's id for the sender's connection (`local` included).
pub fn delivery_turn_author(
    from_profile: &str,
    from_handle: &str,
    from_connection: &str,
) -> Option<TurnAuthor> {
    let profile = from_profile.trim();
    if profile.is_empty() {
        return None;
    }
    let name = from_handle.trim();
    let name = if name.is_empty() {
        profile.to_string()
    } else {
        name.to_string()
    };
    Some(TurnAuthor {
        id: bot_author_id(profile, from_connection.trim()),
        name,
        is_bot: true,
    })
}

/// A relayed turn as an in-process object. A JSON client cannot build one, so
/// `prompt.submit` accepts the object and refuses a dict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryAuthor {
    pub author: TurnAuthor,
}

impl DeliveryAuthor {
    pub fn new(author: TurnAuthor) -> Self {
        Self { author }
    }
}

/// The author of a relayed DM whose sender fields cannot be trusted: a
/// logged-in client named them. Server-derived and unspoofable — the id is
/// built from the caller's minted identity digest, never from anything the
/// client sent.
pub fn relaying_principal_author(principal: &str) -> TurnAuthor {
    TurnAuthor {
        id: bot_author_id("relay", principal.trim()),
        name: "relayed teammate".to_string(),
        is_bot: true,
    }
}

// ── per-profile turn lock ──────────────────────────────────────────────────

/// A delivery turn is already running for the target profile.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnBusyError {
    pub profile: String,
    pub waited_secs: f64,
}

impl TurnBusyError {
    pub fn reason(&self) -> &'static str {
        TARGET_BUSY
    }
}

impl std::fmt::Display for TurnBusyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "target_busy: another delivery turn is already running for profile '{}' — \
             queued behind it for ~{}s without it finishing. The message was NOT delivered; \
             retry shortly.",
            self.profile,
            self.waited_secs.round() as i64
        )
    }
}

impl std::error::Error for TurnBusyError {}

/// Per-profile lockfile path (short — safe on macOS temp roots).
pub fn turn_lock_path(root: &Path, profile: &str) -> PathBuf {
    let mut safe: String = profile
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() {
        safe = "_".to_string();
    }
    if safe.len() > 64 {
        safe.truncate(64);
    }
    relay_root(root).join(LOCKS_DIR).join(format!("{safe}.lock"))
}

/// Held `profile` cross-process turn lock. The kernel releases `flock` on fd
/// close (including process death), so a crashed turn can never wedge the
/// profile. Without `fcntl` (Windows) the lock is a no-op.
pub struct TurnLockGuard {
    _file: fs::File,
    pub path: PathBuf,
}

#[cfg(unix)]
impl Drop for TurnLockGuard {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Hold `profile`'s cross-process turn lock: non-blocking `flock` probe with
/// short-sleep retry up to `timeout_secs` (`turn_wait_seconds()` when
/// negative). Raises `TurnBusyError` when exhausted.
pub fn acquire_turn_lock(
    root: &Path,
    profile: &str,
    timeout_secs: f64,
) -> Result<TurnLockGuard, TurnBusyError> {
    let path = turn_lock_path(root, profile);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(&path)
        .map_err(|_| TurnBusyError {
            profile: profile.to_string(),
            waited_secs: 0.0,
        })?;
    let _ = timeout_secs;
    #[cfg(unix)]
    {
        let budget = if timeout_secs < 0.0 {
            turn_wait_seconds()
        } else {
            timeout_secs.max(0.0)
        };
        use std::os::unix::io::AsRawFd;
        let fd = file.as_raw_fd();
        let start = SystemTime::now();
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
            if rc == 0 {
                break;
            }
            let elapsed = start.elapsed().map(|d| d.as_secs_f64()).unwrap_or(0.0);
            if elapsed >= budget {
                return Err(TurnBusyError {
                    profile: profile.to_string(),
                    waited_secs: elapsed,
                });
            }
            let remaining = budget - elapsed;
            let sleep_s = 0.1_f64.min(remaining.max(0.005));
            std::thread::sleep(std::time::Duration::from_secs_f64(sleep_s));
        }
    }
    Ok(TurnLockGuard { _file: file, path })
}
