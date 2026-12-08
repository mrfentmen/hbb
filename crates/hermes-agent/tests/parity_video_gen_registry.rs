//! Rust parity test for `agent/video_gen_registry.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_video_gen_registry.py`: the empty-name gate, the
//! sorted listing, the single-available auto-select, and the fail-closed
//! unknown-config case — plus the configured-and-registered path and the
//! managed-Nous mapping. The config read arrives as the `configured`
//! parameter (upstream reads it inside `configured_provider_name`).

use hermes_agent::video_gen_registry::{
    _reset_for_tests, get_active_provider, list_providers, register_provider, VideoGenProvider,
    VideoGenRegistrationError,
};
use std::sync::Arc;

struct FakeProvider {
    name: &'static str,
    available: bool,
}

impl VideoGenProvider for FakeProvider {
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

fn provider(name: &'static str, available: bool) -> Arc<dyn VideoGenProvider> {
    Arc::new(FakeProvider { name, available })
}

// TIER: unit — mirrors test_rejects_empty_name: an empty name is a ValueError
// upstream; the typed error here carries the engine's verbatim message.
// PARITY: tests/agent/test_video_gen_registry.py lines 38-49
#[test]
fn rejects_empty_name() {
    _reset_for_tests();
    let error = register_provider(Arc::new(FakeProvider {
        name: "",
        available: true,
    }))
    .expect_err("empty name");
    assert_eq!(error, VideoGenRegistrationError::EmptyName);
    assert_eq!(
        error.to_string(),
        "Video gen provider .name must be a non-empty string"
    );
}

// TIER: unit — mirrors test_list_is_sorted: the listing sorts by name.
// PARITY: tests/agent/test_video_gen_registry.py lines 51-56
#[test]
fn list_is_sorted() {
    _reset_for_tests();
    register_provider(provider("zeta", true)).unwrap();
    register_provider(provider("alpha", true)).unwrap();
    let names: Vec<&str> = list_providers().iter().map(|p| p.name()).collect();
    assert_eq!(names, vec!["alpha", "zeta"]);
}

// TIER: unit — mirrors test_single_available_among_many_autoresolves: several
// registered, one with credentials — that one auto-selects without config
// (the DeepInfra-only-box case).
// PARITY: tests/agent/test_video_gen_registry.py lines 66-82
#[test]
fn single_available_among_many_autoresolves() {
    _reset_for_tests();
    register_provider(provider("fal", false)).unwrap();
    register_provider(provider("xai", false)).unwrap();
    register_provider(provider("deepinfra", true)).unwrap();
    let active = get_active_provider(None).expect("the one available provider");
    assert_eq!(active.name(), "deepinfra");
}

// TIER: unit — mirrors test_unknown_explicit_config_fails_closed: a typo must
// not silently route a paid request to another backend.
// PARITY: tests/agent/test_video_gen_registry.py lines 84-97
#[test]
fn unknown_explicit_config_fails_closed() {
    _reset_for_tests();
    register_provider(provider("only", true)).unwrap();
    assert_eq!(get_active_provider(Some("ghost")), None);
}

// TIER: unit — a configured AND registered name selects it, even when other
// providers are also available; the managed Nous selection maps to fal.
// PARITY: agent/video_gen_registry.py lines 33-39
#[test]
fn configured_name_wins_and_nous_maps_to_fal() {
    _reset_for_tests();
    register_provider(provider("fal", true)).unwrap();
    register_provider(provider("xai", true)).unwrap();
    let active = get_active_provider(Some("nous")).expect("nous maps to fal");
    assert_eq!(active.name(), "fal");
    let active = get_active_provider(Some(" xai ")).expect("trimmed config value");
    assert_eq!(active.name(), "xai");
}

// TIER: unit — no config and zero or several available providers: ambiguous,
// so None (the tool points the user at `hermes tools`).
// PARITY: agent/video_gen_registry.py lines 41-45
#[test]
fn ambiguous_or_empty_availability_is_none() {
    _reset_for_tests();
    assert_eq!(get_active_provider(None), None);
    register_provider(provider("fal", true)).unwrap();
    register_provider(provider("xai", true)).unwrap();
    assert_eq!(get_active_provider(None), None);
}
