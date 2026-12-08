//! V4 Telegram integration tests: getMe auth, webhook shapes, multipart
//! send, bounded 429 retry, and typed error mapping. The HTTP fixture is a
//! scripted-response TCP listener; production code is not mocked.

use hermes_platforms::telegram::{parse_webhook_update, BotIdentity, RetryPolicy, TelegramAdapter};
use hermes_platforms::{
    MediaId, MediaKind, MediaUpload, MessageRef, OutboundMessage, PlatformAdapter, PlatformError,
    ReplyRef,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

type Requests = Vec<(String, Vec<u8>)>;
type Server = (String, JoinHandle<Requests>);

fn spawn_server(responses: Vec<(u16, &'static str)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let (head, body_bytes) = read_request(&mut stream);
            requests.push((head, body_bytes));
            let reason = match status {
                200 => "OK",
                403 => "Forbidden",
                429 => "Too Many Requests",
                500 => "Internal Server Error",
                _ => "Error",
            };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{addr}"), handle)
}

fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        head.push_str(&line);
    }
    let len = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).unwrap();
    (head, body)
}

fn text_message(text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: "42".into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

#[test]
fn get_me_authenticates_and_parses_identity() {
    let (base, server) = spawn_server(vec![(
        200,
        r#"{"ok":true,"result":{"id":7,"is_bot":true,"first_name":"Hbb","username":"hbb_bot"}}"#,
    )]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    assert_eq!(
        adapter.get_me().unwrap(),
        BotIdentity {
            id: 7,
            is_bot: true,
            first_name: "Hbb".into(),
            username: Some("hbb_bot".into()),
        }
    );
    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("GET /bottok/getMe "));
}

#[test]
fn parses_text_photo_and_reply_fixtures() {
    let text = parse_webhook_update(include_str!("fixtures/telegram_update_text_message.json"))
        .unwrap()
        .unwrap();
    assert_eq!(text.message_id, "101");
    assert_eq!(text.text, "ping");
    assert_eq!(text.from, "42");

    let photo = parse_webhook_update(include_str!("fixtures/telegram_update_photo_message.json"))
        .unwrap()
        .unwrap();
    assert_eq!(photo.text, "a caption");
    assert_eq!(photo.media.len(), 1);
    assert_eq!(photo.media[0].kind, MediaKind::Image);
    assert_eq!(photo.media[0].id, "f-large");

    let reply = parse_webhook_update(include_str!(
        "fixtures/telegram_update_reply_to_message.json"
    ))
    .unwrap()
    .unwrap();
    assert_eq!(
        reply
            .reply
            .as_ref()
            .unwrap()
            .reply_to
            .as_ref()
            .unwrap()
            .message_id,
        "101"
    );
}

#[test]
fn parses_channel_post_and_rejects_corrupt_webhook() {
    let post = parse_webhook_update(
        r#"{"update_id":9,"channel_post":{"message_id":9,"chat":{"id":-1},"text":"broadcast"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(post.chat, "-1");
    assert_eq!(post.text, "broadcast");
    assert!(matches!(
        parse_webhook_update("{"),
        Err(PlatformError::InvalidInput(_))
    ));
}

#[test]
fn send_photo_uses_multipart_and_returns_ref() {
    let (base, server) = spawn_server(vec![(
        200,
        r#"{"ok":true,"result":{"message_id":9,"chat":{"id":42}}}"#,
    )]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let msg = OutboundMessage {
        chat: "42".into(),
        text: "caption".into(),
        media: vec![MediaUpload {
            kind: MediaKind::Image,
            data: b"png".to_vec(),
            filename: "x.png".into(),
        }],
        reply: ReplyRef {
            reply_to: Some(MessageRef {
                platform: "telegram".into(),
                chat: "42".into(),
                message_id: "41".into(),
            }),
            thread: None,
        },
    };
    assert_eq!(adapter.send(&msg).unwrap().message_id, "9");

    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("POST /bottok/sendPhoto "));
    assert!(requests[0]
        .0
        .to_ascii_lowercase()
        .contains("multipart/form-data; boundary="));
    let body = String::from_utf8_lossy(&requests[0].1);
    assert!(body.contains("name=\"photo\"; filename=\"x.png\""));
    assert!(body.contains("name=\"caption\""));
    assert!(body.contains("name=\"reply_to_message_id\""));
    assert!(body.contains("41"));
}

#[test]
fn edit_and_delete_hit_bot_endpoints() {
    let (base, server) = spawn_server(vec![
        (
            200,
            r#"{"ok":true,"result":{"message_id":555,"chat":{"id":42}}}"#,
        ),
        (200, r#"{"ok":true,"result":true}"#),
    ]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let target = MessageRef {
        platform: "telegram".into(),
        chat: "42".into(),
        message_id: "555".into(),
    };
    assert_eq!(
        adapter
            .edit(&target, &text_message("edited"))
            .unwrap()
            .message_id,
        "555"
    );
    adapter.delete(&target).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("POST /bottok/editMessageText "));
    assert!(requests[1].0.starts_with("POST /bottok/deleteMessage "));
}

#[test]
fn download_media_uses_get_file_and_file_path() {
    let (base, server) = spawn_server(vec![
        (200, r#"{"ok":true,"result":{"file_path":"photos/x.jpg"}}"#),
        (200, "JPEG"),
    ]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let bytes = adapter.download_media(&MediaId("file-1".into())).unwrap();
    assert_eq!(bytes, b"JPEG");

    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("GET /bottok/getFile?"));
    assert!(requests[1].0.starts_with("GET /file/bottok/photos/x.jpg "));
}

#[test]
fn retries_one_429_with_bounded_policy() {
    let (base, server) = spawn_server(vec![
        (
            429,
            r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#,
        ),
        (
            200,
            r#"{"ok":true,"result":{"message_id":10,"chat":{"id":42}}}"#,
        ),
    ]);
    let adapter = TelegramAdapter::with_base_url("tok", base).with_retry_policy(RetryPolicy {
        max_attempts: 2,
        max_delay_secs: 0,
    });
    assert_eq!(adapter.send(&text_message("hi")).unwrap().message_id, "10");
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .all(|(head, _)| head.starts_with("POST /bottok/sendMessage ")));
}

#[test]
fn maps_forbidden_to_auth() {
    let (base, server) = spawn_server(vec![(403, r#"{"ok":false,"description":"Forbidden"}"#)]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    assert!(matches!(
        adapter.send(&text_message("hi")),
        Err(PlatformError::Auth(_))
    ));
    let _ = server.join();
}

// Parity oracles for plugins/platforms/telegram/telegram_dm_topic_send.py
// @ a6d60ed. Behaviors come from upstream
// tests/gateway/test_telegram_thread_fallback.py and test_delivery.py.
use hermes_platforms::telegram::telegram_dm_topic_send::{
    dead_topic_may_reroute, dead_topic_retry_kwargs, private_chat, topic_gone,
};
use serde_json::{json, Value};

fn dm_kw(key: &str, value: Value) -> (String, Value) {
    (key.to_string(), value)
}

#[test]
fn dm_only_positive_numeric_chat_ids_are_private() {
    for id in ["123", "  +456  ", "0123"] {
        assert!(private_chat(id), "{id}");
    }
    for id in ["-100123", "0", "123abc", "", "None"] {
        assert!(!private_chat(id), "{id}");
    }
}

#[test]
fn dm_topic_gone_markers_follow_chat_kind() {
    for error in [
        "Bad Request: Message thread not found",
        "TOPIC_DELETED",
        "topic not found",
        "direct_messages_topic_id is invalid",
    ] {
        assert!(topic_gone("123", error), "{error}");
    }
    assert!(topic_gone("-100123", "Message thread not found"));
    for error in [
        "TOPIC_DELETED",
        "topic not found",
        "direct_messages_topic_id is invalid",
        "Flood control exceeded",
        "Forbidden: bot was kicked",
    ] {
        assert!(!topic_gone("-100123", error), "{error}");
    }
}

#[test]
fn dm_named_topic_send_fails_closed_instead_of_rerouting() {
    assert!(dead_topic_may_reroute("123", None));

    let empty = json!({});
    assert!(dead_topic_may_reroute("123", Some(&empty)));

    let thread_only = json!({"thread_id": "20197"});
    assert!(dead_topic_may_reroute("123", Some(&thread_only)));

    let flag_off = json!({"telegram_dm_topic_created_for_send": false});
    assert!(dead_topic_may_reroute("123", Some(&flag_off)));

    let named = json!({"telegram_dm_topic_created_for_send": true});
    assert!(!dead_topic_may_reroute("123", Some(&named)));

    assert!(!dead_topic_may_reroute("-100123", None));
}

#[test]
fn dm_dead_private_topic_retry_drops_route_and_reply_anchor() {
    let kwargs = vec![
        dm_kw("chat_id", json!("123")),
        dm_kw("text", json!("the answer")),
        dm_kw("message_thread_id", json!(20197)),
        dm_kw("direct_messages_topic_id", json!("20197")),
        dm_kw("reply_to_message_id", json!(462)),
    ];

    assert_eq!(
        dead_topic_retry_kwargs(&kwargs),
        vec![
            dm_kw("chat_id", json!("123")),
            dm_kw("text", json!("the answer")),
        ]
    );
    assert_eq!(kwargs.len(), 5);
}

#[test]
fn dm_group_chat_retry_drops_only_the_dead_route() {
    let kwargs = vec![
        dm_kw("chat_id", json!("-100123")),
        dm_kw("reply_to_message_id", json!(462)),
        dm_kw("message_thread_id", json!(77)),
        dm_kw("text", json!("x")),
    ];

    assert_eq!(
        dead_topic_retry_kwargs(&kwargs),
        vec![
            dm_kw("chat_id", json!("-100123")),
            dm_kw("reply_to_message_id", json!(462)),
            dm_kw("text", json!("x")),
        ]
    );
}

#[test]
fn dm_missing_or_nonnumeric_chat_id_keeps_the_anchor() {
    let kwargs = vec![
        dm_kw("reply_to_message_id", json!(462)),
        dm_kw("direct_messages_topic_id", json!("55")),
    ];
    assert_eq!(
        dead_topic_retry_kwargs(&kwargs),
        vec![dm_kw("reply_to_message_id", json!(462))]
    );

    let numeric = vec![
        dm_kw("chat_id", json!(123)),
        dm_kw("reply_to_message_id", json!(462)),
        dm_kw("message_thread_id", json!(20197)),
    ];
    assert_eq!(
        dead_topic_retry_kwargs(&numeric),
        vec![dm_kw("chat_id", json!(123))]
    );
}

// Parity oracles for plugins/platforms/telegram/telegram_live_location.py @ a6d60ed
// (upstream tests/gateway/test_telegram_live_location.py). The GPS edits of one
// live share are one turn until the user moves or goes quiet for 900 seconds.
use hermes_platforms::telegram::telegram_live_location::{
    meters_between, LiveLocation, LiveLocationTracker, LiveRefreshMessage,
};

fn live_pin(
    chat_id: &str,
    message_id: &str,
    edit_date: Option<f64>,
    live: bool,
) -> (LiveRefreshMessage, LiveLocation) {
    (
        LiveRefreshMessage {
            chat_id: Some(chat_id.to_string()),
            chat_id_fallback: None,
            message_id: Some(message_id.to_string()),
            edit_date,
            date: Some(0.0),
        },
        LiveLocation {
            live_period: if live { Some(3600) } else { None },
        },
    )
}

fn would_start_turn(
    tracker: &mut LiveLocationTracker,
    message_id: &str,
    edit_date: Option<f64>,
    live: bool,
    lat: f64,
    lon: f64,
) -> bool {
    let (msg, location) = live_pin("111", message_id, edit_date, live);
    !tracker.is_redundant_live_refresh(&msg, &location, lat, lon)
}

#[test]
fn live_share_is_one_turn_until_the_user_moves() {
    let mut tracker = LiveLocationTracker::default();
    let mut turns = Vec::new();
    let mut deliver = |edit_date: Option<f64>, lat: f64, live: bool| {
        if would_start_turn(&mut tracker, "50", edit_date, live, lat, 13.40) {
            turns.push(lat);
        }
    };

    deliver(None, 52.52, true);
    for i in 1..=4 {
        deliver(Some(30.0 * f64::from(i)), 52.52 + 0.00001 * f64::from(i), true);
    }
    deliver(Some(150.0), 52.53, true); // ~1.1 km away: a new input
    deliver(Some(180.0), 52.53001, true); // jitter around the new spot
    deliver(Some(1081.0), 52.53001, true); // parked past the quiet window
    deliver(Some(1200.0), 52.53001, false); // the share stopped

    assert_eq!(turns, vec![52.52, 52.53, 52.53001]);
}

#[test]
fn static_pins_and_separate_live_shares_each_reach_the_agent() {
    let mut tracker = LiveLocationTracker::default();
    for (i, live) in [false, false, true, true].into_iter().enumerate() {
        let id = (i + 1).to_string();
        assert!(would_start_turn(&mut tracker, &id, None, live, 52.52, 13.40));
    }
}

#[test]
fn first_refresh_of_an_unseen_share_is_a_silent_reference() {
    let mut tracker = LiveLocationTracker::default();
    assert!(!would_start_turn(&mut tracker, "9", Some(100.0), true, 10.0, 20.0));
    assert!(!would_start_turn(&mut tracker, "9", Some(130.0), true, 10.0, 20.0));
    assert!(would_start_turn(&mut tracker, "9", Some(160.0), true, 11.0, 20.0));
}

#[test]
fn a_new_pin_without_edit_date_always_starts_a_turn() {
    let mut tracker = LiveLocationTracker::default();
    assert!(would_start_turn(&mut tracker, "50", None, true, 52.52, 13.40));
    assert!(would_start_turn(&mut tracker, "50", None, true, 52.52, 13.40));
    // With a reference now recorded, the first jittery edit of that pin is silent.
    assert!(!would_start_turn(&mut tracker, "50", Some(30.0), true, 52.52, 13.40));
}

#[test]
fn haversine_distance_separates_jitter_from_movement() {
    assert!(meters_between(52.52, 13.40, 52.52001, 13.40) < 75.0);
    let moved = meters_between(52.52, 13.40, 52.53, 13.40);
    assert!(moved > 1_000.0 && moved < 1_200.0, "{moved}");
}

#[test]
fn tracking_is_bounded_and_evicts_the_oldest_share() {
    let mut tracker = LiveLocationTracker::default();
    for i in 0..=256 {
        let id = i.to_string();
        assert!(would_start_turn(&mut tracker, &id, None, true, 52.52, 13.40));
    }
    // A still-tracked share sees the far-away edit as real movement.
    assert!(would_start_turn(&mut tracker, "255", Some(30.0), true, 60.0, 13.40));
    // The oldest share was evicted: its far-away edit is a first sighting (silent).
    assert!(!would_start_turn(&mut tracker, "0", Some(30.0), true, 60.0, 13.40));
}

#[test]
fn stopping_a_share_drops_its_reference() {
    let mut tracker = LiveLocationTracker::default();
    assert!(would_start_turn(&mut tracker, "50", None, true, 52.52, 13.40));
    assert!(!would_start_turn(&mut tracker, "50", Some(100.0), false, 52.52, 13.40));
    assert!(!would_start_turn(&mut tracker, "50", Some(130.0), true, 60.0, 13.40));
}
