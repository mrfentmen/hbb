//! MCP stdio fixture server for `mcp_client` integration tests (test-only).
//!
//! Speaks the same newline-delimited JSON-RPC protocol as
//! `tests/fixtures/mcp_stdio_fixture.py`: answers `initialize`, serves
//! `tools/list` with one tool (`fixture_echo`), and echoes `tools/call`
//! arguments back as `echo:<text>`. Exits on stdin EOF.
//!
//! `--crash-on-call`: exit(1) without replying when `tools/call` arrives,
//! so the client must surface a typed error instead of hanging.
//! Production code never selects this binary; tests spawn it as a child.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

fn reply(out: &mut impl Write, id: Value, result: Option<Value>, error: Option<Value>) {
    let mut msg = serde_json::Map::new();
    msg.insert("jsonrpc".to_string(), json!("2.0"));
    msg.insert("id".to_string(), id);
    if let Some(e) = error {
        msg.insert("error".to_string(), e);
    } else {
        msg.insert("result".to_string(), result.unwrap_or(Value::Null));
    }
    let _ = writeln!(out, "{}", Value::Object(msg));
}

fn handle(out: &mut impl Write, req: &Value, crash_on_call: bool) {
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    if method == "initialize" {
        return reply(
            out,
            id,
            Some(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fixture", "version": "0.1.0"},
            })),
            None,
        );
    }
    if method == "tools/list" {
        return reply(
            out,
            id,
            Some(json!({
                "tools": [{
                    "name": "fixture_echo",
                    "description": "Echo text back (fixture)",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "text": {"type": "string", "description": "text to echo"}
                        },
                        "required": ["text"],
                    },
                }],
            })),
            None,
        );
    }
    if method == "tools/call" {
        if crash_on_call {
            std::process::exit(1);
        }
        let params = req.get("params");
        let name = params
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("");
        if name != "fixture_echo" {
            return reply(
                out,
                id,
                None,
                Some(json!({"code": -32602, "message": "unknown tool"})),
            );
        }
        let text = params
            .and_then(|p| p.get("arguments"))
            .and_then(|a| a.get("text"))
            .map(|t| {
                t.as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| t.to_string())
            })
            .unwrap_or_default();
        return reply(
            out,
            id,
            Some(json!({"content": [{"type": "text", "text": format!("echo:{text}")}]})),
            None,
        );
    }
    reply(
        out,
        id,
        None,
        Some(json!({"code": -32601, "message": "method not found"})),
    );
}

fn main() {
    let crash_on_call = std::env::args().any(|a| a == "--crash-on-call");
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&line) {
            Ok(req) => handle(&mut out, &req, crash_on_call),
            Err(_) => reply(
                &mut out,
                Value::Null,
                None,
                Some(json!({"code": -32700, "message": "parse error"})),
            ),
        }
    }
}
