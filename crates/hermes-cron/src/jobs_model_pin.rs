//! The main agent's current `(provider, model)`, which `pinned=True` locks onto
//! a cron job.
//!
//! PARITY: `cron/jobs_model_pin.py` @ a6d60ed and
//! `tests/cron/test_cron_provider_pin.py` (pinned-lock and custom-route cases).
//!
//! The lock is a plain per-job pin: the scheduler needs no second precedence
//! axis. With no configured model the job stays unpinned. A config backend
//! failure refuses the create/update rather than silently dropping the lock
//! the caller asked for.
//!
//! Divergence: the Rust crate owns neither Hermes' config backend nor the
//! runtime provider resolver (other lanes do). [`ModelPinSources`] injects the
//! config value, runtime resolution, named-custom lookup, and canonical
//! identity recovery; this module owns the extraction, normalization, and
//! custom-route replay decisions.

use std::sync::Arc;

use serde_json::Value;

/// `resolve_runtime_provider(requested=None)`, or `None` when it raises.
pub type RuntimeResolver = Arc<dyn Fn() -> Option<RuntimeInfo> + Send + Sync>;
/// `_get_named_custom_provider(requested) is not None`.
pub type NamedCustomLookup = Arc<dyn Fn(&str) -> bool + Send + Sync>;
/// `canonical_custom_identity(base_url, config_provider, requested)`.
pub type CustomIdentity = Arc<dyn Fn(&RuntimeInfo) -> Option<String> + Send + Sync>;

/// The fields of the runtime resolution the pin reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeInfo {
    pub provider: Option<String>,
    pub requested_provider: Option<String>,
    pub base_url: Option<String>,
}

impl RuntimeInfo {
    pub fn new(provider: &str) -> Self {
        Self {
            provider: Some(provider.to_owned()),
            ..Default::default()
        }
    }
}

/// Injected sources for one pin resolution.
#[derive(Clone)]
pub struct ModelPinSources {
    /// Effective config, or the backend's error code.
    pub config: Result<Value, String>,
    pub resolve_runtime: RuntimeResolver,
    pub named_custom_exists: NamedCustomLookup,
    pub canonical_identity: CustomIdentity,
}

impl Default for ModelPinSources {
    fn default() -> Self {
        Self {
            config: Ok(Value::Null),
            resolve_runtime: Arc::new(|| None),
            named_custom_exists: Arc::new(|_| false),
            canonical_identity: Arc::new(|_| None),
        }
    }
}

/// `_main_model_pin`: `(provider, model)` the main agent runs on right now.
///
/// A backend error becomes `cannot pin the job to the main model: <code>`;
/// everything in the runtime-resolution arm is fail-open, as upstream's
/// `contextlib.suppress(Exception)`.
pub fn main_model_pin(
    sources: &ModelPinSources,
) -> Result<(Option<String>, Option<String>), String> {
    let cfg = match &sources.config {
        Ok(value) => value,
        Err(code) => return Err(format!("cannot pin the job to the main model: {code}")),
    };
    let model = config_model(cfg);
    if model.is_none() {
        return Ok((None, None));
    }

    let mut provider: Option<String> = None;
    if let Some(runtime) = (sources.resolve_runtime.as_ref())() {
        provider = normalize_text(runtime.provider.as_deref());
        if provider
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case("custom"))
        {
            let requested = normalize_text(runtime.requested_provider.as_deref());
            let lower = requested.as_deref().map(str::to_ascii_lowercase);
            let unclaimed = lower
                .as_deref()
                .is_some_and(|name| name != "custom" && name != "auto")
                && !requested
                    .as_deref()
                    .is_some_and(|name| (sources.named_custom_exists.as_ref())(name));
            if unclaimed {
                // A route no configured entry names (a detected llama-server,
                // an ollama/vllm alias) replays the same name; bare custom would
                // fall through the ladder to OpenRouter.
                provider = requested;
            } else {
                provider = (sources.canonical_identity.as_ref())(&runtime).or(provider);
            }
        }
    }
    Ok((provider.map(|name| name.to_ascii_lowercase()), model))
}

fn config_model(cfg: &Value) -> Option<String> {
    let model_cfg = cfg.get("model").filter(|value| truthy(value));
    match model_cfg {
        Some(Value::Object(map)) => {
            // Python's `default or model` picks the first truthy value even
            // when it is not a string; normalization then rejects it.
            let chosen = map
                .get("default")
                .filter(|value| truthy(value))
                .or_else(|| map.get("model").filter(|value| truthy(value)));
            normalize_value(chosen)
        }
        Some(value) => normalize_value(Some(value)),
        None => None,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64().is_none_or(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    }
}

fn normalize_value(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => normalize_text(Some(text)),
        _ => None,
    }
}

fn normalize_text(value: Option<&str>) -> Option<String> {
    value.and_then(|text| {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}
