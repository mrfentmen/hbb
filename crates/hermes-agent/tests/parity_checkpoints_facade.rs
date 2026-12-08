//! Parity tests for `agent/checkpoints/__init__.py` @ a6d60ed.
//!
//! Oracle: the package docstring (source-as-oracle). The upstream test
//! package `tests/agent/checkpoints/__init__.py` is empty; no other
//! upstream test covers this root. These tests pin the documented module
//! inventory as runtime data, so a missing or renamed entry fails without
//! reading Rust source text.

use hermes_agent::checkpoints::{module_role, MODULES};

/// Upstream name and a phrase from its documented role. Kept short so the
/// test checks the contract, not a copy of the implementation's strings.
const EXPECTED: [(&str, &str); 6] = [
    ("manager", "CheckpointManager"),
    ("maintenance", "retention"),
    ("pruning", "history rewrites"),
    ("refs", "/rollback"),
    ("undo_hint", "/undo"),
    ("manager_profile_rename", "profile"),
];

// TIER: unit — the facade declares exactly the six upstream submodules, in order.
#[test]
fn facade_documents_each_checkpoint_submodule() {
    let names: Vec<_> = MODULES.iter().map(|(name, _)| *name).collect();
    let expected_names: Vec<_> = EXPECTED.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, expected_names);

    for ((name, role), (_, marker)) in MODULES.iter().zip(EXPECTED) {
        assert!(!role.is_empty(), "empty role for {name}");
        assert!(role.contains(marker), "{name}: missing {marker:?} in {role:?}");
    }
}

// TIER: unit — lookup resolves each declared name and rejects anything else.
#[test]
fn facade_role_lookup_is_exact_and_closed() {
    for (name, role) in MODULES {
        assert_eq!(module_role(name), Some(role));
    }
    assert_eq!(module_role(""), None);
    assert_eq!(module_role("manager_profile"), None);
}
