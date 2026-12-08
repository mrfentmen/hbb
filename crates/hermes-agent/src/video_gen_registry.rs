//! Video Generation Provider Registry.
//!
//! PARITY: `agent/video_gen_registry.py` @ a6d60ed (whole module, lines 1-45).
//! Populated by plugins via `PluginContext.register_video_gen_provider()`;
//! consumed by the `video_generate` tool. The active provider is
//! `video_gen.provider` from `config.yaml`; a configured-but-unregistered name
//! fails closed. If unset, the single *available* registered provider is used
//! (mirrors `agent/image_gen_registry.py` minus its legacy `fal` preference)
//! so a box with credentials for only one backend auto-selects it; otherwise
//! `None` and the tool points the user at `hermes tools`.
//!
//! Divergences: the shared `ProviderRegistry` engine mechanics are inlined
//! here (that row is still open); unlike the TTS/transcription registries
//! this one keeps the engine's default normalization — `str.strip`, case
//! sensitive. `configured_provider_name`'s config read arrives as the
//! `configured` parameter (the config layer is `hermes-config`'s); the
//! managed-Nous mapping (`nous` -> `fal`, the FAL plugin services it via the
//! managed gateway) stays here, exactly like upstream's post-read step.
//! `is_available_safe`'s panic guard is unrepresentable: the trait returns
//! `bool`.

/// What the registry stores: the `VideoGenProvider` surface the registry and
/// the active-provider lookup use. PARITY: `agent/video_gen_provider.py` (the
/// ABC; its `generate` contract is that row).
pub trait VideoGenProvider: Send + Sync {
    /// Upstream `.name` (registration identity and the config lookup key).
    fn name(&self) -> &str;
    /// Upstream `type(provider).__name__` for the registration debug logs.
    fn type_name(&self) -> &'static str;
    /// Upstream `is_available()`: credentials present for this backend.
    /// Fail-closed callers treat any doubt as `false`.
    fn is_available(&self) -> bool;
}

/// The registration gate's typed error.
///
/// PARITY: engine line 86 with label "Video gen".
#[derive(Debug, PartialEq, Eq)]
pub enum VideoGenRegistrationError {
    EmptyName,
}

impl std::fmt::Display for VideoGenRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyName => {
                write!(f, "Video gen provider .name must be a non-empty string")
            }
        }
    }
}

#[derive(Default)]
struct RegistryState {
    providers: HashMap<String, std::sync::Arc<dyn VideoGenProvider>>,
}

static REGISTRY: LazyLock<Mutex<RegistryState>> =
    LazyLock::new(|| Mutex::new(RegistryState::default()));

fn registry_state() -> MutexGuard<'static, RegistryState> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's default normalization (`str.strip`): case sensitive, unlike
/// the TTS/transcription registries' `lower_key`.
fn normalize(name: &str) -> &str {
    name.trim()
}

/// Register a video-generation provider; same-key re-registration overwrites.
///
/// PARITY: `ProviderRegistry.register` (engine lines 77-105): the name gate
/// rejects an empty/whitespace `.name`; the insert bumps nothing else.
pub fn register_provider(
    provider: std::sync::Arc<dyn VideoGenProvider>,
) -> Result<(), VideoGenRegistrationError> {
    let key = normalize(provider.name());
    if key.is_empty() {
        return Err(VideoGenRegistrationError::EmptyName);
    }
    let mut state = registry_state();
    let fresh = !state.providers.contains_key(key);
    let existing = state.providers.insert(key.to_owned(), provider.clone());
    if fresh {
        log::debug!(
            "Registered Video gen provider '{key}' ({})",
            provider.type_name()
        );
    } else {
        log::debug!(
            "Video gen provider '{key}' re-registered (was {})",
            existing.as_ref().map(|p| p.type_name()).unwrap_or("?"),
        );
    }
    Ok(())
}

/// The registered providers, sorted by name (engine `list_providers`).
pub fn list_providers() -> Vec<std::sync::Arc<dyn VideoGenProvider>> {
    let mut providers: Vec<_> = registry_state().providers.values().cloned().collect();
    providers.sort_by(|a, b| a.name().cmp(b.name()));
    providers
}

/// Look a provider up by exact (trimmed) name (engine `get_provider`).
pub fn get_provider(name: &str) -> Option<std::sync::Arc<dyn VideoGenProvider>> {
    registry_state().providers.get(normalize(name)).cloned()
}

/// Resolve the currently-active provider (see the module docs).
///
/// PARITY: `get_active_provider` (upstream lines 28-45). `configured` is the
/// raw `video_gen.provider` config value (the caller reads it); `None` means
/// unset. A configured-but-unregistered name fails closed (debug log, `None`)
/// — a typo must not silently route a paid request to another backend. With
/// no configuration, exactly one *available* provider auto-selects; zero or
/// several available ones yield `None`.
pub fn get_active_provider(
    configured: Option<&str>,
) -> Option<std::sync::Arc<dyn VideoGenProvider>> {
    let configured = configured.map(str::trim).filter(|name| !name.is_empty());
    if let Some(configured) = configured {
        // The managed Nous selection is serviced by the FAL plugin.
        let wanted = if configured.eq_ignore_ascii_case("nous") {
            "fal"
        } else {
            configured
        };
        let provider = get_provider(wanted);
        if provider.is_none() {
            log::debug!(
                "video_gen.provider='{configured}' configured but not registered; failing closed"
            );
        }
        return provider;
    }
    let available: Vec<_> = list_providers()
        .into_iter()
        .filter(|provider| provider.is_available())
        .collect();
    if available.len() == 1 {
        return available.into_iter().next();
    }
    None
}

/// Test reset (engine `reset_for_tests`).
#[doc(hidden)]
pub fn _reset_for_tests() {
    registry_state().providers.clear();
}
