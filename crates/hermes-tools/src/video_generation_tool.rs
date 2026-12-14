//! `video_generate`: one tool dispatching to a plugin-registered video backend.
//!
//! PARITY: `tools/video_generation_tool.py` @ a6d60ed (381 LOC, ported 1:1).
//!
//! Ships no in-tree provider: enable a plugin and select it in
//! `hermes tools` → Video Generation. The tool layer only does lightweight
//! validation; each provider clamps/ignores unsupported params inside
//! `generate`. Video edit/extend are deliberately not exposed here.
//!
//! PORT SEAMS (documented, mirroring `fal_common`):
//! - Config (`video_gen.provider` / `video_gen.model` from config.yaml) is
//!   read through an injectable [`ConfigReader`]; with no hook installed
//!   both read as unset (fail-closed, like a missing config file).
//! - Plugin discovery (`hermes_cli.plugins._ensure_plugins_discovered`) is
//!   an injectable [`DiscoveryHook`]; the default is a no-op. The provider
//!   registry itself is real state in this module ([`register_video_gen_provider`]
//!   / [`clear_video_gen_providers`]), mirroring the upstream in-memory
//!   registry snapshot.
//! - Confinement (`tools.image_generation_tool._confine_source_images`) and
//!   local-source inlining (`_inline_local_sources`) live in the unported
//!   image pipeline. The defaults are identity (URLs and `data:` URLs pass
//!   through; local paths pass through until the image-source tail lands);
//!   tests inject the hook. Budget fitting ([`fit_inline_budget`]) ports the
//!   partition logic 1:1; the actual downscale is an injectable
//!   [`ShrinkHook`] (default: char-boundary truncation to the share) until
//!   the image pipeline lands — the upstream PIL re-encode needs new deps,
//!   which this port does not add.
//! - Upstream `TypeError` (a provider signature too narrow for the schema
//!   kwargs) has no Rust analog since [`GenerateArgs`] is typed; providers
//!   report it as [`GenerateError::Contract`], which renders the same
//!   `provider_contract` envelope.

use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};

// ---------------------------------------------------------------------------
// Provider surface (agent/video_gen_provider.py @ a6d60ed)
// ---------------------------------------------------------------------------

/// Advertised-as-enum-hint aspect ratios; providers may accept a narrower
/// or wider set and clamp. PARITY: `COMMON_ASPECT_RATIOS`.
pub const COMMON_ASPECT_RATIOS: [&str; 8] =
    ["16:9", "9:16", "1:1", "4:3", "3:4", "3:2", "2:3", "21:9"];
/// PARITY: `DEFAULT_ASPECT_RATIO`.
pub const DEFAULT_ASPECT_RATIO: &str = "16:9";
/// PARITY: `COMMON_RESOLUTIONS`.
pub const COMMON_RESOLUTIONS: [&str; 5] = ["480p", "540p", "720p", "768p", "1080p"];
/// PARITY: `DEFAULT_RESOLUTION`.
pub const DEFAULT_RESOLUTION: &str = "720p";

/// Compat args the handler accepts but only advertises per-capability
/// (replay compat). PARITY: `compat_args` in `registry.register` (upstream
/// line 380). The Rust registry carries no compat list, so it is kept here
/// for schema/dispatch parity readers.
pub const VIDEO_GENERATE_COMPAT_ARGS: [&str; 8] = [
    "operation",
    "video_url",
    "image_url",
    "reference_image_urls",
    "negative_prompt",
    "audio",
    "seed",
    "upscale",
];

/// Optional kwargs for [`VideoGenProvider::generate`]. Unknown kwargs must
/// be ignored by providers (upstream `**kwargs` contract).
#[derive(Debug, Clone, Default)]
pub struct GenerateArgs {
    pub model: Option<String>,
    pub image_url: Option<String>,
    pub reference_image_urls: Option<Vec<String>>,
    pub duration: Option<i64>,
    pub aspect_ratio: String,
    pub resolution: String,
    pub negative_prompt: Option<String>,
    pub audio: Option<bool>,
    pub seed: Option<i64>,
    pub upscale: Option<bool>,
}

/// Provider failure modes. PARITY: the `try/except TypeError/except
/// Exception` arms around `provider.generate` plus the non-dict guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenerateError {
    /// Narrow signature / non-dict result: a plugin bug, not a caller
    /// error (`provider_contract`).
    Contract(String),
    /// The provider raised (`provider_exception`).
    Failed(String),
}

impl std::fmt::Display for GenerateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GenerateError::Contract(msg) | GenerateError::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for GenerateError {}

/// Abstract video generation backend (upstream `VideoGenProvider`).
/// `list_models` entries are model families with an `id` key.
pub trait VideoGenProvider: Send + Sync {
    fn name(&self) -> String;
    fn default_model(&self) -> Option<String>;
    fn is_available(&self) -> bool;
    /// Supported features (upstream `capabilities()`); fail-closed
    /// default is text-only. Optional `description_notes` (list of str)
    /// are appended to the dynamic description as `- <note>` lines.
    fn capabilities(&self) -> Value;
    fn list_models(&self) -> Vec<Value>;
    fn generate(&self, prompt: &str, args: GenerateArgs) -> Result<Value, GenerateError>;
}

/// Uniform error dict. PARITY: `error_response()` in
/// `agent/video_gen_provider.py`.
pub fn error_response(
    error: &str,
    error_type: &str,
    provider: &str,
    model: &str,
    prompt: &str,
    aspect_ratio: &str,
) -> Value {
    json!({
        "success": false,
        "video": null,
        "error": error,
        "error_type": error_type,
        "model": model,
        "prompt": prompt,
        "aspect_ratio": aspect_ratio,
        "provider": provider,
    })
}

// ---------------------------------------------------------------------------
// Config + discovery seams
// ---------------------------------------------------------------------------

/// Reads `video_gen.<key>` from config.yaml (stripped string or None).
pub type ConfigReader = dyn Fn(&str) -> Option<String> + Send + Sync;
/// Runs plugin discovery; `force` mirrors `_ensure_plugins_discovered(force=...)`.
pub type DiscoveryHook = dyn Fn(bool) + Send + Sync;

static CONFIG_READER: OnceLock<Mutex<Option<Arc<ConfigReader>>>> = OnceLock::new();
static DISCOVERY_HOOK: OnceLock<Mutex<Option<Arc<DiscoveryHook>>>> = OnceLock::new();
static PROVIDERS: OnceLock<Mutex<Vec<Arc<dyn VideoGenProvider>>>> = OnceLock::new();

fn config_reader() -> Option<Arc<ConfigReader>> {
    CONFIG_READER
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

fn discovery_hook() -> Option<Arc<DiscoveryHook>> {
    DISCOVERY_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

fn providers() -> &'static Mutex<Vec<Arc<dyn VideoGenProvider>>> {
    PROVIDERS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Install (or clear) the config.yaml reader seam.
pub fn set_video_gen_config_reader(reader: Option<Arc<ConfigReader>>) {
    let cell = CONFIG_READER.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = reader;
}

/// Install (or clear) the plugin-discovery seam.
pub fn set_video_gen_discovery_hook(hook: Option<Arc<DiscoveryHook>>) {
    let cell = DISCOVERY_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

/// Register a video-gen backend (mirrors
/// `PluginContext.register_video_gen_provider`).
pub fn register_video_gen_provider(provider: Arc<dyn VideoGenProvider>) {
    providers().lock().unwrap().push(provider);
}

/// Drop every registered backend. Test seam (mirrors the upstream
/// `_reset_for_tests` fixture); production code registers only.
pub fn clear_video_gen_providers() {
    providers().lock().unwrap().clear();
}

/// Return the stripped `video_gen.<key>` string, or None.
fn read_video_gen_key(key: &str) -> Option<String> {
    let value = config_reader()?.as_ref()(key)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_configured_video_provider() -> Option<String> {
    read_video_gen_key("provider")
}

fn read_configured_video_model() -> Option<String> {
    read_video_gen_key("model")
}

fn list_providers() -> Vec<Arc<dyn VideoGenProvider>> {
    providers().lock().unwrap().clone()
}

/// Resolve the active provider (see module docs of upstream
/// `agent/video_gen_registry.py`): the configured name when set (fail
/// closed when unregistered), else the single available provider, else
/// None.
fn get_active_provider() -> Option<Arc<dyn VideoGenProvider>> {
    let configured = read_configured_video_provider();
    let snapshot = list_providers();
    if let Some(name) = configured {
        return snapshot.into_iter().find(|p| p.name() == name);
    }
    let mut available = snapshot
        .into_iter()
        .filter(|p| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.is_available()))
                .unwrap_or(false)
        })
        .collect::<Vec<_>>();
    if available.len() == 1 {
        available.pop()
    } else {
        None
    }
}

/// Active provider or None; a miss forces a discovery refresh (sessions
/// older than the plugin install). PARITY: `_resolve_active_provider`.
fn resolve_active_provider() -> Option<Arc<dyn VideoGenProvider>> {
    if let Some(hook) = discovery_hook() {
        hook(false);
    }
    let provider = get_active_provider();
    if provider.is_some() {
        return provider;
    }
    if let Some(hook) = discovery_hook() {
        hook(true);
    } else {
        return None;
    }
    get_active_provider()
}

/// True when at least one registered provider reports available.
/// PARITY: `check_video_generation_requirements`.
pub fn check_video_generation_requirements() -> bool {
    if let Some(hook) = discovery_hook() {
        hook(false);
    }
    list_providers().iter().any(|p| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.is_available())).unwrap_or(false)
    })
}

fn missing_provider_error(configured: Option<&str>) -> String {
    if let Some(name) = configured {
        serde_json::to_string(&error_response(
            &format!(
                "video_gen.provider='{name}' is set but no plugin registered that name. \
                 Run `hermes plugins list` to see installed video gen backends, or \
                 `hermes tools` → Video Generation to pick one."
            ),
            "provider_not_registered",
            name,
            "",
            "",
            "",
        ))
        .expect("json")
    } else {
        serde_json::to_string(&error_response(
            "No video generation backend is configured. Run `hermes tools` → \
             Video Generation to enable one (xAI, FAL, OpenRouter, or DeepInfra).",
            "no_provider_configured",
            "",
            "",
            "",
            "",
        ))
        .expect("json")
    }
}

// ---------------------------------------------------------------------------
// Source confinement / inline seams (image pipeline, unported)
// ---------------------------------------------------------------------------

/// `(image_url, reference_image_urls, confine_error_json)` — mirrors
/// `tools.image_generation_tool._confine_source_images`. Default: identity.
pub type ConfineHook = dyn Fn(
        Option<String>,
        Option<Vec<String>>,
        Option<String>,
    ) -> (Option<String>, Option<Vec<String>>, Option<String>)
    + Send
    + Sync;
/// Local paths become `data:` URLs (guarded read); URLs pass through.
/// Default: identity. Mirrors `_inline_local_sources`.
pub type InlineHook = dyn Fn(Vec<String>) -> Result<Vec<String>, String> + Send + Sync;
/// Re-encode a `data:` URL to fit `budget` chars. Default: char-boundary
/// truncation. Mirrors `_shrink_data_url` (PIL re-encode) until the image
/// pipeline lands; see module docs.
pub type ShrinkHook = dyn Fn(&str, usize) -> String + Send + Sync;

static CONFINE_HOOK: OnceLock<Mutex<Option<Arc<ConfineHook>>>> = OnceLock::new();
static INLINE_HOOK: OnceLock<Mutex<Option<Arc<InlineHook>>>> = OnceLock::new();
static SHRINK_HOOK: OnceLock<Mutex<Option<Arc<ShrinkHook>>>> = OnceLock::new();

/// Install (or clear) the confinement seam.
pub fn set_video_gen_confine_hook(hook: Option<Arc<ConfineHook>>) {
    let cell = CONFINE_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

/// Install (or clear) the local-source inlining seam.
pub fn set_video_gen_inline_hook(hook: Option<Arc<InlineHook>>) {
    let cell = INLINE_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

/// Install (or clear) the data-URL shrink seam.
pub fn set_video_gen_shrink_hook(hook: Option<Arc<ShrinkHook>>) {
    let cell = SHRINK_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

fn confine_source_images(
    image_url: Option<String>,
    refs: Option<Vec<String>>,
    task_id: Option<&str>,
) -> (Option<String>, Option<Vec<String>>, Option<String>) {
    let hook = CONFINE_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone());
    match hook {
        Some(hook) => hook(image_url, refs, task_id.map(str::to_string)),
        None => (image_url, refs, None),
    }
}

fn inline_local_sources(sources: Vec<String>) -> Result<Vec<String>, String> {
    let hook = INLINE_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone());
    match hook {
        Some(hook) => hook(sources),
        None => Ok(sources),
    }
}

fn shrink_data_url(url: &str, budget: usize) -> String {
    let hook = SHRINK_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone());
    match hook {
        Some(hook) => hook(url, budget),
        None => {
            if url.len() <= budget {
                return url.to_string();
            }
            let mut end = budget.min(url.len());
            while !url.is_char_boundary(end) {
                end -= 1;
            }
            url[..end].to_string()
        }
    }
}

/// Downscale the `data:` URLs in `urls` until together they fit `budget`
/// chars. PARITY: `_fit_inline_budget`.
pub fn fit_inline_budget(urls: Vec<String>, budget: usize) -> Vec<String> {
    let inline_len: usize = urls
        .iter()
        .filter(|u| u.starts_with("data:"))
        .map(|u| u.len())
        .sum();
    if inline_len <= budget {
        return urls;
    }
    let inline_count = urls.iter().filter(|u| u.starts_with("data:")).count();
    if inline_count == 0 {
        return urls;
    }
    let share = budget / inline_count;
    urls.into_iter()
        .map(|u| {
            if u.starts_with("data:") && u.len() > share {
                shrink_data_url(&u, share)
            } else {
                u
            }
        })
        .collect()
}

fn capabilities_of(provider: &Arc<dyn VideoGenProvider>) -> serde_json::Map<String, Value> {
    match provider.capabilities() {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

fn caps_bool(caps: &serde_json::Map<String, Value>, key: &str) -> bool {
    caps.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn caps_usize(caps: &serde_json::Map<String, Value>, key: &str) -> usize {
    caps.get(key).and_then(Value::as_u64).unwrap_or(0) as usize
}

// ---------------------------------------------------------------------------
// Coercions (PARITY: `_BOOL_WORDS`, `_coerce_int`, `_coerce_bool`,
// `_normalize_reference_images`)
// ---------------------------------------------------------------------------

/// Python `int(value)`: None/"" → None; bools → 1/0; numbers truncate
/// toward zero; integer strings parse; anything else → None.
pub fn coerce_int(value: &Value) -> Option<i64> {
    match value {
        Value::Null => None,
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    Some(f.trunc() as i64)
                } else {
                    None
                }
            } else {
                None
            }
        }
        Value::String(s) => {
            if s.is_empty() {
                None
            } else {
                s.trim().parse::<i64>().ok()
            }
        }
        _ => None,
    }
}

/// `True/1/yes/on` → true, `False/0/no/off` → false (stripped,
/// case-insensitive); bools pass through; else None.
pub fn coerce_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A single string becomes a one-item list; arrays keep the non-blank
/// trimmed strings; anything else (or an all-blank list) → None.
pub fn normalize_reference_images(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(vec![trimmed.to_string()])
            }
        }
        Value::Array(items) => {
            let kept = items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            if kept.is_empty() {
                None
            } else {
                Some(kept)
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Static schema
// ---------------------------------------------------------------------------

/// PARITY: `VIDEO_GENERATE_SCHEMA` — description AND params are rebuilt at
/// `get_tool_definitions()` time by [`build_dynamic_video_schema`];
/// optional args are advertised only when honored (the handler accepts
/// them regardless, for replay compat).
pub static VIDEO_GENERATE_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "video_generate",
        "description": "(rebuilt at get_definitions() time — see _build_dynamic_video_schema)",
        "parameters": {
            "type": "object",
            "properties": {
                "prompt": {
                    "type": "string",
                    "description": concat!(
                        "Text instruction describing the desired video, motion, ",
                        "subject, style, camera movement, etc."
                    ),
                },
                "duration": {
                    "type": "integer",
                    "description": concat!(
                        "Desired video duration in seconds. Providers clamp to ",
                        "their supported range. Omit for the provider default."
                    ),
                },
                "aspect_ratio": {
                    "type": "string",
                    "enum": COMMON_ASPECT_RATIOS,
                    "description": "Output aspect ratio.",
                    "default": DEFAULT_ASPECT_RATIO,
                },
                "resolution": {
                    "type": "string",
                    "enum": COMMON_RESOLUTIONS,
                    "description": "Output resolution.",
                    "default": DEFAULT_RESOLUTION,
                },
            },
            "required": ["prompt"],
        },
    })
});

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

fn str_arg(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// PARITY: `_handle_video_generate` (upstream lines 157-232).
pub fn handle_video_generate(args: &Value, task_id: Option<&str>) -> String {
    let prompt = str_arg(args, "prompt").trim().to_string();
    let raw_image = str_arg(args, "image_url").trim().to_string();
    let image_url = if raw_image.is_empty() {
        None
    } else {
        Some(raw_image)
    };
    let reference_image_urls = args
        .get("reference_image_urls")
        .and_then(normalize_reference_images);

    // Confinement chokepoint (mirrors image_generate): non-local backends
    // hand providers data: URLs.
    let (mut image_url, mut reference_image_urls, confine_error) =
        confine_source_images(image_url, reference_image_urls, task_id);
    if let Some(error) = confine_error {
        return error;
    }
    // No video API reads our disk, so local paths become data: URLs
    // (guarded read) for every backend; only a provider declaring an
    // inline body budget gets its sources downscaled.
    let has_sources =
        image_url.is_some() || reference_image_urls.as_ref().is_some_and(|v| !v.is_empty());
    let provider = resolve_active_provider();
    if has_sources {
        let mut sources = Vec::new();
        if let Some(url) = image_url.clone() {
            sources.push(url);
        }
        if let Some(refs) = reference_image_urls.clone() {
            sources.extend(refs);
        }
        let mut inlined = match inline_local_sources(sources) {
            Ok(inlined) => inlined,
            Err(exc) => return tool_error(format!("Could not read source image: {exc}"), &[]),
        };
        if let Some(provider) = provider.as_ref() {
            let caps = capabilities_of(provider);
            let budget = caps_usize(&caps, "max_inline_image_chars");
            if budget > 0 {
                inlined = fit_inline_budget(inlined, budget);
            }
        }
        if image_url.is_some() {
            let rest = inlined.split_off(1.min(inlined.len()));
            image_url = inlined.into_iter().next();
            reference_image_urls = if rest.is_empty() { None } else { Some(rest) };
        } else {
            reference_image_urls = if inlined.is_empty() {
                None
            } else {
                Some(inlined)
            };
        }
    }
    // Coerced BEFORE validation (ordering parity: a bad value raises
    // before a missing prompt).
    let duration = args.get("duration").and_then(coerce_int);
    let aspect_ratio = {
        let v = str_arg(args, "aspect_ratio").trim().to_string();
        if v.is_empty() {
            DEFAULT_ASPECT_RATIO.to_string()
        } else {
            v
        }
    };
    let resolution = {
        let v = str_arg(args, "resolution").trim().to_string();
        if v.is_empty() {
            DEFAULT_RESOLUTION.to_string()
        } else {
            v
        }
    };
    let negative_prompt = {
        let v = str_arg(args, "negative_prompt").trim().to_string();
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    };
    let audio = args.get("audio").and_then(coerce_bool);
    let seed = args.get("seed").and_then(coerce_int);
    let upscale = args.get("upscale").and_then(coerce_bool);

    // Soft validation — providers do their own; our surface never accepts
    // image-only.
    if prompt.is_empty() {
        return tool_error("prompt is required for video generation", &[]);
    }
    if args.get("operation").is_some() || args.get("video_url").is_some() {
        return tool_error(
            "video_generate only supports text-to-video, image-to-video, and \
             reference-to-video; use a provider-specific tool for video edit/extend",
            &[],
        );
    }
    let configured = read_configured_video_provider();
    let Some(provider) = provider else {
        return missing_provider_error(configured.as_deref());
    };

    // Config, then provider default; a `model` in args is ignored (models
    // do not choose models).
    let model = read_configured_video_model()
        .or_else(|| provider.default_model())
        .unwrap_or_default();
    let gen_args = GenerateArgs {
        model: if model.is_empty() {
            None
        } else {
            Some(model.clone())
        },
        image_url,
        reference_image_urls,
        duration,
        aspect_ratio: aspect_ratio.clone(),
        resolution: resolution.clone(),
        negative_prompt,
        audio,
        seed,
        upscale,
    };
    let pname = provider.name();
    // Upstream `_err` does not pass aspect_ratio (envelope default `""`).
    let err_response = |error: String, error_type: &str| -> String {
        serde_json::to_string(&error_response(
            &error, error_type, &pname, &model, &prompt, "",
        ))
        .expect("json")
    };
    log::debug!("video_generate dispatch via provider '{pname}'");
    match provider.generate(&prompt, gen_args) {
        Err(GenerateError::Contract(_)) => err_response(
            format!(
                "Provider '{pname}' signature is out of date with the video_generate schema. \
                 Report this to the plugin author."
            ),
            "provider_contract",
        ),
        Err(GenerateError::Failed(exc)) => {
            log::warn!("video_gen provider '{pname}' raised: {exc}");
            err_response(
                format!("Provider '{pname}' error: {exc}"),
                "provider_exception",
            )
        }
        Ok(result) => {
            if !result.is_object() {
                return err_response(
                    "Provider returned a non-dict result".to_string(),
                    "provider_contract",
                );
            }
            serde_json::to_string(&result).expect("json")
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic schema
// ---------------------------------------------------------------------------

/// Capability flag → advertised param, in schema property order.
/// PARITY: `_CAPABILITY_PARAMS`.
fn capability_params() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "supports_negative_prompt",
            "negative_prompt",
            json!({
                "type": "string",
                "description": "Content to avoid in the output.",
            }),
        ),
        (
            "supports_audio",
            "audio",
            json!({
                "type": "boolean",
                "description": "Enable native audio generation (affects pricing tier).",
            }),
        ),
        (
            "supports_seed",
            "seed",
            json!({
                "type": "integer",
                "description": "Seed for reproducible outputs.",
            }),
        ),
        (
            "supports_upscale",
            "upscale",
            json!({
                "type": "boolean",
                "description": concat!(
                    "High-resolution pass via the backend's video upscaler ",
                    "(~2x, extra cost/latency). Omit for native resolution."
                ),
            }),
        ),
    ]
}

/// PARITY: `_GENERIC_DESCRIPTION`.
pub const GENERIC_DESCRIPTION: &str =
    "Generate video from text, a still image or reference images (configured model). \
Pass `image_url` to animate an image or `reference_image_urls` for \
reference-to-video. Video edit/extend workflows are not part of this \
unified surface; use a dedicated provider-specific tool when one is \
available. The backend and model family are user-configured via \
`hermes tools` → Video Generation; the agent does not pick them. \
Long-running generations may take 30 seconds to several minutes — \
the call blocks until the video is ready. Returns the result in the \
`video` field — either an HTTP URL or an absolute file path; reference \
it in your response using the current platform's file-delivery convention.";

fn schema_with(description: String, properties: Value) -> Value {
    json!({
        "description": description,
        "parameters": {"type": "object", "properties": properties, "required": ["prompt"]},
    })
}

fn static_prop(key: &str) -> Value {
    VIDEO_GENERATE_SCHEMA["parameters"]["properties"][key].clone()
}

/// Description AND params from `capabilities()` + the model's catalog
/// entry; enums and duration bounds tighten to the active model.
/// Unadvertised args are still accepted (replay compat).
/// PARITY: `_build_dynamic_video_schema`.
pub fn build_dynamic_video_schema() -> Value {
    let mut parts = vec![GENERIC_DESCRIPTION.to_string()];
    let configured_model = read_configured_video_model();
    let Some(provider) = resolve_active_provider() else {
        parts.push(
            "\nNo video backend is available. Calls will return an error \
             until the user picks one via `hermes tools` → Video Generation."
                .to_string(),
        );
        return schema_with(parts.join("\n"), json!({"prompt": static_prop("prompt")}));
    };
    let caps = capabilities_of(&provider);
    let models = provider.list_models();
    let active_model = configured_model.or_else(|| provider.default_model());
    let model_meta = models
        .iter()
        .filter_map(|m| m.as_object())
        .find(|m| {
            active_model
                .as_ref()
                .is_some_and(|active| m.get("id").and_then(Value::as_str) == Some(active.as_str()))
        })
        .cloned()
        .unwrap_or_default();

    // Model caveats surface only what differs from the backend's overall
    // capabilities. FAL's plugin uses the singular `modality` key for
    // single-modality entries.
    let mut model_modalities = model_meta
        .get("modalities")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(modality) = model_meta.get("modality").and_then(Value::as_str) {
        model_modalities.push(modality.to_string());
    }
    if model_modalities.contains(&"image".to_string())
        && !model_modalities.contains(&"text".to_string())
    {
        parts.push(
            "- this model is image-to-video only — image_url is REQUIRED; \
             text-only calls will be rejected"
                .to_string(),
        );
    } else if model_modalities.contains(&"text".to_string())
        && !model_modalities.contains(&"image".to_string())
    {
        parts.push("- this model is text-to-video only — image_url is not supported".to_string());
    }
    let effective_modalities: Vec<String> = if model_modalities.is_empty() {
        caps.get("modalities")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        model_modalities
    };
    let can_i2v = effective_modalities.iter().any(|m| m == "image");
    let t2v = effective_modalities.iter().any(|m| m == "text");
    if can_i2v && !t2v {
        parts.push("- image-to-video only: image_url is REQUIRED".to_string());
    } else if !can_i2v {
        parts.push("- text-to-video only (no image input)".to_string());
    }
    if let Some(notes) = caps.get("description_notes").and_then(Value::as_array) {
        for note in notes.iter().filter_map(Value::as_str) {
            parts.push(format!("- {note}"));
        }
    }
    let mut properties = serde_json::Map::new();
    properties.insert("prompt".to_string(), static_prop("prompt"));
    if can_i2v {
        properties.insert(
            "image_url".to_string(),
            json!({
                "type": "string",
                "description": concat!(
                    "Still image to animate (image-to-video): a public HTTPS URL ",
                    "or a local file path. Omit for text-to-video."
                ),
            }),
        );
        let max_refs = caps_usize(&caps, "max_reference_images");
        if max_refs > 0 {
            properties.insert(
                "reference_image_urls".to_string(),
                json!({
                    "type": "array",
                    "items": {"type": "string"},
                    "maxItems": max_refs,
                    "description": concat!(
                        "Reference images, as public HTTPS URLs ",
                        "or local file paths (style or character refs)."
                    ),
                }),
            );
        }
    }
    let num = |map: &serde_json::Map<String, Value>, key: &str| -> Option<i64> {
        map.get(key).and_then(Value::as_i64)
    };
    let min_duration = num(&model_meta, "min_duration")
        .or_else(|| caps.get("min_duration").and_then(Value::as_i64));
    let max_duration = num(&model_meta, "max_duration")
        .or_else(|| caps.get("max_duration").and_then(Value::as_i64));
    let mut duration_param = static_prop("duration");
    if let (Some(min), Some(max)) = (min_duration, max_duration) {
        if min != 0 && max != 0 {
            if let Some(obj) = duration_param.as_object_mut() {
                obj.insert("minimum".to_string(), json!(min));
                obj.insert("maximum".to_string(), json!(max));
                obj.insert(
                    "description".to_string(),
                    json!("Video duration in seconds. Omit for the provider default."),
                );
            }
        }
    }
    properties.insert("duration".to_string(), duration_param);

    // Tighten enums to the active backend's actual sets when declared.
    for (key, caps_key) in [
        ("aspect_ratio", "aspect_ratios"),
        ("resolution", "resolutions"),
    ] {
        let mut param = static_prop(key);
        if let Some(declared) = caps.get(caps_key).and_then(Value::as_array) {
            if !declared.is_empty() {
                if let Some(obj) = param.as_object_mut() {
                    obj.insert("enum".to_string(), Value::Array(declared.clone()));
                }
            }
        }
        properties.insert(key.to_string(), param);
    }
    for (flag, key, param) in capability_params() {
        if caps_bool(&caps, flag) {
            properties.insert(key.to_string(), param);
        }
    }
    if caps_bool(&caps, "audio_always_on") && !caps_bool(&caps, "supports_audio") {
        parts.push(
            "- audio: native stereo audio is generated with every video \
             (always on; no toggle) — describe the desired sound in the \
             prompt"
                .to_string(),
        );
    }
    schema_with(parts.join("\n"), Value::Object(properties))
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

struct VideoGenerateHandler;

impl ToolHandler for VideoGenerateHandler {
    fn call(&self, args: Value, task_id: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text(handle_video_generate(&args, task_id))
    }
}

struct VideoGenerateCheck;

impl CheckFn for VideoGenerateCheck {
    fn check(&self) -> bool {
        check_video_generation_requirements()
    }
}

/// Register the `video_generate` tool (`video_gen` toolset).
/// PARITY: module-level `registry.register` (upstream lines 368-381).
pub fn register_video_generate() {
    registry()
        .register(
            "video_generate",
            "video_gen",
            VIDEO_GENERATE_SCHEMA.clone(),
            Arc::new(VideoGenerateHandler),
            Some(Arc::new(VideoGenerateCheck)),
            Some("check_video_generation_requirements"),
            vec![],
            None,
            Some("🎬".to_string()),
            None,
            Some(Arc::new(|| build_dynamic_video_schema())),
            None,
            false,
        )
        .expect("register video_generate");
}
