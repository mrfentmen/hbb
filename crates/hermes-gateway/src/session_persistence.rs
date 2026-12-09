//! Session-store persistence decisions from `gateway/session_persistence.py`
//! @ a6d60ed. Upstream behavior tests: `tests/gateway/test_session_db_recovery.py`,
//! `test_sessiondb_loop_guard.py`, `test_hosted_mux_runtime.py`.
//!
//! The 833-line mixin owns live DB handles, locks and profile-scoped opens.
//! This port carries its deterministic routing-index decisions: held rows for
//! unregistered platforms, whole-index serialization order, stale-generation
//! fencing, mirror stripping and stale-entry verdicts. Handle opens, locks and
//! disk writes stay in the gateway runtime.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - Platform resolution and `SessionEntry` parsing are injected as predicates;
//!   no plugin registry or session schema dependency is added here.
//! - `authority_persistence` is generic over any handle with a `persistence`
//!   field; the Rust caller passes the handle itself.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};

/// Self-documenting sentinel written first into the legacy mirror
/// (`session_persistence.py:27-33`).
pub const SESSIONS_JSON_README: &str = "LEGACY MIRROR of the gateway routing index (the primary copy lives in the gateway_routing table in ~/.hermes/state.db). Maps messaging session keys (agent:main:<platform>:...) to active session IDs. This is NOT the session list. ALL sessions (CLI, TUI, and gateway) live in ~/.hermes/state.db and are shown by `hermes sessions list` and `/sessions`. Disable this file with `gateway.write_sessions_json: false` in config.yaml.";

/// `_is_live_system_guard` (`:62-64`): never cache or swallow the test guard.
pub fn is_live_system_guard(message: &str) -> bool {
    message.contains("live-system guard")
}

/// `_with_platform` (`:85-87`): a row with both platform fields set to *name*.
pub fn with_platform(data: &Map<String, Value>, name: &str) -> Map<String, Value> {
    let mut out = data.clone();
    out.insert("platform".to_owned(), Value::String(name.to_owned()));
    match out.get_mut("origin") {
        Some(Value::Object(origin)) => {
            origin.insert("platform".to_owned(), Value::String(name.to_owned()));
        }
        _ => {
            out.insert(
                "origin".to_owned(),
                serde_json::json!({"platform": name}),
            );
        }
    }
    out
}

fn row_platform(data: &Map<String, Value>) -> Option<&str> {
    data.get("origin")
        .and_then(Value::as_object)
        .and_then(|origin| origin.get("platform"))
        .and_then(Value::as_str)
}

/// `_fails_only_on_platform` (`:67-82`): unresolvable platform, but the row
/// parses once a stand-in platform is substituted.
pub fn fails_only_on_platform(
    data: &Map<String, Value>,
    platform_known: impl Fn(Option<&str>) -> bool,
    parses_with_standin: impl Fn(&Map<String, Value>) -> bool,
) -> bool {
    if platform_known(row_platform(data)) {
        return false;
    }
    parses_with_standin(&with_platform(data, "local"))
}

/// `_apply_to_held_row` (`:96-103`): run a whole-index verdict through a
/// stand-in platform and restore the original platform on the result.
pub fn apply_to_held_row(
    data: &Map<String, Value>,
    mut mutate: impl FnMut(&mut Map<String, Value>) -> bool,
) -> Option<Map<String, Value>> {
    let mut held = with_platform(data, "local");
    if !mutate(&mut held) {
        return None;
    }
    let original = row_platform(data).unwrap_or_default().to_owned();
    Some(with_platform(&held, &original))
}

/// `_chat_labels_meta_key` (`:380-382`).
pub fn chat_labels_meta_key(platform: &str, scope_id: Option<&str>, chat_id: &str) -> String {
    format!(
        "gateway_chat_labels:{}:{}:{}",
        platform,
        scope_id.unwrap_or_default(),
        chat_id
    )
}

/// `_routing_data_locked` (`:732-735`): held rows first, live entries win.
pub fn routing_data(
    held: &Map<String, Value>,
    live: &Map<String, Value>,
) -> Map<String, Value> {
    let mut data = held.clone();
    for (key, entry) in live {
        data.insert(key.clone(), entry.clone());
    }
    data
}

/// `_stale_entry_verdict` (`:603-673`) with recovery decisions injected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaleVerdict {
    Prune,
    Keep,
    Repoint(String),
}

pub fn stale_entry_verdict(
    entry_session_id: &str,
    local_receipt_target: Option<&str>,
    recovered_session_id: Option<&str>,
) -> StaleVerdict {
    if let Some(target) = local_receipt_target {
        return if target == entry_session_id {
            StaleVerdict::Keep
        } else {
            StaleVerdict::Repoint(target.to_owned())
        };
    }
    match recovered_session_id {
        Some(recovered) if recovered != entry_session_id => {
            StaleVerdict::Repoint(recovered.to_owned())
        }
        Some(_) => StaleVerdict::Keep,
        None => StaleVerdict::Prune,
    }
}

/// One routing generation counter and the fast-upsert ledger
/// (`_next_routing_generation_locked`, `_persist_routing_data`).
#[derive(Debug, Default)]
pub struct RoutingState {
    pub held: Map<String, Value>,
    pub live: Map<String, Value>,
    pub generation: u64,
    pub persisted_generation: u64,
    pub fast_persisted: BTreeMap<String, (u64, String)>,
    pub write_sessions_json: bool,
}

impl RoutingState {
    /// `_route_keys_for_sessions_locked` (`:117-122`), deduplicated.
    pub fn route_keys_for_sessions(&self, session_ids: &HashSet<String>) -> Vec<String> {
        let mut keys: Vec<String> = self
            .live
            .iter()
            .filter(|(_, entry)| {
                entry
                    .get("session_id")
                    .and_then(Value::as_str)
                    .is_some_and(|sid| session_ids.contains(sid))
            })
            .map(|(key, _)| key.clone())
            .collect();
        keys.extend(
            self.held
                .iter()
                .filter(|(_, row)| {
                    row.get("session_id")
                        .and_then(Value::as_str)
                        .is_some_and(|sid| session_ids.contains(sid))
                })
                .map(|(key, _)| key.clone()),
        );
        let mut seen = HashSet::new();
        keys.retain(|key| seen.insert(key.clone()));
        keys
    }

    /// `_drop_routes_locked` (`:124-130`): drop from both stores so a held copy
    /// cannot be written back by the next full save.
    pub fn drop_routes(&mut self, keys: &[String]) {
        for key in keys {
            self.live.remove(key);
            self.held.remove(key);
        }
    }

    /// `_next_routing_generation_locked` (`:683-688`): never reset.
    pub fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// `_persist_routing_data` (`:737-778`) as a decision. `db_saved` reports
    /// whether the primary write committed; `retired` keys are dropped before
    /// the mirror write so a fenced route cannot come back on legacy import.
    pub fn persist_decision(
        &mut self,
        mut data: Map<String, Value>,
        generation: u64,
        db_saved: bool,
        retired: &HashSet<String>,
    ) -> PersistDecision {
        if generation <= self.persisted_generation {
            return PersistDecision::Skipped;
        }
        for (key, (revision, entry_json)) in &self.fast_persisted {
            if *revision > generation {
                if let Ok(entry) = serde_json::from_str::<Value>(entry_json) {
                    data.insert(key.clone(), entry);
                }
            }
        }
        for key in retired {
            data.remove(key);
        }
        let write_mirror = self.write_sessions_json || !db_saved;
        self.persisted_generation = generation;
        self.fast_persisted
            .retain(|_, (revision, _)| *revision > generation);
        PersistDecision::Persist {
            data,
            write_mirror,
        }
    }
}

/// Outcome of [`RoutingState::persist_decision`].
#[derive(Debug, Clone, PartialEq)]
pub enum PersistDecision {
    Skipped,
    Persist {
        data: Map<String, Value>,
        write_mirror: bool,
    },
}

/// `_save_sessions_json` (`:780-782`): the README key leads the mirror.
pub fn sessions_json_data(data: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert(
        "_README".to_owned(),
        Value::String(SESSIONS_JSON_README.to_owned()),
    );
    for (key, entry) in data {
        out.insert(key.clone(), entry.clone());
    }
    Value::Object(out)
}

/// `strip_retired_mirror_routes` (`:143-166`) as a pure filter.
pub fn strip_retired_mirror(
    data: &Map<String, Value>,
    targets: Option<&HashSet<String>>,
    is_retired: impl Fn(&str, &str) -> bool,
) -> Map<String, Value> {
    let mut kept = Map::new();
    for (key, entry) in data {
        let sid = entry
            .as_object()
            .and_then(|entry| entry.get("session_id"))
            .and_then(Value::as_str);
        let keep = key.starts_with('_')
            || sid.is_none()
            || targets.is_some_and(|targets| !sid.is_some_and(|sid| targets.contains(sid)))
            || !sid.is_some_and(|sid| is_retired(key, sid));
        if keep {
            kept.insert(key.clone(), entry.clone());
        }
    }
    kept
}
