//! Parity oracles for
//! `skills/media/youtube-content/scripts/fetch_transcript.py` @ a6d60ed.
//! Upstream tests: `tests/skills/test_fetch_transcript.py` (issue #22243).
//! Network (`YouTubeTranscriptApi.fetch`) is an executor seam; tests here
//! use a fixture fetcher and never touch the network.

use hermes_tools::fetch_transcript::{
    build_transcript_document, classify_fetch_error, document_to_json, duration_label,
    extract_video_id, fetch_transcript_with, format_timestamp, full_text, parse_languages,
    render_text_only, timestamped_text, TranscriptFetchError, TranscriptFetcher,
    TranscriptSegment,
};

fn cues() -> Vec<TranscriptSegment> {
    vec![
        TranscriptSegment::new("first line", 0.0, 5.0),
        TranscriptSegment::new("second line", 5.0, 2.5),
    ]
}

struct FixtureFetcher {
    cues: Vec<TranscriptSegment>,
    err: Option<String>,
    seen_languages: std::cell::RefCell<Option<Vec<String>>>,
}

impl TranscriptFetcher for FixtureFetcher {
    fn fetch(
        &self,
        _video_id: &str,
        languages: Option<&[String]>,
    ) -> Result<Vec<TranscriptSegment>, TranscriptFetchError> {
        *self.seen_languages.borrow_mut() = languages.map(|l| l.to_vec());
        match &self.err {
            Some(message) => Err(TranscriptFetchError::new(message.clone())),
            None => Ok(self.cues.clone()),
        }
    }
}

// Upstream TestExtractVideoId.

#[test]
fn standard_watch_url() {
    assert_eq!(
        extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
        "dQw4w9WgXcQ"
    );
}

#[test]
fn short_url() {
    assert_eq!(
        extract_video_id("https://youtu.be/dQw4w9WgXcQ"),
        "dQw4w9WgXcQ"
    );
}

#[test]
fn shorts_url() {
    assert_eq!(
        extract_video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
        "dQw4w9WgXcQ"
    );
}

#[test]
fn url_with_extra_params() {
    assert_eq!(
        extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42"),
        "dQw4w9WgXcQ"
    );
}

#[test]
fn embed_and_live_and_bare_id() {
    assert_eq!(
        extract_video_id("https://www.youtube.com/embed/dQw4w9WgXcQ"),
        "dQw4w9WgXcQ"
    );
    assert_eq!(
        extract_video_id("https://www.youtube.com/live/dQw4w9WgXcQ"),
        "dQw4w9WgXcQ"
    );
    assert_eq!(extract_video_id("dQw4w9WgXcQ"), "dQw4w9WgXcQ");
}

#[test]
fn unrecognized_input_returns_stripped() {
    assert_eq!(extract_video_id("  not a url  "), "not a url");
}

// Upstream TestFormatTimestamp.

#[test]
fn seconds_only() {
    assert_eq!(format_timestamp(90.0), "1:30");
}

#[test]
fn zero() {
    assert_eq!(format_timestamp(0.0), "0:00");
}

#[test]
fn minutes_only() {
    assert_eq!(format_timestamp(600.0), "10:00");
}

#[test]
fn hours_and_fraction_truncates() {
    assert_eq!(format_timestamp(3661.0), "1:01:01");
    assert_eq!(format_timestamp(5.9), "0:05");
}

// Pure assembly (upstream main()).

#[test]
fn text_assembly_matches_main() {
    let segments = cues();
    assert_eq!(full_text(&segments), "first line second line");
    assert_eq!(
        timestamped_text(&segments),
        "0:00 first line\n0:05 second line"
    );
    assert_eq!(duration_label(&segments), "0:07");
    assert_eq!(duration_label(&[]), "0:00");
    assert_eq!(render_text_only(&segments, false), "first line second line");
    assert_eq!(
        render_text_only(&segments, true),
        "0:00 first line\n0:05 second line"
    );
}

#[test]
fn document_shape_matches_main_json() {
    let segments = cues();
    let doc = build_transcript_document("dQw4w9WgXcQ", &segments, false);
    assert_eq!(doc.segment_count, 2);
    assert_eq!(doc.duration, "0:07");
    assert_eq!(doc.timestamped_text, None);
    let value = document_to_json(&doc);
    assert_eq!(value["video_id"], "dQw4w9WgXcQ");
    assert_eq!(value["segment_count"], 2);
    assert!(value.get("timestamped_text").is_none());

    let stamped = build_transcript_document("dQw4w9WgXcQ", &segments, true);
    let stamped_value = document_to_json(&stamped);
    assert_eq!(
        stamped_value["timestamped_text"],
        "0:00 first line\n0:05 second line"
    );
}

#[test]
fn language_parsing_matches_argparse_split() {
    assert_eq!(parse_languages(None), None);
    assert_eq!(
        parse_languages(Some("en,tr")),
        Some(vec!["en".to_string(), "tr".to_string()])
    );
    assert_eq!(
        parse_languages(Some(" en , tr ")),
        Some(vec!["en".to_string(), "tr".to_string()])
    );
}

#[test]
fn error_classification_matches_main() {
    assert_eq!(
        classify_fetch_error("Subtitles are disabled for this video"),
        "Transcripts are disabled for this video."
    );
    assert_eq!(
        classify_fetch_error("No transcript found for video"),
        "No transcript found. Try specifying a language with --language."
    );
    assert_eq!(classify_fetch_error("boom"), "boom");
}

#[test]
fn fetcher_seam_passes_languages_and_maps_errors() {
    let ok = FixtureFetcher {
        cues: cues(),
        err: None,
        seen_languages: std::cell::RefCell::new(None),
    };
    let langs = vec!["en".to_string()];
    let segments = fetch_transcript_with(&ok, "dQw4w9WgXcQ", Some(&langs)).expect("fixture ok");
    assert_eq!(segments.len(), 2);
    assert_eq!(*ok.seen_languages.borrow(), Some(langs));

    let failing = FixtureFetcher {
        cues: vec![],
        err: Some("Transcripts are DISABLED here".to_string()),
        seen_languages: std::cell::RefCell::new(None),
    };
    let err = fetch_transcript_with(&failing, "dQw4w9WgXcQ", None).expect_err("fixture fails");
    assert_eq!(err, "Transcripts are disabled for this video.");
}
