//! MCP client integration tests: one real fixture server lists and
//! executes one tool over stdio and over HTTP, then registers into a
//! fresh ToolRegistry and dispatches through it. Fixture servers are
//! test-only helpers; production code never selects them.
//!
//! Stdio runs against the built Rust fixture example
//! (`crates/hermes-tools/examples/mcp_stdio_fixture.rs`). Assumption: the
//! example binary lives at `<workspace>/target/debug/examples/` — the
//! default Cargo layout, so `CARGO_MANIFEST_DIR` (`crates/hermes-tools`)
//! plus `/../../target/debug/examples/`, unless `CARGO_TARGET_DIR`
//! overrides it. `cargo test` and `cargo clippy --all-targets` build
//! examples, so the binary exists before these tests run. The legacy
//! Python stdio fixture stays in `fixtures/` untouched.

use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use hermes_tools::mcp_client::{
    register_mcp_tools, McpClient, McpError, McpTransport, ServerConfig,
};
use hermes_tools::registry::{ToolRegistry, ToolResult};

fn rust_stdio_fixture() -> String {
    if let Some(dir) = option_env!("CARGO_TARGET_DIR") {
        return format!("{dir}/debug/examples/mcp_stdio_fixture");
    }
    format!(
        "{}/../../target/debug/examples/mcp_stdio_fixture",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn stdio_client() -> McpClient {
    McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: rust_stdio_fixture(),
            args: vec![],
        },
    ))
}

#[test]
fn stdio_lists_and_executes_one_tool() {
    let client = stdio_client();
    let tools = client.list_tools().expect("list tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect("call tool");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:hi"));
}

#[test]
fn stdio_crash_returns_typed_error_and_restart_works() {
    let mut crashing = ServerConfig::new(
        "fixture-crash",
        McpTransport::Stdio {
            command: rust_stdio_fixture(),
            args: vec!["--crash-on-call".to_string()],
        },
    );
    crashing.timeout_ms = 5_000;
    let client = McpClient::new(crashing);
    // Must be a typed McpError: no panic, and the timeout bounds any hang.
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "boom"}))
        .expect_err("crashed server must not succeed");
    assert!(
        matches!(err, McpError::Io(_) | McpError::Timeout),
        "typed McpError, got: {err:?}"
    );
    // A fresh client spawns a fresh server and works afterwards.
    let out = stdio_client()
        .call_tool("fixture_echo", serde_json::json!({"text": "again"}))
        .expect("fresh client after crash");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:again"));
}

#[test]
fn registry_registers_and_dispatches() {
    let client = Arc::new(stdio_client());
    let registry = ToolRegistry::new();
    let names = register_mcp_tools(&registry, "mcp-fixture", &client).expect("register");
    assert_eq!(names, vec!["fixture_echo".to_string()]);
    let out = registry.dispatch(
        "fixture_echo",
        serde_json::json!({"text": "yo"}),
        None,
        None,
    );
    assert_eq!(out.as_str(), Some("echo:yo"), "dispatch output: {out}");
}

fn fixture(name: &str) -> String {
    format!(
        "{}/fixtures/{}",
        env!("CARGO_MANIFEST_DIR").to_owned() + "/tests",
        name
    )
}

fn spawn_http_fixture(port: u16) -> Child {
    Command::new("python3")
        .arg(fixture("mcp_http_fixture.py"))
        .arg(port.to_string())
        .spawn()
        .expect("spawn http fixture")
}

#[test]
fn http_lists_and_executes_one_tool() {
    let port = 18221;
    let mut child = spawn_http_fixture(port);
    let url = format!("http://127.0.0.1:{port}/mcp");
    let mut ready = false;
    for _ in 0..50 {
        let probe = McpClient::new(ServerConfig::new(
            "fixture-http",
            McpTransport::Http { url: url.clone() },
        ));
        if probe.list_tools().is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(ready, "http fixture never came up");
    let client = McpClient::new(ServerConfig::new(
        "fixture-http",
        McpTransport::Http { url },
    ));
    let tools = client.list_tools().expect("list tools");
    assert_eq!(tools.len(), 1);
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "web"}))
        .expect("call tool");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:web"));
    let _ = child.kill();
    let _ = child.wait();
}
