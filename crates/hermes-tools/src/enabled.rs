//! Session-enabled dispatch over the base registry (O21 tasks 11-20).
//!
//! The base `ToolRegistry` owns names, aliases, schemas, and dispatch.
//! This module adds the lane-owned policy layer: name validation, a
//! per-session enabled set with deny-by-default dispatch, and schema
//! snapshots that cross lane boundaries as plain data. No base behavior
//! changes; unknown tools and disabled tools are typed errors.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::Value;

use crate::registry::{ToolRegistry, ToolResult};
use crate::tool::ToolError;
use crate::validate::validate_args;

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
/// Tool-name aliases map a short name to its canonical tool; enablement
/// is always decided on the canonical name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnabledSet {
    names: BTreeSet<String>,
    aliases: BTreeMap<String, String>,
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

    /// True only when the canonical name is enabled.
    pub fn is_enabled(&self, name: &str) -> bool {
        self.names.contains(self.canonical(name))
    }

    /// Enabled names in stable order (aliases excluded).
    pub fn list(&self) -> Vec<String> {
        self.names.iter().cloned().collect()
    }

    /// Resolve a tool-name alias to its canonical tool. Unknown names
    /// resolve to themselves so the registry can reject them typed.
    pub fn canonical<'a>(&'a self, name: &'a str) -> &'a str {
        self.aliases.get(name).map(String::as_str).unwrap_or(name)
    }

    /// Register `alias` for an already-known name or tool. Both sides are
    /// validated; an alias may not shadow an enabled name, another alias,
    /// or itself, and may not chain through another alias.
    pub fn register_alias(&mut self, alias: &str, target: &str) -> Result<(), ToolError> {
        validate_name(alias)?;
        validate_name(target)?;
        if alias == target {
            return Err(ToolError::InvalidArgs(
                "alias must differ from target".to_string(),
            ));
        }
        if self.names.contains(alias) || self.aliases.contains_key(alias) {
            return Err(ToolError::InvalidArgs(format!(
                "alias already in use: {alias}"
            )));
        }
        if self.aliases.contains_key(target) {
            return Err(ToolError::InvalidArgs(
                "alias target must be a canonical name".to_string(),
            ));
        }
        self.aliases.insert(alias.to_string(), target.to_string());
        Ok(())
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
    let canonical = enabled.canonical(name).to_string();
    let Some(entry) = registry.get_entry(&canonical) else {
        return Err(ToolError::NotFound(canonical));
    };
    if !enabled.is_enabled(&canonical) {
        return Err(ToolError::Denied(format!(
            "tool is not enabled for this session: {canonical}"
        )));
    }
    validate_args(&entry.schema, &args)?;
    let out = registry.dispatch(&canonical, args, task_id, user_task);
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
    fn invalid_args_never_execute() {
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        use crate::registry::ToolHandler;

        struct Counting {
            runs: Arc<AtomicUsize>,
        }

        impl ToolHandler for Counting {
            fn call(
                &self,
                _args: Value,
                _task_id: Option<&str>,
                _user_task: Option<&str>,
            ) -> ToolResult {
                self.runs.fetch_add(1, Ordering::SeqCst);
                ToolResult::Text("ran".to_string())
            }
        }

        let registry = ToolRegistry::new();
        let runs = Arc::new(AtomicUsize::new(0));
        registry
            .register(
                "probe",
                "test",
                json!({
                    "type": "object",
                    "properties": {"path": {"type": "string"}},
                    "required": ["path"],
                    "additionalProperties": false
                }),
                Arc::new(Counting {
                    runs: Arc::clone(&runs),
                }),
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
            .expect("register probe");
        let mut enabled = EnabledSet::new();
        enabled.enable("probe").unwrap();

        let err = dispatch_enabled(&registry, &enabled, "probe", json!({}), None, None)
            .expect_err("missing required field must fail");
        assert!(
            matches!(err, ToolError::InvalidArgs(_)),
            "typed InvalidArgs, got: {err:?}"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 0, "handler must not run");

        let err = dispatch_enabled(
            &registry,
            &enabled,
            "probe",
            json!({"path": "a", "zzz": 1}),
            None,
            None,
        )
        .expect_err("forbidden field must fail");
        assert!(matches!(err, ToolError::InvalidArgs(_)));
        assert_eq!(runs.load(Ordering::SeqCst), 0, "handler must not run");

        let out = dispatch_enabled(
            &registry,
            &enabled,
            "probe",
            json!({"path": "a"}),
            None,
            None,
        )
        .expect("valid call runs");
        assert!(matches!(out, ToolResult::Text(ref s) if s == "ran"));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn snapshots_are_plain_data() {
        let registry = ToolRegistry::new();
        let out = schema_snapshots(&registry, &HashSet::new());
        assert!(out.is_empty());
    }

    #[test]
    fn aliases_resolve_to_canonical() {
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        use crate::registry::ToolHandler;

        struct Counting {
            runs: Arc<AtomicUsize>,
        }

        impl ToolHandler for Counting {
            fn call(
                &self,
                _args: Value,
                _task_id: Option<&str>,
                _user_task: Option<&str>,
            ) -> ToolResult {
                self.runs.fetch_add(1, Ordering::SeqCst);
                ToolResult::Text("ran".to_string())
            }
        }

        let registry = ToolRegistry::new();
        let runs = Arc::new(AtomicUsize::new(0));
        registry
            .register(
                "probe",
                "test",
                json!({"type": "object", "properties": {}}),
                Arc::new(Counting {
                    runs: Arc::clone(&runs),
                }),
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
            .expect("register probe");
        let mut enabled = EnabledSet::new();
        enabled.enable("probe").unwrap();
        enabled.register_alias("p", "probe").unwrap();
        assert_eq!(enabled.canonical("p"), "probe");
        assert_eq!(enabled.canonical("probe"), "probe");
        assert_eq!(enabled.canonical("missing"), "missing");
        // Alias of the enabled tool runs; enablement is decided canonically.
        let out = dispatch_enabled(&registry, &enabled, "p", json!({}), None, None)
            .expect("alias call runs");
        assert!(matches!(out, ToolResult::Text(ref s) if s == "ran"));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // Unknown target through an alias is still typed NotFound.
        enabled.register_alias("q", "ghost").unwrap();
        assert!(matches!(
            dispatch_enabled(&registry, &enabled, "q", json!({}), None, None),
            Err(ToolError::NotFound(_))
        ));
        assert_eq!(runs.load(Ordering::SeqCst), 1, "handler must not run");
        // Alias rules: no self-alias, no shadowing, no chains.
        assert!(enabled.register_alias("probe", "probe").is_err());
        assert!(enabled.register_alias("probe", "other").is_err());
        assert!(enabled.register_alias("p2", "p").is_err());
    }

    // Task 112 (lane policy layer): alias collisions are rejected
    // deterministically — the first binding wins, a re-aliased key errors
    // identically on every repeat, and nothing is overwritten. This is the
    // lane's own rule (module doc); the toolset-alias surface keeps
    // upstream's WARN + overwrite semantics, pinned by
    // `toolset_alias_collision_overwrites_deterministically` in
    // `tests/parity_registry.rs`.
    #[test]
    fn alias_collision_is_rejected_deterministically() {
        let mut s = EnabledSet::new();
        s.enable("read").unwrap();
        s.register_alias("p", "read").expect("first binding wins");
        let err = s
            .register_alias("p", "write")
            .expect_err("re-aliasing a bound alias must be rejected");
        assert!(
            matches!(err, ToolError::InvalidArgs(ref m) if m.contains("alias already in use")),
            "typed collision, got: {err:?}"
        );
        // Deterministic: identical error on every repeat; the first
        // binding is never overwritten.
        assert_eq!(s.register_alias("p", "write"), Err(err));
        assert_eq!(s.canonical("p"), "read");
        // A distinct alias may target the same tool; alias-to-alias stays
        // a chain reject.
        s.register_alias("q", "read")
            .expect("distinct alias, same target");
        assert!(s.register_alias("q", "write").is_err());
        assert_eq!(s.canonical("q"), "read");
    }

    // Task 113: the empty and over-limit gates bind at every entry point
    // of the policy layer — `enable` and `register_alias` validate before
    // any mutation, and the boundary is the 64-byte provider cap
    // (`MAX_TOOL_NAME_LEN`; `len()` is bytes, upstream
    // `tools/mcp/schema.py:171` `_MCP_TOOL_NAME_MAX_LENGTH`). The raw
    // registry keeps upstream's verbatim-name behavior (pinned by
    // `registry_stores_names_verbatim_name_gate_is_policy_layer` in
    // `tests/parity_registry.rs`).
    #[test]
    fn enable_and_register_alias_reject_empty_and_over_limit_names() {
        let mut s = EnabledSet::new();
        match s.enable("") {
            Err(ToolError::InvalidArgs(m)) => assert!(m.contains("empty"), "{m}"),
            other => panic!("expected typed InvalidArgs, got {other:?}"),
        }
        match s.enable(&"x".repeat(MAX_TOOL_NAME_LEN + 1)) {
            Err(ToolError::InvalidArgs(m)) => assert!(m.contains("provider limit"), "{m}"),
            other => panic!("expected typed InvalidArgs, got {other:?}"),
        }
        assert!(s.list().is_empty(), "no rejected name is enabled");
        // Boundary: exactly the cap enables, one byte over does not.
        let cap = "x".repeat(MAX_TOOL_NAME_LEN);
        s.enable(&cap).expect("cap-length name enables");
        assert!(s.is_enabled(&cap));
        // The alias side validates both sides, same boundary.
        let mut s2 = EnabledSet::new();
        s2.enable("read").unwrap();
        assert!(matches!(
            s2.register_alias("", "read"),
            Err(ToolError::InvalidArgs(_))
        ));
        assert!(matches!(
            s2.register_alias("p", ""),
            Err(ToolError::InvalidArgs(_))
        ));
        assert!(matches!(
            s2.register_alias(&"p".repeat(MAX_TOOL_NAME_LEN + 1), "read"),
            Err(ToolError::InvalidArgs(_))
        ));
        assert!(s2.register_alias(&cap, "read").is_ok());
        assert!(s2
            .register_alias(&"x".repeat(MAX_TOOL_NAME_LEN + 1), "read")
            .is_err());
    }

    // Task 113 (dispatch entry point): validation precedes resolution — an
    // over-limit name is a typed InvalidArgs even though it is also
    // unknown; the handler never runs.
    #[test]
    fn dispatch_rejects_over_limit_name_before_lookup() {
        let registry = ToolRegistry::new();
        let enabled = EnabledSet::new();
        let err = dispatch_enabled(
            &registry,
            &enabled,
            &"x".repeat(MAX_TOOL_NAME_LEN + 1),
            Value::Null,
            None,
            None,
        )
        .expect_err("over-limit name is rejected before lookup");
        assert!(
            matches!(err, ToolError::InvalidArgs(ref m) if m.contains("provider limit")),
            "typed before resolution, got: {err:?}"
        );
    }
}
