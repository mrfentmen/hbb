//! Bot-Mode agent-to-agent DM delivery, ported from
//! `tools/bot_mode_dm.py` @ a6d60ed.
//!
//! Upstream is a 34-line shim: `tools/bot_mode_dm.py` forwards to
//! `bots/dm_delivery.py` (882 LOC). This module ports the stable pure
//! contracts of that delivery lane that the upstream tests pin
//! (`tests/tools/test_bot_mode_dm.py` and its `test_bot_mode_dm_*.py`
//! siblings): size caps, target-shape predicates, local-name resolution
//! (exact folder id first, friendly-name aliases second, ambiguous names
//! fail closed), message validation, runner-argv parsing, delivery-id
//! derivation, and the `Message from …` signature.
//!
//! PORT SEAMS (live gateway I/O stays out, same as upstream's stdlib-only
//! runner lane):
//! - Roster/profile/peer data are caller-provided slices, never read here.
//! - Admission to the live Bot Chat owner, terminal spawning, relay
//!   envelopes, and waiting for the reply need the gateway runtime and are
//!   not ported; only the argv this module builds for the runner is.
//! - `delivery_id_for_path_str` hashes the path string as given. Upstream
//!   hashes `Path.resolve()` output; pass an already-resolved absolute path
//!   to get the same id.
//! - Failure-reason strings (`bots/failure_reasons.py`) are not classified
//!   here; [`error_payload`] takes an optional pre-classified reason.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};

/// Message body cap: generous for real work, small enough that a runaway
/// paste can't turn one DM into a context bomb on the recipient.
pub const MESSAGE_MAX_CHARS: usize = 16000;
/// The delivery runner's completion notification IS the reply: sized like a
/// message plus the runner's header and failure prose.
pub const REPLY_COMPLETION_CHARS: usize = MESSAGE_MAX_CHARS + 2000;
/// Directory (under the temp root) owning each DM payload file.
pub const DM_DIR_NAME: &str = "hermes-dm";
/// Orphaned DM payload lifetime, in seconds (24h).
pub const DM_STALE_SECONDS: u64 = 24 * 60 * 60;
/// One wait window for a live owner to settle a delivery.
pub const LIVE_WAIT_SECONDS: u64 = 300;
/// Past this the runner reports pending (do not resend) and exits.
pub const LIVE_WAIT_MAX_SECONDS: u64 = 30 * 60;

/// Tokens the Desktop mention parser reserves; a bot titled "Hermes" never
/// hijacks @hermes (`bots/roster_probe.py`).
pub const RESERVED_ALIASES: &[&str] = &["all", "everyone", "user", "default", "hermes"];

/// The `@handle` a local profile answers to; `names` are the roster's folder
/// ids. The default profile is @hermes only while no real profile holds that
/// name (mirrors `bots/roster_probe.py::_handle`).
pub fn handle_for_profile(name: &str, names: &[String]) -> String {
    if name == "default" && !names.iter().any(|n| n == "hermes") {
        "hermes".to_string()
    } else {
        name.to_string()
    }
}

/// The folder id a bare @handle names on this install: @hermes is the
/// default profile's alias only while no real profile holds that name
/// (mirrors `bots/roster_probe.py::_profile_for_handle`).
pub fn profile_for_handle(handle: &str, names: &[String]) -> String {
    if handle == "hermes" && !names.iter().any(|n| n == "hermes") {
        "default".to_string()
    } else {
        handle.to_string()
    }
}

fn is_handle_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Lower-cased mention forms of a friendly name, mirroring the Desktop's
/// `mentionNameForms`: slugified (`"Dr. Foo"` → `dr-foo`) and collapsed
/// (`drfoo`). Reserved tokens and empty forms are dropped (mirrors
/// `bots/roster_probe.py::alias_forms`).
pub fn alias_forms(value: &str) -> HashSet<String> {
    let name = value.trim().to_lowercase();
    let mut slug = String::with_capacity(name.len());
    let mut last_was_dash = true; // leading runs collapse into the strip
    for c in name.chars() {
        if matches!(c, 'a'..='z' | '0'..='9' | '_' | '-') {
            slug.push(c);
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    let collapsed: String = name.chars().filter(|c| is_handle_char(*c)).collect();
    [slug, collapsed]
        .into_iter()
        .filter(|f| {
            let mut chars = f.chars();
            match chars.next() {
                Some(first) if first.is_ascii_alphanumeric() => (),
                _ => return false,
            }
            f.chars().all(is_handle_char) && !RESERVED_ALIASES.contains(&f.as_str())
        })
        .collect()
}

fn peer_first_ok(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

fn peer_rest_ok(c: char) -> bool {
    peer_first_ok(c) || c == '_' || c == '-'
}

fn local_first_ok(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn local_rest_ok(c: char) -> bool {
    local_first_ok(c) || c == '_' || c == '-'
}

/// `<peer>/<agent>`: peer names are lowercase (`hermes peer` normalizes
/// them); the agent part admits uppercase too.
pub fn parse_peer_target(raw: &str) -> Option<(String, String)> {
    let (peer, agent) = raw.split_once('/')?;
    if peer.len() > 64 || agent.len() > 64 || peer.is_empty() || agent.is_empty() {
        return None;
    }
    let mut chars = peer.chars();
    if !chars.next().is_some_and(peer_first_ok) || !chars.all(peer_rest_ok) {
        return None;
    }
    let mut chars = agent.chars();
    if !chars.next().is_some_and(local_first_ok) || !chars.all(local_rest_ok) {
        return None;
    }
    Some((peer.to_string(), agent.to_string()))
}

/// A bare registered peer name (lowercase handle shape).
pub fn is_bare_peer_shape(raw: &str) -> bool {
    if raw.len() > 64 || raw.is_empty() {
        return false;
    }
    let mut chars = raw.chars();
    chars.next().is_some_and(peer_first_ok) && chars.all(peer_rest_ok)
}

/// A local teammate name shape (folder id, friendly name, or @-slug core).
pub fn is_local_target_shape(raw: &str) -> bool {
    if raw.len() > 64 || raw.is_empty() {
        return false;
    }
    let mut chars = raw.chars();
    chars.next().is_some_and(local_first_ok) && chars.all(local_rest_ok)
}

/// Map a target to a local profile folder id: an exact folder id
/// (case-insensitive; `hermes` → `default` unless a real `hermes` profile
/// holds that handle), else — when `aliases` is given — a friendly name or
/// Desktop @-slug via the alias map. Ambiguous friendly names resolve to
/// `None` so a DM never lands on the wrong bot (#100671).
pub fn resolve_local_name(
    target: &str,
    roster: &[String],
    aliases: Option<&HashMap<String, HashSet<String>>>,
) -> Option<String> {
    let want = profile_for_handle(&target.trim().to_lowercase(), roster);
    let exact = roster
        .iter()
        .find(|name| name.to_lowercase() == want)
        .cloned();
    if exact.is_some() {
        return exact;
    }
    let aliases = aliases?;
    let mut forms = alias_forms(&want);
    forms.insert(want.clone());
    let mut hits: HashSet<&String> = HashSet::new();
    for form in &forms {
        if let Some(ids) = aliases.get(form) {
            hits.extend(ids);
        }
    }
    if hits.len() == 1 {
        hits.into_iter().next().cloned()
    } else {
        None
    }
}

/// Every local folder id `target` could name: its exact folder id, or every
/// bot whose friendly-name forms match. Unlike [`resolve_local_name`] an
/// ambiguous friendly name still counts, so two bots titled like a peer
/// cannot hand the bare name to the peer route.
pub fn local_claims(
    target: &str,
    roster: &[String],
    aliases: &HashMap<String, HashSet<String>>,
) -> HashSet<String> {
    // No aliases: folder ids only, so the alias map is read once.
    if let Some(exact) = resolve_local_name(target, roster, None) {
        return HashSet::from([exact]);
    }
    let want = target.trim().to_lowercase();
    let mut forms = alias_forms(&want);
    forms.insert(want);
    let mut out = HashSet::new();
    for form in &forms {
        if let Some(ids) = aliases.get(form) {
            out.extend(ids.iter().cloned());
        }
    }
    out
}

/// A bare target that names both a local profile and a registered peer must
/// not silently take the peer route (#145241). Returns the colliding local
/// folder ids (minus the caller) when the bare name is ambiguous.
pub fn bare_peer_collision(
    raw_target: &str,
    me: &str,
    roster: &[String],
    aliases: &HashMap<String, HashSet<String>>,
    peers: &[String],
) -> Option<HashSet<String>> {
    if raw_target.contains('/') || !peers.contains(&raw_target.to_lowercase()) {
        return None;
    }
    let mut claims = local_claims(raw_target, roster, aliases);
    claims.remove(me);
    if claims.is_empty() { None } else { Some(claims) }
}

/// Why a message body was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageValidationError {
    Empty,
    Oversized { len: usize },
}

impl std::fmt::Display for MessageValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "message must not be empty"),
            Self::Oversized { len } => write!(
                f,
                "message is {len} chars, over the {MESSAGE_MAX_CHARS}-char cap"
            ),
        }
    }
}

impl std::error::Error for MessageValidationError {}

/// Empty/whitespace-only and over-cap bodies are refused before any roster
/// lookup or delivery spawn.
pub fn validate_message(message: &str) -> Result<(), MessageValidationError> {
    if message.trim().is_empty() {
        return Err(MessageValidationError::Empty);
    }
    let len = message.chars().count();
    if len > MESSAGE_MAX_CHARS {
        return Err(MessageValidationError::Oversized { len });
    }
    Ok(())
}

/// The `Message from …` signature stamped on an admitted DM body.
pub fn dm_signature(display_name: &str, handle: &str) -> String {
    format!("Message from 🤖 {display_name} (@{handle}): ")
}

/// The admitted DM body: signature plus the sender's text verbatim.
pub fn format_dm_body(display_name: &str, handle: &str, message: &str) -> String {
    format!("{}{}", dm_signature(display_name, handle), message)
}

/// One delivery id per DM file: the dispatch ack, the live-owner intent and
/// every retry of the runner derive it the same way. Pass an
/// already-resolved absolute path (upstream hashes `Path.resolve()` output).
pub fn delivery_id_for_path_str(resolved_dm_file: &str) -> String {
    let digest = Sha256::digest(resolved_dm_file.as_bytes());
    format!("{digest:x}")
}

/// The pinned live-delivery intent beside a DM file (the cache sweep globs
/// `*.live.json`).
pub fn live_intent_file(dm_file: &str) -> String {
    format!("{dm_file}.live.json")
}

/// The runner's transport mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerMode {
    /// Peer transport: the message rides stdin.
    Stdin,
    /// Local transport: the runner admits a query-file turn.
    QueryFile,
}

impl RunnerMode {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "stdin" => Some(Self::Stdin),
            "query-file" => Some(Self::QueryFile),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdin => "stdin",
            Self::QueryFile => "query-file",
        }
    }
}

/// Split `--run-delivery [--author <json>] <mode> <dm_file> <argv…>` into its
/// parts; `None` when malformed. Stdlib-only upstream (`_runner_argv`): the
/// boot-failure report runs it when no Hermes import is available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerArgs {
    pub author_json: Option<String>,
    pub mode: RunnerMode,
    pub dm_file: String,
    pub argv: Vec<String>,
}

pub fn parse_runner_argv(args: &[String]) -> Option<RunnerArgs> {
    let (first, rest) = args.split_first()?;
    if first != "--run-delivery" {
        return None;
    }
    let (author_json, rest) = match rest.split_first() {
        Some((head, tail)) if head == "--author" => match tail.split_first() {
            Some((author, tail)) => (Some(author.clone()), tail),
            None => return None,
        },
        _ => (None, rest),
    };
    let (mode, rest) = rest.split_first()?;
    let (dm_file, argv) = rest.split_first()?;
    Some(RunnerArgs {
        author_json,
        mode: RunnerMode::parse(mode)?,
        dm_file: dm_file.clone(),
        argv: argv.to_vec(),
    })
}

/// The tool's JSON error envelope: `error` plus the roster context the
/// sender needs to pick a valid target. Mirrors `_err` (the `reason`
/// classification lives in `bots/failure_reasons.py` and is passed through
/// pre-classified when known).
pub fn error_payload(
    message: &str,
    roster: Option<&[String]>,
    peers: Option<&[String]>,
    reason: Option<&str>,
) -> String {
    let mut payload = serde_json::Map::new();
    payload.insert(
        "error".to_string(),
        serde_json::Value::String(message.to_string()),
    );
    if let Some(reason) = reason {
        payload.insert(
            "reason".to_string(),
            serde_json::Value::String(reason.to_string()),
        );
    }
    if let Some(roster) = roster {
        payload.insert(
            "teammates".to_string(),
            roster.iter().map(|n| serde_json::Value::String(n.clone())).collect(),
        );
    }
    if let Some(peers) = peers {
        payload.insert(
            "peers".to_string(),
            peers.iter().map(|n| serde_json::Value::String(n.clone())).collect(),
        );
    }
    serde_json::Value::Object(payload).to_string()
}
