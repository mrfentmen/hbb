//! Parity tests for `plugins.platforms.telegram.telegram_topic_routing` @ `a6d60ed`.
//!
//! Upstream-derived assertions:
//! - `tests/gateway/test_telegram_new_topic_opener.py`: a thread-less opener adopts the created
//!   topic by send time, not by message-id adjacency or handler time; a threaded message ends the
//!   follow; other senders/chats and late or pre-creation edits do not adopt it.
//! - `tests/plugins/test_telegram_update_admission.py`: an adopted opener keeps its admission
//!   decision even after a threaded follow-up ends the follow.
//! - `tests/gateway/test_dm_topics_config_targets.py`: configured channels and saved thread ids.
//!
//! Checks deferred to CI (agent execution disabled per RULES §0.1).

use std::collections::HashSet;

use hermes_platforms::telegram_topic_routing::{
    configured_channels, continues_lobby_split, merge_saved_dm_topic_ids, CreatorKey, LobbySplit,
    RootDmGate, TopicGate, TopicMessage, TopicRouting, NEW_TOPIC_FOLLOW_SECONDS,
    NEW_TOPIC_OPENER_MAX_PENDING, NEW_TOPIC_RECORD_TTL_SECONDS,
};
use serde_json::json;

const CHAT: &str = "111";
const USER: i64 = 42;
const NEW_TOPIC: i64 = 600;
const NOW: f64 = 1000.0;

fn msg(
    message_id: i64,
    sent: f64,
    thread_id: Option<i64>,
    created: bool,
) -> TopicMessage {
    TopicMessage {
        message_id: Some(message_id),
        chat_id: CHAT.into(),
        chat_type: "private".into(),
        from_user_id: Some(USER),
        from_is_bot: false,
        sent_at: Some(sent),
        thread_id,
        forum_topic_created: created,
    }
}

#[test]
fn thread_less_messages_after_creation_land_in_the_new_topic() {
    let mut router = TopicRouting::default();
    router.handle_forum_topic_created(&msg(9379, 0.0, Some(NEW_TOPIC), true), true, NOW);

    // Not creation+1: private-chat ids come from one sequence shared by every chat.
    assert_eq!(
        router.admit_topic_follow(&msg(9382, 0.2, None, false), true, NOW),
        Some(NEW_TOPIC.to_string())
    );
    // Sent 0.5 s later, handled 30 s later: the window follows Telegram's date stamp.
    assert_eq!(
        router.admit_topic_follow(&msg(9383, 0.7, None, false), true, NOW + 30.0),
        Some(NEW_TOPIC.to_string())
    );
    // A client-stamped thread ends the follow and keeps its own topic.
    assert_eq!(
        TopicRouting::adopt_created_topic_thread(
            "dm",
            Some(NEW_TOPIC.to_string()),
            router.admit_topic_follow(&msg(9384, 1.0, Some(NEW_TOPIC), false), true, NOW + 30.0),
        ),
        Some(NEW_TOPIC.to_string())
    );
    assert_eq!(
        TopicRouting::adopt_created_topic_thread(
            "dm",
            None,
            router.admit_topic_follow(&msg(9385, 1.2, None, false), true, NOW + 30.0),
        ),
        None
    );
    // The user-chosen name is not cached: session-title auto-rename stays free.
    assert!(router
        .take_logs()
        .iter()
        .all(|line| !line.contains("New topic")));
}

#[test]
fn creation_is_not_adopted_late_or_by_others() {
    let mut router = TopicRouting::default();
    router.handle_forum_topic_created(&msg(10, 0.0, Some(NEW_TOPIC), true), true, NOW);

    let other_sender = TopicMessage {
        from_user_id: Some(7),
        ..msg(11, 0.1, None, false)
    };
    assert_eq!(router.admit_topic_follow(&other_sender, false, NOW), None);
    let other_chat = TopicMessage {
        chat_id: "222".into(),
        ..msg(12, 0.1, None, false)
    };
    assert_eq!(router.admit_topic_follow(&other_chat, true, NOW), None);
    // An edit of a lobby message sent before the creation stays where that message lived.
    assert_eq!(
        router.admit_topic_follow(&msg(5, -60.0, None, false), true, NOW),
        None
    );
    assert_eq!(
        router.admit_topic_follow(
            &msg(13, NEW_TOPIC_FOLLOW_SECONDS + 1.0, None, false),
            true,
            NOW
        ),
        None
    );

    // An unauthorized creation is not recorded at all.
    let unauthorized = TopicMessage {
        from_user_id: Some(7),
        ..msg(20, 0.0, Some(NEW_TOPIC), true)
    };
    router.handle_forum_topic_created(&unauthorized, false, NOW);
    assert_eq!(router.admit_topic_follow(&other_sender, true, NOW), None);
}

#[test]
fn admission_decision_is_reused_after_a_threaded_follow_up() {
    let mut router = TopicRouting::default();
    router.handle_forum_topic_created(&msg(600, 0.0, Some(NEW_TOPIC), true), true, NOW);
    // The opener is admitted before its slow handler runs.
    let opener = msg(601, 0.1, None, false);
    assert_eq!(
        router.admit_topic_follow(&opener, true, NOW),
        Some(NEW_TOPIC.to_string())
    );
    // A threaded message ends the follow for later messages.
    assert_eq!(
        router.admit_topic_follow(&msg(602, 0.2, Some(NEW_TOPIC), false), true, NOW),
        None
    );
    // The opener's handler still sees the admission-time decision.
    assert_eq!(
        TopicRouting::adopt_created_topic_thread("dm", None, router.admit_topic_follow(&opener, true, NOW)),
        Some(NEW_TOPIC.to_string())
    );
}

#[test]
fn each_adopted_chunk_extends_the_send_time_window() {
    let mut router = TopicRouting::default();
    router.handle_forum_topic_created(&msg(10, 0.0, Some(NEW_TOPIC), true), true, NOW);
    assert_eq!(
        router.admit_topic_follow(&msg(11, 4.9, None, false), true, NOW + 5.0),
        Some(NEW_TOPIC.to_string())
    );
    assert_eq!(
        router.admit_topic_follow(&msg(12, 9.8, None, false), true, NOW + 10.0),
        Some(NEW_TOPIC.to_string())
    );
    assert_eq!(
        router.admit_topic_follow(&msg(13, 15.0, None, false), true, NOW + 16.0),
        None
    );
}

#[test]
fn pending_records_evict_by_local_ttl_and_cap() {
    let mut ttl = TopicRouting::default();
    ttl.handle_forum_topic_created(&msg(10, 0.0, Some(NEW_TOPIC), true), true, 0.0);
    assert_eq!(
        ttl.admit_topic_follow(&msg(11, 0.1, None, false), true, NEW_TOPIC_RECORD_TTL_SECONDS + 1.0),
        None
    );

    let mut capped = TopicRouting::default();
    for index in 0..NEW_TOPIC_OPENER_MAX_PENDING + 1 {
        let creation = TopicMessage {
            message_id: Some(10_000 + index as i64),
            from_user_id: Some(1_000 + index as i64),
            sent_at: Some(index as f64),
            thread_id: Some(index as i64),
            ..msg(0, 0.0, None, true)
        };
        capped.handle_forum_topic_created(&creation, true, index as f64);
    }
    let oldest = TopicMessage {
        message_id: Some(50_000),
        from_user_id: Some(1_000),
        sent_at: Some(0.1),
        ..msg(0, 0.0, None, false)
    };
    assert_eq!(capped.admit_topic_follow(&oldest, true, 256.0), None);
    let newest = TopicMessage {
        message_id: Some(50_001),
        from_user_id: Some(1_000 + NEW_TOPIC_OPENER_MAX_PENDING as i64),
        sent_at: Some(256.1),
        ..msg(0, 0.0, None, false)
    };
    assert_eq!(
        capped.admit_topic_follow(&newest, true, 256.0),
        Some(NEW_TOPIC_OPENER_MAX_PENDING.to_string())
    );
}

#[test]
fn allowed_topics_and_ignored_threads_gates() {
    let mut router = TopicRouting::default();
    let allowed: HashSet<String> = ["1", "600"].iter().map(|id| id.to_string()).collect();
    let ignored: HashSet<i64> = [7].into_iter().collect();

    assert_eq!(
        router.topic_gates_pass(CHAT, None, &allowed, &ignored, true),
        TopicGate::Undecided
    );
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("600"), &allowed, &ignored, true),
        TopicGate::Undecided
    );
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("7"), &allowed, &ignored, true),
        TopicGate::Blocked
    );
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("abc"), &allowed, &ignored, false),
        TopicGate::Blocked
    );
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("999"), &allowed, &ignored, true),
        TopicGate::Blocked
    );
    // With no allowed_topics gate, a non-numeric thread is dropped unless warned about.
    let none_allowed: HashSet<String> = HashSet::new();
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("abc"), &none_allowed, &ignored, false),
        TopicGate::Blocked
    );
    assert_eq!(
        router.topic_gates_pass(CHAT, Some("abc"), &none_allowed, &ignored, true),
        TopicGate::Undecided
    );

    let logs = router.take_logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.contains("Ignoring messages in chat"))
            .count(),
        1
    );
    assert!(logs.iter().any(|line| line.contains("non-numeric")));
    assert!(router.take_logs().is_empty());
}

#[test]
fn ignore_root_dm_keeps_a_thread_less_new_topic_opener() {
    let mut router = TopicRouting::default();
    router.handle_forum_topic_created(&msg(10, 0.0, Some(NEW_TOPIC), true), true, NOW);
    let gate = RootDmGate {
        ignore_root_dm: true,
        dm_topic_chat_ids: [CHAT.to_string()].into_iter().collect(),
        ..RootDmGate::default()
    };

    assert!(!router.is_ignored_root_dm(&msg(11, 0.2, None, false), &gate, true, NOW));
    assert!(router.is_ignored_root_dm(
        &msg(12, NEW_TOPIC_FOLLOW_SECONDS + 5.0, None, false),
        &gate,
        true,
        NOW
    ));
    let command = RootDmGate {
        is_command: true,
        ..gate.clone()
    };
    assert!(!router.is_ignored_root_dm(&msg(13, 20.0, None, false), &command, true, NOW));
}

#[test]
fn split_command_continuation_is_not_root_chatter() {
    let lobby = CreatorKey {
        chat_id: CHAT.into(),
        creator: USER.to_string(),
    };
    let pending = [LobbySplit {
        owner: Some(lobby.clone()),
        last_chunk_len: 4000,
    }];
    assert!(continues_lobby_split(true, &pending, Some(&lobby)));
    assert!(!continues_lobby_split(false, &pending, Some(&lobby)));
    assert!(!continues_lobby_split(
        true,
        &[LobbySplit {
            last_chunk_len: 3999,
            ..pending[0].clone()
        }],
        Some(&lobby)
    ));
}

#[test]
fn configured_channels_qualify_duplicate_names_and_keep_unnamed_group_topics() {
    let dm = json!([
        {"chat_id": 591994976, "topics": [
            {"name": "General", "thread_id": 306210},
            {"name": "Reports", "thread_id": 306214},
            {"name": "Draft"}]},
        {"chat_id": 777, "topics": [{"name": "Reports", "thread_id": 9}]}
    ]);
    let group = json!({"-1001": {"topics": [{"name": "Ops", "thread_id": 5}]}});
    let channels: Vec<_> = configured_channels(&dm, &group)
        .into_iter()
        .map(|entry| (entry.id, entry.name, entry.kind))
        .collect();
    let expected: Vec<(String, String, String)> = vec![
        ("591994976:306210".into(), "General".into(), "dm".into()),
        (
            "591994976:306214".into(),
            "591994976 / Reports".into(),
            "dm".into(),
        ),
        ("777:9".into(), "777 / Reports".into(), "dm".into()),
        ("-1001:5".into(), "Ops".into(), "group".into()),
    ];
    assert_eq!(channels, expected);

    let hashed = json!([
        {"chat_id": 111, "topics": [{"name": "Reports", "thread_id": 1}]},
        {"chat_id": 222, "topics": [{"name": "#Reports", "thread_id": 2}]}
    ]);
    let names: Vec<_> = configured_channels(&hashed, &json!([]))
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["111 / Reports", "222 / #Reports"]);

    let unnamed = configured_channels(
        &json!([]),
        &json!([{"chat_id": -1001, "topics": [{"thread_id": 5, "skill": "arxiv"}]}]),
    );
    assert_eq!(unnamed[0].id, "-1001:5");
    assert_eq!(unnamed[0].name, "-1001 / topic 5");
    assert_eq!(unnamed[0].kind, "group");
}

#[test]
fn saved_thread_ids_merge_into_the_boot_snapshot() {
    let mut dm = json!([{"chat_id": 222, "topics": [
        {"name": "WEBSITE", "thread_id": 100},
        {"name": "OTHER"}
    ]}]);
    let saved = json!([{"chat_id": "222", "topics": [
        {"name": "WEBSITE", "thread_id": 200},
        {"name": "OTHER", "thread_id": 9}
    ]}]);
    merge_saved_dm_topic_ids(&mut dm, &saved);
    assert_eq!(dm[0]["topics"][0]["thread_id"], json!(200));
    assert_eq!(dm[0]["topics"][1]["thread_id"], json!(9));
    assert_eq!(dm[0]["chat_id"], json!(222));
}
