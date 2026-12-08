//! Registered plugin TTS providers, populated at import-time via
//! `PluginContext.register_tts_provider` and consulted by `tools.tts_tool` only
//! when `tts.provider` is neither a built-in nor a command-type provider.
//! Built-ins always win: a colliding plugin name is rejected here with a
//! warning (re-checked at dispatch). Command-providers-win-over-plugins is
//! enforced by the dispatcher (a name in the user's config.yaml is more
//! specific than a plugin).
//!
//! PARITY: `agent/tts_registry.py` @ a6d60ed (whole module, lines 1-36) — one
//! shared `ProviderRegistry` engine (`agent/provider_registry.py`, its own
//! ledger row) instantiated with label "TTS", `lower_key` normalization and
//! the `speech.command_provider.BUILTIN_TTS_PROVIDERS` set. The engine's
//! lookup/register/generation mechanics are inlined here as one concrete
//! registry until that row lands; the behavior contract (registration gate
//! order, scoped-first global-fallback reads, generation fingerprints) is the
//! engine's. The provider ABC's methods beyond what the registry uses
//! (synthesize/stream/voices/models, setup schema, output-format resolution)
//! are `agent/tts_provider.py`'s ledger row — no stand-ins here.
//!
//! Divergences: no `export(globals())` binding — the Rust surface is the
//! module-level functions below (the live-dict test hook is a Python
//! artifact). Scopes: the registry takes the resolved scope key; the
//! `hermes_home_key` resolver (fs-resolve + normcase + memo) stays in the
//! constants layer, so a `None` scope is the global layer only — upstream
//! read paths resolve `None` to the active home before falling back to the
//! global map (no upstream TTS test passes a scope). A failed restore does
//! not leave an empty scoped map behind (upstream's create-then-fail quirk).
//! The `isinstance(provider, TtsProvider)` TypeError gate disappears under
//! static typing; the name gate stays, verbatim.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// PARITY: `speech/command_provider.py` lines 339-341 (`BUILTIN_TTS_PROVIDERS`).
pub const BUILTIN_TTS_PROVIDERS: &[&str] = &[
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

/// What the registry stores: the `TtsProvider` surface the registry itself
/// uses. PARITY: `agent/tts_provider.py` line 26 (the ABC) — `name` is
/// "Lowercase, no spaces (hyphens allowed…)".
pub trait TtsProvider: Send + Sync {
    /// Upstream `.name` (the registration gate reads this).
    fn name(&self) -> &str;
    /// Upstream `type(provider).__name__` for the registration debug logs.
    fn type_name(&self) -> &'static str;
}

/// The registration gate's typed error.
///
/// PARITY: upstream line 86: "TTS provider .name must be a non-empty
/// string" (the `TypeError` arm is the static-typing divergence).
#[derive(Debug, PartialEq, Eq)]
pub enum TtsRegistrationError {
    EmptyName,
}

impl std::fmt::Display for TtsRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyName => write!(f, "TTS provider .name must be a non-empty string"),
        }
    }
}

/// One slot of the registry state: live providers plus the scoped overlays.
#[derive(Default)]
struct RegistryState {
    providers: HashMap<String, std::sync::Arc<dyn TtsProvider>>,
    scoped: HashMap<String, HashMap<String, std::sync::Arc<dyn TtsProvider>>>,
    generation: u64,
    scoped_generations: HashMap<String, u64>,
}

/// The module-level singleton `_registry` (upstream lines 32-35).
static REGISTRY: LazyLock<Mutex<RegistryState>> =
    LazyLock::new(|| Mutex::new(RegistryState::default()));

fn registry_state() -> MutexGuard<'static, RegistryState> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// PARITY: `lower_key` (`agent/provider_registry.py` lines 23-24): the one
/// normalizer shared by registration and lookup.
pub fn lower_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Register a plugin TTS provider.
///
/// PARITY: `ProviderRegistry.register` (engine lines 77-105), gate order
/// preserved: a whitespace-only or empty `.name` is a [`TtsRegistrationError`]
/// (upstream line 86); a built-in name is rejected with a warning and **no
/// state change** (upstream lines 89-92); otherwise the provider is inserted —
/// same-key re-registration overwrites (hot reload) — and the generation bumps.
pub fn register_provider(
    provider: std::sync::Arc<dyn TtsProvider>,
    scope: Option<&str>,
) -> Result<(), TtsRegistrationError> {
    let raw_name = provider.name();
    if raw_name.trim().is_empty() {
        return Err(TtsRegistrationError::EmptyName);
    }
    let key = lower_key(raw_name);
    if BUILTIN_TTS_PROVIDERS.contains(&key.as_str()) {
        warn_builtin_collision(&key);
        return Ok(());
    }
    let mut state = registry_state();
    let target = match scope {
        Some(scope) => state.scoped.entry(scope.to_owned()).or_default(),
        None => &mut state.providers,
    };
    let fresh = !target.contains_key(&key);
    let existing = target.insert(key.clone(), provider.clone());
    match scope {
        Some(scope) => {
            *state
                .scoped_generations
                .entry(scope.to_owned())
                .or_default() += 1;
        }
        None => state.generation += 1,
    }
    if fresh {
        log::debug!("Registered TTS provider '{key}' ({})", provider.type_name());
    } else {
        log::debug!(
            "TTS provider '{key}' re-registered (was {})",
            existing.as_ref().map(|p| p.type_name()).unwrap_or("?"),
        );
    }
    Ok(())
}

/// PARITY: `_warn_builtin_collision` (`agent/tts_registry.py` lines 22-27) —
/// the normalized key and the sorted built-in list ride the message verbatim
/// (em dash and all).
fn warn_builtin_collision(key: &str) {
    log::warn!(
        "TTS provider '{key}' shadows a built-in name; registration ignored. \
Built-in TTS providers ({}) always win — pick a different name.",
        sorted_builtins(),
    );
}

fn sorted_builtins() -> String {
    let mut names = BUILTIN_TTS_PROVIDERS.to_vec();
    names.sort_unstable();
    names.join(", ")
}

/// Look a provider up: scoped-first, global fallback.
///
/// PARITY: `ProviderRegistry.get_provider` (engine lines 118-127): a non-string
/// name returns `None` upstream — unrepresentable in Rust, documented; `""`
/// normalizes to `""` and can never be registered.
pub fn get_provider(name: &str, scope: Option<&str>) -> Option<std::sync::Arc<dyn TtsProvider>> {
    let key = lower_key(name);
    let state = registry_state();
    if let Some(scope) = scope {
        if let Some(provider) = state.scoped.get(scope).and_then(|map| map.get(&key)) {
            return Some(provider.clone());
        }
    }
    state.providers.get(&key).cloned()
}

/// The merged provider map: the global map overlaid by the scope's entries.
///
/// PARITY: `ProviderRegistry.merged` (engine lines 107-112).
pub fn merged(scope: Option<&str>) -> HashMap<String, std::sync::Arc<dyn TtsProvider>> {
    let state = registry_state();
    let mut merged = state.providers.clone();
    if let Some(scope) = scope {
        if let Some(scoped) = state.scoped.get(scope) {
            for (key, provider) in scoped {
                merged.insert(key.clone(), provider.clone());
            }
        }
    }
    merged
}

/// Providers sorted by their raw `name` (code-point order, stable).
///
/// PARITY: `ProviderRegistry.list_providers` (engine lines 114-116).
pub fn list_providers(scope: Option<&str>) -> Vec<std::sync::Arc<dyn TtsProvider>> {
    let mut providers: Vec<_> = merged(scope).into_values().collect();
    providers.sort_by(|a, b| a.name().cmp(b.name()));
    providers
}

/// The cache fingerprint: `(global generation, scope generation)`.
///
/// PARITY: `ProviderRegistry.registry_generation` (engine lines 129-133);
/// bumps on every register/restore/reset.
pub fn registry_generation(scope: Option<&str>) -> (u64, u64) {
    let state = registry_state();
    let scoped = match scope {
        Some(scope) => state.scoped_generations.get(scope).copied().unwrap_or(0),
        None => 0,
    };
    (state.generation, scoped)
}

/// The exact-slot registration for the plugin that owns `name`: no global
/// fallback, unlike [`get_provider`].
///
/// PARITY: `ProviderRegistry.snapshot_registration` (engine lines 135-138):
/// with `scope=None` this reads the global map only.
pub fn snapshot_registration(
    name: &str,
    scope: Option<&str>,
) -> Option<std::sync::Arc<dyn TtsProvider>> {
    let key = lower_key(name);
    let state = registry_state();
    match scope {
        Some(scope) => state
            .scoped
            .get(scope)
            .and_then(|map| map.get(&key))
            .cloned(),
        None => state.providers.get(&key).cloned(),
    }
}

/// Put `previous` back after a plugin unloads `current`. Returns `false`
/// when the live slot is no longer `current` (somebody else registered
/// since the snapshot) — the caller then leaves the live provider alone.
///
/// PARITY: `ProviderRegistry.restore_registration` (engine lines 140-157):
/// the identity check compares the same object (`Arc::ptr_eq` here);
/// `previous = None` removes the entry; the generation bumps on success.
/// Divergence: upstream's create-then-fail quirk leaves an empty scoped map
/// on a fresh scope after a failed restore; here nothing is created.
pub fn restore_registration(
    name: &str,
    current: &std::sync::Arc<dyn TtsProvider>,
    previous: Option<std::sync::Arc<dyn TtsProvider>>,
    scope: Option<&str>,
) -> bool {
    let key = lower_key(name);
    let mut state = registry_state();
    let live_is_current = match scope {
        Some(scope) => state
            .scoped
            .get(scope)
            .and_then(|map| map.get(&key))
            .is_some_and(|live| std::sync::Arc::ptr_eq(live, current)),
        None => state
            .providers
            .get(&key)
            .is_some_and(|live| std::sync::Arc::ptr_eq(live, current)),
    };
    if !live_is_current {
        return false;
    }
    let target = match scope {
        Some(scope) => state.scoped.entry(scope.to_owned()).or_default(),
        None => &mut state.providers,
    };
    match previous {
        Some(previous) => target.insert(key, previous),
        None => target.remove(&key),
    };
    match scope {
        Some(scope) => {
            *state
                .scoped_generations
                .entry(scope.to_owned())
                .or_default() += 1;
        }
        None => state.generation += 1,
    }
    true
}

/// Test reset: clear every table, bump the global generation.
///
/// PARITY: `ProviderRegistry.reset_for_tests` (engine lines 159-165).
#[doc(hidden)]
pub fn _reset_for_tests() {
    let mut state = registry_state();
    state.providers.clear();
    state.scoped.clear();
    state.scoped_generations.clear();
    state.generation += 1;
}
