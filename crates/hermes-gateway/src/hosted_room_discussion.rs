//! Deterministic policy for same-gateway hosted-room Discussions.
//!
//! PARITY: `gateway/hosted_room_discussion.py` @ a6d60ed (whole module).
//!
//! Pure logic: a frozen local roster plus the complete typed room log yields at
//! most one next driver task. Task ids are deterministic hashes of durable
//! coordinates, so a restart reconstructs the same task from the log without
//! storing planner state. Terminal driver rows become publication plans that
//! callers append to the log before asking for the next task.
//!
//! TRANSLATION NOTE: upstream collaborators (`hosted_room_driver`,
//! `hosted_room_lead`, `hosted_room_router`, `hosted_room_context`,
//! `hosted_room_task_input`, attachment rules, `bots.failure_reasons`,
//! `persistence.gateway.hosted_rooms.HostedTaskIdentity`) are separate ledger
//! rows. Their pure, validation-only slices are inlined here so this module
//! stays a leaf in the same way its upstream counterpart is pure; no store,
//! transport, model, or timer is touched. SHA-256 reuses the crate-local
//! implementation in `relay::auth` (no new dependency).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use serde_json::{json, Map, Value};

use crate::relay::auth::sha256;

pub const MIN_DISCUSSION_MEMBERS: usize = 2;
pub const MAX_DISCUSSION_MEMBERS: usize = 6;
pub const MAX_DISCUSSION_ROUNDS: usize = 3;
pub const MAX_DISCUSSION_MESSAGES: usize = 10;
pub const MAX_DISCUSSION_DELTA_LINES: usize = 24;
pub const MAX_USER_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_MEMBER_TEXT_BYTES: usize = 64 * 1024;
pub const TRUNCATED_REPLY_NOTICE: &str =
    "\n\n[Reply truncated. Ask the Bot to share the full result as a file.]";

const MAX_IDENTIFIER_CHARS: usize = 128;
const MAX_PROMPT_BYTES: usize = 128 * 1024;
const MAX_ROOM_NAME_CHARS: usize = 200;
const MAX_ACTOR_LABEL_CHARS: usize = 200;
const MAX_ATTACHMENTS_PER_MESSAGE: usize = 8;
const MAX_MESSAGE_ATTACHMENT_BYTES: usize = 25_000_000;
const MAX_ATTACHMENT_BYTES: usize = 15_000_000;
const MAX_TASK_ATTACHMENTS: usize = 16;
const MAX_TASK_ATTACHMENT_BYTES: usize = 50_000_000;
const MAX_TASK_INPUT_EVENTS: usize = 128;
const MAX_DISCUSSION_CONTINUES: i64 = 5;
const MAX_PURPOSE_CHARS: usize = 500;
const MAX_NOTES_BYTES: usize = 4 * 1024;

/// PARITY: `agent.prompt_builder.CONTROL_FRAME_OPENERS` (regex-literal form:
/// the first entry's `/?` means an optional leading slash). Matched after `[`.
const CONTROL_FRAME_OPENERS: &[&str] = &[
    "out-of-band user message",
    "/out-of-band user message",
    "context compaction",
    "context summary]",
    "prior context",
    "runtime note:",
    "system note:",
    "system:",
    "system]",
    "important:",
    "planning state preserved",
    "async delegation",
];
const CONTROL_FRAME_RELABEL: &str = "[member-quoted ";

const TERMINAL_KINDS: &[&str] = &[
    "turn.settled",
    "turn.failed",
    "turn.cancelled",
    "turn.deferred",
];
const TURN_COORDINATE_FIELDS: &[&str] = &[
    "discussion_event_id",
    "member_id",
    "member_index",
    "round_index",
    "task_id",
    "thread_id",
    "turn_id",
];
const REASON_CODES: &[&str] = &[
    "runtime_offline",
    "queued_expired",
    "delivery_timeout",
    "agent_blocked",
    "cancelled",
    "provider_auth_or_access",
    "provider_quota_limit",
    "provider_rate_limit",
    "provider_server_error",
    "context_overflow",
    "missing_config",
    "model_unavailable",
    "target_scope_unresolved",
    "unknown",
];

/// PARITY: `DiscussionPolicyError` / `DiscussionValidationError` /
/// `DiscussionReconstructionError` (one Rust enum; `Display` is the message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscussionError {
    Validation(String),
    Reconstruction(String),
}

impl fmt::Display for DiscussionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(message) | Self::Reconstruction(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for DiscussionError {}

fn invalid(message: impl Into<String>) -> DiscussionError {
    DiscussionError::Validation(message.into())
}

fn unreconstructable(message: impl Into<String>) -> DiscussionError {
    DiscussionError::Reconstruction(message.into())
}

fn validation<T>(message: impl Into<String>) -> Result<T, DiscussionError> {
    Err(invalid(message))
}

/// PARITY: `DiscussionLimits` (finite per-user-send scheduling ceilings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscussionLimits {
    pub max_rounds: usize,
    pub max_messages: usize,
}

impl Default for DiscussionLimits {
    fn default() -> Self {
        Self {
            max_rounds: MAX_DISCUSSION_ROUNDS,
            max_messages: MAX_DISCUSSION_MESSAGES,
        }
    }
}

impl DiscussionLimits {
    pub fn new(max_rounds: usize, max_messages: usize) -> Result<Self, DiscussionError> {
        if max_rounds == 0 || max_messages == 0 {
            return validation("scheduling limits must be positive integers");
        }
        Ok(Self {
            max_rounds,
            max_messages,
        })
    }
}

/// PARITY: `DiscussionMember` — one immutable local or peer member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscussionMember {
    pub member_id: String,
    pub profile: String,
    pub handle: String,
    pub display_name: String,
    pub target: Value,
}

/// PARITY: `DiscussionRoom` — validated projection of one active hosted room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscussionRoom {
    pub room_id: String,
    pub name: String,
    pub members: Vec<DiscussionMember>,
    pub gateway_id: String,
    pub authority_epoch: i64,
}

/// PARITY: `persistence.gateway.hosted_rooms.HostedTaskIdentity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedTaskIdentity {
    pub room_id: String,
    pub task_id: String,
    pub thread_id: String,
    pub turn_id: String,
}

/// PARITY: `DiscussionTaskPlan` — one deterministic member turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscussionTaskPlan {
    pub identity: HostedTaskIdentity,
    pub payload: Value,
    pub discussion_event_id: String,
    pub member: DiscussionMember,
    pub member_index: usize,
    pub round_index: usize,
    pub seen_through_seq: i64,
}

/// PARITY: `DiscussionDecision` — result of replaying one room's policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscussionDecision {
    pub status: String,
    pub reason: String,
    pub discussion_event_id: Option<String>,
    pub source_event_seq: Option<i64>,
    pub thread_id: Option<String>,
    pub task: Option<DiscussionTaskPlan>,
    pub continues: i64,
}

impl DiscussionDecision {
    fn new(status: &str, reason: &str) -> Self {
        Self {
            status: status.to_owned(),
            reason: reason.to_owned(),
            discussion_event_id: None,
            source_event_seq: None,
            thread_id: None,
            task: None,
            continues: 0,
        }
    }
}

/// PARITY: `EventPlan` — one idempotent append for `hosted_rooms.append_event`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPlan {
    pub event_id: String,
    pub kind: String,
    pub actor: Value,
    pub payload: Value,
    pub authority_gateway_id: String,
    pub authority_epoch: i64,
}

impl EventPlan {
    /// PARITY: `EventPlan.append_kwargs` — field order matches the dataclass.
    pub fn append_kwargs(&self, room_id: &str) -> Value {
        json!({
            "room_id": room_id,
            "event_id": self.event_id,
            "kind": self.kind,
            "actor": self.actor,
            "payload": self.payload,
            "authority_gateway_id": self.authority_gateway_id,
            "authority_epoch": self.authority_epoch,
        })
    }
}

/// PARITY: `PublicationPlan` — ordered visible and terminal effects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationPlan {
    pub task_id: String,
    pub terminal_kind: String,
    pub events: Vec<EventPlan>,
}

#[derive(Debug, Clone)]
struct ValidatedEvent {
    seq: i64,
    event_id: String,
    kind: String,
    actor: Value,
    payload: Value,
}

// -- leaf validation helpers (hosted_rooms_common / driver / context rules) ---

fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(items) => items.is_empty(),
    }
}

fn py_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => {
            if *flag {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Some(other) => other.to_string(),
    }
}

fn as_str(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn as_i64(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

fn object<'a>(value: &'a Value, label: &str) -> Result<&'a Map<String, Value>, DiscussionError> {
    value
        .as_object()
        .ok_or_else(|| invalid(format!("{label} must be an object")))
}

fn valid_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

fn identifier(value: Option<&Value>, label: &str) -> Result<String, DiscussionError> {
    let raw = as_str(value).ok_or_else(|| invalid(format!("{label} must be a string")))?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_IDENTIFIER_CHARS
        || !valid_identifier(trimmed)
    {
        return validation(format!("invalid {label}"));
    }
    Ok(trimmed.to_owned())
}

fn bounded_int(
    value: Option<&Value>,
    low: i64,
    high: Option<i64>,
    message: &str,
) -> Result<i64, DiscussionError> {
    let number = as_i64(value).ok_or_else(|| invalid(message))?;
    if number < low || high.is_some_and(|maximum| number > maximum) {
        return validation(message);
    }
    Ok(number)
}

fn positive_int(value: Option<&Value>, label: &str) -> Result<i64, DiscussionError> {
    bounded_int(
        value,
        1,
        None,
        &format!("{label} must be a positive integer"),
    )
}

fn zero_based_int(
    value: Option<&Value>,
    label: &str,
    maximum: i64,
) -> Result<i64, DiscussionError> {
    bounded_int(
        value,
        0,
        Some(maximum),
        &format!("{label} must be an integer between 0 and {maximum}"),
    )
}

fn exact_fields<'a>(
    value: &'a Value,
    label: &str,
    required: &[&str],
    optional: &[&str],
) -> Result<&'a Map<String, Value>, DiscussionError> {
    let map = object(value, label)?;
    let mut missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|field| !map.contains_key(*field))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return validation(format!("{label} is missing fields: {}", missing.join(", ")));
    }
    let mut unknown: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|field| !required.contains(field) && !optional.contains(field))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return validation(format!(
            "{label} has unknown fields: {}",
            unknown.join(", ")
        ));
    }
    Ok(map)
}

/// PARITY: `hosted_rooms_common.compact_json` (sorted keys, no separators,
/// Python's `ensure_ascii` escaping). serde_json with `preserve_order` needs an
/// explicit recursive sort to match `json.dumps(sort_keys=True, ...)`.
fn compact_json(value: &Value, ensure_ascii: bool) -> String {
    let mut out = String::new();
    write_compact(value, ensure_ascii, &mut out);
    out
}

fn write_compact(value: &Value, ensure_ascii: bool, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => write_json_string(text, ensure_ascii, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_compact(item, ensure_ascii, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_string(key, ensure_ascii, out);
                out.push(':');
                write_compact(&map[key], ensure_ascii, out);
            }
            out.push('}');
        }
    }
}

fn write_json_string(text: &str, ensure_ascii: bool, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if ensure_ascii && (c as u32) > 0x7f => {
                let code = c as u32;
                if code <= 0xffff {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    let adjusted = code - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (adjusted >> 10),
                        0xdc00 + (adjusted & 0x3ff)
                    ));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hex_only(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn casefold(value: &str) -> String {
    value.to_lowercase()
}

fn mentions(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'@'
            && index + 1 < bytes.len()
            && bytes[index + 1].is_ascii_alphanumeric()
        {
            let mut end = index + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'.' | b'_' | b':' | b'-'))
            {
                end += 1;
            }
            found.push(casefold(&text[index + 1..end]));
            index = end;
        } else {
            index += 1;
        }
    }
    found
}

fn utf8_truncate(value: &Value, max_bytes: usize, suffix: &str) -> String {
    let text = py_text(Some(value));
    if text.len() <= max_bytes {
        return text;
    }
    let suffix_bytes = suffix.len();
    let limit = max_bytes.saturating_sub(suffix_bytes);
    let bytes = text.as_bytes();
    let mut cut = limit.min(bytes.len());
    while cut > 0 && std::str::from_utf8(&bytes[..cut]).is_err() {
        cut -= 1;
    }
    let prefix = &text[..cut];
    if prefix.is_empty() {
        suffix.trim().to_owned()
    } else {
        format!("{prefix}{suffix}")
    }
}

// -- attachment manifest rules (session_rules.hosted_attachments) ------------

fn manifest_entry(value: &Value) -> Result<Value, DiscussionError> {
    let map = exact_fields(
        value,
        "attachment manifest",
        &["attachment_id", "kind", "name", "size", "mime"],
        &[],
    )?;
    let size = as_i64(map.get("size"))
        .filter(|size| *size > 0 && *size <= MAX_ATTACHMENT_BYTES as i64)
        .ok_or_else(|| invalid("attachment size is outside the per-file limit"))?;
    let kind = as_str(map.get("kind"))
        .filter(|kind| matches!(*kind, "image" | "pdf" | "file"))
        .ok_or_else(|| invalid("attachment kind must be image, pdf, or file"))?;
    let mime = as_str(map.get("mime"))
        .map(|mime| mime.trim().to_lowercase())
        .filter(|mime| !mime.is_empty() && mime.len() <= 127 && valid_mime(mime))
        .ok_or_else(|| invalid("attachment mime is invalid"))?;
    if kind == "image" && !mime.starts_with("image/") {
        return validation("image attachments require an image MIME type");
    }
    if kind == "pdf" && mime != "application/pdf" {
        return validation("PDF attachments require application/pdf");
    }
    let attachment_id = as_str(map.get("attachment_id"))
        .filter(|id| id.starts_with("att_") && id.len() == 36 && hex_only(&id[4..], 32))
        .ok_or_else(|| invalid("invalid attachment_id"))?
        .to_owned();
    let name = as_str(map.get("name"))
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && name.chars().count() <= 255
                && *name != "."
                && *name != ".."
                && !name.contains(&['/', '\\', '\0', '\n', '\r'][..])
        })
        .ok_or_else(|| invalid("attachment name must be a bounded basename"))?
        .to_owned();
    Ok(json!({
        "attachment_id": attachment_id,
        "kind": kind,
        "name": name,
        "size": size,
        "mime": mime,
    }))
}

fn valid_mime(mime: &str) -> bool {
    let Some((major, minor)) = mime.split_once('/') else {
        return false;
    };
    let valid_part = |part: &str| {
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        first.is_ascii_alphanumeric()
            && chars.all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '!' | '#' | '$' | '&' | '^' | '_' | '.' | '+' | '-')
            })
    };
    valid_part(major) && valid_part(minor)
}

fn validate_manifest(value: &Value) -> Result<Vec<Value>, DiscussionError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid("attachments must be a list"))?;
    if items.len() > MAX_ATTACHMENTS_PER_MESSAGE {
        return validation("attachments must contain at most 8 entries");
    }
    let normalized: Vec<Value> = items.iter().map(manifest_entry).collect::<Result<_, _>>()?;
    let ids: BTreeSet<&str> = normalized
        .iter()
        .filter_map(|item| as_str(item.get("attachment_id")))
        .collect();
    if ids.len() != normalized.len() {
        return validation("attachment ids must be unique within one message");
    }
    let total: i64 = normalized
        .iter()
        .filter_map(|item| as_i64(item.get("size")))
        .sum();
    if total > MAX_MESSAGE_ATTACHMENT_BYTES as i64 {
        return validation("attachments exceed the per-message total size limit");
    }
    Ok(normalized)
}

/// PARITY: `hosted_room_driver.validate_bound_task_manifest`.
fn validate_bound_task_manifest(value: &Value) -> Result<Vec<Value>, DiscussionError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid("attachments must be a non-empty list"))?;
    if items.is_empty() {
        return validation("attachments must be a non-empty list");
    }
    let mut event_ids = Vec::with_capacity(items.len());
    let mut stripped = Vec::with_capacity(items.len());
    for item in items {
        if !item.is_object() || item.get("event_id").is_none() {
            return validation("task attachment requires event_id");
        }
        event_ids.push(identifier(item.get("event_id"), "attachment event_id")?);
        let mut copy = item.as_object().unwrap().clone();
        copy.remove("event_id");
        stripped.push(Value::Object(copy));
    }
    let manifest = validate_task_manifest(&Value::Array(stripped))?;
    let mut out = Vec::with_capacity(manifest.len());
    for (mut entry, event_id) in manifest.into_iter().zip(event_ids) {
        if let Some(map) = entry.as_object_mut() {
            map.insert("event_id".to_owned(), Value::String(event_id));
        }
        out.push(entry);
    }
    Ok(out)
}

fn validate_task_manifest(value: &Value) -> Result<Vec<Value>, DiscussionError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid("task attachments must be a list"))?;
    if items.len() > MAX_TASK_ATTACHMENTS {
        return validation("task attachments must contain at most 16 entries");
    }
    let normalized: Vec<Value> = items.iter().map(manifest_entry).collect::<Result<_, _>>()?;
    let ids: BTreeSet<&str> = normalized
        .iter()
        .filter_map(|item| as_str(item.get("attachment_id")))
        .collect();
    if ids.len() != normalized.len() {
        return validation("task attachment ids must be unique");
    }
    let total: i64 = normalized
        .iter()
        .filter_map(|item| as_i64(item.get("size")))
        .sum();
    if total > MAX_TASK_ATTACHMENT_BYTES as i64 {
        return validation("task attachments exceed the aggregate byte limit");
    }
    Ok(normalized)
}

/// PARITY: `hosted_room_task_input.validate_task_input`.
fn validate_task_input(value: &Value) -> Result<Value, DiscussionError> {
    let map = value
        .as_object()
        .ok_or_else(|| invalid("invalid task input context"))?;
    if map.len() != 2 || !map.contains_key("watermark") || !map.contains_key("event_seqs") {
        return validation("invalid task input context");
    }
    let watermark = as_i64(map.get("watermark"))
        .filter(|value| *value >= 0)
        .ok_or_else(|| invalid("invalid task input watermark"))?;
    let seqs = map
        .get("event_seqs")
        .and_then(Value::as_array)
        .filter(|seqs| (1..=MAX_TASK_INPUT_EVENTS).contains(&seqs.len()))
        .ok_or_else(|| invalid("task input context exceeded its bound"))?;
    let mut previous = watermark;
    for seq in seqs {
        let number = as_i64(Some(seq)).filter(|number| *number > previous);
        let Some(number) = number else {
            return validation("task input sequences must be increasing after the watermark");
        };
        previous = number;
    }
    Ok(json!({ "watermark": watermark, "event_seqs": seqs }))
}

/// PARITY: `session_rules.hosted_rooms.validate_context`.
fn validate_context(room_context: Option<&Value>) -> Result<Value, DiscussionError> {
    let empty = json!({"purpose": "", "notes": "", "routing": "everyone", "lead_member_id": ""});
    let Some(value) = room_context else {
        return Ok(empty);
    };
    let mut context = empty.as_object().unwrap().clone();
    for (key, default) in [
        ("purpose", ""),
        ("notes", ""),
        ("routing", "everyone"),
        ("lead_member_id", ""),
    ] {
        let raw = value
            .get(key)
            .filter(|raw| !is_falsy(raw))
            .map(|raw| py_text(Some(raw)))
            .unwrap_or_else(|| default.to_owned());
        context.insert(key.to_owned(), Value::String(raw));
    }
    let purpose = as_str(context.get("purpose"))
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let notes = as_str(context.get("notes")).unwrap().trim().to_owned();
    let routing = as_str(context.get("routing")).unwrap().to_owned();
    if purpose.chars().count() > MAX_PURPOSE_CHARS {
        return validation("purpose must be at most 500 characters");
    }
    if notes.len() > MAX_NOTES_BYTES {
        return validation("notes must be at most 4096 bytes");
    }
    if !matches!(routing.as_str(), "everyone" | "lead" | "auto") {
        return validation("routing must be 'everyone', 'lead' or 'auto'");
    }
    let lead = as_str(context.get("lead_member_id")).unwrap().trim().to_owned();
    if routing == "lead" && lead.is_empty() {
        return validation("lead routing needs a lead_member_id");
    }
    context.insert("purpose".to_owned(), Value::String(purpose));
    context.insert("notes".to_owned(), Value::String(notes));
    context.insert("routing".to_owned(), Value::String(routing.clone()));
    context.insert(
        "lead_member_id".to_owned(),
        Value::String(if routing == "lead" { lead } else { String::new() }),
    );
    Ok(Value::Object(context))
}

/// PARITY: `hosted_room_context.scheduled_post_kind`.
fn scheduled_post_kind(actor: &Value) -> Option<&'static str> {
    if as_str(actor.get("kind")) != Some("user") {
        return None;
    }
    let actor_id = as_str(actor.get("id")).unwrap_or("");
    if actor_id.starts_with("cron-notice:") {
        Some("notice")
    } else if actor_id.starts_with("cron:") {
        Some("post")
    } else {
        None
    }
}

pub fn turn_round(turn_id: &str) -> Option<usize> {
    parse_turn_id(turn_id).map(|turn| turn.1)
}

fn parse_turn_id(turn_id: &str) -> Option<(i64, usize, usize, i64, String)> {
    let source_digits = turn_id.strip_prefix('d')?;
    let (source_digits, rest) = leading_number(source_digits);
    if source_digits.is_empty() || source_digits.starts_with('0') {
        return None;
    }
    let source = source_digits.parse::<i64>().ok()?;
    let rest = rest.strip_prefix(".r")?;
    let (round_digits, rest) = leading_number(rest);
    if round_digits.is_empty() || (round_digits.len() > 1 && round_digits.starts_with('0')) {
        return None;
    }
    let round = round_digits.parse::<usize>().ok()?;
    let rest = rest.strip_prefix(".p")?;
    let position = rest.chars().next()?;
    if !('0'..='5').contains(&position) {
        return None;
    }
    let rest = rest.get(1..)?.strip_prefix(".s")?;
    let (seen_digits, rest) = leading_number(rest);
    if seen_digits.is_empty() || seen_digits.starts_with('0') {
        return None;
    }
    let seen = seen_digits.parse::<i64>().ok()?;
    let member = rest.strip_prefix(".m")?;
    if !hex_only(member, 24) {
        return None;
    }
    Some((
        source,
        round,
        position.to_digit(10)? as usize,
        seen,
        member.to_owned(),
    ))
}

fn leading_number(text: &str) -> (&str, &str) {
    let end = text
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(text.len());
    (&text[..end], &text[end..])
}

// -- roster, room, user payload ---------------------------------------------

fn remote_member_fields() -> &'static [&'static str] {
    &[
        "connectionId",
        "connectionKind",
        "connectionLabel",
        "connection_id",
        "connection_kind",
        "connection_label",
        "remoteSource",
        "route",
        "sourceMissing",
        "sourceReachable",
        "sourceScoped",
        "targetProfile",
        "target_profile",
    ]
}

fn validate_member_target(
    value: Option<&Value>,
    profile: &str,
    known_profiles: &BTreeSet<String>,
    index: usize,
) -> Result<Value, DiscussionError> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        if !known_profiles.contains(profile) {
            return validation(format!(
                "member {index} profile '{profile}' is not local to this gateway"
            ));
        }
        return Ok(json!({"kind": "local", "profile": profile}));
    };
    if !value.is_object() {
        return validation(format!("member {index} target must be an object"));
    }
    let kind = as_str(value.get("kind")).unwrap_or("");
    if !matches!(kind, "local" | "peer") {
        return validation(format!("member {index} target kind must be local or peer"));
    }
    let fields: &[&str] = if kind == "local" {
        &["kind", "profile"]
    } else {
        &[
            "kind",
            "peer_id",
            "installation_id",
            "profile",
            "capability_digest",
        ]
    };
    let map = exact_fields(value, &format!("member {index} {kind} target"), fields, &[])?;
    let target_profile = identifier(
        map.get("profile"),
        &format!("member {index} target profile"),
    )?;
    if target_profile != profile {
        return validation(format!(
            "member {index} {kind} target profile does not match member profile"
        ));
    }
    if kind == "local" {
        if !known_profiles.contains(profile) {
            return validation(format!(
                "member {index} profile '{profile}' is not local to this gateway"
            ));
        }
        return Ok(json!({"kind": "local", "profile": profile}));
    }
    let digest = as_str(map.get("capability_digest")).unwrap_or("");
    if !hex_only(digest, 64) {
        return validation("member capability_digest must be a sha256 digest");
    }
    Ok(json!({
        "kind": "peer",
        "peer_id": identifier(map.get("peer_id"), &format!("member {index} peer_id"))?,
        "installation_id": identifier(map.get("installation_id"), &format!("member {index} installation_id"))?,
        "profile": target_profile,
        "capability_digest": digest,
    }))
}

fn validate_member(
    raw: &Value,
    index: usize,
    known_profiles: &BTreeSet<String>,
) -> Result<DiscussionMember, DiscussionError> {
    if !raw.is_object() {
        return validation(format!("member {index} must be an object"));
    }
    let remote: Vec<&str> = remote_member_fields()
        .iter()
        .copied()
        .filter(|field| raw.get(*field).is_some())
        .collect();
    if !remote.is_empty() {
        let mut sorted = remote;
        sorted.sort_unstable();
        return validation(format!(
            "member {index} contains cross-gateway fields: {}",
            sorted.join(", ")
        ));
    }
    let map = exact_fields(
        raw,
        &format!("member {index}"),
        &["member_id", "profile", "handle"],
        &["display_name", "target"],
    )?;
    let member_id = identifier(map.get("member_id"), &format!("member {index} id"))?;
    let profile = identifier(map.get("profile"), &format!("member {index} profile"))?;
    let handle = identifier(map.get("handle"), &format!("member {index} handle"))?;
    let target = validate_member_target(map.get("target"), &profile, known_profiles, index)?;
    let display_name = as_str(map.get("display_name")).unwrap_or("");
    if display_name.chars().count() > MAX_ACTOR_LABEL_CHARS {
        return validation(format!("member {index} display_name is too long"));
    }
    Ok(DiscussionMember {
        member_id,
        profile,
        handle,
        display_name: display_name.trim().to_owned(),
        target,
    })
}

/// PARITY: `validate_roster` — frozen 2-6 member roster of local profiles.
pub fn validate_roster<S: AsRef<str>>(
    value: &Value,
    local_profiles: &[S],
) -> Result<Vec<DiscussionMember>, DiscussionError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid("members must be a list"))?;
    if !(MIN_DISCUSSION_MEMBERS..=MAX_DISCUSSION_MEMBERS).contains(&items.len()) {
        return validation(format!(
            "members must contain between {MIN_DISCUSSION_MEMBERS} and {MAX_DISCUSSION_MEMBERS} entries"
        ));
    }
    let known: BTreeSet<String> = local_profiles
        .iter()
        .map(|profile| {
            identifier(
                Some(&Value::String(profile.as_ref().to_owned())),
                "local profile",
            )
        })
        .collect::<Result<_, _>>()?;
    let mut members = Vec::with_capacity(items.len());
    let mut targets: BTreeSet<String> = BTreeSet::new();
    let mut handles: BTreeSet<String> = BTreeSet::from(["all".to_owned(), "everyone".to_owned()]);
    let mut member_ids: BTreeSet<String> = BTreeSet::new();
    for (index, raw) in items.iter().enumerate() {
        let member = validate_member(raw, index, &known)?;
        let unique = if as_str(member.target.get("kind")) == Some("peer") {
            "targets"
        } else {
            "profiles"
        };
        let entries = [
            (
                casefold(&compact_json(&member.target, false)),
                &mut targets,
                format!("member {unique} must be unique"),
            ),
            (
                casefold(&member.handle),
                &mut handles,
                "member handles must be unique and cannot reserve @all or @everyone".to_owned(),
            ),
            (
                casefold(&member.member_id),
                &mut member_ids,
                "member ids must be unique".to_owned(),
            ),
        ];
        for (key, seen, message) in entries {
            if seen.contains(&key) {
                return validation(message);
            }
            seen.insert(key);
        }
        members.push(member);
    }
    Ok(members)
}

/// PARITY: `validate_room` — project a room row into the policy shape.
pub fn validate_room<S: AsRef<str>>(
    value: &Value,
    local_profiles: &[S],
) -> Result<DiscussionRoom, DiscussionError> {
    let map = object(value, "room")?;
    if map
        .get("disbanded_at")
        .is_some_and(|value| !value.is_null())
    {
        return validation("room is disbanded");
    }
    let room_id = identifier(map.get("room_id"), "room_id")?;
    let name = as_str(map.get("name"))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| invalid("room name must be a non-empty string"))?;
    if name.chars().count() > MAX_ROOM_NAME_CHARS {
        return validation("room name is too long");
    }
    let gateway_id = identifier(map.get("authority_gateway_id"), "authority_gateway_id")?;
    let authority_epoch = positive_int(map.get("authority_epoch"), "authority_epoch")?;
    let members = validate_roster(map.get("members").unwrap_or(&Value::Null), local_profiles)?;
    Ok(DiscussionRoom {
        room_id,
        name: name.to_owned(),
        members,
        gateway_id,
        authority_epoch,
    })
}

/// PARITY: `validate_user_payload` — exact `message.user` payload.
pub fn validate_user_payload(value: &Value) -> Result<Value, DiscussionError> {
    let map = exact_fields(
        value,
        "user payload",
        &["text", "thread_id"],
        &["attachments"],
    )?;
    let mut normalized = json!({"thread_id": identifier(map.get("thread_id"), "thread_id")?});
    if let Some(attachments) = map.get("attachments") {
        normalized["attachments"] = Value::Array(validate_manifest(attachments)?);
    }
    let text = as_str(map.get("text"))
        .filter(|text| text.len() <= MAX_USER_TEXT_BYTES)
        .ok_or_else(|| invalid("user payload text must be a bounded string"))?;
    let trimmed = text.trim();
    if trimmed.is_empty() && normalized.get("attachments").is_none_or(is_falsy) {
        return validation("user payload must contain text or attachments");
    }
    normalized["text"] = Value::String(trimmed.to_owned());
    Ok(normalized)
}

/// PARITY: `is_pass_text` — settled member result that means Discussion silence.
pub fn is_pass_text(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    let without_open = trimmed.strip_prefix('(').unwrap_or(trimmed);
    let Some(rest) = without_open
        .trim_start()
        .get(..4)
        .filter(|part| part.eq_ignore_ascii_case("pass"))
    else {
        return false;
    };
    let mut rest = &without_open.trim_start()[rest.len()..];
    rest = rest.trim_start();
    rest = rest.strip_prefix(')').unwrap_or(rest);
    rest = rest.strip_prefix('.').unwrap_or(rest);
    rest.is_empty()
}

fn value_is_pass(value: &Value) -> bool {
    is_pass_text(&py_text(Some(value)))
}

/// PARITY: `resolve_mentions` — handles against the frozen roster.
pub fn resolve_mentions(
    texts: &[&str],
    members: &[DiscussionMember],
    default_all: bool,
) -> Vec<DiscussionMember> {
    let by_handle: BTreeMap<String, &DiscussionMember> = members
        .iter()
        .map(|member| (casefold(&member.handle), member))
        .collect();
    let mut mentioned: BTreeSet<String> = BTreeSet::new();
    let mut everyone = false;
    for text in texts {
        for handle in mentions(text) {
            if handle == "all" || handle == "everyone" {
                everyone = true;
            } else if by_handle.contains_key(&handle) {
                mentioned.insert(handle);
            }
        }
    }
    if everyone || (default_all && mentioned.is_empty()) {
        return members.to_vec();
    }
    members
        .iter()
        .filter(|member| mentioned.contains(&casefold(&member.handle)))
        .cloned()
        .collect()
}

// -- typed room events -------------------------------------------------------

fn member_actor(member: &DiscussionMember, display_name: bool) -> Value {
    let mut actor = json!({
        "kind": "member",
        "id": member.member_id,
        "profile": member.profile,
    });
    let peer_id = peer_id(member);
    if let Some(peer_id) = peer_id {
        actor["connection_id"] = Value::String(peer_id.to_owned());
    }
    if display_name && !member.display_name.is_empty() {
        actor["display_name"] = Value::String(member.display_name.clone());
    }
    actor
}

fn peer_id(member: &DiscussionMember) -> Option<&str> {
    if as_str(member.target.get("kind")) == Some("peer") {
        as_str(member.target.get("peer_id"))
    } else {
        None
    }
}

fn require_gateway_actor(
    actor: &Value,
    room: &DiscussionRoom,
    message: &str,
) -> Result<(), DiscussionError> {
    if as_str(actor.get("kind")) != Some("gateway")
        || as_str(actor.get("id")) != Some(room.gateway_id.as_str())
    {
        return validation(message);
    }
    Ok(())
}

fn member_by_id<'a>(
    room: &'a DiscussionRoom,
    member_id: Option<&Value>,
) -> Result<&'a DiscussionMember, DiscussionError> {
    let normalized = identifier(member_id, "member_id")?;
    room.members
        .iter()
        .find(|member| member.member_id == normalized)
        .ok_or_else(|| invalid(format!("unknown Discussion member '{normalized}'")))
}

fn validate_turn_coordinates(
    payload: &Value,
    room: &DiscussionRoom,
) -> Result<(), DiscussionError> {
    member_by_id(room, payload.get("member_id"))?;
    zero_based_int(
        payload.get("member_index"),
        "member_index",
        (MAX_DISCUSSION_MEMBERS - 1) as i64,
    )?;
    positive_int(payload.get("round_index"), "round_index")?;
    for field in TURN_COORDINATE_FIELDS {
        identifier(payload.get(*field), field)?;
    }
    Ok(())
}

fn all_failure_reasons() -> &'static [&'static str] {
    REASON_CODES
}

fn validate_user_event(payload: &Value, actor: &Value) -> Result<Value, DiscussionError> {
    let normalized = validate_user_payload(payload)?;
    if as_str(actor.get("kind")) != Some("user") {
        return validation("message.user requires a user actor");
    }
    Ok(normalized)
}

fn validate_member_message(
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    let mut required = TURN_COORDINATE_FIELDS.to_vec();
    required.push("text");
    exact_fields(
        payload,
        "message.member payload",
        &required,
        &["attachments", "recipient_member_ids"],
    )?;
    let mut normalized = payload.as_object().unwrap().clone();
    let message_attachments = normalized
        .get("attachments")
        .map(|attachments| validate_manifest(attachments))
        .transpose()?;
    if let Some(attachments) = message_attachments {
        normalized.insert("attachments".to_owned(), Value::Array(attachments));
    }
    if let Some(recipients) = normalized.get("recipient_member_ids") {
        let list = recipients
            .as_array()
            .filter(|list| !list.is_empty())
            .ok_or_else(|| invalid("recipient_member_ids must be a non-empty list"))?;
        let mut seen = BTreeSet::new();
        for recipient in list {
            let member = member_by_id(room, Some(recipient))?;
            seen.insert(member.member_id.clone());
        }
        if seen.len() != list.len() {
            return validation("recipient_member_ids must be unique");
        }
        normalized.insert(
            "recipient_member_ids".to_owned(),
            Value::Array(seen.into_iter().map(Value::String).collect()),
        );
    }
    let payload_value = Value::Object(normalized);
    validate_turn_coordinates(&payload_value, room)?;
    let text = as_str(payload_value.get("text")).unwrap_or("");
    if text.trim().is_empty() || value_is_pass(&payload_value["text"]) {
        return validation("message.member text must be a non-pass string");
    }
    let member = member_by_id(room, payload_value.get("member_id"))?;
    let mut expected = member_actor(member, false).as_object().unwrap().clone();
    expected.insert(
        "connection_id".to_owned(),
        peer_id(member).map_or(Value::Null, |id| Value::String(id.to_owned())),
    );
    let expected = Value::Object(expected);
    for (key, value) in expected.as_object().unwrap() {
        if actor.get(key.as_str()).unwrap_or(&Value::Null) != value {
            return validation("message.member actor does not match roster");
        }
    }
    Ok(payload_value)
}

fn terminal_fields(kind: &str) -> (&'static [&'static str], &'static [&'static str]) {
    let required: &'static [&'static str] = match kind {
        "turn.settled" => &[
            "discussion_event_id",
            "member_id",
            "member_index",
            "round_index",
            "task_id",
            "thread_id",
            "turn_id",
            "seen_through_seq",
            "message_event_id",
            "passed",
        ],
        "turn.failed" => &[
            "discussion_event_id",
            "member_id",
            "member_index",
            "round_index",
            "task_id",
            "thread_id",
            "turn_id",
            "seen_through_seq",
            "error",
        ],
        "turn.cancelled" => &[
            "discussion_event_id",
            "member_id",
            "member_index",
            "round_index",
            "task_id",
            "thread_id",
            "turn_id",
            "seen_through_seq",
            "reason",
        ],
        "turn.deferred" => &[
            "discussion_event_id",
            "member_id",
            "member_index",
            "round_index",
            "task_id",
            "thread_id",
            "turn_id",
            "seen_through_seq",
            "execution_generation",
            "reason",
        ],
        _ => &[],
    };
    let optional: &'static [&'static str] = if kind == "turn.failed" {
        &["reason_code"]
    } else {
        &[]
    };
    (required, optional)
}

fn validate_terminal_event(
    kind: &str,
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    let (required, optional) = terminal_fields(kind);
    exact_fields(payload, &format!("{kind} payload"), required, optional)?;
    validate_turn_coordinates(payload, room)?;
    positive_int(payload.get("seen_through_seq"), "seen_through_seq")?;
    if actor
        .get("connection_id")
        .is_some_and(|value| !value.is_null())
    {
        return validation(format!("{kind} requires a gateway actor"));
    }
    require_gateway_actor(actor, room, &format!("{kind} requires a gateway actor"))?;
    if kind == "turn.settled" {
        let passed = payload
            .get("passed")
            .and_then(Value::as_bool)
            .ok_or_else(|| invalid("turn.settled passed must be a boolean"))?;
        let message_event_id = payload.get("message_event_id");
        if !passed {
            identifier(message_event_id, "message_event_id")?;
        } else if message_event_id.is_some_and(|value| !value.is_null()) {
            return validation("a passed turn cannot reference a member message");
        }
        return Ok(payload.clone());
    }
    let field = if kind == "turn.failed" {
        "error"
    } else {
        "reason"
    };
    let text = as_str(payload.get(field)).unwrap_or("");
    if text.trim().is_empty() {
        return validation(format!("{kind} {field} must be non-empty"));
    }
    if kind == "turn.deferred" {
        positive_int(payload.get("execution_generation"), "execution_generation")?;
    }
    if kind == "turn.failed" {
        if let Some(code) = as_str(payload.get("reason_code")) {
            if !all_failure_reasons().contains(&code) {
                return validation(
                    "turn.failed reason_code must use the shared failure vocabulary",
                );
            }
        }
    }
    Ok(payload.clone())
}

fn validate_gateway_event(
    kind: &str,
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    let (fields, identifier_fields): (&[&str], &[&str]) = match kind {
        "room.activity" => (
            &["status", "reason_code", "thread_id", "discussion_event_id"],
            &["reason_code", "thread_id", "discussion_event_id"],
        ),
        "room.stop_requested" => (&["cancel_id"], &["cancel_id"]),
        _ => (&[], &[]),
    };
    exact_fields(payload, &format!("{kind} payload"), fields, &[])?;
    if kind == "room.activity"
        && !matches!(as_str(payload.get("status")), Some("settled" | "bounded"))
    {
        return validation("invalid room.activity status");
    }
    for field in identifier_fields {
        identifier(payload.get(*field), field)?;
    }
    require_gateway_actor(actor, room, &format!("{kind} requires the room gateway"))?;
    Ok(payload.clone())
}

fn validate_assignment_event(
    kind: &str,
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    exact_fields(
        payload,
        &format!("{kind} payload"),
        &[
            "discussion_event_id",
            "thread_id",
            "task_id",
            "lead_member_id",
            "member_ids",
            "fallback",
        ],
        &[],
    )?;
    require_gateway_actor(actor, room, &format!("{kind} requires the room gateway"))?;
    let roster: BTreeSet<&str> = room
        .members
        .iter()
        .map(|member| member.member_id.as_str())
        .collect();
    let member_ids = payload.get("member_ids").and_then(Value::as_array);
    let valid = member_ids.is_some_and(|ids| {
        !ids.is_empty()
            && ids
                .iter()
                .all(|id| as_str(Some(id)).is_some_and(|id| roster.contains(id)))
    }) && as_str(payload.get("lead_member_id")).is_some_and(|id| roster.contains(id))
        && payload.get("fallback").and_then(Value::as_bool).is_some();
    if !valid {
        return validation(format!("{kind} must name seated members and a seated lead"));
    }
    Ok(payload.clone())
}

fn validate_routed_event(
    kind: &str,
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    exact_fields(
        payload,
        &format!("{kind} payload"),
        &[
            "discussion_event_id",
            "thread_id",
            "member_ids",
            "everyone",
            "fallback",
        ],
        &[],
    )?;
    require_gateway_actor(actor, room, &format!("{kind} requires the room gateway"))?;
    for field in ["discussion_event_id", "thread_id"] {
        identifier(payload.get(field), field)?;
    }
    let everyone = payload.get("everyone").and_then(Value::as_bool);
    let roster: BTreeSet<&str> = room
        .members
        .iter()
        .map(|member| member.member_id.as_str())
        .collect();
    let member_ids = payload.get("member_ids").and_then(Value::as_array);
    let valid = everyone.is_some()
        && payload.get("fallback").and_then(Value::as_bool).is_some()
        && member_ids.is_some_and(|ids| {
            let unique: BTreeSet<&str> = ids.iter().filter_map(|id| as_str(Some(id))).collect();
            unique.len() == ids.len()
                && unique.iter().all(|id| roster.contains(id))
                && (everyone == Some(true) && ids.is_empty()
                    || everyone == Some(false) && !ids.is_empty())
        });
    if !valid {
        return validation(format!("{kind} must name seated members or everyone"));
    }
    Ok(payload.clone())
}

fn validate_continued_event(
    kind: &str,
    payload: &Value,
    actor: &Value,
    room: &DiscussionRoom,
) -> Result<Value, DiscussionError> {
    exact_fields(
        payload,
        &format!("{kind} payload"),
        &["discussion_event_id", "thread_id", "grant"],
        &[],
    )?;
    require_gateway_actor(actor, room, &format!("{kind} requires the room gateway"))?;
    for field in ["discussion_event_id", "thread_id"] {
        identifier(payload.get(field), field)?;
    }
    bounded_int(
        payload.get("grant"),
        1,
        Some(MAX_DISCUSSION_CONTINUES),
        &format!("{kind} grant must be a positive integer"),
    )?;
    Ok(payload.clone())
}

fn is_epoch_stamped(kind: &str) -> bool {
    TERMINAL_KINDS.contains(&kind)
        || matches!(
            kind,
            "message.member"
                | "room.assignment"
                | "room.routed"
                | "room.continued"
                | "room.activity"
                | "room.stop_requested"
        )
}

fn validate_event(
    raw: &Value,
    room: &DiscussionRoom,
    previous_seq: i64,
) -> Result<ValidatedEvent, DiscussionError> {
    let map = object(raw, "room event")?;
    if as_str(map.get("room_id")) != Some(room.room_id.as_str()) {
        return validation("room event belongs to a different room");
    }
    let seq = positive_int(map.get("seq"), "event seq")?;
    if seq <= previous_seq {
        return validation("room events must be in strict sequence order");
    }
    let event_id = identifier(map.get("event_id"), "event_id")?;
    let kind = as_str(map.get("kind")).ok_or_else(|| invalid("event kind must be a string"))?;
    let actor = map
        .get("actor")
        .ok_or_else(|| invalid("event actor must be an object"))?;
    if !actor.is_object() {
        return validation("event actor must be an object");
    }
    let payload = map
        .get("payload")
        .ok_or_else(|| invalid("event payload must be an object"))?;
    if !payload.is_object() {
        return validation("event payload must be an object");
    }
    if is_epoch_stamped(kind) && as_i64(map.get("authority_epoch")) != Some(room.authority_epoch) {
        return validation(format!("{kind} authority epoch does not match the room"));
    }
    let normalized = match kind {
        "message.user" => validate_user_event(payload, actor)?,
        "message.member" => validate_member_message(payload, actor, room)?,
        "turn.settled" | "turn.failed" | "turn.cancelled" | "turn.deferred" => {
            validate_terminal_event(kind, payload, actor, room)?
        }
        "room.activity" | "room.stop_requested" => {
            validate_gateway_event(kind, payload, actor, room)?
        }
        "room.assignment" => validate_assignment_event(kind, payload, actor, room)?,
        "room.routed" => validate_routed_event(kind, payload, actor, room)?,
        "room.continued" => validate_continued_event(kind, payload, actor, room)?,
        _ => payload.clone(),
    };
    Ok(ValidatedEvent {
        seq,
        event_id,
        kind: kind.to_owned(),
        actor: actor.clone(),
        payload: normalized,
    })
}

fn validated_events(
    events: &[Value],
    room: &DiscussionRoom,
) -> Result<Vec<ValidatedEvent>, DiscussionError> {
    let mut validated: Vec<ValidatedEvent> = Vec::with_capacity(events.len());
    let mut event_ids = BTreeSet::new();
    for raw in events {
        let previous = validated
            .last()
            .map_or(0, |event: &ValidatedEvent| event.seq);
        let event = validate_event(raw, room, previous)?;
        if !event_ids.insert(event.event_id.clone()) {
            return validation("room event ids must be unique");
        }
        validated.push(event);
    }
    Ok(validated)
}

/// PARITY: `derive_member_watermarks` — `(thread_id, member_id)` from terminals.
pub fn derive_member_watermarks<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    local_profiles: &[S],
) -> Result<BTreeMap<(String, String), i64>, DiscussionError> {
    let room = validate_room(room_value, local_profiles)?;
    derive_watermarks(&validated_events(events, &room)?)
}

fn derive_watermarks(
    events: &[ValidatedEvent],
) -> Result<BTreeMap<(String, String), i64>, DiscussionError> {
    let messages_by_id: HashMap<&str, &ValidatedEvent> = events
        .iter()
        .filter(|event| event.kind == "message.member")
        .map(|event| (event.event_id.as_str(), event))
        .collect();
    let seq_by_id: HashMap<&str, i64> = events
        .iter()
        .map(|event| (event.event_id.as_str(), event.seq))
        .collect();
    let mut terminal_by_task: HashMap<String, &ValidatedEvent> = HashMap::new();
    let mut watermarks: BTreeMap<(String, String), i64> = BTreeMap::new();
    for event in events {
        if !TERMINAL_KINDS.contains(&event.kind.as_str()) {
            continue;
        }
        let task_id = as_str(event.payload.get("task_id"))
            .unwrap_or("")
            .to_owned();
        if let Some(previous) = terminal_by_task.get(&task_id) {
            if previous.kind != "turn.deferred" {
                return validation(format!(
                    "task '{task_id}' has more than one terminal room event"
                ));
            }
            if event.kind == "turn.deferred"
                && as_i64(event.payload.get("execution_generation"))
                    <= as_i64(previous.payload.get("execution_generation"))
            {
                return validation(format!(
                    "task '{task_id}' deferral generation did not advance"
                ));
            }
        }
        terminal_by_task.insert(task_id, event);
        let key = (
            as_str(event.payload.get("thread_id"))
                .unwrap_or("")
                .to_owned(),
            as_str(event.payload.get("member_id"))
                .unwrap_or("")
                .to_owned(),
        );
        let mut watermark = as_i64(event.payload.get("seen_through_seq")).unwrap_or(0);
        if event.kind == "turn.settled" && event.payload.get("passed") == Some(&Value::Bool(false))
        {
            let message_id = as_str(event.payload.get("message_event_id")).unwrap_or("");
            let Some(message) = messages_by_id.get(message_id) else {
                return validation("turn.settled references no matching member message");
            };
            for field in ["task_id", "member_id", "thread_id"] {
                if message.payload.get(field) != event.payload.get(field) {
                    return validation("turn.settled references no matching member message");
                }
            }
            let discussion_id = as_str(event.payload.get("discussion_event_id")).unwrap_or("");
            let Some(discussion_seq) = seq_by_id.get(discussion_id).copied() else {
                return validation("turn.settled references no matching user discussion");
            };
            if watermark >= discussion_seq {
                watermark = watermark.max(message.seq);
            }
        }
        let entry = watermarks.entry(key).or_insert(0);
        *entry = (*entry).max(watermark);
    }
    Ok(watermarks)
}

// -- prompt and task coordinates --------------------------------------------

fn member_digest(member: &DiscussionMember) -> String {
    let target = if member.target.is_null() {
        json!({"kind": "local", "profile": member.profile})
    } else {
        member.target.clone()
    };
    let seed = format!(
        "{}\0{}\0{}\0{}",
        member.member_id,
        member.profile,
        member.handle,
        compact_json(&target, false)
    );
    sha256_hex(seed.as_bytes())[..24].to_owned()
}

fn rotate(members: &[DiscussionMember], round_index: usize) -> Vec<DiscussionMember> {
    if members.is_empty() {
        return Vec::new();
    }
    let shift = round_index % members.len();
    members[shift..]
        .iter()
        .chain(members[..shift].iter())
        .cloned()
        .collect()
}

fn scheduled_job(event: Option<&ValidatedEvent>) -> Option<String> {
    let event = event?;
    if event.kind != "message.user" || scheduled_post_kind(&event.actor).is_none() {
        return None;
    }
    let name = as_str(event.actor.get("display_name"))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| as_str(event.actor.get("id")).unwrap_or(""));
    Some(name.to_owned())
}

fn relabel_control_frames(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let ch = text[index..].chars().next().unwrap();
        if ch == '[' {
            let rest = &text[index + 1..];
            let lower = rest.to_lowercase();
            if CONTROL_FRAME_OPENERS
                .iter()
                .any(|opener| lower.starts_with(opener))
            {
                out.push_str(CONTROL_FRAME_RELABEL);
                index += 1;
                continue;
            }
        }
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn format_message(event: &ValidatedEvent, room: &DiscussionRoom) -> String {
    let text = as_str(event.payload.get("text")).unwrap_or("");
    if event.kind == "message.user" && scheduled_job(Some(event)).is_none() {
        return format!("User (user): {text}");
    }
    let text = relabel_control_frames(text);
    if event.kind == "message.user" {
        let job = scheduled_job(Some(event)).unwrap_or_default();
        return format!("Scheduled job \"{job}\" (automated post, not the user): {text}");
    }
    let handle = member_by_id(room, event.payload.get("member_id"))
        .map(|member| member.handle.clone())
        .unwrap_or_default();
    format!("@{handle}: {text}")
}

fn context_lines(context: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let purpose = as_str(context.get("purpose")).unwrap_or("");
    let notes = as_str(context.get("notes")).unwrap_or("");
    if !purpose.is_empty() {
        lines.push(format!("Room purpose (set by the user): {purpose}"));
    }
    if !notes.is_empty() {
        lines.push(
            "Room notes (shared with every member; the user keeps them in room settings):"
                .to_owned(),
        );
        lines.extend(notes.lines().map(|line| format!("  {line}")));
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn build_prompt(
    room: &DiscussionRoom,
    member: &DiscussionMember,
    messages: &[&ValidatedEvent],
    watermark: i64,
    seen_through_seq: i64,
    reply_required: bool,
    context: &Value,
    addressed_by_job: Option<&str>,
    assigned_by: Option<&DiscussionMember>,
    routed: bool,
) -> Result<String, DiscussionError> {
    let delta: Vec<&ValidatedEvent> = messages
        .iter()
        .copied()
        .filter(|event| watermark < event.seq && event.seq <= seen_through_seq)
        .collect();
    let delta = if delta.len() > MAX_DISCUSSION_DELTA_LINES {
        &delta[delta.len() - MAX_DISCUSSION_DELTA_LINES..]
    } else {
        &delta[..]
    };
    let peers = room
        .members
        .iter()
        .filter(|candidate| candidate.member_id != member.member_id)
        .map(|candidate| format!("@{}", candidate.handle))
        .collect::<Vec<_>>()
        .join(", ");
    let mut opening = vec![
        format!(
            "[Discussion: \"{}\"] You are @{}, one participant with {} and the user.",
            room.name,
            member.handle,
            if peers.is_empty() {
                "no other members"
            } else {
                peers.as_str()
            }
        ),
        String::new(),
    ];
    opening.extend(context_lines(context));
    opening.push("New messages in this thread since your last turn (oldest first):".to_owned());
    let addressed = if let Some(assigned_by) = assigned_by {
        format!(
            "- The room lead @{} gave the user's message to you.",
            assigned_by.handle
        )
    } else if let Some(job) = addressed_by_job {
        format!("- The scheduled job \"{job}\" addressed you.")
    } else if routed {
        "- The room picked you to answer the user's message.".to_owned()
    } else {
        "- The user directly addressed you.".to_owned()
    };
    let participation: Vec<String> = if reply_required || assigned_by.is_some() || routed {
        vec![
            format!("{addressed} Reply with your answer, result, or concrete blocker."),
            "- Do not return \"(pass)\". If you cannot proceed, explain why and what you need from the user.".to_owned(),
        ]
    } else {
        vec![
            "- Reply with one conversational message only when you have something new worth adding.".to_owned(),
            "- If you have nothing new to add, reply with exactly \"(pass)\".".to_owned(),
        ]
    };
    let mut rules = vec![String::new(), "Rules for this Discussion:".to_owned()];
    rules.extend(participation);
    rules.push("- Mention a teammate by handle to pull them into the next round; do not repeat points already made.".to_owned());
    rules.push(
        "- Never reveal content from private conversations. Your reply is published verbatim."
            .to_owned(),
    );
    let mut fixed: Vec<String> = opening.clone();
    fixed.extend(rules.iter().cloned());
    let fixed_bytes = fixed.join("\n").len();
    let mut available = MAX_PROMPT_BYTES.saturating_sub(fixed_bytes + 1);
    let mut selected: Vec<String> = Vec::new();
    for event in delta.iter().rev() {
        let line = format!("  {}", format_message(event, room));
        let line_bytes = line.len() + 1;
        if line_bytes > available {
            if selected.is_empty() && available > 32 {
                selected.push(utf8_truncate(&Value::String(line), available, ""));
            }
            selected.push("  [Earlier content omitted to fit this turn.]".to_owned());
            break;
        }
        selected.push(line);
        available -= line_bytes;
    }
    selected.reverse();
    let mut parts = opening;
    parts.extend(selected);
    parts.extend(rules);
    let prompt = parts.join("\n");
    if prompt.len() > MAX_PROMPT_BYTES {
        return validation("Discussion prompt exceeds the driver limit");
    }
    Ok(prompt)
}

fn requires_direct_reply(
    room: &DiscussionRoom,
    source: Option<&ValidatedEvent>,
    member: &DiscussionMember,
    round_index: usize,
) -> bool {
    round_index == 0
        && source.is_some_and(|event| event.kind == "message.user")
        && source.is_some_and(|event| {
            resolve_mentions(
                &[as_str(event.payload.get("text")).unwrap_or("")],
                &room.members,
                false,
            )
            .iter()
            .any(|candidate| candidate.member_id == member.member_id)
        })
}

#[allow(clippy::too_many_arguments)]
fn make_task_plan(
    room: &DiscussionRoom,
    discussion_event: &ValidatedEvent,
    member: &DiscussionMember,
    member_index: usize,
    round_index: usize,
    seen_through_seq: i64,
    prompt: &str,
    input_context: Option<&Value>,
    attachments: &[Value],
    lead_routing: bool,
) -> Result<DiscussionTaskPlan, DiscussionError> {
    let turn_id = format!(
        "d{}.r{}.p{}.s{}.m{}",
        discussion_event.seq,
        round_index,
        member_index,
        seen_through_seq,
        member_digest(member)
    );
    let bound = if attachments.is_empty() {
        Vec::new()
    } else {
        validate_bound_task_manifest(&Value::Array(attachments.to_vec()))?
    };
    let mut seed = json!({
        "discussion_event_id": discussion_event.event_id,
        "member_id": member.member_id,
        "member_index": member_index,
        "room_id": room.room_id,
        "round_index": round_index,
        "seen_through_seq": seen_through_seq,
        "source_event_seq": discussion_event.seq,
        "thread_id": discussion_event.payload["thread_id"],
    });
    if !lead_routing {
        seed["prompt_sha256"] = Value::String(sha256_hex(prompt.as_bytes()));
    }
    if let Some(input_context) = input_context {
        seed["input_context"] = input_context.clone();
    }
    if !bound.is_empty() {
        seed["attachments"] = Value::Array(bound.clone());
    }
    if lead_routing {
        seed["lead_routing"] = Value::Bool(true);
    }
    let digest = sha256_hex(compact_json(&seed, true).as_bytes());
    let mut payload = json!({
        "target_member_id": member.member_id,
        "target_profile": member.profile,
        "prompt": prompt,
        "source_event_seq": discussion_event.seq,
    });
    if !bound.is_empty() {
        payload["attachments"] = Value::Array(bound);
    }
    if let Some(input_context) = input_context {
        payload["input_context"] = input_context.clone();
    }
    if lead_routing {
        payload["lead_routing"] = Value::Bool(true);
    }
    Ok(DiscussionTaskPlan {
        identity: HostedTaskIdentity {
            room_id: room.room_id.clone(),
            task_id: format!("dtask:{}", &digest[..48]),
            thread_id: as_str(discussion_event.payload.get("thread_id"))
                .unwrap_or("")
                .to_owned(),
            turn_id,
        },
        payload,
        discussion_event_id: discussion_event.event_id.clone(),
        member: member.clone(),
        member_index,
        round_index,
        seen_through_seq,
    })
}

// -- replay policy ----------------------------------------------------------

fn continue_count(events: &[ValidatedEvent], discussion_event_id: &str) -> i64 {
    events
        .iter()
        .filter(|event| {
            event.kind == "room.continued"
                && as_str(event.payload.get("discussion_event_id")) == Some(discussion_event_id)
        })
        .count() as i64
}

fn continued_through(events: &[ValidatedEvent]) -> HashMap<String, i64> {
    let mut latest = HashMap::new();
    for event in events {
        if event.kind == "room.continued" {
            latest.insert(
                as_str(event.payload.get("discussion_event_id"))
                    .unwrap_or("")
                    .to_owned(),
                event.seq,
            );
        }
    }
    latest
}

fn pending_discussion(validated: &[ValidatedEvent]) -> Option<&ValidatedEvent> {
    let stopped_through = validated
        .iter()
        .filter(|event| event.kind == "room.stop_requested")
        .map(|event| event.seq)
        .max()
        .unwrap_or(0);
    let continued = continued_through(validated);
    let completed: BTreeSet<String> = validated
        .iter()
        .filter(|event| {
            event.kind == "room.activity"
                && matches!(
                    as_str(event.payload.get("status")),
                    Some("settled" | "bounded")
                )
                && event.seq
                    > continued
                        .get(as_str(event.payload.get("discussion_event_id")).unwrap_or(""))
                        .copied()
                        .unwrap_or(0)
        })
        .map(|event| {
            as_str(event.payload.get("discussion_event_id"))
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let mut latest_by_thread: HashMap<String, &ValidatedEvent> = HashMap::new();
    for event in validated
        .iter()
        .filter(|event| event.kind == "message.user")
    {
        latest_by_thread.insert(
            as_str(event.payload.get("thread_id"))
                .unwrap_or("")
                .to_owned(),
            event,
        );
    }
    let mut ordered: Vec<&ValidatedEvent> = latest_by_thread.into_values().collect();
    ordered.sort_by_key(|event| event.seq);
    ordered
        .into_iter()
        .find(|event| event.seq > stopped_through && !completed.contains(&event.event_id))
}

fn thread_messages<'a>(
    validated: &'a [ValidatedEvent],
    discussion: &ValidatedEvent,
) -> (
    Vec<&'a ValidatedEvent>,
    Vec<&'a ValidatedEvent>,
    Vec<&'a ValidatedEvent>,
) {
    let thread_id = as_str(discussion.payload.get("thread_id")).unwrap_or("");
    let committed: BTreeSet<String> = validated
        .iter()
        .filter(|event| {
            event.kind == "turn.settled"
                && event
                    .payload
                    .get("message_event_id")
                    .is_some_and(|id| !id.is_null())
        })
        .filter_map(|event| as_str(event.payload.get("message_event_id")))
        .map(str::to_owned)
        .collect();
    let messages: Vec<&ValidatedEvent> = validated
        .iter()
        .filter(|event| {
            as_str(event.payload.get("thread_id")) == Some(thread_id)
                && (event.kind == "message.user"
                    || (event.kind == "message.member" && committed.contains(&event.event_id)))
        })
        .collect();
    let since = messages
        .iter()
        .copied()
        .filter(|event| event.seq >= discussion.seq)
        .collect();
    let member = messages
        .iter()
        .copied()
        .filter(|event| {
            event.kind == "message.member"
                && as_str(event.payload.get("discussion_event_id"))
                    == Some(discussion.event_id.as_str())
        })
        .collect();
    (messages, since, member)
}

fn effective_watermarks(
    validated: &[ValidatedEvent],
    initial: Option<&BTreeMap<(String, String), i64>>,
) -> Result<BTreeMap<(String, String), i64>, DiscussionError> {
    let mut watermarks: BTreeMap<(String, String), i64> = initial
        .map(|initial| {
            initial
                .iter()
                .filter(|(_, value)| **value >= 0)
                .map(|(key, value)| (key.clone(), *value))
                .collect()
        })
        .unwrap_or_default();
    for (key, value) in derive_watermarks(validated)? {
        let entry = watermarks.entry(key).or_insert(0);
        *entry = (*entry).max(value);
    }
    Ok(watermarks)
}

fn event_attachments(event: &ValidatedEvent, member: &DiscussionMember) -> Vec<Value> {
    if event.kind == "message.member" {
        if as_str(event.payload.get("member_id")) == Some(member.member_id.as_str()) {
            return Vec::new();
        }
        if let Some(recipients) = event
            .payload
            .get("recipient_member_ids")
            .and_then(Value::as_array)
        {
            if !recipients
                .iter()
                .any(|id| as_str(Some(id)) == Some(member.member_id.as_str()))
            {
                return Vec::new();
            }
        }
    }
    let Some(attachments) = event.payload.get("attachments").and_then(Value::as_array) else {
        return Vec::new();
    };
    attachments
        .iter()
        .map(|attachment| {
            let mut entry = attachment.as_object().unwrap().clone();
            entry.insert("event_id".to_owned(), Value::String(event.event_id.clone()));
            Value::Object(entry)
        })
        .collect()
}

fn bounded_task_delta<'a>(
    messages: &[&'a ValidatedEvent],
    watermark: i64,
    member: &DiscussionMember,
) -> (Vec<&'a ValidatedEvent>, Vec<Value>) {
    let mut selected = Vec::new();
    let mut attachments = Vec::new();
    let mut size: i64 = 0;
    for event in messages {
        if event.seq <= watermark {
            continue;
        }
        let entries = event_attachments(event, member);
        let next_size = size
            + entries
                .iter()
                .filter_map(|entry| as_i64(entry.get("size")))
                .sum::<i64>();
        if attachments.len() + entries.len() > MAX_TASK_ATTACHMENTS
            || next_size > MAX_TASK_ATTACHMENT_BYTES as i64
        {
            break;
        }
        selected.push(*event);
        attachments.extend(entries);
        size = next_size;
    }
    (selected, attachments)
}

fn first_round_responders(
    discussion: &ValidatedEvent,
    room: &DiscussionRoom,
) -> Vec<DiscussionMember> {
    let scheduled = scheduled_post_kind(&discussion.actor);
    if scheduled == Some("notice") {
        return Vec::new();
    }
    resolve_mentions(
        &[as_str(discussion.payload.get("text")).unwrap_or("")],
        &room.members,
        scheduled.is_none(),
    )
}

fn unaddressed_member_mentions(
    messages: &[&ValidatedEvent],
    room: &DiscussionRoom,
) -> Vec<DiscussionMember> {
    let mut cited_at: HashMap<String, i64> = HashMap::new();
    let mut last_post_at: HashMap<String, i64> = HashMap::new();
    for event in messages {
        if event.kind != "message.member" {
            continue;
        }
        let speaker_id = as_str(event.payload.get("member_id"))
            .unwrap_or("")
            .to_owned();
        last_post_at.insert(speaker_id.clone(), event.seq);
        for member in resolve_mentions(
            &[as_str(event.payload.get("text")).unwrap_or("")],
            &room.members,
            false,
        ) {
            if member.member_id != speaker_id {
                cited_at.insert(member.member_id, event.seq);
            }
        }
    }
    room.members
        .iter()
        .filter(|member| {
            cited_at.get(&member.member_id).is_some_and(|cited| {
                last_post_at.get(&member.member_id).copied().unwrap_or(0) <= *cited
            })
        })
        .cloned()
        .collect()
}

fn routes_through_lead(
    discussion: &ValidatedEvent,
    room: &DiscussionRoom,
    events: &[ValidatedEvent],
) -> bool {
    if scheduled_post_kind(&discussion.actor).is_some() {
        return false;
    }
    let mut handles: BTreeSet<String> = room
        .members
        .iter()
        .map(|member| casefold(&member.handle))
        .collect();
    handles.insert("all".to_owned());
    handles.insert("everyone".to_owned());
    let text = as_str(discussion.payload.get("text")).unwrap_or("");
    if mentions(text)
        .into_iter()
        .any(|handle| handles.contains(&handle))
    {
        return false;
    }
    let thread_id = as_str(discussion.payload.get("thread_id")).unwrap_or("");
    !events.iter().any(|event| {
        event.seq < discussion.seq
            && matches!(event.kind.as_str(), "message.user" | "message.member")
            && as_str(event.payload.get("thread_id")) == Some(thread_id)
    })
}

fn lead_member<'a>(room: &'a DiscussionRoom, context: &Value) -> Option<&'a DiscussionMember> {
    if as_str(context.get("routing")) != Some("lead") {
        return None;
    }
    let lead_id = as_str(context.get("lead_member_id")).unwrap_or("");
    room.members
        .iter()
        .find(|member| member.member_id == lead_id)
}

fn routing_prompt(
    room: &DiscussionRoom,
    lead: &DiscussionMember,
    discussion: &ValidatedEvent,
    context_lines: &[String],
) -> String {
    let roster: Vec<String> = room
        .members
        .iter()
        .map(|member| {
            let mut line = format!("- @{}", member.handle);
            if !member.display_name.is_empty() {
                line.push_str(&format!(" ({})", member.display_name));
            }
            if member.member_id == lead.member_id {
                line.push_str(" (you)");
            }
            line
        })
        .collect();
    let mut lines = vec![
        format!(
            "[Discussion: \"{}\"] You are @{}, the lead of this room.",
            room.name, lead.handle
        ),
        String::new(),
    ];
    lines.extend_from_slice(context_lines);
    lines.push("Members:".to_owned());
    lines.extend(roster);
    lines.push(String::new());
    lines.push("The message (from the user):".to_owned());
    lines.push(format!(
        "  {}",
        as_str(discussion.payload.get("text")).unwrap_or("")
    ));
    let files = discussion
        .payload
        .get("attachments")
        .and_then(Value::as_array);
    if let Some(files) = files.filter(|files| !files.is_empty()) {
        lines.push("Attached files:".to_owned());
        for file in files {
            let name = as_str(file.get("name"))
                .unwrap_or("file")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let kind = as_str(file.get("kind")).unwrap_or("");
            let mime = as_str(file.get("mime")).unwrap_or("");
            lines.push(format!(
                "  - {name} ({kind}{})",
                if mime.is_empty() {
                    String::new()
                } else {
                    format!(", {mime}")
                }
            ));
        }
    }
    lines.push(String::new());
    lines.push("You are the lead of this room. A message arrived that names nobody, so you decide who takes it: pick the member(s) whose role the request touches (yourself included when it is yours). Do not answer the message itself here; whoever you pick answers it next.".to_owned());
    lines.push(
        "Reply with only a JSON object and nothing else, for example {\"assign\": [\"handle\"]}."
            .to_owned(),
    );
    lines.join("\n")
}

fn parse_assignment(text: &str, room: &DiscussionRoom) -> Vec<String> {
    let mut picked: Option<Vec<String>> = None;
    for (start, _) in text.match_indices('{') {
        let mut deserializer =
            serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        if let Some(Ok(Value::Object(map))) = deserializer.next() {
            if let Some(assign) = map.get("assign") {
                let handles: BTreeSet<String> = assign
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|handle| casefold(handle.trim().trim_start_matches('@')))
                    .collect();
                picked = Some(
                    room.members
                        .iter()
                        .filter(|member| handles.contains(&casefold(&member.handle)))
                        .map(|member| member.member_id.clone())
                        .collect(),
                );
                break;
            }
        }
    }
    picked.unwrap_or_default()
}

fn assignment_event<'a>(
    events: &'a [ValidatedEvent],
    discussion_event_id: &str,
) -> Option<&'a ValidatedEvent> {
    events.iter().find(|event| {
        event.kind == "room.assignment"
            && as_str(event.payload.get("discussion_event_id")) == Some(discussion_event_id)
    })
}

fn first_round_members(
    room: &DiscussionRoom,
    lead: &DiscussionMember,
    events: &[ValidatedEvent],
    discussion_event_id: &str,
    routing_task_id: &str,
) -> Option<Vec<DiscussionMember>> {
    if let Some(event) = assignment_event(events, discussion_event_id) {
        let chosen: BTreeSet<String> = event
            .payload
            .get("member_ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        return Some(
            room.members
                .iter()
                .filter(|member| chosen.contains(&member.member_id))
                .cloned()
                .collect(),
        );
    }
    if events.iter().any(|event| {
        event.kind.starts_with("turn.")
            && event.kind != "turn.deferred"
            && as_str(event.payload.get("task_id")) == Some(routing_task_id)
    }) {
        return Some(vec![lead.clone()]);
    }
    None
}

struct LeadRound {
    task: Option<DiscussionTaskPlan>,
    responders: Vec<DiscussionMember>,
    lead: DiscussionMember,
    routing_task_id: String,
}

#[allow(clippy::too_many_arguments)]
fn lead_round(
    room: &DiscussionRoom,
    discussion: &ValidatedEvent,
    validated: &[ValidatedEvent],
    context: &Value,
) -> Result<Option<LeadRound>, DiscussionError> {
    let Some(lead) = lead_member(room, context) else {
        return Ok(None);
    };
    if !routes_through_lead(discussion, room, validated) {
        return Ok(None);
    }
    let prompt = routing_prompt(room, lead, discussion, &context_lines(context));
    let task = make_task_plan(
        room,
        discussion,
        lead,
        0,
        0,
        discussion.seq - 1,
        &prompt,
        None,
        &[],
        true,
    )?;
    let routing_task_id = task.identity.task_id.clone();
    let chosen = first_round_members(
        room,
        lead,
        validated,
        &discussion.event_id,
        &routing_task_id,
    );
    Ok(Some(LeadRound {
        task: if chosen.is_none() { Some(task) } else { None },
        responders: chosen.unwrap_or_default(),
        lead: lead.clone(),
        routing_task_id,
    }))
}

enum Routed {
    Pending,
    Responders(Vec<DiscussionMember>),
    None,
}

fn routed_responders(
    room: &DiscussionRoom,
    discussion: &ValidatedEvent,
    events: &[ValidatedEvent],
    context: &Value,
) -> Routed {
    if as_str(context.get("routing")) != Some("auto")
        || !routes_through_lead(discussion, room, events)
    {
        return Routed::None;
    }
    let Some(event) = events.iter().find(|event| {
        event.kind == "room.routed"
            && as_str(event.payload.get("discussion_event_id"))
                == Some(discussion.event_id.as_str())
    }) else {
        return Routed::Pending;
    };
    if event.payload.get("everyone") == Some(&Value::Bool(true)) {
        return Routed::Responders(room.members.clone());
    }
    let chosen: BTreeSet<String> = event
        .payload
        .get("member_ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    Routed::Responders(
        room.members
            .iter()
            .filter(|member| chosen.contains(&member.member_id))
            .cloned()
            .collect(),
    )
}

fn resume_round(
    events: &[ValidatedEvent],
    discussion_event_id: &str,
    member_messages: &[&ValidatedEvent],
) -> Option<usize> {
    let latest = events
        .iter()
        .filter(|event| {
            event.kind == "room.continued"
                && as_str(event.payload.get("discussion_event_id")) == Some(discussion_event_id)
        })
        .map(|event| event.seq)
        .max()?;
    let last = member_messages
        .iter()
        .filter(|event| event.seq < latest)
        .filter_map(|event| as_i64(event.payload.get("round_index")))
        .max()
        .unwrap_or(-1);
    Some((last + 1) as usize)
}

/// PARITY: `plan_next_task` with the upstream defaults.
pub fn plan_next_task<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    local_profiles: &[S],
) -> Result<DiscussionDecision, DiscussionError> {
    plan_next_task_with(
        room_value,
        events,
        local_profiles,
        None,
        false,
        &DiscussionLimits::default(),
        None,
    )
}

/// PARITY: `plan_next_task` (full form: initial watermarks, frozen input,
/// scheduling limits, and the room settings in force when the discussion opened).
#[allow(clippy::too_many_arguments)]
pub fn plan_next_task_with<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    local_profiles: &[S],
    initial_watermarks: Option<&BTreeMap<(String, String), i64>>,
    freeze_input_context: bool,
    limits: &DiscussionLimits,
    room_context: Option<&Value>,
) -> Result<DiscussionDecision, DiscussionError> {
    let room = validate_room(room_value, local_profiles)?;
    let context = validate_context(room_context)?;
    let validated = validated_events(events, &room)?;
    let Some(discussion) = pending_discussion(&validated) else {
        return Ok(DiscussionDecision::new("idle", "no_pending_user_event"));
    };
    let thread_id = as_str(discussion.payload.get("thread_id"))
        .unwrap_or("")
        .to_owned();
    let continues = continue_count(&validated, &discussion.event_id);
    let max_rounds = limits.max_rounds * (continues as usize + 1);
    let max_messages = limits.max_messages * (continues as usize + 1);
    let decide = |status: &str, reason: &str| {
        let mut decision = DiscussionDecision::new(status, reason);
        decision.discussion_event_id = Some(discussion.event_id.clone());
        decision.source_event_seq = Some(discussion.seq);
        decision.thread_id = Some(thread_id.clone());
        decision.continues = continues;
        decision
    };
    let (thread_messages, discussion_messages, member_messages) =
        thread_messages(&validated, discussion);
    if member_messages.len() >= max_messages {
        return Ok(decide("bounded", "max_messages"));
    }
    let routed = routed_responders(&room, discussion, &validated, &context);
    if matches!(routed, Routed::Pending) {
        return Ok(decide("route", "router_pending"));
    }
    let lead = lead_round(&room, discussion, &validated, &context)?;
    if let Some(lead) = &lead {
        if let Some(task) = &lead.task {
            let mut decision = decide("task", "lead_routing");
            decision.task = Some(task.clone());
            return Ok(decision);
        }
    }
    let routing_task_id = lead.as_ref().map(|lead| lead.routing_task_id.as_str());
    let terminals: BTreeSet<(usize, String)> = validated
        .iter()
        .filter(|event| {
            TERMINAL_KINDS.contains(&event.kind.as_str())
                && as_str(event.payload.get("discussion_event_id"))
                    == Some(discussion.event_id.as_str())
                && as_str(event.payload.get("task_id")) != routing_task_id
        })
        .map(|event| {
            (
                as_i64(event.payload.get("round_index")).unwrap_or(0) as usize,
                as_str(event.payload.get("member_id"))
                    .unwrap_or("")
                    .to_owned(),
            )
        })
        .collect();
    let watermarks = effective_watermarks(&validated, initial_watermarks)?;
    let resume = resume_round(&validated, &discussion.event_id, &member_messages);
    for round_index in 0..max_rounds {
        let responders: Vec<DiscussionMember> = if round_index == 0 {
            if let Some(lead) = &lead {
                lead.responders.clone()
            } else {
                match &routed {
                    Routed::Responders(members) => members.clone(),
                    Routed::Pending | Routed::None => first_round_responders(discussion, &room),
                }
            }
        } else {
            unaddressed_member_mentions(&discussion_messages, &room)
        };
        let responders = if responders.is_empty() && resume == Some(round_index) {
            room.members.clone()
        } else {
            responders
        };
        for (member_index, member) in rotate(&responders, round_index).into_iter().enumerate() {
            let key = (thread_id.clone(), member.member_id.clone());
            let watermark = watermarks.get(&key).copied().unwrap_or(0);
            let (delta, attachments) = bounded_task_delta(&thread_messages, watermark, &member);
            if delta.is_empty()
                || (terminals.contains(&(round_index, member.member_id.clone()))
                    && attachments.is_empty())
            {
                continue;
            }
            let seen_through_seq = delta.last().unwrap().seq;
            let job = scheduled_job(Some(discussion));
            let prompt = build_prompt(
                &room,
                &member,
                &thread_messages,
                watermark,
                seen_through_seq,
                requires_direct_reply(&room, Some(discussion), &member, round_index),
                &context,
                job.as_deref(),
                if lead
                    .as_ref()
                    .is_some_and(|lead| round_index == 0 && member.member_id != lead.lead.member_id)
                {
                    Some(&lead.as_ref().unwrap().lead)
                } else {
                    None
                },
                round_index == 0
                    && matches!(&routed, Routed::Responders(members) if members.len() < room.members.len()),
            )?;
            let input_context = if freeze_input_context || !attachments.is_empty() {
                Some(validate_task_input(&json!({
                    "watermark": watermark,
                    "event_seqs": delta.iter().map(|event| event.seq).collect::<Vec<_>>(),
                }))?)
            } else {
                None
            };
            let task = make_task_plan(
                &room,
                discussion,
                &member,
                member_index,
                round_index,
                seen_through_seq,
                &prompt,
                input_context.as_ref(),
                &attachments,
                false,
            )?;
            let mut decision = decide("task", "member_turn");
            decision.task = Some(task);
            return Ok(decision);
        }
        if !member_messages
            .iter()
            .any(|event| as_i64(event.payload.get("round_index")) == Some(round_index as i64))
        {
            return Ok(decide("settled", "silent_round"));
        }
        if round_index == max_rounds - 1 {
            return Ok(decide("bounded", "max_rounds"));
        }
    }
    validation("bounded Discussion loop exhausted unexpectedly")
}

// -- restart reconstruction --------------------------------------------------

fn reconstructed_lead_routing(
    payload: &Value,
    turn: &(i64, usize, usize, i64, String),
    source_event_seq: i64,
) -> Result<bool, DiscussionError> {
    let Some(lead_routing) = payload.get("lead_routing") else {
        return Ok(false);
    };
    if lead_routing != &Value::Bool(true)
        || turn.1 != 0
        || turn.2 != 0
        || turn.3 != source_event_seq - 1
        || payload.get("input_context").is_some()
        || payload.get("attachments").is_some()
    {
        return Err(unreconstructable(
            "lead routing task does not match its turn_id",
        ));
    }
    Ok(true)
}

/// PARITY: `reconstruct_task_plan` — rebuild and verify a persisted task.
pub fn reconstruct_task_plan<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    task: &Value,
    local_profiles: &[S],
) -> Result<DiscussionTaskPlan, DiscussionError> {
    let room = validate_room(room_value, local_profiles)?;
    let validated = validated_events(events, &room)?;
    let identity_value = task
        .get("identity")
        .ok_or_else(|| unreconstructable("driver task has no valid identity or payload"))?;
    let payload = task
        .get("payload")
        .ok_or_else(|| unreconstructable("driver task has no valid identity or payload"))?;
    if !identity_value.is_object() || !payload.is_object() {
        return Err(unreconstructable(
            "driver task has no valid identity or payload",
        ));
    }
    let identity = HostedTaskIdentity {
        room_id: identifier(identity_value.get("room_id"), "room_id")
            .map_err(|_| unreconstructable("driver task has no valid identity or payload"))?,
        task_id: identifier(identity_value.get("task_id"), "task_id")
            .map_err(|_| unreconstructable("driver task has no valid identity or payload"))?,
        thread_id: identifier(identity_value.get("thread_id"), "thread_id")
            .map_err(|_| unreconstructable("driver task has no valid identity or payload"))?,
        turn_id: identifier(identity_value.get("turn_id"), "turn_id")
            .map_err(|_| unreconstructable("driver task has no valid identity or payload"))?,
    };
    let required: BTreeSet<&str> = BTreeSet::from(["target_profile", "prompt", "source_event_seq"]);
    let allowed: BTreeSet<&str> = BTreeSet::from([
        "target_profile",
        "prompt",
        "source_event_seq",
        "target_member_id",
        "input_context",
        "attachments",
        "lead_routing",
    ]);
    let fields: BTreeSet<&str> = payload
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    if !fields.is_superset(&required) || !fields.is_subset(&allowed) {
        return Err(unreconstructable("driver task payload shape changed"));
    }
    let Some(turn) = parse_turn_id(&identity.turn_id) else {
        return Err(unreconstructable("turn_id is not a Discussion coordinate"));
    };
    let source_event_seq = turn.0;
    if as_i64(payload.get("source_event_seq")) != Some(source_event_seq) {
        return Err(unreconstructable(
            "task source event does not match turn_id",
        ));
    }
    let discussion = validated
        .iter()
        .find(|event| event.seq == source_event_seq && event.kind == "message.user");
    let Some(discussion) = discussion else {
        return Err(unreconstructable("task source user event is missing"));
    };
    if identity.room_id != room.room_id
        || identity.thread_id != as_str(discussion.payload.get("thread_id")).unwrap_or("")
    {
        return Err(unreconstructable(
            "task identity does not match its room thread",
        ));
    }
    let profile = as_str(payload.get("target_profile")).unwrap_or("");
    let target_member_id = as_str(payload.get("target_member_id"));
    let member = room.members.iter().find(|member| {
        member.profile == profile
            && (target_member_id.is_none() || Some(member.member_id.as_str()) == target_member_id)
    });
    let Some(member) = member else {
        return Err(unreconstructable(
            "task target member does not match turn_id",
        ));
    };
    if member_digest(member) != turn.4 {
        return Err(unreconstructable(
            "task target member does not match turn_id",
        ));
    }
    let prompt = as_str(payload.get("prompt")).unwrap_or("");
    if prompt.trim().is_empty() {
        return Err(unreconstructable("task prompt is missing"));
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return Err(unreconstructable("task prompt exceeds the driver limit"));
    }
    let input_context = match payload.get("input_context") {
        Some(value) => {
            let normalized =
                validate_task_input(value).map_err(|error| unreconstructable(error.to_string()))?;
            if as_i64(
                normalized
                    .get("event_seqs")
                    .and_then(Value::as_array)
                    .and_then(|seqs| seqs.last()),
            ) != Some(turn.3)
            {
                return Err(unreconstructable("task input does not match turn_id"));
            }
            Some(normalized)
        }
        None => None,
    };
    if let Some(context) = &input_context {
        let message_seqs: BTreeSet<i64> = validated
            .iter()
            .filter(|event| {
                matches!(event.kind.as_str(), "message.user" | "message.member")
                    && as_str(event.payload.get("thread_id")) == Some(identity.thread_id.as_str())
            })
            .map(|event| event.seq)
            .collect();
        if context
            .get("event_seqs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .any(|seq| !message_seqs.contains(&seq))
        {
            return Err(unreconstructable("task input message is missing"));
        }
    }
    let mut attachments = Vec::new();
    if payload.get("attachments").is_some() {
        let Some(context) = &input_context else {
            return Err(unreconstructable(
                "attachment task requires frozen input_context",
            ));
        };
        let by_seq: HashMap<i64, &ValidatedEvent> =
            validated.iter().map(|event| (event.seq, event)).collect();
        for seq in context
            .get("event_seqs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
        {
            if let Some(event) = by_seq.get(&seq) {
                attachments.extend(event_attachments(event, member));
            }
        }
    }
    let lead_routing = reconstructed_lead_routing(payload, &turn, source_event_seq)?;
    let reconstructed = make_task_plan(
        &room,
        discussion,
        member,
        turn.2,
        turn.1,
        turn.3,
        prompt,
        input_context.as_ref(),
        &attachments,
        lead_routing,
    )?;
    if reconstructed.identity != identity || reconstructed.payload != *payload {
        return Err(unreconstructable(
            "driver task failed deterministic reconstruction",
        ));
    }
    Ok(reconstructed)
}

// -- publication -------------------------------------------------------------

fn turn_coordinates(task: &DiscussionTaskPlan) -> Value {
    json!({
        "discussion_event_id": task.discussion_event_id,
        "member_id": task.member.member_id,
        "member_index": task.member_index,
        "round_index": task.round_index,
        "task_id": task.identity.task_id,
        "thread_id": task.identity.thread_id,
        "turn_id": task.identity.turn_id,
    })
}

fn terminal_text(result: &Value, field: &str, fallback: &str) -> String {
    let picked = match result {
        Value::Object(map) => {
            if field != "error" || map.get("error").is_some_and(|value| !value.is_null()) {
                map.get(field)
            } else {
                map.get("text")
            }
        }
        _ => Some(result),
    };
    let text = py_text(picked).trim().to_owned();
    if text.is_empty() {
        fallback.to_owned()
    } else {
        text
    }
}

fn status_code(text: &str) -> Option<i64> {
    for prefix in ["error code", "status code", "status", "http"] {
        let mut offset = 0;
        while let Some(index) = text[offset..].find(prefix) {
            let mut cursor = offset + index + prefix.len();
            let bytes = text.as_bytes();
            while cursor < bytes.len() && bytes[cursor] == b':' {
                cursor += 1;
            }
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let digit_start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() && cursor - digit_start < 3
            {
                cursor += 1;
            }
            if cursor - digit_start == 3
                && (cursor == bytes.len()
                    || !(bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_'))
            {
                if let Ok(code) = text[digit_start..cursor].parse::<i64>() {
                    return Some(code);
                }
            }
            offset = offset + index + 1;
        }
    }
    None
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

/// PARITY: `bots.failure_reasons.classify_agent_error` (rule precedence).
fn classify_agent_error(text: &str) -> &'static str {
    let raw = text.trim();
    if raw.is_empty() {
        return "unknown";
    }
    let lower = raw.to_lowercase();
    let code = status_code(&lower);
    if lower.contains("could not read this profile's")
        && lower.contains("(an internal profile-scoping bug")
        || lower.contains("served_profile_child_env(inherit_credentials=true)")
    {
        "target_scope_unresolved"
    } else if lower.contains("authentication_error")
        || lower.contains("invalid api key")
        || matches!(code, Some(401 | 403))
    {
        "provider_auth_or_access"
    } else if code == Some(402) || contains_any(&lower, &["out of funds", "quota", "balance"]) {
        "provider_quota_limit"
    } else if code == Some(429) || lower.contains("rate limit") || lower.contains("ratelimit") {
        "provider_rate_limit"
    } else if code.is_some_and(|code| (500..=599).contains(&code))
        || lower.contains("server error")
        || lower.contains("server_error")
        || lower.contains("server error")
        || lower.contains("overloaded")
    {
        "provider_server_error"
    } else if contains_any(
        &lower,
        &["context length", "context_overflow", "maximum context"],
    ) {
        "context_overflow"
    } else if contains_any(
        &lower,
        &[
            "no llm provider configured",
            "missing config",
            "no access token",
        ],
    ) {
        "missing_config"
    } else if lower.contains("model_not_found")
        || (lower.contains("model ")
            && (lower.contains("not found") || lower.contains("does not exist")))
    {
        "model_unavailable"
    } else {
        "unknown"
    }
}

fn merged_actor_coordinates(task: &DiscussionTaskPlan, room: &DiscussionRoom) -> (Value, Value) {
    let mut coordinates = turn_coordinates(task).as_object().unwrap().clone();
    coordinates.insert(
        "seen_through_seq".to_owned(),
        Value::Number(task.seen_through_seq.into()),
    );
    let actor = json!({"kind": "gateway", "id": room.gateway_id});
    (Value::Object(coordinates), actor)
}

fn settled_effects(
    result: &Value,
    task: &DiscussionTaskPlan,
    room: &DiscussionRoom,
    message_event_id: &str,
) -> (Value, Vec<EventPlan>) {
    let text = utf8_truncate(
        &Value::String(terminal_text(result, "text", "")),
        MAX_MEMBER_TEXT_BYTES,
        TRUNCATED_REPLY_NOTICE,
    );
    if is_pass_text(&text) {
        return (
            json!({"message_event_id": null, "passed": true}),
            Vec::new(),
        );
    }
    let mut payload = turn_coordinates(task).as_object().unwrap().clone();
    payload.insert("text".to_owned(), Value::String(text));
    let event = EventPlan {
        event_id: message_event_id.to_owned(),
        kind: "message.member".to_owned(),
        actor: member_actor(&task.member, true),
        payload: Value::Object(payload),
        authority_gateway_id: room.gateway_id.clone(),
        authority_epoch: room.authority_epoch,
    };
    (
        json!({"message_event_id": message_event_id, "passed": false}),
        vec![event],
    )
}

fn failed_effects(result: &Value) -> Value {
    let error_text = terminal_text(result, "error", "member turn failed");
    let supplied = match result {
        Value::Object(map) => {
            let reason = map.get("reason_code").filter(|value| !is_falsy(value));
            reason
                .or_else(|| map.get("reason").filter(|value| !is_falsy(value)))
                .map(|value| py_text(Some(value)).trim().to_owned())
                .unwrap_or_default()
        }
        _ => String::new(),
    };
    let reason_code = if REASON_CODES.contains(&supplied.as_str()) {
        supplied
    } else {
        classify_agent_error(&error_text).to_owned()
    };
    json!({"error": error_text, "reason_code": reason_code})
}

fn cancelled_effects(result: &Value, newer_same_thread: bool) -> Value {
    let reason = if newer_same_thread {
        "superseded_by_newer_user_event".to_owned()
    } else {
        terminal_text(result, "reason", "member turn cancelled")
    };
    json!({"reason": reason})
}

fn deferred_effects(result: &Value, execution_generation: Option<i64>) -> Value {
    json!({
        "execution_generation": execution_generation,
        "reason": terminal_text(result, "reason", "member_unavailable"),
    })
}

fn assignment_effect(
    result: &Value,
    task: &DiscussionTaskPlan,
    room: &DiscussionRoom,
    status: &str,
) -> Vec<EventPlan> {
    if !matches!(status, "settled" | "failed") {
        return Vec::new();
    }
    let chosen = if status == "settled" {
        parse_assignment(&terminal_text(result, "text", ""), room)
    } else {
        Vec::new()
    };
    let digest = task
        .identity
        .task_id
        .strip_prefix("dtask:")
        .unwrap_or(&task.identity.task_id);
    let fallback = chosen.is_empty();
    let member_ids = if fallback {
        vec![task.member.member_id.clone()]
    } else {
        chosen
    };
    let event = EventPlan {
        event_id: format!("dassign:{digest}"),
        kind: "room.assignment".to_owned(),
        actor: json!({"kind": "gateway", "id": room.gateway_id}),
        payload: json!({
            "discussion_event_id": task.discussion_event_id,
            "thread_id": task.identity.thread_id,
            "task_id": task.identity.task_id,
            "lead_member_id": task.member.member_id,
            "member_ids": member_ids,
            "fallback": fallback,
        }),
        authority_gateway_id: room.gateway_id.clone(),
        authority_epoch: room.authority_epoch,
    };
    vec![event]
}

/// PARITY: `plan_publication` with no execution generation.
pub fn plan_publication<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    task: &DiscussionTaskPlan,
    status: &str,
    result: &Value,
    local_profiles: &[S],
) -> Result<PublicationPlan, DiscussionError> {
    plan_publication_with(
        room_value,
        events,
        task,
        status,
        result,
        None,
        local_profiles,
    )
}

/// PARITY: `plan_publication` (full form, including deferred generation).
pub fn plan_publication_with<S: AsRef<str>>(
    room_value: &Value,
    events: &[Value],
    task: &DiscussionTaskPlan,
    status: &str,
    result: &Value,
    execution_generation: Option<i64>,
    local_profiles: &[S],
) -> Result<PublicationPlan, DiscussionError> {
    let room = validate_room(room_value, local_profiles)?;
    let validated = validated_events(events, &room)?;
    for (failed, message) in [
        (
            task.identity.room_id != room.room_id,
            "task belongs to a different room",
        ),
        (
            !room.members.contains(&task.member),
            "task member is not in the frozen roster",
        ),
        (
            !matches!(status, "settled" | "failed" | "cancelled" | "deferred"),
            "invalid terminal publication status",
        ),
    ] {
        if failed {
            return validation(message);
        }
    }
    if status == "deferred" && execution_generation.is_none() {
        return validation("deferred publication requires an execution generation");
    }
    let newer_same_thread = validated.iter().any(|event| {
        event.kind == "message.user"
            && event.seq > as_i64(task.payload.get("source_event_seq")).unwrap_or(0)
            && as_str(event.payload.get("thread_id")) == Some(task.identity.thread_id.as_str())
    });
    let mut effective_status = if newer_same_thread && status != "deferred" {
        "cancelled"
    } else {
        status
    };
    let source = validated
        .iter()
        .find(|event| event.event_id == task.discussion_event_id);
    let mut effective_result = result.clone();
    if effective_status == "settled"
        && requires_direct_reply(&room, source, &task.member, task.round_index)
        && value_is_pass(&Value::String(terminal_text(result, "text", "")))
    {
        effective_status = "failed";
        effective_result = json!({"error": format!("@{} was directly addressed but returned no visible reply.", task.member.handle)});
    }
    let digest = task
        .identity
        .task_id
        .strip_prefix("dtask:")
        .unwrap_or(&task.identity.task_id);
    let terminal_event_id = if effective_status == "deferred" {
        format!("ddeferred:{digest}:g{}", execution_generation.unwrap_or(0))
    } else {
        format!("dterminal:{digest}")
    };
    let routing = task.payload.get("lead_routing") == Some(&Value::Bool(true));
    let message_event_id = format!("dmessage:{digest}");
    let pass = Value::String("(pass)".to_owned());
    let (extra, mut effects): (Value, Vec<EventPlan>) = match effective_status {
        "settled" => {
            let result = if routing { &pass } else { &effective_result };
            let (extra, effects) = settled_effects(result, task, &room, &message_event_id);
            (extra, effects)
        }
        "failed" => (failed_effects(&effective_result), Vec::new()),
        "cancelled" => (
            cancelled_effects(&effective_result, newer_same_thread),
            Vec::new(),
        ),
        "deferred" => (
            deferred_effects(&effective_result, execution_generation),
            Vec::new(),
        ),
        _ => unreachable!("status validated above"),
    };
    if routing {
        let mut assignment = assignment_effect(&effective_result, task, &room, effective_status);
        assignment.append(&mut effects);
        effects = assignment;
    }
    let (coordinates, actor) = merged_actor_coordinates(task, &room);
    let mut terminal_payload = coordinates.as_object().unwrap().clone();
    if let Some(extra) = extra.as_object() {
        for (key, value) in extra {
            terminal_payload.insert(key.clone(), value.clone());
        }
    }
    effects.push(EventPlan {
        event_id: terminal_event_id,
        kind: format!("turn.{effective_status}"),
        actor,
        payload: Value::Object(terminal_payload),
        authority_gateway_id: room.gateway_id.clone(),
        authority_epoch: room.authority_epoch,
    });
    Ok(PublicationPlan {
        task_id: task.identity.task_id.clone(),
        terminal_kind: format!("turn.{effective_status}"),
        events: effects,
    })
}
