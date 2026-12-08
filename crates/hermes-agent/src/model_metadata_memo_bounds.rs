//! Memory bounds for `agent.model_metadata`'s per-credential in-process memos.
//!
//! PARITY: `agent/model_metadata_memo_bounds.py` @ a6d60ed (whole module,
//! lines 1-36). The memos are keyed by a credential fingerprint, and minted
//! keys (Nous agent keys, OAuth access tokens) rotate, so each rotation adds
//! a key the process never reads again. Only entries no reader can use are
//! shed: expired ones, or the oldest past a count far above any real working
//! set.
//!
//! Divergence (helpers): upstream imports `drop_expired`/`evict_oldest` from
//! `agent/cache_bounds.py` (its own ledger row); they are inlined here as
//! private helpers until that row lands, with the same snapshot-then-pop and
//! inclusive-TTL semantics so they can move without a behavior change.
//!
//! Divergence (seam and lock): upstream reaches the memo tables through a
//! deferred facade import ("tests swap the memo dicts there") and one global
//! `threading.Lock` held from sweep to publish — a sweep pops two tables, and
//! a refresh landing between the pops would keep half an entry. Here the four
//! tables live behind one global [`MEMO_TABLES`] mutex; [`with_memos`] is the
//! lock hold, and the `&mut` borrows the closure receives enforce the same
//! sweep+publish pairing the lock did. Stamps are wall-clock Unix seconds
//! (`time.time()`), `f64`, matching the negative-entry arithmetic upstream.

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use serde_json::Value;

/// PARITY: `CODEX_CACHE_MAX` (upstream lines 14-15). Same bound as
/// `agent.codex_service_tiers._MAX_CATALOGS` (128) for the same
/// token-fingerprint keys.
pub const CODEX_CACHE_MAX: usize = 128;

/// PARITY: `mm._ENDPOINT_MODEL_CACHE_TTL` (`agent/model_metadata.py` line 82).
pub const ENDPOINT_MODEL_CACHE_TTL: f64 = 300.0;

/// Upstream memo key: `(normalized_url, fingerprint_slot)` — slot is the
/// credential fingerprint (`source:…`, `minted:…`) plus the optional probe
/// header hash (`|h:…`).
pub type MemoKey = (String, String);

/// `mm._endpoint_model_metadata_cache`'s value: model slug → metadata dict.
pub type CatalogMap = BTreeMap<String, BTreeMap<String, Value>>;

/// The endpoint memo pair: value and stamp tables are always written together.
#[derive(Default)]
pub struct EndpointMemoTables {
    pub values: HashMap<MemoKey, CatalogMap>,
    pub stamps: HashMap<MemoKey, f64>,
}

/// The two Codex token memos: context (value carries its own fetched-at
/// stamp) and the sibling max-context table.
#[derive(Default)]
pub struct CodexMemoTables {
    pub context: HashMap<String, (BTreeMap<String, i64>, f64)>,
    pub max_context: HashMap<String, BTreeMap<String, i64>>,
}

/// All four memo tables behind upstream's single `MEMO_LOCK`.
#[derive(Default)]
pub struct MemoTables {
    pub endpoint: EndpointMemoTables,
    pub codex: CodexMemoTables,
}

static MEMO_TABLES: LazyLock<Mutex<MemoTables>> =
    LazyLock::new(|| Mutex::new(MemoTables::default()));

/// Hold `MEMO_LOCK`: one critical section covering every memo table. Every
/// writer of a paired memo (value + stamp, context + max-context) holds this
/// from sweep to publish — a sweep pops two tables, and a refresh landing
/// between the pops would keep half an entry (upstream lines 16-18).
pub fn with_memos<T>(f: impl FnOnce(&mut MemoTables) -> T) -> T {
    f(&mut memo_tables())
}

fn memo_tables() -> MutexGuard<'static, MemoTables> {
    MEMO_TABLES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `agent/cache_bounds.drop_expired` @ a6d60ed (lines 11-15): pop every
/// `values` key whose stamp (missing = 0, like the readers) is `ttl` old —
/// inclusive (`>=`), snapshot-then-pop, from both tables.
fn drop_expired(
    values: &mut HashMap<MemoKey, CatalogMap>,
    stamps: &mut HashMap<MemoKey, f64>,
    ttl: f64,
    now: f64,
) {
    let expired: Vec<MemoKey> = values
        .keys()
        .filter(|key| now - stamps.get(*key).copied().unwrap_or(0.0) >= ttl)
        .cloned()
        .collect();
    for key in expired {
        values.remove(&key);
        stamps.remove(&key);
    }
}

/// `agent/cache_bounds.evict_oldest` @ a6d60ed (lines 18-24), specialized to
/// the Codex pair. Make room for a NEW `key`: past [`CODEX_CACHE_MAX`], drop
/// the oldest-stamped key from the context cache and every sibling.
/// Re-storing a known token never evicts. Tie order on equal stamps follows
/// the map's iteration order here — upstream breaks ties by insertion order;
/// no upstream test pins a tie (documented divergence).
///
/// PARITY: `bound_codex_caches` (upstream lines 32-36): the caller holds
/// `MEMO_LOCK` through its publish — in Rust, call this inside [`with_memos`]
/// and publish in the same hold.
pub fn bound_codex_caches(codex: &mut CodexMemoTables, cache_key: &str) {
    if codex.context.contains_key(cache_key) || codex.context.len() < CODEX_CACHE_MAX {
        return;
    }
    let oldest = codex
        .context
        .iter()
        .min_by(|(_, a_stamp), (_, b_stamp)| {
            a_stamp
                .partial_cmp(b_stamp)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(key, _)| key.clone());
    let Some(oldest) = oldest else {
        return;
    };
    codex.context.remove(&oldest);
    codex.max_context.remove(&oldest);
}

/// Publish a `/models` catalog, sweeping expired ones (the reader refetches
/// those anyway).
///
/// PARITY: `remember_endpoint_models` (upstream lines 21-29): sweep, then
/// publish value and stamp as a pair under the lock. `now` is the fresh
/// `time.time()` the caller reads inside the hold (upstream reads it inside
/// the lock, line 25). Returns the published catalog — a fresh map, unlike
/// upstream's identity return, which no observer distinguishes (documented
/// divergence).
pub fn remember_endpoint_models(memo_key: MemoKey, cache: CatalogMap, now: f64) -> CatalogMap {
    with_memos(|tables| {
        let endpoint = &mut tables.endpoint;
        drop_expired(
            &mut endpoint.values,
            &mut endpoint.stamps,
            ENDPOINT_MODEL_CACHE_TTL,
            now,
        );
        endpoint.values.insert(memo_key.clone(), cache.clone());
        endpoint.stamps.insert(memo_key, now);
    });
    cache
}
