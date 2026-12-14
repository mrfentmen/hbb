//! Parity oracles for `scripts/observability/otel_capture_collector.py` @
//! a6d60ed. Upstream has no unit tests; the observable contract is
//! `do_POST` (request metadata as sorted-key JSONL, `200` + `{}`) and
//! `main` (arg defaults, log init, listening line), exercised here plus the
//! `gateway_health_export_probe.py` assertion surface (`/v1/traces`,
//! `/v1/metrics`, `/v1/logs` rows present).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use hermes_tools::observability_otel_capture_collector::{
    append_record, bind, body_prefix_hex, build_record, expand_log_path, format_record_json,
    handle_connection, init_log_file, listening_message, serve_n, CollectorConfig,
    BODY_PREFIX_LEN, DEFAULT_HOST, DEFAULT_PORT, KNOWN_OTLP_PATHS, RESPONSE_BODY,
};

fn temp_log(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    (dir, dir.path().join(name))
}

fn serve_once_on(listener: TcpListener, log: std::path::PathBuf) -> std::thread::JoinHandle<bool> {
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        handle_connection(&mut stream, &log).expect("handle")
    })
}

fn post(path: &str, content_type: Option<&str>, body: &[u8]) -> Vec<u8> {
    let mut req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n",
        body.len()
    )
    .into_bytes();
    if let Some(ct) = content_type {
        req.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
    }
    req.extend_from_slice(b"Connection: close\r\n\r\n");
    req.extend_from_slice(body);
    req
}

fn round_trip(listener: TcpListener, log: std::path::PathBuf, request: Vec<u8>) -> (Vec<u8>, bool) {
    let port = listener.local_addr().expect("addr").port();
    let worker = serve_once_on(listener, log);
    let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    client.write_all(&request).expect("write");
    let mut response = Vec::new();
    client.read_to_end(&mut response).expect("read");
    let logged = worker.join().expect("join");
    (response, logged)
}

#[test]
fn arg_defaults_match_upstream() {
    assert_eq!(DEFAULT_HOST, "127.0.0.1");
    assert_eq!(DEFAULT_PORT, 4318);
    let config = CollectorConfig::with_defaults("/tmp/otel.jsonl");
    assert_eq!(config.host, "127.0.0.1");
    assert_eq!(config.port, 4318);
}

#[test]
fn listening_line_matches_upstream_format() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("capture.jsonl");
    let message = listening_message("127.0.0.1", 4318, &log);
    assert_eq!(
        message,
        format!(
            "OTLP capture collector listening on http://127.0.0.1:4318; log={}",
            log.display()
        )
    );
    assert_eq!(
        CollectorConfig::new("127.0.0.1", 4318, log.clone()).listening_message(),
        message
    );
}

#[test]
fn known_paths_cover_probe_assertions() {
    assert_eq!(KNOWN_OTLP_PATHS, ["/v1/traces", "/v1/metrics", "/v1/logs"]);
}

#[test]
fn body_prefix_is_first_24_bytes_hex() {
    assert_eq!(BODY_PREFIX_LEN, 24);
    assert_eq!(body_prefix_hex(b""), "");
    assert_eq!(body_prefix_hex(b"abc"), "616263");
    let body: Vec<u8> = (0u8..=255u8).collect();
    let hex = body_prefix_hex(&body);
    assert_eq!(hex.len(), 48);
    assert_eq!(&hex[..6], "000102");
    assert_eq!(hex, "000102030405060708090a0b0c0d0e0f1011121314151617");
    let long = vec![0xabu8; 100];
    assert_eq!(body_prefix_hex(&long), "ab".repeat(24));
}

#[test]
fn build_record_carries_length_and_prefix() {
    let body = b"hello otlp";
    let record = build_record("/v1/traces", Some("application/x-protobuf"), body);
    assert_eq!(record.path, "/v1/traces");
    assert_eq!(record.content_type.as_deref(), Some("application/x-protobuf"));
    assert_eq!(record.content_length, body.len());
    assert_eq!(record.body_prefix_hex, body_prefix_hex(body));
    assert!(record.ts > 0.0);
}

#[test]
fn record_json_uses_sorted_keys_and_null() {
    let record = build_record("/v1/logs", None, b"");
    let line = format_record_json(&record);
    let body_pos = line.find("\"body_prefix_hex\"").expect("body key");
    let len_pos = line.find("\"content_length\"").expect("len key");
    let type_pos = line.find("\"content_type\"").expect("type key");
    let path_pos = line.find("\"path\"").expect("path key");
    let ts_pos = line.find("\"ts\"").expect("ts key");
    assert!(body_pos < len_pos && len_pos < type_pos && type_pos < path_pos && path_pos < ts_pos);
    assert!(line.contains("\"content_type\":null"));
    assert!(line.contains("\"content_length\":0"));
    let parsed: serde_json::Value = serde_json::from_str(&line).expect("valid json");
    assert_eq!(parsed["path"], "/v1/logs");
    assert_eq!(parsed["content_type"], serde_json::Value::Null);
}

#[test]
fn init_log_creates_parents_and_truncates() {
    let dir = tempfile::tempdir().expect("tempdir");
    let raw = dir.path().join("nested/dir/capture.jsonl");
    std::fs::write(&raw, "stale\n").expect("seed");
    let path = init_log_file(raw.to_str().expect("utf8")).expect("init");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "");
    let missing = dir.path().join("fresh/sub/capture.jsonl");
    let created = init_log_file(missing.to_str().expect("utf8")).expect("create");
    assert!(created.is_absolute());
    assert_eq!(std::fs::read_to_string(&created).expect("read"), "");
}

#[test]
fn expand_log_path_keeps_absolute() {
    let dir = tempfile::tempdir().expect("tempdir");
    let abs = dir.path().join("capture.jsonl");
    let expanded = expand_log_path(abs.to_str().expect("utf8"));
    assert!(expanded.is_absolute());
}

#[test]
fn post_returns_200_and_logs_sorted_row() {
    let (_tmp, log) = temp_log("capture.jsonl");
    std::fs::write(&log, "").expect("seed");
    let listener = bind("127.0.0.1", 0).expect("bind");
    let body = b"\x0a\x0bprotobuf-bytes";
    let (response, logged) = round_trip(
        listener,
        log.clone(),
        post("/v1/traces", Some("application/x-protobuf"), body),
    );
    assert!(logged);
    let text = String::from_utf8_lossy(&response);
    assert!(text.starts_with("HTTP/1.1 200 OK"));
    assert!(text.ends_with(RESPONSE_BODY));
    let line = std::fs::read_to_string(&log).expect("read log");
    assert!(line.ends_with('\n'));
    let row: serde_json::Value = serde_json::from_str(line.trim()).expect("jsonl");
    assert_eq!(row["path"], "/v1/traces");
    assert_eq!(row["content_type"], "application/x-protobuf");
    assert_eq!(row["content_length"], body.len() as u64);
    assert_eq!(row["body_prefix_hex"], body_prefix_hex(body));
    assert!(row["ts"].as_f64().expect("ts") > 0.0);
}

#[test]
fn post_without_content_type_logs_null() {
    let (_tmp, log) = temp_log("capture.jsonl");
    std::fs::write(&log, "").expect("seed");
    let listener = bind("127.0.0.1", 0).expect("bind");
    let (response, logged) = round_trip(listener, log.clone(), post("/v1/metrics", None, b"hi"));
    assert!(logged);
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200 OK"));
    let row: serde_json::Value =
        serde_json::from_str(std::fs::read_to_string(&log).expect("read").trim()).expect("jsonl");
    assert_eq!(row["content_type"], serde_json::Value::Null);
    assert_eq!(row["content_length"], 2);
}

#[test]
fn get_returns_501_and_logs_nothing() {
    let (_tmp, log) = temp_log("capture.jsonl");
    std::fs::write(&log, "").expect("seed");
    let listener = bind("127.0.0.1", 0).expect("bind");
    let request = b"GET /v1/traces HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n".to_vec();
    let (response, logged) = round_trip(listener, log.clone(), request);
    assert!(!logged);
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 501"));
    assert_eq!(std::fs::read_to_string(&log).expect("read"), "");
}

#[test]
fn long_body_prefix_truncates_at_24_bytes() {
    let (_tmp, log) = temp_log("capture.jsonl");
    std::fs::write(&log, "").expect("seed");
    let listener = bind("127.0.0.1", 0).expect("bind");
    let body = vec![0xabu8; 100];
    let (response, logged) = round_trip(
        listener,
        log.clone(),
        post("/v1/logs", Some("application/x-protobuf"), &body),
    );
    assert!(logged);
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200 OK"));
    let row: serde_json::Value =
        serde_json::from_str(std::fs::read_to_string(&log).expect("read").trim()).expect("jsonl");
    assert_eq!(row["content_length"], 100);
    assert_eq!(row["body_prefix_hex"], serde_json::Value::from("ab".repeat(24)));
}

#[test]
fn serve_n_counts_only_posts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = init_log_file(dir.path().join("capture.jsonl").to_str().expect("utf8"))
        .expect("init");
    let listener = bind("127.0.0.1", 0).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let worker_log = log.clone();
    let worker = std::thread::spawn(move || serve_n(listener, &worker_log, 2).expect("serve"));
    for request in [
        post("/v1/traces", Some("application/x-protobuf"), b"a"),
        b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n".to_vec(),
    ] {
        let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        client.write_all(&request).expect("write");
        let mut response = Vec::new();
        client.read_to_end(&mut response).expect("read");
        assert!(!response.is_empty());
    }
    assert_eq!(worker.join().expect("join"), 1);
    let lines: Vec<_> = std::fs::read_to_string(&log)
        .expect("read")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 1);
    let row: serde_json::Value = serde_json::from_str(&lines[0]).expect("jsonl");
    assert_eq!(row["path"], "/v1/traces");
}

#[test]
fn append_record_writes_one_line_per_row() {
    let (_tmp, log) = temp_log("capture.jsonl");
    std::fs::write(&log, "").expect("seed");
    append_record(&log, &build_record("/v1/traces", None, b"a")).expect("append");
    append_record(&log, &build_record("/v1/logs", None, b"b")).expect("append");
    let text = std::fs::read_to_string(&log).expect("read");
    assert_eq!(text.lines().count(), 2);
}
