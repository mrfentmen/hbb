//! Streaming-TTS format descriptor, handle, and turn-scoped suppression helper.
//!
//! PARITY: `gateway/platforms/base_streaming_tts.py` @ a6d60ed (whole module,
//! lines 1-48). Upstream re-exports these names from `gateway.platforms.base`;
//! this is the dependency-free leaf that base imports.
//!
//! TRANSLATION NOTE: upstream `turn_marker: Any` is rendered with Python's
//! `str()` into the key, so Rust callers pass that string form as
//! `Option<&str>`. The keyword-only `event` object reduces to the two
//! attributes the helper reads ([`StreamingTTSEvent`]).

use std::collections::HashSet;

/// Declared PCM format for a streaming-TTS session.
///
/// PARITY: `AudioFormat` (upstream lines 13-18). Every written chunk is raw
/// little-endian PCM at this rate / channels / sample width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: i64,
    pub channels: i64,
    pub sample_width: i64,
}

impl Default for AudioFormat {
    fn default() -> Self {
        Self {
            sample_rate: 24_000,
            channels: 1,
            sample_width: 2, // bytes per sample (int16 = 2)
        }
    }
}

/// Opaque handle returned by `begin_streaming_tts`.
///
/// PARITY: `StreamingTTSHandle` (upstream lines 22-30). Adapters may extend it
/// with platform state; these fields are consumer bookkeeping / cancellation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamingTTSHandle {
    pub chat_id: String,
    pub audio_format: AudioFormat,
    /// True once the first PCM chunk is written: a later failure ends cleanly
    /// instead of falling back to whole-file TTS.
    pub audible: bool,
    /// Set by `abort_streaming_tts`; late chunks are dropped.
    pub aborted: bool,
}

/// The two attributes the upstream helper reads from `event` with `getattr`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamingTTSEvent<'a> {
    pub message_id: Option<&'a str>,
    pub platform_update_id: Option<&'a str>,
}

/// Per-turn streaming-TTS suppression key, or `None` when no key exists.
///
/// PARITY: `streaming_tts_turn_key` (upstream lines 33-41). Turn-scoped, not
/// chat-scoped, so overlapping turns in one chat cannot suppress each other.
/// The marker is normally the run generation, else the event's message /
/// platform update id.
pub fn streaming_tts_turn_key(
    session_key: Option<&str>,
    turn_marker: Option<&str>,
    event: Option<StreamingTTSEvent<'_>>,
) -> Option<String> {
    let session_key = session_key?;
    if session_key.is_empty() {
        return None;
    }

    let marker = match turn_marker {
        Some(marker) => marker,
        None => {
            let event = event?;
            let message_id = event.message_id.unwrap_or_default();
            if !message_id.is_empty() {
                message_id
            } else {
                let update_id = event.platform_update_id.unwrap_or_default();
                if update_id.is_empty() {
                    return None;
                }
                update_id
            }
        }
    };

    Some(format!("{session_key}:{marker}"))
}

/// Pure, turn-scoped auto-TTS suppression decision.
///
/// PARITY: `streaming_tts_should_skip_whole_file` (upstream lines 44-48).
pub fn streaming_tts_should_skip_whole_file(
    completed_turns: &HashSet<String>,
    session_key: Option<&str>,
    turn_marker: Option<&str>,
    event: Option<StreamingTTSEvent<'_>>,
) -> bool {
    match streaming_tts_turn_key(session_key, turn_marker, event) {
        Some(key) => completed_turns.contains(&key),
        None => false,
    }
}
