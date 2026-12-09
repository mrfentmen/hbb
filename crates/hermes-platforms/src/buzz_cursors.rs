//! Port of `plugins/platforms/buzz/buzz_cursors.py` (pinned `a6d60ed`).
//!
//! PARITY: per-channel receive cursors survive a Buzz restart. A file is trusted only for the same
//! bot identity and relay; malformed entries are skipped, the restored de-dupe set keeps only the
//! newest 500 ids, and a failed read falls back to seeding from history. Saves are atomic, and a
//! deferred write uses its own snapshot (never live state) and never moves the file backwards.
//!
//! Divergences: upstream resolves `HERMES_HOME` through `hermes_constants`; here the caller passes
//! the cursor file path. No async lock is needed — [`CursorWriter::persist`] serialises writers
//! through the caller's `written` generation — and the transport's atomic write is this module's
//! [`save_cursors`]. JSON is emitted compactly; the contract is the parsed structure, not spacing.

use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

/// Per-channel de-dupe set bound (events).
pub const SEEN_CAP: usize = 500;

/// One channel's persisted cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelCursor {
    pub chat_type: String,
    pub last_ts: i64,
    pub seen: Vec<String>,
}

/// The on-disk cursor document: identity and relay gate the channels below them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CursorFile {
    pub identity: String,
    pub relay: String,
    pub channels: BTreeMap<String, ChannelCursor>,
}

impl CursorFile {
    pub fn empty(identity: &str, relay: &str) -> Self {
        Self {
            identity: identity.to_string(),
            relay: relay.to_string(),
            channels: BTreeMap::new(),
        }
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

/// `str(value or "")` from upstream: falsy values become the empty string.
fn str_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) if s.is_empty() => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
        Some(other) => value_text(other),
    }
}

/// `int(value or 0)`: integers, truncated floats and decimal strings; anything else skips the
/// entry, matching upstream's `except (TypeError, ValueError): continue`.
fn parse_ts(value: Option<&Value>) -> Option<i64> {
    match value {
        None | Some(Value::Null) => Some(0),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|number| number as i64)),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        Some(Value::Bool(b)) => Some(i64::from(*b)),
        _ => None,
    }
}

/// Read persisted cursors. A missing, unreadable, wrong-identity or wrong-relay file yields an
/// empty document so the caller seeds from history; no failure reaches the caller.
pub fn load_cursors(path: &Path, identity: &str, relay: &str) -> CursorFile {
    let mut out = CursorFile::empty(identity, relay);
    let Ok(raw) = fs::read_to_string(path) else {
        return out;
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let Ok(data) = serde_json::from_str::<Value>(text) else {
        return out;
    };
    if !data.is_object()
        || data.get("identity").and_then(Value::as_str) != Some(identity)
        || data.get("relay").and_then(Value::as_str) != Some(relay)
    {
        return out;
    }
    let Some(channels) = data.get("channels").and_then(Value::as_object) else {
        return out;
    };
    for (channel_id, entry) in channels {
        let Some(fields) = entry.as_object() else {
            continue;
        };
        let Some(last_ts) = parse_ts(fields.get("last_ts")) else {
            continue;
        };
        let seen: Vec<String> = fields
            .get("seen")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(value_text).collect())
            .unwrap_or_default();
        let seen: Vec<String> = seen
            .into_iter()
            .rev()
            .take(SEEN_CAP)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        out.channels.insert(
            channel_id.clone(),
            ChannelCursor {
                chat_type: str_or_empty(fields.get("chat_type")),
                last_ts,
                seen,
            },
        );
    }
    out
}

/// Snapshot of every channel the adapter watches. Empty `chat_type` becomes the `"group"` default.
pub fn cursor_payload(
    identity: &str,
    relay: &str,
    channels: &BTreeMap<String, ChannelCursor>,
) -> CursorFile {
    CursorFile {
        identity: identity.to_string(),
        relay: relay.to_string(),
        channels: channels
            .iter()
            .map(|(id, state)| {
                (
                    id.clone(),
                    ChannelCursor {
                        chat_type: if state.chat_type.is_empty() {
                            "group".to_string()
                        } else {
                            state.chat_type.clone()
                        },
                        last_ts: state.last_ts,
                        seen: state.seen.clone(),
                    },
                )
            })
            .collect(),
    }
}

/// Atomically persist a cursor document: write a sibling temp file, fsync it, rename it into place
/// and fsync the directory. A failure leaves the previous file untouched.
pub fn save_cursors(path: &Path, payload: &CursorFile) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| -> Result<(), String> {
        let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Cheap change detector for one channel's cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorMark {
    pub last_ts: i64,
    pub seen_len: usize,
    pub last_seen: Option<String>,
}

pub fn cursor_mark(state: &ChannelCursor) -> CursorMark {
    CursorMark {
        last_ts: state.last_ts,
        seen_len: state.seen.len(),
        last_seen: state.seen.last().cloned(),
    }
}

/// A write of the cursor as it stood when this writer was made. Its payload never changes with
/// live state, and a write older than one already landed is skipped so the file never moves back.
#[derive(Debug, Clone)]
pub struct CursorWriter {
    payload: CursorFile,
    generation: u64,
}

impl CursorWriter {
    pub fn new(payload: CursorFile, generation: u64) -> Self {
        Self {
            payload,
            generation,
        }
    }

    /// Returns true when the write ran, updating the caller's shared `written` generation.
    pub fn persist(&self, written: &mut u64, write: impl FnOnce(&CursorFile)) -> bool {
        if self.generation > *written {
            *written = self.generation;
            write(&self.payload);
            true
        } else {
            false
        }
    }
}
