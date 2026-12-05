//! Toolset distributions and per-session enablement (O21 tasks 7-12).
//!
//! A toolset is data: a named list of registry tool names plus a
//! description. This crate never implements tools and never invents names:
//! the M1 list matches SPEC section 13 exactly. Real M1 tool registration
//! stays blocked until OpenCode-1 merges its implementations.

use std::collections::BTreeSet;

use hermes_tools::{Registry, ToolCall, ToolError, ToolResult};
use serde::{Deserialize, Serialize};

/// M1 toolset name.
pub const M1_TOOLSET_NAME: &str = "m1";

/// M1 tool names per SPEC section 13. No others.
pub const M1_TOOLS: [&str; 6] = ["terminal", "read", "write", "edit", "search", "todo"];

/// Named distribution of tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toolset {
    /// Stable name, e.g. "m1".
    pub name: String,
    /// Description shown to the model and in docs.
    pub description: String,
    /// Registry tool names in advertised order.
    pub tools: Vec<String>,
}

impl Toolset {
    /// Parse and validate a toolset from real JSON data.
    /// Every referenced tool must resolve in the registry; unknown names
    /// are a typed error, never a silent drop.
    pub fn load_json(json: &str, registry: &Registry) -> Result<Self, ToolError> {
        let ts: Toolset = serde_json::from_str(json)
            .map_err(|e| ToolError::InvalidArgs(format!("bad toolset JSON: {e}")))?;
        if ts.name.is_empty() {
            return Err(ToolError::InvalidArgs("toolset name is empty".to_string()));
        }
        for t in &ts.tools {
            registry.resolve_name(t)?;
        }
        Ok(ts)
    }

    /// Tool names in advertised order.
    pub fn tools(&self) -> &[String] {
        &self.tools
    }
}

/// M1 distribution parsed from the embedded real data file.
pub fn m1_toolset() -> Toolset {
    let ts: Toolset = serde_json::from_str(include_str!("data/m1.json")).expect("m1.json is valid");
    debug_assert_eq!(ts.name, M1_TOOLSET_NAME);
    ts
}

/// Per-session enable/disable overlay. Default is deny: a tool runs only
/// when it is in the enabled set and not in the disabled set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionScope {
    enabled: BTreeSet<String>,
    disabled: BTreeSet<String>,
}

impl SessionScope {
    /// Scope with exactly the given tools enabled.
    pub fn with_enabled(names: impl IntoIterator<Item = String>) -> Self {
        Self {
            enabled: names.into_iter().collect(),
            disabled: BTreeSet::new(),
        }
    }

    /// Enable one tool for the session.
    pub fn enable(&mut self, name: &str) {
        self.disabled.remove(name);
        self.enabled.insert(name.to_string());
    }

    /// Disable one tool for the session.
    pub fn disable(&mut self, name: &str) {
        self.enabled.remove(name);
        self.disabled.insert(name.to_string());
    }

    /// True only when enabled and not disabled.
    pub fn is_enabled(&self, name: &str) -> bool {
        self.enabled.contains(name) && !self.disabled.contains(name)
    }

    /// Enabled tool names in stable order.
    pub fn list_enabled(&self) -> Vec<String> {
        self.enabled.iter().cloned().collect()
    }
}

/// Call through the registry only when the session scope allows it.
/// Disabled tools return Denied and never execute. No silent fallback.
pub fn call_enabled(
    registry: &Registry,
    scope: &SessionScope,
    call: &ToolCall,
) -> Result<ToolResult, ToolError> {
    let canonical = registry.resolve_name(&call.name)?;
    if !scope.is_enabled(&canonical) {
        return Err(ToolError::Denied(format!(
            "tool is not enabled for this session: {canonical}"
        )));
    }
    registry.call(&ToolCall {
        name: canonical,
        arguments: call.arguments.clone(),
        session_id: call.session_id.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_tools::{ApprovalLevel, Tool, ToolSchema};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    struct Echo;

    impl Tool for Echo {
        fn name(&self) -> &str {
            "echo_test"
        }
        fn description(&self) -> &str {
            "test echo"
        }
        fn schema(&self) -> ToolSchema {
            let mut properties = BTreeMap::new();
            properties.insert(
                "text".to_string(),
                hermes_tools::ParameterSchema::string("text"),
            );
            ToolSchema {
                description: self.description().to_string(),
                properties,
                required: vec!["text".to_string()],
                additional_properties: false,
            }
        }
        fn approval_level(&self) -> ApprovalLevel {
            ApprovalLevel::ReadOnly
        }
        fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError> {
            let t = call
                .arguments
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok(ToolResult::text(t.to_string()))
        }
    }

    struct Other;

    impl Tool for Other {
        fn name(&self) -> &str {
            "other_test"
        }
        fn description(&self) -> &str {
            "second test tool"
        }
        fn schema(&self) -> ToolSchema {
            ToolSchema::empty()
        }
        fn approval_level(&self) -> ApprovalLevel {
            ApprovalLevel::NeedsApproval
        }
        fn execute(&self, _call: &ToolCall) -> Result<ToolResult, ToolError> {
            Ok(ToolResult::text("other".to_string()))
        }
    }

    fn registry() -> Registry {
        let mut r = Registry::new();
        r.register(Arc::new(Echo) as Arc<dyn Tool>).unwrap();
        r.register(Arc::new(Other) as Arc<dyn Tool>).unwrap();
        r
    }

    #[test]
    fn m1_data_matches_spec() {
        let ts = m1_toolset();
        assert_eq!(ts.name, "m1");
        let names: Vec<&str> = ts.tools.iter().map(|s| s.as_str()).collect();
        assert_eq!(names, M1_TOOLS);
        assert!(!ts.description.is_empty());
    }

    #[test]
    fn load_rejects_unknown_tool() {
        let r = registry();
        let err = Toolset::load_json(
            r#"{"name": "bad", "description": "x", "tools": ["echo_test", "nope"]}"#,
            &r,
        )
        .unwrap_err();
        assert!(matches!(err, ToolError::UnknownTool(_)));
    }

    #[test]
    fn load_accepts_known_tools() {
        let r = registry();
        let ts = Toolset::load_json(
            r#"{"name": "t", "description": "x", "tools": ["echo_test", "other_test"]}"#,
            &r,
        )
        .unwrap();
        assert_eq!(ts.tools.len(), 2);
    }

    #[test]
    fn enable_disable_scope() {
        let mut s = SessionScope::with_enabled(["echo_test".to_string()]);
        assert!(s.is_enabled("echo_test"));
        assert!(!s.is_enabled("other_test"));
        s.enable("other_test");
        assert!(s.is_enabled("other_test"));
        s.disable("echo_test");
        assert!(!s.is_enabled("echo_test"));
        assert_eq!(s.list_enabled(), vec!["other_test".to_string()]);
    }

    #[test]
    fn disabled_tool_never_runs() {
        let r = registry();
        let s = SessionScope::with_enabled(["echo_test".to_string()]);
        let denied = ToolCall::new("other_test", serde_json::json!({}));
        let err = call_enabled(&r, &s, &denied).unwrap_err();
        assert!(matches!(err, ToolError::Denied(_)));
        let ok = ToolCall::new("echo_test", serde_json::json!({"text": "hi"}));
        assert_eq!(call_enabled(&r, &s, &ok).unwrap().output, "hi");
    }

    #[test]
    fn unknown_name_stays_typed_through_scope() {
        let r = registry();
        let s = SessionScope::with_enabled(["echo_test".to_string()]);
        let call = ToolCall::new("missing", serde_json::json!({}));
        assert!(matches!(
            call_enabled(&r, &s, &call),
            Err(ToolError::UnknownTool(_))
        ));
    }
}
