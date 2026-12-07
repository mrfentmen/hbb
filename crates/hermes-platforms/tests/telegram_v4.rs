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
