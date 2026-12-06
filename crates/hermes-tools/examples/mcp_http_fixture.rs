//! Rust MCP HTTP fixture server for mcp_http tests (test-only).
//!
//! Uses the crate's serde_json for request parsing (robust to whitespace);
//! HTTP framing stays hand-rolled std only.
//!
//! Routes (all HTTP/1.1, Connection: close):
//! /mcp        JSON-RPC tools/list + tools/call, session-gated
//! /events     same payloads wrapped as SSE frames
//! /redirect   307 to /mcp
//! /slow       sleeps 3s then answers (timeout test)
//! /big        5MB body (size-cap test)
//! /garbage    200 with invalid JSON (malformed test)
//! /bad-sse    SSE stream with no data frames (malformed SSE test)
//! /whoami     echoes the received Mcp-Session-Id header value
//! /flaky      503 for the first two hits, then behaves like /mcp (retry test)
//! /broken     always 503 (retry-cap test)
//! /drop-sse   truncated SSE frame then close, then behaves like /events
//! initialize  always 200 and mints Mcp-Session-Id: s-N

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

fn json_tools() -> String {
    "{\"tools\":[{\"name\":\"fixture_echo\",\"description\":\"Echo (rust fixture)\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"text\":{\"type\":\"string\"}},\"required\":[\"text\"]}}]}"
        .to_string()
}

fn json_call(text: &str) -> String {
    format!(
        "{{\"content\":[{{\"type\":\"text\",\"text\":\"echo:{text}\"}}]}}",
        text = text.replace('"', "'")
    )
}

fn rpc_ok(id: &str, result: &str) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}")
}

fn rpc_err(id: &str, code: i64, message: &str) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":\"{message}\"}}}}")
}

fn method_of(v: &Value) -> &str {
    v.get("method").and_then(|m| m.as_str()).unwrap_or("")
}

fn id_of(v: &Value) -> String {
    match v.get("id") {
        None | Some(Value::Null) => "1".to_string(),
        Some(id) => id.to_string(),
    }
}

fn text_arg(v: &Value) -> String {
    v.pointer("/params/arguments/text")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string()
}

fn respond(
    stream: &mut std::net::TcpStream,
    status: &str,
    headers: &[(&str, String)],
    body: &[u8],
) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn handle(
    stream: &mut std::net::TcpStream,
    sessions: &Arc<Mutex<HashSet<String>>>,
    counter: &Arc<Mutex<u64>>,
    flaky_hits: &AtomicUsize,
    drop_hits: &AtomicUsize,
) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len.min(8 * 1024 * 1024)];
    if len > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body = String::from_utf8_lossy(&body).to_string();
    let session = headers.get("mcp-session-id").cloned().unwrap_or_default();

    let valid = sessions.lock().expect("lock").contains(&session);
    // /flaky and /drop-sse fail their first hits, then behave like the
    // plain /mcp and /events routes so a later call reconnects.
    let path = match path.as_str() {
        "/flaky" if flaky_hits.fetch_add(1, Ordering::SeqCst) >= 2 => "/mcp".to_string(),
        "/drop-sse" if drop_hits.fetch_add(1, Ordering::SeqCst) >= 1 => "/events".to_string(),
        other => other.to_string(),
    };
    if path == "/drop-sse" {
        // Torn frame: headers promise more than is sent, then the
        // connection dies mid-frame (task 187).
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 64\r\nConnection: close\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"resu";
        let _ = stream.write_all(head.as_bytes());
        return;
    }
    let mut answer = |status: &str, hdrs: Vec<(&str, String)>, text: String| {
        respond(stream, status, &hdrs, text.as_bytes())
    };

    match path.as_str() {
        "/redirect" => answer(
            "307 Temporary Redirect",
            vec![("Location", "/mcp".to_string())],
            String::new(),
        ),
        "/slow" => {
            std::thread::sleep(Duration::from_secs(3));
            answer(
                "200 OK",
                vec![("Content-Type", "application/json".to_string())],
                rpc_ok("1", "{}"),
            )
        }
        "/big" => answer(
            "200 OK",
            vec![("Content-Type", "application/json".to_string())],
            "x".repeat(5 * 1024 * 1024),
        ),
        "/garbage" => answer(
            "200 OK",
            vec![("Content-Type", "application/json".to_string())],
            "not json{{{".to_string(),
        ),
        "/bad-sse" => answer(
            "200 OK",
            vec![("Content-Type", "text/event-stream".to_string())],
            ": comment only\n\n: another comment\n\n".to_string(),
        ),
        "/flaky" => answer("503 Service Unavailable", vec![], String::new()),
        "/broken" => answer("503 Service Unavailable", vec![], String::new()),
        "/whoami" => {
            let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let rid = id_of(&req);
            let accept = headers.get("accept").cloned().unwrap_or_default();
            let ctype = headers.get("content-type").cloned().unwrap_or_default();
            let proto = headers
                .get("mcp-protocol-version")
                .cloned()
                .unwrap_or_default();
            let sid = if session.is_empty() || !valid {
                let mut c = counter.lock().expect("lock");
                *c += 1;
                let sid = format!("s-{}", *c);
                sessions.lock().expect("lock").insert(sid.clone());
                drop(c);
                sid
            } else {
                session.clone()
            };
            answer(
                "200 OK",
                vec![
                    ("Content-Type", "application/json".to_string()),
                    ("Mcp-Session-Id", sid.clone()),
                ],
                rpc_ok(&rid, &format!("{{\"content\":[{{\"type\":\"text\",\"text\":\"session:{sid} accept:{accept} content-type:{ctype} protocol:{proto}\"}}],\"session\":\"{sid}\"}}")),
            );
        }
        "/mcp" | "/events" => {
            let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let method = method_of(&req).to_string();
            let id = id_of(&req);
            let sse = path == "/events";
            let wrap = |payload: &str| {
                if sse {
                    format!(": ok\n\ndata: {payload}\n\n")
                } else {
                    payload.to_string()
                }
            };
            let ctype = if sse {
                "text/event-stream"
            } else {
                "application/json"
            };
            if method == "initialize" || (session.is_empty() && !valid) {
                let mut c = counter.lock().expect("lock");
                *c += 1;
                let sid = format!("s-{}", *c);
                sessions.lock().expect("lock").insert(sid.clone());
                drop(c);
                let payload = if method == "initialize" {
                    rpc_ok(&id, "{\"protocolVersion\":\"2024-11-05\"}")
                } else {
                    serve_method(&method, &id, &req)
                };
                answer(
                    "200 OK",
                    vec![("Content-Type", ctype.to_string()), ("Mcp-Session-Id", sid)],
                    wrap(&payload),
                );
                return;
            }
            if !valid {
                answer(
                    "404 Not Found",
                    vec![("Content-Type", "application/json".to_string())],
                    String::new(),
                );
                return;
            }
            let payload = serve_method(&method, &id, &req);
            answer(
                "200 OK",
                vec![("Content-Type", ctype.to_string())],
                wrap(&payload),
            );
        }
        _ => answer(
            "404 Not Found",
            vec![("Content-Type", "application/json".to_string())],
            String::new(),
        ),
    }
}

/// JSON-RPC result/error payload for a non-initialize method.
fn serve_method(method: &str, id: &str, req: &Value) -> String {
    if method == "tools/list" {
        return rpc_ok(id, &json_tools());
    }
    if method == "tools/call" {
        let name = req
            .pointer("/params/name")
            .and_then(|n| n.as_str())
            .unwrap_or("");
        if name == "fixture_echo" {
            return rpc_ok(id, &json_call(&text_arg(req)));
        }
        return rpc_err(id, -32602, "unknown tool");
    }
    rpc_err(id, -32601, "method not found")
}

fn main() {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(18231);
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
    let sessions = Arc::new(Mutex::new(HashSet::new()));
    let counter = Arc::new(Mutex::new(0u64));
    let flaky_hits = Arc::new(AtomicUsize::new(0));
    let drop_hits = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        let (sessions, counter) = (Arc::clone(&sessions), Arc::clone(&counter));
        let (flaky_hits, drop_hits) = (Arc::clone(&flaky_hits), Arc::clone(&drop_hits));
        let mut stream = stream;
        std::thread::spawn(move || {
            handle(&mut stream, &sessions, &counter, &flaky_hits, &drop_hits);
        });
    }
}
