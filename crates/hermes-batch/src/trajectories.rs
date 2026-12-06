//! Trajectory capture for batch runs (vibe.md V2, tasks 21–27 and 29).
//!
//! A [`Trajectory`] is the full record of one batch item: the prompt, the
//! ordered [`TrajectoryEvent`] stream (messages, tool calls, tool results),
//! the final [`ItemOutcome`], and optional token [`Usage`].
//!
//! Contract:
//! - Every trajectory carries [`TRAJECTORY_FORMAT_VERSION`], and the reader
//!   rejects any other version (task 26).
//! - [`Trajectory::redact_secrets`] scrubs the prompt and every event payload
//!   before the trajectory is written (task 23).
//! - [`Trajectory::write_atomic`] writes through a temp file + rename, so a
//!   reader never sees a partial trajectory (task 24). On a failed rename the
//!   temp file may be left behind.
//! - [`Trajectory::read`] and [`Trajectory::from_json`] reject corrupt input:
//!   non-JSON bytes are [`TrajectoryError::Corrupt`]; JSON that is missing
//!   fields or carries an unknown `format_version` is
//!   [`TrajectoryError::InvalidFormat`] (tasks 27, 28).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::Usage;

/// On-disk trajectory format version (vibe.md V2 task 26). The reader
/// accepts only this version.
pub const TRAJECTORY_FORMAT_VERSION: u32 = 1;

/// Cap for one serialized trajectory in bytes (vibe.md V2/V16 tasks 163, 166).
pub const MAX_TRAJECTORY_BYTES: usize = 2 * 1024 * 1024;

/// Typed trajectory errors (vibe.md V2 tasks 23, 27, 28).
#[derive(Debug, Error)]
pub enum TrajectoryError {
    /// The serialized trajectory exceeds MAX_TRAJECTORY_BYTES (tasks 163, 166).
    #[error("trajectory too large: {size} bytes > {max}")]
    TooLarge { size: usize, max: usize },
    /// The input is JSON but not a valid v1 trajectory: a required field is
    /// missing or mistyped, or `format_version` is unknown (task 26).
    #[error("invalid trajectory format: {0}")]
    InvalidFormat(String),
    /// The input is not valid JSON at all (task 28).
    #[error("corrupt trajectory: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// How one batch item ended (vibe.md V2 task 22).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemOutcome {
    Done,
    Failed(String),
    Cancelled,
}

/// One recorded step of an item run (vibe.md V2 task 22).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryEvent {
    Message { role: String, content: String },
    ToolCall { name: String, args_json: String },
    ToolResult { name: String, output_json: String },
}

/// Full capture of one batch item (vibe.md V2 tasks 21, 22).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trajectory {
    /// Format version; always [`TRAJECTORY_FORMAT_VERSION`] on write.
    pub format_version: u32,
    /// The batch item id this trajectory belongs to.
    pub id: String,
    /// The prompt that started the run.
    pub prompt: String,
    /// Events in the order they happened.
    pub events: Vec<TrajectoryEvent>,
    /// How the item ended.
    pub outcome: ItemOutcome,
    /// Token usage when known.
    pub usage: Option<Usage>,
}

impl Trajectory {
    /// Serialize to compact JSON. Infallible for this type: serializing
    /// plain data cannot fail.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("trajectory serialization cannot fail")
    }

    /// Parse a trajectory from JSON (vibe.md V2 task 27).
    ///
    /// Rejects anything that is not a valid v1 trajectory: non-JSON input is
    /// [`TrajectoryError::Corrupt`]; JSON that is not an object, is missing
    /// fields, has wrong-typed fields, or carries an unknown
    /// `format_version` is [`TrajectoryError::InvalidFormat`].
    pub fn from_json(s: &str) -> Result<Trajectory, TrajectoryError> {
        let value: serde_json::Value = serde_json::from_str(s)
            .map_err(|e| TrajectoryError::Corrupt(format!("not valid JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| TrajectoryError::InvalidFormat("expected a JSON object".into()))?;
        let version = obj.get("format_version").ok_or_else(|| {
            TrajectoryError::InvalidFormat("missing field `format_version`".into())
        })?;
        let version = version.as_u64().ok_or_else(|| {
            TrajectoryError::InvalidFormat("`format_version` must be an unsigned integer".into())
        })?;
        if version != u64::from(TRAJECTORY_FORMAT_VERSION) {
            return Err(TrajectoryError::InvalidFormat(format!(
                "unknown format_version {version}, expected {TRAJECTORY_FORMAT_VERSION}"
            )));
        }
        serde_json::from_value(value)
            .map_err(|e| TrajectoryError::InvalidFormat(format!("invalid trajectory: {e}")))
    }

    /// Write atomically (vibe.md V2 task 24): serialize to `<path>.tmp` in
    /// the same directory, then rename over `path`, so a concurrent reader
    /// sees either the old file or the new one, never a partial write.
    pub fn write_atomic(&self, path: &Path) -> Result<(), TrajectoryError> {
        let json = self.to_json_capped()?;
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Serialized size, capped at MAX_TRAJECTORY_BYTES (tasks 163, 166):
    /// an oversized trajectory is refused with its measured size instead of
    /// silently truncated.
    pub fn to_json_capped(&self) -> Result<String, TrajectoryError> {
        let json = self.to_json();
        if json.len() > MAX_TRAJECTORY_BYTES {
            return Err(TrajectoryError::TooLarge {
                size: json.len(),
                max: MAX_TRAJECTORY_BYTES,
            });
        }
        Ok(json)
    }

    /// Read and parse a trajectory file (vibe.md V2 task 27).
    pub fn read(path: &Path) -> Result<Trajectory, TrajectoryError> {
        let contents = fs::read_to_string(path)?;
        Trajectory::from_json(&contents)
    }

    /// Replace secret-looking substrings in the prompt and in every event
    /// payload with `[REDACTED]` (vibe.md V2 task 23). Returns the number of
    /// redactions performed.
    ///
    /// Detected patterns, on whitespace-delimited words:
    /// - `key=value` and `key: value` where the key (case-insensitive)
    ///   contains `token`, `key`, `secret`, `password`, or `authorization`;
    ///   a bare `Authorization:` / `api_key:` with its value in the next
    ///   word redacts that next word;
    /// - `Bearer` and `Basic` credentials after such a key, and after a bare
    ///   `Bearer` marker;
    /// - `sk-` style API keys with a 16+ character key body (so `sk-learn`
    ///   and `task-1234` survive).
    pub fn redact_secrets(&mut self) -> usize {
        let mut count = 0;
        let (prompt, n) = redact_text(&self.prompt);
        self.prompt = prompt;
        count += n;
        for event in &mut self.events {
            let field = match event {
                TrajectoryEvent::Message { content, .. } => content,
                TrajectoryEvent::ToolCall { args_json, .. } => args_json,
                TrajectoryEvent::ToolResult { output_json, .. } => output_json,
            };
            let (redacted, n) = redact_text(field);
            *field = redacted;
            count += n;
        }
        count
    }
}

// ---------------------------------------------------------------------------
// Secret redaction (vibe.md V2 task 23)
// ---------------------------------------------------------------------------

/// Replacement written over every redacted secret.
const REDACTED: &str = "[REDACTED]";

/// Keys containing any of these (case-insensitive) mark their value as a
/// secret: `token=...`, `api_key: ...`, `Authorization: ...`.
const SECRET_KEYWORDS: [&str; 5] = ["token", "key", "secret", "password", "authorization"];

/// Minimum `sk-` key body length for a redaction; keeps ordinary words like
/// `sk-learn` untouched.
const SK_KEY_MIN_BODY: usize = 16;

/// Redact a free-text payload (the prompt or one event string), preserving
/// its whitespace exactly. Returns the redacted text and the number of
/// redactions.
fn redact_text(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut pending = 0; // words still owed a redaction (value of a bare key)
    for chunk in input.split_inclusive(|c: char| c.is_whitespace()) {
        let split = chunk
            .find(|c: char| c.is_whitespace())
            .unwrap_or(chunk.len());
        let (word, tail) = chunk.split_at(split);
        if pending > 0 && !word.is_empty() {
            let mode = pending;
            pending = 0;
            if mode == 2 {
                // Continuation of an already-marked quoted value split
                // across words: the marker stands for the whole value, so
                // strip the remainder up to the value's closing
                // quote/terminator and keep the structural tail
                // (`plantedbrt77777"}}` -> `"}}`). No second marker, no
                // extra count.
                let bytes = word.as_bytes();
                let end = bytes
                    .iter()
                    .position(|&b| is_value_end(b))
                    .unwrap_or(bytes.len());
                if end > 0 {
                    out.push_str(word[end..].trim_start());
                } else {
                    out.push_str(word);
                }
                continue;
            }
            let (redacted, n, arms) = redact_word(word);
            if n > 0 || arms > 0 {
                // The word carried its own secret, or another bare key whose
                // value follows (`password: api_key: abc`).
                count += n;
                if arms > 0 {
                    pending = arms;
                }
                out.push_str(&redacted);
                if arms == 2 {
                    // The value continues in the next word: the whitespace
                    // tail is inside the redacted value — drop it.
                    continue;
                }
            } else if is_scheme_word(word) {
                // `Bearer` / `Basic` marker: keep it, redact the credential
                // that follows.
                out.push_str(word);
                pending = 1;
            } else {
                // The pending word IS the bare key's value: redact it whole.
                out.push_str(REDACTED);
                count += 1;
            }
            out.push_str(tail);
            continue;
        }
        if is_bearer_word(word) {
            // A bare `Bearer <token>` without the header name.
            out.push_str(word);
            out.push_str(tail);
            pending = 1;
            continue;
        }
        let (redacted, n, arms) = redact_word(word);
        count += n;
        if arms > 0 {
            pending = arms;
        }
        out.push_str(&redacted);
        if arms == 2 {
            // The value continues in the next word: the whitespace tail is
            // inside the redacted value — drop it.
            continue;
        }
        out.push_str(tail);
    }
    (out, count)
}

/// Redact one whitespace-delimited word. Returns the redacted word, the
/// number of redactions, and whether the word ends with a secret key whose
/// value lives in the next word (`Authorization:`, `"api_key":`, ...).
/// Redact `user:password@` credentials inside URLs. Returns the rewritten
/// word and the number of redactions.
fn redact_userinfo(word: &str) -> (String, usize) {
    let mut out = String::new();
    let mut count = 0;
    let mut rest = word;
    while let Some(pos) = rest.find("://") {
        let after = &rest[pos + 3..];
        let auth_end = after.find('/').unwrap_or(after.len());
        let authority = &after[..auth_end];
        if let Some(at) = authority.rfind('@') {
            if let Some(colon) = authority[..at].find(':') {
                out.push_str(&rest[..pos + 3 + colon + 1]);
                out.push_str(REDACTED);
                count += 1;
                // Continue FROM the `@`: the host and path stay intact.
                rest = &after[at..];
                continue;
            }
        }
        out.push_str(&rest[..pos + 3 + auth_end]);
        rest = &after[auth_end..];
    }
    out.push_str(rest);
    (out, count)
}

fn redact_word(word: &str) -> (String, usize, u8) {
    // URL userinfo first: scheme://user:password@host (task 165).
    let (word, userinfo_count) = redact_userinfo(word);
    let bytes = word.as_bytes();
    let mut out = String::with_capacity(word.len());
    let mut count = userinfo_count;
    let mut arms_next: u8 = 0;
    let mut copied = 0; // bytes of `word` already appended to `out`
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b's' && is_sk_key_start(bytes, i) {
            let body_end = sk_key_body_end(bytes, i + 3);
            if body_end - (i + 3) >= SK_KEY_MIN_BODY {
                out.push_str(&word[copied..i]);
                out.push_str(REDACTED);
                count += 1;
                copied = body_end;
                i = body_end;
                continue;
            }
        }
        if bytes[i] == b'=' || bytes[i] == b':' {
            let key = &word[key_start(bytes, i)..i];
            if key_has_secret_keyword(key) {
                let (value_start, value_end, quoted) = value_span(bytes, i);
                if value_end > value_start {
                    out.push_str(&word[copied..=i]);
                    out.push_str(&word[i + 1..value_start]);
                    out.push_str(REDACTED);
                    count += 1;
                    copied = value_end;
                    i = value_end;
                    // A QUOTED value that ran to the end of this word without
                    // its closing quote continues in the next one (e.g.
                    // `"Bearer <token>` split across whitespace). An unquoted
                    // value that reaches the word end is complete. The
                    // marker for the whole value is already emitted; the
                    // next word only needs its remainder stripped (flag 2).
                    if value_end == bytes.len() && quoted {
                        arms_next = 2;
                    }
                    continue;
                }
                // Secret key with its value in the next word.
                arms_next = 1;
            }
        }
        i += 1;
    }
    out.push_str(&word[copied..]);
    (out, count, arms_next)
}

/// True when `bytes[i..]` begins an `sk-` style key: the literal `sk-` not
/// glued to a preceding key character, so `task-1234` does not match.
fn is_sk_key_start(bytes: &[u8], i: usize) -> bool {
    bytes[i..].starts_with(b"sk-") && (i == 0 || !is_sk_body_byte(bytes[i - 1]))
}

/// End of the key body starting at `start` (just after `sk-`).
fn sk_key_body_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() && is_sk_body_byte(bytes[end]) {
        end += 1;
    }
    end
}

fn is_sk_body_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// Start of the key ending at the delimiter at `delim`.
fn key_start(bytes: &[u8], delim: usize) -> usize {
    let mut start = delim;
    while start > 0 && is_key_byte(bytes[start - 1]) {
        start -= 1;
    }
    start
}

/// Key characters: identifier characters plus the quotes JSON puts around
/// field names, so `"api_key"` matches with its quotes attached.
fn is_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'"' | b'\'')
}

/// Does `key` (case-insensitively) contain a secret keyword?
fn key_has_secret_keyword(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SECRET_KEYWORDS.iter().any(|kw| key.contains(kw))
}

/// Span of the value after the delimiter at `delim`: one opening quote is
/// skipped, and the span stops before the first value terminator, whose
/// position is returned so the terminator stays in the output.
fn value_span(bytes: &[u8], delim: usize) -> (usize, usize, bool) {
    let mut start = delim + 1;
    // Inside compact JSON the opening quote is escaped: `\"key\":\"value\"`.
    // Skip the whole `\"` pair, not just the quote byte, so the quote
    // structure of the JSON survives the redaction.
    let mut quoted = false;
    if start + 1 < bytes.len() && bytes[start] == b'\\' && bytes[start + 1] == b'"' {
        start += 2;
        quoted = true;
    } else if start < bytes.len() && (bytes[start] == b'"' || bytes[start] == b'\'') {
        start += 1;
        quoted = true;
    }
    let mut end = start;
    while end < bytes.len() && !is_value_end(bytes[end]) {
        end += 1;
    }
    (start, end, quoted)
}

fn is_value_end(b: u8) -> bool {
    matches!(
        b,
        b',' | b';' | b'&' | b'}' | b']' | b')' | b'>' | b'<' | b'"' | b'\''
    )
}

/// The word without wrapping quotes.
fn bare_word(word: &str) -> &str {
    word.trim_matches(|c: char| c == '"' || c == '\'')
}

/// True for a `Bearer` / `Basic` scheme marker, optionally quoted.
fn is_scheme_word(word: &str) -> bool {
    let bare = bare_word(word);
    bare.eq_ignore_ascii_case("bearer") || bare.eq_ignore_ascii_case("basic")
}

/// True for a standalone `Bearer` marker, optionally quoted.
fn is_bearer_word(word: &str) -> bool {
    bare_word(word).eq_ignore_ascii_case("bearer")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sample() -> Trajectory {
        Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: "traj-001".into(),
            prompt: "Summarize the report".into(),
            events: vec![
                TrajectoryEvent::Message {
                    role: "user".into(),
                    content: "hello".into(),
                },
                TrajectoryEvent::ToolCall {
                    name: "search".into(),
                    args_json: r#"{"query":"trajectories"}"#.into(),
                },
                TrajectoryEvent::ToolResult {
                    name: "search".into(),
                    output_json: r#"{"hits":3}"#.into(),
                },
                TrajectoryEvent::Message {
                    role: "assistant".into(),
                    content: "done".into(),
                },
            ],
            outcome: ItemOutcome::Done,
            usage: Some(Usage {
                input_tokens: 12,
                output_tokens: 34,
            }),
        }
    }

    fn tmp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("hermes-batch-{}-{}.json", name, std::process::id()))
    }

    #[test]
    fn json_round_trip_preserves_the_trajectory() {
        let t = sample();
        let parsed = Trajectory::from_json(&t.to_json()).unwrap();
        assert_eq!(parsed, t);
    }

    #[test]
    fn write_atomic_then_read_round_trips() {
        let t = sample();
        let path = tmp_path("write-read");
        t.write_atomic(&path).unwrap();
        assert_eq!(Trajectory::read(&path).unwrap(), t);
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn rejects_corrupt_json_as_corrupt() {
        for bad in ["", "not json", "{\"format_version\":1,"] {
            match Trajectory::from_json(bad) {
                Err(TrajectoryError::Corrupt(_)) => {}
                other => panic!("expected Corrupt for {bad:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_unknown_format_version_and_missing_fields() {
        let mut t = sample();
        t.format_version = 99;
        match Trajectory::from_json(&t.to_json()) {
            Err(TrajectoryError::InvalidFormat(msg)) => {
                assert!(msg.contains("format_version"), "got: {msg}");
            }
            other => panic!("expected InvalidFormat, got {other:?}"),
        }
        // Missing prompt, events, and outcome.
        let short = r#"{"format_version":1,"id":"x"}"#;
        assert!(matches!(
            Trajectory::from_json(short),
            Err(TrajectoryError::InvalidFormat(_))
        ));
        // Wrong-typed format_version.
        let typed = r#"{"format_version":"1","id":"x","prompt":"p","events":[],"outcome":"done"}"#;
        assert!(matches!(
            Trajectory::from_json(typed),
            Err(TrajectoryError::InvalidFormat(_))
        ));
        // Not an object at all.
        assert!(matches!(
            Trajectory::from_json("[1, 2, 3]"),
            Err(TrajectoryError::InvalidFormat(_))
        ));
    }

    #[test]
    fn redacts_planted_secrets_and_counts_them() {
        let mut t = Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: "traj-002".into(),
            prompt: "call https://api.example.dev with Authorization: Bearer abc123def456 and api_key=supersecret123".into(),
            events: vec![
                TrajectoryEvent::ToolCall {
                    name: "http".into(),
                    args_json: r#"{"url":"https://api.example.dev/v1","api_key":"sk-abcdefghij1234567890"}"# // secret-scan: allow (planted fake secret in test fixture)
                        .into(),
                },
                TrajectoryEvent::Message {
                    role: "assistant".into(),
                    content: "password: hunter2 and normal text stays".into(),
                },
            ],
            outcome: ItemOutcome::Failed("boom".into()),
            usage: None,
        };

        let n = t.redact_secrets();
        assert_eq!(n, 4, "one redaction per planted secret");

        assert_eq!(
            t.prompt,
            "call https://api.example.dev with Authorization: Bearer [REDACTED] and api_key=[REDACTED]"
        );
        assert_eq!(
            t.events[0],
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"url":"https://api.example.dev/v1","api_key":"[REDACTED]"}"#.into(),
            }
        );
        assert_eq!(
            t.events[1],
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "password: [REDACTED] and normal text stays".into(),
            }
        );

        let dump = t.to_json();
        for secret in [
            "abc123def456",
            "supersecret123",
            "sk-abcdefghij1234567890", // secret-scan: allow (planted fake secret in test fixture)
            "hunter2",
        ] {
            assert!(!dump.contains(secret), "leaked: {secret}");
        }
        assert!(dump.contains("[REDACTED]"));
    }

    #[test]
    fn redaction_leaves_clean_text_untouched() {
        let mut t = sample();
        t.prompt = "we used sk-learn on task-1234 and met at 12:34".into();
        let before = t.clone();
        assert_eq!(t.redact_secrets(), 0);
        assert_eq!(t, before);
    }

    #[test]
    fn read_missing_file_is_an_io_error() {
        let path = tmp_path("missing");
        let _ = fs::remove_file(&path);
        assert!(matches!(
            Trajectory::read(&path),
            Err(TrajectoryError::Io(_))
        ));
    }
}
