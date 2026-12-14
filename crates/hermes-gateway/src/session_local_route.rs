//! Resolve `-m <alias | provider:model | provider/model>` at `session.create`.
//!
//! PARITY: `gateway/session_local_route.py` @ a6d60ed (whole module, lines
//! 1-50). The client sends the raw `-m` string; the owner decodes it against
//! the profile's config snapshot. An unresolved alias must never become the
//! model sent to the profile's default provider with that provider's key.
//!
//! TRANSLATION NOTE: upstream delegates alias decoding to
//! `hermes_cli.model_switch::resolve_startup_model_route` and named-provider
//! lookup to `hermes_cli.runtime_provider_custom::_get_named_custom_provider`.
//! Those owner functions are inlined here over the caller's config snapshot;
//! no process-global alias cache is kept. Three upstream dependencies are not
//! available in this crate and are approximated as follows:
//!   - secrets come from the process environment or `HERMES_HOME/.env`, not a
//!     multiplexed per-profile secret scope;
//!   - provider ids and aliases use the pinned static catalog tables (no
//!     plugin registry or models.dev catalog lookup);
//!   - an `openrouter` current provider suppresses every `provider/model`
//!     split instead of only catalog-known OpenRouter slugs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;

use hermes_constants::get_hermes_home;
use serde_json::{Map, Value};

/// PARITY: `StartupModelRoute` (`hermes_cli.model_switch`, lines 352-358).
/// `Debug` hides the launch key; never log or format it verbatim.
#[derive(Clone, PartialEq, Eq)]
pub struct StartupModelRoute {
    pub model: String,
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
}

impl fmt::Debug for StartupModelRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartupModelRoute")
            .field("model", &self.model)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// `str(value or "").strip()` from the upstream helpers.
fn clean(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// PARITY: `DirectAlias` (`hermes_cli.model_switch`, lines 173-190).
#[derive(Clone)]
struct DirectAlias {
    model: String,
    provider: String,
    base_url: String,
    api_key: String,
    key_env: String,
}

/// PARITY: `_load_direct_aliases` (`hermes_cli.model_switch`, lines 204-253)
/// with `alias_config` always set, so no global cache is involved.
fn load_direct_aliases(config: &Map<String, Value>) -> BTreeMap<String, DirectAlias> {
    let mut aliases = BTreeMap::new();

    if let Some(entries) = config.get("model_aliases").and_then(Value::as_object) {
        for (name, entry) in entries {
            let Some(fields) = entry.as_object() else {
                continue;
            };
            let model = clean(fields.get("model"));
            let key = name.trim().to_lowercase();
            if model.is_empty() || key.is_empty() {
                continue;
            }
            let provider = clean(fields.get("provider"));
            aliases.insert(
                key,
                DirectAlias {
                    model,
                    provider: if provider.is_empty() {
                        "custom".to_owned()
                    } else {
                        provider
                    },
                    base_url: clean(fields.get("base_url")),
                    api_key: clean(fields.get("api_key")),
                    key_env: clean(fields.get("key_env")),
                },
            );
        }
    }

    let model_cfg = config.get("model").and_then(Value::as_object);
    if let Some(simple) = model_cfg
        .and_then(|model| model.get("aliases"))
        .and_then(Value::as_object)
    {
        let current = model_cfg
            .and_then(|model| model.get("provider"))
            .map(|value| clean(Some(value)))
            .unwrap_or_default();
        for (name, value) in simple {
            let key = name.trim().to_lowercase();
            if key.is_empty() || aliases.contains_key(&key) {
                continue;
            }
            match value {
                Value::Object(fields) => {
                    let model = clean(fields.get("model"));
                    if model.is_empty() {
                        continue;
                    }
                    let provider = clean(fields.get("provider"));
                    aliases.insert(
                        key,
                        DirectAlias {
                            model,
                            provider: if !provider.is_empty() {
                                provider
                            } else if !current.is_empty() {
                                current.clone()
                            } else {
                                "custom".to_owned()
                            },
                            base_url: clean(fields.get("base_url")),
                            api_key: clean(fields.get("api_key")),
                            key_env: clean(fields.get("key_env")),
                        },
                    );
                }
                Value::String(raw) => {
                    let text = raw.trim();
                    if text.is_empty() {
                        continue;
                    }
                    let (provider, model) = match text.split_once('/') {
                        Some((provider, model)) => (provider.trim(), model.trim()),
                        None => (current.as_str(), text),
                    };
                    if model.is_empty() {
                        continue;
                    }
                    aliases.insert(
                        key,
                        DirectAlias {
                            model: model.to_owned(),
                            provider: if provider.is_empty() {
                                current.clone()
                            } else {
                                provider.to_owned()
                            },
                            base_url: String::new(),
                            api_key: String::new(),
                            key_env: String::new(),
                        },
                    );
                }
                _ => {}
            }
        }
    }
    aliases
}

/// PARITY: `direct_alias_api_key` (`hermes_cli.model_switch`, lines 305-316).
fn alias_api_key(alias: &DirectAlias) -> String {
    let raw = alias.api_key.trim();
    if let Some(name) = raw.strip_prefix("${").and_then(|text| text.strip_suffix('}')) {
        return secret(name.trim());
    }
    if !raw.is_empty() {
        return raw.to_owned();
    }
    secret(alias.key_env.trim())
}

/// Process env first, then `HERMES_HOME/.env`, as upstream
/// `get_env_prefer_dotenv` does for an unscoped caller.
fn secret(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    if let Ok(value) = std::env::var(name) {
        let value = value.trim();
        if !value.is_empty() {
            return value.to_owned();
        }
    }
    let Ok(contents) = fs::read_to_string(get_hermes_home().join(".env")) else {
        return String::new();
    };
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != name {
            continue;
        }
        let value = value.trim();
        let unquoted = value
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'))
            .or_else(|| {
                value
                    .strip_prefix('\'')
                    .and_then(|text| text.strip_suffix('\''))
            })
            .unwrap_or(value);
        return unquoted.trim().to_owned();
    }
    String::new()
}

/// Pinned `hermes_cli.models_catalog_static.CANONICAL_PROVIDERS` slugs plus
/// overlay ids that are addressable on typed paths.
const PROVIDER_IDS: &[&str] = &[
    "nous",
    "fireworks",
    "openrouter",
    "moa",
    "novita",
    "lmstudio",
    "anthropic",
    "openai",
    "openai-codex",
    "openai-api",
    "alibaba",
    "xai-oauth",
    "xiaomi",
    "tencent-tokenhub",
    "tencent-tokenplan",
    "nvidia",
    "huggingface",
    "vertex",
    "deepseek",
    "xai",
    "zai",
    "kimi-coding",
    "kimi-coding-cn",
    "stepfun",
    "minimax",
    "minimax-oauth",
    "minimax-cn",
    "ollama-cloud",
    "arcee",
    "gmi",
    "kilocode",
    "opencode-zen",
    "opencode-go",
    "bedrock",
    "azure-foundry",
    "ai-gateway",
    "qwen-oauth",
    "actual",
    "nebius-token-factory",
    "vercel",
    "opencode",
    "kilo",
    "custom",
];

/// Pinned `hermes_cli.models_catalog_static._PROVIDER_ALIASES` entries.
const PROVIDER_ALIASES: &[(&str, &str)] = &[
    ("glm", "zai"),
    ("z-ai", "zai"),
    ("z.ai", "zai"),
    ("zhipu", "zai"),
    ("google-vertex", "vertex"),
    ("vertex-ai", "vertex"),
    ("gcp-vertex", "vertex"),
    ("vertexai", "vertex"),
    ("kimi", "kimi-coding"),
    ("moonshot", "kimi-coding"),
    ("kimi-cn", "kimi-coding-cn"),
    ("moonshot-cn", "kimi-coding-cn"),
    ("step", "stepfun"),
    ("stepfun-coding-plan", "stepfun"),
    ("arcee-ai", "arcee"),
    ("arceeai", "arcee"),
    ("gmi-cloud", "gmi"),
    ("gmicloud", "gmi"),
    ("fireworks-ai", "fireworks"),
    ("fw", "fireworks"),
    ("actual-computer", "actual"),
    ("actualcomputer", "actual"),
    ("aci", "actual"),
    ("nebius", "nebius-token-factory"),
    ("nebius-tokenfactory", "nebius-token-factory"),
    ("nebius-tf", "nebius-token-factory"),
    ("token-factory", "nebius-token-factory"),
    ("tokenfactory", "nebius-token-factory"),
    ("minimax-china", "minimax-cn"),
    ("minimax_cn", "minimax-cn"),
    ("minimax-portal", "minimax-oauth"),
    ("minimax-global", "minimax-oauth"),
    ("minimax_oauth", "minimax-oauth"),
    ("claude", "anthropic"),
    ("claude-code", "anthropic"),
    ("deep-seek", "deepseek"),
    ("opencode", "opencode-zen"),
    ("zen", "opencode-zen"),
    ("go", "opencode-go"),
    ("opencode-go-sub", "opencode-go"),
    ("aigateway", "ai-gateway"),
    ("vercel", "ai-gateway"),
    ("vercel-ai-gateway", "ai-gateway"),
    ("kilo", "kilocode"),
    ("kilo-code", "kilocode"),
    ("kilo-gateway", "kilocode"),
    ("dashscope", "alibaba"),
    ("aliyun", "alibaba"),
    ("qwen", "alibaba"),
    ("alibaba-cloud", "alibaba"),
    ("qwen-portal", "qwen-oauth"),
    ("hf", "huggingface"),
    ("hugging-face", "huggingface"),
    ("huggingface-hub", "huggingface"),
    ("novita-ai", "novita"),
    ("novitaai", "novita"),
    ("mimo", "xiaomi"),
    ("xiaomi-mimo", "xiaomi"),
    ("tencent", "tencent-tokenhub"),
    ("tokenhub", "tencent-tokenhub"),
    ("tencent-cloud", "tencent-tokenhub"),
    ("tencentmaas", "tencent-tokenhub"),
    ("tokenplan", "tencent-tokenplan"),
    ("tencent-lkeap", "tencent-tokenplan"),
    ("aws", "bedrock"),
    ("aws-bedrock", "bedrock"),
    ("amazon-bedrock", "bedrock"),
    ("amazon", "bedrock"),
    ("grok", "xai"),
    ("grok-oauth", "xai-oauth"),
    ("xai-oauth", "xai-oauth"),
    ("x-ai-oauth", "xai-oauth"),
    ("xai-grok-oauth", "xai-oauth"),
    ("x-ai", "xai"),
    ("x.ai", "xai"),
    ("nim", "nvidia"),
    ("nvidia-nim", "nvidia"),
    ("build-nvidia", "nvidia"),
    ("nemotron", "nvidia"),
    ("lmstudio", "lmstudio"),
    ("lm-studio", "lmstudio"),
    ("lm_studio", "lmstudio"),
    ("chatgpt", "openai-codex"),
    ("chatgpt-codex", "openai-codex"),
    ("ollama", "custom"),
    ("ollama_cloud", "ollama-cloud"),
    ("local", "custom"),
    ("vllm", "custom"),
];

const AGGREGATORS: &[&str] = &[
    "openrouter",
    "moa",
    "ai-gateway",
    "vercel",
    "opencode",
    "opencode-zen",
    "opencode-go",
    "kilocode",
    "kilo",
    "huggingface",
    "novita",
    "kimi-coding",
    "kimi-coding-cn",
    "minimax-oauth",
    "minimax-global",
];

fn canonical_provider(name: &str) -> String {
    let key = name.trim().to_lowercase();
    PROVIDER_ALIASES
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, canonical)| (*canonical).to_owned())
        .unwrap_or(key)
}

fn known_provider(name: &str) -> bool {
    PROVIDER_IDS.contains(&name)
        || PROVIDER_ALIASES
            .iter()
            .any(|(alias, _)| *alias == name)
}

fn is_aggregator(provider: &str) -> bool {
    let canonical = canonical_provider(provider);
    canonical.starts_with("custom:") || AGGREGATORS.contains(&canonical.as_str())
}

/// PARITY: `hermes_cli.providers.custom_provider_slug` (lines 533-539).
fn custom_provider_slug(display_name: &str, provider_key: &str) -> String {
    let identity = if provider_key.trim().is_empty() {
        display_name.trim()
    } else {
        provider_key.trim()
    };
    let normalized = identity.to_lowercase().replace(' ', "-");
    if normalized.starts_with("custom:") {
        normalized
    } else {
        format!("custom:{normalized}")
    }
}

/// PARITY: `hermes_cli.providers.custom_provider_aliases` (lines 542-557).
fn custom_provider_aliases(display_name: &str, provider_key: &str) -> BTreeSet<String> {
    let mut aliases = BTreeSet::new();
    for value in [display_name, provider_key] {
        let raw = value.trim().to_lowercase();
        if raw.is_empty() {
            continue;
        }
        let normalized = raw.replace(' ', "-");
        aliases.insert(raw);
        aliases.insert(normalized.clone());
        aliases.insert(custom_provider_slug(&normalized, ""));
        if let Some(suffix) = normalized.strip_prefix("custom:") && !suffix.is_empty() {
            aliases.insert(suffix.to_owned());
            aliases.insert(format!("custom:{normalized}"));
        }
    }
    aliases
}

fn configured_custom_ids(config: &Map<String, Value>) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if let Some(providers) = config.get("providers").and_then(Value::as_object) {
        for (key, entry) in providers {
            let Some(fields) = entry.as_object() else {
                continue;
            };
            ids.insert(custom_provider_slug(&clean(fields.get("name")), key));
        }
    }
    if let Some(entries) = config.get("custom_providers").and_then(Value::as_array) {
        for entry in entries.iter().filter_map(Value::as_object) {
            let name = clean(entry.get("name"));
            if !name.is_empty() {
                ids.insert(custom_provider_slug(&name, ""));
            }
        }
    }
    ids
}

/// PARITY: `hermes_cli.models.parse_model_input` (lines 840-868), called
/// with an empty `current_provider`.
fn parse_model_input(raw: &str, custom_ids: &BTreeSet<String>) -> Option<(String, String)> {
    let colon = raw.find(':')?;
    if colon == 0 {
        return None;
    }
    let provider = raw[..colon].trim().to_lowercase();
    let model = raw[colon + 1..].trim();
    if provider.is_empty() || model.is_empty() || !known_provider(&provider) {
        return None;
    }
    if provider == "custom" {
        let lowered = raw.to_lowercase();
        let mut candidates: Vec<&String> = custom_ids
            .iter()
            .filter(|id| id.as_str() != "custom")
            .collect();
        candidates.sort_by(|left, right| right.len().cmp(&left.len()));
        for id in candidates {
            let prefix = format!("{id}:");
            if lowered.starts_with(&prefix) {
                let skip = id.chars().count() + 1;
                let model = raw
                    .char_indices()
                    .nth(skip)
                    .map(|(index, _)| raw[index..].trim().to_owned())
                    .unwrap_or_default();
                return Some((id.clone(), model));
            }
        }
        if let Some((name, actual)) = model.split_once(':') {
            let name = name.trim();
            let actual = actual.trim();
            if !name.is_empty() && !actual.is_empty() {
                let slug = format!("custom:{}", name.to_lowercase());
                if custom_ids.contains(&slug) {
                    return Some((slug, actual.to_owned()));
                }
                return Some(("custom".to_owned(), model.to_owned()));
            }
        }
        return Some(("custom".to_owned(), model.to_owned()));
    }
    Some((canonical_provider(&provider), model.to_owned()))
}

/// PARITY: `resolve_startup_model_route` (`hermes_cli.model_switch`, lines
/// 360-443), always called with `alias_config=config` from this module.
fn resolve_startup_model_route(
    raw_model: &str,
    explicit_provider: &str,
    current_provider: &str,
    config: &Map<String, Value>,
) -> Option<StartupModelRoute> {
    let raw = raw_model.trim();
    if raw.is_empty() {
        return None;
    }

    if let Some(alias) = load_direct_aliases(config).get(&raw.to_lowercase()) {
        if !explicit_provider.is_empty() {
            return Some(StartupModelRoute {
                model: alias.model.clone(),
                provider: explicit_provider.to_owned(),
                base_url: alias.base_url.clone(),
                api_key: String::new(),
            });
        }
        let provider = if alias.base_url.is_empty() {
            if alias.provider.is_empty() {
                "custom".to_owned()
            } else {
                alias.provider.clone()
            }
        } else {
            "custom".to_owned()
        };
        return Some(StartupModelRoute {
            model: alias.model.clone(),
            provider,
            base_url: alias.base_url.clone(),
            api_key: alias_api_key(alias),
        });
    }
    if !explicit_provider.is_empty() {
        return None;
    }

    if let Some((provider, model)) = parse_model_input(raw, &configured_custom_ids(config)) {
        return Some(StartupModelRoute {
            model,
            provider,
            base_url: String::new(),
            api_key: String::new(),
        });
    }
    if !raw.contains('/') {
        return None;
    }
    let (prefix, model) = raw.split_once('/')?;
    let prefix = prefix.trim();
    let model = model.trim();
    if prefix.is_empty() || model.is_empty() {
        return None;
    }

    // Upstream consults the live OpenRouter catalog here. Without it, keep
    // slash models on an aggregator instead of guessing a configured entry.
    if canonical_provider(current_provider) == "openrouter" {
        return None;
    }

    let mut configured = BTreeSet::new();
    if let Some(providers) = config.get("providers").and_then(Value::as_object) {
        for key in providers.keys() {
            if !key.trim().is_empty() {
                configured.insert(key.trim().to_lowercase());
            }
        }
    }
    if let Some(entries) = config.get("custom_providers").and_then(Value::as_array) {
        for entry in entries.iter().filter_map(Value::as_object) {
            let name = clean(entry.get("name"));
            if !name.is_empty() {
                configured.insert(format!("custom:{}", name.to_lowercase().replace(' ', "-")));
            }
        }
    }
    let canonical = canonical_provider(prefix);
    let provider = if configured.contains(&prefix.to_lowercase()) {
        prefix.to_owned()
    } else if configured.contains(&canonical.to_lowercase()) {
        canonical.clone()
    } else {
        return None;
    };
    if is_aggregator(&canonical) {
        return None;
    }
    Some(StartupModelRoute {
        model: model.to_owned(),
        provider,
        base_url: String::new(),
        api_key: String::new(),
    })
}

/// PARITY: `resolve_launch_route` (upstream lines 5-38). Keys other than the
/// route fields are carried through untouched.
pub fn resolve_launch_route(
    params: &Map<String, Value>,
    config: &Map<String, Value>,
) -> Map<String, Value> {
    let Some(model) = params.get("model").and_then(Value::as_str) else {
        return params.clone();
    };
    if model.trim().is_empty()
        || params.contains_key("base_url")
        || params.contains_key("api_key")
    {
        return params.clone();
    }

    let explicit_provider = clean(params.get("provider"));
    let current_provider = if explicit_provider.is_empty() {
        clean(
            config
                .get("model")
                .and_then(Value::as_object)
                .and_then(|model| model.get("provider")),
        )
    } else {
        explicit_provider.clone()
    };
    let Some(route) = resolve_startup_model_route(
        model,
        &explicit_provider,
        &current_provider.trim().to_lowercase(),
        config,
    ) else {
        return params.clone();
    };

    let mut resolved = params.clone();
    resolved.insert("model".to_owned(), Value::String(route.model));
    if !route.provider.is_empty() {
        resolved.insert("provider".to_owned(), Value::String(route.provider));
    }
    if !route.base_url.is_empty() {
        resolved.insert("base_url".to_owned(), Value::String(route.base_url));
    }
    if !route.api_key.is_empty() {
        resolved.insert("api_key".to_owned(), Value::String(route.api_key));
    }
    resolved
}

fn provider_enabled(entry: &Map<String, Value>) -> bool {
    match entry.get("enabled") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(flag)) => {
            !matches!(flag.trim().to_lowercase().as_str(), "false" | "0" | "no" | "off")
        }
        Some(Value::Number(number)) => number.as_i64() != Some(0),
        Some(_) => true,
    }
}

/// `hermes_cli.runtime_provider_custom._get_named_custom_provider` with
/// `resolve_credentials=False`: the entry's own default model, or `""`.
fn named_provider_model(requested: &str, config: &Map<String, Value>) -> String {
    let wanted = requested.trim().to_lowercase().replace(' ', "-");
    if wanted.is_empty() || wanted == "auto" {
        return String::new();
    }

    if let Some(providers) = config.get("providers").and_then(Value::as_object) {
        for (key, entry) in providers {
            let Some(fields) = entry.as_object() else {
                continue;
            };
            if !provider_enabled(fields)
                || !custom_provider_aliases(&clean(fields.get("name")), key).contains(&wanted)
            {
                continue;
            }
            let endpoint = ["api", "url", "base_url"]
                .into_iter()
                .find_map(|field| {
                    let value = clean(fields.get(field));
                    (!value.is_empty()).then_some(value)
                });
            if endpoint.is_some() {
                return clean(fields.get("default_model"));
            }
        }
    }

    if let Some(entries) = config.get("custom_providers").and_then(Value::as_array) {
        for entry in entries.iter().filter_map(Value::as_object) {
            let (Some(name), Some(base_url)) = (
                entry.get("name").and_then(Value::as_str),
                entry.get("base_url").and_then(Value::as_str),
            ) else {
                continue;
            };
            let aliases = custom_provider_aliases(name, &clean(entry.get("provider_key")));
            if !aliases.contains(&wanted) || base_url.trim().is_empty() {
                continue;
            }
            return clean(entry.get("model"));
        }
    }
    String::new()
}

/// PARITY: `entry_default_model` (upstream lines 41-50). An explicit model or
/// an unconfigured provider leaves the profile default in place.
pub fn entry_default_model(params: &Map<String, Value>, config: &Map<String, Value>) -> String {
    if params.contains_key("model") {
        return String::new();
    }
    let Some(provider) = params.get("provider").and_then(Value::as_str) else {
        return String::new();
    };
    let provider = provider.trim();
    if provider.is_empty() {
        return String::new();
    }
    named_provider_model(provider, config)
}
