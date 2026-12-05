//! MCP client integration tests: one real fixture server lists and
//! executes one tool over stdio and over HTTP, then registers into a
//! fresh ToolRegistry and dispatches through it. Fixture servers are
//! test-only helpers; production code never selects them.

use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use hermes_tools::mcp_client::{register_mcp_tools, McpClient, McpTransport, ServerConfig};
use hermes_tools::registry::{ToolRegistry, ToolResult};

fn fixture(name: &str) -> String {
    format!(
        "{}/fixtures/{}",
        env!("CARGO_MANIFEST_DIR").to_owned() + "/tests",
        name
    )
}

fn stdio_client() -> McpClient {
    McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: "python3".to_string(),
            args: vec![fixture("mcp_stdio_fixture.py")],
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
