//! Parity tests for `cron.scheduler_delivery_media` @ a6d60ed.
//! Upstream cases: `tests/cron/test_media_delivery_parity.py`
//! (`TestLiveAdapterMediaFailuresSurfaced`) plus the extension routing table
//! in the ported module. Adapter doubles live only in this test file.

use std::cell::RefCell;
use std::collections::HashSet;

use hermes_cron::scheduler_delivery_media::{
    route_media, send_media_via_adapter, MediaDispatcher, MediaRoute, MediaSendRequest, SendResult,
};
use serde_json::{json, Map};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    method: String,
    path_key: String,
    path: String,
    is_voice: bool,
    chat_id: String,
}

struct RecordingDispatcher {
    platform: Option<String>,
    outcome: SendResult,
    available: bool,
    calls: RefCell<Vec<Call>>,
}

impl RecordingDispatcher {
    fn success() -> Self {
        Self {
            platform: Some("slack".to_owned()),
            outcome: SendResult {
                success: true,
                error: None,
                ambiguous_ack: false,
            },
            available: true,
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl MediaDispatcher for RecordingDispatcher {
    fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    fn dispatch(
        &self,
        route: MediaRoute,
        chat_id: &str,
        media_path: &str,
        is_voice: bool,
        _metadata: Option<&Map<String, serde_json::Value>>,
    ) -> Option<SendResult> {
        self.calls.borrow_mut().push(Call {
            method: route.method().to_owned(),
            path_key: route.path_key().to_owned(),
            path: media_path.to_owned(),
            is_voice,
            chat_id: chat_id.to_owned(),
        });
        if self.available {
            Some(self.outcome.clone())
        } else {
            None
        }
    }
}

fn job() -> Map<String, serde_json::Value> {
    json!({"id": "job-media-1"}).as_object().unwrap().clone()
}

#[test]
fn routes_media_by_file_extension() {
    assert_eq!(
        route_media(Some("slack"), "/tmp/report.mp4", false, false),
        MediaRoute::Video
    );
    assert_eq!(
        route_media(Some("slack"), "/tmp/photo.PNG", false, false),
        MediaRoute::Image
    );
    assert_eq!(
        route_media(Some("slack"), "/tmp/photo.png", false, true),
        MediaRoute::Document
    );
    assert_eq!(
        route_media(None, "/tmp/report.pdf", false, false),
        MediaRoute::Document
    );
    assert_eq!(
        route_media(Some("slack"), "/tmp/song.mp3", false, false),
        MediaRoute::Voice { is_voice: false }
    );
    assert_eq!(
        route_media(Some("telegram"), "/tmp/song.mp3", false, false),
        MediaRoute::Voice { is_voice: false }
    );
    assert_eq!(
        route_media(Some("telegram"), "/tmp/note.ogg", false, false),
        MediaRoute::Document
    );
    assert_eq!(
        route_media(Some("telegram"), "/tmp/note.ogg", true, false),
        MediaRoute::Voice { is_voice: true }
    );
}

#[test]
fn route_names_match_the_adapter_methods() {
    assert_eq!(MediaRoute::Voice { is_voice: true }.method(), "send_voice");
    assert_eq!(
        MediaRoute::Voice { is_voice: true }.path_key(),
        "audio_path"
    );
    assert_eq!(MediaRoute::Video.method(), "send_video");
    assert_eq!(MediaRoute::Video.path_key(), "video_path");
    assert_eq!(MediaRoute::Image.method(), "send_image_file");
    assert_eq!(MediaRoute::Image.path_key(), "image_path");
    assert_eq!(MediaRoute::Document.method(), "send_document");
    assert_eq!(MediaRoute::Document.path_key(), "file_path");
}

#[test]
fn failed_media_send_returns_errors() {
    let mut dispatcher = RecordingDispatcher::success();
    dispatcher.outcome = SendResult {
        success: false,
        error: Some("upload rejected".to_owned()),
        ambiguous_ack: false,
    };
    let files = vec![("/tmp/report.pdf".to_owned(), false)];
    let filtered: HashSet<String> = ["/tmp/report.pdf".to_owned()].into();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let errors = send_media_via_adapter(&dispatcher, &request, &mut job());
    assert_eq!(
        errors,
        vec!["media send failed for /tmp/report.pdf: upload rejected"]
    );
}

#[test]
fn unknown_send_failure_is_reported_as_unknown() {
    let mut dispatcher = RecordingDispatcher::success();
    dispatcher.outcome = SendResult {
        success: false,
        error: None,
        ambiguous_ack: false,
    };
    let files = vec![("/tmp/report.pdf".to_owned(), false)];
    let filtered: HashSet<String> = ["/tmp/report.pdf".to_owned()].into();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let errors = send_media_via_adapter(&dispatcher, &request, &mut job());
    assert_eq!(
        errors,
        vec!["media send failed for /tmp/report.pdf: unknown"]
    );
}

#[test]
fn dropped_unsafe_path_is_reported_and_never_dispatched() {
    let dispatcher = RecordingDispatcher::success();
    let files = vec![("/nonexistent/definitely-missing.pdf".to_owned(), false)];
    let filtered = HashSet::new();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let errors = send_media_via_adapter(&dispatcher, &request, &mut job());
    assert_eq!(
        errors,
        vec!["attachment dropped by media path policy: /nonexistent/definitely-missing.pdf"]
    );
    assert!(dispatcher.calls.borrow().is_empty());
}

#[test]
fn clean_delivery_returns_no_errors() {
    let dispatcher = RecordingDispatcher::success();
    let files = vec![("/tmp/report.pdf".to_owned(), false)];
    let filtered: HashSet<String> = ["/tmp/report.pdf".to_owned()].into();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let mut record = job();
    let errors = send_media_via_adapter(&dispatcher, &request, &mut record);
    assert!(errors.is_empty());
    assert!(!record.contains_key("_media_ack_lost"));
    let calls = dispatcher.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "send_document");
    assert_eq!(calls[0].path_key, "file_path");
    assert_eq!(calls[0].chat_id, "D01");
}

#[test]
fn ambiguous_ack_is_recorded_not_reported_as_an_error() {
    let mut dispatcher = RecordingDispatcher::success();
    dispatcher.outcome = SendResult {
        success: true,
        error: None,
        ambiguous_ack: true,
    };
    let files = vec![("/tmp/report.pdf".to_owned(), false)];
    let filtered: HashSet<String> = ["/tmp/report.pdf".to_owned()].into();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let mut record = job();
    let errors = send_media_via_adapter(&dispatcher, &request, &mut record);
    assert!(errors.is_empty(), "an ambiguous ack is not a failure");
    assert_eq!(record["_media_ack_lost"], json!(true));
}

#[test]
fn loop_unavailable_stops_after_the_first_attachment() {
    let mut dispatcher = RecordingDispatcher::success();
    dispatcher.available = false;
    let files = vec![
        ("/tmp/a.pdf".to_owned(), false),
        ("/tmp/b.pdf".to_owned(), false),
    ];
    let filtered: HashSet<String> = files.iter().map(|(path, _)| path.clone()).collect();
    let request = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: None,
        force_document: false,
        filtered_paths: &filtered,
    };
    let errors = send_media_via_adapter(&dispatcher, &request, &mut job());
    assert_eq!(
        errors,
        vec!["cannot send media /tmp/a.pdf: gateway loop unavailable"]
    );
    assert_eq!(dispatcher.calls.borrow().len(), 1);
}

#[test]
fn explicit_platform_overrides_the_dispatcher_platform() {
    let dispatcher = RecordingDispatcher::success();
    let files = vec![("/tmp/note.ogg".to_owned(), false)];
    let filtered: HashSet<String> = ["/tmp/note.ogg".to_owned()].into();
    let explicit = MediaSendRequest {
        chat_id: "D01",
        media_files: &files,
        metadata: None,
        platform: Some("telegram"),
        force_document: false,
        filtered_paths: &filtered,
    };
    let _ = send_media_via_adapter(&dispatcher, &explicit, &mut job());
    assert_eq!(dispatcher.calls.borrow()[0].method, "send_document");

    let inherited = MediaSendRequest {
        platform: None,
        ..explicit
    };
    let _ = send_media_via_adapter(&dispatcher, &inherited, &mut job());
    let calls = dispatcher.calls.borrow();
    assert_eq!(calls[1].method, "send_voice");
    assert!(!calls[1].is_voice);
}
