//! Enabled plugins that could not load because a declared Python dependency is
//! missing from the environment Hermes runs in: tell the user once per home on
//! the first turn someone watches (#134469). The memory provider has its own
//! notice (`agent_init_memory_provider.resolve_memory_provider`).
//!
//! PARITY: `agent/agent_init_plugin_deps.py` @ a6d60ed (whole module, lines
//! 1-36), including the `_warn_once`/`_unavailable_warning_key`/
//! `_warned_unavailable_providers` helpers it borrows from
//! `agent/agent_init_memory_provider.py` (lines 14-37). Divergence: upstream
//! keeps those three helpers in the memory-provider module and shares the
//! process-global dedup set with it; they live here until that ledger row
//! lands, with the same key tuple `(hermes_home_key, name, kind)` and the
//! `"unavailable"` default kind, so the set can move without a behavior
//! change. The memory-provider notice must reuse this registry, not fork it.
//!
//! Seam (matching the crate's other dependency-safe ports): upstream resolves
//! the plugin manager and probes `missing_python_dependencies` at call time.
//! The failed loads arrive as explicit fresh inputs — the caller reports each
//! failed plugin's key/name/source and its missing dependencies as of this
//! turn, so the probe (an importlib environment check) stays in the plugins
//! layer. Upstream defers the probe until after the dedup pre-check; that is
//! observable only as work not done, because the probe is read-only.
//! Upstream logs the message on logger `"run_agent"` at WARNING even on the
//! watched path — `say` is additive — and lets a raising `say` propagate
//! (the dedup key is already consumed; the notice is not re-sent).

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

/// `say` given: the warning is delivered to the user this turn.
/// PARITY: `_KIND` (upstream line 9).
pub const KIND: &str = "plugin-dependencies";
/// `say is None` (cron, curator, a background fork): logs under its own key
/// and leaves the notice for the next watched turn. PARITY: `_LOG_ONLY_KIND`
/// (upstream lines 10-11) — an unattended run must not use up the notice the
/// next watched chat owes.
pub const LOG_ONLY_KIND: &str = "plugin-dependencies-log";

/// One entry of upstream `get_plugin_manager().failed_loads()` — a plugin
/// whose import ran and raised (a plugin left off never ran, so it never
/// appears here). `missing_dependencies` is the fresh
/// `missing_python_dependencies(manifest)` result: order-preserving,
/// marker-filtered, version-checked.
pub struct FailedPluginReport<'a> {
    /// `manifest.key` — path-derived registry key; empty falls back to name.
    pub key: &'a str,
    /// `manifest.name`.
    pub name: &'a str,
    /// `manifest.source`: `"bundled"` plugins are skipped entirely (the
    /// loader's own discovery log covers them; `hermes pm repair` does not
    /// pick bundled extras, so no repair notice is offered).
    pub source: &'a str,
    pub missing_dependencies: Vec<String>,
}

/// Process-global dedup set: `(home_key, name, kind)`, keyed by
/// `hermes_home_key(get_hermes_home())` on the caller side. Shared shape with
/// upstream `_warned_unavailable_providers` (memory-provider row reuses it).
static WARNED_UNAVAILABLE: LazyLock<Mutex<HashSet<(String, String, String)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn warned_set() -> std::sync::MutexGuard<'static, HashSet<(String, String, String)>> {
    WARNED_UNAVAILABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether `(home_key, name, kind)` was already warned this process.
///
/// PARITY: membership in `_warned_unavailable_providers` (upstream
/// `agent/agent_init_memory_provider.py` line 18).
pub fn is_warned(home_key: &str, name: &str, kind: &str) -> bool {
    warned_set().contains(&(home_key.to_owned(), name.to_owned(), kind.to_owned()))
}

/// `_unavailable_warning_key` (upstream `agent/agent_init_memory_provider.py`
/// lines 21-26): `(hermes_home_key(home), name, kind)`; `kind` defaults to
/// `"unavailable"` for callers other than this module.
pub fn unavailable_warning_key(home_key: &str, name: &str, kind: &str) -> (String, String, String) {
    (home_key.to_owned(), name.to_owned(), kind.to_owned())
}

/// `_warn_once` (upstream `agent/agent_init_memory_provider.py` lines 29-37):
/// check-then-add-then-log-then-say. The key is added before `say` runs, so a
/// raising `say` does not resend the notice; the log line always fires first.
pub fn warn_once(
    home_key: &str,
    name: &str,
    message: &str,
    mut say: Option<&mut dyn FnMut(&str)>,
    kind: &str,
) {
    let key = unavailable_warning_key(home_key, name, kind);
    {
        let mut set = warned_set();
        if set.contains(&key) {
            return;
        }
        set.insert(key);
    }
    log::warn!("{message}");
    if let Some(say) = say.as_deref_mut() {
        say(message);
    }
}

/// Name each user-installed plugin whose import failed while its declared
/// requirements are not importable here, plus the repair. A log line alone
/// left the plugin silently off: the console only shows warnings with
/// `--verbose`.
///
/// PARITY: `warn_dependency_blocked_plugins` (upstream lines 14-36). The
/// dedup key uses `manifest.key or manifest.name` while the displayed name
/// uses `manifest.name or key` (upstream lines 28 and 34) — Python's `or`
/// falls through on the empty string, so the empty check is `is_empty`.
/// Returns nothing, like upstream; callers observe delivery through `say`.
pub fn warn_dependency_blocked_plugins(
    mut say: Option<&mut dyn FnMut(&str)>,
    home_key: &str,
    failed_loads: &[FailedPluginReport<'_>],
) {
    let kind = if say.is_some() { KIND } else { LOG_ONLY_KIND };
    for loaded in failed_loads {
        // failed_loads: its import ran and raised; a plugin left off (not
        // enabled, version-gated) never ran.
        let key = if loaded.key.is_empty() {
            loaded.name
        } else {
            loaded.key
        };
        if loaded.source == "bundled" || is_warned(home_key, key, kind) {
            continue;
        }
        if loaded.missing_dependencies.is_empty() {
            continue;
        }
        let display = if loaded.name.is_empty() {
            key
        } else {
            loaded.name
        };
        let missing = loaded.missing_dependencies.join(", ");
        let message = format!(
            "⚠ Plugin '{display}' is enabled but failed to load: its Python \
dependencies are missing from the environment Hermes runs in ({missing}). \
Run `hermes pm repair`, then restart Hermes."
        );
        // _warn_once, inlined: check-then-add-then-log-then-say. The sink
        // reborrow stays local to this iteration (upstream calls _warn_once
        // per plugin; same key tuple, same order, key consumed before say).
        let key = unavailable_warning_key(home_key, key, kind);
        {
            let mut set = warned_set();
            if set.contains(&key) {
                continue;
            }
            set.insert(key);
        }
        log::warn!("{message}");
        if let Some(say) = say.as_deref_mut() {
            say(&message);
        }
    }
}
