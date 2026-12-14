//! YouTube transcript fetch helpers, ported from
//! `skills/media/youtube-content/scripts/fetch_transcript.py` @ a6d60ed (124 LOC).
//!
//! Pure request/validation logic only: video-ID extraction, timestamp
//! formatting, language-list parsing, transcript text assembly, and fetch
//! error classification. The network call itself (upstream
//! `youtube_transcript_api.YouTubeTranscriptApi.fetch`) is an executor seam
//! ([`TranscriptFetcher`]): no HTTP client is wired here, so live shape and
//! error strings stay verifiable against the real backend by its owner.
//! Tests use fixture fetchers under `tests/` only; production selects no
//! fixture by default.

/// One transcript cue, matching the normalized upstream dict
/// (`text`, `start`, `duration`).
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptSegment {
    pub text: String,
    pub start: f64,
    pub duration: f64,
}

impl TranscriptSegment {
    pub fn new(text: impl Into<String>, start: f64, duration: f64) -> Self {
        Self {
            text: text.into(),
            start,
            duration,
        }
    }
}

/// Assembled transcript output, matching the JSON `main()` prints
/// (`video_id`, `segment_count`, `duration`, `full_text`, optional
/// `timestamped_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptDocument {
    pub video_id: String,
    pub segment_count: usize,
    pub duration: String,
    pub full_text: String,
    pub timestamped_text: Option<String>,
}

/// Error from a [`TranscriptFetcher`] backend: the raw message, before
/// [`classify_fetch_error`] maps it to the user-facing string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFetchError {
    pub message: String,
}

impl TranscriptFetchError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for TranscriptFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TranscriptFetchError {}

/// Executor seam for the network call upstream makes through
/// `youtube-transcript-api v1.x`. The real backend performs HTTP against
/// YouTube; tests implement this with recorded cues.
pub trait TranscriptFetcher {
    fn fetch(
        &self,
        video_id: &str,
        languages: Option<&[String]>,
    ) -> Result<Vec<TranscriptSegment>, TranscriptFetchError>;
}

fn is_id_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// Extract the 11-character video ID from URL forms or a bare ID.
/// Upstream `extract_video_id`: strip, then `re.search` for
/// `(?:v=|youtu\.be/|shorts/|embed/|live/)([A-Za-z0-9_-]{11})`,
/// then `^([A-Za-z0-9_-]{11})$`; else return the stripped input as-is.
pub fn extract_video_id(url_or_id: &str) -> String {
    let input = url_or_id.trim();
    let bytes = input.as_bytes();
    const MARKERS: &[&str] = &["v=", "youtu.be/", "shorts/", "embed/", "live/"];
    for i in 0..bytes.len() {
        for marker in MARKERS {
            let m = marker.as_bytes();
            if bytes.len() < i + m.len() + 11 {
                continue;
            }
            if &bytes[i..i + m.len()] != m {
                continue;
            }
            let id = &bytes[i + m.len()..i + m.len() + 11];
            if id.iter().all(|&b| is_id_char(b)) {
                // Upstream captures bytes; IDs are ASCII by construction.
                return String::from_utf8_lossy(id).into_owned();
            }
        }
    }
    if input.len() == 11 && input.bytes().all(is_id_char) {
        return input.to_string();
    }
    input.to_string()
}

/// Convert seconds to `H:MM:SS` or `M:SS`. Upstream `format_timestamp`:
/// `total = int(seconds)` then `divmod` (floor division), so negative
/// inputs use Euclidean division here to match Python exactly.
pub fn format_timestamp(seconds: f64) -> String {
    let total = seconds as i64;
    let h = total.div_euclid(3600);
    let remainder = total.rem_euclid(3600);
    let m = remainder.div_euclid(60);
    let s = remainder.rem_euclid(60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Parse `--language en,tr` into the list upstream passes to `api.fetch`.
/// `None` means auto (no `languages` argument). Entries are stripped;
/// empty entries are kept, exactly like the upstream list comprehension.
pub fn parse_languages(raw: Option<&str>) -> Option<Vec<String>> {
    raw.map(|s| s.split(',').map(|part| part.trim().to_string()).collect())
}

/// Join cue texts with single spaces, like upstream `full_text`.
pub fn full_text(segments: &[TranscriptSegment]) -> String {
    segments
        .iter()
        .map(|seg| seg.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Join `"<timestamp> <text>"` lines, like upstream `timestamped_text`.
pub fn timestamped_text(segments: &[TranscriptSegment]) -> String {
    segments
        .iter()
        .map(|seg| format!("{} {}", format_timestamp(seg.start), seg.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Duration label: last cue `start + duration` formatted, or `"0:00"`.
pub fn duration_label(segments: &[TranscriptSegment]) -> String {
    match segments.last() {
        Some(last) => format_timestamp(last.start + last.duration),
        None => "0:00".to_string(),
    }
}

/// Assemble the JSON document `main()` prints for `--text-only`-less runs.
pub fn build_transcript_document(
    video_id: &str,
    segments: &[TranscriptSegment],
    include_timestamps: bool,
) -> TranscriptDocument {
    TranscriptDocument {
        video_id: video_id.to_string(),
        segment_count: segments.len(),
        duration: duration_label(segments),
        full_text: full_text(segments),
        timestamped_text: include_timestamps.then(|| timestamped_text(segments)),
    }
}

/// Render `--text-only` output: timestamped lines or plain full text.
pub fn render_text_only(segments: &[TranscriptSegment], with_timestamps: bool) -> String {
    if with_timestamps {
        timestamped_text(segments)
    } else {
        full_text(segments)
    }
}

/// Classify a backend failure into the user-facing message `main()` prints
/// inside `{"error": ...}`. Matching is case-insensitive substring, in
/// upstream order: "disabled" first, then "no transcript".
pub fn classify_fetch_error(message: &str) -> String {
    let lower = message.to_lowercase();
    if lower.contains("disabled") {
        "Transcripts are disabled for this video.".to_string()
    } else if lower.contains("no transcript") {
        "No transcript found. Try specifying a language with --language.".to_string()
    } else {
        message.to_string()
    }
}

/// Fetch cues through `fetcher`, mapping backend failure to the
/// user-facing message. Pure aside from the injected executor.
pub fn fetch_transcript_with(
    fetcher: &impl TranscriptFetcher,
    video_id: &str,
    languages: Option<&[String]>,
) -> Result<Vec<TranscriptSegment>, String> {
    fetcher
        .fetch(video_id, languages)
        .map_err(|err| classify_fetch_error(&err.message))
}

/// Serialize a [`TranscriptDocument`] to the JSON shape `main()` prints.
pub fn document_to_json(doc: &TranscriptDocument) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "video_id".to_string(),
        serde_json::Value::String(doc.video_id.clone()),
    );
    map.insert(
        "segment_count".to_string(),
        serde_json::Value::from(doc.segment_count as u64),
    );
    map.insert(
        "duration".to_string(),
        serde_json::Value::String(doc.duration.clone()),
    );
    map.insert(
        "full_text".to_string(),
        serde_json::Value::String(doc.full_text.clone()),
    );
    if let Some(stamped) = &doc.timestamped_text {
        map.insert(
            "timestamped_text".to_string(),
            serde_json::Value::String(stamped.clone()),
        );
    }
    serde_json::Value::Object(map)
}
