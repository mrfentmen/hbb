//! Provider profile base surface.
//!
//! PARITY: `providers/base.py` @ 5d59366 (whole module, 344 lines).
//! Profiles are declarative; provider clients, credential rotation, and
//! streaming remain outside this module.
//!
//! Provider-specific hook overrides from subclasses fold into boolean
//! dispatch flags + free functions here (the file's established pattern).
//! `supported_reasoning_efforts` and `default_reasoning_config` are surfaced
//! because CustomProfile overrides both; `resolve_aux_model` and `create_client`
//! remain absent (`""` / `None`) because no Rust transport consults them.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, LOCATION, USER_AGENT,
};
use reqwest::{StatusCode, Url};
use serde_json::{Map, Value};

/// Rust representation of Python's `OMIT_TEMPERATURE` identity sentinel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FixedTemperature {
    CallerDefault,
    Omit,
    Value(f64),
}

/// Sentinel for providers that must omit the temperature field entirely.
pub const OMIT_TEMPERATURE: FixedTemperature = FixedTemperature::Omit;

/// PARITY: `OPENAI_COMPAT_WIRE_EFFORTS` — the widest OpenAI-compatible
/// reasoning-effort vocabulary, including `none` for an explicit disable.
pub const OPENAI_COMPAT_WIRE_EFFORTS: [&str; 7] =
    ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Model-catalog request shape selected by a provider profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelsFetchMode {
    /// OpenAI-compatible `/models` discovery with optional Bearer auth.
    Standard,
    /// Native Anthropic `/v1/models` discovery with `x-api-key` auth.
    Anthropic,
}

/// Declarative provider profile.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderProfile {
    pub name: String,
    pub api_mode: String,
    pub aliases: Vec<String>,
    pub display_name: String,
    pub description: String,
    pub signup_url: String,
    pub env_vars: Vec<String>,
    pub base_url: String,
    pub models_url: String,
    pub auth_type: String,
    pub supports_health_check: bool,
    pub supports_vision: bool,
    pub supports_vision_tool_messages: bool,
    pub supports_prompt_cache_key: bool,
    pub fallback_models: Vec<String>,
    pub hostname: String,
    pub default_headers: BTreeMap<String, String>,
    pub fixed_temperature: FixedTemperature,
    pub default_max_tokens: Option<u32>,
    pub default_aux_model: String,
    /// Use Actual Computer's environment-aware `/models` catalog hook.
    pub actual_catalog: bool,
    // PARITY: `supports_model_listing` (providers/base.py @ 5d59366) —
    // True → REST catalog probe; False → `fetch_models` returns None
    // without a network call (catalog comes from an SDK/subprocess).
    pub supports_model_listing: bool,
    /// Select a provider-specific model-catalog request shape.
    pub models_fetch_mode: ModelsFetchMode,
    /// Translate Hermes reasoning into Gemini's native thinking config.
    pub gemini_thinking: bool,
    /// Translate Hermes reasoning into Vertex's nested Google config.
    pub vertex_thinking: bool,
    /// Resolve DeepInfra's default vision model from its tagged live catalog.
    pub deepinfra_vision: bool,
    /// Translate DeepSeek V4+ reasoning into its thinking/reasoning wire shape.
    pub deepseek_reasoning: bool,
    /// Add Nous Portal tags/sticky routing and apply its reasoning omission rule.
    pub nous_portal: bool,
    /// Translate Ollama Cloud reasoning into top-level reasoning_effort.
    pub ollama_cloud_reasoning: bool,
    /// Translate MiniMax-M3 reasoning for the global OpenAI-compatible route.
    pub minimax_reasoning: bool,
    /// Translate Actual relay thinking toggle + reasoning_effort
    /// (`thinking_toggle_extras` over ACTUAL_RELAY_EFFORTS, always on).
    pub actual_reasoning: bool,
    /// Apply Custom/Ollama local reasoning and user-configured catalog hooks.
    pub custom_provider: bool,
    /// Apply Qwen Portal message normalization and request metadata hooks.
    pub qwen_portal: bool,
    /// Translate Upstage Solar reasoning into top-level reasoning_effort.
    pub upstage_reasoning: bool,
    /// Ask DashScope to preserve replayed prior-turn reasoning.
    pub dashscope_preserve_thinking: bool,
    /// Apply Kimi Coding's endpoint confirmation, k3 filtering, and reasoning
    /// wire-shape rules.
    pub kimi_coding: bool,
    /// Translate Z.AI GLM thinking and GLM-5.2 reasoning-effort controls.
    pub zai_reasoning: bool,
    /// Route Copilot reasoning through the live model-catalog effort list.
    pub copilot_reasoning: bool,
    /// Translate OpenCode Go model-specific reasoning controls.
    pub opencode_go_reasoning: bool,
    /// Route the reasoning configuration through `extra_body.reasoning`.
    pub reasoning_passthrough: bool,
    /// Strip `name`/`tool_name` from tool messages (NVIDIA NIM's stricter
    /// ToolMessage schema).
    pub nvidia_tool_strip: bool,
}

impl ProviderProfile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            api_mode: "chat_completions".into(),
            aliases: Vec::new(),
            display_name: String::new(),
            description: String::new(),
            signup_url: String::new(),
            env_vars: Vec::new(),
            base_url: String::new(),
            models_url: String::new(),
            auth_type: "api_key".into(),
            supports_health_check: true,
            supports_vision: false,
            supports_vision_tool_messages: true,
            supports_prompt_cache_key: false,
            fallback_models: Vec::new(),
            hostname: String::new(),
            default_headers: BTreeMap::new(),
            fixed_temperature: FixedTemperature::CallerDefault,
            default_max_tokens: None,
            default_aux_model: String::new(),
            actual_catalog: false,
            supports_model_listing: true,
            models_fetch_mode: ModelsFetchMode::Standard,
            gemini_thinking: false,
            vertex_thinking: false,
            deepinfra_vision: false,
            deepseek_reasoning: false,
            nous_portal: false,
            ollama_cloud_reasoning: false,
            minimax_reasoning: false,
            actual_reasoning: false,
            custom_provider: false,
            qwen_portal: false,
            upstage_reasoning: false,
            dashscope_preserve_thinking: false,
            kimi_coding: false,
            zai_reasoning: false,
            copilot_reasoning: false,
            opencode_go_reasoning: false,
            reasoning_passthrough: false,
            nvidia_tool_strip: false,
        }
    }

    pub fn get_hostname(&self) -> String {
        if !self.hostname.is_empty() {
            return self.hostname.clone();
        }
        if self.base_url.is_empty() {
            return String::new();
        }

        Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(ToOwned::to_owned))
            .unwrap_or_default()
    }

    pub fn prepare_messages(&self, messages: &[Value]) -> Vec<Value> {
        if self.qwen_portal {
            return prepare_qwen_messages(messages);
        }
        if self.nvidia_tool_strip {
            return prepare_nvidia_messages(messages);
        }
        messages.to_vec()
    }

    pub fn build_extra_body(
        &self,
        session_id: Option<&str>,
        context: &Map<String, Value>,
    ) -> Map<String, Value> {
        if self.nous_portal {
            return build_nous_extra_body(session_id, context);
        }
        if self.vertex_thinking {
            return build_vertex_extra_body(context);
        }
        if self.gemini_thinking {
            return build_gemini_extra_body(self, context);
        }
        if self.qwen_portal {
            return build_qwen_extra_body();
        }
        Map::new()
    }

    pub fn build_api_kwargs_extras(
        &self,
        reasoning_config: Option<&Map<String, Value>>,
        context: &Map<String, Value>,
    ) -> (Map<String, Value>, Map<String, Value>) {
        if self.qwen_portal {
            return build_qwen_api_kwargs_extras(context);
        }
        if self.opencode_go_reasoning {
            return build_opencode_go_reasoning(reasoning_config, context);
        }
        if self.kimi_coding {
            return build_kimi_reasoning(reasoning_config, context);
        }
        if self.zai_reasoning {
            return build_zai_reasoning(reasoning_config, context);
        }
        if self.upstage_reasoning {
            return build_upstage_reasoning(reasoning_config, context);
        }
        if self.dashscope_preserve_thinking {
            return build_dashscope_preserve_thinking(context);
        }
        if self.nous_portal {
            return build_nous_api_kwargs_extras(reasoning_config, context);
        }
        if self.deepseek_reasoning {
            return build_deepseek_reasoning(reasoning_config, context);
        }
        if self.ollama_cloud_reasoning {
            return build_ollama_cloud_reasoning(reasoning_config, context);
        }
        if self.minimax_reasoning {
            return build_minimax_reasoning(reasoning_config, context);
        }
        if self.actual_reasoning {
            return build_actual_reasoning(reasoning_config);
        }
        if self.custom_provider {
            return build_custom_reasoning(reasoning_config, context);
        }
        if self.copilot_reasoning {
            return build_copilot_reasoning(reasoning_config, context);
        }
        if !self.reasoning_passthrough {
            return (Map::new(), Map::new());
        }

        // PARITY: VercelAIGatewayProfile defaults its typed
        // `supports_reasoning=True` parameter when the transport does not
        // supply the context key, and emits no reasoning body when it is false.
        let supports_reasoning = context
            .get("supports_reasoning")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !supports_reasoning {
            return (Map::new(), Map::new());
        }

        let reasoning = reasoning_config.cloned().unwrap_or_else(|| {
            Map::from_iter([
                ("enabled".into(), Value::Bool(true)),
                ("effort".into(), Value::String("medium".into())),
            ])
        });
        let mut extra_body = Map::new();
        extra_body.insert("reasoning".into(), Value::Object(reasoning));
        (extra_body, Map::new())
    }

    /// PARITY: CustomProfile declares the OpenAI-compatible wire set so a
    /// Responses-transport clamp does not silently demote its configured level.
    pub fn supported_reasoning_efforts(&self, _model: Option<&str>) -> Option<Vec<String>> {
        self.custom_provider.then(|| {
            OPENAI_COMPAT_WIRE_EFFORTS
                .iter()
                .map(|effort| (*effort).to_owned())
                .collect()
        })
    }

    /// PARITY: an unset CustomProfile effort defaults to medium so a hosted
    /// relay's ceiling does not become the agent's default.
    pub fn default_reasoning_config(&self, _model: Option<&str>) -> Option<Map<String, Value>> {
        self.custom_provider.then(|| {
            Map::from_iter([
                ("enabled".into(), Value::Bool(true)),
                ("effort".into(), Value::String("medium".into())),
            ])
        })
    }

    pub fn default_vision_model(&self) -> Option<String> {
        if self.deepinfra_vision {
            return deepinfra_default_vision_model();
        }
        None
    }

    pub fn get_max_tokens(&self, model: Option<&str>) -> Option<u32> {
        if self.opencode_go_reasoning && flat_model_name(model) == "mimo-v2.5-pro" {
            return Some(131_072);
        }
        self.default_max_tokens
    }

    pub fn fetch_models(
        &self,
        api_key: Option<&str>,
        base_url: Option<&str>,
        timeout: f64,
    ) -> Option<Vec<String>> {
        if self.actual_catalog {
            return fetch_actual_models(api_key, base_url, timeout, &self.base_url);
        }
        // PARITY: CustomProfile.fetch_models() refuses catalog discovery until
        // either the caller or profile supplies a user-configured base URL.
        if self.custom_provider && base_url.is_none_or(str::is_empty) && self.base_url.is_empty() {
            return None;
        }

        // PARITY: `if not self.supports_model_listing: return None`
        // (providers/base.py `fetch_models` @ 5d59366).
        if !self.supports_model_listing {
            return None;
        }

        if self.kimi_coding {
            // PARITY: KimiProfile trims the effective base URL before
            // confirming the Coding endpoint, adds /v1 only to the confirmed
            // /coding route, then delegates catalog I/O to the standard
            // ProviderProfile implementation.
            let effective_base = base_url
                .filter(|value| !value.is_empty())
                .unwrap_or(&self.base_url)
                .trim_end_matches('/')
                .to_owned();
            let confirmed_coding_endpoint = is_confirmed_kimi_coding_url(&effective_base);
            let fetch_base = if confirmed_coding_endpoint
                && Url::parse(&effective_base)
                    .ok()
                    .is_some_and(|url| url.path().trim_end_matches('/') == "/coding")
            {
                format!("{effective_base}/v1")
            } else {
                effective_base
            };
            let explicit_models_url = self.models_url.trim();
            let endpoint = if explicit_models_url.is_empty() {
                if fetch_base.is_empty() {
                    return None;
                }
                format!("{}/models", fetch_base.trim_end_matches('/'))
            } else {
                explicit_models_url.to_owned()
            };

            let models = match self.fetch_models_inner(
                api_key,
                &endpoint,
                timeout,
                ModelsFetchMode::Standard,
            ) {
                Ok(models) => Some(models),
                Err(error) => {
                    // PARITY: the provider's catalog probe is fail-open.
                    log::debug!("fetch_models({}): {}", self.name, error);
                    None
                }
            };
            if models.is_none() || confirmed_coding_endpoint {
                return models;
            }
            return models.map(|models| {
                models
                    .into_iter()
                    .filter(|model| !model.trim().eq_ignore_ascii_case("k3"))
                    .collect()
            });
        }

        if self.models_fetch_mode == ModelsFetchMode::Anthropic {
            // PARITY: AnthropicProfile.fetch_models() requires a non-empty
            // key, ignores caller base_url, and probes its fixed native URL.
            if api_key.is_none_or(str::is_empty) {
                return None;
            }
            let endpoint = if self.models_url.trim().is_empty() {
                "https://api.anthropic.com/v1/models"
            } else {
                // Test/integration seam: a profile clone may supply an
                // explicit endpoint without changing the production default.
                self.models_url.trim()
            };
            return match self.fetch_anthropic_models(
                api_key.filter(|value| !value.is_empty()),
                endpoint,
                timeout,
            ) {
                Ok(models) => Some(models),
                Err(error) => {
                    // PARITY: the native Anthropic probe is fail-open and
                    // records failures only at debug level.
                    log::debug!("fetch_models({}): {}", self.name, error);
                    None
                }
            };
        }

        // PARITY: endpoint resolution order (providers/base.py
        // `fetch_models` @ 5d59366 + tests/providers/
        // test_fetch_models_base_url.py):
        // 1. caller base differing from the profile default (a
        //    user-configured proxy) beats everything, including an
        //    explicit models_url;
        // 2. explicit models_url (a caller echo of the profile default
        //    means "not customised" and must not shadow it);
        // 3. profile base_url + "/models".
        let caller_base = base_url.unwrap_or("").trim();
        let profile_base = self.base_url.trim();
        let custom_base = !caller_base.is_empty()
            && caller_base.trim_end_matches('/') != profile_base.trim_end_matches('/');
        let explicit_models_url = self.models_url.trim();
        let endpoint = if custom_base {
            format!("{}/models", caller_base.trim_end_matches('/'))
        } else if !explicit_models_url.is_empty() {
            explicit_models_url.to_owned()
        } else {
            let effective_base = if caller_base.is_empty() {
                profile_base
            } else {
                caller_base
            };
            if effective_base.is_empty() {
                return None;
            }
            format!("{}/models", effective_base.trim_end_matches('/'))
        };

        match self.fetch_models_inner(api_key, &endpoint, timeout, ModelsFetchMode::Standard) {
            Ok(models) => Some(models),
            Err(error) => {
                // PARITY: the upstream catalog probe is deliberately
                // fail-open and records failures only at debug level.
                log::debug!("fetch_models({}): {}", self.name, error);
                None
            }
        }
    }

    // PARITY: cursor pagination (`_anthropic_models_url` /
    // `_anthropic_next_cursor` / `_ANTHROPIC_MODELS_MAX_PAGES` in
    // `hermes_cli/models.py` @ 5d59366). The endpoint is cursor-paginated
    // with a default page of 20, so every request asks `limit=1000` and
    // follows `last_id` via `after_id`; a repeated cursor terminates
    // (server loop guard); ids dedup first-seen-wins across pages.
    fn fetch_anthropic_models(
        &self,
        api_key: Option<&str>,
        endpoint: &str,
        timeout: f64,
    ) -> Result<Vec<String>, String> {
        const MAX_PAGES: usize = 20;
        let api_key = api_key
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Anthropic model discovery requires a non-empty API key".to_owned())?;
        // Seed URL carries limit=1000 (after_id appended per page).
        let mut url = Url::parse(endpoint).map_err(|error| error.to_string())?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", "1000");
        }
        let seed_url = url.clone();
        let mut models: Vec<String> = Vec::new();
        let mut seen_cursors: std::collections::HashSet<String> = std::collections::HashSet::new();
        for _ in 0..MAX_PAGES {
            let data =
                self.get_json_page(Some(api_key), &url, timeout, ModelsFetchMode::Anthropic)?;
            let items = match &data {
                Value::Object(object) => object
                    .get("data")
                    .and_then(|value| value.as_array())
                    .cloned()
                    .unwrap_or_default(),
                _ => {
                    return Err("model catalog response is not an object or array".into());
                }
            };
            for item in items {
                if let Value::Object(object) = item {
                    if let Some(id) = object.get("id").and_then(Value::as_str) {
                        if !models.iter().any(|seen| seen == id) {
                            models.push(id.to_owned());
                        }
                    }
                }
            }
            let Some(cursor) = anthropic_next_cursor(&data, &mut seen_cursors) else {
                break;
            };
            url = seed_url.clone();
            url.query_pairs_mut().append_pair("after_id", &cursor);
        }
        Ok(models)
    }

    /// Single GET with the redirect policy, returning the parsed JSON page.
    /// Extracted from `fetch_models_inner` so the Anthropic cursor loop
    /// shares the transport; behavior of the single-shot path is unchanged.
    fn get_json_page(
        &self,
        api_key: Option<&str>,
        url: &Url,
        timeout: f64,
        mode: ModelsFetchMode,
    ) -> Result<Value, String> {
        let timeout = if timeout.is_finite() && timeout >= 0.0 {
            Duration::from_secs_f64(timeout)
        } else {
            return Err("invalid timeout".into());
        };
        let mut current_url = url.clone();
        let original_origin = url_origin(&current_url);

        let mut headers = HeaderMap::new();
        match mode {
            ModelsFetchMode::Standard => {
                if let Some(api_key) = api_key {
                    let value = HeaderValue::from_str(&format!("Bearer {api_key}"))
                        .map_err(|error| error.to_string())?;
                    headers.insert(AUTHORIZATION, value);
                }
            }
            ModelsFetchMode::Anthropic => {
                let api_key = api_key.filter(|value| !value.is_empty()).ok_or_else(|| {
                    "Anthropic model discovery requires a non-empty API key".to_owned()
                })?;
                let value = HeaderValue::from_str(api_key).map_err(|error| error.to_string())?;
                headers.insert(HeaderName::from_static("x-api-key"), value);
                headers.insert(
                    HeaderName::from_static("anthropic-version"),
                    HeaderValue::from_static("2023-06-01"),
                );
            }
        }
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        if mode == ModelsFetchMode::Standard {
            let user_agent = profile_user_agent();
            headers.insert(
                USER_AGENT,
                HeaderValue::from_str(&user_agent).map_err(|error| error.to_string())?,
            );
            for (name, value) in &self.default_headers {
                let name =
                    HeaderName::from_bytes(name.as_bytes()).map_err(|error| error.to_string())?;
                let value = HeaderValue::from_str(value).map_err(|error| error.to_string())?;
                headers.insert(name, value);
            }
        }

        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|error| error.to_string())?;

        for _ in 0..=10 {
            let response = client
                .get(current_url.clone())
                .headers(headers.clone())
                .send()
                .map_err(|error| error.to_string())?;

            if matches!(
                response.status(),
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            ) {
                let location = response
                    .headers()
                    .get(LOCATION)
                    .ok_or_else(|| "redirect missing Location".to_owned())?
                    .to_str()
                    .map_err(|error| error.to_string())?;
                let next_url = current_url
                    .join(location)
                    .map_err(|error| error.to_string())?;
                if url_origin(&next_url) != original_origin {
                    headers = cross_origin_safe_headers(&headers);
                }
                current_url = next_url;
                continue;
            }

            let response = response
                .error_for_status()
                .map_err(|error| error.to_string())?;
            let body = response.bytes().map_err(|error| error.to_string())?;
            let body = String::from_utf8(body.to_vec()).map_err(|error| error.to_string())?;
            let data: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
            return Ok(data);
        }

        Err("too many redirects".into())
    }

    fn fetch_models_inner(
        &self,
        api_key: Option<&str>,
        endpoint: &str,
        timeout: f64,
        mode: ModelsFetchMode,
    ) -> Result<Vec<String>, String> {
        let url = Url::parse(endpoint).map_err(|error| error.to_string())?;
        let data = self.get_json_page(api_key, &url, timeout, mode)?;
        let items = match data {
            Value::Array(items) if mode == ModelsFetchMode::Standard => items,
            Value::Object(mut object) => object
                .remove("data")
                .and_then(|value| value.as_array().cloned())
                .unwrap_or_default(),
            _ => return Err("model catalog response is not an object or array".into()),
        };
        Ok(items
            .into_iter()
            .filter_map(|item| match item {
                Value::Object(object) => object
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                _ => None,
            })
            .collect())
    }
}

// PARITY: `_anthropic_next_cursor` (`hermes_cli/models.py` @ 5d59366) —
// `last_id` to continue from, or None when the page is final (`has_more`
// is not True), the id is missing/empty/non-string, or the server repeats
// a cursor (which would otherwise loop forever).
fn anthropic_next_cursor(
    page: &Value,
    seen_cursors: &mut std::collections::HashSet<String>,
) -> Option<String> {
    let object = page.as_object()?;
    if object.get("has_more").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let last_id = object.get("last_id").and_then(Value::as_str)?;
    if last_id.is_empty() || seen_cursors.contains(last_id) {
        return None;
    }
    seen_cursors.insert(last_id.to_owned());
    Some(last_id.to_owned())
}

fn fetch_actual_models(
    api_key: Option<&str>,
    base_url: Option<&str>,
    timeout: f64,
    profile_base_url: &str,
) -> Option<Vec<String>> {
    // PARITY: ActualProfile prefers a non-empty ACTUAL_BASE_URL environment
    // override, then the caller base URL, then its hosted profile default.
    let environment_base_url = std::env::var("ACTUAL_BASE_URL").unwrap_or_default();
    let raw_base_url = if !environment_base_url.trim().is_empty() {
        environment_base_url.trim().to_owned()
    } else {
        base_url
            .filter(|value| !value.is_empty())
            .unwrap_or(profile_base_url)
            .to_owned()
    };
    let normalized_base_url = normalize_actual_base_url(&raw_base_url);
    if normalized_base_url.is_empty() {
        return None;
    }

    let timeout = if timeout.is_finite() && timeout >= 0.0 {
        Duration::from_secs_f64(timeout)
    } else {
        return None;
    };
    let endpoint = format!("{}/models", normalized_base_url.trim_end_matches('/'));
    let client = Client::builder().timeout(timeout).build().ok()?;
    let mut request = client
        .get(endpoint)
        .header(ACCEPT, "application/json")
        .header(USER_AGENT, profile_user_agent());
    if let Some(api_key) = api_key.filter(|value| !value.is_empty()) {
        request = request.header(AUTHORIZATION, format!("Bearer {api_key}"));
    }

    let result = (|| {
        let response = request.send().map_err(|error| error.to_string())?;
        let response = response
            .error_for_status()
            .map_err(|error| error.to_string())?;
        let payload = response.bytes().map_err(|error| error.to_string())?;
        let data: Value = serde_json::from_slice(&payload).map_err(|error| error.to_string())?;
        let items = match data {
            Value::Array(items) => items,
            Value::Object(mut object) => match object.remove("data") {
                None => Vec::new(),
                Some(Value::Array(items)) => items,
                Some(Value::String(_) | Value::Object(_)) => Vec::new(),
                Some(_) => return Err("Actual model catalog data is not iterable".into()),
            },
            Value::String(_) => Vec::new(),
            _ => return Err("Actual model catalog response is not iterable".into()),
        };
        Ok::<Vec<String>, String>(
            items
                .into_iter()
                .filter_map(|item| match item {
                    Value::Object(object) => object
                        .get("id")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned),
                    _ => None,
                })
                .collect(),
        )
    })();

    match result {
        Ok(models) => Some(models),
        Err(error) => {
            log::debug!("fetch_models(actual): {error}");
            None
        }
    }
}

fn normalize_actual_base_url(base_url: &str) -> String {
    // PARITY: `_normalize_actual_base_url` adds `/v1` only for Actual's
    // hosted root and recognized local roots; all other paths are preserved.
    let url = base_url.trim().trim_end_matches('/').to_owned();
    if url.is_empty() {
        return "https://api.actual.inc/v1".into();
    }

    let Ok(parsed) = Url::parse(&url) else {
        return url;
    };
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_owned();
    let path = parsed.path().trim_end_matches('/');
    let is_root = path.is_empty() || path == "/";
    if (host == "api.actual.inc"
        || matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0"))
        && is_root
    {
        return format!("{url}/v1");
    }
    url
}

// PARITY: _DeepInfraProfile.default_vision_model() gates on
// DEEPINFRA_API_KEY, then delegates to the chat-tagged DeepInfra catalog.
// The catalog cache is process-global and keyed only by the effective base
// URL, matching hermes_cli.models; failures are cached briefly to avoid
// repeated blocking probes while offline.
fn deepinfra_default_vision_model() -> Option<String> {
    let api_key = std::env::var("DEEPINFRA_API_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty())?;
    let base_url = std::env::var("DEEPINFRA_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://api.deepinfra.com/v1/openai".into());
    let base_url = base_url.trim_end_matches('/').to_owned();
    let catalog = fetch_deepinfra_catalog(&base_url, &api_key)?;

    for item in catalog {
        let Some(model_id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(raw_metadata) = item.get("metadata") else {
            continue;
        };
        let Some(metadata) = raw_metadata.as_object() else {
            continue;
        };
        let Some(tags) = metadata.get("tags").and_then(Value::as_array) else {
            continue;
        };
        let tags: Vec<&str> = tags.iter().filter_map(Value::as_str).collect();
        let has_surface_tag = tags.iter().any(|tag| {
            matches!(
                *tag,
                "chat" | "embed" | "image-gen" | "tts" | "stt" | "video-gen"
            )
        });
        if has_surface_tag {
            if !tags.contains(&"chat") {
                continue;
            }
        } else if deepinfra_chat_id_is_excluded(model_id) {
            continue;
        }
        if tags.contains(&"vision") && !model_id.is_empty() {
            return Some(model_id.to_owned());
        }
    }
    None
}

type DeepInfraCatalogCache = HashMap<String, Vec<Value>>;
type DeepInfraNegativeCache = HashMap<String, Instant>;

static DEEPINFRA_CATALOG_CACHE: OnceLock<Mutex<DeepInfraCatalogCache>> = OnceLock::new();
static DEEPINFRA_NEGATIVE_CACHE: OnceLock<Mutex<DeepInfraNegativeCache>> = OnceLock::new();

fn fetch_deepinfra_catalog(base_url: &str, api_key: &str) -> Option<Vec<Value>> {
    let cache = DEEPINFRA_CATALOG_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(catalog) = cache.lock().ok()?.get(base_url).cloned() {
        return Some(catalog);
    }

    let negative_cache = DEEPINFRA_NEGATIVE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(last_failure) = negative_cache.lock().ok()?.get(base_url).copied() {
        if last_failure.elapsed() < Duration::from_secs(60) {
            return None;
        }
    }

    let endpoint = format!("{base_url}/models?filter=true&sort_by=hermes");
    let result = (|| {
        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client
            .get(endpoint)
            .header(USER_AGENT, profile_user_agent());
        if !api_key.is_empty() {
            request = request.header(AUTHORIZATION, format!("Bearer {api_key}"));
        }
        let response = request
            .send()
            .map_err(|error| error.to_string())?
            .error_for_status()
            .map_err(|error| error.to_string())?;
        let payload: Value =
            serde_json::from_slice(&response.bytes().map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        payload
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| "DeepInfra catalog response has no data list".to_owned())
    })();

    match result {
        Ok(catalog) => {
            if let Ok(mut cached) = cache.lock() {
                cached.insert(base_url.to_owned(), catalog.clone());
            }
            if let Ok(mut failures) = negative_cache.lock() {
                failures.remove(base_url);
            }
            Some(catalog)
        }
        Err(error) => {
            log::debug!("DeepInfra catalog fetch failed: {error}");
            if let Ok(mut failures) = negative_cache.lock() {
                failures.insert(base_url.to_owned(), Instant::now());
            }
            None
        }
    }
}

fn deepinfra_chat_id_is_excluded(model_id: &str) -> bool {
    let model_id = model_id.to_ascii_lowercase();
    [
        "embed",
        "rerank",
        "whisper",
        "stable-diffusion",
        "flux",
        "sdxl",
        "tts",
        "bark",
        "speech",
        "image-gen",
        "clip",
        "vit-",
        "dpt-",
    ]
    .iter()
    .any(|marker| model_id.contains(marker))
}

/// Return the user-agent used by model catalog probes.
pub fn profile_user_agent() -> String {
    // PARITY: `_profile_user_agent` lazily imports `hermes_cli.__version__`
    // and falls back to this stable string when that higher layer is absent.
    "hermes-cli".into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    scheme: String,
    hostname: String,
    port: Option<u16>,
}

fn url_origin(url: &Url) -> Origin {
    Origin {
        scheme: url.scheme().to_ascii_lowercase(),
        hostname: url
            .host_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .trim_end_matches('.')
            .to_owned(),
        port: url.port_or_known_default(),
    }
}

fn is_confirmed_kimi_coding_url(base_url: &str) -> bool {
    // PARITY: Kimi only treats the two HTTPS api.kimi.com Coding paths as
    // confirmed; malformed, credentialed, queried, or fragmented URLs remain
    // ordinary Moonshot-compatible endpoints and have k3 filtered.
    let Ok(parsed) = Url::parse(base_url) else {
        return false;
    };
    let authority = parsed
        .as_str()
        .split_once("://")
        .map(|(_, remainder)| {
            remainder
                .split('/')
                .next()
                .unwrap_or_default()
                .split('?')
                .next()
                .unwrap_or_default()
                .split('#')
                .next()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    if parsed.username() != "" || parsed.password().is_some() || authority.contains('@') {
        return false;
    }
    parsed.scheme().eq_ignore_ascii_case("https")
        && parsed
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("api.kimi.com"))
        && matches!(parsed.port(), None | Some(443))
        && matches!(
            parsed.path().trim_end_matches('/'),
            "/coding" | "/coding/v1"
        )
        && parsed.query().is_none()
        && parsed.fragment().is_none()
}

fn cross_origin_safe_headers(headers: &HeaderMap) -> HeaderMap {
    // PARITY: urllib_security.py's allowlist is intentionally narrow because
    // provider credentials can use arbitrary custom header names.
    let mut safe = HeaderMap::new();
    if let Some(value) = headers.get(ACCEPT) {
        safe.insert(ACCEPT, value.clone());
    }
    if let Some(value) = headers.get(USER_AGENT) {
        safe.insert(USER_AGENT, value.clone());
    }
    safe
}

fn nvidia_message_needs_strip(message: &Value) -> bool {
    // PARITY: `NvidiaProviderProfile._needs_strip` — a dict with
    // `role == "tool"` carrying `name` and/or `tool_name`.
    let Some(object) = message.as_object() else {
        return false;
    };
    object.get("role").and_then(Value::as_str) == Some("tool")
        && (object.contains_key("name") || object.contains_key("tool_name"))
}

fn prepare_nvidia_messages(messages: &[Value]) -> Vec<Value> {
    // PARITY: `NvidiaProviderProfile.prepare_messages` — only tool messages
    // that lose a field are rebuilt; the rest are cloned as-is (an owned Vec
    // requires owned elements, so unlike upstream there is no zero-copy fast
    // path — upstream returns the identical list object, `is`). Values and
    // input immutability are the asserted contract, not identity.
    if !messages.iter().any(nvidia_message_needs_strip) {
        return messages.to_vec();
    }
    messages
        .iter()
        .map(|message| {
            if !nvidia_message_needs_strip(message) {
                return message.clone();
            }
            let stripped: Map<String, Value> = message
                .as_object()
                .expect("strip-guarded message is an object")
                .iter()
                .filter(|(key, _)| *key != "name" && *key != "tool_name")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Value::Object(stripped)
        })
        .collect()
}

fn prepare_qwen_messages(messages: &[Value]) -> Vec<Value> {
    // PARITY: QwenProfile.prepare_messages() makes a top-level copy, converts
    // string/list content to text parts, clones mutable image_url payloads,
    // and annotates the last part of the first system message.
    let mut prepared = messages.to_vec();
    if prepared.is_empty() {
        return prepared;
    }

    let mut system_idx = None;
    for (idx, message) in messages.iter().enumerate() {
        let Some(message_object) = message.as_object() else {
            continue;
        };
        if system_idx.is_none()
            && message_object.get("role").and_then(Value::as_str) == Some("system")
        {
            system_idx = Some(idx);
        }

        match message_object.get("content") {
            Some(Value::String(text)) => {
                let mut message_copy = message_object.clone();
                message_copy.insert(
                    "content".into(),
                    serde_json::json!([{"type": "text", "text": text}]),
                );
                prepared[idx] = Value::Object(message_copy);
            }
            Some(Value::Array(parts)) => {
                let mut normalized_parts = Vec::new();
                let mut changed = false;
                for part in parts {
                    match part {
                        Value::String(text) => {
                            normalized_parts
                                .push(serde_json::json!({"type": "text", "text": text}));
                            changed = true;
                        }
                        Value::Object(part_object) => {
                            let (normalized_part, copied) = copy_qwen_part(part_object);
                            normalized_parts.push(normalized_part);
                            changed |= copied;
                        }
                        _ => changed = true,
                    }
                }
                if !normalized_parts.is_empty() && changed {
                    let mut message_copy = message_object.clone();
                    message_copy.insert("content".into(), Value::Array(normalized_parts));
                    prepared[idx] = Value::Object(message_copy);
                }
            }
            _ => {}
        }
    }

    // PARITY: The upstream hook annotates only the first system message and
    // only when its final content part is a mapping.
    let system_update = system_idx.and_then(|idx| {
        let message = prepared.get(idx)?.as_object()?;
        let content = message.get("content")?.as_array()?;
        let last_part = content.last()?.as_object()?;

        let mut last_part_copy = last_part.clone();
        last_part_copy.insert(
            "cache_control".into(),
            serde_json::json!({"type": "ephemeral"}),
        );
        let mut content_copy = content.clone();
        let last_index = content_copy.len() - 1;
        content_copy[last_index] = Value::Object(last_part_copy);
        let mut message_copy = message.clone();
        message_copy.insert("content".into(), Value::Array(content_copy));
        Some((idx, Value::Object(message_copy)))
    });
    if let Some((idx, message)) = system_update {
        prepared[idx] = message;
    }

    prepared
}

fn copy_qwen_part(part: &Map<String, Value>) -> (Value, bool) {
    if let Some(image_url) = part.get("image_url").and_then(Value::as_object) {
        let mut copied = part.clone();
        copied.insert("image_url".into(), Value::Object(image_url.clone()));
        return (Value::Object(copied), true);
    }
    (Value::Object(part.clone()), false)
}

fn build_qwen_extra_body() -> Map<String, Value> {
    // PARITY: QwenProfile.build_extra_body() always enables the Portal image
    // resolution request field.
    Map::from_iter([("vl_high_resolution_images".into(), Value::Bool(true))])
}

fn build_qwen_api_kwargs_extras(
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: QwenProfile.build_api_kwargs_extras() keeps session metadata at
    // the top-level API kwargs, and Python's empty-dict falsiness omits it.
    let mut top_level = Map::new();
    if let Some(metadata) = context
        .get("qwen_session_metadata")
        .and_then(Value::as_object)
        .filter(|metadata| !metadata.is_empty())
    {
        top_level.insert("metadata".into(), Value::Object(metadata.clone()));
    }
    (Map::new(), top_level)
}

fn build_zai_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: ZaiProfile gates the thinking body on GLM 4.5+ and separately
    // recognizes GLM-5.2 aliases for its native high/max effort knob.
    let model = context.get("model").and_then(Value::as_str);
    let supports_thinking = zai_model_supports_thinking(model);
    let is_glm_5_2 = is_glm_5_2(model);
    if !supports_thinking && !is_glm_5_2 {
        return (Map::new(), Map::new());
    }

    let mut extra_body = Map::new();
    let mut top_level = Map::new();
    if let Some(reasoning_config) = reasoning_config {
        let enabled = !reasoning_config
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled);
        extra_body.insert(
            "thinking".into(),
            Value::Object(Map::from_iter([(
                "type".into(),
                Value::String(if enabled { "enabled" } else { "disabled" }.into()),
            )])),
        );
    }

    if is_glm_5_2 {
        if let Some(effort) = glm_5_2_reasoning_effort(reasoning_config) {
            top_level.insert("reasoning_effort".into(), Value::String(effort));
        }
    }
    (extra_body, top_level)
}

fn zai_model_supports_thinking(model: Option<&str>) -> bool {
    // PARITY: This mirrors ^glm-(\d+)(?:\.(\d+))? and intentionally ignores
    // any suffix after the version prefix.
    let model = model.unwrap_or_default().trim().to_ascii_lowercase();
    let Some(version) = model.strip_prefix("glm-") else {
        return false;
    };
    let major_end = version
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(version.len());
    if major_end == 0 {
        return false;
    }
    let major = version[..major_end].parse::<u32>().unwrap_or(0);
    let remainder = &version[major_end..];
    let minor = if let Some(remainder) = remainder.strip_prefix('.') {
        let minor_end = remainder
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(remainder.len());
        if minor_end == 0 {
            0
        } else {
            remainder[..minor_end].parse::<u32>().unwrap_or(0)
        }
    } else {
        0
    };
    (major, minor) >= (4, 5)
}

fn is_glm_5_2(model: Option<&str>) -> bool {
    let model = model.unwrap_or_default().trim().to_ascii_lowercase();
    !model.is_empty()
        && ["glm-5.2", "glm-5-2", "glm-5p2"]
            .iter()
            .any(|token| model.contains(token))
}

fn glm_5_2_reasoning_effort(reasoning_config: Option<&Map<String, Value>>) -> Option<String> {
    let reasoning_config = reasoning_config?;
    if reasoning_config
        .get("enabled")
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled)
    {
        return None;
    }
    let effort = reasoning_config
        .get("effort")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if effort.is_empty() || effort == "none" {
        return None;
    }
    if matches!(effort.as_str(), "xhigh" | "max" | "ultra") {
        Some("max".into())
    } else {
        Some("high".into())
    }
}

fn build_kimi_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    _context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: Kimi's thinking toggle and reasoning_effort are mutually
    // exclusive; an unset or unrecognized effort delegates depth to Kimi.
    let Some(reasoning_config) = reasoning_config else {
        return (
            Map::from_iter([(
                "thinking".into(),
                Value::Object(Map::from_iter([(
                    "type".into(),
                    Value::String("enabled".into()),
                )])),
            )]),
            Map::new(),
        );
    };

    if reasoning_config
        .get("enabled")
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled)
    {
        return (
            Map::from_iter([(
                "thinking".into(),
                Value::Object(Map::from_iter([(
                    "type".into(),
                    Value::String("disabled".into()),
                )])),
            )]),
            Map::new(),
        );
    }

    let effort = reasoning_config
        .get("effort")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if matches!(effort.as_str(), "low" | "medium" | "high") {
        return (
            Map::new(),
            Map::from_iter([("reasoning_effort".into(), Value::String(effort))]),
        );
    }

    (
        Map::from_iter([(
            "thinking".into(),
            Value::Object(Map::from_iter([(
                "type".into(),
                Value::String("enabled".into()),
            )])),
        )]),
        Map::new(),
    )
}

fn build_upstage_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: UpstageProfile denies only the known non-reasoning Solar
    // families; unknown and future model names remain reasoning-capable.
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if upstage_non_reasoning_model(&model) {
        return (Map::new(), Map::new());
    }

    // PARITY: An unset/empty config defaults Solar reasoning on at medium,
    // matching the source's `_DEFAULT_REASONING_EFFORT`.
    let Some(reasoning_config) = reasoning_config else {
        return top_level_reasoning_effort("medium");
    };
    if reasoning_config.is_empty() {
        return top_level_reasoning_effort("medium");
    }

    // The source checks identity against False, not general falsiness.
    if reasoning_config
        .get("enabled")
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled)
    {
        return (Map::new(), Map::new());
    }

    let effort = reasoning_config
        .get("effort")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if effort.is_empty() {
        return top_level_reasoning_effort("medium");
    }

    let mapped = match effort.as_str() {
        "minimal" => None,
        "low" => Some("low"),
        "medium" => Some("medium"),
        "high" => Some("high"),
        _ => Some("high"),
    };
    mapped.map_or_else(|| (Map::new(), Map::new()), top_level_reasoning_effort)
}

fn build_dashscope_preserve_thinking(
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY @ a6d60ed: DashScope drops replayed prior-turn reasoning_content
    // unless the request asks it to preserve it. GLM-5 instead needs
    // `clear_thinking: false`; all other models get no extra field.
    const PRESERVE_MODELS: [&str; 5] = ["qwen3.6", "qwen3.7", "qwen3.8", "kimi-k2.6", "kimi-k2.7"];
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if PRESERVE_MODELS.iter().any(|token| model.contains(token)) {
        return (
            Map::from_iter([("preserve_thinking".into(), Value::Bool(true))]),
            Map::new(),
        );
    }
    if model.starts_with("glm-5") {
        return (
            Map::from_iter([("clear_thinking".into(), Value::Bool(false))]),
            Map::new(),
        );
    }
    (Map::new(), Map::new())
}

fn upstage_non_reasoning_model(model: &str) -> bool {
    // PARITY @ a6d60ed: `/solar-mini(?:[-:.@]|$)|syn-pro/`. Dated ids such
    // as `solar-mini-250422` are denied; later generations such as
    // `solar-mini4` still reason.
    if model.contains("syn-pro") {
        return true;
    }
    let Some(index) = model.find("solar-mini") else {
        return false;
    };
    let rest = &model[index + "solar-mini".len()..];
    rest.is_empty()
        || rest
            .chars()
            .next()
            .is_some_and(|character| matches!(character, '-' | ':' | '.' | '@'))
}

fn top_level_reasoning_effort(effort: &str) -> (Map<String, Value>, Map<String, Value>) {
    (
        Map::new(),
        Map::from_iter([("reasoning_effort".into(), Value::String(effort.into()))]),
    )
}

fn build_gemini_extra_body(
    profile: &ProviderProfile,
    context: &Map<String, Value>,
) -> Map<String, Value> {
    // PARITY: GeminiProfile.build_extra_body() delegates to the transport's
    // `_build_gemini_thinking_config` helper and returns no body when the
    // resolved model is not a Gemini thinking model.
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reasoning_config = context.get("reasoning_config").and_then(Value::as_object);
    let raw_thinking_config = build_gemini_thinking_config(model, reasoning_config);
    let Some(raw_thinking_config) = raw_thinking_config else {
        return Map::new();
    };

    let base_url = context
        .get("base_url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(&profile.base_url);
    if profile.name == "gemini" && is_gemini_openai_compat_base_url(base_url) {
        let Some(thinking_config) = snake_case_gemini_thinking_config(&raw_thinking_config) else {
            return Map::new();
        };
        return nested_gemini_extra_body(thinking_config);
    }

    Map::from_iter([("thinking_config".into(), Value::Object(raw_thinking_config))])
}

fn build_vertex_extra_body(context: &Map<String, Value>) -> Map<String, Value> {
    // PARITY: VertexProfile uses the same Gemini helper but always routes the
    // result through `_snake_case_gemini_thinking_config` for its OpenAI API.
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reasoning_config = context.get("reasoning_config").and_then(Value::as_object);
    let Some(raw_thinking_config) = build_gemini_thinking_config(model, reasoning_config) else {
        return Map::new();
    };
    let Some(thinking_config) = snake_case_gemini_thinking_config(&raw_thinking_config) else {
        return Map::new();
    };
    nested_gemini_extra_body(thinking_config)
}

fn nested_gemini_extra_body(thinking_config: Map<String, Value>) -> Map<String, Value> {
    let mut google = Map::new();
    google.insert("thinking_config".into(), Value::Object(thinking_config));
    let mut compatibility = Map::new();
    compatibility.insert("google".into(), Value::Object(google));
    let mut body = Map::new();
    body.insert("extra_body".into(), Value::Object(compatibility));
    body
}

fn build_gemini_thinking_config(
    model: &str,
    reasoning_config: Option<&Map<String, Value>>,
) -> Option<Map<String, Value>> {
    let reasoning_config = reasoning_config?;
    let mut normalized_model = model.trim().to_ascii_lowercase();
    if let Some(stripped) = normalized_model.strip_prefix("google/") {
        normalized_model = stripped.to_owned();
    }
    if !normalized_model.starts_with("gemini") {
        return None;
    }

    if reasoning_config
        .get("enabled")
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled)
    {
        return Some(Map::from_iter([(
            "includeThoughts".into(),
            Value::Bool(false),
        )]));
    }

    let effort = reasoning_config
        .get("effort")
        .and_then(Value::as_str)
        .unwrap_or("medium")
        .trim()
        .to_ascii_lowercase();
    if effort == "none" {
        return Some(Map::from_iter([(
            "includeThoughts".into(),
            Value::Bool(false),
        )]));
    }

    let mut thinking_config = Map::from_iter([("includeThoughts".into(), Value::Bool(true))]);
    if normalized_model.starts_with("gemini-2.5-") {
        return Some(thinking_config);
    }

    let effort = match effort.as_str() {
        "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra" => effort,
        _ => "medium".into(),
    };
    if normalized_model.starts_with("gemini-3") {
        if normalized_model.contains("flash") {
            let level = if matches!(effort.as_str(), "minimal" | "low") {
                "low"
            } else if matches!(effort.as_str(), "high" | "xhigh" | "max" | "ultra") {
                "high"
            } else {
                "medium"
            };
            thinking_config.insert("thinkingLevel".into(), Value::String(level.into()));
        } else if normalized_model.contains("pro") {
            let level = if matches!(effort.as_str(), "high" | "xhigh" | "max" | "ultra") {
                "high"
            } else {
                "low"
            };
            thinking_config.insert("thinkingLevel".into(), Value::String(level.into()));
        }
    }
    Some(thinking_config)
}

fn snake_case_gemini_thinking_config(config: &Map<String, Value>) -> Option<Map<String, Value>> {
    if config.is_empty() {
        return None;
    }
    let mut translated = Map::new();
    if let Some(Value::Bool(include_thoughts)) = config.get("includeThoughts") {
        translated.insert("include_thoughts".into(), Value::Bool(*include_thoughts));
    }
    if let Some(Value::String(thinking_level)) = config.get("thinkingLevel") {
        let thinking_level = thinking_level.trim();
        if !thinking_level.is_empty() {
            translated.insert(
                "thinking_level".into(),
                Value::String(thinking_level.to_ascii_lowercase()),
            );
        }
    }
    if let Some(value) = config.get("thinkingBudget") {
        let budget = value
            .as_i64()
            .or_else(|| value.as_u64().and_then(|value| i64::try_from(value).ok()))
            .or_else(|| value.as_f64().map(|value| value as i64));
        if let Some(budget) = budget {
            translated.insert("thinking_budget".into(), Value::Number(budget.into()));
        }
    }
    (!translated.is_empty()).then_some(translated)
}

fn is_gemini_openai_compat_base_url(base_url: &str) -> bool {
    let normalized = base_url.trim().trim_end_matches('/').to_ascii_lowercase();
    !normalized.is_empty()
        && normalized.contains("generativelanguage.googleapis.com")
        && normalized.ends_with("/openai")
}

fn flat_model_name(model: Option<&str>) -> String {
    model
        .unwrap_or_default()
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

fn build_opencode_go_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: OpenCode Go profile lines 18–125 normalizes model IDs, then
    // applies model-specific GLM/Kimi/DeepSeek reasoning controls.
    let model = flat_model_name(context.get("model").and_then(Value::as_str));

    if model.contains("glm-5.2") || model.contains("glm-5-2") || model.contains("glm-5p2") {
        // PARITY: OpenCode Go profile lines 64–77 leaves disabled, none,
        // unset, and missing configs empty; enabled values map to high/max.
        let Some(config) = reasoning_config else {
            return (Map::new(), Map::new());
        };
        if config
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled)
        {
            return (Map::new(), Map::new());
        }
        let Some(effort) = config
            .get("effort")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|effort| !effort.is_empty())
            .map(str::to_ascii_lowercase)
        else {
            return (Map::new(), Map::new());
        };
        if effort == "none" {
            return (Map::new(), Map::new());
        }
        let effort = if matches!(effort.as_str(), "xhigh" | "max" | "ultra") {
            "max"
        } else {
            "high"
        };
        return (
            Map::new(),
            Map::from_iter([("reasoning_effort".into(), Value::String(effort.into()))]),
        );
    }

    if model.starts_with("kimi-k2") {
        // PARITY: OpenCode Go profile lines 79–102 emits Kimi's disabled
        // thinking toggle, or one of its mutually exclusive effort shapes.
        let Some(config) = reasoning_config else {
            return (Map::new(), Map::new());
        };
        if config
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled)
        {
            return (
                Map::from_iter([(
                    "thinking".into(),
                    Value::Object(Map::from_iter([(
                        "type".into(),
                        Value::String("disabled".into()),
                    )])),
                )]),
                Map::new(),
            );
        }
        let effort = config
            .get("effort")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|effort| !effort.is_empty())
            .map(str::to_ascii_lowercase);
        let effort = match effort.as_deref() {
            Some("xhigh" | "max" | "ultra") => Some("high"),
            Some("low" | "medium" | "high") => effort.as_deref(),
            _ => None,
        };
        if let Some(effort) = effort {
            return (
                Map::new(),
                Map::from_iter([("reasoning_effort".into(), Value::String(effort.into()))]),
            );
        }
        return (
            Map::from_iter([(
                "thinking".into(),
                Value::Object(Map::from_iter([(
                    "type".into(),
                    Value::String("enabled".into()),
                )])),
            )]),
            Map::new(),
        );
    }

    if !((model.starts_with("deepseek-v") && !model.starts_with("deepseek-v3"))
        || model == "deepseek-reasoner")
    {
        return (Map::new(), Map::new());
    }

    // PARITY: OpenCode Go profile lines 104–125 uses DeepSeek's same
    // mutually exclusive thinking/reasoning_effort shape, with xhigh/max/
    // ultra normalized to max.
    let enabled = !reasoning_config
        .and_then(|config| config.get("enabled"))
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled);
    if !enabled {
        return (
            Map::from_iter([(
                "thinking".into(),
                Value::Object(Map::from_iter([(
                    "type".into(),
                    Value::String("disabled".into()),
                )])),
            )]),
            Map::new(),
        );
    }
    let effort = reasoning_config
        .and_then(|config| config.get("effort"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_ascii_lowercase);
    let effort = match effort.as_deref() {
        Some("xhigh" | "max" | "ultra") => Some("max"),
        Some("low" | "medium" | "high") => effort.as_deref(),
        _ => None,
    };
    if let Some(effort) = effort {
        return (
            Map::new(),
            Map::from_iter([("reasoning_effort".into(), Value::String(effort.into()))]),
        );
    }
    (
        Map::from_iter([(
            "thinking".into(),
            Value::Object(Map::from_iter([(
                "type".into(),
                Value::String("enabled".into()),
            )])),
        )]),
        Map::new(),
    )
}

fn build_deepseek_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY @ a6d60ed: DeepSeek V4+ names and the version-less
    // `deepseek-flash` canonical carry the thinking-mode contract; V3 and
    // unknown models' wire format stays untouched.
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let versioned_v4_plus =
        model.starts_with("deepseek-v") && !model.starts_with("deepseek-v3");
    if !versioned_v4_plus && model != "deepseek-flash" {
        return (Map::new(), Map::new());
    }

    let requested_effort = reasoning_config
        .and_then(|config| config.get("effort"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_ascii_lowercase);

    // PARITY: `{effort: none|false|disabled}` is an explicit disable even
    // when `enabled` is missing or still true.
    if requested_effort
        .as_deref()
        .is_some_and(|effort| matches!(effort, "none" | "false" | "disabled"))
    {
        return (
            Map::from_iter([(
                "thinking".into(),
                Value::Object(Map::from_iter([(
                    "type".into(),
                    Value::String("disabled".into()),
                )])),
            )]),
            Map::new(),
        );
    }

    let enabled = !reasoning_config
        .and_then(|config| config.get("enabled"))
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled);
    let mut thinking = Map::new();
    thinking.insert(
        "type".into(),
        Value::String(if enabled { "enabled" } else { "disabled" }.into()),
    );
    let mut extra_body = Map::new();
    extra_body.insert("thinking".into(), Value::Object(thinking));
    if !enabled {
        return (extra_body, Map::new());
    }

    let Some(effort) = requested_effort else {
        return (extra_body, Map::new());
    };
    let effort = match effort.as_str() {
        "xhigh" | "max" | "ultra" => "max",
        "low" | "medium" | "high" => effort.as_str(),
        _ => return (extra_body, Map::new()),
    };
    let mut top_level = Map::new();
    top_level.insert("reasoning_effort".into(), Value::String(effort.into()));
    (extra_body, top_level)
}

fn build_ollama_cloud_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: OllamaCloudProfile gates the top-level reasoning_effort field
    // on the transport's native /api/show thinking capability.
    let supports_reasoning = context
        .get("supports_reasoning")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !supports_reasoning {
        return (Map::new(), Map::new());
    }

    let Some(reasoning_config) = reasoning_config else {
        return (Map::new(), Map::new());
    };
    let enabled = !reasoning_config
        .get("enabled")
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled);
    if !enabled {
        return (
            Map::new(),
            Map::from_iter([("reasoning_effort".into(), Value::String("none".into()))]),
        );
    }

    let Some(effort) = reasoning_config
        .get("effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_ascii_lowercase)
    else {
        return (Map::new(), Map::new());
    };
    // PARITY: shared `clamp_effort(effort, OLLAMA_CLOUD_EFFORTS,
    // OLLAMA_CLOUD_OVERRIDES)` @ 5d59366 — "minimal" 400s so it clamps to
    // the nearest weaker level ("low"); bespoke levels omit.
    let effort = match effort.as_str() {
        "none" => "none",
        "xhigh" | "max" | "ultra" => "max",
        "low" | "medium" | "high" => effort.as_str(),
        "minimal" => "low",
        _ => return (Map::new(), Map::new()),
    };
    (
        Map::new(),
        Map::from_iter([("reasoning_effort".into(), Value::String(effort.into()))]),
    )
}

/// Relay effort vocabulary (`ACTUAL_RELAY_EFFORTS` in
/// `agent/reasoning_effort.py` @ 5d59366): the relay accepts `none` as a
/// real level (thinking off AND echoed effort).
const ACTUAL_RELAY_EFFORTS: [&str; 5] = ["none", "low", "medium", "high", "max"];

fn build_actual_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: `thinking_toggle_extras(reasoning_config, ACTUAL_RELAY_EFFORTS,
    // always_emit_toggle=True)` (`agent/reasoning_effort.py` @ 5d59366).
    // Disabled → toggle off, no effort. "none" effort → dual emit (toggle
    // off AND echoed effort — the relay treats `none` as a real level).
    // Landed effort → toggle on (always) + effort. Bespoke → toggle on
    // only (Moonshot 400s when both toggle and effort are sent... here the
    // toggle is always emitted per the Actual profile's always_emit flag).
    let disabled = reasoning_config
        .and_then(|config| config.get("enabled"))
        .and_then(Value::as_bool)
        .is_some_and(|enabled| !enabled);
    let toggle = |kind: &str| {
        Map::from_iter([(
            "thinking".into(),
            Value::Object(Map::from_iter([(
                "type".into(),
                Value::String(kind.into()),
            )])),
        )])
    };
    if disabled {
        return (toggle("disabled"), Map::new());
    }
    let effort = reasoning_config
        .and_then(|config| config.get("effort"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_ascii_lowercase);
    // `requested_effort` + `clamp_effort` over the relay vocabulary:
    // verbatim if supported, else nearest weaker (never escalate; "none"
    // never a degradation target); bespoke names omit.
    const LADDER: [&str; 8] = [
        "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
    ];
    let clamped: Option<&str> = match effort.as_deref() {
        None => None,
        Some("none") => Some("none"),
        Some(requested) => {
            if ACTUAL_RELAY_EFFORTS.contains(&requested) {
                Some(requested)
            } else if let Some(idx) = LADDER.iter().position(|level| *level == requested) {
                // Nearest weaker supported level (excluding "none"); floor
                // when nothing weaker exists.
                LADDER[..idx]
                    .iter()
                    .rev()
                    .find(|level| **level != "none" && ACTUAL_RELAY_EFFORTS.contains(level))
                    .copied()
                    .or_else(|| {
                        ACTUAL_RELAY_EFFORTS
                            .iter()
                            .filter(|level| **level != "none")
                            .min_by_key(|level| {
                                LADDER
                                    .iter()
                                    .position(|l| l == *level)
                                    .unwrap_or(usize::MAX)
                            })
                            .copied()
                    })
            } else {
                None
            }
        }
    };
    match clamped {
        Some("none") => (
            toggle("disabled"),
            Map::from_iter([("reasoning_effort".into(), Value::String("none".into()))]),
        ),
        Some(level) => (
            toggle("enabled"),
            Map::from_iter([("reasoning_effort".into(), Value::String(level.into()))]),
        ),
        None => (toggle("enabled"), Map::new()),
    }
}

fn build_minimax_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: MiniMaxProfile accepts only MiniMax-M3 (or its provider slug)
    // on the exact global `api.minimax.io/v1` OpenAI-compatible route.
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let base_url = context
        .get("base_url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_minimax_global_openai_base_url(base_url)
        || !matches!(model.as_str(), "minimax-m3" | "minimax/minimax-m3")
    {
        return (Map::new(), Map::new());
    }

    let mut extra_body = Map::from_iter([("reasoning_split".into(), Value::Bool(true))]);
    if let Some(reasoning_config) = reasoning_config {
        let disabled = reasoning_config
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled);
        let thinking_type = if disabled { "disabled" } else { "adaptive" };
        extra_body.insert(
            "thinking".into(),
            Value::Object(Map::from_iter([(
                "type".into(),
                Value::String(thinking_type.into()),
            )])),
        );
    }
    (extra_body, Map::new())
}

fn is_minimax_global_openai_base_url(base_url: &str) -> bool {
    let Ok(parsed) = Url::parse(base_url.trim()) else {
        return false;
    };
    let Some(hostname) = parsed.host_str() else {
        return false;
    };
    if !hostname.eq_ignore_ascii_case("api.minimax.io") {
        return false;
    }
    parsed
        .path()
        .trim_end_matches('/')
        .eq_ignore_ascii_case("/v1")
}

fn build_custom_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY @ a6d60ed: CustomProfile maps the keyword-only `ollama_num_ctx`
    // and reasoning configuration into independent wire fields.
    let mut extra_body = Map::new();
    let mut top_level = Map::new();

    if let Some(num_ctx) = context.get("ollama_num_ctx") {
        let is_zero = num_ctx.as_i64() == Some(0)
            || num_ctx.as_u64() == Some(0)
            || num_ctx.as_f64() == Some(0.0);
        if num_ctx.is_number() && !is_zero {
            let mut options = Map::new();
            options.insert("num_ctx".into(), num_ctx.clone());
            extra_body.insert("options".into(), Value::Object(options));
        }
    }

    let base_url = context
        .get("base_url")
        .and_then(Value::as_str)
        .unwrap_or_default();

    // Python's `if reasoning_config` intentionally skips an empty dict.
    if let Some(reasoning_config) = reasoning_config.filter(|config| !config.is_empty()) {
        let effort = reasoning_config
            .get("effort")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let enabled = reasoning_config
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if effort == "none" || !enabled {
            top_level.insert("reasoning_effort".into(), Value::String("none".into()));
            // Ollama's /v1 ignores extra_body.think; strict OpenAI-compatible
            // hosts 422 on it, so only explicit Ollama endpoints get it.
            if custom_ollama_endpoint(base_url) {
                extra_body.insert("think".into(), Value::Bool(false));
            }
        } else if !effort.is_empty() && base_url_host_matches(base_url, "api.groq.com") {
            // Groq accepts only none/default on its OpenAI-compatible wire.
            top_level.insert("reasoning_effort".into(), Value::String("default".into()));
        } else if !effort.is_empty() {
            top_level.insert(
                "reasoning_effort".into(),
                Value::String(clamp_custom_effort(&effort)),
            );
        }
    }

    (extra_body, top_level)
}

fn custom_ollama_endpoint(base_url: &str) -> bool {
    // PARITY: only explicit Ollama signatures count — port 11434 or an
    // `ollama` host label. Arbitrary localhost may be llama.cpp or vLLM.
    let raw = base_url.trim();
    if raw.is_empty() {
        return false;
    }
    let candidate = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let Ok(parsed) = Url::parse(&candidate) else {
        return false;
    };
    if parsed.port() == Some(11434) {
        return true;
    }
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_owned();
    host == "ollama.com"
        || host.ends_with(".ollama.com")
        || host.split('.').any(|label| label == "ollama")
}

fn base_url_host_matches(base_url: &str, domain: &str) -> bool {
    // PARITY: exact host or subdomain; never a substring of the raw URL.
    let raw = base_url.trim();
    if raw.is_empty() {
        return false;
    }
    let candidate = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let Ok(parsed) = Url::parse(&candidate) else {
        return false;
    };
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_owned();
    let domain = domain.trim().to_ascii_lowercase();
    let domain = domain.trim_end_matches('.');
    !host.is_empty()
        && !domain.is_empty()
        && (host == domain || host.ends_with(&format!(".{domain}")))
}

fn clamp_custom_effort(effort: &str) -> String {
    // PARITY: clamp_effort(effort, OPENAI_COMPAT_WIRE_EFFORTS) — pass a
    // supported or bespoke level through; otherwise return the nearest weaker
    // supported level, or the floor, never escalating cost.
    const LADDER: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    if OPENAI_COMPAT_WIRE_EFFORTS.contains(&effort) {
        return effort.to_owned();
    }
    let Some(index) = LADDER.iter().position(|level| *level == effort) else {
        return effort.to_owned();
    };
    for candidate in LADDER[..index].iter().rev() {
        if OPENAI_COMPAT_WIRE_EFFORTS.contains(candidate) && *candidate != "none" {
            return (*candidate).to_owned();
        }
    }
    "minimal".to_owned()
}

fn build_nous_extra_body(
    session_id: Option<&str>,
    context: &Map<String, Value>,
) -> Map<String, Value> {
    // PARITY: NousProfile delegates product/client/conversation tags to
    // `agent.portal_tags.nous_portal_tags()`. The CLI version provider is a
    // future higher-layer seam; b9aa928's pinned hermes_cli version is used
    // until that seam is available.
    let mut tags = vec![
        Value::String("product=hermes-agent".into()),
        Value::String("client=hermes-client-v0.21.3".into()),
    ];
    let effective_session = context
        .get("conversation_context")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| session_id.filter(|value| !value.is_empty()));
    if let Some(session_id) = effective_session {
        tags.push(Value::String(format!("conversation={session_id}")));
    }

    let mut body = Map::new();
    body.insert("tags".into(), Value::Array(tags));

    let sticky_key = nous_cache_scope_from_session_id(effective_session);
    if !sticky_key.is_empty() {
        body.insert("session_id".into(), Value::String(sticky_key));
    }

    if let Some(provider_preferences) = context.get("provider_preferences") {
        if json_truthy(provider_preferences) {
            body.insert("provider".into(), provider_preferences.clone());
        }
    }
    body
}

fn build_nous_api_kwargs_extras(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: NousProfile emits the standard reasoning body only when the
    // transport says the model supports reasoning, and intentionally omits
    // it for an explicit `enabled=False` configuration.
    let supports_reasoning = context
        .get("supports_reasoning")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !supports_reasoning {
        return (Map::new(), Map::new());
    }

    let mut extra_body = Map::new();
    if let Some(reasoning_config) = reasoning_config {
        if reasoning_config
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled)
        {
            return (extra_body, Map::new());
        }
        extra_body.insert("reasoning".into(), Value::Object(reasoning_config.clone()));
    } else {
        extra_body.insert(
            "reasoning".into(),
            serde_json::json!({"enabled": true, "effort": "medium"}),
        );
    }
    (extra_body, Map::new())
}

fn nous_cache_scope_from_session_id(session_id: Option<&str>) -> String {
    // PARITY: `_cache_scope_from_session_id` strips only the timestamp from
    // cron_<job>_<YYYYMMDD>_<HHMMSS>; all other session IDs are unchanged.
    let session_id = session_id.unwrap_or_default();
    let Some((before_time, time)) = session_id.rsplit_once('_') else {
        return session_id.into();
    };
    let Some((prefix, date)) = before_time.rsplit_once('_') else {
        return session_id.into();
    };
    if prefix.starts_with("cron_")
        && prefix.len() > "cron_".len()
        && date.len() == 8
        && time.len() == 6
        && date.bytes().all(|byte| byte.is_ascii_digit())
        && time.bytes().all(|byte| byte.is_ascii_digit())
    {
        prefix.into()
    } else {
        session_id.into()
    }
}

fn json_truthy(value: &Value) -> bool {
    // Python's `if provider_preferences` treats empty containers and zero as
    // false; preserve that behavior for the JSON context adapter.
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

fn build_copilot_reasoning(
    reasoning_config: Option<&Map<String, Value>>,
    context: &Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    // PARITY: CopilotProfile delegates to
    // `hermes_cli.models.github_model_reasoning_efforts(model)`. The Rust
    // CLI/model crate is not present yet, so the supported effort list is an
    // explicit injected context seam for the same fail-open decision.
    let supports_reasoning = context
        .get("supports_reasoning")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let model = context
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !supports_reasoning || model.is_empty() {
        return (Map::new(), Map::new());
    }

    let supported_efforts: Vec<&str> = context
        .get("supported_efforts")
        .and_then(Value::as_array)
        .map(|efforts| efforts.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if supported_efforts.is_empty() {
        return (Map::new(), Map::new());
    }

    let has_reasoning_config = reasoning_config.is_some_and(|config| !config.is_empty());
    if !has_reasoning_config {
        let mut reasoning = Map::new();
        reasoning.insert("effort".into(), Value::String("medium".into()));
        let mut extra_body = Map::new();
        extra_body.insert("reasoning".into(), Value::Object(reasoning));
        return (extra_body, Map::new());
    }

    let mut effort = reasoning_config
        .and_then(|config| config.get("effort"))
        .and_then(Value::as_str)
        .unwrap_or("medium")
        .to_owned();
    if !supported_efforts.contains(&effort.as_str()) {
        if effort == "xhigh" && supported_efforts.contains(&"high") {
            effort = "high".into();
        } else if effort == "minimal" && supported_efforts.contains(&"low") {
            effort = "low".into();
        } else if supported_efforts.contains(&"medium") {
            effort = "medium".into();
        } else {
            effort = supported_efforts[0].into();
        }
    }
    if !supported_efforts.contains(&effort.as_str()) {
        return (Map::new(), Map::new());
    }

    let mut reasoning = Map::new();
    reasoning.insert("effort".into(), Value::String(effort));
    let mut extra_body = Map::new();
    extra_body.insert("reasoning".into(), Value::Object(reasoning));
    (extra_body, Map::new())
}
