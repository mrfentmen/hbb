//! Upstream-derived tests for `telegram_status.py` @ `a6d60ed`: fresh send,
//! edit-in-place, edit-failure fallback, key isolation, and FIFO trim.
//! The Telegram adapter is real; only Bot API I/O is a scripted TCP double.

use hermes_platforms::platforms::telegram_status::{
    send_or_update_status, StatusBookkeeper, STATUS_MESSAGE_IDS_MAX,
};
use hermes_platforms::telegram::TelegramAdapter;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

type Requests = Vec<(String, Vec<u8>)>;
type Server = (String, JoinHandle<Requests>);

fn spawn_server(responses: Vec<(u16, String)>) -> Server {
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
                404 => "Not Found",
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

fn tg_ok(id: u64) -> (u16, String) {
    (
        200,
        serde_json::json!({
            "ok": true,
            "result": {"message_id": id, "chat": {"id": 1}},
        })
        .to_string(),
    )
}

fn tg_error(status: u16, description: &str) -> (u16, String) {
    (
        status,
        serde_json::json!({"ok": false, "description": description}).to_string(),
    )
}

#[test]
fn first_call_sends_and_caches_then_same_key_edits() {
    let (base, server) = spawn_server(vec![tg_ok(100), tg_ok(100)]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let state = StatusBookkeeper::default();

    let first = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "lifecycle",
        "starting",
        None,
    )
    .unwrap();
    assert_eq!(first.message_id, "100");
    assert_eq!(
        state.cached_message_id("chat-1", "lifecycle").as_deref(),
        Some("100")
    );

    let second = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "lifecycle",
        "ctx pressure",
        None,
    )
    .unwrap();
    assert_eq!(second.message_id, "100");

    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].0.starts_with("POST /bottok/sendMessage "));
    assert!(requests[1].0.starts_with("POST /bottok/editMessageText "));
    let body = String::from_utf8_lossy(&requests[1].1);
    assert!(body.contains("\"message_id\":100"));
    assert!(body.contains("\"text\":\"ctx pressure\""));
}

#[test]
fn adapter_method_uses_its_own_bookkeeper() {
    let (base, server) = spawn_server(vec![tg_ok(200), tg_ok(200)]);
    let adapter = TelegramAdapter::with_base_url("tok", base);

    assert_eq!(
        adapter
            .send_or_update_status("chat-1", "model-switch", "switched to opus", None)
            .unwrap()
            .message_id,
        "200"
    );
    assert_eq!(
        adapter
            .send_or_update_status("chat-1", "model-switch", "still opus", None)
            .unwrap()
            .message_id,
        "200"
    );

    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("POST /bottok/sendMessage "));
    assert!(requests[1].0.starts_with("POST /bottok/editMessageText "));
}

#[test]
fn distinct_status_keys_do_not_collide() {
    let (base, server) = spawn_server(vec![tg_ok(100), tg_ok(200)]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let state = StatusBookkeeper::default();

    let first = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "lifecycle",
        "ctx pressure",
        None,
    )
    .unwrap();
    let second = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "model-switch",
        "switched to opus",
        None,
    )
    .unwrap();
    assert_eq!(
        (first.message_id.as_str(), second.message_id.as_str()),
        ("100", "200")
    );
    assert_eq!(
        state.cached_message_id("chat-1", "lifecycle").as_deref(),
        Some("100")
    );
    assert_eq!(
        state.cached_message_id("chat-1", "model-switch").as_deref(),
        Some("200")
    );

    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .all(|(head, _)| head.starts_with("POST /bottok/sendMessage ")));
}

#[test]
fn failed_edit_evicts_stale_id_and_sends_fresh() {
    let (base, server) = spawn_server(vec![
        tg_ok(100),
        tg_error(404, "message to edit not found"),
        tg_ok(101),
        tg_ok(101),
    ]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let state = StatusBookkeeper::default();

    send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "turn",
        "first",
        None,
    )
    .unwrap();
    let recovered = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "turn",
        "recover",
        None,
    )
    .unwrap();
    assert_eq!(recovered.message_id, "101");
    assert_eq!(
        state.cached_message_id("chat-1", "turn").as_deref(),
        Some("101")
    );
    let after = send_or_update_status(
        &adapter,
        &state,
        "chat-1",
        "turn",
        "recovered",
        None,
    )
    .unwrap();
    assert_eq!(after.message_id, "101");

    let requests = server.join().unwrap();
    let methods: Vec<&str> = requests
        .iter()
        .map(|(head, _)| head.split_whitespace().nth(1).unwrap())
        .collect();
    assert_eq!(
        methods,
        [
            "/bottok/sendMessage",
            "/bottok/editMessageText",
            "/bottok/sendMessage",
            "/bottok/editMessageText",
        ]
    );
}

#[test]
fn fifo_half_trim_evicts_oldest_keys() {
    assert_eq!(STATUS_MESSAGE_IDS_MAX, 2000);
    let mut responses: Vec<(u16, String)> = (0..6).map(tg_ok).collect();
    responses.push(tg_ok(200));
    let (base, server) = spawn_server(responses);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let state = StatusBookkeeper::with_max_entries(4);

    for index in 0..6 {
        let key = format!("turn-{index}");
        let result = send_or_update_status(
            &adapter,
            &state,
            "-100123",
            &key,
            "starting",
            None,
        )
        .unwrap();
        assert_eq!(
            result.message_id,
            (100 + index).to_string()
        );
    }
    assert_eq!(
        state.cached_message_id("-100123", "turn-0"),
        None
    );
    assert_eq!(
        state.cached_message_id("-100123", "turn-1"),
        None
    );
    assert_eq!(
        state.cached_message_id("-100123", "turn-4").as_deref(),
        Some("104")
    );
    assert_eq!(
        state.cached_message_id("-100123", "turn-5").as_deref(),
        Some("105")
    );

    let fresh = send_or_update_status(
        &adapter,
        &state,
        "-100123",
        "turn-0",
        "again",
        None,
    )
    .unwrap();
    assert_eq!(fresh.message_id, "200");
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 7);
    assert!(requests
        .iter()
        .all(|(head, _)| head.starts_with("POST /bottok/sendMessage ")));
}
