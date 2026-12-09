//! Parity oracles for ElevenLabs voice search, mirroring upstream
//! tests/tools/test_tts_voice_selection.py::test_find_voices_pages_both_sources
//! (HTTP cases) plus unit coverage of the row/param/page helpers @ a6d60ed.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_tts_elevenlabs_voices
//!
//! Upstream patches `tools.tts_elevenlabs_voices.httpx.get`; the Rust port
//! reads `base_url` from the `elevenlabs` config section (as upstream does),
//! so the tests point it at a std-only loopback double that records the
//! request line and headers and replays a canned response. No egress, no new
//! dependencies.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};

use hermes_tools::tts_elevenlabs_voices::{
    clip_description, find_voices_schema, next_page, request_params, search_voices, voice_row,
};

// ---------------------------------------------------------------------------
// std-only loopback double
// ---------------------------------------------------------------------------

struct Recorded {
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
}

fn percent_decode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = &raw[i + 1..i + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte as char);
                    i += 3;
                    continue;
                }
                out.push('%');
                i += 1;
            }
            b'+' => {
                out.push(' ');
                i += 1;
            }
            b => {
                out.push(b as char);
                i += 1;
            }
        }
    }
    out
}

/// Serve exactly one connection with a canned response; return the base URL
/// plus the recorded request.
fn serve_once(status: u16, reason: &str, body: &str) -> (String, mpsc::Receiver<Recorded>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("port").port();
    let (tx, rx) = mpsc::channel();
    let body = body.to_string();
    let reason = reason.to_string();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > 65536 {
                        break;
                    }
                    if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let text = String::from_utf8_lossy(&raw).into_owned();
        let mut lines = text.split("\r\n");
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let target = parts.nth(1).unwrap_or("").to_string();
        let mut headers = HashMap::new();
        for line in lines {
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(
                    name.trim().to_lowercase(),
                    value.trim().to_string(),
                );
            }
        }
        let (path, query_raw) = match target.split_once('?') {
            Some((p, q)) => (p.to_string(), q.to_string()),
            None => (target.clone(), String::new()),
        };
        let mut query = HashMap::new();
        for pair in query_raw.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            query.insert(percent_decode(k), percent_decode(v));
        }
        let _ = tx.send(Recorded {
            path,
            query,
            headers,
        });
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://127.0.0.1:{port}"), rx)
}

fn el_config(base_url: &str) -> Value {
    json!({
        "provider": "elevenlabs",
        "elevenlabs": {
            "voice_id": "configuredVoice001",
            "base_url": base_url,
        },
    })
}

fn error_of(output: &str) -> Value {
    serde_json::from_str(output).expect("error is json")
}

fn library_body() -> String {
    let description = "x".repeat(400);
    json!({
        "voices": [{
            "voice_id": "lib1", "name": "Gruff", "gender": "male", "age": "old",
            "accent": "scottish", "descriptive": "gruff", "use_case": "characters_animation",
            "category": "professional", "rate": 2, "description": description,
        }],
        "has_more": true, "total_count": 812,
    })
    .to_string()
}

// ---------------------------------------------------------------------------
// HTTP cases (upstream parametrize rows)
// ---------------------------------------------------------------------------

#[test]
fn library_page_params_and_row_shape() {
    let (base, recorded) = serve_once(200, "OK", &library_body());
    let find = json!({
        "query": "gravelly old", "gender": "Male",
        "use_case": "characters_animation", "page": "3", "page_size": 500,
    });
    let result: Value =
        serde_json::from_str(&search_voices(&find, &el_config(&base), "el-test-key"))
            .expect("result is json");
    let request = recorded.recv_timeout(Duration::from_secs(5)).expect("request");

    assert_eq!(request.path, "/v1/shared-voices");
    assert_eq!(request.query.get("search").map(String::as_str), Some("gravelly old"));
    assert_eq!(request.query.get("gender").map(String::as_str), Some("male"));
    assert_eq!(
        request.query.get("use_cases").map(String::as_str),
        Some("characters_animation")
    );
    assert_eq!(
        request.query.get("sort").map(String::as_str),
        Some("usage_character_count_1y")
    );
    assert_eq!(request.query.get("page").map(String::as_str), Some("3"));
    assert_eq!(request.query.get("page_size").map(String::as_str), Some("100"));
    assert!(!request.query.contains_key("include_total_count"));
    assert!(!request.query.contains_key("next_page_token"));
    assert_eq!(
        request.headers.get("xi-api-key").map(String::as_str),
        Some("el-test-key")
    );
    assert_eq!(
        request.headers.get("accept").map(String::as_str),
        Some("application/json")
    );

    assert_eq!(result["success"], true);
    assert_eq!(result["source"], "library");
    assert_eq!(result["count"], 1);
    assert_eq!(result["next_page"], "4");
    assert_eq!(result["total"], 812);
    assert_eq!(result["configured_voice_id"], "configuredVoice001");
    let row = &result["voices"][0];
    assert_eq!(row["voice_id"], "lib1");
    assert_eq!(row["gender"], "male");
    assert_eq!(row["age"], "old");
    assert_eq!(row["accent"], "scottish");
    assert_eq!(row["descriptive"], "gruff");
    assert_eq!(row["use_case"], "characters_animation");
    assert_eq!(row["category"], "professional");
    assert_eq!(row["credit_rate"], 2);
    let description = row["description"].as_str().expect("description");
    assert_eq!(description.chars().count(), 240);
    assert!(description.ends_with('…'));
}

#[test]
fn account_page_uses_cursor_token() {
    let voice = json!({
        "voice_id": "acct1", "name": "Bram", "category": "premade",
        "labels": {"gender": "male", "age": "old", "accent": "scottish", "use case": "characters"},
        "preview_url": "https://example.test/bram.mp3",
    });
    let (base, recorded) = serve_once(
        200,
        "OK",
        &json!({"voices": [voice], "has_more": true, "next_page_token": "tok-2"}).to_string(),
    );
    let find = json!({"query": "orc", "source": "account", "page": "tok-1"});
    let result: Value =
        serde_json::from_str(&search_voices(&find, &el_config(&base), "el-test-key"))
            .expect("result is json");
    let request = recorded.recv_timeout(Duration::from_secs(5)).expect("request");

    assert_eq!(request.path, "/v2/voices");
    assert_eq!(request.query.get("search").map(String::as_str), Some("orc"));
    assert_eq!(
        request.query.get("next_page_token").map(String::as_str),
        Some("tok-1")
    );
    assert_eq!(
        request.query.get("include_total_count").map(String::as_str),
        Some("false")
    );
    assert_eq!(request.query.get("page_size").map(String::as_str), Some("20"));
    assert!(!request.query.contains_key("sort"));
    assert!(!request.query.contains_key("page"));

    assert_eq!(result["success"], true);
    assert_eq!(result["source"], "account");
    assert_eq!(result["next_page"], "tok-2");
    assert_eq!(result["configured_voice_id"], "configuredVoice001");
    assert!(result.get("total").is_none());
    let row = &result["voices"][0];
    assert_eq!(row["gender"], "male");
    assert_eq!(row["age"], "old");
    assert_eq!(row["accent"], "scottish");
    assert_eq!(row["use_case"], "characters");
    assert_eq!(row["preview_url"], "https://example.test/bram.mp3");
}

#[test]
fn empty_find_browses_library_defaults() {
    let (base, recorded) = serve_once(
        200,
        "OK",
        &json!({"voices": [{"voice_id": "lib2", "name": "Bram", "gender": "male", "accent": "scottish"}],
                "has_more": false})
        .to_string(),
    );
    let result: Value =
        serde_json::from_str(&search_voices(&json!({}), &el_config(&base), "el-test-key"))
            .expect("result is json");
    let request = recorded.recv_timeout(Duration::from_secs(5)).expect("request");

    assert_eq!(request.path, "/v1/shared-voices");
    assert_eq!(
        request.query.get("sort").map(String::as_str),
        Some("usage_character_count_1y")
    );
    assert_eq!(request.query.get("page").map(String::as_str), Some("0"));
    assert_eq!(request.query.get("page_size").map(String::as_str), Some("20"));
    assert!(!request.query.contains_key("search"));

    assert_eq!(result["success"], true);
    assert_eq!(result["next_page"], Value::Null);
    assert_eq!(result["count"], 1);
    assert!(result.get("total").is_none());
}

#[test]
fn bad_source_rejected_without_http() {
    // The port is closed on purpose: a source error must come back before any
    // connection is attempted, so the failure can only be the validation text.
    let closed = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = closed.local_addr().expect("port").port();
    drop(closed);
    let config = json!({
        "provider": "elevenlabs",
        "elevenlabs": {"base_url": format!("http://127.0.0.1:{port}")},
    });
    let out = search_voices(&json!({"source": "vault"}), &config, "el-test-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    assert_eq!(
        error["error"],
        "find_voices.source must be one of library, account"
    );
}

#[test]
fn library_cursor_token_rejected_before_http() {
    let (base, recorded) = serve_once(200, "OK", r#"{"voices": [], "has_more": false}"#);
    let out = search_voices(&json!({"page": "tok-2"}), &el_config(&base), "el-test-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    assert!(
        error["error"]
            .as_str()
            .unwrap_or("")
            .contains("Invalid library page 'tok-2'"),
        "unexpected error: {error}"
    );
    assert!(
        recorded.recv_timeout(Duration::from_millis(300)).is_err(),
        "no HTTP request may be sent for a bad library page"
    );
}

#[test]
fn bad_sort_rejected() {
    let (base, _recorded) = serve_once(200, "OK", r#"{"voices": [], "has_more": false}"#);
    let out = search_voices(&json!({"sort": "Bogus"}), &el_config(&base), "el-test-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    assert_eq!(
        error["error"],
        "find_voices.sort must be one of usage_character_count_1y, trending, cloned_by_count, created_date"
    );
}

#[test]
fn unparseable_page_size_falls_back_to_default() {
    let (base, recorded) = serve_once(200, "OK", r#"{"voices": [], "has_more": false}"#);
    let result: Value = serde_json::from_str(&search_voices(
        &json!({"page_size": "lots"}),
        &el_config(&base),
        "el-test-key",
    ))
    .expect("result is json");
    assert_eq!(result["success"], true);
    let request = recorded.recv_timeout(Duration::from_secs(5)).expect("request");
    assert_eq!(request.query.get("page_size").map(String::as_str), Some("20"));
}

#[test]
fn trailing_slash_base_url_still_routes() {
    let (base, recorded) = serve_once(200, "OK", r#"{"voices": [], "has_more": false}"#);
    let mut config = el_config(&base);
    config["elevenlabs"]["base_url"] = json!(format!("{base}/"));
    let result: Value = serde_json::from_str(&search_voices(&json!({}), &config, "k"))
        .expect("result is json");
    assert_eq!(result["success"], true);
    let request = recorded.recv_timeout(Duration::from_secs(5)).expect("request");
    assert_eq!(request.path, "/v1/shared-voices");
}

#[test]
fn http_error_reports_status_and_snippet() {
    let (base, _recorded) = serve_once(401, "Unauthorized", "unauthorized-key-scope");
    let out = search_voices(&json!({}), &el_config(&base), "bad-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    let text = error["error"].as_str().unwrap_or("");
    assert!(text.contains("HTTP 401"), "unexpected error: {text}");
    assert!(text.contains("unauthorized-key-scope"), "unexpected error: {text}");
}

#[test]
fn non_json_body_rejected() {
    let (base, _recorded) = serve_once(200, "OK", "not json{{{");
    let out = search_voices(&json!({}), &el_config(&base), "el-test-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    assert_eq!(error["error"], "ElevenLabs voice search returned a non-JSON body");
}

#[test]
fn transport_failure_reports_search_prefix() {
    let closed = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = closed.local_addr().expect("port").port();
    drop(closed);
    let config = json!({
        "provider": "elevenlabs",
        "elevenlabs": {"base_url": format!("http://127.0.0.1:{port}")},
    });
    let out = search_voices(&json!({}), &config, "el-test-key");
    let error = error_of(&out);
    assert_eq!(error["success"], false);
    assert!(
        error["error"]
            .as_str()
            .unwrap_or("")
            .starts_with("ElevenLabs voice search failed:"),
        "unexpected error: {error}"
    );
}

// ---------------------------------------------------------------------------
// Unit cases (helpers)
// ---------------------------------------------------------------------------

#[test]
fn clip_collapses_whitespace_and_caps_at_240() {
    assert_eq!(
        clip_description(&json!("  gravelly   old\n voice  ")),
        "gravelly old voice"
    );
    assert_eq!(clip_description(&json!(null)), "");
    let long = "y".repeat(400);
    let clipped = clip_description(&json!(long));
    assert_eq!(clipped.chars().count(), 240);
    assert!(clipped.ends_with('…'));
    let exact = "z".repeat(240);
    assert_eq!(clip_description(&json!(exact)), exact);
}

#[test]
fn voice_row_prefers_top_level_then_spaced_label() {
    let voice = json!({
        "voice_id": "v1", "name": "N",
        "gender": "female",
        "labels": {"gender": "male", "use case": "narration", "age": ""},
        "rate": 1,
        "description": "",
    });
    let row = voice_row(voice.as_object().expect("object"));
    assert_eq!(row.get("gender").cloned().unwrap_or(Value::Null), json!("female"));
    assert_eq!(row.get("use_case").cloned().unwrap_or(Value::Null), json!("narration"));
    assert!(!row.contains_key("age"));
    assert!(!row.contains_key("credit_rate"));
    assert!(!row.contains_key("description"));

    let rated = json!({"voice_id": "v2", "name": "M", "rate": 1.5});
    let row = voice_row(rated.as_object().expect("object"));
    assert_eq!(row.get("credit_rate").cloned().unwrap_or(Value::Null), json!(1.5));
}

#[test]
fn request_params_account_ignores_library_only_keys() {
    let filters = vec![("gender".to_string(), "male".to_string())];
    let (path, params) = request_params(
        "account", "orc", &filters, "characters_animation", "trending", "tok-9", 20,
    )
    .expect("account params");
    assert_eq!(path, "/v2/voices");
    let map: HashMap<_, _> = params.into_iter().collect();
    assert_eq!(map.get("search").map(String::as_str), Some("orc"));
    assert_eq!(map.get("next_page_token").map(String::as_str), Some("tok-9"));
    assert_eq!(map.get("include_total_count").map(String::as_str), Some("false"));
    assert!(!map.contains_key("sort"));
    assert!(!map.contains_key("use_cases"));
    assert!(!map.contains_key("page"));
}

#[test]
fn next_page_transitions() {
    let more = |token: Option<&str>| {
        let mut body = serde_json::Map::new();
        body.insert("has_more".to_string(), json!(true));
        if let Some(token) = token {
            body.insert("next_page_token".to_string(), json!(token));
        }
        body
    };
    assert_eq!(next_page("library", &more(None), "3"), Some("4".to_string()));
    assert_eq!(next_page("library", &more(None), ""), Some("1".to_string()));
    let mut done = serde_json::Map::new();
    done.insert("has_more".to_string(), json!(false));
    assert_eq!(next_page("library", &done, "3"), None);
    assert_eq!(next_page("account", &more(Some("tok-2")), "tok-1"), Some("tok-2".to_string()));
    assert_eq!(next_page("account", &more(None), ""), None);
}

#[test]
fn find_voices_schema_shape() {
    let schema = find_voices_schema();
    assert_eq!(schema["type"], "object");
    let props = schema["properties"].as_object().expect("properties");
    for key in ["query", "source", "gender", "age", "accent", "language", "use_case", "sort", "page", "page_size"] {
        assert!(props.contains_key(key), "missing property {key}");
    }
    let sources: Vec<&str> = schema["properties"]["source"]["enum"]
        .as_array()
        .expect("enum")
        .iter()
        .map(|v| v.as_str().expect("str"))
        .collect();
    assert_eq!(sources, vec!["library", "account"]);
    let sorts: Vec<&str> = schema["properties"]["sort"]["enum"]
        .as_array()
        .expect("enum")
        .iter()
        .map(|v| v.as_str().expect("str"))
        .collect();
    assert_eq!(
        sorts,
        vec!["usage_character_count_1y", "trending", "cloned_by_count", "created_date"]
    );
}
