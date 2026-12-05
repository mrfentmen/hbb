//! MCP integration tests (O22 tasks 14-17, 19): one real server lists
//! and executes one tool over stdio and over HTTP. Fixture servers are
//! test-only helpers; production code never selects them.

use std::process::{Child, Command};
use std::time::Duration;

use hermes_tools::{McpClient, ServerConfig, ToolCall, ToolError};
use hermes_tools::{McpTransport, Registry};
use std::sync::Arc;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn stdio_lists_and_executes_one_tool() {
    let client = McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: "python3".to_string(),
            args: vec![fixture("mcp_stdio_fixture.py")],
        },
    ));
    let tools = client.list_tools().expect("list tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect("call tool");
    assert_eq!(out.output, "echo:hi");
}

#[test]
fn registry_rejects_invalid_mcp_args_before_execute() {
    let client = McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: "python3".to_string(),
            args: vec![fixture("mcp_stdio_fixture.py")],
        },
    ));
    let tools = client.list_tools().expect("list tools");
    let mut registry = Registry::new();
    registry
        .register(Arc::new(hermes_tools::McpToolEntry::new(
            McpClient::new(ServerConfig::new(
                "fixture-stdio",
                McpTransport::Stdio {
                    command: "python3".to_string(),
                    args: vec![fixture("mcp_stdio_fixture.py")],
                },
            )),
            tools.into_iter().next().unwrap(),
        )) as Arc<dyn hermes_tools::Tool>)
        .unwrap();
    let bad = ToolCall::new("fixture_echo", serde_json::json!({}));
    assert!(matches!(
        registry.call(&bad),
        Err(ToolError::InvalidArgs(_))
    ));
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
    // Wait for the server to accept connections.
    let url = format!("http://127.0.0.1:{port}/mcp");
    let mut last_err = String::new();
    for _ in 0..50 {
        let probe = McpClient::new(ServerConfig::new(
            "fixture-http",
            McpTransport::Http { url: url.clone() },
        ));
        match probe.list_tools() {
            Ok(_) => {
                last_err.clear();
                break;
            }
            Err(e) => {
                last_err = format!("{e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    assert!(last_err.is_empty(), "http fixture never came up");
    let client = McpClient::new(ServerConfig::new(
        "fixture-http",
        McpTransport::Http { url },
    ));
    let tools = client.list_tools().expect("list tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "web"}))
        .expect("call tool");
    assert_eq!(out.output, "echo:web");
    let _ = child.kill();
    let _ = child.wait();
}
