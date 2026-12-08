//! Transcription Provider Registry.
//!
//! PARITY: `agent/transcription_registry.py` @ a6d60ed (whole module, lines
//! 1-36): a central map of registered STT providers, populated by plugins via
//! `PluginContext.register_transcription_provider` and consumed by
//! `speech.transcription.transcriber` to dispatch `transcribe_audio` to the
//! active plugin backend **when** `stt.provider` is not a built-in. Built-ins
//! always win: a colliding name is rejected at registration with a warning
//! (re-checked at dispatch time).
//!
//! Divergences: identical in shape to `tts_registry` — the
//! `agent/provider_registry.py` engine mechanics are inlined here as one
//! concrete registry until that row lands; the provider ABC surface beyond
//! the registry's needs (`transcribe`, availability, models) is
//! `agent/transcription_provider.py`'s row; the `hermes_home_key` scope
//! resolver stays in the constants layer, so a `None` scope is the global
//! layer only; case folding is ASCII-minded `to_lowercase` (upstream tests
//! are ASCII; the Unicode `.lower()` edge cases are a documented
//! divergence).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// PARITY: `speech/transcription/settings.py` lines 65-67
/// (`BUILTIN_STT_PROVIDERS`).
pub const BUILTIN_STT_PROVIDERS: &[&str] = &[
    "local",
    "local_command",
    "groq",
    "openai",
    "mistral",
    "xai",
    "elevenlabs",
    "deepinfra",
];

/// What the registry stores: the `TranscriptionProvider` surface the registry
/// itself uses. PARITY: `agent/transcription_provider.py` (the ABC; its full
/// `transcribe` contract is that row).
pub trait TranscriptionProvider: Send + Sync {
    /// Upstream `.name` (the registration gate reads this).
    fn name(&self) -> &str;
    /// Upstream `type(provider).__name__` for the registration debug logs.
    fn type_name(&self) -> &'static str;
}

/// The registration gate's typed error.
///
/// PARITY: engine line 86 with label "Transcription".
#[derive(Debug, PartialEq, Eq)]
pub enum TranscriptionRegistrationError {
    EmptyName,
}

impl std::fmt::Display for TranscriptionRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyName => {
                write!(f, "Transcription provider .name must be a non-empty string")
            }
        }
    }
}

/// One slot of the registry state: live providers plus the scoped overlays.
#[derive(Default)]
struct RegistryState {
    providers: HashMap<String, std::sync::Arc<dyn TranscriptionProvider>>,
    scoped: HashMap<String, HashMap<String, std::sync::Arc<dyn TranscriptionProvider>>>,
    generation: u64,
    scoped_generations: HashMap<String, u64>,
}

/// The module-level singleton `_registry` (upstream lines 29-34).
static REGISTRY: LazyLock<Mutex<RegistryState>> =
    LazyLock::new(|| Mutex::new(RegistryState::default()));

fn registry_state() -> MutexGuard<'static, RegistryState> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// PARITY: `lower_key` (`agent/provider_registry.py` lines 23-24); the
/// case-insensitive, whitespace-tolerant keys mirror
/// `speech.transcription.transcriber`.
pub fn lower_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Register a plugin transcription provider.
///
/// PARITY: `ProviderRegistry.register` (engine lines 77-105), gate order
/// preserved: a whitespace-only or empty `.name` is a
/// [`TranscriptionRegistrationError`] (upstream line 86, label
/// "Transcription"); a built-in name is rejected with a warning and **no
/// state change** (engine lines 89-92); otherwise the provider is inserted —
/// same-key re-registration overwrites (hot reload) — and the generation
/// bumps.
pub fn register_provider(
    provider: std::sync::Arc<dyn TranscriptionProvider>,
    scope: Option<&str>,
) -> Result<(), TranscriptionRegistrationError> {
    let raw_name = provider.name();
    if raw_name.trim().is_empty() {
        return Err(TranscriptionRegistrationError::EmptyName);
    }
    let key = lower_key(raw_name);
    if BUILTIN_STT_PROVIDERS.contains(&key.as_str()) {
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
        log::debug!(
            "Registered Transcription provider '{key}' ({})",
            provider.type_name()
        );
    } else {
        log::debug!(
            "Transcription provider '{key}' re-registered (was {})",
            existing.as_ref().map(|p| p.type_name()).unwrap_or("?"),
        );
    }
    Ok(())
}

/// PARITY: `_warn_builtin_collision` (`agent/transcription_registry.py` lines
/// 22-27) — the normalized key and the sorted built-in list ride the message
/// verbatim (em dash and all).
fn warn_builtin_collision(key: &str) {
    let mut names = BUILTIN_STT_PROVIDERS.to_vec();
    names.sort_unstable();
    log::warn!(
        "Transcription provider '{key}' shadows a built-in name; registration \
ignored. Built-in STT providers ({}) always win — pick a different name.",
        names.join(", "),
    );
}

/// Look a provider up: scoped-first, global fallback.
///
/// PARITY: `ProviderRegistry.get_provider` (engine lines 118-127); a
/// non-string name is unrepresentable in Rust (upstream returns `None`).
pub fn get_provider(
    name: &str,
    scope: Option<&str>,
) -> Option<std::sync::Arc<dyn TranscriptionProvider>> {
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
pub fn merged(scope: Option<&str>) -> HashMap<String, std::sync::Arc<dyn TranscriptionProvider>> {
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
pub fn list_providers(scope: Option<&str>) -> Vec<std::sync::Arc<dyn TranscriptionProvider>> {
    let mut providers: Vec<_> = merged(scope).into_values().collect();
    providers.sort_by(|a, b| a.name().cmp(b.name()));
    providers
}

/// The cache fingerprint: `(global generation, scope generation)`.
///
/// PARITY: `ProviderRegistry.registry_generation` (engine lines 129-133).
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
) -> Option<std::sync::Arc<dyn TranscriptionProvider>> {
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
/// when the live slot is no longer `current`.
///
/// PARITY: `ProviderRegistry.restore_registration` (engine lines 140-157):
/// identity via `Arc::ptr_eq`; `previous = None` removes the entry; the
/// generation bumps on success. Divergence: no empty scoped map is created
/// on a failed restore (upstream's create-then-fail quirk).
pub fn restore_registration(
    name: &str,
    current: &std::sync::Arc<dyn TranscriptionProvider>,
    previous: Option<std::sync::Arc<dyn TranscriptionProvider>>,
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
