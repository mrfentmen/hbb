//! Durable state for gateway-hosted Bot Mode rooms.
//!
//! PARITY: `gateway/hosted_rooms.py` @ a6d60ed (whole module). Upstream
//! behavior tests: `tests/gateway/test_hosted_rooms.py`,
//! `tests/contracts/gateway/test_hosted_rooms_contract.py`.
//!
//! Upstream validates every argument, then calls a `hosted_rooms` or
//! `hosted_room_peers` verb on the caller's Persistence store handle. The Rust
//! Persistence assembly is a later package, so the two store interfaces are
//! declared here as traits and every facade function validates and normalizes
//! before delegating through them. The three verbs upstream that open a
//! `db_path` themselves (`claim_authority`, `peer_room_is_reserved`,
//! `list_remote_run_receipts`) are implemented directly over SQLite.
//!
//! Divergences (RULES §2): `clock`, path resolution and install identity are
//! arguments rather than ambient reads; JSON inputs are typed `serde_json::Value`
//! instead of Python `Any`; canonical JSON sorts object keys recursively to
//! match `sort_keys=True, separators=(",", ":")`. `PLAN.md` §7 is owned by
//! Buffy; the divergence record is kept here until that section is updated.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const PROTOCOL_VERSION: i64 = 2;
pub const MAX_ROOM_ID_CHARS: usize = 128;
pub const MAX_EVENT_ID_CHARS: usize = 128;
pub const MAX_ROOM_NAME_CHARS: usize = 200;
pub const MAX_EVENT_KIND_CHARS: usize = 64;
pub const MAX_ACTOR_ID_CHARS: usize = 128;
pub const MAX_ACTOR_LABEL_CHARS: usize = 200;
pub const MAX_MEMBERS: usize = 128;
pub const MAX_MEMBERS_JSON_BYTES: usize = 128 * 1024;
pub const MAX_EVENT_JSON_BYTES: usize = 256 * 1024;
pub const MAX_LOG_LIMIT: i64 = 500;
pub const MAX_LOG_PAGE_BYTES: i64 = 2 * 1024 * 1024;
pub const MAX_ROOM_LIST_LIMIT: i64 = 500;
pub const MAX_ACTIVE_ROOMS: i64 = 256;
pub const MAX_DISBANDED_ROOM_TOMBSTONES: i64 = 512;
pub const DISBANDED_ROOM_RETENTION_SECONDS: f64 = 90.0 * 24.0 * 60.0 * 60.0;
pub const MAX_EVENTS_PER_ROOM: i64 = 50_000;
pub const MAX_ROOM_EVENT_BYTES: i64 = 256 * 1024 * 1024;
pub const MAX_GATEWAY_EVENT_BYTES: i64 = 16 * 1024 * 1024;
pub const CONTROL_EVENT_COUNT_RESERVE: i64 = 64;
pub const CONTROL_EVENT_BYTE_RESERVE: i64 = 1024 * 1024;
pub const JOURNAL_MODE_LOCK_RETRIES: usize = 8;

const EVENT_ID_PATTERN: &str = "event_id";
const ROOM_ID_PATTERN: &str = "room_id";
const ACTOR_ID_PATTERN: &str = "actor.id";
const KIND_PATTERN: &str = "kind";
const NAME_PATTERN: &str = "name";

/// Error taxonomy mirrored from `persistence.gateway.hosted_rooms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostedRoomError {
    Invalid(String),
    RoomNotFound,
    RoomHistoryExpired,
    RoomConflict(String),
    AuthorityConflict(String),
    AuthoritySuperseded(String),
    EventConflict(String),
    Storage(String),
}

impl fmt::Display for HostedRoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(msg)
            | Self::RoomConflict(msg)
            | Self::AuthorityConflict(msg)
            | Self::AuthoritySuperseded(msg)
            | Self::EventConflict(msg)
            | Self::Storage(msg) => f.write_str(msg),
            Self::RoomNotFound => f.write_str("hosted room not found"),
            Self::RoomHistoryExpired => {
                f.write_str("Group Chat history expired; room_id remains permanently retired")
            }
        }
    }
}

impl std::error::Error for HostedRoomError {}

impl From<rusqlite::Error> for HostedRoomError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Storage(err.to_string())
    }
}

pub type Result<T> = std::result::Result<T, HostedRoomError>;

fn invalid(message: impl Into<String>) -> HostedRoomError {
    HostedRoomError::Invalid(message.into())
}

/// `'profile'` is the profile's `state.db`; `'shared'` is the install's
/// `shared-state.db` (`HostedPlacement` upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Profile,
    Shared,
}

impl Placement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Shared => "shared",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pattern {
    Identifier,
    EventKind,
    None,
}

fn identifier(
    value: &str,
    label: &str,
    max_chars: usize,
    pattern: Pattern,
    invalid_message: Option<&str>,
) -> Result<String> {
    let trimmed = value.trim();
    let message = invalid_message
        .map(str::to_owned)
        .unwrap_or_else(|| format!("invalid {label}"));
    if trimmed.is_empty() || trimmed.chars().count() > max_chars {
        return Err(invalid(message));
    }
    let bytes = trimmed.as_bytes();
    let shaped = match pattern {
        Pattern::None => true,
        Pattern::Identifier => {
            bytes[0].is_ascii_alphanumeric()
                && bytes[1..]
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        }
        Pattern::EventKind => {
            bytes[0].is_ascii_lowercase()
                && bytes[1..].iter().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
                })
        }
    };
    if !shaped {
        return Err(invalid(message));
    }
    Ok(trimmed.to_owned())
}

pub fn room_id(value: &str) -> Result<String> {
    identifier(
        value,
        ROOM_ID_PATTERN,
        MAX_ROOM_ID_CHARS,
        Pattern::Identifier,
        None,
    )
}

pub fn event_id(value: &str) -> Result<String> {
    identifier(
        value,
        EVENT_ID_PATTERN,
        MAX_EVENT_ID_CHARS,
        Pattern::Identifier,
        None,
    )
}

pub fn actor_id(value: &str, label: &str) -> Result<String> {
    identifier(value, label, MAX_ACTOR_ID_CHARS, Pattern::Identifier, None)
}

pub fn validate_room_name(value: &str) -> Result<String> {
    identifier(
        value,
        NAME_PATTERN,
        MAX_ROOM_NAME_CHARS,
        Pattern::None,
        Some("invalid room name"),
    )
}

pub fn validate_event_kind(value: &str) -> Result<String> {
    identifier(
        value,
        KIND_PATTERN,
        MAX_EVENT_KIND_CHARS,
        Pattern::EventKind,
        Some("invalid event kind"),
    )
}

pub fn bounded_int(value: i64, message: &str, low: i64, high: Option<i64>) -> Result<i64> {
    if value < low || high.is_some_and(|ceiling| value > ceiling) {
        return Err(invalid(message));
    }
    Ok(value)
}

pub fn require_positive_int(value: i64, label: &str) -> Result<i64> {
    bounded_int(
        value,
        &format!("{label} must be a positive integer"),
        1,
        None,
    )
}

pub fn bounded_limit(value: i64, maximum: i64) -> Result<i64> {
    bounded_int(
        value,
        &format!("limit must be between 1 and {maximum}"),
        1,
        Some(maximum),
    )
}

pub fn non_negative(value: i64, label: &str) -> Result<i64> {
    bounded_int(
        value,
        &format!("{label} must be a non-negative integer"),
        0,
        None,
    )
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted_map = BTreeMap::new();
            for (key, item) in map {
                sorted_map.insert(key.clone(), sorted(item));
            }
            Value::Object(sorted_map.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// `canonical_json` from `hosted_rooms_common.py`: sorted keys, no separators,
/// raw UTF-8, bounded by UTF-8 byte length.
pub fn canonical_json(value: &Value, label: &str, max_bytes: usize) -> Result<String> {
    let text = serde_json::to_string(&sorted(value))
        .map_err(|_| invalid(format!("{label} must be JSON-serializable")))?;
    if text.len() > max_bytes {
        return Err(invalid(format!("{label} is too large")));
    }
    Ok(text)
}

pub fn compact_json(value: &Value) -> Result<String> {
    serde_json::to_string(&sorted(value)).map_err(|_| invalid("value must be JSON-serializable"))
}

pub fn utf8_len(parts: &[&str]) -> usize {
    parts.iter().map(|part| part.len()).sum()
}

pub fn clock(now: Option<f64>) -> f64 {
    now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs_f64())
            .unwrap_or(0.0)
    })
}

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Map a client retry key into the server-owned user-event namespace.
pub fn user_event_id(client_event_id: &str) -> Result<String> {
    Ok(format!("user:{}", sha256_hex(&event_id(client_event_id)?)))
}

/// Profile homes resolve to the install root's `shared-state.db`.
pub fn default_db_path(home: &Path) -> PathBuf {
    let root = home
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == "profiles"))
        .and_then(Path::parent)
        .unwrap_or(home);
    root.join("shared-state.db")
}

pub fn local_authority_gateway_id(install_id: &str) -> Result<String> {
    if install_id.is_empty() {
        return Err(invalid("stable gateway install identity is unavailable"));
    }
    actor_id(&format!("install:{install_id}"), "authority_gateway_id")
}

fn system_actor_json(actor: &str) -> Result<String> {
    canonical_json(&json!({"kind": "system", "id": actor}), "actor", 4096)
}

fn claim_payload_json(previous: &str, new: &str, epoch: i64) -> Result<String> {
    canonical_json(
        &json!({
            "previous_gateway_id": previous,
            "authority_gateway_id": new,
            "authority_epoch": epoch
        }),
        "payload",
        MAX_EVENT_JSON_BYTES,
    )
}

/// The immutable `(kind, actor_json, authority_epoch, payload_json)` an event
/// id is bound to; a replay with different content fails closed.
pub fn authority_claim_content(
    previous: &str,
    new: &str,
    epoch: i64,
) -> Result<(String, String, i64, String)> {
    Ok((
        "authority.claimed".to_owned(),
        system_actor_json("authority-control")?,
        epoch,
        claim_payload_json(previous, new, epoch)?,
    ))
}

fn actor_kinds(kind: &str) -> &'static [&'static str] {
    match kind {
        "user" => &["message.user"],
        "member" => &["message.member"],
        "gateway" => &[
            "member.unavailable",
            "room.activity",
            "room.assignment",
            "room.continued",
            "room.routed",
            "room.stop_requested",
            "turn.deferred",
            "turn.reassigned",
            "turn.cancelled",
            "turn.failed",
            "turn.settled",
            "turn.started",
        ],
        "system" => &[
            "authority.claimed",
            "authority.lost",
            "room.context_set",
            "room.created",
            "room.disbanded",
            "room.members_changed",
            "room.renamed",
        ],
        _ => &[],
    }
}

const OPTIONAL_ACTOR_FIELDS: [(&str, usize); 3] = [
    ("display_name", MAX_ACTOR_LABEL_CHARS),
    ("profile", MAX_ACTOR_ID_CHARS),
    ("connection_id", MAX_ACTOR_ID_CHARS),
];

/// Return the normalized actor object and its canonical JSON.
pub fn validate_actor(actor: &Value, kind: &str) -> Result<(Value, String)> {
    let map = actor
        .as_object()
        .ok_or_else(|| invalid("actor must be an object"))?;
    let allowed: BTreeSet<&str> = ["kind", "id"]
        .into_iter()
        .chain(OPTIONAL_ACTOR_FIELDS.iter().map(|(name, _)| *name))
        .collect();
    let unknown: BTreeSet<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.contains(key))
        .collect();
    if !unknown.is_empty() {
        return Err(invalid(format!(
            "unknown actor fields: {}",
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    let actor_kind = map
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("invalid actor.kind"))?;
    if actor_kinds(actor_kind).is_empty() {
        return Err(invalid("invalid actor.kind"));
    }
    if !actor_kinds(actor_kind).contains(&kind) {
        return Err(invalid(format!(
            "actor kind '{actor_kind}' cannot append '{kind}'"
        )));
    }
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("actor.id must be a string"))?;
    let mut normalized = json!({"kind": actor_kind, "id": actor_id(id, ACTOR_ID_PATTERN)?});
    for (field, max_chars) in OPTIONAL_ACTOR_FIELDS {
        let Some(value) = map.get(field) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let text = value
            .as_str()
            .ok_or_else(|| invalid(format!("actor.{field} must be a string")))?
            .trim()
            .to_owned();
        if text.chars().count() > max_chars {
            return Err(invalid(format!("actor.{field} is too long")));
        }
        if !text.is_empty() {
            normalized[field] = Value::String(text);
        }
    }
    let encoded = canonical_json(&normalized, "actor", 4096)?;
    Ok((normalized, encoded))
}

pub fn validate_members(value: &Value) -> Result<Vec<Value>> {
    let members = value
        .as_array()
        .ok_or_else(|| invalid("members must be a list"))?;
    if members.len() > MAX_MEMBERS {
        return Err(invalid("too many room members"));
    }
    if members.iter().any(|member| !member.is_object()) {
        return Err(invalid("each room member must be an object"));
    }
    canonical_json(value, "members", MAX_MEMBERS_JSON_BYTES)?;
    Ok(members.clone())
}

/// Adoption may add routing metadata an older room could not store.
pub fn legacy_members_match(existing_json: &str, proposed: &[Value]) -> bool {
    let Ok(existing) = serde_json::from_str::<Value>(existing_json) else {
        return false;
    };
    let Some(existing) = existing.as_array() else {
        return false;
    };
    if existing.len() != proposed.len() {
        return false;
    }
    existing.iter().zip(proposed).all(|(previous, current)| {
        let (Some(previous), Some(current)) = (previous.as_object(), current.as_object()) else {
            return false;
        };
        let mut previous = previous.clone();
        let mut current = current.clone();
        let previous_target = previous.remove("target");
        let current_target = current.remove("target");
        let target_matches = match previous_target {
            Some(target) if !target.is_null() && target != json!({}) => {
                Some(target) == current_target
            }
            _ => true,
        };
        sorted(&Value::Object(previous)) == sorted(&Value::Object(current)) && target_matches
    })
}

fn claim_str(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(true)) => "True".to_owned(),
        _ => String::new(),
    }
}

fn claim_values(claims: &Value, keys: &[&str]) -> BTreeMap<String, String> {
    keys.iter()
        .map(|key| ((*key).to_owned(), claim_str(claims.get(*key))))
        .collect()
}

const GRANT_SCOPE_KEYS: [&str; 7] = [
    "room_id",
    "home_install_id",
    "authority_gateway_id",
    "authority_epoch",
    "member_id",
    "target_install_id",
    "target_profile",
];

/// Stable non-secret key for one room/home/target/profile scope.
pub fn room_grant_scope_key(claims: &Value) -> Result<String> {
    let fields = claim_values(claims, &GRANT_SCOPE_KEYS);
    if fields.values().any(String::is_empty) {
        return Err(invalid("room grant scope is incomplete"));
    }
    Ok(sha256_hex(&compact_json(&json!(fields))?))
}

/// The claim keys of a grant, with the revocation fence read from them.
#[derive(Debug, Clone, PartialEq)]
pub struct GrantClaims {
    pub room_id: String,
    pub home_install_id: String,
    pub authority_gateway_id: String,
    pub authority_epoch: i64,
    pub member_id: String,
    pub target_install_id: String,
    pub target_profile: String,
    pub issued_at: f64,
}

impl GrantClaims {
    pub fn from_claims(claims: &Value) -> Result<Self> {
        Ok(Self {
            room_id: claim_str(claims.get("room_id")),
            home_install_id: claim_str(claims.get("home_install_id")),
            authority_gateway_id: claim_str(claims.get("authority_gateway_id")),
            authority_epoch: claim_str(claims.get("authority_epoch"))
                .parse()
                .unwrap_or(0),
            member_id: claim_str(claims.get("member_id")),
            target_install_id: claim_str(claims.get("target_install_id")),
            target_profile: claim_str(claims.get("target_profile")),
            issued_at: claim_str(claims.get("issued_at")).parse().unwrap_or(0.0),
        })
    }
}

fn reservation_claims(claims: &Value) -> Result<(String, String, String, String, i64)> {
    let room = room_id(&claim_str(claims.get("room_id")))?;
    let member = actor_id(&claim_str(claims.get("member_id")), "member_id")?;
    let profile = actor_id(&claim_str(claims.get("target_profile")), "target_profile")?;
    let gateway = actor_id(
        &claim_str(claims.get("authority_gateway_id")),
        "authority_gateway_id",
    )?;
    let epoch = claim_str(claims.get("authority_epoch"))
        .parse()
        .unwrap_or(0);
    if epoch < 1 {
        return Err(invalid("authority_epoch must be positive"));
    }
    Ok((room, member, profile, gateway, epoch))
}

pub fn reservation_grant(claims: &Value) -> Result<GrantClaims> {
    let (room, member, profile, gateway, epoch) = reservation_claims(claims)?;
    let mut grant = GrantClaims::from_claims(claims)?;
    grant.room_id = room;
    grant.member_id = member;
    grant.target_profile = profile;
    grant.authority_gateway_id = gateway;
    grant.authority_epoch = epoch;
    Ok(grant)
}

pub fn event_account_bytes(event: &str, kind: &str, actor_json: &str, payload_json: &str) -> usize {
    utf8_len(&[event, kind, actor_json, payload_json])
}

/// `_prepare_event` capacity arithmetic. `gateway_bytes` is the caller's
/// already-pruned total for the host, which is what the SQL path computes.
pub fn prepare_event(
    room_next_seq: i64,
    room_event_bytes: i64,
    gateway_bytes: i64,
    additional_bytes: usize,
    allow_control: bool,
) -> Result<usize> {
    let (count_reserve, byte_reserve) = if allow_control {
        (CONTROL_EVENT_COUNT_RESERVE, CONTROL_EVENT_BYTE_RESERVE)
    } else {
        (0, 0)
    };
    let gateway_limit = MAX_GATEWAY_EVENT_BYTES + byte_reserve;
    if room_next_seq > MAX_EVENTS_PER_ROOM + count_reserve {
        return Err(invalid(
            "This Group Chat reached its history limit. Start a new Group Chat to continue.",
        ));
    }
    let additional = additional_bytes as i64;
    if room_event_bytes + additional > MAX_ROOM_EVENT_BYTES + byte_reserve {
        return Err(invalid(
            "This Group Chat reached its storage limit. Start a new Group Chat to continue.",
        ));
    }
    if gateway_bytes + additional > gateway_limit {
        return Err(invalid(
            "Group Chat storage is full on this host. Delete an old Group Chat and try again.",
        ));
    }
    Ok(additional_bytes)
}

// --- schema and direct SQLite verbs --------------------------------------------

const REMOTE_RUNS_BODY: &str = "
    room_id TEXT NOT NULL,
    home_install_id TEXT NOT NULL,
    authority_gateway_id TEXT NOT NULL,
    authority_epoch INTEGER NOT NULL CHECK (authority_epoch >= 1),
    member_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    execution_generation INTEGER NOT NULL CHECK (execution_generation >= 1),
    target_install_id TEXT NOT NULL,
    target_profile TEXT NOT NULL,
    run_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL,
    PRIMARY KEY (
        room_id, home_install_id, authority_gateway_id, authority_epoch,
        member_id, target_install_id, target_profile, task_id,
        execution_generation
    )";

const SCHEMA_DDL: &str = "
CREATE TABLE IF NOT EXISTS hosted_rooms (
    room_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    members_json TEXT NOT NULL,
    authority_gateway_id TEXT NOT NULL DEFAULT 'legacy',
    authority_epoch INTEGER NOT NULL DEFAULT 1 CHECK (authority_epoch >= 1),
    next_seq INTEGER NOT NULL DEFAULT 1 CHECK (next_seq >= 1),
    event_bytes INTEGER NOT NULL DEFAULT 0 CHECK (event_bytes >= 0),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL,
    disbanded_at REAL
);
CREATE TABLE IF NOT EXISTS hosted_room_events (
    room_id TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq >= 1),
    event_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    actor_json TEXT NOT NULL,
    authority_epoch INTEGER CHECK (authority_epoch IS NULL OR authority_epoch >= 1),
    payload_json TEXT NOT NULL,
    created_at REAL NOT NULL,
    PRIMARY KEY (room_id, seq),
    UNIQUE (room_id, event_id),
    FOREIGN KEY (room_id) REFERENCES hosted_rooms(room_id)
);
CREATE TABLE IF NOT EXISTS hosted_room_retired_ids (
    room_id TEXT PRIMARY KEY,
    retired_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS hosted_room_remote_runs (
    REMOTE_RUN_BODY_PLACEHOLDER
);
CREATE TABLE IF NOT EXISTS hosted_room_peer_reservations (
    room_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    target_profile TEXT NOT NULL,
    authority_gateway_id TEXT NOT NULL,
    authority_epoch INTEGER NOT NULL CHECK (authority_epoch >= 1),
    expires_at REAL NOT NULL,
    revoked_at REAL,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL,
    PRIMARY KEY (room_id, member_id, target_profile)
);
CREATE INDEX IF NOT EXISTS idx_hosted_room_events_cursor
    ON hosted_room_events(room_id, seq);
CREATE INDEX IF NOT EXISTS idx_hosted_room_events_kind
    ON hosted_room_events(room_id, kind, seq);
";

pub fn initialize_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA foreign_keys=ON")?;
    let ddl = SCHEMA_DDL.replace("REMOTE_RUN_BODY_PLACEHOLDER", REMOTE_RUNS_BODY);
    conn.execute_batch(&ddl)?;
    Ok(())
}

fn open_store(db_path: &Path) -> Result<Connection> {
    let conn = Connection::open(db_path)?;
    initialize_schema(&conn)?;
    Ok(conn)
}

#[derive(Debug, Clone)]
struct AuthorityRow {
    gateway_id: String,
    epoch: i64,
    next_seq: i64,
    event_bytes: i64,
}

fn authority_row(conn: &Connection, room: &str) -> Result<AuthorityRow> {
    let row = conn
        .query_row(
            "SELECT authority_gateway_id, authority_epoch, next_seq, event_bytes
               FROM hosted_rooms WHERE room_id=? AND disbanded_at IS NULL",
            params![room],
            |row| {
                Ok(AuthorityRow {
                    gateway_id: row.get(0)?,
                    epoch: row.get(1)?,
                    next_seq: row.get(2)?,
                    event_bytes: row.get(3)?,
                })
            },
        )
        .optional()?;
    if let Some(row) = row {
        return Ok(row);
    }
    let retained = conn
        .query_row(
            "SELECT 1 FROM hosted_rooms WHERE room_id=?",
            params![room],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if retained.is_some() {
        return Err(HostedRoomError::RoomNotFound);
    }
    let retired = conn
        .query_row(
            "SELECT 1 FROM hosted_room_retired_ids WHERE room_id=?",
            params![room],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if retired.is_some() {
        return Err(HostedRoomError::RoomHistoryExpired);
    }
    Err(HostedRoomError::RoomNotFound)
}

fn gateway_event_bytes(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(event_bytes), 0) FROM hosted_rooms",
        [],
        |row| row.get(0),
    )?)
}

fn event_content(
    conn: &Connection,
    room: &str,
    event: &str,
) -> Result<Option<(String, String, i64, String)>> {
    conn.query_row(
        "SELECT kind, actor_json, authority_epoch, payload_json
           FROM hosted_room_events WHERE room_id=? AND event_id=?",
        params![room, event],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
    .optional()
    .map_err(HostedRoomError::from)
}

fn build_room_state(
    conn: &Connection,
    room: &str,
    idempotent: bool,
    with_seq: bool,
) -> Result<Value> {
    conn.query_row(
        "SELECT room_id, name, members_json, authority_gateway_id, authority_epoch,
                next_seq, revision, created_at, updated_at
           FROM hosted_rooms WHERE room_id=?",
        params![room],
        |row| {
            let members: Value =
                serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or(Value::Null);
            let mut state = json!({
                "room_id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "members": members,
                "authority_gateway_id": row.get::<_, String>(3)?,
                "authority_epoch": row.get::<_, i64>(4)?,
                "revision": row.get::<_, i64>(6)?,
                "created_at": row.get::<_, f64>(7)?,
                "updated_at": row.get::<_, f64>(8)?,
                "idempotent": idempotent
            });
            if with_seq {
                state["latest_seq"] = json!(row.get::<_, i64>(5)? - 1);
            }
            Ok(state)
        },
    )
    .map_err(HostedRoomError::from)
}

/// Fence a verified authority transfer with a compare-and-swap epoch.
/// Idempotent replay returns the original event; different content fails.
pub fn claim_authority(
    db_path: &Path,
    room: &str,
    expected_gateway_id: &str,
    expected_epoch: i64,
    new_gateway_id: &str,
    event: &str,
    now: Option<f64>,
) -> Result<Value> {
    let room = room_id(room)?;
    let expected_gateway_id = actor_id(expected_gateway_id, "expected_gateway_id")?;
    let new_gateway_id = actor_id(new_gateway_id, "new_gateway_id")?;
    let event = event_id(event)?;
    let epoch = require_positive_int(expected_epoch, "expected_epoch")?;
    let timestamp = clock(now);
    let target_epoch = epoch + 1;
    let (kind, actor_json, claimed_epoch, payload_json) =
        authority_claim_content(&expected_gateway_id, &new_gateway_id, target_epoch)?;

    let mut conn = open_store(db_path)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = authority_row(&tx, &room)?;
    let existing = event_content(&tx, &room, &event)?;
    let idempotent = existing.is_some();
    match &existing {
        Some(content)
            if *content
                != (
                    kind.clone(),
                    actor_json.clone(),
                    claimed_epoch,
                    payload_json.clone(),
                ) =>
        {
            return Err(HostedRoomError::EventConflict(
                "event_id already exists with different content".to_owned(),
            ));
        }
        Some(_) => {
            if row.gateway_id != new_gateway_id || row.epoch != target_epoch {
                return Err(HostedRoomError::AuthoritySuperseded(
                    "authority claim succeeded but was later superseded".to_owned(),
                ));
            }
        }
        None => {
            if row.gateway_id != expected_gateway_id || row.epoch != epoch {
                return Err(HostedRoomError::AuthorityConflict(
                    "hosted room authority changed".to_owned(),
                ));
            }
            let bytes = event_account_bytes(&event, &kind, &actor_json, &payload_json);
            let accounted = prepare_event(
                row.next_seq,
                row.event_bytes,
                gateway_event_bytes(&tx)?,
                bytes,
                true,
            )? as i64;
            tx.execute(
                "INSERT INTO hosted_room_events
                    (room_id, seq, event_id, kind, actor_json, authority_epoch, payload_json, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    room,
                    row.next_seq,
                    event,
                    kind,
                    actor_json,
                    claimed_epoch,
                    payload_json,
                    timestamp
                ],
            )?;
            let updated = tx.execute(
                "UPDATE hosted_rooms SET authority_gateway_id=?, authority_epoch=authority_epoch+1,
                     next_seq=next_seq+1, event_bytes=event_bytes+?, revision=revision+1, updated_at=?
                 WHERE room_id=? AND disbanded_at IS NULL AND authority_gateway_id=? AND authority_epoch=?",
                params![
                    new_gateway_id,
                    accounted,
                    timestamp,
                    room,
                    expected_gateway_id,
                    epoch
                ],
            )?;
            if updated != 1 {
                return Err(HostedRoomError::AuthorityConflict(
                    "hosted room authority changed".to_owned(),
                ));
            }
        }
    }
    let mut state = build_room_state(&tx, &room, idempotent, false)?
        .as_object()
        .cloned()
        .ok_or_else(|| invalid("claimed room could not be reloaded"))?;
    let replayed = event_content(&tx, &room, &event)?
        .ok_or_else(|| invalid("authority claim event could not be reloaded"))?;
    tx.commit()?;
    state.insert(
        "claim_event".to_owned(),
        json!({
            "room_id": room,
            "event_id": event,
            "kind": replayed.0,
            "actor": serde_json::from_str::<Value>(&replayed.1).unwrap_or(Value::Null),
            "authority_epoch": replayed.2,
            "payload": serde_json::from_str::<Value>(&replayed.3).unwrap_or(Value::Null),
            "idempotent": idempotent
        }),
    );
    Ok(Value::Object(state))
}

/// Whether a live target-side RoomLink reservation fences Desktop.
pub fn peer_room_is_reserved(
    db_path: &Path,
    room: &str,
    target_profile: &str,
    now: Option<f64>,
) -> Result<bool> {
    let room = room_id(room)?;
    let profile = actor_id(target_profile, "target_profile")?;
    let timestamp = clock(now);
    let mut conn = open_store(db_path)?;
    let tx = conn.transaction()?;
    let found = tx
        .query_row(
            "SELECT 1 FROM hosted_room_peer_reservations
              WHERE room_id=? AND target_profile=? AND expires_at>? AND revoked_at IS NULL LIMIT 1",
            params![room, profile, timestamp],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    tx.commit()?;
    Ok(found.is_some())
}

/// Remote run handles in durable task order.
pub fn list_remote_run_receipts(
    db_path: &Path,
    room: Option<&str>,
    target_profile: Option<&str>,
    session_id: Option<&str>,
) -> Result<Vec<Value>> {
    let mut conn = open_store(db_path)?;
    let tx = conn.transaction()?;
    let mut sql = "SELECT * FROM hosted_room_remote_runs".to_owned();
    let mut filters: Vec<(&str, String)> = Vec::new();
    if let Some(room) = room {
        filters.push(("room_id", room_id(room)?));
    }
    if let Some(profile) = target_profile {
        filters.push(("target_profile", actor_id(profile, "target_profile")?));
    }
    if let Some(session) = session_id {
        filters.push(("session_id", session.to_owned()));
    }
    if !filters.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(
            &filters
                .iter()
                .map(|(column, _)| format!("{column}=?"))
                .collect::<Vec<_>>()
                .join(" AND "),
        );
    }
    sql.push_str(" ORDER BY created_at, task_id, execution_generation");
    let columns: Vec<String> = tx
        .prepare(&sql)?
        .column_names()
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let mut statement = tx.prepare(&sql)?;
    let rows = statement.query_map(
        rusqlite::params_from_iter(filters.iter().map(|(_, v)| v.as_str())),
        |row| {
            let mut record = serde_json::Map::new();
            for (index, name) in columns.iter().enumerate() {
                let value: rusqlite::types::Value = row.get(index)?;
                record.insert(
                    name.clone(),
                    match value {
                        rusqlite::types::Value::Text(text) => Value::String(text),
                        rusqlite::types::Value::Integer(number) => json!(number),
                        rusqlite::types::Value::Real(number) => json!(number),
                        rusqlite::types::Value::Null => Value::Null,
                        rusqlite::types::Value::Blob(blob) => json!(blob),
                    },
                );
            }
            Ok(Value::Object(record))
        },
    )?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    drop(statement);
    tx.commit()?;
    Ok(result)
}

// --- storage interfaces and validated facade ----------------------------------

/// Request value for `create_room` (the upstream keyword arguments).
#[derive(Debug, Clone)]
pub struct CreateRoom {
    pub room_id: String,
    pub name: String,
    pub members: Vec<Value>,
    pub authority_gateway_id: String,
    pub owner: Option<Value>,
}

/// Request value for `append_event`.
#[derive(Debug, Clone)]
pub struct AppendEvent {
    pub room_id: String,
    pub event_id: String,
    pub kind: String,
    pub actor: Value,
    pub payload: Value,
    pub authority_gateway_id: String,
    pub authority_epoch: i64,
    pub expected_latest_seq: Option<i64>,
    pub control_reserve: bool,
}

/// The event a `room.stop_requested` request synthesizes.
#[derive(Debug, Clone)]
pub struct RoomStopEvent {
    pub room_id: String,
    pub event: AppendEvent,
}

/// Validated fields of an owed or held grant revoke.
#[derive(Debug, Clone)]
pub struct GrantRevoke {
    pub room_id: String,
    pub member_id: String,
    pub target_url: String,
    pub grant: String,
    pub expires_at: f64,
}

pub trait HostedRoomStore {
    fn create_room(&self, placement: Placement, request: &CreateRoom, now: f64) -> Result<Value>;
    fn list_rooms(
        &self,
        placement: Placement,
        include_disbanded: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>>;
    fn rename_room(
        &self,
        placement: Placement,
        room_id: &str,
        event_id: &str,
        name: &str,
        now: f64,
    ) -> Result<Value>;
    fn append_event(&self, placement: Placement, request: &AppendEvent, now: f64) -> Result<Value>;
    fn probe_hosted_room(&self, placement: Placement, room_id: &str) -> Result<bool>;
    fn room_state(
        &self,
        placement: Placement,
        room_id: &str,
        include_disbanded: bool,
    ) -> Result<Value>;
    fn disband_room(
        &self,
        placement: Placement,
        room_id: &str,
        gateway_id: &str,
        epoch: i64,
        now: f64,
    ) -> Result<Value>;
    fn read_events(
        &self,
        placement: Placement,
        room_id: &str,
        since_seq: i64,
        limit: i64,
        include_disbanded: bool,
    ) -> Result<Value>;
    fn prune_disbanded_rooms(&self, placement: Placement, now: f64) -> Result<i64>;
}

pub trait HostedRoomPeers {
    fn room_has_peer_obligations(
        &self,
        placement: Placement,
        room_id: &str,
        now: f64,
    ) -> Result<bool>;
    fn list_room_link_records(&self, placement: Placement) -> Result<Vec<Value>>;
    fn upsert_room_link_record(
        &self,
        placement: Placement,
        record: &Value,
        max_links: i64,
        hold_replaced: bool,
    ) -> Result<()>;
    fn update_room_link_status(
        &self,
        placement: Placement,
        room_id: &str,
        member_id: &str,
        status: &str,
        now: f64,
    ) -> Result<bool>;
    fn delete_room_link_records(&self, placement: Placement, room_id: &str) -> Result<i64>;
    fn retire_room_link_records(
        &self,
        placement: Placement,
        room_id: &str,
        owe_routes: bool,
        now: f64,
        revoked_digests: Option<&BTreeSet<String>>,
    ) -> Result<i64>;
    fn owe_room_grant_revoke(
        &self,
        placement: Placement,
        request: &GrantRevoke,
        now: f64,
    ) -> Result<()>;
    fn owes_room_grant_revokes(&self, placement: Placement) -> Result<bool>;
    fn hold_room_grant_revoke(
        &self,
        placement: Placement,
        request: &GrantRevoke,
        now: f64,
    ) -> Result<()>;
    fn due_room_grant_revokes(
        &self,
        placement: Placement,
        limit: i64,
        now: f64,
    ) -> Result<Vec<Value>>;
    fn held_room_grant_revokes(
        &self,
        placement: Placement,
        room_id: &str,
        now: f64,
    ) -> Result<Vec<Value>>;
    fn settle_room_grant_revoke(
        &self,
        placement: Placement,
        room_id: &str,
        member_id: &str,
        grant_digest: &str,
        retry_at: Option<f64>,
    ) -> Result<()>;
    fn revoke_room_grant_scope(
        &self,
        placement: Placement,
        claims: &GrantClaims,
        expires_at: f64,
        now: f64,
    ) -> Result<()>;
    fn reserve_peer_room(
        &self,
        placement: Placement,
        claims: &GrantClaims,
        expires_at: f64,
        now: f64,
    ) -> Result<()>;
    fn peer_room_grant_is_current(
        &self,
        placement: Placement,
        claims: &GrantClaims,
        now: f64,
    ) -> Result<bool>;
    fn room_grant_is_revoked(
        &self,
        placement: Placement,
        claims: &GrantClaims,
        now: f64,
    ) -> Result<bool>;
    fn probe_peer_room_reservation(
        &self,
        placement: Placement,
        room_id: &str,
        target_profile: &str,
        now: f64,
    ) -> Result<bool>;
    fn upsert_remote_run_receipt(
        &self,
        placement: Placement,
        record: &Value,
        now: f64,
    ) -> Result<()>;
    fn drop_remote_run_receipt(
        &self,
        placement: Placement,
        identity: &Value,
        run_id: &str,
    ) -> Result<bool>;
    fn remote_run_receipt(&self, placement: Placement, identity: &Value) -> Result<Option<Value>>;
}

fn require_fields(record: &Value, fields: &[&str], label: &str) -> Result<()> {
    let map = record
        .as_object()
        .ok_or_else(|| invalid(format!("{label} must be an object")))?;
    let required: BTreeSet<&str> = fields.iter().copied().collect();
    let actual: BTreeSet<&str> = map.keys().map(String::as_str).collect();
    if actual != required {
        return Err(invalid(format!("{label} has the wrong fields")));
    }
    Ok(())
}

const ROOM_LINK_FIELDS: [&str; 11] = [
    "room_id",
    "member_id",
    "target_url",
    "target_profile",
    "grant",
    "catalog_json",
    "cancellation_scope_id",
    "trace_id",
    "transport_security",
    "status",
    "updated_at",
];
const REMOTE_RUN_IDENTITY_FIELDS: [&str; 9] = [
    "room_id",
    "home_install_id",
    "authority_gateway_id",
    "authority_epoch",
    "member_id",
    "target_install_id",
    "target_profile",
    "task_id",
    "execution_generation",
];
const REMOTE_RUN_RECEIPT_FIELDS: [&str; 11] = [
    "room_id",
    "home_install_id",
    "authority_gateway_id",
    "authority_epoch",
    "member_id",
    "target_install_id",
    "target_profile",
    "task_id",
    "execution_generation",
    "run_id",
    "session_id",
];

pub fn create_room(
    store: &impl HostedRoomStore,
    placement: Placement,
    mut request: CreateRoom,
    now: Option<f64>,
) -> Result<Value> {
    request.room_id = room_id(&request.room_id)?;
    request.name = validate_room_name(&request.name)?;
    request.members = validate_members(&Value::Array(request.members.clone()))?;
    request.authority_gateway_id = actor_id(&request.authority_gateway_id, "authority_gateway_id")?;
    if request.owner.is_some() && placement != Placement::Profile {
        return Err(invalid("owner claims require profile placement"));
    }
    store.create_room(placement, &request, clock(now))
}

pub fn list_rooms(
    store: &impl HostedRoomStore,
    placement: Placement,
    include_disbanded: bool,
    limit: i64,
    offset: i64,
) -> Result<Vec<Value>> {
    let limit = bounded_limit(limit, MAX_ROOM_LIST_LIMIT)?;
    let offset = non_negative(offset, "offset")?;
    store.list_rooms(placement, include_disbanded, limit, offset)
}

pub fn rename_room(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
    event: &str,
    name: &str,
    now: Option<f64>,
) -> Result<Value> {
    let room = room_id(room)?;
    let event = event_id(event)?;
    let name = validate_room_name(name)?;
    store.rename_room(placement, &room, &event, &name, clock(now))
}

pub fn append_event(
    store: &impl HostedRoomStore,
    placement: Placement,
    mut request: AppendEvent,
    now: Option<f64>,
) -> Result<Value> {
    request.room_id = room_id(&request.room_id)?;
    request.event_id = event_id(&request.event_id)?;
    if let Some(seq) = request.expected_latest_seq {
        request.expected_latest_seq = Some(non_negative(seq, "expected_latest_seq")?);
    }
    request.kind = validate_event_kind(&request.kind)?;
    let (actor, _) = validate_actor(&request.actor, &request.kind)?;
    request.actor = actor;
    request.authority_gateway_id = actor_id(&request.authority_gateway_id, "authority_gateway_id")?;
    if request.actor["kind"] == json!("gateway")
        && request.actor["id"] != json!(request.authority_gateway_id)
    {
        return Err(invalid("gateway actor.id must match authority_gateway_id"));
    }
    request.authority_epoch = require_positive_int(request.authority_epoch, "authority_epoch")?;
    if !request.payload.is_object() {
        return Err(invalid("payload must be an object"));
    }
    canonical_json(&request.payload, "payload", MAX_EVENT_JSON_BYTES)?;
    store.append_event(placement, &request, clock(now))
}

pub fn probe_hosted_room(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
) -> Result<bool> {
    store.probe_hosted_room(placement, &room_id(room)?)
}

pub fn room_state(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
    include_disbanded: bool,
) -> Result<Value> {
    store.room_state(placement, &room_id(room)?, include_disbanded)
}

pub fn disband_room(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
    gateway_id: &str,
    epoch: i64,
    now: Option<f64>,
) -> Result<Value> {
    let room = room_id(room)?;
    let gateway_id = actor_id(gateway_id, "expected_gateway_id")?;
    let epoch = require_positive_int(epoch, "expected_epoch")?;
    store.disband_room(placement, &room, &gateway_id, epoch, clock(now))
}

pub fn read_events(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
    since_seq: i64,
    limit: i64,
    include_disbanded: bool,
) -> Result<Value> {
    let room = room_id(room)?;
    let since_seq = non_negative(since_seq, "since_seq")?;
    let limit = bounded_limit(limit, MAX_LOG_LIMIT)?;
    store.read_events(placement, &room, since_seq, limit, include_disbanded)
}

pub fn prune_disbanded_rooms(
    store: &impl HostedRoomStore,
    placement: Placement,
    now: Option<f64>,
) -> Result<i64> {
    store.prune_disbanded_rooms(placement, clock(now))
}

/// Append the idempotent stop fence that supersedes earlier user turns.
pub fn request_room_stop(
    store: &impl HostedRoomStore,
    placement: Placement,
    room: &str,
    cancel_id: &str,
    expected_gateway_id: &str,
    expected_epoch: i64,
) -> Result<Value> {
    let cancel_id = identifier(
        cancel_id,
        "cancel_id",
        MAX_EVENT_ID_CHARS,
        Pattern::Identifier,
        None,
    )?;
    let digest = sha256_hex(&cancel_id);
    let request = AppendEvent {
        room_id: room.to_owned(),
        event_id: format!("room-stop:{}", &digest[..32]),
        kind: "room.stop_requested".to_owned(),
        actor: json!({"kind": "gateway", "id": expected_gateway_id}),
        payload: json!({"cancel_id": cancel_id}),
        authority_gateway_id: expected_gateway_id.to_owned(),
        authority_epoch: expected_epoch,
        expected_latest_seq: None,
        control_reserve: false,
    };
    append_event(store, placement, request, None)
}

pub fn room_grant_is_revoked(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    claims: &Value,
    now: Option<f64>,
) -> Result<bool> {
    let claims = reservation_grant(claims)?;
    peers.room_grant_is_revoked(placement, &claims, clock(now))
}

pub fn revoke_room_grant_scope(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    claims: &Value,
    expires_at: f64,
    now: Option<f64>,
) -> Result<()> {
    room_grant_scope_key(claims)?;
    let timestamp = clock(now);
    if expires_at <= timestamp {
        return Ok(());
    }
    let claims = GrantClaims::from_claims(claims)?;
    peers.revoke_room_grant_scope(placement, &claims, expires_at, timestamp)
}

pub fn reserve_peer_room(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    claims: &Value,
    expires_at: f64,
    now: Option<f64>,
) -> Result<()> {
    let timestamp = clock(now);
    if expires_at <= timestamp {
        return Err(invalid("peer room reservation must expire in the future"));
    }
    let claims = reservation_grant(claims)?;
    peers.reserve_peer_room(placement, &claims, expires_at, timestamp)
}

pub fn peer_room_grant_is_current(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    claims: &Value,
    now: Option<f64>,
) -> Result<bool> {
    let claims = reservation_grant(claims)?;
    peers.peer_room_grant_is_current(placement, &claims, clock(now))
}

pub fn upsert_room_link_record(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    record: &Value,
    max_links: i64,
    hold_replaced: bool,
) -> Result<()> {
    require_fields(record, &ROOM_LINK_FIELDS, "RoomLinkRecord")?;
    peers.upsert_room_link_record(placement, record, max_links, hold_replaced)
}

pub fn update_room_link_status(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    member_id: &str,
    status: &str,
    now: Option<f64>,
) -> Result<bool> {
    let room = room_id(room)?;
    let member = actor_id(member_id, "member_id")?;
    peers.update_room_link_status(placement, &room, &member, status, clock(now))
}

pub fn retire_room_link_records(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    owe_routes: bool,
    now: Option<f64>,
    revoked_digests: Option<BTreeSet<String>>,
) -> Result<i64> {
    let room = room_id(room)?;
    peers.retire_room_link_records(
        placement,
        &room,
        owe_routes,
        clock(now),
        revoked_digests.as_ref(),
    )
}

pub fn owes_room_grant_revokes(peers: &impl HostedRoomPeers, placement: Placement) -> Result<bool> {
    peers.owes_room_grant_revokes(placement)
}

pub fn due_room_grant_revokes(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    limit: i64,
    now: Option<f64>,
) -> Result<Vec<Value>> {
    peers.due_room_grant_revokes(placement, limit, clock(now))
}

pub fn held_room_grant_revokes(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    now: Option<f64>,
) -> Result<Vec<Value>> {
    let room = room_id(room)?;
    peers.held_room_grant_revokes(placement, &room, clock(now))
}

pub fn settle_room_grant_revoke(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    member_id: &str,
    grant_digest: &str,
    retry_at: Option<f64>,
) -> Result<()> {
    let room = room_id(room)?;
    let member = actor_id(member_id, "member_id")?;
    peers.settle_room_grant_revoke(placement, &room, &member, grant_digest, retry_at)
}

pub fn probe_peer_room_reservation(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    target_profile: &str,
    now: Option<f64>,
) -> Result<bool> {
    let room = room_id(room)?;
    let profile = actor_id(target_profile, "target_profile")?;
    peers.probe_peer_room_reservation(placement, &room, &profile, clock(now))
}

pub fn list_room_link_records(
    peers: &impl HostedRoomPeers,
    placement: Placement,
) -> Result<Vec<Value>> {
    peers.list_room_link_records(placement)
}

pub fn delete_room_link_records(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
) -> Result<i64> {
    peers.delete_room_link_records(placement, &room_id(room)?)
}

pub fn room_has_peer_obligations(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    room: &str,
    now: Option<f64>,
) -> Result<bool> {
    let room = room_id(room)?;
    peers.room_has_peer_obligations(placement, &room, clock(now))
}

pub fn owe_room_grant_revoke(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    mut request: GrantRevoke,
    now: Option<f64>,
) -> Result<()> {
    request.room_id = room_id(&request.room_id)?;
    request.member_id = actor_id(&request.member_id, "member_id")?;
    peers.owe_room_grant_revoke(placement, &request, clock(now))
}

pub fn hold_room_grant_revoke(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    mut request: GrantRevoke,
    now: Option<f64>,
) -> Result<()> {
    request.room_id = room_id(&request.room_id)?;
    request.member_id = actor_id(&request.member_id, "member_id")?;
    peers.hold_room_grant_revoke(placement, &request, clock(now))
}

pub fn upsert_remote_run_receipt(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    record: &Value,
    now: Option<f64>,
) -> Result<()> {
    require_fields(record, &REMOTE_RUN_RECEIPT_FIELDS, "RemoteRunReceipt")?;
    peers.upsert_remote_run_receipt(placement, record, clock(now))
}

pub fn drop_remote_run_receipt(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    record: &Value,
    run_id: &str,
) -> Result<bool> {
    require_fields(record, &REMOTE_RUN_IDENTITY_FIELDS, "RemoteRunIdentity")?;
    peers.drop_remote_run_receipt(placement, record, run_id)
}

pub fn remote_run_receipt(
    peers: &impl HostedRoomPeers,
    placement: Placement,
    record: &Value,
) -> Result<Option<Value>> {
    require_fields(record, &REMOTE_RUN_IDENTITY_FIELDS, "RemoteRunIdentity")?;
    peers.remote_run_receipt(placement, record)
}
