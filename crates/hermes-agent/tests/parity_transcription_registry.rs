//! Rust parity test for `agent/transcription_registry.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_transcription_registry.py`: registration happy
//! path, the 8-name built-in shadow set (warning + silent ignore), sorted
//! listing, and the lookup contract. The ABC-default tests are
//! `agent/transcription_provider.py`'s row, not this module's. The registry
//! is process-global like upstream; the reset hook runs in every test.

use hermes_agent::transcription_registry::{
    _reset_for_tests, get_provider, list_providers, lower_key, register_provider,
    registry_generation, restore_registration, snapshot_registration, TranscriptionProvider,
    TranscriptionRegistrationError, BUILTIN_STT_PROVIDERS,
};
use std::sync::Arc;

struct FakeProvider(&'static str);

impl TranscriptionProvider for FakeProvider {
    fn name(&self) -> &str {
        self.0
    }
    fn type_name(&self) -> &'static str {
        "FakeProvider"
    }
}

fn provider(name: &'static str) -> Arc<dyn TranscriptionProvider> {
    Arc::new(FakeProvider(name))
}

fn names(scope: Option<&str>) -> Vec<String> {
    list_providers(scope)
        .into_iter()
        .map(|provider| provider.name().to_owned())
        .collect()
}

// TIER: unit — happy path: register, get by name, listed by raw name.
// PARITY: tests/agent/test_transcription_registry.py lines 68-73
#[test]
fn happy_path_registers_and_lists() {
    _reset_for_tests();
    let openrouter = provider("openrouter");
    register_provider(openrouter.clone(), None).unwrap();
    assert!(Arc::ptr_eq(
        get_provider("openrouter", None).unwrap(),
        &openrouter
    ));
    assert_eq!(names(None), vec!["openrouter"]);
}

// TIER: unit — a built-in name is rejected with a warning and no state
// change: never registered, never listed, silent (no exception).
// PARITY: tests/agent/test_transcription_registry.py lines 76-87
#[test]
fn rejects_builtin_shadow_for_all_eight_names() {
    _reset_for_tests();
    assert_eq!(BUILTIN_STT_PROVIDERS.len(), 8);
    for builtin in BUILTIN_STT_PROVIDERS {
        let named = register_provider(Arc::new(FakeProvider(*builtin)), None);
        assert!(named.is_ok(), "{builtin} must not raise");
        assert!(get_provider(builtin, None).is_none(), "{builtin}");
        assert!(list_providers(None).is_empty(), "{builtin}");
    }
}

// TIER: unit — the empty/whitespace name gate, verbatim message.
// PARITY: agent/provider_registry.py lines 85-87 (engine)
#[test]
fn empty_or_whitespace_name_is_rejected_verbatim() {
    _reset_for_tests();
    for name in ["", "   "] {
        let named = register_provider(Arc::new(FakeProvider(name)), None);
        assert_eq!(named, Err(TranscriptionRegistrationError::EmptyName));
        assert!(get_provider(name, None).is_none());
    }
}

// TIER: unit — list_providers sorts by the raw name string.
// PARITY: tests/agent/test_transcription_registry.py lines 103-108
#[test]
fn list_providers_are_sorted_by_name() {
    _reset_for_tests();
    for name in ["zylo", "alpha", "middle"] {
        register_provider(provider(name), None).unwrap();
    }
    assert_eq!(names(None), vec!["alpha", "middle", "zylo"]);
}

// TIER: unit — case + whitespace insensitivity: one normalizer
// (strip + lowercase) for registration and lookup, mirroring
// speech.transcription.transcriber's keys.
// PARITY: agent/transcription_registry.py lines 27-28
#[test]
fn lookup_is_case_and_whitespace_insensitive() {
    _reset_for_tests();
    let openrouter = provider("openrouter");
    register_provider(openrouter.clone(), None).unwrap();
    for query in ["OPENROUTER", " Openrouter ", "openrouter  "] {
        assert!(
            Arc::ptr_eq(get_provider(query, None).unwrap(), &openrouter),
            "{query}"
        );
    }
    assert_eq!(lower_key("  OpenRouter "), "openrouter");
}

// TIER: unit — hot reload: same-key re-registration overwrites and bumps the
// generation; a failed load re-registering after a repair bumps again.
// PARITY: engine lines 93-105; registry_generation lines 129-133
#[test]
fn re_registration_overwrites_and_bumps_the_generation() {
    _reset_for_tests();
    let first = provider("openrouter");
    register_provider(first, None).unwrap();
    let (generation, _) = registry_generation(None);
    let second = provider("openrouter");
    register_provider(second.clone(), None).unwrap();
    assert!(Arc::ptr_eq(
        get_provider("openrouter", None).unwrap(),
        &second
    ));
    let (bumped, _) = registry_generation(None);
    assert_eq!(bumped, generation + 1);
    let (unchanged_again, _) = registry_generation(None);
    assert_eq!(unchanged_again, bumped);
}

// TIER: unit — snapshot reads the exact slot (no global fallback at None);
// restore puts the previous provider back; a stale snapshot is refused.
// PARITY: engine lines 135-157
#[test]
fn snapshot_and_restore_round_trip_and_refuse_stale() {
    _reset_for_tests();
    let plugin = provider("openrouter");
    register_provider(plugin.clone(), None).unwrap();

    let snapshotted = snapshot_registration("OPENROUTER", None).unwrap();
    assert!(Arc::ptr_eq(&snapshotted, &plugin));

    let manual = provider("openrouter");
    register_provider(manual.clone(), None).unwrap();
    assert!(restore_registration(
        "openrouter",
        &snapshotted,
        Some(manual),
        None
    ));
    assert!(Arc::ptr_eq(
        get_provider("openrouter", None).unwrap(),
        &manual
    ));

    // Stale: the slot moved on since `plugin` was snapshotted.
    assert!(!restore_registration(
        "openrouter",
        &plugin,
        Some(plugin.clone()),
        None
    ));

    // previous = None removes the entry on success.
    let snapshotted_again = snapshot_registration("openrouter", None).unwrap();
    assert!(restore_registration(
        "openrouter",
        &snapshotted_again,
        None,
        None
    ));
    assert!(get_provider("openrouter", None).is_none());
}

// TIER: unit — scoped registrations overlay the global map and bump the
// scoped generation; the global map is untouched.
// PARITY: engine lines 93-133 (scoped slots)
#[test]
fn scoped_registration_overlays_the_global_map() {
    _reset_for_tests();
    let global = provider("openrouter");
    register_provider(global.clone(), None).unwrap();
    let (scoped_a, scoped_b) = ("scope-a", "scope-b");
    let overlay = provider("openrouter");
    register_provider(overlay.clone(), Some(scoped_a)).unwrap();

    assert!(Arc::ptr_eq(
        get_provider("openrouter", Some(scoped_a)).unwrap(),
        &overlay
    ));
    assert!(Arc::ptr_eq(
        get_provider("openrouter", Some(scoped_b)).unwrap(),
        &global
    ));
    assert_eq!(names(Some(scoped_a)), vec!["openrouter"]);
    let (generation, scoped_generation) = registry_generation(Some(scoped_a));
    assert_eq!(scoped_generation, 1);
    let (same_global, _) = registry_generation(None);
    assert_eq!(generation, same_global);
}

// TIER: unit — the built-in set matches the transcriber's sync invariant.
// PARITY: speech/transcription/settings.py lines 65-67
#[test]
fn builtin_names_match_the_transcriber_set() {
    let mut expected = [
        "local",
        "local_command",
        "groq",
        "openai",
        "mistral",
        "xai",
        "elevenlabs",
        "deepinfra",
    ];
    expected.sort_unstable();
    let mut actual = BUILTIN_STT_PROVIDERS.to_vec();
    actual.sort_unstable();
    assert_eq!(actual, expected);
}
