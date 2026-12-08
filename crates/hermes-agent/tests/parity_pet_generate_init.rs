//! Parity tests for `agent/pet/generate/__init__.py` @ a6d60ed.
//!
//! Source-as-oracle: the only upstream pet test
//! (`tests/agent/test_pet_imagegen_routing.py`) imports `imagegen` directly,
//! so it never exercises the facade. These pin the import surface and
//! `__all__` order; implementation modules stay PENDING.

use hermes_agent::pet::generate::{export_module, EXPORTS};

#[test]
fn facade_matches_upstream_all_and_import_owners() {
    let pairs = EXPORTS.map(|export| (export.name, export.module));
    assert_eq!(
        pairs,
        [
            ("GenerationError", "imagegen"),
            ("HatchResult", "orchestrate"),
            ("generate_base_drafts", "orchestrate"),
            ("hatch_pet", "orchestrate"),
        ]
    );
    assert_eq!(export_module("hatch_pet"), Some("orchestrate"));
    assert_eq!(export_module("atlas"), None);
}
