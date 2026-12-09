//! Behavior contract for `plugins/platforms/discord/adapter_voice_info.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_voice_command.py::TestVoiceChannelAwareness`: members exclude the
//! bot, the context string is prompt-ready, only recent packets count as speaking, and a
//! programmatic join's text-channel binding follows cold join, move, and source-only updates.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_platforms::discord_voice_info::{
    VoiceChannel, VoiceClient, VoiceInfoState, VoiceMember, VoiceReceiver,
};
use serde_json::json;

fn member(id: u64, display_name: &str) -> VoiceMember {
    VoiceMember {
        id,
        display_name: display_name.into(),
        is_bot: false,
    }
}

fn connected(name: &str, members: Vec<VoiceMember>) -> VoiceClient {
    VoiceClient {
        connected: true,
        channel: Some(VoiceChannel {
            name: name.into(),
            members,
        }),
    }
}

#[test]
fn voice_info_excludes_the_bot_and_counts_members() {
    let mut state = VoiceInfoState {
        bot_user_id: Some(99999),
        ..VoiceInfoState::default()
    };
    state.voice_clients.insert(
        111,
        connected(
            "general-voice",
            vec![
                VoiceMember {
                    id: 99999,
                    display_name: "HermesBot".into(),
                    is_bot: true,
                },
                member(1001, "Alice"),
                member(1002, "Bob"),
            ],
        ),
    );

    let info = state.get_voice_channel_info(111, 10.0).unwrap();
    assert_eq!(info.channel_name, "general-voice");
    assert_eq!(info.member_count, 2);
    assert_eq!(info.members[0].display_name, "Alice");
    assert_eq!(info.members[1].display_name, "Bob");
    assert!(info.members.iter().all(|row| !row.is_speaking));
}

#[test]
fn voice_context_is_prompt_ready() {
    let mut state = VoiceInfoState::default();
    state
        .voice_clients
        .insert(111, connected("chat-room", vec![member(1001, "Alice")]));

    assert_eq!(
        state.get_voice_channel_context(111, 10.0),
        "[Voice channel: #chat-room — 1 participant(s)]\n  - Alice"
    );
}

#[test]
fn only_recent_packets_mark_a_member_as_speaking() {
    let mut state = VoiceInfoState::default();
    state.voice_clients.insert(
        111,
        connected(
            "room",
            vec![
                member(1001, "Alice"),
                member(1002, "Bob"),
                member(1003, "Cara"),
            ],
        ),
    );
    let mut receiver = VoiceReceiver::default();
    receiver.last_packet_time.insert(1, 9.5);
    receiver.last_packet_time.insert(2, 7.0);
    receiver.last_packet_time.insert(3, 8.0);
    receiver.ssrc_to_user.insert(1, 1001);
    receiver.ssrc_to_user.insert(2, 1002);
    receiver.ssrc_to_user.insert(3, 1003);
    state.voice_receivers.insert(111, receiver);

    let info = state.get_voice_channel_info(111, 10.0).unwrap();
    assert_eq!(info.speaking_count, 1);
    assert!(info.members[0].is_speaking);
    assert!(!info.members[1].is_speaking);
    assert!(!info.members[2].is_speaking); // exactly 2.0 seconds is not inside the window
    assert!(state
        .get_voice_channel_context(111, 10.0)
        .contains("Alice (speaking)"));
}

#[test]
fn no_client_disconnected_client_or_no_channel_returns_no_info() {
    let mut state = VoiceInfoState::default();
    assert!(state.get_voice_channel_info(111, 10.0).is_none());
    assert_eq!(state.get_voice_channel_context(111, 10.0), "");

    state.voice_clients.insert(
        111,
        VoiceClient {
            connected: false,
            channel: Some(VoiceChannel {
                name: "room".into(),
                members: vec![member(1001, "Alice")],
            }),
        },
    );
    assert!(state.get_voice_channel_info(111, 10.0).is_none());

    state.voice_clients.insert(
        111,
        VoiceClient {
            connected: true,
            channel: None,
        },
    );
    assert!(state.get_voice_channel_info(111, 10.0).is_none());
    assert_eq!(state.get_voice_channel_context(111, 10.0), "");
}

#[test]
fn moving_to_another_text_channel_discards_speech_and_unbound_source() {
    let discards = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&discards);
    let mut state = VoiceInfoState::default();
    state.voice_text_channels.insert(7, 10);
    state.voice_sources.insert(7, json!({"channel": "old"}));

    state.bind_voice_text_channel(7, Some(20), None, |guild| sink.borrow_mut().push(guild));

    assert_eq!(*discards.borrow(), vec![7]);
    assert_eq!(state.voice_text_channels[&7], 20);
    assert!(!state.voice_sources.contains_key(&7));
}

#[test]
fn new_source_and_same_channel_keep_binding_without_extra_discard() {
    let discards = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&discards);
    let mut state = VoiceInfoState::default();
    state.voice_text_channels.insert(7, 10);
    state.voice_sources.insert(7, json!("old"));

    state.bind_voice_text_channel(7, Some(20), Some(json!("fresh")), |guild| {
        sink.borrow_mut().push(guild)
    });
    assert_eq!(*discards.borrow(), vec![7]);
    assert_eq!(state.voice_sources[&7], json!("fresh"));

    state.bind_voice_text_channel(7, Some(20), Some(json!("same")), |_| {
        panic!("same text channel must not discard pending input")
    });
    assert_eq!(state.voice_sources[&7], json!("same"));

    let other = Rc::new(RefCell::new(Vec::new()));
    let other_sink = Rc::clone(&other);
    state.bind_voice_text_channel(7, None, Some(json!("source-only")), |guild| {
        other_sink.borrow_mut().push(guild)
    });
    assert!(other.borrow().is_empty());
    assert_eq!(state.voice_text_channels[&7], 20);
    assert_eq!(state.voice_sources[&7], json!("source-only"));
}
