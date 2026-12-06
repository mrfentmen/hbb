//! MCP client integration tests: one real fixture server lists and
//! executes one tool over stdio and over HTTP, then registers into a
//! fresh ToolRegistry and dispatches through it. Fixture servers are
//! test-only helpers; production code never selects them.

use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use hermes_tools::mcp_client::{
    MCP_PROTOCOL_VERSION, McpClient, McpError, McpTransport, ServerConfig, register_mcp_tools,
};
use hermes_tools::registry::{ToolHandler, ToolRegistry, ToolResult};

fn fixture_bin() -> String {
    env!("CARGO_BIN_EXE_mcp_fixture").to_string()
}

fn stdio_client() -> McpClient {
    McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: fixture_bin(),
            args: vec!["stdio".to_string()],
        },
    ))
}

fn stdio_client_args(args: &[&str]) -> McpClient {
    McpClient::new(ServerConfig::new(
        "fixture-stdio",
        McpTransport::Stdio {
            command: fixture_bin(),
            args: args.iter().map(|s| s.to_string()).collect(),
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
            command: fixture_bin(),
            args: vec!["stdio".to_string(), "--crash-on-call".to_string()],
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

#[test]
fn stdio_partial_write_framing_reassembles() {
    // Task 181: a reply written in two partial writes must still frame
    // into one line and parse.
    let client = stdio_client_args(&["stdio", "--split-write"]);
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "split"}))
        .expect("split-write reply reassembles");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:split"));
}

#[test]
fn stdio_half_frame_at_eof_is_typed() {
    // Task 182: a frame cut off mid-line at EOF is a typed error, no
    // hang (the test completing proves the timeout never trips).
    let client = stdio_client_args(&["stdio", "--half-frame"]);
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "torn"}))
        .expect_err("torn frame must not succeed");
    assert!(matches!(err, McpError::Io(_)), "got {err:?}");
}

#[test]
fn stdio_id_mismatch_is_typed() {
    // Task 184: a reply for another request id is never delivered.
    let client = stdio_client_args(&["stdio", "--wrong-id"]);
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect_err("id mismatch must not succeed");
    assert!(matches!(err, McpError::IdMismatch { .. }), "got {err:?}");
    assert!(err.to_string().contains("999"), "got {err}");
}

#[test]
fn stdio_unsupported_protocol_version_is_rejected() {
    // Task 121: an initialize reply negotiating another version.
    let client = stdio_client_args(&["stdio", "--bad-version"]);
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect_err("unsupported protocol version must be rejected");
    assert!(
        matches!(err, McpError::Protocol(ref v) if v.contains("1999-01-01")),
        "got {err:?}"
    );
}

#[test]
fn stdio_notification_is_skipped_before_reply() {
    // Task 185: a notification without a pending call is ignored; the
    // reply after it is still matched by id.
    let client = stdio_client_args(&["stdio", "--notify"]);
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "notify"}))
        .expect("notification must not swallow the reply");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:notify"));
}

#[test]
fn stdio_notification_only_is_typed() {
    // Task 185: a notification with no reply behind it is a typed
    // error, never a panic or a hang.
    let client = stdio_client_args(&["stdio", "--notify-only"]);
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "hi"}))
        .expect_err("notification-only stream must not succeed");
    assert!(matches!(err, McpError::Io(_)), "got {err:?}");
}

/// Handler for a pre-existing registry tool in the collision tests.
struct BuiltinTool;

impl ToolHandler for BuiltinTool {
    fn call(&self, _: serde_json::Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text("builtin".to_string())
    }
}

#[test]
fn registry_collision_keeps_existing_tool() {
    // Task 129, cross-toolset: registry parity says the existing tool
    // wins a name collision, so the MCP tool is neither registered nor
    // reported, and dispatch still reaches the original handler.
    let client = Arc::new(stdio_client());
    let registry = ToolRegistry::new();
    registry
        .register(
            "fixture_echo",
            "builtin",
            serde_json::json!({"type": "object"}),
            Arc::new(BuiltinTool),
            None,
            None,
            Vec::new(),
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("seed builtin tool");
    let names = register_mcp_tools(&registry, "mcp-fixture", &client).expect("no hard failure");
    assert!(
        names.is_empty(),
        "shadowed MCP tool must not be reported as registered: {names:?}"
    );
    let out = registry.dispatch("fixture_echo", serde_json::json!({}), None, None);
    assert_eq!(out.as_str(), Some("builtin"));
}

#[test]
fn registry_duplicate_advertised_tool_rejected() {
    // Task 129, within one server: the same name twice is a typed
    // error instead of a silent last-wins shadow.
    let client = Arc::new(stdio_client_args(&["stdio", "--duplicate-tool"]));
    let registry = ToolRegistry::new();
    let err = register_mcp_tools(&registry, "mcp-fixture", &client).unwrap_err();
    assert!(
        matches!(err, McpError::Io(ref m) if m.contains("twice")),
        "got {err:?}"
    );
}

fn spawn_http_fixture(port: u16) -> Child {
    Command::new(fixture_bin())
        .arg("http")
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

#[test]
fn o24_41_mcp_client_contract_shape() {
    // Task 41: freeze the client contract — server, transport, tool, call.
    // ServerConfig carries the name, transport, and default timeout; the
    // Stdio transport holds command plus argv; the discovered tool keeps
    // its name, description, and verbatim input schema; call decodes text.
    let cfg = ServerConfig::new(
        "contract-probe",
        McpTransport::Stdio {
            command: fixture_bin(),
            args: vec!["stdio".to_string()],
        },
    );
    assert_eq!(cfg.name, "contract-probe");
    assert!(matches!(&cfg.transport, McpTransport::Stdio { .. }));
    assert_eq!(cfg.timeout_ms, 10_000);
    let client = McpClient::new(cfg);
    let tools = client.list_tools().expect("list tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    assert!(!tools[0].description.is_empty());
    assert_eq!(
        tools[0].schema.get("type").and_then(|t| t.as_str()),
        Some("object")
    );
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "contract"}))
        .expect("call tool");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:contract"));
}

#[test]
fn o24_42_stdio_spawns_with_argv_not_shell() {
    // Task 42: the server spawns with argv, never a shell string. Command
    // and args stay separate on the transport, and a second argv element
    // reaches the server intact: --wrong-id makes the fixture tag its
    // reply id 999, which only arrives when argv is passed through.
    let transport = McpTransport::Stdio {
        command: fixture_bin(),
        args: vec!["stdio".to_string(), "--wrong-id".to_string()],
    };
    match &transport {
        McpTransport::Stdio { command, args } => {
            assert!(!command.is_empty());
            assert_eq!(
                args,
                &vec!["stdio".to_string(), "--wrong-id".to_string()]
            );
        }
        _ => panic!("expected stdio transport"),
    }
    let client = McpClient::new(ServerConfig::new("fixture-argv", transport));
    let err = client
        .call_tool("fixture_echo", serde_json::json!({"text": "argv"}))
        .expect_err("wrong-id argv must surface, proving argv delivery");
    assert!(matches!(err, McpError::IdMismatch { .. }), "got {err:?}");
}

#[test]
fn o24_43_initialize_negotiates_protocol_version() {
    // Task 43 (send side): the client initializes with exactly
    // "2024-11-05", and a server negotiating that version is accepted —
    // list and call both run behind the initialize round-trip. The
    // reject side is already pinned by
    // stdio_unsupported_protocol_version_is_rejected plus the unit test
    // protocol_version_check_accepts_spoken_or_absent.
    assert_eq!(MCP_PROTOCOL_VERSION, "2024-11-05");
    let client = stdio_client();
    let tools = client.list_tools().expect("initialize must negotiate");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "fixture_echo");
    let out = client
        .call_tool("fixture_echo", serde_json::json!({"text": "init"}))
        .expect("call after initialize");
    assert!(matches!(out, ToolResult::Text(ref s) if s == "echo:init"));
}
