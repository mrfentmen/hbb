//! Bot Mode DM chain gate, ported from `bots/dm_chain.py` @ a6d60ed.
//!
//! Upstream `tools/bot_mode_dm_chain.py` is a 34-line shim that re-exports
//! `bots.dm_chain`; the real logic lives in `bots/dm_chain.py` (115 LOC).
//! This module ports its pure decision helpers. Transport, roster I/O,
//! config reads, and the `agent.bot_chain` gate belong to other lanes;
//! callers supply the already-looked-up rows so this file does no I/O.
//!
//! Covered: `recipient_key` resolution order, `_peer_key` hostname match,
//! `_peer_url` host extraction, `_definitely_not_sent`, `send_gated`
//! target partitioning and wake selection, `_release_failed` filtering,
//! `Admission.envelope` hop encoding, and `bot_author_id`.

use std::collections::{HashMap, HashSet};

/// Marker stamped on notify-only replies (#144789); the receiver's turn
/// reads the reply flag from the message text.
pub const NO_REPLY_MARKER: &str = "[no reply needed]";

/// Relay row matched by `bots.relay.resolve_remote_target`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRow {
    pub profile: String,
    pub connection_id: String,
}

impl RelayRow {
    pub fn new(profile: impl Into<String>, connection_id: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
            connection_id: connection_id.into(),
        }
    }
}

/// The sender's turn author as `_peer_key` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnAuthor {
    pub id: String,
    pub is_bot: bool,
}

/// `agent.turn_author.bot_author_id`: `bot:<profile>`, or
/// `bot:<origin>/<profile>` for another install.
pub fn bot_author_id(profile: &str, origin: Option<&str>) -> String {
    match origin.map(str::trim).filter(|o| !o.is_empty()) {
        Some(o) => format!("bot:{o}/{profile}"),
        None => format!("bot:{profile}"),
    }
}

/// `raw_target.strip().lstrip("@")`.
pub fn normalize_target(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_string()
}

fn valid_peer_head(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 || !b[0].is_ascii_alphanumeric() {
        return false;
    }
    if !s.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return false;
    }
    b.iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

fn valid_peer_tail(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 || !b[0].is_ascii_alphanumeric() {
        return false;
    }
    b.iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

/// `_PEER_TARGET_RE`: `^([a-z0-9][a-z0-9_-]{0,63})/([a-zA-Z0-9][a-zA-Z0-9_-]{0,63})$`.
pub fn parse_peer_target(name: &str) -> Option<(String, String)> {
    let (head, tail) = name.split_once('/')?;
    if tail.contains('/') || !valid_peer_head(head) || !valid_peer_tail(tail) {
        return None;
    }
    Some((head.to_string(), tail.to_string()))
}

/// `name.lower() in sender.peers`.
pub fn is_known_peer(name: &str, peers: &[String]) -> bool {
    let want = name.to_lowercase();
    peers.iter().any(|p| p.to_lowercase() == want)
}

/// `urlparse(url).hostname or ""`, lowercased.
pub fn peer_url_host(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => url,
    };
    let hostport = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").trim()
    } else {
        hostport.split(':').next().unwrap_or("").trim()
    };
    host.to_lowercase()
}

/// `_peer_key`: a peer DM reaches us as `bot:<hostname>/<profile>`; when
/// this turn's author is that bot (same profile, origin matches the peer
/// URL host or its first label) the target is that identity, else
/// `peer:<name>/<profile>` lowercased.
pub fn peer_key(
    peer_name: &str,
    peer_profile: &str,
    author: Option<&TurnAuthor>,
    peer_host: &str,
) -> String {
    if let Some(a) = author {
        if a.is_bot {
            let stripped = a.id.strip_prefix("bot:").unwrap_or("");
            if let Some((origin, profile)) = stripped.rsplit_once('/') {
                if !origin.is_empty() && profile.eq_ignore_ascii_case(peer_profile) {
                    let host = peer_host.to_lowercase();
                    let origin_lc = origin.to_lowercase();
                    let short = host.split('.').next().unwrap_or("");
                    if !host.is_empty() && (origin_lc == host || origin_lc == short) {
                        return a.id.clone();
                    }
                }
            }
        }
    }
    format!("peer:{}/{}", peer_name.to_lowercase(), peer_profile.to_lowercase())
}

/// Lookups `recipient_key` needs; every I/O edge (relay roster read,
/// local-name resolve, peer-URL config read) is resolved by the caller.
pub struct RecipientLookups<'a> {
    /// Lowercase registered peer names.
    pub peers: &'a [String],
    /// Caller's own folder id; a local hit equal to it is skipped.
    pub me: &'a str,
    /// Precomputed `peer_key` for the peer branch.
    pub peer_key: Option<String>,
    /// `_relay_row(name)` when `"@"` is in the name.
    pub relay_row_at: Option<&'a RelayRow>,
    /// `_resolve_local_name(name, ...)` result (folder id).
    pub local: Option<&'a str>,
    /// `_relay_row(name)` fallback for the non-peer path.
    pub relay_row_any: Option<&'a RelayRow>,
}

/// `recipient_key` resolution order: registered peer, then
/// connection-qualified relay row, then a local bot other than self, then
/// any relay row, else `unresolved:<name>`.
pub fn recipient_key(raw_target: &str, lookups: &RecipientLookups<'_>) -> String {
    let name = normalize_target(raw_target);
    let peer = parse_peer_target(&name);
    if peer.is_some() || is_known_peer(&name, lookups.peers) {
        if let Some(key) = &lookups.peer_key {
            return key.clone();
        }
        if let Some((pn, pp)) = peer {
            return format!("peer:{}/{}", pn.to_lowercase(), pp.to_lowercase());
        }
        return format!("peer:{}/default", name.to_lowercase());
    }
    let row_at = if name.contains('@') {
        lookups.relay_row_at
    } else {
        None
    };
    let local = if row_at.is_some() {
        None
    } else {
        lookups.local
    };
    if let Some(l) = local {
        if l != lookups.me {
            return bot_author_id(l, None);
        }
    }
    let row = row_at.or(lookups.relay_row_any);
    if let Some(r) = row {
        return bot_author_id(&r.profile, Some(&r.connection_id));
    }
    format!("unresolved:{}", name.to_lowercase())
}

/// `_definitely_not_sent`: an error with no in-flight status
/// (`queued`/`ambiguous` keep their reservation).
pub fn definitely_not_sent(has_error: bool, status: Option<&str>) -> bool {
    has_error && matches!(status, None | Some("failed"))
}

/// One `message_agent` call's partition, mirroring `send_gated`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatePlan {
    pub refused: Vec<(String, String)>,
    pub notify_only: Vec<(String, String)>,
    pub normal: Vec<(String, String)>,
}

/// Split `(target, key)` pairs by the admission verdict. `notify_only`
/// applies only when the call expects a reply.
pub fn plan_dispatch(
    targets: &[String],
    keys: &[String],
    refused: &HashMap<String, String>,
    notify_only: &HashSet<String>,
    reply: bool,
) -> GatePlan {
    let mut plan = GatePlan {
        refused: Vec::new(),
        notify_only: Vec::new(),
        normal: Vec::new(),
    };
    for (t, k) in targets.iter().zip(keys.iter()) {
        if refused.contains_key(k) {
            plan.refused.push((t.clone(), k.clone()));
        } else if reply && notify_only.contains(k) {
            plan.notify_only.push((t.clone(), k.clone()));
        } else {
            plan.normal.push((t.clone(), k.clone()));
        }
    }
    plan
}

/// Single-target wake: notify-only replies and fire-and-forget sends ride
/// `wake="none"`; a normal send that expects a reply rides `"notify"`.
pub fn single_target_wake(is_notify_only: bool, reply: bool) -> &'static str {
    if is_notify_only || !reply {
        "none"
    } else {
        "notify"
    }
}

/// `Admission.envelope`: hop 1 is the receiver's default, so it is left out.
pub fn chain_envelope(hop: u64) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    if hop > 1 {
        out.insert("hops".to_string(), hop);
    }
    out
}

/// One ack's release verdict, mirroring `_release_failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckStatus {
    pub key: String,
    pub has_error: bool,
    pub status: Option<String>,
}

/// Keys whose ask and hop hand back after a definite no-send.
pub fn failed_releases(acks: &[AckStatus]) -> Vec<String> {
    acks.iter()
        .filter(|a| definitely_not_sent(a.has_error, a.status.as_deref()))
        .map(|a| a.key.clone())
        .collect()
}
