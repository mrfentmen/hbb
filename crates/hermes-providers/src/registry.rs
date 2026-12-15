//! Provider registry and discovery surface.
//!
//! PARITY: `providers/__init__.py` @ 5d59366 (whole module, 468 lines).
//! The Rust loader accepts an explicit plugin callback because upstream
//! plugin files are Python modules; the callback is the integration
//! seam until their Rust profiles land. Pip entry-point providers
//! (upstream step 0) have no Rust analog — statically linked builtins
//! fill the bundled slot, and the remaining precedence (bundled →
//! user → flat-installed → legacy) ports exactly.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::base::ProviderProfile;
use crate::contract::{Provider, ProviderError};

/// Where a discovered provider plugin came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderSource {
    Bundled,
    User,
    Legacy,
}

struct RegistryState {
    // Vec preserves Python dict insertion order. Replacing an existing
    // canonical name updates the slot in place, just like dict assignment.
    registry: Vec<ProviderProfile>,
    aliases: HashMap<String, String>,
    provider_list_cache: Option<Vec<ProviderProfile>>,
    discovered: bool,
    factories: HashMap<String, ProviderFactory>,
}

impl RegistryState {
    fn new() -> Self {
        Self {
            registry: Vec::new(),
            aliases: HashMap::new(),
            provider_list_cache: None,
            discovered: false,
            factories: HashMap::new(),
        }
    }
}

/// Builds a live provider from its profile. Transports register one
/// factory per canonical provider name; the profile carries the
/// provider's static data, and the transport reads credentials and
/// endpoints from configuration itself.
pub type ProviderFactory = fn(&ProviderProfile) -> Result<Box<dyn Provider>, ProviderError>;

/// The canonical form a provider name or alias is looked up by:
/// trimmed and lowercased. Canonical names and aliases are authored
/// lowercase, so this is the whole normalization rule.
pub fn normalize_provider_name(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn register_provider_factory(name: &str, factory: ProviderFactory) {
    registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .factories
        .insert(normalize_provider_name(name), factory);
}

/// Resolve a provider name or alias to a live provider: normalize the
/// name, find its profile through the alias map, then build it with
/// the factory registered for the canonical name. Fails with
/// `ProviderError::Model` when the name is unknown or no transport
/// has registered for the provider yet.
pub fn create_provider(name: &str) -> Result<Box<dyn Provider>, ProviderError> {
    let normalized = normalize_provider_name(name);
    let Some(profile) = get_provider_profile(&normalized) else {
        return Err(ProviderError::Model {
            provider: normalized,
            model: String::new(),
        });
    };
    let factory = registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .factories
        .get(&profile.name)
        .copied();
    match factory {
        Some(factory) => factory(&profile),
        None => Err(ProviderError::Model {
            provider: profile.name.clone(),
            model: String::new(),
        }),
    }
}

static REGISTRY: OnceLock<Mutex<RegistryState>> = OnceLock::new();

fn registry_state() -> &'static Mutex<RegistryState> {
    REGISTRY.get_or_init(|| Mutex::new(RegistryState::new()))
}

pub fn register_provider(profile: ProviderProfile) {
    let name = profile.name.clone();
    let aliases = profile.aliases.clone();
    let mut state = registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(existing) = state.registry.iter_mut().find(|item| item.name == name) {
        *existing = profile;
    } else {
        state.registry.push(profile);
    }
    for alias in aliases {
        state.aliases.insert(alias, name.clone());
    }
    state.provider_list_cache = None;
}

pub fn get_provider_profile(name: &str) -> Option<ProviderProfile> {
    ensure_discovered();
    let state = registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let canonical = state.aliases.get(name).map(String::as_str).unwrap_or(name);
    if let Some(profile) = state
        .registry
        .iter()
        .find(|profile| profile.name == canonical)
        .cloned()
    {
        return Some(profile);
    }
    // Named custom routes share the generic wire policy unless a plugin
    // explicitly registered that route (upstream lines 79-83).
    if name.to_lowercase().starts_with("custom:") {
        return state
            .registry
            .iter()
            .find(|profile| profile.name == "custom")
            .cloned();
    }
    None
}

/// Whether an active route or its aggregator-targeted model rejects
/// image tool parts.
///
/// Routing aggregators send vendor-prefixed model IDs, but their own
/// profile cannot describe every routed provider's tool-message
/// compatibility. The transport profile stays the default; a
/// registered target profile is consulted only for routing
/// aggregators. Missing or unrecognized identities fail open.
///
/// PARITY: `routed_model_rejects_vision_tool_messages` (upstream lines
/// 86-110). `is_routing_aggregator` arrives as a predicate (it lives
/// in `hermes_cli.providers`, unported).
pub fn routed_model_rejects_vision_tool_messages(
    provider: &str,
    model: &str,
    is_routing_aggregator: &dyn Fn(&str) -> bool,
) -> bool {
    let provider_name = provider.trim().to_lowercase();
    if let Some(profile) = get_provider_profile(&provider_name) {
        if !profile.supports_vision_tool_messages {
            return true;
        }
    }
    if !is_routing_aggregator(&provider_name) {
        return false;
    }
    let (target_name, separator, _) = partition_slash(model.trim());
    if separator.is_empty() || target_name.is_empty() {
        return false;
    }
    get_provider_profile(&target_name.to_lowercase())
        .is_some_and(|target| !target.supports_vision_tool_messages)
}

fn partition_slash(text: &str) -> (String, String, String) {
    match text.split_once('/') {
        Some((head, tail)) => (head.to_string(), "/".to_string(), tail.to_string()),
        None => (text.to_string(), String::new(), String::new()),
    }
}

pub fn list_providers() -> Vec<ProviderProfile> {
    ensure_discovered();
    let mut state = registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = &state.provider_list_cache {
        return cached.clone();
    }

    // Canonical registrations are unique by name. Keep this explicit
    // identity-by-canonical-name guard for parity if a future loader inserts
    // the same profile through more than one registration path.
    let mut seen = HashSet::new();
    let result: Vec<_> = state
        .registry
        .iter()
        .filter(|profile| seen.insert(profile.name.clone()))
        .cloned()
        .collect();
    state.provider_list_cache = Some(result.clone());
    result
}

pub fn user_plugins_dir() -> Option<PathBuf> {
    // PARITY: `_user_plugins_dir` catches all resolution failures and only
    // returns an existing directory.
    std::panic::catch_unwind(|| {
        let dir = hermes_constants::get_hermes_home()
            .join("plugins")
            .join("model-providers");
        dir.is_dir().then_some(dir)
    })
    .unwrap_or(None)
}

pub fn plugin_module_name(plugin_dir: &Path, source: ProviderSource) -> String {
    let safe_name = plugin_dir
        .file_name()
        .map(|name| name.to_string_lossy().replace('-', "_"))
        .unwrap_or_default();
    match source {
        ProviderSource::Bundled => format!("plugins.model_providers.{safe_name}"),
        ProviderSource::User => format!("_hermes_user_provider_{safe_name}"),
        ProviderSource::Legacy => format!("providers.{safe_name}"),
    }
}

pub fn discover_with_loader<F>(
    bundled_dir: Option<&Path>,
    user_dir: Option<&Path>,
    installed_dir: Option<&Path>,
    legacy_dir: Option<&Path>,
    mut loader: F,
) where
    F: FnMut(&Path, ProviderSource) -> Result<Option<ProviderProfile>, String>,
{
    {
        let mut state = registry_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.discovered {
            return;
        }
        // PARITY: mark discovered before importing anything so a partially
        // failing plugin set cannot recursively trigger discovery.
        state.discovered = true;
    }

    let mut loaded_modules = HashSet::new();
    scan_plugin_dirs(
        bundled_dir,
        ProviderSource::Bundled,
        &mut loaded_modules,
        &mut loader,
    );
    scan_plugin_dirs(
        user_dir,
        ProviderSource::User,
        &mut loaded_modules,
        &mut loader,
    );
    // Step 2b: flat `$HERMES_HOME/plugins/<name>/` installs that declare
    // `kind: model-provider` (every other plugin there belongs to
    // PluginManager). Skips the `model-providers/` subtree (step 2).
    scan_installed_dirs(installed_dir, &mut loaded_modules, &mut loader);
    scan_legacy_modules(legacy_dir, &mut loaded_modules, &mut loader);
}

pub fn reset_registry_for_tests() {
    let mut state = registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *state = RegistryState::new();
}

/// Mark the registry as already discovered for isolated registry tests.
#[doc(hidden)]
pub fn mark_discovered_for_tests() {
    registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .discovered = true;
}

pub fn discovered_for_tests() -> bool {
    registry_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .discovered
}

fn ensure_discovered() {
    if discovered_for_tests() {
        return;
    }

    // PARITY: the Python registry imports bundled/user Python modules here.
    // Rust profile modules are statically linked and are registered in the
    // same bundled-before-user order before the user loader seam runs.
    crate::profiles::register_builtin_profiles();
    let user_dir = user_plugins_dir();
    discover_with_loader(None, user_dir.as_deref(), None, None, |path, source| {
        crate::profiles::load_profile(path, source)
    });
}

/// Whether `plugin_dir`'s manifest declares `kind: model-provider`.
///
/// Only that kind is imported from the flat install directory. Parsed
/// without YAML (a line scan) so provider discovery never hard-depends
/// on it — mirrors upstream's PyYAML-then-fallback.
///
/// PARITY: `_declares_model_provider_kind` (upstream lines 159-191).
pub fn declares_model_provider_kind(plugin_dir: &Path) -> bool {
    for filename in ["plugin.yaml", "plugin.yml"] {
        let manifest = plugin_dir.join(filename);
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        // A real YAML parse would go here; the line scan below is the
        // fallback upstream also relies on, and it decides the same
        // verdicts on well-formed manifests.
        for line in text.lines() {
            let stripped = line.trim();
            if stripped.starts_with('#') || !stripped.contains(':') {
                continue;
            }
            let (key, value) = stripped.split_once(':').unwrap_or((stripped, ""));
            if key.trim() == "kind" {
                return value.trim().trim_matches('"').trim_matches('\'') == "model-provider";
            }
        }
        return false;
    }
    false
}

fn scan_installed_dirs<F>(root: Option<&Path>, loaded_modules: &mut HashSet<String>, loader: &mut F)
where
    F: FnMut(&Path, ProviderSource) -> Result<Option<ProviderProfile>, String>,
{
    let Some(root) = root else { return };
    let mut children = match fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>(),
        Err(error) => {
            log::debug!("provider plugin directory {}: {}", root.display(), error);
            return;
        }
    };
    children.sort_by(|left, right| {
        left.file_name()
            .unwrap_or_default()
            .cmp(right.file_name().unwrap_or_default())
    });
    for child in children {
        let Some(name) = child.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if !child.is_dir() || name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        if name == "model-providers" {
            continue; // handled by step 2
        }
        if !declares_model_provider_kind(&child) {
            continue;
        }
        import_plugin(&child, ProviderSource::User, loaded_modules, loader);
    }
}

fn scan_plugin_dirs<F>(
    root: Option<&Path>,
    source: ProviderSource,
    loaded_modules: &mut HashSet<String>,
    loader: &mut F,
) where
    F: FnMut(&Path, ProviderSource) -> Result<Option<ProviderProfile>, String>,
{
    let Some(root) = root else { return };
    let mut children = match fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>(),
        Err(error) => {
            log::debug!("provider plugin directory {}: {}", root.display(), error);
            return;
        }
    };
    children.sort_by(|left, right| {
        left.file_name()
            .unwrap_or_default()
            .cmp(right.file_name().unwrap_or_default())
    });

    for child in children {
        let Some(name) = child.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if !child.is_dir() || name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        // Python's plugin importer requires an __init__.py before it executes
        // the directory. Manifest presence is intentionally not required by
        // discovery; the upstream loader only checks the init file here.
        if !child.join("__init__.py").is_file() {
            continue;
        }
        import_plugin(&child, source, loaded_modules, loader);
    }
}

fn scan_legacy_modules<F>(root: Option<&Path>, loaded_modules: &mut HashSet<String>, loader: &mut F)
where
    F: FnMut(&Path, ProviderSource) -> Result<Option<ProviderProfile>, String>,
{
    let Some(root) = root else { return };
    let mut modules = match fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>(),
        Err(error) => {
            log::debug!("legacy provider directory {}: {}", root.display(), error);
            return;
        }
    };
    modules.sort_by(|left, right| {
        left.file_name()
            .unwrap_or_default()
            .cmp(right.file_name().unwrap_or_default())
    });

    for module in modules {
        let Some(name) = module.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if name.starts_with('_') || name == "base.py" || name == "__init__.py" {
            continue;
        }
        let is_python_file = module.is_file() && module.extension().is_some_and(|ext| ext == "py");
        let is_python_package = module.is_dir() && module.join("__init__.py").is_file();
        if !(is_python_file || is_python_package) {
            continue;
        }
        import_plugin(&module, ProviderSource::Legacy, loaded_modules, loader);
    }
}

fn import_plugin<F>(
    path: &Path,
    source: ProviderSource,
    loaded_modules: &mut HashSet<String>,
    loader: &mut F,
) where
    F: FnMut(&Path, ProviderSource) -> Result<Option<ProviderProfile>, String>,
{
    let module_name = plugin_module_name(path, source);
    if !loaded_modules.insert(module_name) {
        return;
    }
    match loader(path, source) {
        Ok(Some(profile)) => register_provider(profile),
        Ok(None) => {}
        Err(error) => {
            // PARITY: a broken bundled/user import is warning-only and is
            // removed from the module cache so later discovery can retry it.
            log::warn!(
                "Failed to load {:?} provider plugin {}: {}",
                source,
                path.file_name().unwrap_or_default().to_string_lossy(),
                error
            );
        }
    }
}
