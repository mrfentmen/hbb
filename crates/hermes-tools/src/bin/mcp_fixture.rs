//! Test-only MCP fixture server for `mcp_client` integration tests.
//!
//! `mcp_fixture stdio` answers newline-delimited JSON-RPC on stdin/stdout.
//! `mcp_fixture http <port>` answers POST /mcp on loopback. Both expose one
//! tool, `fixture_echo`. Production code never selects this binary.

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

fn answer(req: &Value, crash_on_call: bool) -> Result<Value, (i64, String)> {
    match req.get("method").and_then(Value::as_str) {
        Some("initialize") => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fixture", "version": "0.1.0"},
        })),
        Some("tools/list") => Ok(json!({
            "tools": [tool_schema("Echo text back (fixture)")],
        })),
        Some("tools/call") => {
            if crash_on_call {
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

fn reply_for_line(line: &str, crash_on_call: bool) -> Value {
    match serde_json::from_str::<Value>(line) {
        Ok(req) => {
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            match answer(&req, crash_on_call) {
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

fn serve_stdio(crash_on_call: bool) {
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
        let payload = reply_for_line(line, crash_on_call).to_string();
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
            match answer(&req, false) {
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
    let crash_on_call = args.iter().any(|arg| arg == "--crash-on-call");
    match args.first().map(String::as_str) {
        Some("stdio") => serve_stdio(crash_on_call),
        Some("http") => {
            let port = args
                .get(1)
                .and_then(|port| port.parse().ok())
                .unwrap_or(18221);
            serve_http(port);
        }
        _ => {
            eprintln!("usage: mcp_fixture <stdio|http <port>>");
            std::process::exit(2);
        }
    }
}
