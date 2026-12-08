//! Parity oracles for `optional-skills/productivity/memento-flashcards/scripts/youtube_quiz.py`
//! @ a6d60ed and `tests/skills/test_youtube_quiz.py`.

use hermes_tools::youtube_quiz::{
    fetch_transcript, missing_dependency_error, normalize_segments, validate_video_id,
    FetcherFailure, TranscriptFetcher, TranscriptSegment, YoutubeQuizError, FETCH_LANGUAGES,
};

fn segs(texts: &[&str]) -> Vec<TranscriptSegment> {
    texts.iter().map(|t| TranscriptSegment::new(*t)).collect()
}

struct OkFetcher {
    segments: Vec<TranscriptSegment>,
    seen_languages: std::cell::RefCell<Vec<String>>,
}

impl TranscriptFetcher for OkFetcher {
    fn fetch(
        &self,
        _video_id: &str,
        languages: &[&str],
    ) -> Result<Vec<TranscriptSegment>, FetcherFailure> {
        *self.seen_languages.borrow_mut() =
            languages.iter().map(|l| l.to_string()).collect();
        Ok(self.segments.clone())
    }
}

struct ErrFetcher {
    error_type: String,
    message: String,
}

impl TranscriptFetcher for ErrFetcher {
    fn fetch(
        &self,
        _video_id: &str,
        _languages: &[&str],
    ) -> Result<Vec<TranscriptSegment>, FetcherFailure> {
        Err(FetcherFailure::new(
            self.error_type.clone(),
            self.message.clone(),
        ))
    }
}

#[test]
fn normalize_basic() {
    // test_youtube_quiz.py::TestNormalizeSegments::test_basic
    assert_eq!(normalize_segments(&segs(&["hello ", " world"])), "hello world");
}

#[test]
fn normalize_whitespace_only_is_empty() {
    // test_whitespace_only
    assert_eq!(normalize_segments(&segs(&["   ", "  "])), "");
}

#[test]
fn normalize_collapses_multiple_spaces() {
    // test_collapses_multiple_spaces
    assert_eq!(normalize_segments(&segs(&["a   b", "c  d"])), "a b c d");
}

#[test]
fn normalize_collapses_tabs_and_newlines() {
    // `re.sub(r"\s+", ...)` covers all whitespace, not just spaces.
    assert_eq!(normalize_segments(&segs(&["a\tb", "c\nd"])) , "a b c d");
}

#[test]
fn fetch_requests_english_languages_in_order() {
    let fetcher = OkFetcher {
        segments: segs(&["Hello world"]),
        seen_languages: std::cell::RefCell::new(Vec::new()),
    };
    let out = fetch_transcript(&fetcher, "abc123").expect("fetch ok");
    assert_eq!(out.video_id, "abc123");
    assert_eq!(out.transcript, "Hello world");
    assert_eq!(
        fetcher.seen_languages.borrow().as_slice(),
        &["en", "en-US", "en-GB", "en-CA", "en-AU"],
    );
    assert_eq!(FETCH_LANGUAGES, &["en", "en-US", "en-GB", "en-CA", "en-AU"]);
}

#[test]
fn fetch_success_json_shape() {
    // youtube_quiz.py cmd_fetch success `_out` keys.
    let fetcher = OkFetcher {
        segments: segs(&["This is a test", "transcript segment"]),
        seen_languages: std::cell::RefCell::new(Vec::new()),
    };
    let out = fetch_transcript(&fetcher, "abc123").expect("fetch ok");
    let json = out.to_json();
    assert_eq!(json["ok"], serde_json::json!(true));
    assert_eq!(json["video_id"], serde_json::json!("abc123"));
    let transcript = json["transcript"].as_str().expect("transcript str");
    assert!(transcript.contains("This is a test"));
    assert!(transcript.contains("transcript segment"));
}

#[test]
fn fetch_error_maps_type_and_message() {
    // test_fetch_error: `error == transcript_unavailable`.
    let fetcher = ErrFetcher {
        error_type: "NoTranscriptFound".to_string(),
        message: "Video unavailable".to_string(),
    };
    let err = fetch_transcript(&fetcher, "bad_id").expect_err("must fail");
    assert_eq!(err.code(), "transcript_unavailable");
    assert_eq!(
        err,
        YoutubeQuizError::TranscriptUnavailable {
            error_type: "NoTranscriptFound".to_string(),
            message: "Could not fetch transcript for bad_id: Video unavailable".to_string(),
        }
    );
    let json = err.to_json();
    assert_eq!(json["ok"], serde_json::json!(false));
    assert_eq!(json["error"], serde_json::json!("transcript_unavailable"));
    assert_eq!(json["error_type"], serde_json::json!("NoTranscriptFound"));
}

#[test]
fn fetch_empty_transcript_is_typed_error() {
    let fetcher = OkFetcher {
        segments: segs(&["   ", " "]),
        seen_languages: std::cell::RefCell::new(Vec::new()),
    };
    let err = fetch_transcript(&fetcher, "abc123").expect_err("must fail");
    assert_eq!(err.code(), "empty_transcript");
    let json = err.to_json();
    assert_eq!(json["ok"], serde_json::json!(false));
    assert_eq!(json["error"], serde_json::json!("empty_transcript"));
}

#[test]
fn missing_dependency_points_at_pm_environment() {
    let err = missing_dependency_error();
    assert_eq!(err.code(), "missing_dependency");
    assert!(err.message().contains("memento-flashcards/SKILL.md"));
    let json = err.to_json();
    assert_eq!(json["ok"], serde_json::json!(false));
    assert_eq!(json["error"], serde_json::json!("missing_dependency"));
}

#[test]
fn blank_video_id_rejected_before_fetch() {
    assert!(validate_video_id("").is_err());
    assert!(validate_video_id("   ").is_err());
    assert_eq!(validate_video_id("abc123").expect("valid"), "abc123");
    struct PanicFetcher;
    impl TranscriptFetcher for PanicFetcher {
        fn fetch(
            &self,
            _video_id: &str,
            _languages: &[&str],
        ) -> Result<Vec<TranscriptSegment>, FetcherFailure> {
            panic!("fetcher must not run for a blank id");
        }
    }
    let err = fetch_transcript(&PanicFetcher, "  ").expect_err("must fail");
    assert_eq!(err.code(), "invalid_video_id");
}
