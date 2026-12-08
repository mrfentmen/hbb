//! Live-agent tool-list snapshot helpers, ported from
//! `agent/tool_snapshot.py` @ a6d60ed.
//!
//! SHIM RELATIONSHIP: upstream `tools/mcp_tool_agent.py` @ a6d60ed is a
//! generated shim (`scripts/move/generate_shims.py`) that forwards every
//! import to `agent.tool_snapshot`. The real behavior lives in
//! `agent/tool_snapshot.py`; this module ports that file, not the shim.
//!
//! What this module owns: the pure snapshot algebra — tool-def name
//! extraction (`_def_name`), wire-order names (`agent_tool_names`),
//! byte-level content comparison (`_tool_defs_content_changed`), the
//! prefix-preserving merge (`_merge_preserving_prefix`), the freeze set
//! (`_frozen_tool_names`), the bounded pin journal (`_PINNED_SNAPSHOTS`),
//! pin resolution (`_pinned_tool_defs`), and the two session-gate filters
//! (`_drop_gated_carried_tools`, `_refresh_name_dependent_defs`).
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Upstream reads the live registry, toolset selection, dynamic schema
//!   rewriters, message-agent gate, memory/context-engine providers, and
//!   the session DB from inside these helpers. Those live in other lanes
//!   (registry here excepted); this module takes them as parameters
//!   (`registered`, `bridge_names`, `fresh`, `lookup_registry`,
//!   predicates) so no other lane's API is stubbed.
//! - `tool_pin_version()` (checkout sha via `hermes_cli.build_info`) is not
//!   ported: callers pass `same_code: bool` into [`pinned_tool_defs`].
//! - `refresh_agent_mcp_tools` / `restore_agent_tool_prefix` orchestration
//!   (locking, persistence, delegation-backend adoption) is caller-owned;
//!   the lock-protected publish step needs the agent struct, which lives
//!   in the agent lane. The merge, freeze, and pin pieces here are the
//!   parts with upstream unit-oracle coverage
//!   (`tests/agent/test_refresh_agent_mcp_tools.py`).
//! - Canonical JSON uses `serde_json::to_string` on `Value` (BTreeMap keys,
//!   compact separators), matching upstream
//!   `json.dumps(sort_keys=True, separators=(",", ":"))`. Upstream's
//!   `default=str` fallback has no Rust equivalent on already-parsed
//!   `Value`; a serialization failure reports "unchanged" (false), as
//!   upstream does on exception.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use serde_json::{json, Value};

/// Bound on the pin journal (`_PINNED_SNAPSHOTS_MAX`).
pub const PINNED_SNAPSHOTS_MAX: usize = 4096;

/// Toolset selection a snapshot was built from, order-free
/// (`tools.toolsets.tool_selection_key`: `(frozenset(enabled) or None,
/// frozenset(disabled or ()))`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionKey {
    pub enabled: Option<BTreeSet<String>>,
    pub disabled: BTreeSet<String>,
}

impl SelectionKey {
    pub fn new(enabled: Option<Vec<String>>, disabled: Vec<String>) -> Self {
        Self {
            enabled: enabled.map(|v| v.into_iter().collect()),
            disabled: disabled.into_iter().collect(),
        }
    }
}

/// Name of a tool definition: `(tool_def.get("function") or
/// {}).get("name", "")`.
pub fn def_name(def: &Value) -> &str {
    def.get("function")
        .and_then(|f| f.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
}

/// Names of tool definitions in wire order, unnamed entries skipped
/// (`agent_tool_names`).
pub fn agent_tool_names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .map(def_name)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

/// Byte-level diff of two serialized tool arrays (`_tool_defs_content_changed`).
/// False when either side fails to serialize.
pub fn tool_defs_content_changed(before: &[Value], after: &[Value]) -> bool {
    let dump = |defs: &[Value]| serde_json::to_string(defs).ok();
    match (dump(before), dump(after)) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}

/// Names the tools[] freeze holds back: every name availability alone can
/// bring into a build — the registered tools plus the Tool Search bridge
/// names `_frozen_tool_names`; `bridge_names` is upstream's
/// `BRIDGE_TOOL_NAMES`, passed in so this module imports no other lane).
pub fn frozen_tool_names(
    registered: &HashSet<String>,
    bridge_names: &HashSet<String>,
) -> HashSet<String> {
    registered.union(bridge_names).cloned().collect()
}

/// Fold a fresh tool snapshot into a live one without moving existing bytes
/// (`_merge_preserving_prefix`).
///
/// Ordered by `current` (the cached request prefix): a name already sent
/// keeps its slot and bytes; a live-only name is kept when still registered
/// (a `check_fn` flap) or synthesized by the bridge, else dropped; a
/// fresh-only name appends at the tail in fresh order unless in `held` (a
/// name that can only be new because a `check_fn` flipped while neither the
/// registry generation nor the selection moved).
pub fn merge_preserving_prefix(
    current: &[Value],
    new_defs: &[Value],
    registered: &HashSet<String>,
    held: &HashSet<String>,
    bridge_names: &HashSet<String>,
) -> (Vec<Value>, HashSet<String>) {
    let mut fresh: HashMap<String, &Value> = HashMap::new();
    let mut fresh_order: Vec<String> = Vec::new();
    for entry in new_defs {
        let name = def_name(entry);
        if name.is_empty() {
            continue;
        }
        if !fresh.contains_key(name) {
            fresh_order.push(name.to_string());
        }
        fresh.insert(name.to_string(), entry);
    }
    let mut merged = Vec::new();
    for entry in current {
        let name = def_name(entry);
        let replacement = fresh.remove(name);
        if replacement.is_some()
            || bridge_names.contains(name)
            || (!name.is_empty() && registered.contains(name))
        {
            merged.push(entry.clone());
        }
    }
    for name in fresh_order {
        if held.contains(&name) {
            continue;
        }
        if let Some(entry) = fresh.remove(&name) {
            merged.push(entry.clone());
        }
    }
    let names = merged
        .iter()
        .map(def_name)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    (merged, names)
}

/// Bounded `(home, session) -> (generation, selection)` journal
/// (`_PINNED_SNAPSHOTS`, oldest-first eviction past the max).
#[derive(Debug, Default)]
pub struct PinnedSnapshots {
    order: VecDeque<(String, String)>,
    map: HashMap<(String, String), (u64, SelectionKey)>,
}

impl PinnedSnapshots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember what a just-written pin was built against
    /// (`_record_pinned_snapshot`).
    pub fn record(&mut self, home: &str, session_id: &str, generation: u64, selection: SelectionKey) {
        let key = (home.to_string(), session_id.to_string());
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, (generation, selection));
        while self.map.len() > PINNED_SNAPSHOTS_MAX {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
    }

    pub fn get(&self, home: &str, session_id: &str) -> Option<&(u64, SelectionKey)> {
        self.map
            .get(&(home.to_string(), session_id.to_string()))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// `(pinned here, held)` for a restore from a session pin
/// (`_pin_restore_held`): whether this process wrote the pin (the rebuild
/// is the same conversation), and the names it holds back when neither the
/// registry generation nor the selection moved since.
pub fn pin_restore_held(
    journal: &PinnedSnapshots,
    home: &str,
    session_id: &str,
    generation: u64,
    selection: &SelectionKey,
    registered: &HashSet<String>,
    bridge_names: &HashSet<String>,
) -> (bool, HashSet<String>) {
    match journal.get(home, session_id) {
        None => (false, HashSet::new()),
        Some((gen, sel)) if *gen == generation && sel == selection => {
            (true, frozen_tool_names(registered, bridge_names))
        }
        Some(_) => (true, HashSet::new()),
    }
}

/// Resolve a stored tools[] pin to definitions (`_pinned_tool_defs`).
///
/// `saved` is either shape upstream accepts: a versioned dict's `"tools"`
/// list or a legacy bare name/def list. A dict entry keeps its bytes when
/// `same_code` (pin written by this code) or `keep_bytes`; otherwise each
/// tool takes this process's definition: `fresh` first, else
/// `lookup_registry` wrapped as `{"type": "function", "function":
/// {**schema, "name": name}}`. Unknown names resolve to `None` and drop.
pub fn pinned_tool_defs(
    saved: &[Value],
    same_code: bool,
    keep_bytes: bool,
    fresh: &HashMap<String, Value>,
    lookup_registry: &dyn Fn(&str) -> Option<Value>,
) -> Vec<Value> {
    let mut out = Vec::new();
    for item in saved {
        let name = if let Some(s) = item.as_str() {
            s.to_string()
        } else {
            def_name(item).to_string()
        };
        if item.is_object() && (same_code || keep_bytes) {
            out.push(item.clone());
            continue;
        }
        if name.is_empty() {
            continue;
        }
        if let Some(def) = fresh.get(&name) {
            out.push(def.clone());
            continue;
        }
        if let Some(schema) = lookup_registry(&name) {
            let mut function = schema.clone();
            if let Value::Object(ref mut map) = function {
                map.insert("name".to_string(), Value::String(name));
            }
            out.push(json!({"type": "function", "function": function}));
        }
    }
    out
}

/// A carried tool also passes the session-level schema gates the fresh
/// build applied (`_drop_gated_carried_tools`, judged on the merged array).
/// `keep` answers whether a carried name's gate still passes; non-carried
/// entries always stay.
pub fn drop_gated_carried_tools(
    merged: &[Value],
    carried: &HashSet<String>,
    available: &HashSet<String>,
    keep: &dyn Fn(&Value, &HashSet<String>) -> bool,
) -> Vec<Value> {
    merged
        .iter()
        .filter(|t| {
            let name = def_name(t);
            !carried.contains(name) || keep(t, available)
        })
        .cloned()
        .collect()
}

/// A restore that drops a pinned tool already moved tools[] (the cached
/// prefix is broken there), so a surviving name-dependent tool takes this
/// build's definition (`_refresh_name_dependent_defs`). Nothing dropped:
/// bytes untouched. Otherwise every tool whose name is in `dependent` is
/// rebuilt by `rebuild`; all others keep their bytes.
pub fn refresh_name_dependent_defs(
    merged: &[Value],
    dropped: &HashSet<String>,
    dependent: &HashSet<String>,
    rebuild: &dyn Fn(&Value) -> Value,
) -> Vec<Value> {
    if dropped.is_empty() {
        return merged.to_vec();
    }
    merged
        .iter()
        .map(|t| {
            if dependent.contains(def_name(t)) {
                rebuild(t)
            } else {
                t.clone()
            }
        })
        .collect()
}
