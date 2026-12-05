//! Generic MCP client: list and call tools over stdio or HTTP (O22).
//!
//! New module with no upstream counterpart. The base has MCP helpers for
//! supervision (mcp_stdio_watchdog), schema caching (mcp_schema_cache),
//! and dashboard OAuth, but nothing that performs the JSON-RPC
//! tools/list and tools/call round-trip. This fills exactly that gap:
//! newline-delimited JSON-RPC over spawned stdio, or Streamable HTTP
//! (JSON plus SSE frames) keyed by negotiated session id.
//! Each stdio call spawns a fresh process in its own process group so
//! shutdown signals the whole tree (killpg), not just the direct child;
//! HTTP calls share only the session id. Discovered tools register
//! ToolHandler, and MCP failures map by numeric code only.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::Value;

use crate::registry::{ToolHandler, ToolRegistry, ToolResult};
use crate::tool::ToolError;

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
    /// TCP/TLS connect timeout in milliseconds. `None` (the default)
    /// reuses `timeout_ms`, so behavior is unchanged unless configured.
    /// Total-timeout semantics stay on `timeout_ms`; this only bounds the
    /// connect phase (O25-55: separate connect vs read timeouts).
    pub connect_timeout_ms: Option<u64>,
}

impl ServerConfig {
    /// Config with a 10s default timeout.
    pub fn new(name: &str, transport: McpTransport) -> Self {
        Self {
            name: name.to_string(),
            transport,
            timeout_ms: 10_000,
            connect_timeout_ms: None,
        }
    }

    /// Override the connect timeout without touching the total timeout.
    pub fn with_connect_timeout(mut self, ms: u64) -> Self {
        self.connect_timeout_ms = Some(ms);
        self
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms.max(1))
    }

    fn connect_timeout(&self) -> Duration {
        Duration::from_millis(self.connect_timeout_ms.unwrap_or(self.timeout_ms).max(1))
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
    /// The transport itself failed (connection or redirect error).
    #[error("mcp transport failed: {0}")]
    Transport(String),
    /// The server answered with a non-2xx HTTP status.
    #[error("mcp http status {0}")]
    HttpStatus(u16),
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
            McpError::Transport(_) | McpError::HttpStatus(_) => McpErrorKind::Internal,
            _ => McpErrorKind::Internal,
        }
    }

    /// Map into the loop's typed error by kind, never message text.
    /// `InvalidArgs` stays invalid-args; execution failures and local or
    /// protocol failures become transport errors with the message preserved.
    /// Future loop code calls this; `McpToolEntry` stays infallible by the
    /// base contract and keeps surfacing failures as text.
    pub fn to_tool_error(&self) -> ToolError {
        match self.kind() {
            McpErrorKind::InvalidArgs => ToolError::InvalidArgs(self.to_string()),
            McpErrorKind::ExecutionFailed | McpErrorKind::Internal => {
                ToolError::Transport(self.to_string())
            }
        }
    }
}

impl From<McpError> for ToolError {
    fn from(err: McpError) -> Self {
        err.to_tool_error()
    }
}

/// MCP protocol version sent on every HTTP call.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Maximum HTTP response body kept in memory (4MB).
pub const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Client for one MCP server. Holds only the negotiated session id;
/// every call is otherwise an independent round-trip.
#[derive(Debug)]
pub struct McpClient {
    config: ServerConfig,
    next_id: AtomicU64,
    session: std::sync::Mutex<Option<String>>,
}

impl McpClient {
    /// Build a client for a server config.
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            next_id: AtomicU64::new(1),
            session: std::sync::Mutex::new(None),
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
            // Own process group so shutdown signals the whole server tree.
            cmd.process_group(0);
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
        if lines.len() < 2 {
            return Err(McpError::Io(
                "mcp stdio server exited before replying".to_string(),
            ));
        }
        let last = lines
            .into_iter()
            .last()
            .ok_or_else(|| McpError::Io("mcp stdio got no response".to_string()))?;
        parse_response(&last)
    }

    fn http_roundtrip(&self, url: &str, method: &str, params: Value) -> Result<Value, McpError> {
        let timeout = self.config.timeout();
        let connect = self.config.connect_timeout();
        let body = self.request_body(self.id(), method, params.clone());
        let url_owned = url.to_string();
        // Own timeout via recv_timeout so hangs map to Timeout uniformly.
        let (tx, rx) = mpsc::channel();
        let session = self.session.lock().expect("lock").clone();
        std::thread::spawn(move || {
            let _ = tx.send(http_post(
                &url_owned,
                &body,
                session.as_deref(),
                timeout,
                connect,
            ));
        });
        let (status, new_session, content_type, bytes) = rx
            .recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|_| McpError::Timeout)??;
        if let Some(sid) = new_session {
            *self.session.lock().expect("lock") = Some(sid);
        }
        // Stale session: drop it and retry once without an id.
        if status == 404 && self.session.lock().expect("lock").is_some() {
            *self.session.lock().expect("lock") = None;
            return self.http_roundtrip(url, method, params);
        }
        if !(200..300).contains(&status) {
            return Err(McpError::HttpStatus(status));
        }
        if bytes.len() > MAX_HTTP_BODY_BYTES {
            return Err(McpError::Transport(format!(
                "mcp http body over {} byte cap",
                MAX_HTTP_BODY_BYTES
            )));
        }
        if content_type.contains("text/event-stream") {
            let text = parse_sse(&bytes)?;
            parse_response(&text)
        } else {
            let text = String::from_utf8(bytes)
                .map_err(|e| McpError::Io(format!("mcp http body not utf-8: {e}")))?;
            parse_response(&text)
        }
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

/// One HTTP exchange: status, optional session header, content type, body.
fn http_post(
    url: &str,
    body: &str,
    session: Option<&str>,
    timeout: Duration,
    connect: Duration,
) -> Result<(u16, Option<String>, String, Vec<u8>), McpError> {
    let mut req = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(connect)
        .build()
        .map_err(|e| McpError::Transport(e.to_string()))?
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", MCP_PROTOCOL_VERSION)
        .body(body.to_string());
    if let Some(sid) = session {
        req = req.header("Mcp-Session-Id", sid);
    }
    let resp = req.send().map_err(|e| {
        if e.is_timeout() {
            McpError::Timeout
        } else if e.is_redirect() {
            McpError::Transport(format!("mcp http redirect failed: {e}"))
        } else {
            McpError::Transport(e.to_string())
        }
    })?;
    let status = resp.status().as_u16();
    let new_session = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = resp
        .bytes()
        .map_err(|e| McpError::Transport(e.to_string()))?;
    Ok((status, new_session, content_type, bytes.to_vec()))
}

/// Take the last SSE data payload; comments and empty frames are skipped.
fn parse_sse(bytes: &[u8]) -> Result<String, McpError> {
    let text =
        std::str::from_utf8(bytes).map_err(|e| McpError::Io(format!("mcp sse not utf-8: {e}")))?;
    let mut current = String::new();
    let mut last: Option<String> = None;
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if !current.is_empty() {
                last = Some(std::mem::take(&mut current));
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(data.strip_prefix(' ').unwrap_or(data));
        }
    }
    if !current.is_empty() {
        last = Some(current);
    }
    last.ok_or_else(|| McpError::Io("mcp sse stream had no data frames".to_string()))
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
    fn error_mapping_covers_every_variant() {
        use crate::tool::ToolError;

        // Spawn / Io / Timeout / Transport / HttpStatus are Internal → Transport.
        for err in [
            McpError::Spawn("nope".to_string()),
            McpError::Io("pipe broke".to_string()),
            McpError::Timeout,
            McpError::Transport("conn reset".to_string()),
            McpError::HttpStatus(500),
        ] {
            assert_eq!(err.kind(), McpErrorKind::Internal, "{err:?}");
            let mapped = err.to_tool_error();
            assert!(
                matches!(mapped, ToolError::Transport(_)),
                "Internal must map to Transport, got: {mapped:?}"
            );
            assert!(
                mapped.to_string().contains("mcp"),
                "message preserved, got: {mapped:?}"
            );
        }

        // Invalid-request and invalid-params codes → InvalidArgs.
        for code in [-32600, -32602] {
            let err = McpError::Rpc {
                code,
                message: "bad args".to_string(),
            };
            assert_eq!(err.kind(), McpErrorKind::InvalidArgs);
            let mapped = err.to_tool_error();
            assert!(
                matches!(mapped, ToolError::InvalidArgs(ref m) if m.contains("bad args")),
                "InvalidArgs must keep the message, got: {mapped:?}"
            );
            // From impl agrees with the method.
            let via_from: ToolError = err.clone().into();
            assert_eq!(via_from, mapped);
        }

        // Server range -32099..=-32000 → ExecutionFailed → Transport.
        for code in [-32000, -32050, -32099] {
            let err = McpError::Rpc {
                code,
                message: "tool blew up".to_string(),
            };
            assert_eq!(err.kind(), McpErrorKind::ExecutionFailed);
            let mapped = err.to_tool_error();
            assert!(
                matches!(mapped, ToolError::Transport(ref m) if m.contains("tool blew up")),
                "ExecutionFailed must keep the message, got: {mapped:?}"
            );
            let via_from: ToolError = err.clone().into();
            assert_eq!(via_from, mapped);
        }

        // Other RPC codes → Internal → Transport.
        for code in [-32601, -32603, 0, 42] {
            let err = McpError::Rpc {
                code,
                message: "weird".to_string(),
            };
            assert_eq!(err.kind(), McpErrorKind::Internal);
            assert!(matches!(err.to_tool_error(), ToolError::Transport(_)));
        }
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

    #[test]
    fn connect_timeout_defaults_to_total_timeout() {
        let cfg = ServerConfig::new(
            "probe",
            McpTransport::Http {
                url: "http://127.0.0.1:9/mcp".to_string(),
            },
        );
        assert_eq!(cfg.connect_timeout_ms, None);
        assert_eq!(cfg.connect_timeout(), cfg.timeout());
        let cfg = cfg.with_connect_timeout(250);
        assert_eq!(cfg.connect_timeout(), Duration::from_millis(250));
        assert_eq!(cfg.timeout(), Duration::from_millis(10_000));
    }
}
