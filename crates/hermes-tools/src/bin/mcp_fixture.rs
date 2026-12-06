//! Test-only MCP fixture server for `mcp_client` integration tests.
//!
//! `mcp_fixture stdio [flags]` answers newline-delimited JSON-RPC on
//! stdin/stdout. `mcp_fixture http <port>` answers POST /mcp on loopback.
//! Both expose one tool, `fixture_echo`. Production code never selects
//! this binary.
//!
//! stdio flags, one transport edge each:
//! `--crash-on-call`  exit(1) on tools/call (crash mid-request)
//! `--split-write`    reply written in two partial writes (181)
//! `--half-frame`     half a reply, no newline, then EOF (182)
//! `--wrong-id`       reply carries id 999 instead of the request id (184)
//! `--bad-version`    initialize reply negotiates 1999-01-01 (121)
//! `--notify`         notification line before the call reply (185)
//! `--notify-only`    notification line, then EOF without a reply (185)
//! `--duplicate-tool` tools/list advertises fixture_echo twice (129)

use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};

use serde_json::{json, Value};

fn tool_schema(description: &str) -> Value {
    json!({
        "name": "fixture_echo",
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "text to echo"}
            },
            "required": ["text"],
        },
    })
}

/// Which stdio edge the current run exercises. Default is the plain
/// echo server the base tests use.
#[derive(Default)]
struct Modes {
    crash_on_call: bool,
    split_write: bool,
    half_frame: bool,
    wrong_id: bool,
    bad_version: bool,
    notify: bool,
    notify_only: bool,
    duplicate_tool: bool,
}

fn answer(req: &Value, modes: &Modes) -> Result<Value, (i64, String)> {
    match req.get("method").and_then(Value::as_str) {
        Some("initialize") => Ok(json!({
            "protocolVersion": if modes.bad_version { "1999-01-01" } else { "2024-11-05" },
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fixture", "version": "0.1.0"},
        })),
        Some("tools/list") => {
            let mut tools = vec![tool_schema("Echo text back (fixture)")];
            if modes.duplicate_tool {
                tools.push(tool_schema("Echo text back (fixture) again"));
            }
            Ok(json!({ "tools": tools }))
        }
        Some("tools/call") => {
            if modes.crash_on_call {
                std::process::exit(1);
            }
            let name = req
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if name != "fixture_echo" {
                return Err((-32602, "unknown tool".to_string()));
            }
            let text = req
                .pointer("/params/arguments/text")
                .cloned()
                .unwrap_or_else(|| json!(""));
            let text = match text {
                Value::String(text) => text,
                other => other.to_string(),
            };
            Ok(json!({
                "content": [{"type": "text", "text": format!("echo:{text}")}],
            }))
        }
        Some(_) => Err((-32601, "method not found".to_string())),
        None => Err((-32600, "invalid request".to_string())),
    }
}

fn response(id: &Value, result: Option<Value>, error: Option<(i64, String)>) -> Value {
    match (result, error) {
        (Some(result), _) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        (None, Some((code, message))) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
        (None, None) => json!({"jsonrpc": "2.0", "id": id, "result": null}),
    }
}

fn reply_for_line(line: &str, modes: &Modes) -> Value {
    match serde_json::from_str::<Value>(line) {
        Ok(req) => {
            let mut id = req.get("id").cloned().unwrap_or(Value::Null);
            if modes.wrong_id && req.get("method").and_then(Value::as_str) == Some("tools/call") {
                id = json!(999);
            }
            match answer(&req, modes) {
                Ok(result) => response(&id, Some(result), None),
                Err((code, message)) => response(&id, None, Some((code, message))),
            }
        }
        Err(_) => response(
            &Value::Null,
            None,
            Some((-32700, "parse error".to_string())),
        ),
    }
}

/// Byte offset near the middle of `s` that never splits a UTF-8 char.
fn char_safe_mid(s: &str) -> usize {
    let mut mid = s.len() / 2;
    while mid < s.len() && !s.is_char_boundary(mid) {
        mid += 1;
    }
    mid
}

fn serve_stdio(modes: &Modes) {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let method = serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|req| {
                req.get("method")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let is_call = method == "tools/call";
        // 185: a notification (no id) right before the call reply, or
        // alone before EOF.
        if is_call && (modes.notify || modes.notify_only) {
            let _ = writeln!(
                stdout,
                "{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}}"
            );
            let _ = stdout.flush();
            if modes.notify_only {
                break;
            }
        }
        let payload = reply_for_line(line, modes).to_string();
        if is_call && modes.half_frame {
            // 182: half a reply, no newline, then EOF.
            let bytes = payload.as_bytes();
            let _ = stdout.write_all(&bytes[..char_safe_mid(&payload)]);
            let _ = stdout.flush();
            break;
        }
        if is_call && modes.split_write {
            // 181: one reply delivered as two partial writes.
            let bytes = payload.as_bytes();
            let mid = char_safe_mid(&payload);
            if stdout.write_all(&bytes[..mid]).is_err() || stdout.flush().is_err() {
                break;
            }
            if stdout.write_all(&bytes[mid..]).is_err()
                || writeln!(stdout).is_err()
                || stdout.flush().is_err()
            {
                break;
            }
            continue;
        }
        if writeln!(stdout, "{payload}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}

fn read_http_body(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(pos) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]);
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let start = pos + 4;
            if buf.len() >= start + length {
                return Some(buf[start..start + length].to_vec());
            }
        }
        let count = stream.read(&mut chunk).ok()?;
        if count == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..count]);
    }
}

fn handle_http(stream: &mut TcpStream) {
    let Some(body) = read_http_body(stream) else {
        return;
    };
    let payload = match serde_json::from_slice::<Value>(&body) {
        Ok(req) => {
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            match answer(&req, &Modes::default()) {
                Ok(result) => response(&id, Some(result), None),
                Err((code, message)) => response(&id, None, Some((code, message))),
            }
        }
        Err(_) => response(
            &Value::Null,
            None,
            Some((-32700, "parse error".to_string())),
        ),
    };
    let data = payload.to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        data.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(data.as_bytes());
}

fn serve_http(port: u16) {
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("mcp_fixture: cannot bind 127.0.0.1:{port}: {error}");
            std::process::exit(1);
        }
    };
    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        handle_http(&mut stream);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let modes = Modes {
        crash_on_call: has("--crash-on-call"),
        split_write: has("--split-write"),
        half_frame: has("--half-frame"),
        wrong_id: has("--wrong-id"),
        bad_version: has("--bad-version"),
        notify: has("--notify"),
        notify_only: has("--notify-only"),
        duplicate_tool: has("--duplicate-tool"),
    };
    match args.first().map(String::as_str) {
        Some("stdio") => serve_stdio(&modes),
        Some("http") => {
            let port = args
                .get(1)
                .and_then(|port| port.parse().ok())
                .unwrap_or(18221);
            serve_http(port);
        }
        _ => {
            eprintln!("usage: mcp_fixture <stdio [flags]|http <port>>");
            std::process::exit(2);
        }
    }
}
