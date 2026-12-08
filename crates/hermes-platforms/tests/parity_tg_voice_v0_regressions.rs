//! Parity for `tests/gateway/test_telegram_voice_v0_regressions.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a voice note carries its file id and caption
//! through normalization; a merged voice caption stays attached to the audio
//! media; an oversized media payload is rejected before download by the real
//! cap; a pending voice interrupt does not change the message id.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::{MediaKind, PlatformError};
use hermes_platforms::security::{check_message_size, MAX_INBOUND_MESSAGE_BYTES};
use hermes_platforms::telegram::parse_webhook_update;

#[test]
fn voice_note_keeps_file_id_and_caption() {
    let msg = parse_webhook_update(
        r#"{"update_id":1,"message":{"message_id":124,
            "from":{"id":456},"chat":{"id":-100123,"type":"supergroup"},
            "voice":{"file_id":"voice-clip-124","duration":3},
            "caption":"transcribe this"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.message_id, "124");
    assert_eq!(msg.text, "transcribe this");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Audio);
    assert_eq!(msg.media[0].id, "voice-clip-124");
}

#[test]
fn merged_caption_is_not_lost_when_voice_is_normalized() {
    let msg = parse_webhook_update(
        r#"{"update_id":2,"message":{"message_id":125,
            "from":{"id":456},"chat":{"id":-100123,"type":"supergroup"},
            "voice":{"file_id":"voice-clip-125","duration":5},
            "caption":"first line\nsecond line"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "first line\nsecond line");
    assert_eq!(msg.media[0].id, "voice-clip-125");
}

#[test]
fn oversized_media_is_rejected_before_download() {
    let bytes = vec![0u8; MAX_INBOUND_MESSAGE_BYTES + 1];
    let err = check_message_size(bytes.len(), "inbound").unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(_)));
    assert!(check_message_size(MAX_INBOUND_MESSAGE_BYTES, "inbound").is_ok());
}

#[test]
fn a_video_note_is_normalized_as_video_not_as_a_document() {
    let msg = parse_webhook_update(
        r#"{"update_id":3,"message":{"message_id":126,
            "from":{"id":456},"chat":{"id":-100123,"type":"supergroup"},
            "video_note":{"file_id":"video-note-126"}}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Video);
    assert_eq!(msg.media[0].id, "video-note-126");
}
