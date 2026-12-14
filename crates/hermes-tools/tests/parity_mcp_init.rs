//! Parity tests for `tools/mcp/__init__.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle (docstring-only root — gap noted). The facade
//! imports nothing; the Rust port publishes that module manifest and resolves
//! purposes at call time without pulling in a sibling module.

use hermes_tools::mcp::{module_purpose, MODULES};

/// Manifest order matches the upstream docstring's module list.
#[test]
fn facade_manifest_matches_upstream_modules_in_order() {
    let names: Vec<&str> = MODULES.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        vec![
            "client",
            "config",
            "discovery",
            "registration",
            "handlers",
            "schema",
            "schema_cache",
            "content",
            "transport",
            "server_run",
            "health",
            "liveness",
            "lifecycle",
            "loop",
            "errors",
            "sampling",
            "elicitation_form",
            "events",
            "costs",
            "scope",
            "node_abi",
            "oauth",
            "oauth_manager",
            "oauth_provider",
            "oauth_device",
            "dashboard_oauth",
            "osv_check",
            "common",
        ]
    );
}

/// Lookups return the documented job and reject unlisted names.
#[test]
fn facade_resolves_documented_purposes_and_rejects_unknown() {
    assert!(module_purpose("schema_cache")
        .unwrap()
        .contains("per-server schema cache"));
    assert!(module_purpose("osv_check")
        .unwrap()
        .contains("OSV malware check"));
    assert_eq!(module_purpose("not_a_module"), None);
}

/// Every manifest entry resolves to its own purpose; lookup stays exact.
#[test]
fn facade_purpose_lookup_covers_manifest_without_fuzzy_matches() {
    for (name, purpose) in MODULES {
        assert!(!name.is_empty(), "empty module name");
        assert!(!purpose.is_empty(), "empty purpose for {name}");
        assert_eq!(module_purpose(*name), Some(*purpose), "purpose for {name}");
    }
    assert_eq!(module_purpose("Schema_Cache"), None);
    assert_eq!(module_purpose("schema_cache "), None);
    assert_eq!(module_purpose("schema_cache_extra"), None);
}

/// The facade's load-bearing contract is that it imports nothing.
#[test]
fn facade_carries_import_nothing_contract() {
    let doc = include_str!("../src/mcp.rs");
    assert!(doc.contains("imports nothing"), "{doc}");
    assert!(doc.contains("a6d60ed"), "{doc}");
}
