//! Parity tests for `tools/connectors/gateway/__init__.py` @ `a6d60ed`.
//!
//! Source-as-oracle: the facade is a docstring with no imports and no exports.
//! The upstream tests named in batch 8 exercise sibling wire/merge/client
//! modules, not this namespace; their layering contract is what this port
//! keeps as data. No sibling behavior is stubbed here.

use hermes_tools::connector_gateway::{module_purpose, MODULES};
use hermes_tools::registry::ToolRegistry;

// TIER: unit — manifest order matches the upstream docstring's layering list.
// PARITY: tools/connectors/gateway/__init__.py @ a6d60ed
#[test]
fn facade_manifest_lists_documented_siblings_in_order() {
    let names: Vec<&str> = MODULES.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        vec![
            "wire", "errors", "names", "config", "merge", "client", "bridge",
        ]
    );
}

// TIER: unit — each lookup returns the documented layering rule, not a stub.
// PARITY: tools/connectors/gateway/__init__.py @ a6d60ed
#[test]
fn facade_resolves_documented_layering_and_rejects_unknown() {
    assert!(module_purpose("wire")
        .unwrap()
        .contains("no pydantic model escapes"));
    assert!(module_purpose("errors")
        .unwrap()
        .contains("stdlib-only"));
    assert!(module_purpose("names").unwrap().contains("never raises"));
    assert!(module_purpose("config").unwrap().contains("fails closed"));
    assert!(module_purpose("merge").unwrap().contains("PURE"));
    assert_eq!(module_purpose("client"), Some("the HTTP client for connector routes"));
    assert!(module_purpose("bridge").unwrap().contains("TOTAL"));
    assert_eq!(module_purpose("bridge.run_remote"), None);
    assert_eq!(module_purpose("not_a_module"), None);
}

// TIER: unit — loading the namespace has no registry or schema side effects.
// PARITY: tools/connectors/gateway/__init__.py (imports nothing) @ a6d60ed
#[test]
fn facade_has_no_registry_or_schema_side_effects() {
    let registry = ToolRegistry::new();
    assert!(module_purpose("bridge").is_some());
    assert!(registry.get_all_tool_names().is_empty());
    assert_eq!(registry.registered_count(), 0);
    assert!(registry.get_schema("connectors__gmail__SEND_EMAIL").is_none());
}
