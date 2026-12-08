//! Plugin-registered TTS provider dispatch.
//!
//! PARITY: `speech/synthesis/plugins.py` @ a6d60ed (`_plugin_route_key`,
//! `_dispatch_to_plugin_provider`, `_plugin_provider_is_voice_compatible`,
//! `_plugin_pcm_streaming_provider`) + `speech/command_provider.py` @ a6d60ed
//! (`BUILTIN_TTS_PROVIDERS`, `_is_command_provider_config`,
//! `_resolve_command_config` shape) + `tools/tts_tool.py` @ a6d60ed
//! (`NOUS_MANAGED_PROVIDER` routes through the OpenAI path, never plugins).
//!
//! Only routing / predicate logic lives here. Plugin discovery
//! (`hermes_cli.plugins._ensure_plugins_discovered`) and the real
//! `TTSProvider.synthesize` call stay with the synthesis layer (deferred
//! seams): dispatch takes a `PluginRegistry` lookup plus a `synthesize`
//! callback the caller wires to the real provider object.

use std::collections::HashMap;

/// Every `tts.provider` value in this set is served natively; plugins never
/// win over one, even if a same-named plugin exists.
///
/// PARITY: `command_provider.py::BUILTIN_TTS_PROVIDERS`.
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

/// Normalized provider key, or `None` when the name is empty.
pub fn normalize_provider_key(provider: &str) -> Option<String> {
    let key = provider.trim().to_lowercase();
    if key.is_empty() {
        None
    } else {
        Some(key)
    }
}

/// True when *config* declares a command-type provider (has a non-empty
/// `command`; `type` is absent or `"command"`).
///
/// PARITY: `command_provider.py::_is_command_provider_config`.
pub fn is_command_provider_config(config: &serde_json::Value) -> bool {
    let serde_json::Value::Object(map) = config else {
        return false;
    };
    let ptype = map
        .get("type")
        .map(|v| v.as_str().unwrap_or("").trim().to_lowercase())
        .unwrap_or_default();
    if ptype != "" && ptype != "command" {
        return false;
    }
    matches!(map.get("command"), Some(serde_json::Value::String(c)) if !c.trim().is_empty())
}

/// Named provider config: `providers.<name>` (canonical), else top-level
/// `<name>` for non-built-in names only.
///
/// PARITY: `command_provider.py::_named_provider_config`.
fn named_provider_config<'a>(
    tts_config: &'a serde_json::Value,
    name: &str,
) -> Option<&'a serde_json::Value> {
    let serde_json::Value::Object(top) = tts_config else {
        return None;
    };
    let providers = top.get("providers").and_then(|v| v.as_object());
    if let Some(section) = providers.and_then(|p| p.get(name)) {
        if section.is_object() {
            return Some(section);
        }
    }
    if BUILTIN_TTS_PROVIDERS.contains(&name) {
        return None;
    }
    top.get(name).filter(|v| v.is_object())
}

/// Normalized *provider* when a plugin may service it, else `None`: built-in
/// names (and the managed `"nous"` row) never reach the registry, and a
/// same-named `type: command` provider wins (config is more local than a
/// plugin install).
///
/// PARITY: `plugins.py::_plugin_route_key`.
pub fn plugin_route_key(provider: &str, tts_config: &serde_json::Value) -> Option<String> {
    let key = normalize_provider_key(provider)?;
    if BUILTIN_TTS_PROVIDERS.contains(&key.as_str())
        || key == crate::tool_backend_helpers::NOUS_MANAGED_PROVIDER
    {
        return None;
    }
    if let Some(named) = named_provider_config(tts_config, &key) {
        if is_command_provider_config(named) {
            return None;
        }
    }
    Some(key)
}

/// Voice / model / speed forwarded to a plugin call (`None` = provider
/// default). Shared by `synthesize` and the streaming path so a streamed reply
/// keeps the configured voice.
///
/// PARITY: `plugins.py::_plugin_voice_kwargs`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginVoiceKwargs<'a> {
    pub voice: Option<&'a str>,
    pub model: Option<&'a str>,
    pub speed: Option<f64>,
}

pub fn plugin_voice_kwargs(tts_config: &serde_json::Value) -> PluginVoiceKwargs<'_> {
    let map = tts_config.as_object();
    let str_or_none = |key: &str| {
        map.and_then(|m| m.get(key))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
    };
    let speed = map
        .and_then(|m| m.get("speed"))
        .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)));
    PluginVoiceKwargs {
        voice: str_or_none("voice"),
        model: str_or_none("model"),
        speed,
    }
}

/// What a registered plugin reports about itself. Plain data: the caller
/// wires the real `TTSProvider` object behind `synthesize_via`.
#[derive(Debug, Clone)]
pub struct PluginDescriptor {
    pub name: String,
    /// `Ok(value)` for `voice_compatible`; `Err` models a buggy property
    /// that raises (upstream maps it to `False`, never a crash).
    pub voice_compatible: Result<bool, String>,
    pub synthesize_result: Result<Option<String>, String>,
    pub streams_pcm: bool,
    pub stream_sample_rate: Option<f64>,
    pub available: bool,
}

/// Registry seam: discovery + lookup stay with the synthesis layer; dispatch
/// calls `lookup` then `synthesize_via` exactly once on a hit.
pub trait PluginRegistry {
    fn lookup(&self, key: &str) -> Option<PluginDescriptor>;
    #[allow(clippy::too_many_arguments)]
    fn synthesize_via(
        &self,
        key: &str,
        text: &str,
        output_path: &str,
        format: &str,
        voice: Option<&str>,
        model: Option<&str>,
        speed: Option<f64>,
    ) -> Result<Option<String>, String>;
}

/// In-memory registry for tests (and the row parity tests, which link the
/// crate without `cfg(test)`). Production wires discovery + real providers.
pub mod test_registry {
    use super::*;
    use std::cell::RefCell;

    pub struct FakeRegistry {
        pub providers: HashMap<String, PluginDescriptor>,
        pub calls: RefCell<Vec<HashMap<String, String>>>,
    }

    impl FakeRegistry {
        pub fn new(providers: Vec<PluginDescriptor>) -> Self {
            Self {
                providers: providers.into_iter().map(|p| (p.name.clone(), p)).collect(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl PluginRegistry for FakeRegistry {
        fn lookup(&self, key: &str) -> Option<PluginDescriptor> {
            self.providers.get(key).cloned()
        }

        fn synthesize_via(
            &self,
            key: &str,
            text: &str,
            output_path: &str,
            format: &str,
            voice: Option<&str>,
            model: Option<&str>,
            speed: Option<f64>,
        ) -> Result<Option<String>, String> {
            let mut call = HashMap::new();
            call.insert("key".to_string(), key.to_string());
            call.insert("text".to_string(), text.to_string());
            call.insert("output_path".to_string(), output_path.to_string());
            call.insert("format".to_string(), format.to_string());
            call.insert("voice".to_string(), voice.unwrap_or("").to_string());
            call.insert("model".to_string(), model.unwrap_or("").to_string());
            call.insert("speed".to_string(), speed.map(|s| s.to_string()).unwrap_or_default());
            self.calls.borrow_mut().push(call);
            self.providers
                .get(key)
                .cloned()
                .map(|p| p.synthesize_result)
                .unwrap_or(Ok(None))
        }
    }
}

/// Route to a plugin-registered TTS provider: `Ok(Some(path))` when a plugin
/// fired, `Ok(None)` = fall through to built-in dispatch, `Err` = the plugin
/// raised (propagates to the tool error envelope, never swallowed).
///
/// PARITY: `plugins.py::_dispatch_to_plugin_provider`.
pub fn dispatch_to_plugin_provider(
    text: &str,
    output_path: &str,
    provider: &str,
    tts_config: &serde_json::Value,
    registry: &dyn PluginRegistry,
) -> Result<Option<String>, String> {
    let Some(key) = plugin_route_key(provider, tts_config) else {
        return Ok(None);
    };
    if registry.lookup(&key).is_none() {
        return Ok(None);
    }
    let format = tts_config
        .get("output_format")
        .and_then(|v| v.as_str())
        .unwrap_or("mp3")
        .to_lowercase();
    let format = if format.is_empty() { "mp3".to_string() } else { format };
    let kwargs = plugin_voice_kwargs(tts_config);
    let written = registry.synthesize_via(
        &key,
        text,
        output_path,
        &format,
        kwargs.voice,
        kwargs.model,
        kwargs.speed,
    )?;
    match written {
        Some(path) if !path.is_empty() => Ok(Some(path)),
        _ => Ok(Some(output_path.to_string())),
    }
}

/// True when the registered plugin opts into voice-bubble delivery.
/// Unknown names and provider errors read as `False`, never a crash.
///
/// PARITY: `plugins.py::_plugin_provider_is_voice_compatible`.
pub fn plugin_provider_is_voice_compatible(
    provider: &str,
    registry: &dyn PluginRegistry,
) -> bool {
    let Some(key) = normalize_provider_key(provider) else {
        return false;
    };
    if BUILTIN_TTS_PROVIDERS.contains(&key.as_str()) {
        return false;
    }
    match registry.lookup(&key) {
        Some(descriptor) => descriptor.voice_compatible.unwrap_or(false),
        None => false,
    }
}

/// `(plugin name, sample_rate)` when the plugin servicing *provider* opted
/// into raw-PCM streaming: `streams_pcm` truthy AND `stream_sample_rate` a
/// finite number >= 1 Hz AND `is_available()`. A same-named command provider
/// or any failed check falls back to per-sentence synthesis (`None`).
///
/// PARITY: `plugins.py::_plugin_pcm_streaming_provider`.
pub fn plugin_pcm_streaming_provider(
    provider: &str,
    tts_config: &serde_json::Value,
    registry: &dyn PluginRegistry,
) -> Option<(String, u32)> {
    let key = plugin_route_key(provider, tts_config)?;
    let descriptor = registry.lookup(&key)?;
    if !descriptor.streams_pcm || !descriptor.available {
        return None;
    }
    let rate = descriptor.stream_sample_rate?;
    if !rate.is_finite() || rate < 1.0 {
        return None;
    }
    Some((key, rate as u32))
}
