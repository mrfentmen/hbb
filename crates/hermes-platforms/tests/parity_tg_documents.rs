//! Parity for `tests/gateway/test_telegram_documents.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a document message keeps its `file_id` and
//! caption (`report.pdf`, `"Here's the report"`); video, animation and photo
//! map to the platform-neutral media kinds; a photo burst keeps the largest
//! file id; a 1024-character caption is within the real inbound cap.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::MediaKind;
use hermes_platforms::security::check_message_size;
use hermes_platforms::telegram::parse_webhook_update;

#[test]
fn document_message_keeps_file_id_and_caption() {
    let msg = parse_webhook_update(
        r#"{"update_id":1,"message":{"message_id":101,"from":{"id":12345},
            "chat":{"id":12345,"type":"private"},
            "document":{"file_id":"doc-report-pdf","file_name":"report.pdf"},
            "caption":"Here's the report"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.message_id, "101");
    assert_eq!(msg.chat, "12345");
    assert_eq!(msg.text, "Here's the report");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Document);
    assert_eq!(msg.media[0].id, "doc-report-pdf");
}

#[test]
fn video_and_animation_are_normalized_as_video() {
    for (wire, id) in [
        (r#""video":{"file_id":"video-mp4"}"#, "video-mp4"),
        (
            r#""animation":{"file_id":"animation-gif"}"#,
            "animation-gif",
        ),
    ] {
        let body = format!(
            r#"{{"update_id":2,"message":{{"message_id":102,"from":{{"id":12345}},
                "chat":{{"id":12345,"type":"private"}},{wire}}}}}"#
        );
        let msg = parse_webhook_update(&body).unwrap().unwrap();
        assert_eq!(msg.media.len(), 1, "{wire}");
        assert_eq!(msg.media[0].kind, MediaKind::Video, "{wire}");
        assert_eq!(msg.media[0].id, id);
    }
}

#[test]
fn photo_burst_keeps_the_largest_photo_file_id() {
    let msg = parse_webhook_update(
        r#"{"update_id":3,"message":{"message_id":103,"from":{"id":12345},
            "chat":{"id":12345,"type":"private"},
            "photo":[{"file_id":"burst-one.jpg","width":90,"height":90},
                     {"file_id":"burst-two.jpg","width":1280,"height":1280}],
            "caption":"two images"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "two images");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Image);
    assert_eq!(msg.media[0].id, "burst-two.jpg");
}

#[test]
fn upstream_1024_character_caption_is_accepted() {
    let caption = "x".repeat(1024);
    assert!(check_message_size(caption.len(), "inbound").is_ok());
    assert_eq!(caption.len(), 1024);
}
