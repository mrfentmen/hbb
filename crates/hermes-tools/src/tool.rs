//! Migration-target tool contract (O20 tasks 1-10).
//!
//! Why two traits exist: the base `ToolHandler` is the 1:1 upstream port
//! (infallible `call`, registry-owned schemas). `Tool` is the migration
//! target: fallible execution with typed errors, explicit capabilities,
//! and call ids. `HandlerAdapter` bridges them so every existing handler
//! runs unchanged behind the new trait; new tools implement `Tool`
//! directly. No lane changes required.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::Value;

use crate::registry::{ToolHandler, ToolResult as RegistryToolResult};

/// What a tool may touch. Drives the default approval mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// Pure read with no side effects.
    Read,
    /// Local write (files, session state).
    Write,
    /// Network IO.
    Network,
    /// Irreversible or wide-blast-radius action.
    Destructive,
}

/// Approval hint for the agent loop. Fail-closed: the loop denies by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// May run without prompting.
    Auto,
    /// The loop must prompt first.
    NeedsApproval,
}

impl Capability {
    /// Default approval: write, network, and destructive tools prompt.
    pub fn default_approval(self) -> Approval {
        match self {
            Capability::Read => Approval::Auto,
            Capability::Write | Capability::Network | Capability::Destructive => {
                Approval::NeedsApproval
            }
        }
    }
}

/// One model-requested tool invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Unique id for pairing calls with results.
    pub id: String,
    /// Tool name or registry alias.
    pub name: String,
    /// Arguments validated against the tool schema before execution.
    pub arguments: Value,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl ToolCall {
    /// New call with a fresh id.
    pub fn new(name: &str, arguments: Value) -> Self {
        let n = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        Self {
            id: format!("call-{n}"),
            name: name.to_string(),
            arguments,
        }
    }
}

/// Tool output: human text plus structured data and truncation metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    /// Human/model-readable text.
    pub text: String,
    /// Structured payload for programmatic consumers.
    pub data: Value,
    /// True when output was truncated to a cap.
    pub truncated: bool,
}

impl ToolResult {
    /// Plain text result.
    pub fn text(text: String) -> Self {
        Self {
            text,
            data: Value::Null,
            truncated: false,
        }
    }
}

impl From<RegistryToolResult> for ToolResult {
    fn from(r: RegistryToolResult) -> Self {
        match r {
            RegistryToolResult::Text(s) => Self::text(s),
            RegistryToolResult::Multimodal(v) => {
                let text = v
                    .get("content")
                    .and_then(|c| c.as_array())
                    .map(|blocks| {
                        let mut out = String::new();
                        for b in blocks {
                            if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
                                if !out.is_empty() {
                                    out.push('\n');
                                }
                                out.push_str(t);
                            }
                        }
                        out
                    })
                    .unwrap_or_else(|| v.to_string());
                Self {
                    text,
                    data: v,
                    truncated: false,
                }
            }
        }
    }
}

/// Typed tool failure. Callers match on variants, never message text.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ToolError {
    /// Arguments failed schema validation; execution never ran.
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    /// Approval denied the run.
    #[error("denied: {0}")]
    Denied(String),
    /// Name or alias is not registered.
    #[error("not found: {0}")]
    NotFound(String),
    /// Transport or backend failure.
    #[error("transport: {0}")]
    Transport(String),
}

/// Migration-target tool. New tools implement this; existing
/// `ToolHandler`s run behind `HandlerAdapter` unchanged.
pub trait Tool: Send + Sync {
    /// Stable registry name, e.g. "read".
    fn name(&self) -> &str;
    /// One-line description for the model and docs.
    fn description(&self) -> &str;
    /// Argument schema as JSON Schema.
    fn schema(&self) -> Value;
    /// What the tool may touch.
    fn capability(&self) -> Capability;
    /// Approval hint; defaults to the capability mapping.
    fn approval(&self) -> Approval {
        self.capability().default_approval()
    }
    /// Run the tool. Only called after schema validation passes.
    fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError>;
}

/// Adapter running any base `ToolHandler` behind the `Tool` trait.
/// Infallible handler output maps into `ToolResult`; handler panics are
/// not caught here — the registry dispatch boundary owns that policy.
pub struct HandlerAdapter {
    name: String,
    description: String,
    schema: Value,
    capability: Capability,
    handler: Arc<dyn ToolHandler>,
}

impl HandlerAdapter {
    /// Wrap a handler with its registry metadata.
    pub fn new(
        name: &str,
        description: &str,
        schema: Value,
        capability: Capability,
        handler: Arc<dyn ToolHandler>,
    ) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            schema,
            capability,
            handler,
        }
    }
}

impl Tool for HandlerAdapter {
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn schema(&self) -> Value {
        self.schema.clone()
    }
    fn capability(&self) -> Capability {
        self.capability
    }
    fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError> {
        Ok(ToolResult::from(self.handler.call(
            call.arguments.clone(),
            None,
            None,
        )))
    }
}

// Task 105: compile-time adapter coverage. Type-checked on every build,
// never run: any concrete `T: ToolHandler` must coerce into
// `HandlerAdapter::new`'s `Arc<dyn ToolHandler>` slot (so every handler —
// local, MCP, plugin — can run behind the migration adapter), and the
// adapter must satisfy the migration-target `Tool` trait (boxed return).
// A signature or trait-impl drift that breaks the wrap stops compiling.
#[allow(dead_code)]
fn _adapter_covers_every_tool_handler<T: ToolHandler + 'static>(handler: Arc<T>) -> Box<dyn Tool> {
    Box::new(HandlerAdapter::new(
        "probe",
        "probe",
        Value::Null,
        Capability::Read,
        handler,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    struct Counting {
        runs: Arc<AtomicUsize>,
        seen: std::sync::Mutex<Vec<Value>>,
        multimodal: bool,
    }

    impl ToolHandler for Counting {
        fn call(
            &self,
            args: Value,
            _task_id: Option<&str>,
            _user_task: Option<&str>,
        ) -> RegistryToolResult {
            self.runs.fetch_add(1, AtomicOrdering::SeqCst);
            self.seen.lock().expect("lock").push(args.clone());
            if self.multimodal {
                RegistryToolResult::Multimodal(serde_json::json!({"content": [{"text": "m"}]}))
            } else {
                RegistryToolResult::Text(args.to_string())
            }
        }
    }

    fn adapter(multimodal: bool, capability: Capability) -> (HandlerAdapter, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let h = Arc::new(Counting {
            runs: Arc::clone(&runs),
            seen: std::sync::Mutex::new(Vec::new()),
            multimodal,
        });
        let a = HandlerAdapter::new(
            "probe",
            "probe handler",
            serde_json::json!({"type": "object"}),
            capability,
            h,
        );
        (a, runs)
    }

    #[test]
    fn adapter_covers_trait_surface_text() {
        let (a, runs) = adapter(false, Capability::Read);
        assert_eq!(a.name(), "probe");
        assert_eq!(a.description(), "probe handler");
        assert_eq!(a.schema(), serde_json::json!({"type": "object"}));
        assert_eq!(a.capability(), Capability::Read);
        assert_eq!(a.approval(), Approval::Auto);
        let out = a
            .execute(&ToolCall::new("probe", serde_json::json!({"k": 1})))
            .expect("adapter executes");
        assert_eq!(runs.load(AtomicOrdering::SeqCst), 1);
        assert!(!out.truncated);
        assert!(out.text.contains('k'));
    }

    #[test]
    fn adapter_covers_multimodal_variant() {
        let (a, _) = adapter(true, Capability::Read);
        let out = a
            .execute(&ToolCall::new("probe", serde_json::json!({})))
            .expect("adapter executes");
        assert_eq!(out.text, "m");
        assert!(out.data.get("content").is_some());
    }

    #[test]
    fn adapter_covers_mcp_entry_verbatim() {
        use crate::mcp_client::{entry_for, McpClient, McpTool, McpTransport, ServerConfig};
        use crate::registry::ToolHandler;
        // Dummy client never connects: `new` stores config only. Stdio with
        // a missing binary fails at spawn with no network or side effects;
        // the entry surfaces it as text per the infallible contract.
        let client = Arc::new(McpClient::new(ServerConfig::new(
            "probe-server",
            McpTransport::Stdio {
                command: "/nonexistent-hermes-mcp-probe".to_string(),
                args: Vec::new(),
            },
        )));
        let tool = McpTool {
            name: "probe".to_string(),
            description: "p".to_string(),
            schema: serde_json::json!({"type": "object"}),
        };
        let entry = entry_for(&client, &tool);
        let args = serde_json::json!({"ping": 1});
        let direct = entry.call(args.clone(), None, None);
        let direct_text = match direct {
            crate::registry::ToolResult::Text(s) => s,
            crate::registry::ToolResult::Multimodal(v) => v.to_string(),
        };
        assert!(
            direct_text.starts_with("MCP error:"),
            "dummy entry must take the real failure path, got: {direct_text}"
        );
        let adapter = HandlerAdapter::new(
            "probe",
            "p",
            serde_json::json!({"type": "object"}),
            Capability::Network,
            Arc::new(entry),
        );
        assert_eq!(adapter.name(), "probe");
        assert_eq!(adapter.description(), "p");
        assert_eq!(adapter.schema(), serde_json::json!({"type": "object"}));
        let out = adapter
            .execute(&ToolCall::new("probe", args))
            .expect("adapter executes");
        assert_eq!(out.text, direct_text);
    }

    #[test]
    fn capability_maps_approval_fail_closed() {
        assert_eq!(Capability::Read.default_approval(), Approval::Auto);
        for c in [
            Capability::Write,
            Capability::Network,
            Capability::Destructive,
        ] {
            assert_eq!(c.default_approval(), Approval::NeedsApproval);
        }
    }

    // Task 108: the full capability-to-approval matrix through the
    // `Tool::approval()` default the agent loop actually consults. The
    // enum-level mapping above covers all four cells, but the trait
    // default was only pinned for `Read` (via the adapter surface test).
    #[test]
    fn approval_matrix_covers_all_capabilities_via_tool_default() {
        for (cap, want) in [
            (Capability::Read, Approval::Auto),
            (Capability::Write, Approval::NeedsApproval),
            (Capability::Network, Approval::NeedsApproval),
            (Capability::Destructive, Approval::NeedsApproval),
        ] {
            let (a, _) = adapter(false, cap);
            assert_eq!(a.capability(), cap);
            assert_eq!(a.approval(), want);
            assert_eq!(a.approval(), cap.default_approval());
        }
    }

    #[test]
    fn errors_are_typed() {
        assert!(matches!(
            ToolError::NotFound("x".to_string()),
            ToolError::NotFound(_)
        ));
        assert!(matches!(
            ToolError::Denied("x".to_string()),
            ToolError::Denied(_)
        ));
    }

    #[test]
    fn adapter_delegates_to_real_handler_verbatim() {
        let runs = Arc::new(AtomicUsize::new(0));
        let counting = Arc::new(Counting {
            runs: Arc::clone(&runs),
            seen: std::sync::Mutex::new(Vec::new()),
            multimodal: false,
        });
        let adapter = HandlerAdapter::new(
            "probe",
            "probe handler",
            serde_json::json!({"type": "object"}),
            Capability::Read,
            Arc::clone(&counting) as Arc<dyn ToolHandler>,
        );
        let args1 = serde_json::json!({"path": "a.txt", "n": 1});
        let out1 = adapter
            .execute(&ToolCall::new("probe", args1.clone()))
            .expect("adapter executes");
        assert_eq!(runs.load(AtomicOrdering::SeqCst), 1);
        assert_eq!(counting.seen.lock().expect("lock").len(), 1);
        assert_eq!(counting.seen.lock().expect("lock")[0], args1);
        assert_eq!(out1.text, args1.to_string());
        let args2 = serde_json::json!({"path": "b.txt", "nested": {"x": [1, 2]}});
        let out2 = adapter
            .execute(&ToolCall::new("probe", args2.clone()))
            .expect("adapter executes");
        assert_eq!(runs.load(AtomicOrdering::SeqCst), 2);
        assert_eq!(counting.seen.lock().expect("lock")[1], args2);
        assert_eq!(out2.text, args2.to_string());
    }

    #[test]
    fn toolcall_ids_unique_and_fields_paired() {
        let a = ToolCall::new("probe", serde_json::json!({"k": 1}));
        let b = ToolCall::new("probe", serde_json::json!({"k": 1}));
        assert_ne!(a.id, b.id);
        assert!(a.id.starts_with("call-"));
        assert_eq!(a.name, "probe");
        assert_eq!(a.arguments, serde_json::json!({"k": 1}));
    }

    #[test]
    fn toolresult_text_defaults_null_untruncated() {
        let r = ToolResult::text("hi".to_string());
        assert_eq!(r.text, "hi");
        assert_eq!(r.data, Value::Null);
        assert!(!r.truncated);
    }
}
