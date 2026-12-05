//! MCP client: server, transport, tool, call (O22 tasks 13-19).
//!
//! Real JSON-RPC 2.0 over stdio pipes or plain HTTP POST. Each call spawns
//! a fresh stdio process or HTTP request; persistent sessions land later.
//! MCP errors map to ToolError by numeric code only, never message text.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::{
    ApprovalLevel, ParamType, ParameterSchema, Tool, ToolCall, ToolError, ToolResult, ToolSchema,
};

/// How to reach one MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    /// Spawn command plus args with piped stdio, newline-delimited JSON-RPC.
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

/// One tool advertised by an MCP server.
#[derive(Debug, Clone, PartialEq)]
pub struct McpTool {
    /// Server-side tool name.
    pub name: String,
    /// Description for the model.
    pub description: String,
    /// Converted argument schema.
    pub input_schema: ToolSchema,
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

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    /// List tools via tools/list.
    pub fn list_tools(&self) -> Result<Vec<McpTool>, ToolError> {
        let res = self.roundtrip("tools/list", serde_json::json!({}))?;
        let tools = res
            .get("tools")
            .and_then(|v| v.as_array())
            .ok_or_else(|| ToolError::Internal("mcp tools/list missing tools array".to_string()))?;
        tools.iter().map(parse_mcp_tool).collect()
    }

    /// Call a tool via tools/call, decoding content blocks to text.
    pub fn call_tool(
        &self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<ToolResult, ToolError> {
        let params = serde_json::json!({"name": name, "arguments": arguments});
        let res = self.roundtrip("tools/call", params)?;
        decode_content(&res)
    }

    fn roundtrip(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ToolError> {
        match &self.config.transport {
            McpTransport::Stdio { command, args } => {
                self.stdio_roundtrip(command, args, method, params)
            }
            McpTransport::Http { url } => self.http_roundtrip(url, method, params),
        }
    }

    fn request_body(&self, id: u64, method: &str, params: serde_json::Value) -> String {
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
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ToolError> {
        let mut child = Command::new(command)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| ToolError::Internal(format!("mcp spawn failed: {e}")))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| ToolError::Internal("mcp stdio stdin unavailable".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ToolError::Internal("mcp stdio stdout unavailable".to_string()))?;
        let timeout = self.config.timeout();
        // initialize, then the real call; the fixture answers both.
        let init = self.request_body(
            self.id(),
            "initialize",
            serde_json::json!({"protocolVersion": "2024-11-05"}),
        );
        let call = self.request_body(self.id(), method, params);
        stdin
            .write_all(format!("{init}\n{call}\n").as_bytes())
            .map_err(|e| ToolError::Internal(format!("mcp stdio write failed: {e}")))?;
        drop(stdin);
        let lines = read_lines_timeout(stdout, timeout, 2);
        let lines = lines.inspect_err(|_| {
            let _ = child.kill();
        })?;
        let _ = child.wait();
        let last = lines
            .into_iter()
            .last()
            .ok_or_else(|| ToolError::Internal("mcp stdio got no response".to_string()))?;
        parse_response(&last)
    }

    fn http_roundtrip(
        &self,
        url: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ToolError> {
        let timeout = self.config.timeout();
        let body = self.request_body(self.id(), method, params);
        let url = url.to_string();
        // Own timeout via recv_timeout so a hung server maps to Timeout
        // without depending on transport-error internals.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let agent: ureq::Agent = ureq::AgentBuilder::new().timeout(timeout).build();
            let out = agent
                .post(&url)
                .set("Content-Type", "application/json")
                .send_string(&body)
                .map_err(|e| match e {
                    ureq::Error::Status(code, _) => {
                        ToolError::Internal(format!("mcp http status {code}"))
                    }
                    ureq::Error::Transport(t) => {
                        ToolError::Internal(format!("mcp http transport failed: {t}"))
                    }
                })
                .and_then(|resp| {
                    resp.into_string()
                        .map_err(|e| ToolError::Internal(format!("mcp http read failed: {e}")))
                });
            let _ = tx.send(out);
        });
        let text = rx
            .recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|_| ToolError::Timeout("mcp http timed out".to_string()))??;
        parse_response(&text)
    }
}

/// Read exactly n newline-delimited responses or time out.
fn read_lines_timeout<R: std::io::Read + Send + 'static>(
    reader: R,
    timeout: Duration,
    n: usize,
) -> Result<Vec<String>, ToolError> {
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
    rx.recv_timeout(timeout)
        .map_err(|_| ToolError::Timeout("mcp stdio read timed out".to_string()))
}

/// Split a JSON-RPC response into result or a typed error.
fn parse_response(text: &str) -> Result<serde_json::Value, ToolError> {
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| ToolError::Internal(format!("mcp bad response JSON: {e}")))?;
    if let Some(err) = v.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let message = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("mcp error")
            .to_string();
        return Err(map_rpc_error(code, message));
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| ToolError::Internal("mcp response missing result".to_string()))
}

/// Map JSON-RPC/MCP numeric codes to ToolError. Codes only, no text.
fn map_rpc_error(code: i64, message: String) -> ToolError {
    match code {
        -32700 => ToolError::Internal(message),
        -32600 | -32602 => ToolError::InvalidArgs(message),
        -32601 | -32603 => ToolError::Internal(message),
        -32099..=-32000 => ToolError::ExecutionFailed(message),
        _ => ToolError::ExecutionFailed(message),
    }
}

/// Convert one MCP tools/list entry to the registry schema subset.
fn parse_mcp_tool(v: &serde_json::Value) -> Result<McpTool, ToolError> {
    let name = v
        .get("name")
        .and_then(|n| n.as_str())
        .ok_or_else(|| ToolError::Internal("mcp tool missing name".to_string()))?;
    let description = v
        .get("description")
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .to_string();
    let schema_json = v
        .get("inputSchema")
        .cloned()
        .unwrap_or(serde_json::json!({}));
    Ok(McpTool {
        name: name.to_string(),
        description: description.clone(),
        input_schema: convert_schema(&schema_json, description)?,
    })
}

fn convert_schema(v: &serde_json::Value, description: String) -> Result<ToolSchema, ToolError> {
    let mut properties = BTreeMap::new();
    if let Some(props) = v.get("properties").and_then(|p| p.as_object()) {
        for (k, p) in props {
            let t = p
                .get("type")
                .and_then(|t| t.as_str())
                .ok_or_else(|| ToolError::Internal(format!("mcp schema param {k} missing type")))?;
            let param_type = match t {
                "string" => ParamType::String,
                "integer" => ParamType::Integer,
                "number" => ParamType::Number,
                "boolean" => ParamType::Boolean,
                "array" => ParamType::Array,
                "object" => ParamType::Object,
                _ => {
                    return Err(ToolError::Internal(format!(
                        "mcp schema param {k} has unsupported type"
                    )));
                }
            };
            let desc = p
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string();
            let allowed = p
                .get("enum")
                .and_then(|e| e.as_array())
                .cloned()
                .unwrap_or_default();
            properties.insert(
                k.clone(),
                ParameterSchema {
                    param_type,
                    description: desc,
                    allowed,
                },
            );
        }
    }
    let required = v
        .get("required")
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let additional_properties = v
        .get("additionalProperties")
        .and_then(|a| a.as_bool())
        .unwrap_or(false);
    Ok(ToolSchema {
        description,
        properties,
        required,
        additional_properties,
    })
}

/// Decode MCP content blocks to plain text.
fn decode_content(v: &serde_json::Value) -> Result<ToolResult, ToolError> {
    let blocks = v
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or_else(|| ToolError::Internal("mcp call missing content".to_string()))?;
    let mut text = String::new();
    for b in blocks {
        if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(t);
        }
    }
    Ok(ToolResult {
        output: text,
        structured: v.clone(),
        truncated: false,
    })
}

/// Registry entry backed by a discovered MCP tool.
pub struct McpToolEntry {
    client: McpClient,
    tool: McpTool,
}

impl McpToolEntry {
    /// Wrap a discovered tool with its server client.
    pub fn new(client: McpClient, tool: McpTool) -> Self {
        Self { client, tool }
    }
}

impl Tool for McpToolEntry {
    fn name(&self) -> &str {
        &self.tool.name
    }
    fn description(&self) -> &str {
        &self.tool.description
    }
    fn schema(&self) -> ToolSchema {
        self.tool.input_schema.clone()
    }
    fn approval_level(&self) -> ApprovalLevel {
        // Remote execution: always ask.
        ApprovalLevel::NeedsApproval
    }
    fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError> {
        self.client.call_tool(&call.name, call.arguments.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_codes_map_without_text() {
        assert!(matches!(
            map_rpc_error(-32602, "x".to_string()),
            ToolError::InvalidArgs(_)
        ));
        assert!(matches!(
            map_rpc_error(-32001, "x".to_string()),
            ToolError::ExecutionFailed(_)
        ));
        assert!(matches!(
            map_rpc_error(-32601, "x".to_string()),
            ToolError::Internal(_)
        ));
    }

    #[test]
    fn converts_schema_subset() {
        let tool = parse_mcp_tool(&serde_json::json!({
            "name": "echo",
            "description": "d",
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"]
            }
        }))
        .unwrap();
        assert_eq!(tool.name, "echo");
        assert!(tool
            .input_schema
            .validate(&serde_json::json!({"text": "hi"}))
            .is_ok());
    }

    #[test]
    fn rejects_unsupported_schema_type() {
        let err = parse_mcp_tool(&serde_json::json!({
            "name": "echo",
            "inputSchema": {"properties": {"x": {"type": "weird"}}}
        }))
        .unwrap_err();
        assert!(matches!(err, ToolError::Internal(_)));
    }
}
