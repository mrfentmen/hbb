//! Image generation provider registry.
//!
//! PARITY: `agent/image_gen_registry.py` @ a6d60ed (whole module, lines
//! 1-47). Populated by plugins at import-time via
//! `PluginContext.register_image_gen_provider()`; the `image_generate` tool
//! dispatches to [`get_active_provider`]. Selection is `image_gen.provider`
//! in config.yaml; when unset: the single *available* provider, else `fal`
//! if registered and available (legacy default), else `None` (the tool points
//! the user at `hermes tools`).
//!
//! Divergences: the shared `ProviderRegistry` engine mechanics are inlined
//! here (that row is still open); the provider ABC beyond the registry's
//! surface is `agent/image_gen_provider.py`'s row; the config read arrives as
//! the `configured` parameter; `is_available_safe`'s panic guard is
//! unrepresentable (the trait returns `bool`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// What the registry stores: the `ImageGenProvider` surface the registry and
/// the active-provider lookup use. PARITY: `agent/image_gen_provider.py`.
pub trait ImageGenProvider: Send + Sync {
    /// Upstream `.name` (registration identity and the config lookup key).
    fn name(&self) -> &str;
    /// Upstream `type(provider).__name__` for the registration debug logs.
    fn type_name(&self) -> &'static str;
    /// Upstream `is_available()`: credentials present for this backend.
    fn is_available(&self) -> bool;
}

/// The registration gate's typed error.
///
/// PARITY: engine line 86 with label "Image gen".
#[derive(Debug, PartialEq, Eq)]
pub enum ImageGenRegistrationError {
    EmptyName,
}

impl std::fmt::Display for ImageGenRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyName => {
                write!(f, "Image gen provider .name must be a non-empty string")
            }
        }
    }
}

#[derive(Default)]
struct RegistryState {
    providers: HashMap<String, std::sync::Arc<dyn ImageGenProvider>>,
}

static REGISTRY: LazyLock<Mutex<RegistryState>> =
    LazyLock::new(|| Mutex::new(RegistryState::default()));

fn registry_state() -> MutexGuard<'static, RegistryState> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's default normalization (`str.strip`): case sensitive.
fn normalize(name: &str) -> &str {
    name.trim()
}

/// Register an image-generation provider; same-key re-registration overwrites.
///
/// PARITY: `ProviderRegistry.register` (engine lines 77-105).
pub fn register_provider(
    provider: std::sync::Arc<dyn ImageGenProvider>,
) -> Result<(), ImageGenRegistrationError> {
    let key = normalize(provider.name());
    if key.is_empty() {
        return Err(ImageGenRegistrationError::EmptyName);
    }
    let mut state = registry_state();
    let fresh = !state.providers.contains_key(key);
    let existing = state.providers.insert(key.to_owned(), provider.clone());
    if fresh {
        log::debug!(
            "Registered Image gen provider '{key}' ({})",
            provider.type_name()
        );
    } else {
        log::debug!(
            "Image gen provider '{key}' re-registered (was {})",
            existing.as_ref().map(|p| p.type_name()).unwrap_or("?"),
        );
    }
    Ok(())
}

/// The registered providers, sorted by name (engine `list_providers`).
pub fn list_providers() -> Vec<std::sync::Arc<dyn ImageGenProvider>> {
    let mut providers: Vec<_> = registry_state().providers.values().cloned().collect();
    providers.sort_by(|a, b| a.name().cmp(b.name()));
    providers
}

/// Look a provider up by exact (trimmed) name (engine `get_provider`).
pub fn get_provider(name: &str) -> Option<std::sync::Arc<dyn ImageGenProvider>> {
    registry_state().providers.get(normalize(name)).cloned()
}

/// Resolve the currently-active provider.
///
/// PARITY: `get_active_provider` (upstream lines 28-47). Availability
/// semantics: an explicitly configured provider is returned EVEN IF
/// `is_available()` is false, so the dispatcher surfaces a precise
/// "X_API_KEY is not set" error instead of silently switching backends; only
/// the unconfigured fallback path is filtered by availability. A
/// configured-but-unregistered name falls back (debug log). Unconfigured:
/// the single available provider, else `fal` if registered and available
/// (legacy default), else `None`.
pub fn get_active_provider(
    configured: Option<&str>,
) -> Option<std::sync::Arc<dyn ImageGenProvider>> {
    let configured = configured.map(str::trim).filter(|name| !name.is_empty());
    let snapshot = merged();
    if let Some(configured) = configured {
        if let Some(provider) = snapshot.get(configured) {
            return Some(provider.clone());
        }
        log::debug!(
            "image_gen.provider='{configured}' configured but not registered; falling back"
        );
    }

    let mut available: Vec<_> = snapshot
        .values()
        .filter(|provider| provider.is_available())
        .cloned()
        .collect();
    if available.len() == 1 {
        return available.pop();
    }
    let fal = snapshot.get("fal");
    fal.filter(|fal| fal.is_available()).cloned()
}

/// Test reset (engine `reset_for_tests`).
#[doc(hidden)]
pub fn _reset_for_tests() {
    registry_state().providers.clear();
}
