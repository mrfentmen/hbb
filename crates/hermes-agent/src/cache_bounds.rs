//! Bounds for long-lived in-process caches that would otherwise grow for the life of a gateway.
//!
//! PARITY: `agent/cache_bounds.py` @ a6d60ed (whole module, lines 1-48).
//!
//! Each helper sheds only what no reader can use (expired entries) or what
//! nobody has touched in the longest time (least recently used, past a count
//! far above any real working set). Callers hold their own lock where the
//! cache is shared across threads; snapshots are taken before iterating.
//!
//! TRANSLATION NOTES:
//! - Python `dict` iteration order is insertion order; `std::HashMap` has
//!   none. [`drop_expired`] and [`evict_oldest`] operate on `HashMap` (order
//!   is irrelevant there: expiry by stamp, eviction by minimum stamp). The
//!   insertion-ordered `table` of [`publish_lru`] becomes [`LruTable`], a
//!   `HashMap` plus a `VecDeque` recency order with identical observable
//!   semantics (re-store moves the key most-recent; overflow evicts from the
//!   least-recent end).
//! - `*siblings` (same keys, possibly different value types, e.g. the Codex
//!   context memo next to its max-context memo) becomes a slice of
//!   [`CacheSibling`], implemented for any `HashMap<K, V>` regardless of `V`.
//! - `live_loop_table`'s `lock` is not taken here: the caller holds its own
//!   `Mutex` guard and passes `&mut` tables (upstream docstring: "Callers
//!   hold their own lock"). Loop identity (`is not`) plus `is_closed()`
//!   becomes an `is_closed: Fn(&K) -> bool` predicate over a caller-chosen
//!   key (upstream: the asyncio loop object; here e.g. a loop id).
//! - DIVERGENCE: [`evict_oldest`] on an empty cache with `limit == 0` is a
//!   no-op; upstream raises `ValueError` from `min()` on the empty sequence.
//!   No caller uses `limit == 0` (bounds are 64/128/1024-class), and a
//!   no-op lets the caller's subsequent insert proceed.

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hash};

/// Removal of one key from a sibling table sharing [`evict_oldest`] /
/// [`publish_lru`] keys. Implemented for any `HashMap` value type so paired
/// memos (value+stamp, context+max-context) stay in step.
pub trait CacheSibling<K> {
    /// Remove `key` if present (upstream `table.pop(key, None)`).
    fn evict_key(&mut self, key: &K);
}

impl<K, V, S> CacheSibling<K> for HashMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    fn evict_key(&mut self, key: &K) {
        self.remove(key);
    }
}

/// Pop every `values` key whose stamp (missing = 0, like the readers) is
/// `ttl` old.
///
/// PARITY: `drop_expired` (upstream lines 11-15). The expired set is
/// snapshotted before any pop, so iteration never observes its own removals.
pub fn drop_expired<K, V, S>(
    values: &mut HashMap<K, V, S>,
    stamps: &mut HashMap<K, f64, S>,
    ttl: f64,
    now: f64,
) where
    K: Eq + Hash + Clone,
    S: BuildHasher,
{
    let expired: Vec<K> = values
        .keys()
        .filter(|k| now - stamps.get(*k).copied().unwrap_or(0.0) >= ttl)
        .cloned()
        .collect();
    for key in &expired {
        values.remove(key);
        stamps.remove(key);
    }
}

/// Make room for a NEW `key`: past `limit`, drop the oldest-stamped key from
/// `cache` and every sibling.
///
/// PARITY: `evict_oldest` (upstream lines 18-23). `key` already present, or
/// `len(cache) < limit`, stores without evicting. The oldest is the minimum
/// `stamp_of(value)` entry; ties resolve to whichever minimum the map
/// iterator yields first (as upstream `min()` over dict order).
pub fn evict_oldest<K, V, S, F>(
    cache: &mut HashMap<K, V, S>,
    key: &K,
    stamp_of: F,
    limit: usize,
    siblings: &mut [&mut dyn CacheSibling<K>],
) where
    K: Eq + Hash + Clone,
    S: BuildHasher,
    F: Fn(&V) -> f64,
{
    if cache.contains_key(key) || cache.len() < limit {
        return;
    }
    let oldest = cache
        .iter()
        .min_by(|a, b| {
            stamp_of(a.1)
                .partial_cmp(&stamp_of(b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(k, _)| k.clone());
    let Some(oldest) = oldest else {
        return; // empty cache with limit == 0: nothing to shed (see module docs)
    };
    cache.remove(&oldest);
    for sibling in siblings.iter_mut() {
        sibling.evict_key(&oldest);
    }
}

/// Insertion-ordered table for [`publish_lru`]: a map plus a least- to
/// most-recently-used key order. Re-storing a key moves it most-recent.
#[derive(Debug, Default)]
pub struct LruTable<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K, V> LruTable<K, V>
where
    K: Eq + Hash + Clone,
{
    /// Empty table.
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the table holds no entries.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Whether `key` is stored.
    pub fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    /// Value for `key`, if stored.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    /// Keys least- to most-recently used (for assertions/debugging).
    pub fn keys_in_order(&self) -> Vec<&K> {
        self.order.iter().collect()
    }

    fn insert_mru(&mut self, key: K, value: V) {
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    fn pop_lru(&mut self) -> Option<K> {
        let stale = self.order.pop_front()?;
        self.map.remove(&stale);
        Some(stale)
    }
}

/// Store `key` as most recently used; past `limit`, drop the least recently
/// used keys from `table` and every sibling. Returns the evicted keys (for
/// companions that are not dicts).
///
/// PARITY: `publish_lru` (upstream lines 27-38). `limit == 0` evicts even
/// the just-stored key, as upstream.
pub fn publish_lru<K, V>(
    table: &mut LruTable<K, V>,
    key: K,
    value: V,
    limit: usize,
    siblings: &mut [&mut dyn CacheSibling<K>],
) -> Vec<K>
where
    K: Eq + Hash + Clone,
{
    table.insert_mru(key, value);
    let mut evicted = Vec::new();
    while table.len() > limit {
        let Some(stale) = table.pop_lru() else {
            break;
        };
        for sibling in siblings.iter_mut() {
            sibling.evict_key(&stale);
        }
        evicted.push(stale);
    }
    evicted
}

/// `loop_key`'s table in `tables` (keyed by event-loop key); tables of loops
/// closed since the last call are dropped, since a closed loop never runs
/// again.
///
/// PARITY: `live_loop_table` (upstream lines 41-48). The caller holds its
/// own lock and passes `&mut` tables. `is_closed` answers the upstream
/// `other.is_closed()` per key; the current loop is never dropped even if it
/// reports closed. Missing entries are created via `V: Default` (upstream
/// `setdefault(loop, {})`).
pub fn live_loop_table<K, V, F>(
    tables: &mut HashMap<K, V>,
    loop_key: K,
    is_closed: F,
) -> &mut V
where
    K: Eq + Hash + Clone,
    V: Default,
    F: Fn(&K) -> bool,
{
    let stale: Vec<K> = tables
        .keys()
        .filter(|other| **other != loop_key && is_closed(*other))
        .cloned()
        .collect();
    for key in &stale {
        tables.remove(key);
    }
    tables.entry(loop_key).or_default()
}
