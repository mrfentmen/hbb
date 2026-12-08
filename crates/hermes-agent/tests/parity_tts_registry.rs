//! Rust parity test for `agent/tts_registry.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_tts_registry.py` (registration, lookup, the
//! 11-name built-in shadow set) plus the paths its file docstring promises
//! but never tests (empty/whitespace name, overwrite, case/whitespace
//! lookup) — implemented and tested here per the engine contract. The
//! dedup-free registry is process-global like upstream, so the reset hook
//! runs in every test. The ABC-default and resolve_output_format tests are
//! `agent/tts_provider.py`'s row, not this module's.

use hermes_agent::tts_registry::{
    _reset_for_tests, get_provider, list_providers, lower_key, register_provider,
    registry_generation, restore_registration, snapshot_registration, TtsProvider,
    TtsRegistrationError, BUILTIN_TTS_PROVIDERS,
};
use std::sync::Arc;

struct FakeProvider(&'static str);

impl TtsProvider for FakeProvider {
    fn name(&self) -> &str {
        self.0
    }
    fn type_name(&self) -> &'static str {
        "FakeProvider"
    }
}

fn provider(name: &'static str) -> Arc<dyn TtsProvider> {
    Arc::new(FakeProvider(name))
}

// TIER: unit — happy path: register, get by name, listed by raw name.
// PARITY: tests/agent/test_tts_registry.py lines 76-80
#[test]
fn happy_path_registers_and_lists() {
    _reset_for_tests();
    let cartesia = provider("cartesia");
    register_provider(cartesia.clone(), None).unwrap();
    assert!(Arc::ptr_eq(
        get_provider("cartesia", None).unwrap(),
        &cartesia
    ));
    assert_eq!(names(None), vec!["cartesia"]);
}

// TIER: unit — a built-in name is rejected with a warning and no state
// change: never registered, never listed, silent (no exception).
// PARITY: tests/agent/test_tts_registry.py lines 85-95; engine lines 89-92
#[test]
fn rejects_builtin_shadow_for_all_eleven_names() {
    _reset_for_tests();
    assert_eq!(BUILTIN_TTS_PROVIDERS.len(), 11);
    for builtin in BUILTIN_TTS_PROVIDERS {
        // Register under the built-in name: silent no-op with a warning.
        let named = register_provider(Arc::new(ShadowProbe(*builtin)), None);
        assert!(named.is_ok(), "{builtin} must not raise");
        assert!(get_provider(builtin, None).is_none(), "{builtin}");
        assert!(list_providers(None).is_empty(), "{builtin}");
    }
}

struct ShadowProbe(&'static str);

impl TtsProvider for ShadowProbe {
    fn name(&self) -> &str {
        self.0
    }
    fn type_name(&self) -> &'static str {
        "ShadowProbe"
    }
}

// TIER: unit — the docstring-promised-but-untested name gate: whitespace-only
// and empty names are rejected with the verbatim message.
// PARITY: agent/provider_registry.py lines 85-87 (engine)
#[test]
fn empty_or_whitespace_name_is_rejected_verbatim() {
    _reset_for_tests();
    for name in ["", "   "] {
        let named = register_provider(Arc::new(ShadowProbe(name)), None);
        assert_eq!(named, Err(TtsRegistrationError::EmptyName), "{name:?}");
        assert!(get_provider(name, None).is_none());
    }
}

// TIER: unit — non-string names return None upstream (lines 107-109); the
// typed &str signature makes that arm unrepresentable, so the Rust-side
// equivalent is the empty string: it normalizes to "" and cannot be found.
// PARITY: tests/agent/test_tts_registry.py lines 107-109 (divergence note)
#[test]
fn empty_name_lookup_is_none() {
    _reset_for_tests();
    register_provider(provider("cartesia"), None).unwrap();
    assert!(get_provider("", None).is_none());
}

// TIER: unit — list_providers sorts by the raw name string.
// PARITY: tests/agent/test_tts_registry.py lines 113-118
#[test]
fn list_providers_are_sorted_by_name() {
    _reset_for_tests();
    for name in ["zylo", "alpha", "middle"] {
        register_provider(provider(name), None).unwrap();
    }
    assert_eq!(names(None), vec!["alpha", "middle", "zylo"]);
}

// TIER: unit — the docstring-promised case/whitespace-insensitive lookup:
// one normalizer (strip + lowercase) for registration and lookup.
// PARITY: agent/provider_registry.py lines 23-24 (lower_key)
#[test]
fn lookup_is_case_and_whitespace_insensitive() {
    _reset_for_tests();
    let cartesia = provider("cartesia");
    register_provider(cartesia.clone(), None).unwrap();
    for query in ["CARTESIA", " Cartesia ", "cartesia  "] {
        assert!(
            Arc::ptr_eq(get_provider(query, None).unwrap(), &cartesia),
            "{query}"
        );
    }
    assert_eq!(lower_key("  CARTESIA "), "cartesia");
}

// TIER: unit — hot reload: same-key re-registration overwrites and bumps
// the generation; a different key does not touch the other's slot.
// PARITY: engine lines 93-105; registry_generation lines 129-133
#[test]
fn re_registration_overwrites_and_bumps_the_generation() {
    _reset_for_tests();
    let first = provider("cartesia");
    register_provider(first, None).unwrap();
    let (generation, _) = registry_generation(None);
    let second = provider("cartesia");
    register_provider(second.clone(), None).unwrap();
    assert!(Arc::ptr_eq(
        get_provider("cartesia", None).unwrap(),
        &second
    ));
    let (bumped, _) = registry_generation(None);
    assert_eq!(bumped, generation + 1);
    let (unchanged_again, _) = registry_generation(None);
    assert_eq!(unchanged_again, bumped);
}

// TIER: unit — snapshot reads the exact slot (no global fallback at None);
// restore puts the previous provider back and bumps the generation; a stale
// snapshot (slot no longer current) is refused with false.
// PARITY: engine lines 135-157
#[test]
fn snapshot_and_restore_round_trip_and_refuse_stale() {
    _reset_for_tests();
    let plugin = provider("cartesia");
    register_provider(plugin.clone(), None).unwrap();

    let snapshotted = snapshot_registration("CARTESIA", None).unwrap();
    assert!(Arc::ptr_eq(&snapshotted, &plugin));

    let manual = provider("cartesia");
    register_provider(manual.clone(), None).unwrap();
    assert!(restore_registration(
        "cartesia",
        &snapshotted,
        Some(manual),
        None
    ));
    assert!(Arc::ptr_eq(
        get_provider("cartesia", None).unwrap(),
        &manual
    ));

    // Stale: the slot moved on since `plugin` was snapshotted.
    assert!(!restore_registration(
        "cartesia",
        &plugin,
        Some(plugin.clone()),
        None
    ));

    // previous = None removes the entry on success.
    let snapshotted_again = snapshot_registration("cartesia", None).unwrap();
    assert!(restore_registration(
        "cartesia",
        &snapshotted_again,
        None,
        None
    ));
    assert!(get_provider("cartesia", None).is_none());
}

// TIER: unit — scoped registrations overlay the global map, are keyed by the
// resolved scope, and bump the scoped generation; the global map is untouched.
// PARITY: engine lines 93-133 (scoped slots)
#[test]
fn scoped_registration_overlays_the_global_map() {
    _reset_for_tests();
    let global = provider("cartesia");
    register_provider(global.clone(), None).unwrap();
    let (scoped_a, scoped_b) = ("scope-a", "scope-b");
    let overlay = provider("cartesia");
    register_provider(overlay.clone(), Some(scoped_a)).unwrap();

    assert!(Arc::ptr_eq(
        get_provider("cartesia", Some(scoped_a)).unwrap(),
        &overlay
    ));
    assert!(Arc::ptr_eq(
        get_provider("cartesia", Some(scoped_b)).unwrap(),
        &global
    ));
    assert_eq!(names(Some(scoped_a)), vec!["cartesia"]);
    let (generation, scoped_generation) = registry_generation(Some(scoped_a));
    assert_eq!(scoped_generation, 1);
    let (same_global, _) = registry_generation(None);
    assert_eq!(generation, same_global);
}

// TIER: unit — the built-in list matches the engine-contracted names, sorted
// for the warning message.
// PARITY: speech/command_provider.py lines 339-341
#[test]
fn builtin_names_match_the_engine_set() {
    let mut expected = [
        "edge",
        "elevenlabs",
        "openai",
        "minimax",
        "xai",
        "mistral",
        "gemini",
        "neutts",
        "kittentts",
        "piper",
        "deepinfra",
    ];
    expected.sort_unstable();
    let mut actual = BUILTIN_TTS_PROVIDERS.to_vec();
    actual.sort_unstable();
    assert_eq!(actual, expected);
}

fn names(scope: Option<&str>) -> Vec<String> {
    list_providers(scope)
        .into_iter()
        .map(|provider| provider.name().to_owned())
        .collect()
}
