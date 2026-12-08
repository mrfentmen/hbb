//! YouTube transcript fetch for Memento quiz generation, ported from
//! `optional-skills/productivity/memento-flashcards/scripts/youtube_quiz.py`
//! @ a6d60ed (88 LOC).
//!
//! Upstream `fetch` shells out to the optional `youtube_transcript_api`
//! package: missing package yields `missing_dependency`, an API exception
//! yields `transcript_unavailable`, an empty normalized transcript yields
//! `empty_transcript`, otherwise `{"ok": true, "video_id", "transcript"}`.
//! Quiz question *generation* is the agent LLM, not this module.
//!
//! PORT SEAMS (documented divergences):
//! - No `youtube-transcript-api` crate is declared in the frozen
//!   `crates/hermes-tools/Cargo.toml`, and no network access belongs in
//!   this crate. The API call is a [`TranscriptFetcher`] seam the caller
//!   wires to a real HTTP client; this module owns request validation,
//!   `to_raw_data` unwrapping order, normalization, and error mapping.
//! - Upstream passes any `video_id` string to the API and maps the failure
//!   to `transcript_unavailable`. The port rejects a blank id up front as
//!   [`YoutubeQuizError::InvalidVideoId`] to avoid a network round trip;
//!   the wire code (`transcript_unavailable`) is unchanged for non-blank ids.
//! - Upstream normalizes `str(seg.get("text", ""))` per segment; the port
//!   takes [`TranscriptSegment`] (`text` already a string) and applies the
//!   same strip, drop-empty, join, collapse-`\s+`, strip pipeline.

use std::fmt;

/// Languages requested from the transcript API, in upstream order.
pub const FETCH_LANGUAGES: &[&str] = &["en", "en-US", "en-GB", "en-CA", "en-AU"];

/// One transcript segment. Upstream reads `seg.get("text", "")` then `str()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptSegment {
    pub text: String,
}

impl TranscriptSegment {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

/// Failure raised by the [`TranscriptFetcher`] seam.
/// Carries what upstream records: `type(exc).__name__` and `str(exc)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetcherFailure {
    pub error_type: String,
    pub message: String,
}

impl FetcherFailure {
    pub fn new(error_type: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error_type: error_type.into(),
            message: message.into(),
        }
    }
}

/// Executor seam for the `youtube_transcript_api.YouTubeTranscriptApi().fetch`
/// call. Wire a real HTTP client here; tests use fakes.
pub trait TranscriptFetcher {
    fn fetch(
        &self,
        video_id: &str,
        languages: &[&str],
    ) -> Result<Vec<TranscriptSegment>, FetcherFailure>;
}

/// Typed errors matching the upstream JSON `error` codes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum YoutubeQuizError {
    /// `youtube_transcript_api` not installed. Upstream message points at
    /// the isolated PM helper environment in memento-flashcards/SKILL.md.
    #[error("missing_dependency: {message}")]
    MissingDependency { message: String },
    /// API raised. Upstream message: `Could not fetch transcript for {id}: {exc}`.
    #[error("transcript_unavailable: {message}")]
    TranscriptUnavailable {
        error_type: String,
        message: String,
    },
    /// Normalized transcript held no usable text.
    #[error("empty_transcript: {message}")]
    EmptyTranscript { message: String },
    /// Blank video id rejected before any fetch (port-only code).
    #[error("invalid_video_id: {message}")]
    InvalidVideoId { message: String },
}

impl YoutubeQuizError {
    /// Upstream JSON `error` code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingDependency { .. } => "missing_dependency",
            Self::TranscriptUnavailable { .. } => "transcript_unavailable",
            Self::EmptyTranscript { .. } => "empty_transcript",
            Self::InvalidVideoId { .. } => "invalid_video_id",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::MissingDependency { message }
            | Self::TranscriptUnavailable { message, .. }
            | Self::EmptyTranscript { message }
            | Self::InvalidVideoId { message } => message,
        }
    }

    /// Upstream `_out` failure shape.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::MissingDependency { message } => serde_json::json!({
                "ok": false,
                "error": "missing_dependency",
                "message": message,
            }),
            Self::TranscriptUnavailable {
                error_type,
                message,
            } => serde_json::json!({
                "ok": false,
                "error": "transcript_unavailable",
                "error_type": error_type,
                "message": message,
            }),
            Self::EmptyTranscript { message } => serde_json::json!({
                "ok": false,
                "error": "empty_transcript",
                "message": message,
            }),
            Self::InvalidVideoId { message } => serde_json::json!({
                "ok": false,
                "error": "invalid_video_id",
                "message": message,
            }),
        }
    }
}

/// Successful fetch result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchSuccess {
    pub video_id: String,
    pub transcript: String,
}

impl FetchSuccess {
    /// Upstream `_out` success shape.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": true,
            "video_id": self.video_id,
            "transcript": self.transcript,
        })
    }
}

impl fmt::Display for FetchSuccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_json())
    }
}

/// Upstream `_normalize_segments`: strip each text, drop empties, join with
/// one space, collapse every `\s+` run, strip ends.
pub fn normalize_segments(segments: &[TranscriptSegment]) -> String {
    let mut joined = String::new();
    for seg in segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(text);
    }
    // Collapse runs of whitespace (mirrors `re.sub(r"\s+", " ", ...)`).
    let mut out = String::with_capacity(joined.len());
    let mut in_space = false;
    for ch in joined.chars() {
        if ch.is_whitespace() {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out.trim().to_string()
}

/// Reject a blank video id before any fetch.
pub fn validate_video_id(video_id: &str) -> Result<&str, YoutubeQuizError> {
    if video_id.trim().is_empty() {
        return Err(YoutubeQuizError::InvalidVideoId {
            message: "video_id must not be blank".to_string(),
        });
    }
    Ok(video_id)
}

/// Upstream `cmd_fetch` minus CLI/JSON I/O: validate, fetch with
/// [`FETCH_LANGUAGES`], normalize, map empty to `empty_transcript`.
/// A seam `Err` maps to `transcript_unavailable` with the upstream message
/// shape `Could not fetch transcript for {id}: {exc}`.
pub fn fetch_transcript(
    fetcher: &impl TranscriptFetcher,
    video_id: &str,
) -> Result<FetchSuccess, YoutubeQuizError> {
    let video_id = validate_video_id(video_id)?;
    let segments = fetcher
        .fetch(video_id, FETCH_LANGUAGES)
        .map_err(|failure| YoutubeQuizError::TranscriptUnavailable {
            message: format!("Could not fetch transcript for {video_id}: {}", failure.message),
            error_type: failure.error_type,
        })?;
    let transcript = normalize_segments(&segments);
    if transcript.is_empty() {
        return Err(YoutubeQuizError::EmptyTranscript {
            message: format!("Transcript for {video_id} contained no usable text."),
        });
    }
    Ok(FetchSuccess {
        video_id: video_id.to_string(),
        transcript,
    })
}

/// Upstream missing-dependency arm of `cmd_fetch`.
pub fn missing_dependency_error() -> YoutubeQuizError {
    YoutubeQuizError::MissingDependency {
        message: "Use the isolated PM helper environment described in memento-flashcards/SKILL.md."
            .to_string(),
    }
}
