//! MCP Streamable HTTP tests (O25 tasks 51-60): JSON + SSE, session
//! handshake, redirect, status, timeout, size cap, malformed frames,
//! and reconnect after session expiry. Fixture is a std-only Rust
//! example binary; no Python, no external server.

use std::process::{Child, Command};
use std::time::Duration;

use hermes_tools::mcp_client::{McpClient, McpError, McpTransport, ServerConfig};

fn example(name: &str) -> String {
    // Plain `cargo test` links example binaries before running tests; a
    // filtered `cargo test --test ...` may skip them, so build explicitly:
    // cargo build -p hermes-tools --example <name>
    let local = format!(
        "{}/../../target/debug/examples/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    );
    if std::path::Path::new(&local).exists() {
        return local;
    }
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        let alt = format!("{dir}/debug/examples/{name}");
        if std::path::Path::new(&alt).exists() {
            return alt;
        }
    }
    panic!("missing example binary {name}; run: cargo build -p hermes-tools --example {name}");
}

fn spawn(port: u16) -> Child {
    Command::new(example("mcp_http_fixture"))
        .arg(port.to_string())
        .spawn()
        .expect("spawn fixture")
}

fn client(url: &str, timeout_ms: u64) -> McpClient {
    let mut cfg = ServerConfig::new(
        "fixture-http",
        McpTransport::Http {
            url: url.to_string(),
        },
    );
    cfg.timeout_ms = timeout_ms;
    McpClient::new(cfg)
}

fn wait_ready(url: &str) {
    for _ in 0..50 {
        if client(url, 1000).list_tools().is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("http fixture never came up at {url}");
}

#[test]
fn json_lists_and_executes() {
    let port = 18231;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/mcp");
    wait_ready(&url);
    let c = client(&url, 5000);
    let tools = c.list_tools().expect("list");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = c
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect("call");
    assert!(matches!(out, hermes_tools::registry::ToolResult::Text(ref s) if s == "echo:hi"));
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn sse_lists_and_executes() {
    let port = 18232;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/events");
    wait_ready(&url);
    let c = client(&url, 5000);
    let tools = c.list_tools().expect("sse list");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = c
        .call_tool("fixture_echo", serde_json::json!({"text": "sse"}))
        .expect("sse call");
    assert!(matches!(out, hermes_tools::registry::ToolResult::Text(ref s) if s == "echo:sse"));
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn session_id_is_sent_back_on_later_calls() {
    let port = 18238;
    let mut child = spawn(port);
    let base = format!("http://127.0.0.1:{port}");
    wait_ready(&format!("{base}/mcp"));
    // whoami without a session mints one and reports empty (no id sent yet).
    let w = client(&format!("{base}/whoami"), 5000);
    let out = w
        .call_tool("fixture_echo", serde_json::json!({}))
        .expect("whoami");
    let first = match out {
        hermes_tools::registry::ToolResult::Text(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(first.contains("session:"), "got {first}");
    // A client that initialized on /mcp sends its id on later calls:
    // same client, second whoami call must report the minted session.
    let out2 = w
        .call_tool("fixture_echo", serde_json::json!({}))
        .expect("whoami again");
    let second = match out2 {
        hermes_tools::registry::ToolResult::Text(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(
        second.contains("session:s-"),
        "session id must round-trip, got {second}"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn stale_session_reconnects() {
    let port = 18239;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/mcp");
    wait_ready(&url);
    let c = client(&url, 5000);
    c.list_tools().expect("first session");
    // Restart the server: sessions are forgotten, the stored id is stale.
    let _ = child.kill();
    let _ = child.wait();
    let mut child = spawn(port);
    wait_ready(&url);
    // The client must drop the dead id and succeed without manual reset.
    let tools = c.list_tools().expect("reconnect list");
    assert_eq!(tools.len(), 1);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn redirect_is_followed() {
    let port = 18233;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/redirect");
    wait_ready(&format!("http://127.0.0.1:{port}/mcp"));
    let c = client(&url, 5000);
    assert_eq!(c.list_tools().expect("redirect list").len(), 1);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn non_2xx_is_typed() {
    let port = 18234;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/missing");
    wait_ready(&format!("http://127.0.0.1:{port}/mcp"));
    let err = client(&url, 5000).list_tools().unwrap_err();
    assert_eq!(err, McpError::HttpStatus(404));
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn slow_endpoint_times_out() {
    let port = 18235;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/slow");
    wait_ready(&format!("http://127.0.0.1:{port}/mcp"));
    let err = client(&url, 300).list_tools().unwrap_err();
    assert_eq!(err, McpError::Timeout);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn oversize_body_is_rejected() {
    let port = 18236;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/big");
    wait_ready(&format!("http://127.0.0.1:{port}/mcp"));
    let err = client(&url, 10000).list_tools().unwrap_err();
    assert!(matches!(err, McpError::Transport(_)), "got {err:?}");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn malformed_frames_are_typed() {
    let port = 18237;
    let mut child = spawn(port);
    let base = format!("http://127.0.0.1:{port}");
    wait_ready(&format!("{base}/mcp"));
    let err = client(&format!("{base}/garbage"), 5000)
        .list_tools()
        .unwrap_err();
    assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    let err = client(&format!("{base}/bad-sse"), 5000)
        .list_tools()
        .unwrap_err();
    assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn server_5xx_retries_are_bounded() {
    // Task 232: two transient 503s are retried and then succeed; a
    // persistent 503 surfaces as a typed status error after the fixed
    // retry cap — the test finishing proves there is no infinite loop.
    let port = 18240;
    let mut child = spawn(port);
    let base = format!("http://127.0.0.1:{port}");
    wait_ready(&format!("{base}/mcp"));
    let tools = client(&format!("{base}/flaky"), 5000)
        .list_tools()
        .expect("5xx retries must recover within the cap");
    assert_eq!(tools.len(), 1);
    let err = client(&format!("{base}/broken"), 5000)
        .list_tools()
        .unwrap_err();
    assert_eq!(err, McpError::HttpStatus(503));
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dropped_sse_stream_is_typed_and_next_call_reconnects() {
    // Task 187: a stream dropped mid-frame fails the call as a typed
    // error (never a hang), and the very next call reconnects and
    // succeeds; no possibly-executed call is replayed automatically.
    let port = 18241;
    let mut child = spawn(port);
    let url = format!("http://127.0.0.1:{port}/drop-sse");
    wait_ready(&format!("http://127.0.0.1:{port}/mcp"));
    let c = client(&url, 5000);
    let err = c.list_tools().unwrap_err();
    assert!(
        matches!(err, McpError::Transport(_) | McpError::Io(_)),
        "either variant proves typed-without-hang, got {err:?}"
    );
    let tools = c.list_tools().expect("next call reconnects");
    assert_eq!(tools.len(), 1);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn required_headers_and_session_id_are_sent() {
    // Tasks 51-52: Streamable HTTP POST sends Content-Type, an Accept
    // covering JSON+SSE, and the protocol version, and echoes the
    // minted session id on later calls.
    let port = 18242;
    let mut child = spawn(port);
    let base = format!("http://127.0.0.1:{port}");
    wait_ready(&format!("{base}/mcp"));
    let w = client(&format!("{base}/whoami"), 5000);
    let out = w
        .call_tool("fixture_echo", serde_json::json!({}))
        .expect("whoami");
    let first = match out {
        hermes_tools::registry::ToolResult::Text(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(first.contains("session:s-"), "got {first}");
    assert!(first.contains("accept:application/json"), "got {first}");
    assert!(first.contains("text/event-stream"), "got {first}");
    assert!(
        first.contains("content-type:application/json"),
        "got {first}"
    );
    assert!(first.contains("protocol:2024-11-05"), "got {first}");
    let sid = first
        .split_whitespace()
        .find_map(|t| t.strip_prefix("session:"))
        .expect("session token");
    let out2 = w
        .call_tool("fixture_echo", serde_json::json!({}))
        .expect("whoami again");
    let second = match out2 {
        hermes_tools::registry::ToolResult::Text(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(
        second.contains(&format!("session:{sid}")),
        "session id must round-trip, got {second}"
    );
    let _ = child.kill();
    let _ = child.wait();
}
