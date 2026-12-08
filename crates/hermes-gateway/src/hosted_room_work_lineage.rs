//! Passive work-record lineage: validate committed evidence spans, never elect an owner.
//!
//! PARITY: `gateway/hosted_room_work_lineage.py` @ a6d60ed (whole module).
//!
//! Upstream imports `validate_history`, `at_sequence`, `read_history_locked`
//! and `digest` from sibling modules that have no Rust port yet. Those private
//! helpers are implemented here from their pinned upstream behavior rather
//! than stubbed, so this module has no dependency on an unmerged lane.

use std::fmt;

use rusqlite::{params, Connection};
use serde_json::{Map, Value};

use WorkLineageError::{AuthorityHistory, Database, WorkRecord, WorkRecordPrefix};

/// PARITY: `MAX_AUTHORITY_SPANS` (upstream authority history, line 17).
pub const MAX_AUTHORITY_SPANS: usize = 1024;

/// Both the outgoing owner's fence and the new owner's claim open a span.
const TRANSFER_KINDS: [&str; 2] = ["authority.claimed", "authority.lost"];

/// One committed authority generation, beginning at `from_seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthoritySpan {
    pub gateway_id: String,
    pub epoch: u64,
    pub from_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkLineageError {
    /// `AuthorityHistoryError` from the upstream authority-history helpers.
    AuthorityHistory(&'static str),
    /// `WorkRecordPrefixError`: the canonical history prefix is missing.
    WorkRecordPrefix(&'static str),
    /// `WorkRecordError`: provenance does not match the committed spans.
    WorkRecord(&'static str),
    Database(String),
}

impl fmt::Display for WorkLineageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AuthorityHistory(msg)
            | Self::WorkRecordPrefix(msg)
            | Self::WorkRecord(msg) => f.write_str(msg),
            Self::Database(msg) => f.write_str(msg.as_str()),
        }
    }
}

impl std::error::Error for WorkLineageError {}

impl From<rusqlite::Error> for WorkLineageError {
    fn from(err: rusqlite::Error) -> Self {
        Database(err.to_string())
    }
}

/// PARITY: `source_prefix_locked` (lines 5-24).
///
/// Returns the validated authority spans and the canonical history digest.
/// The caller passes the authority from the room row; this function grants no
/// control rights and never changes any row.
pub fn source_prefix_locked(
    conn: &Connection,
    room_id: &str,
    authority: &Value,
    seq: u64,
) -> Result<(Vec<AuthoritySpan>, String), WorkLineageError> {
    let gateway_id = authority
        .get("gateway_id")
        .and_then(Value::as_str)
        .ok_or(AuthorityHistory("authority gateway must be a string"))?;
    let epoch = authority
        .get("epoch")
        .and_then(Value::as_u64)
        .ok_or(AuthorityHistory("authority history coordinates are invalid"))?;

    let history = match read_history_locked(conn, room_id, gateway_id, epoch)? {
        Some(history) => history,
        None => {
            return Err(WorkRecordPrefix(
                "successor work evidence has no verified lineage",
            ))
        }
    };
    validate_history(&history, gateway_id, epoch)?;

    let mut stmt = conn.prepare(
        "SELECT seq,authority_epoch,actor_json,kind FROM hosted_room_events \
         WHERE room_id=? AND seq<=? ORDER BY seq",
    )?;
    let events = stmt
        .query_map(params![room_id, seq as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut count = 0u64;
    for (event_seq, event_epoch, actor_json, kind) in events {
        count += 1;
        let span = at_sequence(&history, count)?;
        let actor: Value = serde_json::from_str(&actor_json)
            .map_err(|_| WorkRecordPrefix("work record history prefix is not verified"))?;
        let boundary = span.epoch > 1 && count == span.from_seq;
        let is_transfer = TRANSFER_KINDS.contains(&kind.as_str());
        let event_seq = history_int(event_seq)
            .map_err(|_| WorkRecordPrefix("work record history prefix is not verified"))?;
        let event_epoch = history_int(event_epoch)
            .map_err(|_| WorkRecordPrefix("work record history prefix is not verified"))?;
        if event_seq != count
            || event_epoch != span.epoch
            || (actor.get("kind").and_then(Value::as_str) == Some("gateway")
                && actor.get("id").and_then(Value::as_str) != Some(span.gateway_id.as_str()))
            || is_transfer != boundary
        {
            return Err(WorkRecordPrefix(
                "work record history prefix is not verified",
            ));
        }
    }
    if count != seq {
        return Err(WorkRecordPrefix(
            "work record history prefix is unavailable",
        ));
    }
    Ok((history, digest(&history)))
}

/// PARITY: `validate_provenance` (lines 27-35).
///
/// Execution generation stays an independent per-task counter; only the event
/// source and the original authority span are checked here.
pub fn validate_provenance(
    record: &Value,
    spans: &[AuthoritySpan],
) -> Result<(), WorkLineageError> {
    let tasks = record
        .get("tasks")
        .and_then(Value::as_array)
        .ok_or(WorkRecord("work record fields are invalid"))?;
    for task in tasks {
        at_sequence(spans, task_seq(task)?)?;
    }
    let receipts = record
        .get("receipts")
        .and_then(Value::as_array)
        .ok_or(WorkRecord("work record fields are invalid"))?;
    for receipt in receipts {
        let home = receipt.get("home_install_id").and_then(Value::as_str);
        let authority = receipt.get("authority_gateway_id").and_then(Value::as_str);
        let epoch = receipt.get("authority_epoch").and_then(Value::as_u64);
        let matched = match (home, authority, epoch) {
            (Some(home), Some(authority), Some(epoch)) => {
                spans.iter().any(|span| {
                    span.gateway_id == home && home == authority && span.epoch == epoch
                })
            }
            _ => false,
        };
        if !matched {
            return Err(WorkRecord(
                "work record receipt has no original authority span",
            ));
        }
    }
    Ok(())
}

/// PARITY: `task_origins` (lines 38-40): task id to its authority at the source event.
pub fn task_origins(
    record: &Value,
    spans: &[AuthoritySpan],
) -> Result<Map<String, Value>, WorkLineageError> {
    let tasks = record
        .get("tasks")
        .and_then(Value::as_array)
        .ok_or(WorkRecord("work record fields are invalid"))?;
    let mut origins = Map::new();
    for task in tasks {
        let task_id = task
            .get("task_id")
            .and_then(Value::as_str)
            .ok_or(WorkRecord("work record fields are invalid"))?;
        let span = at_sequence(spans, task_seq(task)?)?;
        origins.insert(
            task_id.to_string(),
            serde_json::json!({"gateway_id": span.gateway_id, "epoch": span.epoch}),
        );
    }
    Ok(origins)
}

fn task_seq(task: &Value) -> Result<u64, WorkLineageError> {
    task.get("source_event_seq")
        .and_then(Value::as_u64)
        .ok_or(WorkRecord("work record fields are invalid"))
}

/// PARITY: `read_history_locked` (authority history lines 83-118).
fn read_history_locked(
    conn: &Connection,
    room_id: &str,
    gateway_id: &str,
    epoch: u64,
) -> Result<Option<Vec<AuthoritySpan>>, WorkLineageError> {
    let mut stmt = conn.prepare(
        "SELECT seq,authority_epoch,actor_json,payload_json FROM hosted_room_events \
         WHERE room_id=? AND kind IN ('authority.claimed','authority.lost') \
         ORDER BY seq LIMIT ?",
    )?;
    let rows = stmt
        .query_map(
            params![room_id, MAX_AUTHORITY_SPANS as i64],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() >= MAX_AUTHORITY_SPANS {
        return Err(AuthorityHistory("authority history exceeds its bound"));
    }
    if rows.is_empty() {
        return if epoch == 1 {
            Ok(None)
        } else {
            Err(AuthorityHistory(
                "current authority has no committed lineage",
            ))
        };
    }

    let first: Value = serde_json::from_str(&rows[0].3)
        .map_err(|_| AuthorityHistory("authority history has no previous owner"))?;
    if first.get("previous_gateway_id").and_then(Value::as_str) == Some("legacy") {
        return Ok(None);
    }
    let previous = first
        .get("previous_gateway_id")
        .ok_or(AuthorityHistory("authority history has no previous owner"))?;
    let mut history = vec![AuthoritySpan {
        gateway_id: gateway_id_value(previous)?,
        epoch: 1,
        from_seq: 0,
    }];
    for (row_seq, row_epoch, actor_json, payload_json) in &rows {
        let actor: Value = serde_json::from_str(actor_json)
            .map_err(|_| AuthorityHistory("authority claim provenance is invalid"))?;
        let payload: Value = serde_json::from_str(payload_json)
            .map_err(|_| AuthorityHistory("authority claim provenance is invalid"))?;
        if !is_authority_control(&actor) || !payload.is_object() {
            return Err(AuthorityHistory(
                "authority claim provenance is invalid",
            ));
        }
        let expected = history.last().unwrap().epoch + 1;
        let previous_gateway = history.last().unwrap().gateway_id.clone();
        let claim_epoch = history_int(*row_epoch)?;
        let claim_seq = history_int(*row_seq)?;
        if payload.get("previous_gateway_id").and_then(Value::as_str)
            != Some(previous_gateway.as_str())
            || payload.get("authority_epoch").and_then(Value::as_u64) != Some(expected)
            || claim_epoch != expected
        {
            return Err(AuthorityHistory(
                "authority claim does not extend its predecessor",
            ));
        }
        let new_gateway = payload
            .get("authority_gateway_id")
            .ok_or(AuthorityHistory("authority claim provenance is invalid"))?;
        history.push(AuthoritySpan {
            gateway_id: gateway_id_value(new_gateway)?,
            epoch: expected,
            from_seq: claim_seq,
        });
    }
    validate_history(&history, gateway_id, epoch)?;
    Ok(Some(history))
}

fn is_authority_control(actor: &Value) -> bool {
    let object = match actor.as_object() {
        Some(object) => object,
        None => return false,
    };
    object.len() == 2
        && object.get("kind").and_then(Value::as_str) == Some("system")
        && object.get("id").and_then(Value::as_str) == Some("authority-control")
}

/// PARITY: `validate_history` (authority history lines 44-66).
fn validate_history(
    spans: &[AuthoritySpan],
    gateway_id: &str,
    epoch: u64,
) -> Result<(), WorkLineageError> {
    if spans.is_empty() || spans.len() > MAX_AUTHORITY_SPANS {
        return Err(AuthorityHistory(
            "authority history exceeds its bound or is absent",
        ));
    }
    for (index, span) in spans.iter().enumerate() {
        if span.epoch < 1 || span.epoch >= 1 << 63 || span.from_seq >= 1 << 63 {
            return Err(AuthorityHistory("authority history coordinates are invalid"));
        }
        if index == 0 {
            if span.epoch != 1 || span.from_seq != 0 {
                return Err(AuthorityHistory(
                    "authority history has no verified starting point",
                ));
            }
        } else {
            let previous = &spans[index - 1];
            if span.epoch != previous.epoch + 1 || span.from_seq <= previous.from_seq {
                return Err(AuthorityHistory(
                    "authority history has a gap or unordered boundary",
                ));
            }
        }
    }
    let last = spans.last().unwrap();
    if last.gateway_id != gateway_id || last.epoch != epoch {
        return Err(AuthorityHistory(
            "authority history does not reach the current owner",
        ));
    }
    Ok(())
}

/// PARITY: `at_sequence` (authority history lines 69-74).
fn at_sequence<'a>(
    spans: &'a [AuthoritySpan],
    seq: u64,
) -> Result<&'a AuthoritySpan, WorkLineageError> {
    spans
        .iter()
        .rev()
        .find(|span| seq >= span.from_seq)
        .ok_or(AuthorityHistory(
            "event precedes the known authority history",
        ))
}

fn history_int(value: i64) -> Result<u64, WorkLineageError> {
    u64::try_from(value)
        .ok()
        .filter(|value| *value < 1 << 63)
        .ok_or(AuthorityHistory("authority history coordinates are invalid"))
}

/// PARITY: `identifier(..., label="authority gateway", max_chars=128)` plus the
/// canonical round-trip check in `_gateway` (authority history lines 37-42).
fn gateway_id_value(value: &Value) -> Result<String, WorkLineageError> {
    let raw = value
        .as_str()
        .ok_or(AuthorityHistory("authority gateway must be a string"))?;
    let trimmed = raw.trim();
    let canonical = !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && trimmed.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-')
        });
    if !canonical {
        return Err(AuthorityHistory("invalid authority gateway"));
    }
    if trimmed != raw {
        return Err(AuthorityHistory("authority gateway must be canonical"));
    }
    Ok(trimmed.to_string())
}

/// PARITY: `digest` (work records lines 55-60): canonical JSON, SHA-256 hex.
/// Keys are emitted in Python's `sort_keys=True` order.
fn digest(spans: &[AuthoritySpan]) -> String {
    let mut encoded = String::from("[");
    for (index, span) in spans.iter().enumerate() {
        if index > 0 {
            encoded.push(',');
        }
        encoded.push_str("{\"epoch\":");
        encoded.push_str(&span.epoch.to_string());
        encoded.push_str(",\"from_seq\":");
        encoded.push_str(&span.from_seq.to_string());
        encoded.push_str(",\"gateway_id\":");
        encoded.push_str(&Value::String(span.gateway_id.clone()).to_string());
        encoded.push('}');
    }
    encoded.push(']');
    let hash = sha256(encoded.as_bytes());
    let mut out = String::with_capacity(64);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in hash {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// FIPS 180-4 SHA-256, hand-rolled: the crate manifest is frozen against new
/// deps. Same FIPS core as `crates/hermes-platforms/src/slack.rs` (MIT, this repo).
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (word, value) in block.as_chunks::<4>().0.iter().zip(w.iter_mut()) {
            *value = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (index, word) in h.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
