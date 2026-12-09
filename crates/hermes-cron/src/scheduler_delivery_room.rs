//! Cron delivery into a Bot Mode Group Chat (`deliver: room:<room_id>[@<profile>]`).
//!
//! PARITY: `cron/scheduler_delivery_room.py` @ a6d60ed (whole module, lines
//! 1-143). Upstream behavior test: `tests/cron/test_cron_room_delivery.py`.
//!
//! The job's output is one message in the room's log, labelled with the job's
//! name. A post starts a round only for the members it @mentions; a failure
//! notice never starts one. The post goes straight into the hosting gateway's
//! room store, so the room worker picks it up on its next poll.
//!
//! Seams (RULES §2): the profile roster, storage handles, room probes and
//! `post_scheduled_message` live in the gateway/state lanes. Upstream resolves
//! them at call time; here the caller supplies the fresh results as data, so
//! this module owns the decision logic and the exact upstream error strings
//! without stubbing another lane's API. Likewise the caller applies
//! `cron.scheduler_delivery._redact_cron_payload` to the content and job name
//! before posting, and passes `for_failure` through as the post's `notice`.

use serde_json::Value;

/// `ROOM_PLATFORM` (upstream line 30).
pub const ROOM_PLATFORM: &str = "room";
/// `_PREFIX` (upstream line 31).
pub const ROOM_PREFIX: &str = "room:";

/// Python `str()` for the JSON scalars a job's `id` / `execution_id` can hold.
fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Python truthiness: upstream `job.get("execution_id") or ...` treats `0`,
/// `false`, `""`, `null` and empty containers as absent.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The two halves upstream captures from `_ROOM_TOKEN_RE` (line 32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomAddress<'a> {
    pub room_id: &'a str,
    pub profile: Option<&'a str>,
}

/// `_ROOM_TOKEN_RE.fullmatch` without pulling a regex dependency in:
/// `[A-Za-z0-9][A-Za-z0-9._:-]*(@[A-Za-z0-9_-]+)?`.
pub fn parse_room_address(address: &str) -> Option<RoomAddress<'_>> {
    let (room_id, profile) = match address.split_once('@') {
        Some((room_id, profile)) => (room_id, Some(profile)),
        None => (address, None),
    };
    let mut chars = room_id.chars();
    if !chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
    {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-')) {
        return None;
    }
    if let Some(profile) = profile {
        let valid = !profile.is_empty()
            && profile
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        if !valid {
            return None;
        }
    }
    Some(RoomAddress { room_id, profile })
}

/// `parse_room_deliver_token` (lines 35-42). Outer `None`: not a room token;
/// `Some(None)`: a `room:` token with a malformed address; `Some(Some(addr))`:
/// the trimmed address. Both non-address cases resolve to no target.
pub fn parse_room_deliver_token(part: &str) -> Option<Option<String>> {
    let raw = part.trim();
    if !raw
        .get(..ROOM_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(ROOM_PREFIX))
    {
        return None;
    }
    let rest = raw[ROOM_PREFIX.len()..].trim();
    Some(parse_room_address(rest).map(|_| rest.to_owned()))
}

/// `resolve_room_target` (lines 45-51): a concrete room target, or `None` for
/// the empty address a malformed `room:` token produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomTarget {
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
}

pub fn resolve_room_target(job: &Value, address: &str) -> Option<RoomTarget> {
    if address.is_empty() {
        log::warn!(
            "Job '{}': malformed room delivery target (expected room:<room_id>[@<profile>])",
            job.get("id")
                .map(py_string)
                .unwrap_or_else(|| "?".to_owned())
        );
        return None;
    }
    Some(RoomTarget {
        platform: ROOM_PLATFORM.to_owned(),
        chat_id: address.to_owned(),
        thread_id: None,
    })
}

/// Which store's worker serves the room. Upstream `RoomStore` is a
/// `(home, placement)` pair; the home is resolved from the profile by the
/// caller (`get_profile_dir` / `get_hermes_home`), so only the placement and
/// the identity travel here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomStore {
    /// The hosting profile's `state.db`.
    Session,
    /// The install's `shared-state.db` (dashboard backend).
    Shared,
    /// The root gateway's `state.db` for an imported standalone room.
    Root,
}

impl RoomStore {
    /// The second half of upstream's `(Path, str)` store tuple.
    pub fn placement(self) -> &'static str {
        match self {
            Self::Session | Self::Root => "profile",
            Self::Shared => "shared",
        }
    }
}

/// Fresh read-only probe results upstream gathers through `_handle`,
/// `probe_hosted_room`, `probe_native_room_owner`, `handed_room_ids` and
/// `default_db_path`. The session/root stores count only when both probes
/// answer true (`_serves`); the shared store counts on its hosted-room probe.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomProbes {
    pub session_room: bool,
    pub session_owner: bool,
    pub shared_room: bool,
    pub handed_to_root: bool,
    pub root_room: bool,
    pub root_owner: bool,
}

impl RoomProbes {
    fn serves(self, store: RoomStore) -> bool {
        match store {
            RoomStore::Session => self.session_room && self.session_owner,
            RoomStore::Root => self.root_room && self.root_owner,
            RoomStore::Shared => false,
        }
    }
}

/// `_find_room_store` (lines 73-91). A shared-store import copies rooms out of
/// `state.db` without deleting them; a copy no gateway serves must not receive
/// the post. A room a profile's gateway took over is fenced in the ROOT home's
/// `state.db`, not the shared store.
pub fn find_room_store(probes: RoomProbes) -> Option<RoomStore> {
    if probes.serves(RoomStore::Session) {
        return Some(RoomStore::Session);
    }
    if !probes.shared_room {
        return None;
    }
    if probes.handed_to_root && probes.serves(RoomStore::Root) {
        return Some(RoomStore::Root);
    }
    Some(RoomStore::Shared)
}

/// `_profile_hint` (lines 138-143): the remedy for a fenced room a profile's
/// gateway owns.
pub fn profile_hint(room_id: &str, profile: Option<&str>) -> String {
    let lead = profile
        .map(|profile| format!("@{profile} does not host it. "))
        .unwrap_or_default();
    format!(
        "{lead}If a profile's gateway hosts this room, deliver to room:{room_id}@<that profile> (Room settings shows the exact target)."
    )
}

/// The outcome of the post the caller performs on the selected store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostOutcome {
    /// `post_scheduled_message` returned an event. `idempotent` marks a
    /// re-delivered run, which the upstream log calls out separately.
    Posted { seq: i64, idempotent: bool },
    /// `AuthorityConflictError`: the room is managed by another gateway.
    Conflict(String),
    /// `ValueError` / `OSError` / `PersistenceError`, reported verbatim.
    Failed(String),
}

/// The fresh facts `deliver_to_room` resolves before posting: profile roster,
/// store probes and the post result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryFacts {
    /// Upstream checks `profile_exists` only when the address names a profile.
    pub profile_exists: bool,
    pub probes: RoomProbes,
    pub post: PostOutcome,
}

/// The error half of `deliver_to_room` (lines 102-135): `None` on success,
/// else the exact upstream error string. The caller does the redaction, store
/// I/O and post; `for_failure` reaches the post as `notice` there.
pub fn delivery_error(address: &str, facts: &DeliveryFacts) -> Option<String> {
    let target = format!("{ROOM_PREFIX}{address}");
    let Some(RoomAddress { room_id, profile }) = parse_room_address(address) else {
        return Some(format!("{target}: malformed room delivery target"));
    };
    if let Some(profile) = profile.filter(|_| !facts.profile_exists) {
        return Some(format!(
            "{target}: no profile named '{profile}' on this machine (Room settings shows the exact target)"
        ));
    }
    if find_room_store(facts.probes).is_none() {
        return Some(format!(
            "{target}: no live Group Chat with that id on this machine"
        ));
    }
    match &facts.post {
        PostOutcome::Posted { .. } => None,
        PostOutcome::Conflict(exc) => Some(format!(
            "{target} delivery failed: {exc} {}",
            profile_hint(room_id, profile)
        )),
        PostOutcome::Failed(exc) => Some(format!("{target} delivery failed: {exc}")),
    }
}

/// `deliver_to_room`'s run key (line 123). `fresh_key` is the caller's uuid4
/// hex for jobs without an `execution_id`; upstream persists it on the job via
/// `setdefault` so a re-delivery of that job reuses it.
pub fn run_key(job: &Value, fresh_key: &str) -> String {
    job.get("execution_id")
        .filter(|value| py_truthy(value))
        .map(py_string)
        .unwrap_or_else(|| fresh_key.to_owned())
}
