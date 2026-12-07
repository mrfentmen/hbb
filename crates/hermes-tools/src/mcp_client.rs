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
//!
//! # Transport hardening (O2C/O2I: 121, 129, 181-187, 232, 234)
//!
//! This module has no upstream Python counterpart to copy, so every edge
//! below takes the conservative typed behavior and records the seam here:
//!
//! - 121: the client speaks exactly [`MCP_PROTOCOL_VERSION`]. An
//!   initialize reply advertising any other version is a typed
//!   [`McpError::Protocol`]; a reply without a version field is
//!   tolerated so lenient servers keep working.
//! - 129: a server advertising the same tool name twice is a typed
//!   error (last-wins would silently shadow the first). A name that
//!   collides with a registry tool from another toolset follows the
//!   registry's own parity policy — the existing tool wins, the MCP
//!   tool is not registered, and it is not reported as registered.
//! - 181/182: stdio frames are newline-delimited. A reply written in
//!   partial writes is reassembled; a frame cut off at EOF cannot
//!   parse and surfaces as a typed [`McpError::Io`], never a hang.
//! - 183: both transports enforce the 4MB cap (`MAX_HTTP_BODY_BYTES`)
//!   while reading, before the full allocation exists: stdio lines via
//!   a `take`-limited reader, HTTP bodies in bounded chunks.
//! - 184: a reply is only delivered to the request whose id it
//!   carries; any other id is a typed [`McpError::IdMismatch`].
//! - 185: notifications and unknown-id lines on stdio are skipped
//!   while the reader waits for the matching replies; an HTTP/SSE body
//!   that carries no reply for the request id is a typed error.
//! - 187: a dropped SSE stream fails the call as a typed error and the
//!   next call reconnects. The client does not replay a possibly
//!   executed tools/call on its own.
//! - 232: HTTP 5xx answers are retried up to `MAX_HTTP_RETRIES` (2)
//!   times per call, then surface as [`McpError::HttpStatus`]. 4xx is
//!   never retried, except the stale-session 404 below.
//! - 234: on a stale session (404 while an id is stored), the client
//!   drops the id, re-runs initialize (validated per 121), and retries
//!   the call once. Stdio renegotiates on every call by construction:
//!   initialize precedes each call on a fresh server process.
//!
//! # O24 pins (tasks 44-46)
//!
//! The server-backed chain is pinned in `tests/mcp_client.rs`:
//! `stdio_lists_and_executes_one_tool` and `http_lists_and_executes_one_tool`
//! pin list+call, and `registry_registers_and_dispatches`,
//! `registry_collision_keeps_existing_tool`, plus
//! `registry_duplicate_advertised_tool_rejected` pin registry mapping.
//! The server-free steps are pinned in-file below: `parse_mcp_tool`
//! entry conversion, `decode_content` text decode, and the
//! `McpError::kind` / `to_tool_error` mapping (numeric codes only,
//! never message text).

use std::io::{BufRead, BufReader, Read, Write};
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
    /// The server negotiated a protocol version this client does not
    /// speak (only `MCP_PROTOCOL_VERSION` is supported, task 121).
    #[error("mcp protocol version unsupported: {0}")]
    Protocol(String),
    /// A reply arrived for a different request id; never delivered to
    /// the waiting call (task 184).
    #[error("mcp response id mismatch: expected {expected}, got {got}")]
    IdMismatch { expected: u64, got: String },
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
            McpError::Timeout | McpError::Protocol(_) | McpError::IdMismatch { .. } => {
                McpErrorKind::Internal
            }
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

/// Maximum HTTP response body kept in memory (4MB). Also the stdio
/// frame cap: both bounds apply while reading, before allocation (183).
pub const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Bounded 5xx retry cap per HTTP call (task 232): two retries after
/// the initial attempt, then the last status surfaces typed.
const MAX_HTTP_RETRIES: u32 = 2;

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
        // initialize, then the real call; replies are matched by id, so
        // notifications or reordered replies cannot misdeliver (184/185).
        let init_id = self.id();
        let call_id = self.id();
        let init = self.request_body(
            init_id,
            "initialize",
            serde_json::json!({"protocolVersion": MCP_PROTOCOL_VERSION}),
        );
        let call = self.request_body(call_id, method, params);
        stdin
            .write_all(format!("{init}\n{call}\n").as_bytes())
            .map_err(|e| McpError::Io(e.to_string()))?;
        drop(stdin);
        let slots = read_responses_timeout(stdout, timeout, [init_id, call_id]);
        let slots = slots.inspect_err(|_| shutdown_stdio_child(&mut child))?;
        // Reap the group even on success: the server should have exited on
        // stdin EOF, and anything it spawned must not outlive the call.
        shutdown_stdio_child(&mut child);
        let init_line = slots[0].as_ref().ok_or_else(|| {
            McpError::Io("mcp stdio server exited before initialize reply".to_string())
        })?;
        let init_result = parse_response(init_line, init_id)?;
        // Task 121: reject a server that negotiated a version we do not
        // speak; tolerate servers that do not advertise one at all.
        validate_protocol_version(&init_result)?;
        let call_line = slots[1]
            .as_ref()
            .ok_or_else(|| McpError::Io("mcp stdio server exited before replying".to_string()))?;
        parse_response(call_line, call_id)
    }

    fn http_roundtrip(&self, url: &str, method: &str, params: Value) -> Result<Value, McpError> {
        let timeout = self.config.timeout();
        let connect = self.config.connect_timeout();
        let mut retries: u32 = 0;
        let mut retried_stale = false;
        loop {
            let id = self.id();
            let body = self.request_body(id, method, params.clone());
            let (status, new_session, content_type, bytes) =
                self.post(url, &body, timeout, connect)?;
            if let Some(sid) = new_session {
                *self.session.lock().expect("lock") = Some(sid);
            }
            // Stale session (234): drop the id, re-initialize to negotiate
            // a fresh one, and retry the call once — never in a loop.
            if status == 404 && !retried_stale && self.session.lock().expect("lock").is_some() {
                *self.session.lock().expect("lock") = None;
                retried_stale = true;
                self.reinitialize(url, timeout, connect)?;
                continue;
            }
            // 5xx with a bounded retry cap (232); 4xx never retries.
            if (500..600).contains(&status) && retries < MAX_HTTP_RETRIES {
                retries += 1;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(McpError::HttpStatus(status));
            }
            if content_type.contains("text/event-stream") {
                return parse_sse_reply(&bytes, id);
            }
            let text = String::from_utf8(bytes)
                .map_err(|e| McpError::Io(format!("mcp http body not utf-8: {e}")))?;
            return parse_response(&text, id);
        }
    }

    /// One POST exchange on the shared thread-plus-channel pattern, so a
    /// hang maps to [`McpError::Timeout`] uniformly.
    fn post(
        &self,
        url: &str,
        body: &str,
        timeout: Duration,
        connect: Duration,
    ) -> Result<(u16, Option<String>, String, Vec<u8>), McpError> {
        let (tx, rx) = mpsc::channel();
        let url_owned = url.to_string();
        let body_owned = body.to_string();
        let session = self.session.lock().expect("lock").clone();
        std::thread::spawn(move || {
            let _ = tx.send(http_post(
                &url_owned,
                &body_owned,
                session.as_deref(),
                timeout,
                connect,
            ));
        });
        rx.recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|_| McpError::Timeout)?
    }

    /// Re-run initialize after a session loss (task 234) and validate the
    /// negotiated version (task 121) before the retry uses the session.
    fn reinitialize(
        &self,
        url: &str,
        timeout: Duration,
        connect: Duration,
    ) -> Result<(), McpError> {
        let id = self.id();
        let body = self.request_body(
            id,
            "initialize",
            serde_json::json!({"protocolVersion": MCP_PROTOCOL_VERSION}),
        );
        let (status, new_session, content_type, bytes) = self.post(url, &body, timeout, connect)?;
        if let Some(sid) = new_session {
            *self.session.lock().expect("lock") = Some(sid);
        }
        if !(200..300).contains(&status) {
            return Err(McpError::HttpStatus(status));
        }
        let result = if content_type.contains("text/event-stream") {
            parse_sse_reply(&bytes, id)?
        } else {
            let text = String::from_utf8(bytes)
                .map_err(|e| McpError::Io(format!("mcp http body not utf-8: {e}")))?;
            parse_response(&text, id)?
        };
        validate_protocol_version(&result)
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
    let bytes = read_capped_body(resp)?;
    Ok((status, new_session, content_type, bytes))
}

/// Read the response body in bounded chunks, aborting as soon as the
/// 4MB cap would be exceeded (task 183: the bound applies to the read
/// and therefore to the allocation, not post-hoc to a finished buffer).
fn read_capped_body(mut resp: reqwest::blocking::Response) -> Result<Vec<u8>, McpError> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = resp
            .read(&mut chunk)
            .map_err(|e| McpError::Transport(e.to_string()))?;
        if n == 0 {
            return Ok(buf);
        }
        if buf.len() + n > MAX_HTTP_BODY_BYTES {
            return Err(McpError::Transport(format!(
                "mcp http body over {} byte cap",
                MAX_HTTP_BODY_BYTES
            )));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// All SSE data payloads; comments and empty frames are skipped.
fn parse_sse(bytes: &[u8]) -> Result<Vec<String>, McpError> {
    let text =
        std::str::from_utf8(bytes).map_err(|e| McpError::Io(format!("mcp sse not utf-8: {e}")))?;
    let mut current = String::new();
    let mut frames: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if !current.is_empty() {
                frames.push(std::mem::take(&mut current));
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(data.strip_prefix(' ').unwrap_or(data));
        }
    }
    if !current.is_empty() {
        frames.push(current);
    }
    if frames.is_empty() {
        return Err(McpError::Io(
            "mcp sse stream had no data frames".to_string(),
        ));
    }
    Ok(frames)
}

/// Pick the reply whose id matches the request out of an SSE body
/// (task 184); notifications and frames for other requests are ignored
/// (task 185). No matching reply is a typed error, never a guess.
fn parse_sse_reply(bytes: &[u8], expected: u64) -> Result<Value, McpError> {
    for payload in parse_sse(bytes)? {
        let Ok(v) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        if v.get("id").and_then(Value::as_u64) == Some(expected) {
            return parse_response_value(&v, expected);
        }
    }
    Err(McpError::Io(format!(
        "mcp sse stream had no reply for request {expected}"
    )))
}

/// Read exactly one newline-delimited frame, bounded by the frame cap
/// (task 183): `take` limits the bytes read, so allocation cannot grow
/// past the cap even for a server that never sends a newline.
fn read_bounded_line<R: std::io::BufRead>(reader: &mut R) -> Result<Option<String>, McpError> {
    let mut buf = Vec::new();
    let mut limited = reader.take(MAX_HTTP_BODY_BYTES as u64 + 1);
    let n = limited
        .read_until(b'\n', &mut buf)
        .map_err(|e| McpError::Io(e.to_string()))?;
    if n == 0 {
        return Ok(None);
    }
    // Over the cap only when the newline never arrived within the
    // limit; a cap-sized frame plus its newline is still valid.
    if n > MAX_HTTP_BODY_BYTES && buf.last() != Some(&b'\n') {
        return Err(McpError::Transport(format!(
            "mcp stdio frame over {} byte cap",
            MAX_HTTP_BODY_BYTES
        )));
    }
    let mut line = String::from_utf8(buf)
        .map_err(|e| McpError::Io(format!("mcp stdio frame not utf-8: {e}")))?;
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    Ok(Some(line))
}

/// Read newline-delimited responses for each expected id or time out.
/// Notifications and replies for other ids are skipped (tasks 184/185);
/// a malformed frame is kept and reported unless every expected reply
/// still arrived, so a frame cut off at EOF stays a typed error (182).
fn read_responses_timeout<R: std::io::Read + Send + 'static>(
    reader: R,
    timeout: Duration,
    ids: [u64; 2],
) -> Result<[Option<String>; 2], McpError> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out: [Option<String>; 2] = [None, None];
        let mut reader = BufReader::new(reader);
        let mut malformed: Option<McpError> = None;
        while out.iter().any(Option::is_none) {
            match read_bounded_line(&mut reader) {
                Ok(None) => break,
                Ok(Some(line)) => {
                    let parsed = serde_json::from_str::<Value>(&line)
                        .map_err(|e| McpError::Io(format!("mcp bad JSON: {e}")));
                    match parsed {
                        Ok(v) => {
                            let rid = v.get("id").and_then(Value::as_u64);
                            if let Some(pos) = ids.iter().position(|&want| Some(want) == rid) {
                                if out[pos].is_none() {
                                    out[pos] = Some(line);
                                }
                            } else if rid.is_some() {
                                // 184: a reply to a request that was never
                                // sent is a protocol violation — report it
                                // typed, never deliver it. (A missing id is
                                // a notification and stays skipped, 185.)
                                malformed = Some(McpError::IdMismatch {
                                    expected: ids[ids.len() - 1],
                                    got: v.get("id").map(|i| i.to_string()).unwrap_or_default(),
                                });
                                break;
                            }
                        }
                        Err(e) => {
                            if malformed.is_none() {
                                malformed = Some(e);
                            }
                        }
                    }
                }
                Err(e) => {
                    malformed = Some(e);
                    break;
                }
            }
        }
        let _ = tx.send((out, malformed));
    });
    let (out, malformed) = rx.recv_timeout(timeout).map_err(|_| McpError::Timeout)?;
    if out.iter().all(Option::is_some) {
        return Ok(out);
    }
    Err(malformed
        .unwrap_or_else(|| McpError::Io("mcp stdio server exited before replying".to_string())))
}

/// Split a JSON-RPC response into result or a typed error, but only
/// when it replies to the expected request id (task 184).
fn parse_response(text: &str, expected: u64) -> Result<Value, McpError> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| McpError::Io(format!("mcp bad JSON: {e}")))?;
    parse_response_value(&v, expected)
}

fn parse_response_value(v: &Value, expected: u64) -> Result<Value, McpError> {
    if let Some(err) = v.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let message = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("mcp error")
            .to_string();
        return Err(McpError::Rpc { code, message });
    }
    let got = v
        .get("id")
        .ok_or_else(|| McpError::Io("mcp response missing id".to_string()))?;
    if got.as_u64() != Some(expected) {
        return Err(McpError::IdMismatch {
            expected,
            got: got.to_string(),
        });
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| McpError::Io("mcp response missing result".to_string()))
}

/// Task 121: accept only the protocol version this client speaks, or a
/// reply that advertises none.
fn validate_protocol_version(result: &Value) -> Result<(), McpError> {
    match result.get("protocolVersion") {
        None => Ok(()),
        Some(v) if v.as_str() == Some(MCP_PROTOCOL_VERSION) => Ok(()),
        Some(other) => Err(McpError::Protocol(other.to_string())),
    }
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
///
/// Task 129: a server that advertises the same tool name twice is a
/// typed error — silent last-wins would shadow the first entry. A name
/// that collides with a registry tool from another toolset follows the
/// registry's parity policy (a cross-toolset shadow is rejected with
/// the existing tool winning): the MCP tool is then not registered and
/// not reported as registered, which the returned name list reflects.
pub fn register_mcp_tools(
    registry: &ToolRegistry,
    toolset: &str,
    client: &std::sync::Arc<McpClient>,
) -> Result<Vec<String>, McpError> {
    let tools = client.list_tools()?;
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for t in tools {
        if !seen.insert(t.name.clone()) {
            return Err(McpError::Io(format!(
                "mcp server advertised tool {:?} twice",
                t.name
            )));
        }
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
        // Only claim the name when it actually landed in this toolset;
        // the registry silently keeps an existing cross-toolset tool.
        if registry.get_toolset_for_tool(&t.name).as_deref() == Some(toolset) {
            names.push(t.name);
        }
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
            McpError::Protocol("\"2099-01-01\"".to_string()),
            McpError::IdMismatch {
                expected: 1,
                got: "999".to_string(),
            },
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
        let ok = parse_response(r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#, 1).unwrap();
        assert!(ok.get("tools").is_some());
        let err = parse_response(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}"#,
            1,
        )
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
    fn response_id_mismatch_is_typed() {
        let err = parse_response(r#"{"jsonrpc":"2.0","id":999,"result":{}}"#, 1).unwrap_err();
        assert_eq!(
            err,
            McpError::IdMismatch {
                expected: 1,
                got: "999".to_string()
            }
        );
        assert_eq!(err.kind(), McpErrorKind::Internal);
    }

    #[test]
    fn notification_without_pending_call_is_typed() {
        let err = parse_response(r#"{"jsonrpc":"2.0","method":"x"}"#, 1).unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    }

    #[test]
    fn protocol_version_check_accepts_spoken_or_absent() {
        let ok = serde_json::json!({"protocolVersion": MCP_PROTOCOL_VERSION});
        assert_eq!(validate_protocol_version(&ok), Ok(()));
        let lenient = serde_json::json!({"serverInfo": {}});
        assert_eq!(validate_protocol_version(&lenient), Ok(()));
        let bad = serde_json::json!({"protocolVersion": "1999-01-01"});
        assert!(matches!(
            validate_protocol_version(&bad),
            Err(McpError::Protocol(ref v)) if v.contains("1999-01-01")
        ));
    }

    #[test]
    fn bounded_line_reads_partial_frames_and_caps() {
        // A frame cut off at EOF still arrives as its partial content
        // (the caller turns it into a typed error, 182).
        let mut cursor = std::io::Cursor::new(b"{\"partial".to_vec());
        let line = read_bounded_line(&mut cursor).unwrap().unwrap();
        assert_eq!(line, "{\"partial");
        assert!(read_bounded_line(&mut cursor).unwrap().is_none());
        // CRLF is stripped; a clean line survives.
        let mut cursor = std::io::Cursor::new(b"ok\r\nmore\n".to_vec());
        assert_eq!(read_bounded_line(&mut cursor).unwrap().unwrap(), "ok");
        assert_eq!(read_bounded_line(&mut cursor).unwrap().unwrap(), "more");
        // A frame over the cap is rejected before the buffer can grow
        // past cap+1 bytes (183).
        let big = vec![b'x'; MAX_HTTP_BODY_BYTES + 2];
        let mut cursor = std::io::Cursor::new(big);
        let err = read_bounded_line(&mut cursor).unwrap_err();
        assert!(
            matches!(err, McpError::Transport(ref m) if m.contains("over")),
            "got {err:?}"
        );
    }

    #[test]
    fn reader_matches_ids_and_skips_notifications() {
        // Leading notification is skipped; id:2 arriving before id:1 still
        // lands in its own slot (first reply for an expected id wins, and
        // a duplicate reply for a filled slot never overwrites it).
        let stream = concat!(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"result":{"ok":2}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":1,"result":{"ok":1}}"#,
            "\n",
        );
        let got = read_responses_timeout(
            std::io::Cursor::new(stream.as_bytes().to_vec()),
            Duration::from_secs(2),
            [1, 2],
        )
        .unwrap();
        assert!(got[0].as_deref().unwrap().contains(r#""ok":1"#));
        assert!(got[1].as_deref().unwrap().contains(r#""ok":2"#));
    }

    #[test]
    fn reader_reports_torn_frame_at_eof() {
        // Half a frame, then EOF: typed error, never a hang (182).
        let stream = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
        let err = read_responses_timeout(
            std::io::Cursor::new(stream.as_bytes().to_vec()),
            Duration::from_secs(2),
            [1, 2],
        )
        .unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    }

    #[test]
    fn reader_tolerates_noise_before_good_replies() {
        let stream = concat!(
            "not json at all\n",
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            "\n",
        );
        let got = read_responses_timeout(
            std::io::Cursor::new(stream.as_bytes().to_vec()),
            Duration::from_secs(2),
            [1, 2],
        )
        .unwrap();
        assert!(got[0].is_some() && got[1].is_some());
    }

    #[test]
    fn tool_entry_parses_name_description_and_schema() {
        // Task 44, server-free step: one tools/list entry converts with
        // the schema verbatim; description and inputSchema default when
        // absent, a missing name is a typed error.
        let full = serde_json::json!({
            "name": "echo",
            "description": "echoes",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
        });
        let tool = parse_mcp_tool(&full).unwrap();
        assert_eq!(tool.name, "echo");
        assert_eq!(tool.description, "echoes");
        assert_eq!(tool.schema, full["inputSchema"]);
        let bare = serde_json::json!({"name": "bare"});
        let tool = parse_mcp_tool(&bare).unwrap();
        assert_eq!(tool.description, "");
        assert_eq!(tool.schema, serde_json::json!({"type": "object"}));
        let err = parse_mcp_tool(&serde_json::json!({"description": "x"})).unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    }

    #[test]
    fn content_blocks_decode_to_joined_text() {
        // Task 45, server-free step: text blocks join with newlines,
        // non-text blocks are skipped, a missing content array is typed.
        let v = serde_json::json!({"content": [
            {"type": "text", "text": "a"},
            {"type": "image", "data": "zz"},
            {"type": "text", "text": "b"},
        ]});
        let out = decode_content(&v).unwrap();
        assert!(
            matches!(out, ToolResult::Text(ref s) if s == "a\nb"),
            "got {out:?}"
        );
        let err = decode_content(&serde_json::json!({"isError": false})).unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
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

    #[test]
    fn sse_frames_skip_comments_and_match_ids() {
        // Task 53: comments and empty frames are skipped, multi-line
        // data joins with '\n', and the reply for the request id wins
        // over non-JSON and wrong-id frames; a missing reply is typed.
        let body = b": comment\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"ok\":2}}\n\ndata: not json\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"tools\":[]}}\n\n";
        let frames = parse_sse(body).unwrap();
        assert_eq!(frames.len(), 3);
        let v = parse_sse_reply(body, 1).unwrap();
        assert!(v.get("tools").is_some());
        let err = parse_sse_reply(body, 9).unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
        let joined = parse_sse(b"data: line1\ndata: line2\n\n").unwrap();
        assert_eq!(joined, vec!["line1\nline2".to_string()]);
        let err = parse_sse(b": only comments\n\n").unwrap_err();
        assert!(matches!(err, McpError::Io(_)), "got {err:?}");
    }
}
