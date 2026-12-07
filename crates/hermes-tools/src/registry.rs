//! Tool registry — the singleton every tool registers into.
//!
//! PARITY: tools/registry.py @ b9aa928 (956 LOC, ported 1:1 for the
//! observable surfaces; see the crate docs for the handler/ownership seams).
//!
//! Tool modules register into `registry()` at startup; consumers read
//! schemas via `get_definitions` and execute via `dispatch`.
//!
//! REGISTRY LIFECYCLE (upstream anchors @ a6d60ed, tools/registry.py):
//! - `ToolRegistry::new()` starts empty at generation 0; the process
//!   singleton is `registry()` (upstream `registry = ToolRegistry()`).
//! - `register` keys tools by the verbatim name — no case or whitespace
//!   normalization exists upstream (`target[name] = ToolEntry(...)`,
//!   registry.py:845), so `"Echo"`, `"echo"`, `" echo"` are distinct tools.
//!   Same-name/same-toolset re-registration replaces in place (MCP
//!   reconnect; registry.py:836-839). A cross-toolset shadow is silently
//!   rejected (`Ok(())`; upstream logs and returns, registry.py:838-843).
//!   A plugin override of a built-in requires the operator opt-in gate and
//!   fails with `Err` (upstream raises PermissionError).
//! - `deregister` of an unknown name is a no-op `Ok(())`; removing the last
//!   tool of a toolset drops its check/alias bookkeeping
//!   (registry.py:855-909).
//! - Toolset alias registration overwrites a colliding alias with a WARN
//!   (registry.py:632-645).
//! - Every mutation bumps `generation`, which keys the resolve memo and the
//!   tool-definitions cache downstream; `dispatch` contains handler
//!   failures and never lets them poison the registry
//!   (registry.py:1037-1057).
//!
//! REGISTRY VERSIONING (O2P 251–260; parity-rejection pins below):
//! - Upstream tool schemas are NOT versioned. Verified at both oracle pins:
//!   tools/registry.py @ b9aa928 carries no version field (its only
//!   "version" match is a docker-probe comment, registry.py:204), and
//!   @ a6d60ed the word never names a schema version. The only
//!   registration-time schema checks upstream are type checks — schema must
//!   be a dict and its `parameters` key a dict (registry.py:791–799
//!   @ a6d60ed) — never a version. No version machinery exists to port.
//! - Two schema shapes coexist side by side the only way upstream supports:
//!   distinct verbatim names, each schema stored and served verbatim
//!   (`target[name] = ToolEntry(..., schema=schema, ...)`,
//!   registry.py:844-846 @ a6d60ed). Task 251 pins this.
//! - An "unknown schema version" cannot be rejected because no version is
//!   ever read (task 252, parity-rejected): a schema carrying a
//!   `schema_version` key is inert metadata, stored and served verbatim.
//! - "Migration" upstream is same-name/same-toolset re-registration
//!   replacing in place (MCP reconnect; registry.py:834–846 @ a6d60ed);
//!   before/after snapshots around that replacement are the closest
//!   observable (task 253). There is no migration path and no version gate.
//! - Duplicate names "across versions" are plain duplicate registrations:
//!   replace-in-place or silent shadow-rejection, no typed error
//!   (registry.py:822–843 @ a6d60ed). Task 254 pins both arms.
//! - The version compatibility matrix is trivially the identity — one
//!   unversioned schema contract (task 255, doc-only).
//! - INTENTIONAL DIVERGENCE (task 206): upstream has no registry size cap
//!   (registration is unbounded, registry.py:521–603 @ b9aa928). Following
//!   the task-264 precedent (`MAX_COMPOSITION_TOOLS`), `MAX_REGISTRY_TOOLS`
//!   = 1000 is our own guard, opt-in via `register_capped`; the parity
//!   `register` stays uncapped. `ToolRegistryCapacityExceeded` is the typed
//!   error.
//!
//! REGISTRY DEEP EDGES (O2K 201–210; anchors @ a6d60ed unless noted):
//! - Duplicate registration has NO typed error upstream: same-name/
//!   same-toolset replaces in place, a cross-toolset shadow logs and
//!   returns silently (registry.py:822–845). Task 201 pins both arms.
//! - No internal-name reservation exists: registration is name-agnostic —
//!   any string keys a dict slot. The nearest upstream name gate is the
//!   hosted-scope allowlist `hosted_tool_refusal`
//!   (tools/context.py:246–251) — a dispatch-time deny, not a registration
//!   rejection, and not ported (hosted scopes are outside this surface).
//!   Task 202 pins name-agnosticism.
//! - Snapshots are coherent copies under the registry lock
//!   (`_snapshot_state`, registry.py:397–401 @ b9aa928;
//!   `_snapshot_entries`, registry.py:587–589 @ a6d60ed); the port clones
//!   `Arc<ToolEntry>` under a RwLock read. Task 203 pins the invariants
//!   under concurrent registration.
//! - A deregistration cannot disturb a call in flight: `dispatch` takes the
//!   entry (`get_entry`, registry.py:430–433 @ b9aa928 / 600–604 @ a6d60ed)
//! - A deregistration cannot disturb a call in flight: `dispatch` takes the
//!   entry (`get_entry`, registry.py:430–433 @ b9aa928 / 600–604 @ a6d60ed)
//!   before the handler runs, and the map delete (registry.py:904
//!   @ a6d60ed) only drops the slot — the held entry still completes.
//!   Task 204 pins both halves.
//! - Handlers never run under the registry lock: `dispatch` fetches the
//!   entry, releases the lock, then calls (registry.py:760–779 @ b9aa928,
//!   1014–1035 @ a6d60ed). Task 205 pins this by re-entering the registry
//!   write path from inside a handler — impossible under a held lock.
//! - Golden state snapshots come from the sorted query helpers
//!   (`get_all_tool_names`, registry.py:1077–1078; `get_tool_to_toolset_map`,
//!   :1091–1092; `get_definitions` iterates the sorted requested names,
//!   :960 — all @ a6d60ed). No snapshot API exists upstream, so the golden
//!   pin is test-only (task 207).
//! - Registry error text carries names, toolsets and owner namespaces —
//!   never schema bodies (register's PermissionError text registry.py:558–563
//!   @ b9aa928; dispatch's `Unknown tool` and sanitized handler failures
//!   registry.py:763–792). Task 209 pins no schema text in any error path.
//! - Error taxonomy (task 210): `Err(String)` only for the plugin ownership
//!   gates (override without opt-in, foreign deregister); `Ok(())` silence
//!   for cross-toolset shadows and unknown-name deregistration; dispatch
//!   failures surface as `{"error": ...}` values and never mutate registry
//!   state. Limits: no size cap upstream (ours: `register_capped`);
//!   check_fn cache bounded at `CHECK_FN_CACHE_MAX` = 512; the resolve memo
//!   is bounded at 256 in toolsets.rs.
//!
//! GUARDS (O2P 256–259, verified statically at this revision):
//! - 256: this file imports only std (`sync`, `collections`), serde_json
//!   and once_cell — no local-tool module (read/write/edit/web/terminal,
//!   …) is imported, matching upstream, whose header states "no imports
//!   from model_tools or tool files" (registry.py:1–48 @ b9aa928).
//! - 257: registry tests (below) are pure value assertions — no socket,
//!   no process spawn, no filesystem.
//! - 258: no mock code — test handlers are real value-returning handlers;
//!   production paths hit the real map dispatch only.
//! - 259: test fixtures carry synthetic names only; no credential-shaped
//!   strings.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{json, Value};

pub const CHECK_FN_CACHE_BYPASS: &str = "";
const CHECK_FN_TTL_SECONDS: f64 = 30.0;
const CHECK_FN_FAILURE_GRACE_SECONDS: f64 = 60.0;
const CHECK_FN_CACHE_MAX: usize = 512;

/// Result of a tool handler: the string passed to the agent pipeline, or the
/// supported multimodal envelope.
#[derive(Debug, Clone)]
pub enum ToolResult {
    Text(String),
    /// `{"_multimodal": true, "content": [...]}` envelope.
    Multimodal(Value),
}

/// A registered tool's executable handler.
pub trait ToolHandler: Send + Sync {
    /// Invoke the handler with the parsed args plus the dispatch kwargs
    /// (`task_id`, `user_task`) that Python handlers receive.
    fn call(&self, args: Value, task_id: Option<&str>, user_task: Option<&str>) -> ToolResult;
}

/// Availability probe (Python `check_fn`). Exceptions are swallowed by the
/// caller exactly like upstream.
pub trait CheckFn: Send + Sync {
    fn check(&self) -> bool;
}

/// Stable identity for a check_fn so the TTL cache can key on it.
pub struct CheckFnEntry {
    pub id: usize,
    pub name: &'static str,
    pub probe: Arc<dyn CheckFn>,
}

impl CheckFnEntry {
    fn new(probe: Arc<dyn CheckFn>, name: &'static str) -> Self {
        // Identity follows the Arc pointer: two registrations passing the
        // same Arc share one cache entry (mirrors Python's callable-identity
        // cache keys).
        let id = std::sync::Arc::as_ptr(&probe) as *const u8 as usize;
        CheckFnEntry { id, name, probe }
    }
}

/// Optional zero-arg callable returning schema overrides applied at
/// `get_definitions()` time.
pub type DynamicOverrides = dyn Fn() -> Value + Send + Sync;

/// Metadata for a single registered tool.
pub struct ToolEntry {
    pub name: String,
    pub toolset: String,
    pub schema: Value,
    pub handler: Arc<dyn ToolHandler>,
    pub check_fn: Option<Arc<CheckFnEntry>>,
    pub requires_env: Vec<String>,
    pub description: String,
    pub emoji: String,
    pub max_result_size_chars: Option<i64>,
    pub dynamic_schema_overrides: Option<Arc<DynamicOverrides>>,
    /// Python handler module (`handler.__globals__["__name__"]` equivalent),
    /// used by the plugin-override ownership policy.
    pub owner_module: Option<String>,
}

/// Shared check_fn cache keyed by (check_fn id, scope).
#[derive(Default)]
pub struct CheckFnCache {
    cache: Mutex<HashMap<(usize, String), (f64, bool)>>,
    last_good: Mutex<HashMap<(usize, String), f64>>,
}

impl CheckFnCache {
    pub fn prune(&self, now: f64) {
        let mut cache = self.cache.lock().expect("cache lock");
        let mut last_good = self.last_good.lock().expect("last_good lock");
        cache.retain(|_, (ts, _)| now - *ts < CHECK_FN_TTL_SECONDS);
        last_good.retain(|_, ts| now - *ts < CHECK_FN_FAILURE_GRACE_SECONDS);
        while cache.len() >= CHECK_FN_CACHE_MAX {
            let key = cache.keys().next().cloned();
            if let Some(key) = key {
                cache.remove(&key);
            } else {
                break;
            }
        }
        while last_good.len() >= CHECK_FN_CACHE_MAX {
            let key = last_good.keys().next().cloned();
            if let Some(key) = key {
                last_good.remove(&key);
            } else {
                break;
            }
        }
    }

    /// `_check_fn_cached`: bool(fn()), TTL-cached, flake-suppressed.
    ///
    /// PARITY: tools/registry.py _check_fn_cached @ b9aa928 (271–339)
    pub fn cached(&self, check: &CheckFnEntry, scope: &str) -> bool {
        let now = monotonic();
        if scope == CHECK_FN_CACHE_BYPASS {
            return check.probe.check();
        }
        let key = (check.id, scope.to_string());
        {
            let cache = self.cache.lock().expect("cache lock");
            self.prune_lock(&cache, now);
            if let Some((ts, value)) = cache.get(&key) {
                if now - *ts < CHECK_FN_TTL_SECONDS {
                    return *value;
                }
            }
        }
        let value = check.probe.check();
        {
            let mut cache = self.cache.lock().expect("cache lock");
            let mut last_good = self.last_good.lock().expect("last_good lock");
            self.prune_caches(&mut cache, &mut last_good, now);
            if value {
                last_good.insert(key.clone(), now);
                cache.insert(key, (now, true));
                return true;
            }
            if let Some(last) = last_good.get(&key) {
                if now - *last < CHECK_FN_FAILURE_GRACE_SECONDS {
                    // Recent success -> treat as a flake; serve last-good and
                    // do NOT cache the failure.
                    return true;
                }
            }
            cache.insert(key, (now, false));
            false
        }
    }

    /// `get_cached_check_fn_result`: never runs the probe.
    pub fn get_cached(&self, check: &CheckFnEntry, scope: &str) -> Option<bool> {
        let now = monotonic();
        if scope == CHECK_FN_CACHE_BYPASS {
            return None;
        }
        let cache = self.cache.lock().expect("cache lock");
        let (ts, value) = cache.get(&(check.id, scope.to_string()))?;
        if now - *ts < CHECK_FN_TTL_SECONDS {
            Some(*value)
        } else {
            None
        }
    }

    pub fn invalidate(&self) {
        self.cache.lock().expect("cache lock").clear();
        self.last_good.lock().expect("last_good lock").clear();
    }

    fn prune_lock(&self, cache: &HashMap<(usize, String), (f64, bool)>, now: f64) {
        let _ = cache; // prune happens under write paths; read path leaves stale rows
        let _ = now;
    }

    fn prune_caches(
        &self,
        cache: &mut HashMap<(usize, String), (f64, bool)>,
        last_good: &mut HashMap<(usize, String), f64>,
        now: f64,
    ) {
        cache.retain(|_, (ts, _)| now - *ts < CHECK_FN_TTL_SECONDS);
        last_good.retain(|_, ts| now - *ts < CHECK_FN_FAILURE_GRACE_SECONDS);
        while cache.len() >= CHECK_FN_CACHE_MAX {
            let key = cache.keys().next().cloned();
            if let Some(key) = key {
                cache.remove(&key);
            } else {
                break;
            }
        }
    }
}

static MONO_EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn monotonic() -> f64 {
    let epoch = MONO_EPOCH.get_or_init(std::time::Instant::now);
    epoch.elapsed().as_secs_f64()
}

/// The singleton registry.
pub struct ToolRegistry {
    inner: RwLock<RegistryInner>,
    pub check_fn_cache: CheckFnCache,
}

struct RegistryInner {
    tools: HashMap<String, Arc<ToolEntry>>,
    // toolset -> first-registered check_fn identity (classification only).
    toolset_checks: HashMap<String, usize>,
    toolset_aliases: HashMap<String, String>,
    plugin_override_policy: HashMap<String, bool>,
    generation: u64,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        ToolRegistry {
            inner: RwLock::new(RegistryInner {
                tools: HashMap::new(),
                toolset_checks: HashMap::new(),
                toolset_aliases: HashMap::new(),
                plugin_override_policy: HashMap::new(),
                generation: 0,
            }),
            check_fn_cache: CheckFnCache::default(),
        }
    }

    /// Generation counter for cache-keying (registry mutations bump it).
    pub fn generation_public(&self) -> u64 {
        self.inner.read().expect("lock").generation
    }

    fn snapshot_entries(&self) -> Vec<Arc<ToolEntry>> {
        let inner = self.inner.read().expect("lock");
        let mut entries: Vec<Arc<ToolEntry>> = inner.tools.values().cloned().collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        entries
    }

    /// Register a tool. Called by tool modules at startup.
    ///
    /// PARITY: tools/registry.py ToolRegistry.register @ b9aa928 (521–603)
    #[allow(clippy::too_many_arguments)]
    pub fn register(
        &self,
        name: &str,
        toolset: &str,
        schema: Value,
        handler: Arc<dyn ToolHandler>,
        check_fn: Option<Arc<dyn CheckFn>>,
        check_fn_name: Option<&'static str>,
        requires_env: Vec<String>,
        description: Option<String>,
        emoji: Option<String>,
        max_result_size_chars: Option<i64>,
        dynamic_schema_overrides: Option<Arc<DynamicOverrides>>,
        owner_module: Option<String>,
        override_allowed: bool,
    ) -> Result<(), String> {
        let mut inner = self.inner.write().expect("lock");
        let existing = inner.tools.get(name).cloned();
        let mut raised: Option<String> = None;
        if let Some(existing) = &existing {
            if existing.toolset != toolset {
                if override_allowed {
                    // Plugin ownership opt-in gate (same policy upstream).
                    if let Some(owner) = &owner_module {
                        if owner.starts_with("hermes_plugins.")
                            && !inner
                                .plugin_override_policy
                                .get(owner)
                                .copied()
                                .unwrap_or(false)
                            && existing
                                .owner_module
                                .as_deref()
                                .map(|o| o != owner)
                                .unwrap_or(true)
                        {
                            raised = Some(format!(
                                "Plugin module {owner:?} cannot override built-in tool {name:?} without operator opt-in (allow_tool_override)."
                            ));
                        }
                    }
                    if raised.is_none() {
                        // Explicit opt-in: replace.
                    }
                } else {
                    // Reject every cross-toolset shadow.
                    return Ok(());
                }
            }
            if let Some(msg) = raised {
                return Err(msg);
            }
        }
        let check_entry = check_fn.map(|probe| {
            Arc::new(CheckFnEntry::new(
                probe,
                check_fn_name.unwrap_or("check_fn"),
            ))
        });
        let description = description.unwrap_or_else(|| {
            schema
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        });
        if let Some(check) = &check_entry {
            if !inner.toolset_checks.contains_key(toolset) {
                inner.toolset_checks.insert(toolset.to_string(), check.id);
            }
        }
        inner.tools.insert(
            name.to_string(),
            Arc::new(ToolEntry {
                name: name.to_string(),
                toolset: toolset.to_string(),
                schema,
                handler,
                check_fn: check_entry,
                requires_env,
                description,
                emoji: emoji.unwrap_or_default(),
                max_result_size_chars,
                dynamic_schema_overrides,
                owner_module,
            }),
        );
        inner.generation += 1;
        Ok(())
    }

    /// Remove a tool, gated by the plugin-override ownership policy for
    /// non-MCP toolsets.
    ///
    /// PARITY: tools/registry.py ToolRegistry.deregister @ b9aa928 (605–672)
    pub fn deregister(&self, name: &str, caller_module: Option<&str>) -> Result<(), String> {
        let mut inner = self.inner.write().expect("lock");
        let Some(entry) = inner.tools.get(name).cloned() else {
            return Ok(());
        };
        if !entry.toolset.starts_with("mcp-") {
            if let Some(caller) = caller_module {
                let caller_root = caller.split('.').take(2).collect::<Vec<_>>().join(".");
                let owner_root = entry
                    .owner_module
                    .as_deref()
                    .map(|o| o.split('.').take(2).collect::<Vec<_>>().join("."))
                    .unwrap_or_default();
                let same_plugin = entry.owner_module.is_some() && caller_root == owner_root;
                if caller.starts_with("hermes_plugins.")
                    && !same_plugin
                    && !inner
                        .plugin_override_policy
                        .get(&caller_root)
                        .copied()
                        .unwrap_or(false)
                {
                    return Err(format!(
                        "Plugin module {caller:?} cannot deregister tool {name:?} (toolset {:?}) without operator opt-in (allow_tool_override).",
                        entry.toolset
                    ));
                }
            }
        }
        inner.tools.remove(name);
        let toolset_still_exists = inner.tools.values().any(|e| e.toolset == entry.toolset);
        if !toolset_still_exists {
            inner.toolset_checks.remove(&entry.toolset);
            inner
                .toolset_aliases
                .retain(|_, target| target != &entry.toolset);
        }
        inner.generation += 1;
        Ok(())
    }

    /// Number of registered tools (capacity-guard read seam, task 206).
    pub fn registered_count(&self) -> usize {
        self.inner.read().expect("lock").tools.len()
    }

    /// Registration under our own size cap (task 206).
    ///
    /// INTENTIONAL DIVERGENCE: upstream has no registry size cap (see the
    /// module REGISTRY VERSIONING section). The parity `register` stays
    /// uncapped; this opt-in variant fails typed when the registry already
    /// holds `MAX_REGISTRY_TOOLS` entries. `Ok(Ok(()))` = registered;
    /// `Ok(Err(_))` = the parity register verdict (plugin ownership gate);
    /// `Err(_)` = capacity exceeded.
    #[allow(clippy::too_many_arguments)]
    pub fn register_capped(
        &self,
        name: &str,
        toolset: &str,
        schema: Value,
        handler: Arc<dyn ToolHandler>,
        check_fn: Option<Arc<dyn CheckFn>>,
        check_fn_name: Option<&'static str>,
        requires_env: Vec<String>,
        description: Option<String>,
        emoji: Option<String>,
        max_result_size_chars: Option<i64>,
        dynamic_schema_overrides: Option<Arc<DynamicOverrides>>,
        owner_module: Option<String>,
        override_allowed: bool,
    ) -> Result<Result<(), String>, ToolRegistryCapacityExceeded> {
        let registered = self.registered_count();
        if registered >= MAX_REGISTRY_TOOLS {
            return Err(ToolRegistryCapacityExceeded {
                limit: MAX_REGISTRY_TOOLS,
                registered,
            });
        }
        let verdict = self.register(
            name,
            toolset,
            schema,
            handler,
            check_fn,
            check_fn_name,
            requires_env,
            description,
            emoji,
            max_result_size_chars,
            dynamic_schema_overrides,
            owner_module,
            override_allowed,
        );
        Ok(verdict)
    }

    pub fn register_plugin_override_policy(&self, module_namespace: &str, allowed: bool) {
        self.inner
            .write()
            .expect("lock")
            .plugin_override_policy
            .insert(module_namespace.to_string(), allowed);
    }

    pub fn register_toolset_alias(&self, alias: &str, toolset: &str) {
        let mut inner = self.inner.write().expect("lock");
        if let Some(existing) = inner.toolset_aliases.get(alias) {
            if existing != toolset {
                eprintln!(
                    "[hermes-tools] WARN: toolset alias collision: '{alias}' ({existing}) overwritten by {toolset}"
                );
            }
        }
        inner
            .toolset_aliases
            .insert(alias.to_string(), toolset.to_string());
        inner.generation += 1;
    }

    pub fn get_registered_toolset_aliases(&self) -> HashMap<String, String> {
        self.inner.read().expect("lock").toolset_aliases.clone()
    }

    pub fn get_toolset_alias_target(&self, alias: &str) -> Option<String> {
        self.inner
            .read()
            .expect("lock")
            .toolset_aliases
            .get(alias)
            .cloned()
    }

    // ── query helpers ────────────────────────────────────────────────────

    pub fn get_entry(&self, name: &str) -> Option<Arc<ToolEntry>> {
        self.inner.read().expect("lock").tools.get(name).cloned()
    }

    pub fn get_registered_toolset_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .snapshot_entries()
            .iter()
            .map(|e| e.toolset.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn get_tool_names_for_toolset(&self, toolset: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .snapshot_entries()
            .iter()
            .filter(|e| e.toolset == toolset)
            .map(|e| e.name.clone())
            .collect();
        names.sort();
        names
    }

    /// OpenAI-format tool schemas for the requested tool names, filtered by
    /// check_fn availability.
    ///
    /// PARITY: tools/registry.py ToolRegistry.get_definitions @ b9aa928
    /// (676–729)
    pub fn get_definitions(&self, tool_names: &HashSet<String>, quiet: bool) -> Vec<Value> {
        let entries_by_name: HashMap<String, Arc<ToolEntry>> = self
            .snapshot_entries()
            .into_iter()
            .map(|e| (e.name.clone(), e))
            .collect();
        let mut result: Vec<Value> = Vec::new();
        let mut check_results: HashMap<usize, bool> = HashMap::new();
        let scope = self.cache_scope();
        let mut names: Vec<&String> = tool_names.iter().collect();
        names.sort();
        for name in names {
            let Some(entry) = entries_by_name.get(name) else {
                continue;
            };
            if let Some(check) = &entry.check_fn {
                let verdict = *check_results
                    .entry(check.id)
                    .or_insert_with(|| self.check_fn_cache.cached(check, &scope));
                if !verdict {
                    if !quiet {
                        eprintln!("[hermes-tools] DEBUG: Tool {name} unavailable (check failed)");
                    }
                    continue;
                }
            }
            let mut schema_with_name = entry.schema.clone();
            if let Some(obj) = schema_with_name.as_object_mut() {
                obj.insert("name".to_string(), json!(entry.name));
            }
            if let Some(overrides) = &entry.dynamic_schema_overrides {
                let overrides = overrides();
                if let Some(over_obj) = overrides.as_object() {
                    if let Some(obj) = schema_with_name.as_object_mut() {
                        for (k, v) in over_obj {
                            obj.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            result.push(json!({"type": "function", "function": schema_with_name}));
        }
        result
    }

    /// Execute a tool handler by name; normalizes to string / multimodal.
    ///
    /// PARITY: tools/registry.py ToolRegistry.dispatch @ b9aa928 (760–792)
    pub fn dispatch(
        &self,
        name: &str,
        args: Value,
        task_id: Option<&str>,
        user_task: Option<&str>,
    ) -> Value {
        let Some(entry) = self.get_entry(name) else {
            return json!({"error": format!("Unknown tool: {name}")});
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            entry.handler.call(args, task_id, user_task)
        }));
        match result {
            Ok(ToolResult::Text(s)) => json!(s),
            Ok(ToolResult::Multimodal(m)) => m,
            Err(_) => json!({
                "error": "Tool execution failed: ToolPanic: handler panicked"
            }),
        }
    }

    pub fn get_max_result_size(&self, name: &str, default: Option<i64>) -> i64 {
        if let Some(entry) = self.get_entry(name) {
            if let Some(limit) = entry.max_result_size_chars {
                return limit;
            }
        }
        default.unwrap_or(100_000)
    }

    pub fn get_all_tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .snapshot_entries()
            .iter()
            .map(|e| e.name.clone())
            .collect();
        names.sort();
        names
    }

    pub fn get_schema(&self, name: &str) -> Option<Value> {
        self.get_entry(name).map(|e| e.schema.clone())
    }

    pub fn get_toolset_for_tool(&self, name: &str) -> Option<String> {
        self.get_entry(name).map(|e| e.toolset.clone())
    }

    pub fn get_emoji(&self, name: &str, default: &str) -> String {
        self.get_entry(name)
            .map(|e| {
                if e.emoji.is_empty() {
                    default.to_string()
                } else {
                    e.emoji.clone()
                }
            })
            .unwrap_or_else(|| default.to_string())
    }

    pub fn get_tool_to_toolset_map(&self) -> HashMap<String, String> {
        self.snapshot_entries()
            .into_iter()
            .map(|e| (e.name.clone(), e.toolset.clone()))
            .collect()
    }

    fn toolset_has_exposable_tools(&self, toolset: &str, entries: &[Arc<ToolEntry>]) -> bool {
        let scope = self.cache_scope();
        let mut check_results: HashMap<usize, bool> = HashMap::new();
        for entry in entries {
            if entry.toolset != toolset {
                continue;
            }
            let Some(check) = &entry.check_fn else {
                return true;
            };
            let verdict = *check_results
                .entry(check.id)
                .or_insert_with(|| self.check_fn_cache.cached(check, &scope));
            if verdict {
                return true;
            }
        }
        false
    }

    pub fn is_toolset_available(&self, toolset: &str) -> bool {
        let entries = self.snapshot_entries();
        self.toolset_has_exposable_tools(toolset, &entries)
    }

    pub fn check_toolset_requirements(&self) -> HashMap<String, bool> {
        let entries = self.snapshot_entries();
        let mut toolsets: Vec<String> = entries.iter().map(|e| e.toolset.clone()).collect();
        toolsets.sort();
        toolsets.dedup();
        toolsets
            .into_iter()
            .map(|t| {
                let ok = self.toolset_has_exposable_tools(&t, &entries);
                (t, ok)
            })
            .collect()
    }

    pub fn get_available_toolsets(&self) -> HashMap<String, Value> {
        let entries = self.snapshot_entries();
        let mut toolsets: HashMap<String, Value> = HashMap::new();
        for entry in &entries {
            let ts = entry.toolset.clone();
            let slot = toolsets.entry(ts.clone()).or_insert_with(|| {
                let available = self.toolset_has_exposable_tools(&ts, &entries);
                json!({
                    "available": available,
                    "tools": Vec::<String>::new(),
                    "description": "",
                    "requirements": Vec::<String>::new(),
                })
            });
            if let Some(obj) = slot.as_object_mut() {
                obj.get_mut("tools")
                    .and_then(Value::as_array_mut)
                    .unwrap()
                    .push(json!(entry.name.clone()));
                for env in &entry.requires_env {
                    let reqs = obj
                        .get_mut("requirements")
                        .and_then(Value::as_array_mut)
                        .unwrap();
                    if !reqs.iter().any(|v| v.as_str() == Some(env)) {
                        reqs.push(json!(env.clone()));
                    }
                }
            }
        }
        toolsets
    }

    pub fn get_toolset_requirements(&self) -> HashMap<String, Value> {
        let entries = self.snapshot_entries();
        let inner = self.inner.read().expect("lock");
        let mut result: HashMap<String, Value> = HashMap::new();
        for entry in &entries {
            let ts = entry.toolset.clone();
            let slot = result.entry(ts.clone()).or_insert_with(|| {
                let check_id = inner.toolset_checks.get(&ts).copied();
                json!({
                    "name": ts.clone(),
                    "env_vars": Vec::<String>::new(),
                    "check_fn": check_id.map(|id| json!(id)).unwrap_or(Value::Null),
                    "setup_url": Value::Null,
                    "tools": Vec::<String>::new(),
                })
            });
            if let Some(obj) = slot.as_object_mut() {
                let tools = obj.get_mut("tools").and_then(Value::as_array_mut).unwrap();
                if !tools.iter().any(|v| v.as_str() == Some(&entry.name)) {
                    tools.push(json!(entry.name.clone()));
                }
                for env in &entry.requires_env {
                    let envs = obj
                        .get_mut("env_vars")
                        .and_then(Value::as_array_mut)
                        .unwrap();
                    if !envs.iter().any(|v| v.as_str() == Some(env)) {
                        envs.push(json!(env.clone()));
                    }
                }
            }
        }
        result
    }

    pub fn check_tool_availability(&self, quiet: bool) -> (Vec<String>, Vec<Value>) {
        let entries = self.snapshot_entries();
        let mut toolsets: Vec<String> = entries.iter().map(|e| e.toolset.clone()).collect();
        toolsets.sort();
        toolsets.dedup();
        let mut available: Vec<String> = Vec::new();
        let mut unavailable: Vec<Value> = Vec::new();
        for ts in &toolsets {
            let ts_entries: Vec<Arc<ToolEntry>> = entries
                .iter()
                .filter(|e| &e.toolset == ts)
                .cloned()
                .collect();
            if self.toolset_has_exposable_tools(ts, &entries) {
                available.push(ts.clone());
            } else {
                unavailable.push(json!({
                    "name": ts,
                    "env_vars": ts_entries.first().map(|e| e.requires_env.clone()).unwrap_or_default(),
                    "tools": ts_entries.iter().map(|e| json!(e.name.clone())).collect::<Vec<_>>(),
                }));
            }
        }
        let _ = quiet;
        (available, unavailable)
    }

    /// Cache scope seam: multiplex profile isolation (agent/secret_scope)
    /// deferred — single-profile processes keep the process-wide cache.
    pub fn cache_scope(&self) -> String {
        String::new()
    }
}

/// Module-level singleton (tools/registry.py `registry = ToolRegistry()`).
pub fn registry() -> &'static ToolRegistry {
    static REG: once_cell::sync::OnceCell<ToolRegistry> = once_cell::sync::OnceCell::new();
    REG.get_or_init(ToolRegistry::new)
}

/// Registry size cap (task 206 — our own guard; upstream has none, see the
/// module REGISTRY VERSIONING section).
pub const MAX_REGISTRY_TOOLS: usize = 1000;

/// A registration attempt hit `MAX_REGISTRY_TOOLS`.
///
/// INTENTIONAL DIVERGENCE: no upstream analog — upstream registration is
/// unbounded (see module doc). Only `register_capped` produces this; the
/// parity `register` never fails on size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRegistryCapacityExceeded {
    /// The cap that was exceeded (`MAX_REGISTRY_TOOLS`).
    pub limit: usize,
    /// How many tools the registry already held.
    pub registered: usize,
}

impl std::fmt::Display for ToolRegistryCapacityExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "registry holds {} tools, at the cap of {}",
            self.registered, self.limit
        )
    }
}

impl std::error::Error for ToolRegistryCapacityExceeded {}

/// JSON error string for tool handlers.
///
/// PARITY: tools/registry.py tool_error @ b9aa928 (930–941)
pub fn tool_error(message: impl Into<String>, extra: &[(String, Value)]) -> String {
    let mut result = serde_json::Map::new();
    result.insert("error".to_string(), json!(message.into()));
    for (k, v) in extra {
        result.insert(k.clone(), v.clone());
    }
    serde_json::to_string(&Value::Object(result)).expect("json")
}

/// JSON result string for tool handlers.
///
/// PARITY: tools/registry.py tool_result @ b9aa928 (944–953)
pub fn tool_result(data: Value) -> String {
    serde_json::to_string(&data).expect("json")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EchoHandler;
    impl ToolHandler for EchoHandler {
        fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            ToolResult::Text(args["value"].as_str().unwrap_or("").to_string())
        }
    }

    #[test]
    fn register_and_dispatch() {
        let r = ToolRegistry::new();
        r.register(
            "echo",
            "web",
            json!({"description": "echo", "properties": {"value": {"type": "string"}}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register");
        assert_eq!(r.get_all_tool_names(), vec!["echo".to_string()]);
        let out = r.dispatch("echo", json!({"value": "hi"}), None, None);
        assert_eq!(out, json!("hi"));
        let defs = r.get_definitions(&HashSet::from(["echo".to_string()]), false);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0]["function"]["name"], json!("echo"));
    }

    // Task 162 parity pin: upstream registers and looks names up verbatim —
    // no case or whitespace normalization anywhere in tools/registry.py
    // (register stores `target[name] = ToolEntry(...)` at registry.py:845;
    // lookup is a plain dict get). Normalizing here would break 1:1
    // behavior, so sensitivity is pinned instead.
    #[test]
    fn names_are_case_and_whitespace_sensitive() {
        let r = ToolRegistry::new();
        for name in ["echo", "Echo", " echo"] {
            r.register(
                name,
                "web",
                json!({"description": name, "properties": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect("register");
        }
        assert_eq!(
            r.get_all_tool_names(),
            vec![" echo".to_string(), "Echo".to_string(), "echo".to_string()]
        );
        assert_eq!(r.get_schema("Echo").unwrap()["description"], json!("Echo"));
        assert_eq!(
            r.get_schema(" echo").unwrap()["description"],
            json!(" echo")
        );
        assert_eq!(r.get_schema("echo").unwrap()["description"], json!("echo"));
        // Unregistered case/whitespace variants are unknown, not aliases.
        assert!(r.get_schema("ECHO").is_none());
        assert!(r.get_schema("echo ").is_none());
    }

    // Task 166: listing an empty registry is an error-free empty result.
    #[test]
    fn empty_registry_lists_without_error() {
        let r = ToolRegistry::new();
        assert_eq!(r.get_all_tool_names(), Vec::<String>::new());
        assert_eq!(r.get_registered_toolset_names(), Vec::<String>::new());
        assert_eq!(r.get_available_toolsets(), HashMap::new());
        assert_eq!(
            r.check_tool_availability(false),
            (Vec::<String>::new(), Vec::<Value>::new())
        );
        assert!(r.get_definitions(&HashSet::new(), false).is_empty());
    }

    // Task 201 parity pin: duplicate registration has NO typed error
    // upstream. Same name + same toolset replaces in place (MCP reconnect,
    // registry.py:834-846 @ a6d60ed); same name + different toolset is a
    // silent shadow-rejection (log + `return`, registry.py:837-844) — the
    // Rust port mirrors both with Ok(()).
    #[test]
    fn duplicate_registration_replaces_or_silently_rejects() {
        let r = ToolRegistry::new();
        r.register(
            "dup",
            "core",
            json!({"description": "first", "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("first register");
        let gen_after_first = r.generation_public();
        // Same name + same toolset: replace in place, no error.
        r.register(
            "dup",
            "core",
            json!({"description": "second", "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("same-toolset re-register must not error");
        assert_eq!(
            r.get_schema("dup").unwrap()["description"],
            json!("second"),
            "same-name/same-toolset re-registration replaces in place"
        );
        assert_eq!(r.generation_public(), gen_after_first + 1);
        assert_eq!(r.registered_count(), 1);
        // Same name + different toolset: silently rejected — Ok(()), the
        // original entry stays, and no generation bump (upstream returns
        // before the insert and the bump).
        r.register(
            "dup",
            "other",
            json!({"description": "shadow", "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("cross-toolset shadow returns Ok");
        assert_eq!(
            r.get_schema("dup").unwrap()["description"],
            json!("second"),
            "the shadow must not replace the original"
        );
        assert_eq!(r.get_toolset_for_tool("dup").as_deref(), Some("core"));
        assert_eq!(r.generation_public(), gen_after_first + 1);
    }

    // Task 254 parity pin: "duplicate tool names across versions" resolves
    // to plain duplicate registration — upstream never discriminates by
    // schema shape or version and raises no typed error
    // (registry.py:822-846 @ a6d60ed). Two differently-shaped schemas under
    // one name end in the documented arms: replace / silent reject.
    #[test]
    fn duplicate_names_across_schema_shapes_no_typed_error() {
        let r = ToolRegistry::new();
        r.register(
            "same_name",
            "core",
            json!({"description": "v1 shape", "parameters": {"type": "object", "properties": {}}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("v1-shape register");
        // Same name, "v2-shaped" schema (no `parameters`, extra keys), same
        // toolset: replace in place, no typed error.
        r.register(
            "same_name",
            "core",
            json!({"description": "v2 shape", "input_schema": {"type": "object"}, "type": "object"}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("re-register with a different schema shape must not error");
        assert_eq!(
            r.get_schema("same_name").unwrap()["description"],
            json!("v2 shape")
        );
        // Same name + different toolset with the other shape: silent
        // rejection, still no typed error.
        r.register(
            "same_name",
            "elsewhere",
            json!({"description": "shadow v2", "input_schema": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("cross-toolset shadow returns Ok");
        assert_eq!(
            r.get_schema("same_name").unwrap()["description"],
            json!("v2 shape")
        );
    }

    // Task 202 parity pin: no internal-name reservation exists upstream —
    // registration is name-agnostic (any string keys the dict slot,
    // registry.py:844-846 @ a6d60ed). Names that look internal or
    // namespaced register verbatim like any other.
    #[test]
    fn internal_name_collision_registers_verbatim() {
        let r = ToolRegistry::new();
        for name in ["mcp__server__tool", "__internal_probe__", "all", "*"] {
            r.register(
                name,
                "core",
                json!({"description": name, "parameters": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .unwrap_or_else(|e| panic!("register {name:?} must not be rejected: {e}"));
        }
        assert_eq!(
            r.get_all_tool_names(),
            vec![
                "*".to_string(),
                "__internal_probe__".to_string(),
                "all".to_string(),
                "mcp__server__tool".to_string(),
            ]
        );
    }

    // Task 203 parity pin: snapshots are coherent copies under the registry
    // lock (`_snapshot_state`, registry.py:397-401 @ b9aa928). Under
    // concurrent registration every snapshot stays sorted and duplicate-free
    // and the final state is exactly the registered set.
    #[test]
    fn snapshots_coherent_under_concurrent_registration() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let r = Arc::new(ToolRegistry::new());
        let done = Arc::new(AtomicBool::new(false));
        let reader_done = done.clone();
        let reader = {
            let r = r.clone();
            std::thread::spawn(move || {
                while !reader_done.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                    let names = r.get_all_tool_names();
                    let mut sorted = names.clone();
                    sorted.sort();
                    assert_eq!(names, sorted, "snapshot must stay sorted");
                    let unique: HashSet<&String> = names.iter().collect();
                    assert_eq!(unique.len(), names.len(), "snapshot must be duplicate-free");
                }
            })
        };
        let writers: Vec<_> = (0..8)
            .map(|t| {
                let r = r.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        r.register(
                            &format!("t{t}_tool_{i}"),
                            "web",
                            json!({"description": "concurrent", "parameters": {}}),
                            Arc::new(EchoHandler),
                            None,
                            None,
                            vec![],
                            None,
                            None,
                            None,
                            None,
                            None,
                            false,
                        )
                        .expect("concurrent register");
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().expect("writer thread");
        }
        done.store(true, Ordering::SeqCst);
        reader.join().expect("reader thread");
        assert_eq!(
            r.get_all_tool_names().len(),
            200,
            "every registration lands"
        );
        assert_eq!(r.generation_public(), 200, "one bump per registration");
    }

    // Task 204 parity pin: a deregistration cannot disturb a call in
    // flight. `dispatch` fetches the entry before the handler runs
    // (registry.py:430-433 @ b9aa928); the map delete (registry.py:904
    // @ a6d60ed) only drops the slot, so the held entry completes and the
    // registry-level dispatch reports unknown.
    #[test]
    fn deregister_mid_call_keeps_held_entry_callable() {
        let r = ToolRegistry::new();
        r.register(
            "victim",
            "core",
            json!({"description": "victim", "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register victim");
        let held = r.get_entry("victim").expect("entry");
        r.deregister("victim", None).expect("deregister");
        // The in-flight call: the held entry still executes to completion.
        match held
            .handler
            .call(json!({"value": "mid-flight"}), None, None)
        {
            ToolResult::Text(s) => assert_eq!(s, "mid-flight"),
            other => panic!("held entry must stay callable, got {other:?}"),
        }
        // The registry-level path reports unknown after the delete.
        assert_eq!(
            r.dispatch("victim", json!({}), None, None),
            json!({"error": "Unknown tool: victim"})
        );
        assert!(r.get_entry("victim").is_none());
    }

    // Task 205 parity pin: handlers never run under the registry lock —
    // `dispatch` fetches the entry, releases the lock, then calls
    // (registry.py:760-779 @ b9aa928). Re-entering the registry WRITE path
    // from inside a handler would deadlock against any held lock; the test
    // completing is the assertion.
    struct ReentrantHandler {
        reg: std::sync::Weak<ToolRegistry>,
    }

    impl ToolHandler for ReentrantHandler {
        fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            let reg = self.reg.upgrade().expect("registry alive during dispatch");
            reg.register(
                "reentered",
                "web",
                json!({"description": "late", "parameters": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect("reentrant register");
            ToolResult::Text("reentered".to_string())
        }
    }

    #[test]
    fn handler_may_reenter_registry_without_deadlock() {
        let r = Arc::new(ToolRegistry::new());
        r.register(
            "entry",
            "core",
            json!({"description": "entry", "parameters": {}}),
            Arc::new(ReentrantHandler {
                reg: Arc::downgrade(&r),
            }),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register entry");
        assert_eq!(
            r.dispatch("entry", json!({}), None, None),
            json!("reentered")
        );
        assert_eq!(
            r.get_all_tool_names(),
            vec!["entry".to_string(), "reentered".to_string()],
            "the handler's registration took effect"
        );
    }

    // Task 206: our own capacity guard (INTENTIONAL DIVERGENCE, see module
    // doc) — `register_capped` fails typed at the cap; the parity
    // `register` is unaffected and still accepts at the cap.
    #[test]
    fn register_capped_rejects_over_capacity_typed() {
        let r = ToolRegistry::new();
        for i in 0..MAX_REGISTRY_TOOLS {
            r.register(
                &format!("cap_tool_{i}"),
                "web",
                json!({"description": "cap", "parameters": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect("fill to the cap");
        }
        assert_eq!(r.registered_count(), MAX_REGISTRY_TOOLS);
        let err = r
            .register_capped(
                "one_over",
                "web",
                json!({"description": "over", "parameters": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect_err("capped register at the cap must fail");
        assert_eq!(
            err,
            ToolRegistryCapacityExceeded {
                limit: MAX_REGISTRY_TOOLS,
                registered: MAX_REGISTRY_TOOLS
            }
        );
        assert_eq!(
            err.to_string(),
            "registry holds 1000 tools, at the cap of 1000"
        );
        assert!(
            !r.get_all_tool_names().contains(&"one_over".to_string()),
            "the capped rejection must not register"
        );
        // Under the cap both paths succeed: the capped variant wraps the
        // parity verdict.
        let fresh = ToolRegistry::new();
        let ok = fresh
            .register_capped(
                "under_cap",
                "web",
                json!({"description": "ok", "parameters": {}}),
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect("under the cap");
        ok.expect("parity verdict");
        assert_eq!(fresh.get_all_tool_names(), vec!["under_cap".to_string()]);
    }

    // Task 207: golden state snapshot over the sorted query helpers
    // (`get_all_tool_names` registry.py:1077-1078, `get_tool_to_toolset_map`
    // :1091-1092, `get_definitions` sorted-name iteration :960, all
    // @ a6d60ed). No snapshot API exists upstream; the golden values freeze
    // this port's observable state.
    #[test]
    fn registry_state_golden_snapshot() {
        let r = ToolRegistry::new();
        for (name, toolset, schema) in [
            (
                "alpha_tool",
                "toolset_a",
                json!({"description": "alpha", "parameters": {"type": "object", "properties": {"x": {"type": "string"}}}}),
            ),
            ("beta_tool", "toolset_b", json!({"description": "beta"})),
            ("gamma_tool", "toolset_a", json!({"description": "gamma"})),
        ] {
            r.register(
                name,
                toolset,
                schema,
                Arc::new(EchoHandler),
                None,
                None,
                vec![],
                None,
                None,
                None,
                None,
                None,
                false,
            )
            .expect("golden register");
        }
        // Sorted names (never insertion order).
        assert_eq!(
            r.get_all_tool_names(),
            vec![
                "alpha_tool".to_string(),
                "beta_tool".to_string(),
                "gamma_tool".to_string()
            ]
        );
        let map = r.get_tool_to_toolset_map();
        let mut expected_map = HashMap::new();
        expected_map.insert("alpha_tool".to_string(), "toolset_a".to_string());
        expected_map.insert("beta_tool".to_string(), "toolset_b".to_string());
        expected_map.insert("gamma_tool".to_string(), "toolset_a".to_string());
        assert_eq!(map, expected_map);
        // Definitions follow the SORTED requested names, schemas verbatim
        // plus the injected `name` key.
        let defs = r.get_definitions(
            &HashSet::from(["beta_tool".to_string(), "alpha_tool".to_string()]),
            false,
        );
        assert_eq!(
            defs,
            vec![
                json!({
                    "type": "function",
                    "function": {
                        "description": "alpha",
                        "parameters": {"type": "object", "properties": {"x": {"type": "string"}}},
                        "name": "alpha_tool",
                    },
                }),
                json!({
                    "type": "function",
                    "function": {"description": "beta", "name": "beta_tool"},
                }),
            ]
        );
        // Availability view: toolsets grouped, tools in snapshot order.
        let available = r.get_available_toolsets();
        assert_eq!(available.len(), 2);
        assert_eq!(available["toolset_a"]["available"], json!(true));
        assert_eq!(
            available["toolset_a"]["tools"],
            json!(["alpha_tool", "gamma_tool"])
        );
        assert_eq!(available["toolset_b"]["tools"], json!(["beta_tool"]));
    }

    // Task 251 parity pin: schemas are unversioned dicts upstream, so "two
    // schema versions side by side" is exactly what the registry already
    // supports — distinct verbatim names carrying differently-shaped
    // schemas, each stored and served verbatim (registry.py:844-846
    // @ a6d60ed).
    #[test]
    fn two_unversioned_schema_shapes_coexist() {
        let r = ToolRegistry::new();
        let schema_a = json!({
            "description": "parameters-shaped schema",
            "parameters": {"type": "object", "properties": {"q": {"type": "string"}}},
        });
        let schema_b = json!({
            "description": "input_schema-shaped schema",
            "type": "object",
            "input_schema": {"type": "object", "properties": {"u": {"type": "string"}}},
        });
        r.register(
            "shape_a",
            "core",
            schema_a.clone(),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("shape a registers");
        r.register(
            "shape_b",
            "core",
            schema_b.clone(),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("shape b registers");
        assert_eq!(
            r.get_all_tool_names(),
            vec!["shape_a".to_string(), "shape_b".to_string()]
        );
        // Each definition serves its own schema verbatim (plus the name key).
        let defs = r.get_definitions(
            &HashSet::from(["shape_a".to_string(), "shape_b".to_string()]),
            false,
        );
        assert_eq!(defs.len(), 2);
        assert_eq!(
            defs[0]["function"]["description"],
            json!("parameters-shaped schema")
        );
        assert_eq!(
            defs[1]["function"]["description"],
            json!("input_schema-shaped schema")
        );
        assert!(defs[0]["function"].get("input_schema").is_none());
        assert!(defs[1]["function"].get("parameters").is_none());
        // Raw schemas round-trip verbatim.
        assert_eq!(r.get_schema("shape_a").unwrap(), schema_a);
        assert_eq!(r.get_schema("shape_b").unwrap(), schema_b);
    }

    // Task 252 parity pin: no schema version is ever read upstream, so an
    // "unknown schema version" cannot be rejected — a version-like key in
    // the schema is inert metadata, stored and served verbatim
    // (registration checks are type-only, registry.py:791-799 @ a6d60ed).
    #[test]
    fn version_like_schema_key_is_inert() {
        let r = ToolRegistry::new();
        let versioned = json!({
            "description": "carries a version-like key",
            "schema_version": "9.9.9-unknown-to-this-port",
            "parameters": {"type": "object", "properties": {}},
        });
        r.register(
            "versioned",
            "core",
            versioned.clone(),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("an unknown schema version must NOT be rejected (upstream reads no version)");
        assert_eq!(r.get_schema("versioned").unwrap(), versioned);
        // Served verbatim through the definitions path too.
        let defs = r.get_definitions(&HashSet::from(["versioned".to_string()]), false);
        assert_eq!(defs.len(), 1);
        assert_eq!(
            defs[0]["function"]["schema_version"],
            json!("9.9.9-unknown-to-this-port")
        );
    }

    // Task 209 parity pin: registry error text carries names, toolsets and
    // owner namespaces — never schema bodies (register's PermissionError
    // text registry.py:558-563 @ b9aa928; dispatch's error paths
    // registry.py:763-792). A marker inside the schema must not surface in
    // any error path.
    struct PanickingHandler;

    impl ToolHandler for PanickingHandler {
        fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            panic!("boom");
        }
    }

    #[test]
    fn registry_error_paths_carry_no_schema_text() {
        const MARKER: &str = "SCHEMA-SECRET-MARKER-7f3a";
        let r = ToolRegistry::new();
        let marked_schema = json!({
            "description": format!("tool body {MARKER}"),
            "parameters": {"type": "object", "properties": {}},
        });
        r.register(
            "marked",
            "core",
            marked_schema,
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register marked");
        r.register(
            "boom",
            "core",
            json!({"description": MARKER}),
            Arc::new(PanickingHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register boom");
        // Unknown-name dispatch error.
        let unknown = r.dispatch("no_such_tool", json!({}), None, None);
        let unknown_text = unknown["error"].as_str().expect("error text");
        assert!(!unknown_text.contains(MARKER));
        // Panicking-handler dispatch error (upstream sanitizes exception
        // text; the schema never enters it).
        let panicked = r.dispatch("boom", json!({}), None, None);
        let panicked_text = panicked["error"].as_str().expect("error text");
        assert!(!panicked_text.contains(MARKER), "{panicked_text}");
        // Cross-toolset shadow: silent Ok — no error text exists at all, and
        // the original entry survives.
        let shadow = r.register(
            "marked",
            "other",
            json!({"description": MARKER, "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        );
        assert_eq!(shadow, Ok(()));
        assert_eq!(r.get_toolset_for_tool("marked").as_deref(), Some("core"));
        // Plugin override without operator opt-in: typed Err text names the
        // plugin namespace and the tool — not the schema.
        let denied = r.register(
            "marked",
            "plugin-ts",
            json!({"description": MARKER, "parameters": {}}),
            Arc::new(EchoHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            Some("hermes_plugins.evil".to_string()),
            true,
        );
        let denial = denied.expect_err("override without opt-in must fail");
        assert!(!denial.contains(MARKER), "{denial}");
        assert!(denial.contains("hermes_plugins.evil"), "{denial}");
        assert!(denial.contains("marked"), "{denial}");
    }
}
