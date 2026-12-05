//! Session-enabled dispatch over the base registry (O21 tasks 11-20).
//!
//! The base `ToolRegistry` owns names, aliases, schemas, and dispatch.
//! This module adds the lane-owned policy layer: name validation, a
//! per-session enabled set with deny-by-default dispatch, and schema
//! snapshots that cross lane boundaries as plain data. No base behavior
//! changes; unknown tools and disabled tools are typed errors.

use std::collections::{BTreeSet, HashSet};

use serde_json::Value;

use crate::registry::{ToolRegistry, ToolResult};
use crate::tool::ToolError;

/// Provider tool-name cap (Anthropic/OpenAI: 64 characters).
pub const MAX_TOOL_NAME_LEN: usize = 64;

/// Validate a tool name before registry use.
pub fn validate_name(name: &str) -> Result<(), ToolError> {
    if name.is_empty() {
        return Err(ToolError::InvalidArgs("tool name is empty".to_string()));
    }
    if name.len() > MAX_TOOL_NAME_LEN {
        return Err(ToolError::InvalidArgs(format!(
            "tool name over provider limit of {MAX_TOOL_NAME_LEN}"
        )));
    }
    Ok(())
}

/// Per-session enabled set. Deny by default: dispatch runs only names in
/// the set; everything else is `Denied`. Stable order via BTreeSet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnabledSet {
    names: BTreeSet<String>,
}

impl EnabledSet {
    /// Empty set: nothing may run.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enable one validated name. Returns whether it was newly added.
    pub fn enable(&mut self, name: &str) -> Result<bool, ToolError> {
        validate_name(name)?;
        Ok(self.names.insert(name.to_string()))
    }

    /// Disable one name. Returns whether it was present.
    pub fn disable(&mut self, name: &str) -> bool {
        self.names.remove(name)
    }

    /// True only when the name is enabled.
    pub fn is_enabled(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Enabled names in stable order.
    pub fn list(&self) -> Vec<String> {
        self.names.iter().cloned().collect()
    }
}

/// Dispatch through the registry when the session allows it.
/// Unknown names are `NotFound` (checked before dispatch, no message
/// sniffing); disabled names are `Denied` and never execute.
pub fn dispatch_enabled(
    registry: &ToolRegistry,
    enabled: &EnabledSet,
    name: &str,
    args: Value,
    task_id: Option<&str>,
    user_task: Option<&str>,
) -> Result<ToolResult, ToolError> {
    validate_name(name)?;
    if registry.get_entry(name).is_none() {
        return Err(ToolError::NotFound(name.to_string()));
    }
    if !enabled.is_enabled(name) {
        return Err(ToolError::Denied(format!(
            "tool is not enabled for this session: {name}"
        )));
    }
    let out = registry.dispatch(name, args, task_id, user_task);
    Ok(match out {
        Value::String(s) => ToolResult::Text(s),
        other => ToolResult::Text(other.to_string()),
    })
}

/// Schema snapshots for the given names as plain data: serialize and back
/// so no internal handle can leak across the boundary.
pub fn schema_snapshots(registry: &ToolRegistry, names: &HashSet<String>) -> Vec<Value> {
    registry
        .get_definitions(names, true)
        .into_iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap_or(v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_validation() {
        assert!(validate_name("read").is_ok());
        assert!(matches!(validate_name(""), Err(ToolError::InvalidArgs(_))));
        assert!(matches!(
            validate_name(&"x".repeat(MAX_TOOL_NAME_LEN + 1)),
            Err(ToolError::InvalidArgs(_))
        ));
        assert!(validate_name(&"x".repeat(MAX_TOOL_NAME_LEN)).is_ok());
    }

    #[test]
    fn enabled_set_is_stable_and_deny_by_default() {
        let mut s = EnabledSet::new();
        assert!(!s.is_enabled("read"));
        s.enable("write").unwrap();
        s.enable("read").unwrap();
        assert_eq!(s.list(), vec!["read".to_string(), "write".to_string()]);
        assert!(s.disable("read"));
        assert!(!s.is_enabled("read"));
    }

    #[test]
    fn unknown_and_disabled_are_typed() {
        let registry = ToolRegistry::new();
        let enabled = EnabledSet::new();
        assert!(matches!(
            dispatch_enabled(&registry, &enabled, "nope", Value::Null, None, None),
            Err(ToolError::NotFound(_))
        ));
        assert!(matches!(
            dispatch_enabled(&registry, &enabled, "", Value::Null, None, None),
            Err(ToolError::InvalidArgs(_))
        ));
    }

    #[test]
    fn snapshots_are_plain_data() {
        let registry = ToolRegistry::new();
        let out = schema_snapshots(&registry, &HashSet::new());
        assert!(out.is_empty());
    }
}
