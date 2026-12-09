//! Parity tests for `agent/cache_bounds.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/agent/test_long_lived_cache_bounds.py` (memory
//! contract: rotated credentials, abandoned scopes, closed loops and long
//! idle sessions do not stay resident; capability contract: whatever is live
//! or recently used keeps being served) and the expiry/refresh shape of
//! `tests/hermes_cli/test_catalog_cache_bounds.py` (write sweeps past-deadline
//! catalogs; a refresh landing mid-sweep keeps its own TTL).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use hermes_agent::cache_bounds::{
    drop_expired, evict_oldest, live_loop_table, publish_lru, CacheSibling, LruTable,
};

const TTL: f64 = 300.0;
const NOW: f64 = 1_000_000.0;

#[test]
fn drop_expired_sweep_on_write_keeps_only_live_entries() {
    // Mirrors `test_endpoint_catalog_memo_drops_expired_credentials_on_write`.
    let mut values: HashMap<(&str, &str), &str> = HashMap::from([
        (("https://inference.example/v1", "fp-old"), "old"),
        (("https://inference.example/v1", "fp-live"), "live"),
    ]);
    let mut stamps: HashMap<(&str, &str), f64> = HashMap::from([
        (("https://inference.example/v1", "fp-old"), NOW - TTL - 1.0),
        (("https://inference.example/v1", "fp-live"), NOW - 10.0),
    ]);

    drop_expired(&mut values, &mut stamps, TTL, NOW);
    values.insert(("https://inference.example/v1", "fp-new"), "new");
    stamps.insert(("https://inference.example/v1", "fp-new"), NOW);

    assert_eq!(
        values.keys().collect::<HashSet<_>>(),
        HashSet::from([
            &("https://inference.example/v1", "fp-live"),
            &("https://inference.example/v1", "fp-new"),
        ])
    );
    assert_eq!(
        stamps.keys().collect::<HashSet<_>>(),
        HashSet::from([
            &("https://inference.example/v1", "fp-live"),
            &("https://inference.example/v1", "fp-new"),
        ])
    );
}

#[test]
fn drop_expired_boundary_and_missing_stamp() {
    // `>=` (upstream line 14): exactly `ttl` old is expired; a missing stamp
    // reads as 0, like the readers.
    let mut values: HashMap<&str, &str> =
        HashMap::from([("exact", "v"), ("fresh", "v"), ("no-stamp", "v")]);
    let mut stamps: HashMap<&str, f64> =
        HashMap::from([("exact", NOW - TTL), ("fresh", NOW - TTL + 1.0)]);
    drop_expired(&mut values, &mut stamps, TTL, NOW);
    assert!(!values.contains_key("exact"), "age == ttl is expired");
    assert!(values.contains_key("fresh"));
    assert!(
        !values.contains_key("no-stamp"),
        "missing stamp = 0, NOW - 0 >= ttl"
    );

    let mut values: HashMap<&str, &str> = HashMap::from([("young", "v")]);
    let mut stamps: HashMap<&str, f64> = HashMap::new();
    drop_expired(&mut values, &mut stamps, 10.0, 5.0);
    assert!(
        values.contains_key("young"),
        "missing stamp = 0, 5 - 0 < 10 keeps the entry"
    );
}

#[test]
fn drop_expired_leaves_stamp_only_keys_alone() {
    // The snapshot walks `values`; a stamp with no value is never popped.
    let mut values: HashMap<&str, &str> = HashMap::from([("live", "v")]);
    let mut stamps: HashMap<&str, f64> =
        HashMap::from([("live", NOW), ("orphan", NOW - TTL - 1.0)]);
    drop_expired(&mut values, &mut stamps, TTL, NOW);
    assert_eq!(values.len(), 1);
    assert!(
        stamps.contains_key("orphan"),
        "no value key: stamp untouched"
    );
}

#[test]
fn expiry_sweep_under_lock_keeps_racing_refresh_stamp() {
    // Mirrors `test_endpoint_memo_refresh_racing_an_expiry_sweep_keeps_its_stamp`:
    // every writer holds one lock from sweep to publish, so a refresh landing
    // mid-sweep waits for the sweep and its own stamp survives.
    struct Memos {
        values: HashMap<String, String>,
        stamps: HashMap<String, f64>,
    }
    let memos = Mutex::new(Memos {
        values: HashMap::from([("stale".to_string(), "old".to_string())]),
        stamps: HashMap::from([("stale".to_string(), NOW - TTL - 1.0)]),
    });

    // Main writer takes the lock first (the racing refresh must wait).
    let mut guard = memos.lock().unwrap();
    let worker = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            let mut guard = memos.lock().unwrap();
            guard.values.insert("stale".to_string(), "fresh".to_string());
            guard.stamps.insert("stale".to_string(), NOW);
        });
        // While the refresh blocks on the lock, sweep + publish the other key.
        drop_expired(&mut guard.values, &mut guard.stamps, TTL, NOW);
        guard
            .values
            .insert("other".to_string(), "x".to_string());
        guard.stamps.insert("other".to_string(), NOW);
        drop(guard);
        handle.join().unwrap();
    });
    let _ = worker;

    let guard = memos.lock().unwrap();
    assert_eq!(
        guard.values.get("stale").map(String::as_str),
        Some("fresh")
    );
    assert_eq!(guard.stamps.get("stale"), Some(&NOW));
    assert!(guard.values.contains_key("other"));
}

#[test]
fn evict_oldest_evicts_stalest_past_limit_from_cache_and_sibling() {
    let mut cache: HashMap<String, (f64, String)> = (0..3)
        .map(|i| (format!("k{i}"), (i as f64, format!("v{i}"))))
        .collect();
    let mut sibling: HashMap<String, String> = (0..3)
        .map(|i| (format!("k{i}"), format!("s{i}")))
        .collect();

    // Below limit: no eviction.
    evict_oldest(
        &mut cache,
        &"k-new".to_string(),
        |v| v.0,
        4,
        &mut [&mut sibling as &mut dyn CacheSibling<String>],
    );
    assert_eq!(cache.len(), 3);

    // Re-storing a known key never evicts another.
    evict_oldest(
        &mut cache,
        &"k1".to_string(),
        |v| v.0,
        3,
        &mut [&mut sibling as &mut dyn CacheSibling<String>],
    );
    assert_eq!(cache.len(), 3);
    assert!(cache.contains_key("k0"));

    // Past the limit: the oldest-stamped key leaves both tables.
    evict_oldest(
        &mut cache,
        &"k-new".to_string(),
        |v| v.0,
        3,
        &mut [&mut sibling as &mut dyn CacheSibling<String>],
    );
    assert!(!cache.contains_key("k0"));
    assert!(!sibling.contains_key("k0"));
    assert!(cache.contains_key("k1") && cache.contains_key("k2"));
    assert!(sibling.contains_key("k1") && sibling.contains_key("k2"));
}

#[test]
fn evict_oldest_keeps_newest_128_codex_tokens() {
    // Mirrors `test_codex_context_memos_keep_the_newest_128_tokens`.
    let mut ctx: HashMap<String, (String, f64)> = (0..128)
        .map(|i| (format!("tok{i}"), ("gpt".to_string(), 1000.0 + i as f64)))
        .collect();
    let mut max_ctx: HashMap<String, String> = (0..128)
        .map(|i| (format!("tok{i}"), "gpt".to_string()))
        .collect();
    evict_oldest(
        &mut ctx,
        &"tok-new".to_string(),
        |entry| entry.1,
        128,
        &mut [&mut max_ctx as &mut dyn CacheSibling<String>],
    );
    ctx.insert("tok-new".to_string(), ("gpt".to_string(), 1000.0 + 128.0));
    max_ctx.insert("tok-new".to_string(), "gpt".to_string());

    assert_eq!(ctx.len(), 128);
    assert!(!ctx.contains_key("tok0") && !max_ctx.contains_key("tok0"));
    assert!(ctx.contains_key("tok-new") && max_ctx.contains_key("tok127"));

    // Re-storing a known token never evicts another.
    evict_oldest(
        &mut ctx,
        &"tok127".to_string(),
        |entry| entry.1,
        128,
        &mut [&mut max_ctx as &mut dyn CacheSibling<String>],
    );
    assert_eq!(ctx.len(), 128);
    assert!(ctx.contains_key("tok1"));
}

#[test]
fn publish_lru_restored_key_goes_most_recent_and_lru_leaves() {
    let mut table: LruTable<String, String> = LruTable::new();
    let mut no_siblings: Vec<&mut dyn CacheSibling<String>> = Vec::new();
    for k in ["a", "b", "c"] {
        assert!(publish_lru(
            &mut table,
            k.to_string(),
            format!("v{k}"),
            3,
            &mut no_siblings
        )
        .is_empty());
    }
    // Re-store "a": most recent now; the next overflow must take "b", not "a".
    assert!(publish_lru(
        &mut table,
        "a".to_string(),
        "vA".to_string(),
        3,
        &mut no_siblings
    )
    .is_empty());
    let evicted = publish_lru(
        &mut table,
        "d".to_string(),
        "vd".to_string(),
        3,
        &mut no_siblings,
    );
    assert_eq!(evicted, vec!["b".to_string()]);
    assert!(!table.contains_key(&"b".to_string()));
    assert_eq!(table.get(&"a".to_string()).map(String::as_str), Some("vA"));
    assert_eq!(
        table
            .keys_in_order()
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
        vec!["c", "a", "d"]
    );
}

#[test]
fn publish_lru_overflow_evicts_from_table_and_every_sibling() {
    let mut table: LruTable<String, String> = LruTable::new();
    let mut s1: HashMap<String, String> = HashMap::new();
    let mut s2: HashMap<String, String> = HashMap::new();
    let mut returns = Vec::new();
    for k in ["k0", "k1", "k2", "k3"] {
        s1.insert(k.to_string(), "s".to_string());
        s2.insert(k.to_string(), "s".to_string());
        returns.push(publish_lru(
            &mut table,
            k.to_string(),
            "v".to_string(),
            2,
            &mut [
                &mut s1 as &mut dyn CacheSibling<String>,
                &mut s2 as &mut dyn CacheSibling<String>,
            ],
        ));
    }
    assert_eq!(returns[0], Vec::<String>::new());
    assert_eq!(returns[1], Vec::<String>::new());
    assert_eq!(returns[2], vec!["k0".to_string()]);
    assert_eq!(returns[3], vec!["k1".to_string()]);
    assert_eq!(
        table
            .keys_in_order()
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
        vec!["k2", "k3"]
    );
    for left in [&s1, &s2] {
        assert_eq!(
            left.keys().collect::<HashSet<_>>(),
            HashSet::from([&"k2".to_string(), &"k3".to_string()])
        );
    }
}

#[test]
fn publish_lru_busy_session_survives_while_quiet_is_forgotten() {
    // Mirrors `test_heal_counters_are_lru_bounded_and_no_session_is_ever_renotified`
    // at a small bound: a session touched every few inserts stays resident.
    const LIMIT: usize = 8;
    let mut table: LruTable<String, u64> = LruTable::new();
    let mut no_siblings: Vec<&mut dyn CacheSibling<String>> = Vec::new();
    for sid in ["busy", "quiet"] {
        publish_lru(&mut table, sid.to_string(), 1, LIMIT, &mut no_siblings);
    }
    for i in 0..20 {
        publish_lru(
            &mut table,
            format!("s{i}"),
            1,
            LIMIT,
            &mut no_siblings,
        );
        if i % 5 == 0 {
            publish_lru(&mut table, "busy".to_string(), 1, LIMIT, &mut no_siblings);
        }
    }
    assert!(table.len() <= LIMIT);
    assert!(table.contains_key(&"busy".to_string()));
    assert!(!table.contains_key(&"quiet".to_string()));
}

#[test]
fn publish_lru_scope_recency_pattern_bounds_all_tables_together() {
    // Mirrors the `_scope_recency` fan-out in `test_skill_command_scopes_are_lru_bounded...`:
    // one recency order plus a sibling per per-scope table, all bounded, live scope warm.
    const WATCHED: usize = 8;
    const LIMIT: usize = 2 * WATCHED;
    let mut recency: LruTable<String, ()> = LruTable::new();
    let mut by_key: HashMap<String, String> = HashMap::new();
    let mut sig_by_key: HashMap<String, String> = HashMap::new();
    let live = "live".to_string();
    for i in 0..(LIMIT + 10) {
        // The live scope is used every round, so it is never the LRU one.
        for scope in [live.clone(), format!("repo-{i}")] {
            by_key.insert(scope.clone(), "cmds".to_string());
            sig_by_key.insert(scope.clone(), "sig".to_string());
            publish_lru(
                &mut recency,
                scope,
                (),
                LIMIT,
                &mut [
                    &mut by_key as &mut dyn CacheSibling<String>,
                    &mut sig_by_key as &mut dyn CacheSibling<String>,
                ],
            );
        }
    }
    assert!(recency.len() <= LIMIT);
    assert!(by_key.len() <= LIMIT && sig_by_key.len() <= LIMIT);
    assert!(recency.contains_key(&live));
    assert!(by_key.contains_key(&live) && sig_by_key.contains_key(&live));
}

#[test]
fn live_loop_table_drops_closed_loops_and_hands_out_live_table() {
    // Mirrors `test_async_aux_semaphores_do_not_outlive_their_event_loop`.
    let mut tables: HashMap<u64, HashMap<String, u64>> = (0..5)
        .map(|id| (id, HashMap::from([("n".to_string(), id)])))
        .collect();
    let closed: HashSet<u64> = (0..5).collect();
    let live: u64 = 99;
    let table = live_loop_table(&mut tables, live, |id| closed.contains(id));
    table.insert("n".to_string(), live);
    assert_eq!(tables.keys().collect::<HashSet<_>>(), HashSet::from([&live]));

    // A fresh loop never gets a closed loop's table.
    let mut closed_now = closed.clone();
    closed_now.insert(live);
    let live2: u64 = 100;
    let table2 = live_loop_table(&mut tables, live2, |id| closed_now.contains(id));
    assert_eq!(tables.keys().collect::<HashSet<_>>(), HashSet::from([&live2]));
    assert!(table2.get("n").is_none());
    table2.insert("n".to_string(), live2);
    assert_eq!(tables[&live2]["n"], live2);
}

#[test]
fn live_loop_table_never_drops_current_loop_and_creates_missing() {
    let mut tables: HashMap<u64, HashMap<String, u64>> = HashMap::new();
    let table = live_loop_table(&mut tables, 7, |_| true);
    assert!(table.is_empty(), "missing loop starts as a fresh table");
    table.insert("n".to_string(), 1);
    // Even reporting closed, the current loop is kept.
    let table = live_loop_table(&mut tables, 7, |_| true);
    assert_eq!(table.get("n"), Some(&1));
    assert_eq!(tables.len(), 1);
}
