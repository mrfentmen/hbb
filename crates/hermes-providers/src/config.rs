//! Config-backed provider selection and request defaults (LA1 tasks 7-9).
//!
//! `config.yaml` names the provider, model, base URL, and key; `.env`
//! supplies the provider-profile environment names when the key is not
//! inline. The profile supplies the auth scheme and default headers. This
//! module is the only bridge from `hermes-config` into a live transport;
//! the transport itself stays independent of the config crate.

use serde_json::{Map, Value};

use hermes_config::{lookup_env, Config, DotEnv};

use crate::contract::{ChatRequest, Provider, ProviderError};
use crate::registry::{get_provider_profile, normalize_provider_name};
use crate::transport::ChatCompletionsProvider;

/// Provider values resolved from one loaded config plus its `.env`.
///
/// The API key is deliberately not a field: it is read at build time and
/// passed to the transport, so this value can be logged or asserted without
/// ever carrying a credential.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderConfig {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
}

impl ProviderConfig {
    /// Read `model.provider`, `model.default`, `model.base_url`,
    /// `model.temperature`, `model.max_tokens`, and `agent.reasoning_effort`.
    /// Provider and model are required; the remaining values are optional.
    pub fn from_config(config: &Config) -> Result<Self, ProviderError> {
        let provider = config
            .model_provider()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| ProviderError::Model {
                provider: String::new(),
                model: String::new(),
            })?;
        let model = config
            .model_default()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| ProviderError::Model {
                provider: provider.clone(),
                model: String::new(),
            })?;
        Ok(Self {
            provider,
            model,
            base_url: config
                .model_base_url()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            temperature: config.model_temperature(),
            max_tokens: config.model_max_tokens(),
            reasoning_effort: config
                .reasoning_effort()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
        })
    }

    /// Fill an unset request model, temperature, and output cap from the
    /// config. Explicit request values always win.
    pub fn apply_defaults(&self, request: &mut ChatRequest) {
        if request.model.trim().is_empty() {
            request.model = self.model.clone();
        }
        if request.temperature.is_none() {
            request.temperature = self.temperature;
        }
        if request.max_tokens.is_none() {
            request.max_tokens = self.max_tokens;
        }
    }

    /// The reasoning object the profile hooks expect, or `None` when no
    /// effort is configured. The key names match the existing profile
    /// hooks (`enabled`, `effort`).
    pub fn reasoning_config(&self) -> Option<Map<String, Value>> {
        let effort = self.reasoning_effort.as_ref()?;
        let mut config = Map::new();
        config.insert("enabled".into(), Value::Bool(true));
        config.insert("effort".into(), Value::String(effort.clone()));
        Some(config)
    }
}

/// Build the live chat-completions provider named by the loaded config.
///
/// Selection is by `model.provider` (aliases normalized through the
/// registry). The profile supplies auth type and default headers; the
/// config supplies base URL, inline key, and model defaults. When the key is
/// absent, the profile's environment names are resolved from the process
/// environment first, then the profile's `.env` (SPEC §8.2 precedence).
pub fn provider_from_config(config: &Config) -> Result<Box<dyn Provider>, ProviderError> {
    let settings = ProviderConfig::from_config(config)?;
    let profile_name = normalize_provider_name(&settings.provider);
    let profile = get_provider_profile(&profile_name).ok_or_else(|| ProviderError::Model {
        provider: profile_name.clone(),
        model: settings.model.clone(),
    })?;
    if profile.api_mode != "chat_completions" || profile.auth_type != "api_key" {
        return Err(ProviderError::Model {
            provider: profile.name.clone(),
            model: settings.model.clone(),
        });
    }
    let dotenv = DotEnv::load(config.home()).map_err(|_| ProviderError::Transport {
        provider: profile.name.clone(),
        message: "could not load .env".into(),
    })?;
    let credential = config
        .model_api_key()
        .map(str::to_string)
        .or_else(|| {
            profile
                .env_vars
                .iter()
                .find_map(|name| lookup_env(&dotenv, name))
        });
    let provider = ChatCompletionsProvider::from_profile(
        profile,
        settings.base_url.as_deref(),
        credential.as_deref(),
    )?;
    let provider = match settings.reasoning_config() {
        Some(reasoning) => provider.with_reasoning_config(reasoning),
        None => provider,
    };
    Ok(Box::new(provider))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use hermes_config::resolve_home_from;

    fn load_config(root: &Path, text: &str) -> Config {
        std::fs::write(root.join("config.yaml"), text).unwrap();
        let home = resolve_home_from(
            Some(root.to_string_lossy().into_owned()),
            None,
            None,
        )
        .unwrap();
        Config::load(&home).unwrap()
    }

    fn request() -> ChatRequest {
        ChatRequest {
            model: String::new(),
            messages: Vec::new(),
            tools: Vec::new(),
            temperature: None,
            max_tokens: None,
        }
    }

    #[test]
    fn reads_provider_model_and_runtime_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let config = load_config(
            temp.path(),
            "model:\n  provider: deepseek\n  default: deepseek-chat\n  base_url: http://127.0.0.1:9/v1\n  api_key: sk-test-not-real\n  temperature: 0.2\n  max_tokens: 128\nagent:\n  reasoning_effort: low\n",
        );
        let settings = ProviderConfig::from_config(&config).unwrap();
        assert_eq!(settings.provider, "deepseek");
        assert_eq!(settings.model, "deepseek-chat");
        assert_eq!(
            settings.base_url.as_deref(),
            Some("http://127.0.0.1:9/v1")
        );
        assert!((settings.temperature.unwrap() - 0.2).abs() < f32::EPSILON);
        assert_eq!(settings.max_tokens, Some(128));
        assert_eq!(settings.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(
            settings
                .reasoning_config()
                .unwrap()
                .get("effort")
                .and_then(Value::as_str),
            Some("low")
        );
        assert_eq!(
            settings
                .reasoning_config()
                .unwrap()
                .get("enabled")
                .and_then(Value::as_bool),
            Some(true)
        );
        let shown = format!("{settings:?}");
        assert!(!shown.contains("sk-test-not-real"));
    }

    #[test]
    fn request_defaults_fill_only_unset_values() {
        let temp = tempfile::tempdir().unwrap();
        let config = load_config(
            temp.path(),
            "model:\n  provider: deepseek\n  default: deepseek-chat\n  temperature: 0.2\n  max_tokens: 128\n",
        );
        let settings = ProviderConfig::from_config(&config).unwrap();
        let mut empty = request();
        settings.apply_defaults(&mut empty);
        assert_eq!(empty.model, "deepseek-chat");
        assert_eq!(empty.temperature, Some(0.2));
        assert_eq!(empty.max_tokens, Some(128));

        let mut explicit = request();
        explicit.model = "other-model".into();
        explicit.temperature = Some(0.9);
        explicit.max_tokens = Some(7);
        settings.apply_defaults(&mut explicit);
        assert_eq!(explicit.model, "other-model");
        assert_eq!(explicit.temperature, Some(0.9));
        assert_eq!(explicit.max_tokens, Some(7));
    }

    #[test]
    fn missing_provider_or_model_is_a_typed_model_error() {
        let temp = tempfile::tempdir().unwrap();
        let no_provider = load_config(temp.path(), "model:\n  default: x\n");
        assert!(matches!(
            ProviderConfig::from_config(&no_provider),
            Err(ProviderError::Model { .. })
        ));

        let no_model = load_config(temp.path(), "model:\n  provider: deepseek\n");
        assert!(matches!(
            ProviderConfig::from_config(&no_model),
            Err(ProviderError::Model { .. })
        ));
    }

    #[test]
    fn selects_the_configured_provider_with_profile_auth_and_headers() {
        let temp = tempfile::tempdir().unwrap();
        let config = load_config(
            temp.path(),
            "model:\n  provider: deepseek\n  default: deepseek-chat\n  base_url: http://127.0.0.1:9/v1\n  api_key: sk-test-not-real\n",
        );
        let provider = provider_from_config(&config).unwrap();
        assert_eq!(provider.name(), "deepseek");
        assert_eq!(provider.profile().auth_type, "api_key");
        assert!(provider
            .profile()
            .default_headers
            .values()
            .all(|value| !value.contains("sk-test-not-real")));
    }

    #[test]
    fn provider_from_config_reads_the_profile_dotenv_key() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join(".env"),
            "DEEPSEEK_API_KEY=sk-test-not-real\n",
        )
        .unwrap();
        let config = load_config(
            temp.path(),
            "model:\n  provider: deepseek\n  default: deepseek-chat\n  base_url: http://127.0.0.1:9/v1\n",
        );
        let provider = provider_from_config(&config).unwrap();
        assert_eq!(provider.name(), "deepseek");
        assert_eq!(provider.profile().auth_type, "api_key");
    }
}
