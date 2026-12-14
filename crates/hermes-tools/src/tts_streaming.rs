//! Sentence cutter, interruption latch, byte cap, and provider resolver for
//! streaming TTS.
//!
//! PARITY: `tools/tts_streaming.py` @ a6d60ed is a 34-line shim forwarding to
//! `speech.synthesis.streaming` (556 LOC). This module ports the offline
//! contract of that target: `SentenceChunker`, the speech-interrupted latch,
//! the per-sentence byte cap, the `auto`/pinned provider resolver, and the PCM
//! sample-rate negotiation. Oracle: `tests/speech/test_tts_streaming.py`.
//!
//! INTENTIONAL DIVERGENCES (fail closed, never silent):
//! - Live provider streamers (ElevenLabs/OpenAI/Gemini/xAI wire calls) are
//!   absent: their SDK/network crates are not in `Cargo.toml`, which is
//!   Buffy-owned and frozen to this lane. `resolve_streaming_name` answers
//!   "which streamer, if any" so callers take the per-sentence sync fallback
//!   (`None`, same as upstream) instead of swapping voices.
//! - The speaker pipeline (`stream_tts_to_speaker`: sounddevice/afplay,
//!   prefetch, temp files) lives in the speaker surface, not this module.
//! - `SentenceChunker::from_config` reads `serde_json::Value`
//!   (`{"streaming": {"min_len": N}}`); dict plumbing from
//!   `tts_tool._load_tts_config` stays with the caller.
//! - A JSON `bool` min_len counts as 1 (Python `int(True) == 1` and
//!   `max(1, int(False)) == 1`); every other non-numeric value falls back
//!   to 20, matching upstream.

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use std::sync::Mutex;
use std::time::Instant;

/// Provisional PCM rate every built-in streamer starts at (24 kHz mono int16).
pub const DEFAULT_SAMPLE_RATE: u32 = 24000;

/// Per-sentence PCM byte cap, mirroring the sync providers' 16 MiB
/// bounded-body invariant. Runaway/hostile upstreams are truncated past it.
pub const STREAM_SENTENCE_BYTE_CAP: usize = 16 * 1024 * 1024;

/// Fallback priority for `tts.streaming.provider: auto` — best chunked
/// latency/quality first. Deliberately hard-coded (a UX decision); edge is
/// absent (no chunked-PCM API).
pub const PROVIDER_PRIORITY: &[&str] = &["elevenlabs", "gemini", "openai", "xai"];

/// Interruption latch note prepended to the next turn's model-bound message.
pub const SPEECH_INTERRUPTED_NOTE: &str =
    "[Note: the user interrupted your previous spoken reply before it finished.]";

/// A barge older than this never annotates an unrelated later message.
pub const INTERRUPT_TTL_S: f64 = 120.0;

/// The one list of model reasoning tag names, mirroring
/// `agent.think_scrubber.THINK_TAG_NAMES`. Every surface that hides reasoning
/// binds to these; consumers match case-insensitively.
pub const THINK_TAG_NAMES: &[&str] = &[
    "think",
    "thinking",
    "reasoning",
    "thought",
    "REASONING_SCRATCHPAD",
    "思考",
    "反思",
    "推理",
    "推敲",
    "mm:think",
];

fn think_alternation() -> String {
    THINK_TAG_NAMES
        .iter()
        .map(|n| regex::escape(n))
        .collect::<Vec<_>>()
        .join("|")
}

static THINK_BLOCK_RE: Lazy<Regex> = Lazy::new(|| {
    let alts: Vec<String> = THINK_TAG_NAMES
        .iter()
        .map(|n| format!("<{}[\\s>].*?</{}>", regex::escape(n), regex::escape(n)))
        .collect();
    Regex::new(&format!("(?is)(?:{})", alts.join("|")))
        .expect("tts_streaming think block regex")
});

static THINK_OPEN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!("(?i)<(?:{})(?=[\\s>]|$)", think_alternation()))
        .expect("tts_streaming think open regex")
});

static SENTENCE_BOUNDARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?<=[.!?])(?:\s|\n)|(?:\n\n)").expect("tts_streaming boundary regex")
});

static RATE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:^|[;\s])rate\s*=\s*(\d+)").expect("tts_streaming rate regex")
});

fn strip_think_blocks(text: &str) -> String {
    THINK_BLOCK_RE.replace_all(text, "").into_owned()
}

fn has_open_think_tag(buf: &str) -> bool {
    match THINK_OPEN_RE.captures_iter(buf).next() {
        Some(Ok(_)) => true,
        _ => false,
    }
}

fn first_boundary_at_or_after(buf: &str, start: usize) -> Option<usize> {
    for m in SENTENCE_BOUNDARY_RE.captures_iter(buf) {
        let m = m.expect("tts_streaming sentence boundary");
        let end = m.get(0).expect("full").range().end;
        if end <= start {
            continue;
        }
        return Some(end);
    }
    None
}

static INTERRUPTED_AT: Lazy<Mutex<Option<Instant>>> = Lazy::new(|| Mutex::new(None));

/// Record a barge-in on a spoken reply; the next turn's submit path pops it.
pub fn mark_speech_interrupted() {
    if let Ok(mut guard) = INTERRUPTED_AT.lock() {
        *guard = Some(Instant::now());
    }
}

/// Pop the latch; true when a barge happened within the TTL. One-shot.
pub fn take_speech_interrupted() -> bool {
    let at = INTERRUPTED_AT
        .lock()
        .map(|mut guard| guard.take())
        .unwrap_or(None);
    match at {
        Some(t) => barge_is_recent(t.elapsed().as_secs_f64()),
        None => false,
    }
}

/// Pure TTL rule behind `take_speech_interrupted`: an elapsed time under the
/// TTL keeps the barge live. Split out so the stale-barge case is oracle-
/// tested without mocking the clock.
pub fn barge_is_recent(elapsed_s: f64) -> bool {
    elapsed_s < INTERRUPT_TTL_S
}

/// Incremental sentence cutter for LLM token deltas, shared by the speaker
/// pipeline and the speak-stream WebSocket so every surface cuts speech
/// identically. Strips `<think>` blocks (even split across deltas) and merges
/// fragments shorter than `min_len` into the following sentence.
#[derive(Debug, Clone)]
pub struct SentenceChunker {
    pub min_len: usize,
    buf: String,
}

impl SentenceChunker {
    pub fn new(min_len: usize) -> Self {
        Self {
            min_len: min_len.max(1),
            buf: String::new(),
        }
    }

    /// Chunker honouring `tts.streaming.min_len`. 20 suits English; a CJK
    /// opener of 5-7 characters is a whole clause, so voice setups lower it.
    /// Floor 1: 0 would emit every boundary.
    pub fn from_config(config: &serde_json::Value) -> Self {
        Self::new(chunker_min_len_from_config(config))
    }

    /// Absorb `delta`; return every complete sentence now ready to speak.
    pub fn feed(&mut self, delta: &str) -> Vec<String> {
        let combined = format!("{}{}", self.buf, delta);
        self.buf = strip_think_blocks(&combined);
        if has_open_think_tag(&self.buf) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut start = 0usize;
        while let Some(end) = first_boundary_at_or_after(&self.buf, start) {
            let head = self.buf[..end].to_string();
            if head.trim().chars().count() < self.min_len {
                start = end;
                continue;
            }
            out.push(head);
            self.buf = self.buf[end..].to_string();
            start = 0;
        }
        out
    }

    /// Drain the tail (end-of-text or long-idle flush).
    pub fn flush(&mut self) -> Vec<String> {
        let mut tail = strip_think_blocks(&self.buf);
        self.buf.clear();
        let cut = THINK_OPEN_RE
            .captures_iter(&tail)
            .next()
            .and_then(|m| m.ok())
            .and_then(|c| c.get(0))
            .map(|m| m.range().start);
        if let Some(cut) = cut {
            tail.truncate(cut);
        }
        let stripped = tail.trim();
        if stripped.is_empty() {
            Vec::new()
        } else {
            vec![stripped.to_string()]
        }
    }
}

/// Validated `tts.streaming.min_len`: numbers truncate toward zero like
/// Python `int()`, numeric strings parse, everything else falls back to 20.
/// Floor 1.
pub fn chunker_min_len_from_config(config: &serde_json::Value) -> usize {
    let raw = config.get("streaming").and_then(|s| s.get("min_len"));
    match raw {
        None | Some(serde_json::Value::Null) => 20,
        // Python int(True) == 1; max(1, int(False)) == 1.
        Some(serde_json::Value::Bool(_)) => 1,
        Some(serde_json::Value::Number(n)) => {
            let v: i64 = if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u.min(i64::MAX as u64) as i64
            } else {
                n.as_f64().map(|f| f.trunc() as i64).unwrap_or(0)
            };
            v.max(1) as usize
        }
        Some(serde_json::Value::String(s)) => match s.trim().parse::<i64>() {
            Ok(v) => v.max(1) as usize,
            Err(_) => 20,
        },
        _ => 20,
    }
}

/// Pass chunks through, aborting past the per-sentence byte cap
/// (runaway/hostile upstream). The overflowing chunk is dropped, matching
/// upstream `_capped`.
pub fn cap_chunks(chunks: &[Vec<u8>], byte_cap: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(chunks.len());
    let mut total = 0usize;
    for chunk in chunks {
        total += chunk.len();
        if total > byte_cap {
            log::warn!(
                "streaming TTS exceeded {byte_cap} bytes for one sentence; truncating"
            );
            return out;
        }
        out.push(chunk.clone());
    }
    out
}

/// Resolve which streamer (if any) serves the configured provider.
/// `streaming_provider` is `tts.streaming.provider` (`""` when unset),
/// `configured_provider` the `_get_provider` result, `preferred` the caller's
/// override. A pinned name never substitutes another voice: unusable means
/// `None` (per-sentence sync fallback). `auto` returns the first usable in
/// `PROVIDER_PRIORITY`, else the configured provider when it streams
/// (the plugin-PCM path), else `None`. `available` folds built-in
/// credentials/SDK checks and plugin `streams_pcm` into one gate.
pub fn resolve_streaming_name(
    streaming_provider: &str,
    configured_provider: &str,
    preferred: Option<&str>,
    available: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let pinned = streaming_provider.to_lowercase();
    let pinned = pinned.trim();
    if pinned == "auto" {
        for name in PROVIDER_PRIORITY {
            if available(name) {
                return Some(name.to_string());
            }
        }
        let cfg = configured_provider.trim().to_lowercase();
        if !cfg.is_empty() && available(&cfg) {
            return Some(cfg);
        }
        return None;
    }
    let name = if !pinned.is_empty() {
        pinned.to_string()
    } else if let Some(p) = preferred {
        p.trim().to_lowercase()
    } else {
        configured_provider.trim().to_lowercase()
    };
    if name.is_empty() || !available(&name) {
        return None;
    }
    Some(name)
}

fn parse_rate(raw: &str) -> Option<u32> {
    let s = raw.trim();
    let s = s.strip_prefix('+').unwrap_or(s);
    match s.parse::<u32>() {
        Ok(n) if n > 0 => Some(n),
        _ => None,
    }
}

/// Rate an OpenAI-compatible TTS endpoint advertises: `X-Audio-Sample-Rate`
/// (the convention local servers use) or `rate=` in `Content-Type`
/// (`audio/pcm; rate=44100`); None if absent. Explicit header wins.
pub fn sample_rate_from_headers(
    x_audio_sample_rate: Option<&str>,
    content_type: Option<&str>,
) -> Option<u32> {
    if let Some(raw) = x_audio_sample_rate {
        return parse_rate(raw);
    }
    let ct = content_type?;
    let cap = RATE_RE.captures_iter(ct).next()?.ok()?;
    parse_rate(cap.get(1)?.as_str())
}

/// Validated `tts.openai.pcm_sample_rate`: the pre-request rate expectation.
/// Digit strings over zero win; missing, unparseable, or zero values fall back
/// to `DEFAULT_SAMPLE_RATE` (upstream logs a warning there too).
pub fn openai_expected_sample_rate(configured: Option<&str>) -> u32 {
    match configured {
        None => DEFAULT_SAMPLE_RATE,
        Some(raw) => {
            let s = raw.trim();
            if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = s.parse::<u32>() {
                    if n > 0 {
                        return n;
                    }
                }
            }
            log::warn!(
                "Invalid tts.openai.pcm_sample_rate {raw:?}; using {DEFAULT_SAMPLE_RATE} Hz"
            );
            DEFAULT_SAMPLE_RATE
        }
    }
}
