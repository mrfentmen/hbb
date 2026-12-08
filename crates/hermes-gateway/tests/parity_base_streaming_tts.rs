//! Tier: unit — mirrors `tests/gateway/test_streaming_tts_consumer.py`
//! (`TestAdapterContractDefaults` and `TestGatewayIntegrationSeam`) plus the
//! pure-helper branches the oracle leaves unexercised: event fallback,
//! empty-session and empty-marker handling, and suppression misses.
//!
//! // PARITY: gateway/platforms/base_streaming_tts.py @ a6d60ed (whole module).

use std::collections::HashSet;

use hermes_gateway::base_streaming_tts::{
    streaming_tts_should_skip_whole_file, streaming_tts_turn_key, AudioFormat, StreamingTTSEvent,
    StreamingTTSHandle,
};

#[test]
fn audio_format_defaults_to_24k_mono_int16() {
    let format = AudioFormat::default();
    assert_eq!(format.sample_rate, 24_000);
    assert_eq!(format.channels, 1);
    assert_eq!(format.sample_width, 2);

    let custom = AudioFormat {
        sample_rate: 48_000,
        channels: 2,
        sample_width: 4,
    };
    assert_eq!(custom.sample_rate, 48_000);
    assert_eq!(custom.channels, 2);
    assert_eq!(custom.sample_width, 4);
}

#[test]
fn handle_defaults_are_consumer_bookkeeping_only() {
    let handle = StreamingTTSHandle::default();
    assert_eq!(handle.chat_id, "");
    assert_eq!(handle.audio_format, AudioFormat::default());
    assert!(!handle.audible);
    assert!(!handle.aborted);

    let handle = StreamingTTSHandle {
        chat_id: "chat1".to_string(),
        audio_format: AudioFormat {
            sample_rate: 48_000,
            ..AudioFormat::default()
        },
        audible: true,
        aborted: true,
    };
    assert_eq!(handle.chat_id, "chat1");
    assert_eq!(handle.audio_format.sample_rate, 48_000);
    assert!(handle.audible);
    assert!(handle.aborted);
}

#[test]
fn turn_key_needs_a_nonempty_session() {
    assert_eq!(streaming_tts_turn_key(None, Some("101"), None), None);
    assert_eq!(streaming_tts_turn_key(Some(""), Some("101"), None), None);
}

#[test]
fn turn_key_is_turn_scoped_and_formats_the_marker() {
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), Some("101"), None),
        Some("chat-1:101".to_string())
    );
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), Some("102"), None),
        Some("chat-1:102".to_string())
    );
    // Python renders the marker with str(); an empty string is still a marker.
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), Some(""), None),
        Some("chat-1:".to_string())
    );
    // Whitespace is not an empty session key upstream.
    assert_eq!(
        streaming_tts_turn_key(Some(" ch "), Some("7"), None),
        Some(" ch :7".to_string())
    );
}

#[test]
fn event_ids_backfill_the_marker_only_when_it_is_absent() {
    let event = StreamingTTSEvent {
        message_id: Some("m-1"),
        platform_update_id: Some("u-1"),
    };
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), None, Some(event)),
        Some("chat-1:m-1".to_string())
    );

    let event = StreamingTTSEvent {
        message_id: Some(""),
        platform_update_id: Some("u-1"),
    };
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), None, Some(event)),
        Some("chat-1:u-1".to_string())
    );

    let empty = StreamingTTSEvent {
        message_id: Some(""),
        platform_update_id: Some(""),
    };
    assert_eq!(streaming_tts_turn_key(Some("chat-1"), None, Some(empty)), None);
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), None, Some(StreamingTTSEvent::default())),
        None
    );
    assert_eq!(streaming_tts_turn_key(Some("chat-1"), None, None), None);

    // An explicit marker wins even when it is empty.
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), Some("101"), Some(event)),
        Some("chat-1:101".to_string())
    );
    assert_eq!(
        streaming_tts_turn_key(Some("chat-1"), Some(""), Some(event)),
        Some("chat-1:".to_string())
    );
}

#[test]
fn suppression_is_per_turn_and_uses_event_fallback() {
    let completed = HashSet::from(["chat-1:101".to_string()]);
    assert!(streaming_tts_should_skip_whole_file(
        &completed,
        Some("chat-1"),
        Some("101"),
        None
    ));
    assert!(!streaming_tts_should_skip_whole_file(
        &completed,
        Some("chat-1"),
        Some("102"),
        None
    ));
    assert!(!streaming_tts_should_skip_whole_file(
        &completed,
        Some("chat-2"),
        Some("101"),
        None
    ));
    assert!(!streaming_tts_should_skip_whole_file(
        &completed,
        None,
        Some("101"),
        None
    ));
    assert!(!streaming_tts_should_skip_whole_file(
        &HashSet::new(),
        Some("chat-1"),
        Some("101"),
        None
    ));

    let event = StreamingTTSEvent {
        message_id: Some("101"),
        platform_update_id: None,
    };
    assert!(streaming_tts_should_skip_whole_file(
        &completed,
        Some("chat-1"),
        None,
        Some(event)
    ));
}
