//! Rust parity test for `agent/model_metadata_memo_keys.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (consumers are the
//! model-metadata facade and `agent/model_metadata_auth.probe_memo_key`), so
//! the tests derive from the module source. The fingerprint arrives as a
//! stand-in for `credential_persistence.fingerprint_secret_value`; the
//! identity behavior under test is slot SELECTION, not the hash.

use hermes_agent::model_metadata_memo_keys::{
    endpoint_disk_slot, endpoint_memo_key, ApiKeyRef,
};

/// Stand-in for `fingerprint_secret_value`: stable prefix hash, `None` for
/// keyless — the fingerprint's own behavior is its row's contract.
fn fingerprint(value: Option<&str>) -> Option<String> {
    value.map(|value| format!("fp:{value}"))
}

// TIER: unit — a string key is fingerprinted; a missing key fingerprints to
// the empty slot (the keyless probe shares one slot per URL).
// PARITY: agent/model_metadata_memo_keys.py lines 23-24
#[test]
fn plain_and_keyless_keys_use_the_fingerprint_slot() {
    assert_eq!(
        endpoint_memo_key(
            "https://api.example/v1",
            ApiKeyRef::Plain("sk-test"),
            fingerprint
        ),
        (
            "https://api.example/v1".to_owned(),
            "fp:sk-test".to_owned()
        )
    );
    assert_eq!(
        endpoint_memo_key("https://api.example/v1", ApiKeyRef::None, fingerprint),
        ("https://api.example/v1".to_owned(), "".to_owned())
    );
}

// TIER: unit — a token source with a stable cache_identity is keyed by a
// fingerprint of the identity (prefixed source:), never minted per call.
// PARITY: agent/model_metadata_memo_keys.py lines 25-27
#[test]
fn source_identity_is_fingerprinted_not_minted() {
    assert_eq!(
        endpoint_memo_key(
            "https://api.example/v1",
            ApiKeyRef::Source {
                cache_identity: "cmd:op read key"
            },
            fingerprint
        ),
        (
            "https://api.example/v1".to_owned(),
            "source:fp:cmd:op read key".to_owned()
        )
    );
}

// TIER: unit — any other callable gets a slot by object identity, never the
// keyless one: a keyless 401 memoized as {} must not answer it.
// PARITY: agent/model_metadata_memo_keys.py line 28
#[test]
fn minted_callable_gets_its_own_slot() {
    assert_eq!(
        endpoint_memo_key(
            "https://api.example/v1",
            ApiKeyRef::Minted { identity: 0x2a },
            fingerprint
        ),
        ("https://api.example/v1".to_owned(), "minted:2a".to_owned())
    );
}

// TIER: unit — disk slot: keyless keeps the bare URL; minted slots never hit
// disk (in-process identity means nothing in another process); keyed ones get
// their own entry.
// PARITY: agent/model_metadata_memo_keys.py lines 31-40
#[test]
fn disk_slot_rules() {
    assert_eq!(
        endpoint_disk_slot(&("https://api.example/v1".to_owned(), "".to_owned())),
        Some("https://api.example/v1".to_owned())
    );
    assert_eq!(
        endpoint_disk_slot(&(
            "https://api.example/v1".to_owned(),
            "minted:2a".to_owned()
        )),
        None
    );
    assert_eq!(
        endpoint_disk_slot(&(
            "https://api.example/v1".to_owned(),
            "source:fp:cmd".to_owned()
        )),
        Some("https://api.example/v1 [source:fp:cmd]".to_owned())
    );
}

// TIER: unit — a rotated credential never answers another's lookup: the slot
// is part of the key, so different fingerprints never collide.
// PARITY: agent/model_metadata_memo_keys.py lines 1-5 (module contract)
#[test]
fn different_credentials_never_share_a_slot() {
    let one = endpoint_memo_key("https://api.example/v1", ApiKeyRef::Plain("key-1"), fingerprint);
    let two = endpoint_memo_key("https://api.example/v1", ApiKeyRef::Plain("key-2"), fingerprint);
    assert_ne!(one, two);
    // …and the keyless slot is its own, never shared with a keyed one.
    let keyless = endpoint_memo_key("https://api.example/v1", ApiKeyRef::None, fingerprint);
    assert_ne!(one, keyless);
}
