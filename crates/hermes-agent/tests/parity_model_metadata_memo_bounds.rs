//! Rust parity test for `agent/model_metadata_memo_bounds.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_long_lived_cache_bounds.py` tests 1-3 (the
//! module's behavioral spec): the write-path TTL sweep, the lock-pairing
//! contract for a refresh racing an expiry sweep, and the 128-entry Codex
//! bound with its oldest-stamp victim. The upstream facade seam (tests swap
//! `mm._endpoint_model_metadata_cache`) becomes `with_memos` injection here.
//! The registry is process-global like upstream, so every test uses unique
//! memo keys.

use hermes_agent::model_metadata_memo_bounds::{
    bound_codex_caches, remember_endpoint_models, with_memos, MemoKey, CODEX_CACHE_MAX,
    ENDPOINT_MODEL_CACHE_TTL,
};
use serde_json::json;
use std::collections::BTreeMap;

const NOW: f64 = 1_000_000.0;

fn key(url: &str, slot: &str) -> MemoKey {
    (url.to_owned(), slot.to_owned())
}

fn catalog(context_length: i64) -> BTreeMap<String, BTreeMap<String, serde_json::Value>> {
    let mut model = BTreeMap::new();
    model.insert("context_length".to_owned(), json!(context_length));
    let mut catalog = BTreeMap::new();
    catalog.insert("m".to_owned(), model);
    catalog
}

// TIER: unit — mirrors test_endpoint_catalog_memo_drops_expired_credentials_on
// _write: the write-path sweep drops exactly the expired entry from both
// tables (missing stamp counts as 0, boundary inclusive), the fresh entry
// survives, and the newly published key is present with its own stamp.
// PARITY: tests/agent/test_long_lived_cache_bounds.py lines 21-34
#[test]
fn endpoint_catalog_memo_drops_expired_credentials_on_write() {
    let rotated = key("https://inference.example/v1", "fp-old");
    let live = key("https://inference.example/v1", "fp-live");
    let fresh = key("https://inference.example/v1", "fp-new");

    with_memos(|tables| {
        tables.endpoint.values.clear();
        tables.endpoint.stamps.clear();
        tables.endpoint.values.insert(rotated.clone(), catalog(0));
        tables
            .endpoint
            .stamps
            .insert(rotated.clone(), NOW - ENDPOINT_MODEL_CACHE_TTL - 1.0);
        tables.endpoint.values.insert(live.clone(), catalog(0));
        tables.endpoint.stamps.insert(live.clone(), NOW - 10.0);
    });

    let published = remember_endpoint_models(fresh.clone(), catalog(1), NOW);
    assert_eq!(published, catalog(1));

    with_memos(|tables| {
        let mut keys: Vec<_> = tables.endpoint.values.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec![fresh.clone(), live.clone()]);
        let mut stamps: Vec<_> = tables.endpoint.stamps.keys().cloned().collect();
        stamps.sort();
        assert_eq!(stamps, vec![fresh.clone(), live.clone()]);
        assert_eq!(tables.endpoint.stamps[&fresh], NOW);
    });
}

// TIER: unit — mirrors test_endpoint_memo_refresh_racing_an_expiry_sweep_keeps
// _its_stamp: sweep and publish happen under one lock hold, so a refresh
// landing mid-sweep re-publishes value AND stamp as a pair after the sweep,
// and the fresh entry keeps its own stamp (never a half-published pair).
// PARITY: tests/agent/test_long_lived_cache_bounds.py lines 56-70
#[test]
fn endpoint_memo_refresh_keeps_its_stamp_across_a_sweep() {
    let stale = key("https://y.example/v1", "fp");
    with_memos(|tables| {
        tables.endpoint.values.clear();
        tables.endpoint.stamps.clear();
        tables.endpoint.values.insert(stale.clone(), catalog(0));
        tables
            .endpoint
            .stamps
            .insert(stale.clone(), NOW - ENDPOINT_MODEL_CACHE_TTL - 1.0);
    });

    // The sweep in this call pops the expired stale pair; the refresh for the
    // same key lands after it, as its own paired publish.
    remember_endpoint_models(key("https://x.example/v1", "fp"), catalog(0), NOW);
    remember_endpoint_models(stale.clone(), catalog(9), NOW);

    with_memos(|tables| {
        assert_eq!(tables.endpoint.values[&stale], catalog(9));
        assert_eq!(tables.endpoint.stamps.get(&stale), Some(&NOW));
    });
}

// TIER: unit — mirrors test_codex_context_memos_keep_the_newest_128_tokens:
// at the 128 bound the eviction victim is the oldest stamp and is dropped
// from both tables; size stays at 128; re-storing a known key evicts nothing.
// PARITY: tests/agent/test_long_lived_cache_bounds.py lines 73-83
#[test]
fn codex_context_memos_keep_the_newest_128_tokens() {
    with_memos(|tables| {
        tables.codex.context.clear();
        tables.codex.max_context.clear();
        for i in 0..128 {
            let token = format!("tok{i}");
            let mut models = BTreeMap::new();
            models.insert("gpt".to_owned(), 1);
            tables
                .codex
                .context
                .insert(token.clone(), (models, 1000.0 + i as f64));
            let mut max_context = BTreeMap::new();
            max_context.insert("gpt".to_owned(), 2);
            tables.codex.max_context.insert(token, max_context);
        }

        bound_codex_caches(&mut tables.codex, "tok-new");
        // The facade caller publishes in the same lock hold after the evict.
        tables
            .codex
            .context
            .insert("tok-new".to_owned(), (BTreeMap::new(), NOW));
        tables
            .codex
            .max_context
            .insert("tok-new".to_owned(), BTreeMap::new());

        assert_eq!(tables.codex.context.len(), CODEX_CACHE_MAX);
        assert!(!tables.codex.context.contains_key("tok0"));
        assert!(!tables.codex.max_context.contains_key("tok0"));
        assert!(tables.codex.context.contains_key("tok-new"));
        assert!(tables.codex.max_context.contains_key("tok127"));

        // Re-storing a known token never evicts another.
        bound_codex_caches(&mut tables.codex, "tok127");
        assert_eq!(tables.codex.context.len(), CODEX_CACHE_MAX);
        assert!(tables.codex.context.contains_key("tok1"));
    });
}

// TIER: unit — below the bound the eviction is a no-op, and a key already in
// the cache never triggers one even when the table is full.
// PARITY: agent/cache_bounds.py lines 20-21 (early returns)
#[test]
fn eviction_only_fires_at_the_bound_for_a_new_key() {
    with_memos(|tables| {
        tables.codex.context.clear();
        tables.codex.max_context.clear();
        for i in 0..CODEX_CACHE_MAX - 1 {
            let token = format!("tok{i}");
            tables
                .codex
                .context
                .insert(token.clone(), (BTreeMap::new(), 1000.0 + i as f64));
            tables.codex.max_context.insert(token, BTreeMap::new());
        }
        bound_codex_caches(&mut tables.codex, "tok-new");
        assert_eq!(tables.codex.context.len(), CODEX_CACHE_MAX - 1);
        assert!(!tables.codex.context.contains_key("tok-new"));
    });
}
