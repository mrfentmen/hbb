//! Tool contract for hbb (O20 tasks 1-4).
//!
//! Owned by OpenCode-2. OpenCode-1 owns the local tool implementations
//! (terminal/read/write/edit/search/todo) and registers them here once
//! they exist. This crate defines the trait only; it never stubs them.

pub mod browser;
pub mod mcp;
pub mod registry;
pub mod schema;
pub mod skill;
pub mod web;

pub use mcp::{McpClient, McpTool, McpToolEntry, McpTransport, ServerConfig};
pub use registry::Registry;
pub use schema::{ParamType, ParameterSchema, ToolSchema};
pub use skill::{delegation_schema, list_skills, load_skill, skill_tool_schema};

/// One model-requested tool invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Tool name or registered alias.
    pub name: String,
    /// Model-supplied arguments, validated before execution.
    pub arguments: serde_json::Value,
    /// Session id for enablement checks. None means default session.
    pub session_id: Option<String>,
}

impl ToolCall {
    /// New call with object arguments.
    pub fn new(name: &str, arguments: serde_json::Value) -> Self {
        Self {
            name: name.to_string(),
            arguments,
            session_id: None,
        }
    }
}

/// Tool output returned to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    /// Human/model-readable text, already capped and sanitized by the impl.
    pub output: String,
    /// Structured payload for programmatic consumers.
    pub structured: serde_json::Value,
    /// True when output was truncated to the cap.
    pub truncated: bool,
}

impl ToolResult {
    /// Plain text result.
    pub fn text(output: String) -> Self {
        Self {
            output,
            structured: serde_json::Value::Null,
            truncated: false,
        }
    }
}

/// Typed tool failure. No string matching by callers.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolError {
    /// Name or alias is not registered.
    UnknownTool(String),
    /// Arguments failed schema validation; execution never ran.
    InvalidArgs(String),
    /// Tool ran and failed.
    ExecutionFailed(String),
    /// Tool exceeded its time budget.
    Timeout(String),
    /// Approval denied the run.
    Denied(String),
    /// Unexpected internal failure (config, IO setup). Never a mock path.
    Internal(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::UnknownTool(n) => write!(f, "unknown tool: {n}"),
            ToolError::InvalidArgs(e) => write!(f, "invalid arguments: {e}"),
            ToolError::ExecutionFailed(e) => write!(f, "execution failed: {e}"),
            ToolError::Timeout(e) => write!(f, "timed out: {e}"),
            ToolError::Denied(e) => write!(f, "denied: {e}"),
            ToolError::Internal(e) => write!(f, "internal error: {e}"),
        }
    }
}

impl std::error::Error for ToolError {}

/// Approval hint for the agent loop. Fail-closed: loop denies by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalLevel {
    /// Pure read with no side effects.
    ReadOnly,
    /// Any write, network, or exec. Loop must prompt.
    NeedsApproval,
}

impl ApprovalLevel {
    /// True when the loop must ask before running.
    pub fn requires_approval(self) -> bool {
        matches!(self, ApprovalLevel::NeedsApproval)
    }
}

/// Byte cap for rendered tool output. The loop and CLIs share it so model
/// context stays bounded. stdout/stderr split and ANSI policy live in the
/// CLI crate; this only bounds and sanitizes the model-facing text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderCaps {
    /// Maximum bytes of rendered text. Truncation marks the cut.
    pub max_bytes: usize,
}

impl Default for RenderCaps {
    fn default() -> Self {
        Self { max_bytes: 4096 }
    }
}

/// Render a tool result for the model: strip control characters except
/// newline and tab, then cap to max_bytes. Never returns raw JSON.
pub fn render_output(result: &ToolResult, caps: &RenderCaps) -> String {
    let mut clean = String::with_capacity(result.output.len().min(caps.max_bytes));
    for ch in result.output.chars() {
        if ch.is_control() && ch != '\n' && ch != '\t' {
            clean.push('\u{FFFD}');
        } else {
            clean.push(ch);
        }
        if clean.len() >= caps.max_bytes {
            break;
        }
    }
    let mut end = caps.max_bytes.min(clean.len());
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    let mut out: String = clean[..end].to_string();
    if result.output.len() > out.len() || result.truncated {
        out.push_str("\n[truncated]");
    }
    out
}

/// Tool implemented by OpenCode-1 (local) or MCP (O22). Sync to keep the
/// contract dependency-free; the loop wraps blocking runs as needed.
pub trait Tool: Send + Sync {
    /// Stable registry name, e.g. "read". Lowercase ASCII, no spaces.
    fn name(&self) -> &str;
    /// One-line description for the model and docs.
    fn description(&self) -> &str;
    /// Argument schema. Invalid args fail before execute().
    fn schema(&self) -> ToolSchema;
    /// Approval hint consumed by the loop; deny-by-default stays in loop.
    fn approval_level(&self) -> ApprovalLevel;
    /// Run the tool. Called only after schema validation passes.
    fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError>;
}
