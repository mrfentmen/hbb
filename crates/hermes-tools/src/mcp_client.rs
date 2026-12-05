//! Generic MCP client: list and call tools over stdio or HTTP (O22).
//!
//! New module with no upstream counterpart. The base has MCP helpers for
//! supervision (mcp_stdio_watchdog), schema caching (mcp_schema_cache),
//! and dashboard OAuth, but nothing that performs the JSON-RPC
//! tools/list and tools/call round-trip. This fills exactly that gap:
//! newline-delimited JSON-RPC over spawned stdio, or plain HTTP POST.
//! Each call spawns a fresh process or request; persistent sessions land
//! later. Stdio servers run in their own process group so shutdown signals
//! the whole tree (killpg), not just the direct child. Discovered tools register into the base ToolRegistry through
//! ToolHandler, and MCP failures map by numeric code only.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::Value;

use crate::registry::{ToolHandler, ToolRegistry, ToolResult};

/// How to reach one MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    /// Spawn command plus args with piped stdio.
    Stdio { command: String, args: Vec<String> },
    /// POST JSON-RPC to a plain HTTP(S) endpoint.
    Http { url: String },
}

/// One configured MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Local name used in logs and error context.
    pub name: String,
    /// Transport to reach it.
    pub transport: McpTransport,
    /// Per-call timeout in milliseconds.
    pub timeout_ms: u64,
}

impl ServerConfig {
    /// Config with a 10s default timeout.
    pub fn new(name: &str, transport: McpTransport) -> Self {
        Self {
            name: name.to_string(),
            transport,
            timeout_ms: 10_000,
        }
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms.max(1))
    }
}

/// One tool advertised by an MCP server. The schema is the server's JSON
/// Schema verbatim; no subset conversion, so nothing is silently dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct McpTool {
    /// Server-side tool name.
    pub name: String,
    /// Description for the model.
    pub description: String,
    /// Server inputSchema object.
    pub schema: Value,
}

/// Typed MCP failure. RPC mapping uses numeric codes only.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum McpError {
    /// Spawning or piping the stdio server failed.
    #[error("mcp spawn failed: {0}")]
    Spawn(String),
    /// Local IO or response framing failed.
    #[error("mcp io failed: {0}")]
    Io(String),
    /// No response within the configured timeout.
    #[error("mcp timed out")]
    Timeout,
    /// The transport itself failed (HTTP status or connection).
    #[error("mcp transport failed: {0}")]
    Transport(String),
    /// The server answered with a JSON-RPC error.
    #[error("mcp error {code}: {message}")]
    Rpc { code: i64, message: String },
}

/// Failure class for loop policy. Selected by code, never message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpErrorKind {
    /// Caller should fix arguments and retry.
    InvalidArgs,
    /// The tool ran and failed.
    ExecutionFailed,
    /// Local or protocol failure.
    Internal,
}

impl McpError {
    /// Classify by numeric code where one exists.
    pub fn kind(&self) -> McpErrorKind {
        match self {
            McpError::Rpc { code, .. } => match code {
                -32600 | -32602 => McpErrorKind::InvalidArgs,
                -32099..=-32000 => McpErrorKind::ExecutionFailed,
                _ => McpErrorKind::Internal,
            },
            McpError::Timeout => McpErrorKind::Internal,
            McpError::Transport(_) => McpErrorKind::Internal,
            _ => McpErrorKind::Internal,
        }
    }
}

/// Client for one MCP server. Stateless across calls.
#[derive(Debug)]
pub struct McpClient {
    config: ServerConfig,
    next_id: AtomicU64,
}

impl McpClient {
    /// Build a client for a server config.
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            next_id: AtomicU64::new(1),
        }
    }

    /// List tools via tools/list.
    pub fn list_tools(&self) -> Result<Vec<McpTool>, McpError> {
        let res = self.roundtrip("tools/list", serde_json::json!({}))?;
        let tools = res
            .get("tools")
            .and_then(|v| v.as_array())
            .ok_or_else(|| McpError::Io("mcp tools/list missing tools array".to_string()))?;
        tools.iter().map(parse_mcp_tool).collect()
    }

    /// Call a tool via tools/call, decoding content blocks.
    pub fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolResult, McpError> {
        let params = serde_json::json!({"name": name, "arguments": arguments});
        let res = self.roundtrip("tools/call", params)?;
        decode_content(&res)
    }

    fn roundtrip(&self, method: &str, params: Value) -> Result<Value, McpError> {
        match &self.config.transport {
            McpTransport::Stdio { command, args } => {
                self.stdio_roundtrip(command, args, method, params)
            }
            McpTransport::Http { url } => self.http_roundtrip(url, method, params),
        }
    }

    fn request_body(&self, id: u64, method: &str, params: Value) -> String {
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string()
    }

    fn stdio_roundtrip(
        &self,
        command: &str,
        args: &[String],
        method: &str,
        params: Value,
    ) -> Result<Value, McpError> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            // Own process group so shutdown can signal the whole server
            // tree; grandchildren stay inside it via a new session.
            cmd.process_group(0);
            // SAFETY: pre_exec runs between fork and exec in the child only.
            unsafe {
                cmd.pre_exec(|| {
                    // setsid has no Rust-visible state to corrupt.
                    libc::setsid();
                    Ok(())
                });
            }
        }
        let mut child = cmd.spawn().map_err(|e| McpError::Spawn(e.to_string()))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Io("mcp stdio stdin unavailable".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Io("mcp stdio stdout unavailable".to_string()))?;
        let timeout = self.config.timeout();
        // initialize, then the real call; fixtures answer both.
        let init = self.request_body(
            self.id(),
            "initialize",
            serde_json::json!({"protocolVersion": "2024-11-05"}),
        );
        let call = self.request_body(self.id(), method, params);
        stdin
            .write_all(format!("{init}\n{call}\n").as_bytes())
            .map_err(|e| McpError::Io(e.to_string()))?;
        drop(stdin);
        let lines = read_lines_timeout(stdout, timeout, 2);
        let lines = lines.inspect_err(|_| shutdown_stdio_child(&mut child))?;
        // Reap the group even on success: the server should have exited on
        // stdin EOF, and anything it spawned must not outlive the call.
        shutdown_stdio_child(&mut child);
        let last = lines
            .into_iter()
            .last()
            .ok_or_else(|| McpError::Io("mcp stdio got no response".to_string()))?;
        parse_response(&last)
    }

    fn http_roundtrip(&self, url: &str, method: &str, params: Value) -> Result<Value, McpError> {
        let timeout = self.config.timeout();
        let body = self.request_body(self.id(), method, params);
        let url = url.to_string();
        // Own timeout via recv_timeout so hangs map to Timeout uniformly.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let out = reqwest::blocking::Client::builder()
                .timeout(timeout)
                .build()
                .map_err(|e| McpError::Transport(e.to_string()))
                .and_then(|client| {
                    client
                        .post(&url)
                        .header("Content-Type", "application/json")
                        .body(body)
                        .send()
                        .map_err(|e| {
                            if e.is_timeout() {
                                McpError::Timeout
                            } else {
                                McpError::Transport(e.to_string())
                            }
                        })
                })
                .and_then(|resp| resp.text().map_err(|e| McpError::Transport(e.to_string())));
            let _ = tx.send(out);
        });
        let text = rx
            .recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|_| McpError::Timeout)??;
        parse_response(&text)
    }

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }
}

/// Kill a stdio server and anything it spawned, then reap it.
///
/// The server runs in its own process group (see `stdio_roundtrip`), so
/// signaling the group reaches grandchildren that outlived the direct
/// child. Unix-only; other platforms fall back to killing the child.
fn shutdown_stdio_child(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Already reaped: signaling the group could hit a reused PID.
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        // SAFETY: the child is live and was made a group leader at spawn,
        // so killpg targets exactly this server's group.
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Read exactly n newline-delimited responses or time out.
fn read_lines_timeout<R: std::io::Read + Send + 'static>(
    reader: R,
    timeout: Duration,
    n: usize,
) -> Result<Vec<String>, McpError> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut lines = BufReader::new(reader).lines();
        for _ in 0..n {
            match lines.next() {
                Some(Ok(l)) => out.push(l),
                _ => break,
            }
        }
        let _ = tx.send(out);
    });
    rx.recv_timeout(timeout).map_err(|_| McpError::Timeout)
}

/// Split a JSON-RPC response into result or a typed error.
fn parse_response(text: &str) -> Result<Value, McpError> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| McpError::Io(format!("mcp bad JSON: {e}")))?;
    if let Some(err) = v.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let message = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("mcp error")
            .to_string();
        return Err(McpError::Rpc { code, message });
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| McpError::Io("mcp response missing result".to_string()))
}

/// Convert one tools/list entry. The schema passes through verbatim.
fn parse_mcp_tool(v: &Value) -> Result<McpTool, McpError> {
    let name = v
        .get("name")
        .and_then(|n| n.as_str())
        .ok_or_else(|| McpError::Io("mcp tool missing name".to_string()))?;
    let description = v
        .get("description")
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .to_string();
    let schema = v
        .get("inputSchema")
        .cloned()
        .unwrap_or(serde_json::json!({"type": "object"}));
    Ok(McpTool {
        name: name.to_string(),
        description,
        schema,
    })
}

/// Decode MCP content blocks to plain text.
fn decode_content(v: &Value) -> Result<ToolResult, McpError> {
    let blocks = v
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or_else(|| McpError::Io("mcp call missing content".to_string()))?;
    let mut text = String::new();
    for b in blocks {
        if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(t);
        }
    }
    Ok(ToolResult::Text(text))
}

/// Registry entry backed by a discovered MCP tool. Remote execution, so a
/// failure surfaces as text for the pipeline, matching infallible handlers.
pub struct McpToolEntry {
    client: std::sync::Arc<McpClient>,
    name: String,
}

/// Wrap one discovered tool with its server client.
pub fn entry_for(client: &std::sync::Arc<McpClient>, tool: &McpTool) -> McpToolEntry {
    McpToolEntry {
        client: std::sync::Arc::clone(client),
        name: tool.name.clone(),
    }
}

impl ToolHandler for McpToolEntry {
    fn call(&self, args: Value, _task_id: Option<&str>, _user_task: Option<&str>) -> ToolResult {
        match self.client.call_tool(&self.name, args) {
            Ok(r) => r,
            Err(e) => ToolResult::Text(format!("MCP error: {e}")),
        }
    }
}

/// Discover a server's tools and register each into the registry.
/// Unknown-name conflicts follow the registry's own override policy.
pub fn register_mcp_tools(
    registry: &ToolRegistry,
    toolset: &str,
    client: &std::sync::Arc<McpClient>,
) -> Result<Vec<String>, McpError> {
    let tools = client.list_tools()?;
    let mut names = Vec::new();
    for t in tools {
        registry
            .register(
                &t.name,
                toolset,
                t.schema.clone(),
                std::sync::Arc::new(entry_for(client, &t)) as std::sync::Arc<dyn ToolHandler>,
                None,
                None,
                Vec::new(),
                Some(t.description.clone()),
                None,
                None,
                None,
                Some("hermes_tools.mcp".to_string()),
                false,
            )
            .map_err(McpError::Io)?;
        names.push(t.name);
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_kinds_come_from_codes() {
        assert_eq!(
            McpError::Rpc {
                code: -32602,
                message: "x".to_string()
            }
            .kind(),
            McpErrorKind::InvalidArgs
        );
        assert_eq!(
            McpError::Rpc {
                code: -32001,
                message: "x".to_string()
            }
            .kind(),
            McpErrorKind::ExecutionFailed
        );
        assert_eq!(McpError::Timeout.kind(), McpErrorKind::Internal);
    }

    #[test]
    fn response_splits_result_and_error() {
        let ok = parse_response(r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#).unwrap();
        assert!(ok.get("tools").is_some());
        let err =
            parse_response(r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}"#)
                .unwrap_err();
        assert_eq!(
            err,
            McpError::Rpc {
                code: -32602,
                message: "bad".to_string()
            }
        );
    }
}
