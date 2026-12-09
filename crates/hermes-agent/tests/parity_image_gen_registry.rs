//! Rust parity test for `agent/image_gen_registry.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (its consumers are
//! the image_generate dispatch and pet-routing), so the tests derive from the
//! module source: the availability asymmetry (configured wins even when
//! unavailable; only the unconfigured fallback filters), the fal legacy
//! preference, and the registration gate.

use hermes_agent::image_gen_registry::{
    _reset_for_tests, get_active_provider, get_provider, list_providers, register_provider,
    ImageGenProvider, ImageGenRegistrationError,
};
use std::sync::Arc;

struct FakeProvider {
    name: &'static str,
    available: bool,
}

impl ImageGenProvider for FakeProvider {
    fn name(&self) -> &str {
        self.name
    }
    fn type_name(&self) -> &'static str {
        "FakeProvider"
    }
    fn is_available(&self) -> bool {
        self.available
    }
}

fn provider(name: &'static str, available: bool) -> Arc<dyn ImageGenProvider> {
    Arc::new(FakeProvider { name, available })
}

// TIER: unit — the registration gate: an empty name is a typed error with the
// engine's verbatim message; a valid one registers and lists.
// PARITY: engine lines 85-87 with label "Image gen"
#[test]
fn rejects_empty_name_verbatim() {
    _reset_for_tests();
    let error = register_provider(Arc::new(FakeProvider {
        name: "",
        available: true,
    }))
    .expect_err("empty name");
    assert_eq!(error, ImageGenRegistrationError::EmptyName);
    assert_eq!(
        error.to_string(),
        "Image gen provider .name must be a non-empty string"
    );
    register_provider(provider("flux", true)).unwrap();
    assert_eq!(list_providers().len(), 1);
}

// TIER: unit — an explicitly configured provider is returned EVEN IF
// unavailable: the dispatcher surfaces a precise "X_API_KEY is not set" error
// instead of silently switching backends.
// PARITY: agent/image_gen_registry.py lines 36-39 (the docstring contract)
#[test]
fn configured_provider_wins_even_when_unavailable() {
    _reset_for_tests();
    register_provider(provider("fal", false)).unwrap();
    register_provider(provider("xai", true)).unwrap();
    let active = get_active_provider(Some("fal")).expect("configured wins");
    assert_eq!(active.name(), "fal");
}

// TIER: unit — a configured-but-unregistered name falls back (debug log) to
// the availability-filtered selection — unlike video_gen's fail-closed.
// PARITY: agent/image_gen_registry.py lines 40-42
#[test]
fn unknown_configured_name_falls_back() {
    _reset_for_tests();
    register_provider(provider("fal", false)).unwrap();
    register_provider(provider("xai", true)).unwrap();
    let active = get_active_provider(Some("ghost")).expect("falls back to the available one");
    assert_eq!(active.name(), "xai");
}

// TIER: unit — unconfigured: exactly one available provider auto-selects;
// several or zero are None; and the legacy fal preference applies when the
// single-available rule cannot decide but fal is registered and available.
// PARITY: agent/image_gen_registry.py lines 44-47
#[test]
fn unconfigured_fallback_prefers_single_available_then_fal() {
    _reset_for_tests();
    assert_eq!(get_active_provider(None), None);
    register_provider(provider("fal", false)).unwrap();
    register_provider(provider("xai", true)).unwrap();
    let active = get_active_provider(None).expect("the one available");
    assert_eq!(active.name(), "xai");

    // fal becomes available too: two available, so the single-available rule
    // cannot decide — and the legacy fal preference picks fal.
    register_provider(provider("fal", true)).unwrap();
    let active = get_active_provider(None).expect("fal legacy default");
    assert_eq!(active.name(), "fal");

    // fal registered but unavailable again: two available (xai + the now
    // unavailable fal is filtered), so the single rule decides.
    register_provider(provider("fal", false)).unwrap();
    let active = get_active_provider(None).expect("the one available");
    assert_eq!(active.name(), "xai");
}

// TIER: unit — get_provider is the exact (trimmed) name lookup; the listing
// sorts by name.
// PARITY: engine lines 114-116 + get_provider lines 118-127
#[test]
fn lookup_and_listing() {
    _reset_for_tests();
    register_provider(provider("zeta", true)).unwrap();
    register_provider(provider("alpha", true)).unwrap();
    assert!(get_provider(" zeta ").is_some());
    assert!(get_provider("ghost").is_none());
    let names: Vec<&str> = list_providers().iter().map(|p| p.name()).collect();
    assert_eq!(names, vec!["alpha", "zeta"]);
}
