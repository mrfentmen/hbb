//! Tool registry with alias resolution (O20 tasks 5-6).
//!
//! Generic over any impl of the Tool trait. OpenCode-1 tool modules
//! register here once they merge; this crate never defines their behavior.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::{ApprovalLevel, Tool, ToolCall, ToolError, ToolResult};

/// Named tool store. Names and aliases resolve in sorted, stable order.
#[derive(Default)]
pub struct Registry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
    aliases: BTreeMap<String, String>,
}

impl Registry {
    /// Empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one tool. Duplicate names are a typed error, not a replace.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), ToolError> {
        let name = tool.name().to_string();
        if name.is_empty() || name.contains(' ') {
            return Err(ToolError::InvalidArgs(format!(
                "tool name must be non-empty without spaces: {name:?}"
            )));
        }
        if self.tools.contains_key(&name) || self.aliases.contains_key(&name) {
            return Err(ToolError::InvalidArgs(format!(
                "tool already registered: {name}"
            )));
        }
        self.tools.insert(name, tool);
        Ok(())
    }

    /// Register an alias for an existing tool. Unknown targets fail typed.
    pub fn register_alias(&mut self, alias: &str, target: &str) -> Result<(), ToolError> {
        if alias.is_empty() || alias.contains(' ') {
            return Err(ToolError::InvalidArgs(format!(
                "alias must be non-empty without spaces: {alias:?}"
            )));
        }
        if !self.tools.contains_key(target) {
            return Err(ToolError::UnknownTool(target.to_string()));
        }
        if self.tools.contains_key(alias) || self.aliases.contains_key(alias) {
            return Err(ToolError::InvalidArgs(format!(
                "alias already registered: {alias}"
            )));
        }
        if alias == target {
            return Err(ToolError::InvalidArgs(
                "alias must differ from target".to_string(),
            ));
        }
        self.aliases.insert(alias.to_string(), target.to_string());
        Ok(())
    }

    /// Resolve a name or alias to the canonical tool name.
    pub fn resolve_name(&self, name: &str) -> Result<String, ToolError> {
        if self.tools.contains_key(name) {
            return Ok(name.to_string());
        }
        if let Some(t) = self.aliases.get(name) {
            return Ok(t.clone());
        }
        Err(ToolError::UnknownTool(name.to_string()))
    }

    /// Get a tool by name or alias. Unknown names are typed errors.
    pub fn get(&self, name: &str) -> Result<Arc<dyn Tool>, ToolError> {
        let canonical = self.resolve_name(name)?;
        self.tools
            .get(&canonical)
            .cloned()
            .ok_or_else(|| ToolError::UnknownTool(name.to_string()))
    }

    /// Sorted tool names available to the model.
    pub fn list(&self) -> Vec<String> {
        self.tools.keys().cloned().collect()
    }

    /// Approval hint for a name or alias without running it.
    pub fn approval_for(&self, name: &str) -> Result<ApprovalLevel, ToolError> {
        Ok(self.get(name)?.approval_level())
    }

    /// Validate args against the tool schema, then execute.
    /// Invalid args never reach the implementation.
    pub fn call(&self, call: &ToolCall) -> Result<ToolResult, ToolError> {
        let tool = self.get(&call.name)?;
        let schema = tool.schema();
        schema
            .validate(&call.arguments)
            .map_err(ToolError::InvalidArgs)?;
        tool.execute(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::ParameterSchema;
    use crate::ToolSchema;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Echo {
        runs: Arc<AtomicUsize>,
    }

    impl Tool for Echo {
        fn name(&self) -> &str {
            "echo_test"
        }
        fn description(&self) -> &str {
            "test echo"
        }
        fn schema(&self) -> ToolSchema {
            let mut properties = BTreeMap::new();
            properties.insert("text".to_string(), ParameterSchema::string("text"));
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
            self.runs.fetch_add(1, Ordering::SeqCst);
            let t = call
                .arguments
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok(ToolResult::text(t.to_string()))
        }
    }

    fn registry() -> (Registry, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut r = Registry::new();
        r.register(Arc::new(Echo { runs: runs.clone() }) as Arc<dyn Tool>)
            .unwrap();
        (r, runs)
    }

    #[test]
    fn lists_registered_tool() {
        let (r, _) = registry();
        assert_eq!(r.list(), vec!["echo_test".to_string()]);
    }

    #[test]
    fn unknown_name_is_typed() {
        let (r, _) = registry();
        assert!(matches!(r.get("nope"), Err(ToolError::UnknownTool(_))));
    }

    #[test]
    fn invalid_args_fail_before_execute() {
        let (r, runs) = registry();
        let call = ToolCall::new("echo_test", serde_json::json!({}));
        let err = r.call(&call).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(_)));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn valid_call_runs() {
        let (r, runs) = registry();
        let call = ToolCall::new("echo_test", serde_json::json!({"text": "hi"}));
        let out = r.call(&call).unwrap();
        assert_eq!(out.output, "hi");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn alias_resolves_and_unknown_alias_fails() {
        let (mut r, _) = registry();
        r.register_alias("say", "echo_test").unwrap();
        assert_eq!(r.resolve_name("say").unwrap(), "echo_test");
        let call = ToolCall::new("say", serde_json::json!({"text": "yo"}));
        assert_eq!(r.call(&call).unwrap().output, "yo");
        assert!(matches!(r.get("missing"), Err(ToolError::UnknownTool(_))));
    }

    #[test]
    fn duplicate_and_bad_names_rejected() {
        let (mut r, runs) = registry();
        let dup = r.register(Arc::new(Echo { runs }) as Arc<dyn Tool>);
        assert!(matches!(dup.unwrap_err(), ToolError::InvalidArgs(_)));
        assert!(matches!(
            r.register_alias("say", "missing_tool").unwrap_err(),
            ToolError::UnknownTool(_)
        ));
    }
}
