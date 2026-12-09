//! Slash commands that switch or tune the model route.
//!
//! PARITY: `gateway/slash_commands_model.py` @ a6d60ed (whole module, 1,156
//! LOC). The Python module is a mixin on `GatewayRunner`; this port keeps the
//! same command surface as a self-contained [`ModelCommands`] value so the
//! behavior can be exercised without the messaging adapters.
//!
//! Commands covered: `/model` (pick, provider pick, `--global`, `--session`,
//! `--once`, `--reasoning`, `reset`, text listing), `/codex-runtime`,
//! `/reasoning`, `/fast`, `/personality`, plus the usage-limit one-tap switch
//! helpers.
//!
//! Divergences (RULES §2), all local to this module:
//! - Model resolution (models.dev catalog, OAuth credential refresh, provider
//!   probes) and platform pickers belong to other lanes. The caller supplies a
//!   [`ModelSwitchResolver`] and picker/listing observations as data. There is
//!   deliberately no default resolver in production code: a fake resolver
//!   would be a mock success path.
//! - Session DB writes, cached-agent eviction, and channel override config are
//!   owned by the gateway runner. This module exposes the exact decisions
//!   (`record_model_switch`, pending notes, override map, restore snapshots)
//!   and writes `config.yaml` directly; it does not invent those APIs.
//! - Upstream's `atomic_config_write` uses a round-trip YAML writer that keeps
//!   comments. Rust uses serde_yaml with an atomic temp-file rename: values and
//!   unknown keys survive, comments do not.
//! - Secrets are never formatted into `Debug` or reply text. `api_key` fields
//!   render as `[redacted]`.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use hermes_constants::{parse_reasoning_effort, ReasoningConfig};
use serde_json::Value as JsonValue;
use serde_yaml::{Mapping, Value};

// ---------------------------------------------------------------------------
// Display copy — `locales/en.yaml` @ a6d60ed, gateway.model/reasoning/fast/
// personality/codex_runtime/usage_limit sections.
// ---------------------------------------------------------------------------

const MODEL_ERROR_PREFIX: &str = "Error: {error}";
const MODEL_SWITCHED: &str = "Model switched to `{model}`";
const MODEL_PROVIDER_LABEL: &str = "Provider: {provider}";
const MODEL_CONTEXT_LABEL: &str = "Context: {tokens} tokens";
const MODEL_MAX_OUTPUT_LABEL: &str = "Max output: {tokens} tokens";
const MODEL_CAPABILITIES_LABEL: &str = "Capabilities: {capabilities}";
const MODEL_PROMPT_CACHING: &str = "Prompt caching: enabled";
const MODEL_WARNING_PREFIX: &str = "Warning: {warning}";
const MODEL_SAVED_GLOBAL: &str = "Saved to config.yaml (`--global`)";
const MODEL_SESSION_ONLY_HINT: &str = "_(session only — add `--global` to persist)_";
const MODEL_CURRENT_LABEL: &str = "Current: `{model}` on {provider}";
const MODEL_CURRENT_TAG: &str = " (current)";
const MODEL_MORE_MODELS_SUFFIX: &str = " (+{count} more)";
const MODEL_USAGE_SWITCH_MODEL: &str = "`/model <name>` — switch model";
const MODEL_USAGE_SWITCH_PROVIDER: &str = "`/model <name> --provider <slug>` — switch provider";
const MODEL_USAGE_PERSIST: &str = "`/model <name> --global` — persist";
const MODEL_USAGE_RESET: &str = "`/model reset` — clear this session's override";
const MODEL_RESET_DONE: &str =
    "Session model override cleared — now using `{model}` (the channel/global default). Conversation history kept.";
const MODEL_RESET_NONE: &str =
    "No session model override is active — already using `{model}` (the channel/global default).";
const MODEL_NEXT_TURN_ONLY: &str = "    (next turn only — restores after one response)";
const MODEL_SWITCH_CANCELLED: &str =
    "🟡 Model switch cancelled. Current model unchanged ({model}).";
const MODEL_ERR_ONCE_LOCAL: &str =
    "`--once` is not available in this session; use `/model <name>` and switch back after the turn.";
const MODEL_LOCAL_NEXT_TURN: &str = "Applies from your next message.";

const REASONING_LEVEL_DEFAULT: &str = "medium (default)";
const REASONING_LEVEL_DISABLED: &str = "none (disabled)";
const REASONING_SCOPE_SESSION: &str = "session override";
const REASONING_SCOPE_GLOBAL: &str = "global config";
const REASONING_STATUS: &str = "🧠 **Reasoning Settings**\n\n**Effort:** `{level}`\n**Scope:** {scope}\n**Display:** {display}\n\n_Usage:_ `/reasoning <none|minimal|low|medium|high|xhigh|max|ultra|reset|show|hide> [--global]`";
const REASONING_DISPLAY_ON: &str = "on ✓";
const REASONING_DISPLAY_OFF: &str = "off";
const REASONING_DISPLAY_SET_ON: &str = "🧠 ✓ Reasoning display: **ON**\nModel thinking will be shown before each response on **{platform}**.";
const REASONING_DISPLAY_SET_OFF: &str = "🧠 ✓ Reasoning display: **OFF** for **{platform}**";
const REASONING_RESET_GLOBAL_UNSUPPORTED: &str =
    "⚠️ `/reasoning reset --global` is not supported. Use `/reasoning <level> --global` to change the global default.";
const REASONING_RESET_DONE: &str =
    "🧠 ✓ Session reasoning override cleared; falling back to global config.";
const REASONING_UNKNOWN_ARG: &str = "⚠️ Unknown argument: `{arg}`\n\n**Valid levels:** none, minimal, low, medium, high, xhigh, max, ultra\n**Display:** show, hide\n**Persist:** add `--global` to save beyond this session";
const REASONING_SET_GLOBAL: &str =
    "🧠 ✓ Reasoning effort set to `{effort}` (saved to config)\n_(takes effect on next message)_";
const REASONING_SET_GLOBAL_FAILED: &str = "🧠 ✓ Reasoning effort set to `{effort}` (session only — config save failed)\n_(takes effect on next message)_";
const REASONING_SET_SESSION: &str = "🧠 ✓ Reasoning effort set to `{effort}` (session only — add `--global` to persist)\n_(takes effect on next message)_";

const FAST_NOT_SUPPORTED: &str =
    "⚡ /fast is only available for OpenAI models that support Priority Processing.";
const FAST_STATUS: &str = "⚡ Priority Processing\n\nCurrent mode: `{mode}`\n\n_Usage:_ `/fast <normal|fast|auto|cold|ultrafast|status>`";
const FAST_UNKNOWN_ARG: &str = "⚠️ Unknown argument: `{arg}`\n\n**Valid options:** normal, fast, auto, cold, ultrafast, status";
const FAST_SAVED: &str =
    "⚡ ✓ Priority Processing: **{label}** (saved to config)\n_(takes effect on next message)_";
const FAST_SESSION_ONLY: &str = "⚡ ✓ Priority Processing: **{label}** (this session only)";
const FAST_LABEL_FAST: &str = "FAST";
const FAST_LABEL_NORMAL: &str = "NORMAL";
const FAST_STATUS_FAST: &str = "fast";
const FAST_STATUS_NORMAL: &str = "normal";
const FAST_ULTRAFAST_NOT_SUPPORTED: &str =
    "⚡ Ultrafast isn't available for `{model}` on this account or route.";

const PERSONALITY_HEADER: &str = "🎭 **Available Personalities**\n";
const PERSONALITY_NONE_OPTION: &str = "• `none` — (no personality overlay)";
const PERSONALITY_ITEM: &str = "• `{name}` — {preview}";
const PERSONALITY_USAGE: &str = "\nUsage: `/personality <name>`";
const PERSONALITY_SAVE_FAILED: &str = "⚠️ Failed to save personality change: {error}";
const PERSONALITY_CLEARED: &str =
    "🎭 Personality cleared — using base agent behavior.\n_(takes effect on next message)_";
const PERSONALITY_SET_TO: &str =
    "🎭 Personality set to **{name}**\n_(takes effect on next message)_";
const PERSONALITY_UNKNOWN: &str = "Unknown personality: `{name}`\n\nAvailable: {available}";
const PERSONALITY_ERR_CONFIG_WRITE: &str = "config write failed";

const CODEX_CONFIG_LOAD_FAILED: &str = "❌ Could not load config: {error}";
const DISCORD_CHOICE_EXPIRED: &str = "⏱ Selection expired — no change made.";

fn fill(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (key, value) in pairs {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// PARITY: `hermes_cli.models.normalize_provider` (1195–1199).
pub fn normalize_provider(provider: Option<&str>) -> String {
    let raw = provider.unwrap_or("openrouter").trim().to_lowercase();
    match raw.as_str() {
        "openai-api" | "openai_chat_completions" => "openai".to_string(),
        "azure-openai" | "azure" => "azure".to_string(),
        "anthropic-api" => "anthropic".to_string(),
        _ => raw,
    }
}

/// PARITY: `utils.base_url_hostname` — no third-party URL parser needed.
pub fn base_url_hostname(base_url: &str) -> String {
    let rest = base_url.split_once("://").map_or(base_url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    // Strip a port; bracketed IPv6 keeps its brackets upstream too.
    if let Some(idx) = host.rfind(':') {
        if !host.contains(']') {
            return host[..idx].to_lowercase();
        }
    }
    host.to_lowercase()
}

/// PARITY: `utils.base_url_host_matches`.
pub fn base_url_host_matches(base_url: &str, host: &str) -> bool {
    base_url_hostname(base_url) == host.to_lowercase()
}

fn strip_vendor_prefix(model: &str) -> String {
    let raw = model.trim().to_lowercase();
    raw.split_once('/')
        .map_or(raw.clone(), |(_, tail)| tail.to_string())
}

fn is_grok_46_family(model: &str) -> bool {
    let name = model.trim().to_lowercase().replace('_', "-");
    let name = name.rsplit('/').next().unwrap_or("");
    name == "grok-4.6" || name.starts_with("grok-4.6-")
}

fn strip_codex_context_variant_suffix(model: &str) -> String {
    if let Some(base) = model.strip_suffix("-900k") {
        let stripped = strip_vendor_prefix(base)
            .split(':')
            .next()
            .unwrap_or("")
            .to_string();
        let codex_bases = [
            "gpt-5.6-sol",
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6.1-sol",
            "gpt-6.2-astra",
            "gpt-6.2-sol",
        ];
        if codex_bases.contains(&stripped.as_str()) {
            return base.to_string();
        }
    }
    model.to_string()
}

fn is_anthropic_fast_model(model: &str) -> bool {
    let mut name = model.trim().to_lowercase();
    if let Some(idx) = name.find(':') {
        name.truncate(idx);
    }
    let name = name.rsplit('/').next().unwrap_or("");
    // Python re.sub(r"(\d)\.(\d)", r"\1-\2", name).
    let mut dotted = String::new();
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 2 < chars.len()
            && chars[i].is_ascii_digit()
            && chars[i + 1] == '.'
            && chars[i + 2].is_ascii_digit()
        {
            dotted.push(chars[i]);
            dotted.push('-');
            dotted.push(chars[i + 2]);
            i += 3;
        } else {
            dotted.push(chars[i]);
            i += 1;
        }
    }
    if dotted.len() > 8
        && dotted[dotted.len() - 8..]
            .chars()
            .all(|c| c.is_ascii_digit())
    {
        dotted.truncate(dotted.len() - 9);
    }
    matches!(
        dotted.as_str(),
        "claude-opus-4-8"
            | "claude-opus-5"
            | "claude-opus-5-5"
            | "claude-fable-5-2"
            | "claude-mythos-5-2"
    )
}

fn is_openai_fast_model(model: &str) -> bool {
    let base = strip_vendor_prefix(model);
    let base = base.split(':').next().unwrap_or("");
    !base.is_empty()
        && !base.contains("codex")
        && ["gpt-", "o1", "o3", "o4"]
            .iter()
            .any(|p| base.starts_with(p))
}

fn model_supports_ultrafast(model: &str) -> bool {
    let base = strip_codex_context_variant_suffix(model);
    let base = strip_vendor_prefix(&base);
    let base = base.split(':').next().unwrap_or("");
    matches!(
        base,
        "gpt-6-astra" | "gpt-6.1-sol" | "gpt-6.2-astra" | "gpt-6.2-sol"
    )
}

fn openai_fast_region_allows(base_url: &str, model: &str, tier: Option<&str>) -> bool {
    let host = base_url_hostname(base_url);
    if host != "us.api.openai.com" && host != "eu.api.openai.com" {
        return false;
    }
    let base = strip_vendor_prefix(&strip_codex_context_variant_suffix(model));
    let base = base.split(':').next().unwrap_or("");
    if host == "eu.api.openai.com" {
        if tier == Some("ultrafast") && (base == "gpt-6.2-astra" || base == "gpt-6.2-sol") {
            return false;
        }
        return matches!(
            base,
            "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6.1-terra" | "gpt-6-luna"
        );
    }
    true
}

fn fast_mode_route_supported(
    model: &str,
    provider: Option<&str>,
    base_url: &str,
    tier: Option<&str>,
) -> bool {
    let allowed: &[&str] = if is_anthropic_fast_model(model) {
        &["anthropic"]
    } else if is_grok_46_family(model) {
        &["xai"]
    } else {
        &["openai", "openai-api", "openai-codex"]
    };
    let host_allowed: &[&str] = if is_anthropic_fast_model(model) {
        &["api.anthropic.com"]
    } else if is_grok_46_family(model) {
        &["api.x.ai"]
    } else {
        &["api.openai.com", "chatgpt.com"]
    };
    let regional = openai_fast_region_allows(base_url, model, tier);
    if let Some(provider) = provider {
        let normalized = normalize_provider(Some(provider));
        if !allowed.contains(&normalized.as_str()) {
            return false;
        }
    }
    let host = base_url_hostname(base_url);
    host.is_empty() || host_allowed.contains(&host.as_str()) || regional
}

fn model_supports_fast_mode(model: &str, provider: Option<&str>, base_url: &str) -> bool {
    if model == "openai.gpt-6.1-sol" {
        return normalize_provider(provider) == "bedrock"
            && base_url.trim_end_matches('/')
                == "https://bedrock-mantle.us-east-1.api.aws/openai/v1";
    }
    is_anthropic_fast_model(model) || is_openai_fast_model(model) || is_grok_46_family(model)
}

/// PARITY: `slash_commands_model._fast_route_supports` (36–42) plus the
/// upstream fast-mode tables it delegates to.
pub fn fast_route_supports(model: &str, runtime: &RouteRuntime, tier: Option<&str>) -> bool {
    if normalize_provider(runtime.provider.as_deref()) == "bedrock" {
        return model == "openai.gpt-6.1-sol"
            && tier == Some("ultrafast")
            && runtime.base_url.trim_end_matches('/')
                == "https://bedrock-mantle.us-east-1.api.aws/openai/v1";
    }
    if !model_supports_fast_mode(model, runtime.provider.as_deref(), &runtime.base_url) {
        return false;
    }
    if (runtime.provider.is_some() || !runtime.base_url.is_empty())
        && !fast_mode_route_supported(model, runtime.provider.as_deref(), &runtime.base_url, tier)
    {
        return false;
    }
    match tier {
        Some("ultrafast") => model_supports_ultrafast(model),
        _ => true,
    }
}

/// Route data needed by [`fast_route_supports`]. Never contains a credential.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteRuntime {
    pub provider: Option<String>,
    pub base_url: String,
}

/// PARITY: `_FAST_SELECTIONS` (24–33) and `agent.fast_mode.FAST_ARG_ALIASES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastSelection {
    /// `None` means the stored tier is normal.
    pub service_tier: Option<&'static str>,
    pub saved_value: &'static str,
    pub label_key: Option<&'static str>,
}

pub fn fast_selection(arg: &str) -> Option<FastSelection> {
    let arg = fast_arg_alias(arg);
    let (tier, saved, key) = match arg.as_str() {
        "fast" | "on" => (Some("priority"), "fast", Some("gateway.fast.label_fast")),
        "normal" | "off" => (None, "normal", Some("gateway.fast.label_normal")),
        "auto" => (Some("auto"), "auto", None),
        "cold" => (Some("cold"), "cold", None),
        "ultrafast" => (Some("ultrafast"), "ultrafast", None),
        _ => return None,
    };
    Some(FastSelection {
        service_tier: tier,
        saved_value: saved,
        label_key: key,
    })
}

fn fast_arg_alias(arg: &str) -> String {
    if arg == "ultra" {
        "ultrafast".to_string()
    } else {
        arg.to_string()
    }
}

/// PARITY: `agent.fast_mode.service_tier_word` (54–56).
pub fn service_tier_word(tier: Option<&str>) -> &'static str {
    match tier {
        Some("priority") => FAST_STATUS_FAST,
        None | Some("") => FAST_STATUS_NORMAL,
        Some(other) => {
            // The seven valid words are static; echoing unknown data would
            // allocate. All stored tiers come from `fast_selection`.
            match other {
                "auto" => "auto",
                "cold" => "cold",
                "ultrafast" => "ultrafast",
                _ => "normal",
            }
        }
    }
}

/// PARITY: `_REASONING_DISPLAY_TOGGLES` (45–46).
pub fn reasoning_display_toggle(arg: &str) -> Option<bool> {
    match arg {
        "show" | "on" => Some(true),
        "hide" | "off" => Some(false),
        _ => None,
    }
}

/// PARITY: `gateway.run_config_loaders._parse_reasoning_command_args` (341–353).
/// Unicode em dash normalization is included; `shlex` quoting is not needed
/// for the single-level arguments this command accepts.
pub fn parse_reasoning_command_args(raw: &str) -> (String, bool) {
    let text = raw.trim().replace('—', "--");
    if text.is_empty() {
        return (String::new(), false);
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let persist = tokens.iter().any(|t| *t == "--global");
    let value = tokens
        .into_iter()
        .filter(|t| *t != "--global")
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_lowercase();
    (value, persist)
}

/// PARITY: `agent.reasoning_effort.clamp_effort` + `effort_display_label`
/// (164–232). Callers pass the route's supported vocabulary as data.
pub fn effort_display_label(effort: &str, supported: &[&str]) -> String {
    let requested = effort.trim().to_lowercase();
    let ladder = [
        "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
    ];
    let normalized: Vec<String> = supported
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| ladder.contains(&s.as_str()))
        .collect();
    let clamped = if normalized.is_empty()
        || normalized.iter().any(|s| s == &requested)
        || !ladder.contains(&requested.as_str())
    {
        requested.clone()
    } else {
        let idx = ladder.iter().position(|l| *l == requested).unwrap();
        let candidates: Vec<&String> = normalized.iter().filter(|l| l.as_str() != "none").collect();
        if candidates.is_empty() {
            requested.clone()
        } else {
            let below: Vec<&String> = candidates
                .iter()
                .copied()
                .filter(|l| ladder.iter().position(|x| x == l.as_str()).unwrap() < idx)
                .collect();
            let best = if below.is_empty() {
                candidates
                    .iter()
                    .min_by_key(|l| ladder.iter().position(|x| x == l.as_str()).unwrap())
                    .unwrap()
            } else {
                below
                    .iter()
                    .max_by_key(|l| ladder.iter().position(|x| x == l.as_str()).unwrap())
                    .unwrap()
            };
            best.to_string()
        }
    };
    if requested.is_empty() || clamped == requested {
        requested
    } else {
        format!("{requested} (sends {clamped} on this route)")
    }
}

/// Widest OpenAI-compatible wire vocabulary, used when a route declares none.
pub const OPENAI_COMPAT_WIRE_EFFORTS: [&str; 7] =
    ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

// ---------------------------------------------------------------------------
// Real config.yaml reads and atomic writes
// ---------------------------------------------------------------------------

fn read_raw_config(path: &Path) -> Value {
    match fs::read_to_string(path) {
        Ok(text) => serde_yaml::from_str(&text).unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

fn mapping_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_mapping()?.get(&Value::String(key.to_string()))
}

fn ensure_mapping(value: &mut Value) -> &mut Mapping {
    if !matches!(value, Value::Mapping(_)) {
        *value = Value::Mapping(Mapping::new());
    }
    value.as_mapping_mut().expect("just set to a mapping")
}

/// PARITY: `gateway.slash_commands._nested_dict` (used by `_save_gateway_config_key`).
fn nested_mut<'a>(root: &'a mut Value, parents: &[&str]) -> &'a mut Value {
    let mut node = root;
    for parent in parents {
        node = ensure_mapping(node)
            .entry(Value::String((*parent).to_string()))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
    }
    node
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Python's `f"{n:,}"` grouping, used by the confirmation labels.
fn comma_separated(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn atomic_write_yaml(path: &Path, value: &Value) -> bool {
    let text = match serde_yaml::to_string(value) {
        Ok(t) => t,
        Err(_) => return false,
    };
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.yaml".to_string());
    let mut temp = path.with_file_name(format!(".{name}.hbb-tmp-{}", std::process::id()));
    let mut file = None;
    for attempt in 0..64 {
        let candidate = if attempt == 0 {
            temp.clone()
        } else {
            let mut p = temp.clone();
            p.set_extension(format!("hbb-tmp-{}-{attempt}", std::process::id()));
            p
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => {
                temp = candidate;
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        }
    }
    let mut file = match file {
        Some(f) => f,
        None => return false,
    };
    if file.write_all(text.as_bytes()).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    drop(file);
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    if let Ok(dir) = File::open(path.parent().unwrap_or_else(|| Path::new("."))) {
        let _ = dir.sync_all();
    }
    true
}

/// PARITY: `_save_gateway_config_key` (919–933) using the raw config reader.
pub fn write_config_key(path: &Path, key_path: &str, value: Value) -> bool {
    let mut raw = read_raw_config(path);
    let segments: Vec<&str> = key_path.split('.').collect();
    if segments.len() < 2 || segments.iter().any(|s| s.is_empty()) {
        return false;
    }
    let leaf = segments[segments.len() - 1];
    let parents = &segments[..segments.len() - 1];
    let node = nested_mut(&mut raw, parents);
    ensure_mapping(node).insert(Value::String(leaf.to_string()), value);
    atomic_write_yaml(path, &raw)
}

/// PARITY: `hermes_cli.codex_runtime_switch.get_current_runtime`.
pub fn get_current_runtime(config: &Value) -> String {
    let value = mapping_get(config, "model")
        .and_then(|m| mapping_get(m, "openai_runtime"))
        .map(scalar_text)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if value == "auto" || value == "codex_app_server" {
        value
    } else {
        "auto".to_string()
    }
}

/// PARITY: `hermes_cli.codex_runtime_switch.get_configured_codex_binary`.
pub fn get_configured_codex_binary(config: &Value) -> String {
    let value = mapping_get(config, "model")
        .and_then(|m| mapping_get(m, "codex_bin"))
        .map(scalar_text)
        .unwrap_or_default();
    let value = value.trim();
    if value.is_empty() {
        "codex".to_string()
    } else {
        value.to_string()
    }
}

/// PARITY: `hermes_cli.codex_runtime_switch.runtime_flag_args` (44–51).
pub fn runtime_flag_args(model_args: &str) -> Option<String> {
    let mut parts = model_args.trim().splitn(2, char::is_whitespace);
    let first = parts.next()?;
    if first.to_lowercase() != "--runtime" {
        return None;
    }
    Some(parts.next().unwrap_or("").trim().to_string())
}

/// PARITY: `hermes_cli.codex_runtime_switch.parse_args` (53–64).
pub fn parse_codex_runtime_args(arg: &str) -> Result<Option<String>, String> {
    let raw = arg.trim().to_lowercase();
    if raw.is_empty() {
        return Ok(None);
    }
    let value = match raw.as_str() {
        "on" | "codex" | "enable" => "codex_app_server",
        "off" | "default" | "disable" | "hermes" => "auto",
        other => other,
    };
    if value == "auto" || value == "codex_app_server" {
        Ok(Some(value.to_string()))
    } else {
        Err(format!(
            "Unknown runtime '{raw}'. Use one of: auto, codex_app_server, on, off"
        ))
    }
}

/// PARITY: `hermes_cli.codex_runtime_switch.set_runtime` (89–98).
pub fn set_runtime(config: &mut Value, new_value: &str) -> Result<String, String> {
    if new_value != "auto" && new_value != "codex_app_server" {
        return Err(format!(
            "invalid runtime '{new_value}'; must be one of ('auto', 'codex_app_server')"
        ));
    }
    let old = get_current_runtime(config);
    if !matches!(config, Value::Mapping(_)) {
        *config = Value::Mapping(Mapping::new());
    }
    let model = config
        .as_mapping_mut()
        .expect("just set to a mapping")
        .entry(Value::String("model".to_string()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    ensure_mapping(model).insert(
        Value::String("openai_runtime".to_string()),
        Value::String(new_value.to_string()),
    );
    Ok(old)
}

// ---------------------------------------------------------------------------
// /model request parsing
// ---------------------------------------------------------------------------

/// PARITY: `hermes_cli.model_switch.ModelSwitchRequest` (583–615).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelSwitchRequest {
    pub raw: String,
    pub target: String,
    pub explicit_provider: String,
    pub reasoning_effort: String,
    pub is_global: bool,
    pub is_session: bool,
    pub is_once: bool,
    pub force_refresh: bool,
    pub scope: String,
    pub errors: Vec<String>,
}

impl ModelSwitchRequest {
    pub fn is_reset(&self) -> bool {
        self.target.trim().to_lowercase() == "reset" && self.errors.is_empty()
    }

    pub fn error_messages(&self) -> Vec<String> {
        self.errors
            .iter()
            .map(|code| model_switch_error_text(code).to_string())
            .collect()
    }
}

fn model_switch_error_text(code: &str) -> &'static str {
    match code {
        "once_with_global" => "/model --once cannot be combined with --global",
        "once_requires_target" => "/model --once requires a model or provider.",
        "bad_reasoning" => "/model --reasoning takes none, minimal, low, medium, high, xhigh, max or ultra.",
        "reset_with_flags" => "/model reset takes no flags — it clears this session's model override so the configured default applies again.",
        _ => "invalid /model arguments",
    }
}

fn normalize_flag_dashes(raw: &str) -> String {
    // Telegram/iOS turn `--` into en/em dashes before a flag keyword.
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let keywords = [
        "provider",
        "reasoning",
        "global",
        "session",
        "refresh",
        "once",
    ];
    let mut i = 0;
    while i < chars.len() {
        if ['\u{2012}', '\u{2013}', '\u{2014}', '\u{2015}'].contains(&chars[i]) {
            let tail: String = chars[i + 1..].iter().collect();
            if let Some(word) = keywords.iter().find(|w| tail.starts_with(*w)) {
                out.push('-');
                out.push('-');
                out.push_str(word);
                i += 1 + word.chars().count();
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// PARITY: `hermes_cli.model_switch.parse_model_switch_args` (617–648) plus
/// `parse_model_flags_detailed` (491–517).
pub fn parse_model_switch_args(raw: &str) -> ModelSwitchRequest {
    let raw = normalize_flag_dashes(raw);
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    let mut target_parts: Vec<&str> = Vec::new();
    let mut explicit_provider = String::new();
    let mut reasoning_effort = String::new();
    let mut is_global = false;
    let mut is_session = false;
    let mut is_once = false;
    let mut force_refresh = false;
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        match tok {
            "--global" => is_global = true,
            "--session" => is_session = true,
            "--once" => is_once = true,
            "--refresh" => force_refresh = true,
            "--provider" | "--reasoning" => {
                if let Some(value) = tokens.get(i + 1) {
                    if tok == "--provider" {
                        explicit_provider = (*value).to_string();
                    } else {
                        reasoning_effort = (*value).to_string();
                    }
                    i += 1;
                } else {
                    // A trailing bare value flag stays part of the model text.
                    target_parts.push(tok);
                }
            }
            _ => target_parts.push(tok),
        }
        i += 1;
    }
    let target = target_parts.join(" ").trim().to_string();
    let mut errors = Vec::new();
    if is_once && is_global {
        errors.push("once_with_global".to_string());
    }
    if is_once && target.is_empty() && explicit_provider.is_empty() {
        errors.push("once_requires_target".to_string());
    }
    if !reasoning_effort.is_empty() && parse_reasoning_effort(reasoning_effort.as_str()).is_none() {
        errors.push("bad_reasoning".to_string());
    }
    if target.to_lowercase() == "reset"
        && (!explicit_provider.is_empty()
            || !reasoning_effort.is_empty()
            || is_global
            || is_session
            || is_once)
    {
        errors.push("reset_with_flags".to_string());
    }
    let scope = if is_once {
        "once"
    } else if is_session {
        "session"
    } else if is_global {
        "global"
    } else {
        "default"
    };
    ModelSwitchRequest {
        raw,
        target,
        explicit_provider,
        reasoning_effort,
        is_global,
        is_session,
        is_once,
        force_refresh,
        scope: scope.to_string(),
        errors,
    }
}

/// PARITY: `hermes_cli.model_switch.resolve_persist_behavior` (520–553).
pub fn resolve_persist_behavior(
    config: &Value,
    is_global: bool,
    is_session: bool,
    is_once: bool,
    _explicit_provider: &str,
) -> bool {
    if is_once || is_session {
        return false;
    }
    if is_global {
        return true;
    }
    let Some(model_cfg) = mapping_get(config, "model") else {
        // Missing `model` is a fresh install: persist the first pick.
        return true;
    };
    if !matches!(model_cfg, Value::Mapping(_)) {
        // A flat-string `model` is a configured default.
        return false;
    }
    let default = mapping_get(model_cfg, "default")
        .map(scalar_text)
        .unwrap_or_default();
    let provider = mapping_get(model_cfg, "provider")
        .map(scalar_text)
        .unwrap_or_default();
    if default.is_empty() && provider.is_empty() {
        return true;
    }
    if mapping_get(model_cfg, "persist_switch_by_default")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    false
}

/// PARITY: `hermes_cli.model_switch.format_model_for_display` (120–125).
pub fn format_model_for_display(model: &str) -> String {
    for prefix in ["rid:", "sprt_", "lsprt_", "palantir:"] {
        if let Some(rest) = model.strip_prefix(prefix) {
            return if rest.is_empty() {
                model.to_string()
            } else {
                rest.to_string()
            };
        }
    }
    model.to_string()
}

// ---------------------------------------------------------------------------
// Switch context and resolved result
// ---------------------------------------------------------------------------

/// A session `/model` override, minus credentials when serialized to disk.
#[derive(Clone, PartialEq)]
pub struct SessionOverride {
    pub model: String,
    pub provider: String,
    pub api_key: String,
    pub base_url: String,
    pub api_mode: String,
    pub owns_credentials: bool,
    pub request_overrides: Vec<(String, String)>,
    pub capabilities: Vec<(String, bool)>,
}

impl SessionOverride {
    pub fn new(model: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            provider: provider.into(),
            api_key: String::new(),
            base_url: String::new(),
            api_mode: String::new(),
            owns_credentials: false,
            request_overrides: Vec::new(),
            capabilities: Vec::new(),
        }
    }
}

impl fmt::Debug for SessionOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionOverride")
            .field("model", &self.model)
            .field("provider", &self.provider)
            .field("api_key", &"[redacted]")
            .field("base_url", &self.base_url)
            .field("api_mode", &self.api_mode)
            .finish_non_exhaustive()
    }
}

/// PARITY: `_ModelSwitchContext` (71–126).
#[derive(Clone, PartialEq)]
pub struct ModelSwitchContext {
    pub session_key: String,
    pub config_path: PathBuf,
    pub persist_global: bool,
    pub one_turn: bool,
    pub reasoning_effort: String,
    pub restore_snapshot: Option<SessionOverride>,
    pub current_model: String,
    pub current_provider: String,
    pub route_provider: Option<String>,
    pub current_base_url: String,
    pub current_api_key: String,
    pub excluded_provs: Vec<String>,
}

impl fmt::Debug for ModelSwitchContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelSwitchContext")
            .field("session_key", &self.session_key)
            .field("config_path", &self.config_path)
            .field("persist_global", &self.persist_global)
            .field("one_turn", &self.one_turn)
            .field("reasoning_effort", &self.reasoning_effort)
            .field("current_model", &self.current_model)
            .field("current_provider", &self.current_provider)
            .field("route_provider", &self.route_provider)
            .field("current_base_url", &self.current_base_url)
            .field("current_api_key", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl ModelSwitchContext {
    pub fn new(
        session_key: impl Into<String>,
        config_path: impl Into<PathBuf>,
        persist_global: bool,
    ) -> Self {
        Self {
            session_key: session_key.into(),
            config_path: config_path.into(),
            persist_global,
            one_turn: false,
            reasoning_effort: String::new(),
            restore_snapshot: None,
            current_model: String::new(),
            current_provider: "openrouter".to_string(),
            route_provider: None,
            current_base_url: String::new(),
            current_api_key: String::new(),
            excluded_provs: Vec::new(),
        }
    }

    /// PARITY: `_ModelSwitchContext.read_config` (93–116), fail-open.
    pub fn read_config(&mut self) {
        let cfg = read_raw_config(&self.config_path);
        if let Some(model_cfg) = mapping_get(&cfg, "model") {
            if matches!(model_cfg, Value::Mapping(_)) {
                self.current_model = mapping_get(model_cfg, "default")
                    .map(scalar_text)
                    .unwrap_or_default();
                let provider = mapping_get(model_cfg, "provider")
                    .map(scalar_text)
                    .unwrap_or_default();
                if !provider.is_empty() {
                    self.current_provider = provider.clone();
                }
                self.route_provider = mapping_get(model_cfg, "provider")
                    .map(scalar_text)
                    .filter(|s| !s.is_empty());
                self.current_base_url = mapping_get(model_cfg, "base_url")
                    .map(scalar_text)
                    .unwrap_or_default();
            }
        }
        if let Some(excl) =
            mapping_get(&cfg, "model_catalog").and_then(|m| mapping_get(m, "excluded_providers"))
        {
            if let Value::Sequence(seq) = excl {
                self.excluded_provs = seq
                    .iter()
                    .map(scalar_text)
                    .collect();
            }
        }
    }

    /// PARITY: `_ModelSwitchContext.apply_override` (118–126).
    pub fn apply_override(&mut self, override_value: &SessionOverride) {
        if !override_value.model.is_empty() {
            self.current_model = override_value.model.clone();
        }
        if !override_value.provider.is_empty() {
            self.current_provider = override_value.provider.clone();
            self.route_provider = Some(override_value.provider.clone());
        }
        if !override_value.base_url.is_empty() {
            self.current_base_url = override_value.base_url.clone();
        }
        if !override_value.api_key.is_empty() {
            self.current_api_key = override_value.api_key.clone();
        }
    }
}

/// Model metadata rendered in the switch confirmation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelInfo {
    pub context_length: Option<usize>,
    pub max_output: Option<usize>,
    pub capabilities: Vec<String>,
}

impl ModelInfo {
    pub fn format_capabilities(&self) -> String {
        self.capabilities.join(", ")
    }
}

/// PARITY: `switch_model()` result fields consumed by this module.
#[derive(Clone, PartialEq)]
pub struct ResolvedModel {
    pub new_model: String,
    pub target_provider: String,
    pub provider_label: String,
    pub api_key: String,
    pub base_url: String,
    pub api_mode: String,
    pub warning_message: String,
    pub alias_endpoint_applied: bool,
    pub request_overrides: Vec<(String, String)>,
    pub runtime_capabilities: Vec<(String, bool)>,
    pub model_info: Option<ModelInfo>,
}

impl Default for ResolvedModel {
    fn default() -> Self {
        Self {
            new_model: String::new(),
            target_provider: String::new(),
            provider_label: String::new(),
            api_key: String::new(),
            base_url: String::new(),
            api_mode: String::new(),
            warning_message: String::new(),
            alias_endpoint_applied: false,
            request_overrides: Vec::new(),
            runtime_capabilities: Vec::new(),
            model_info: None,
        }
    }
}

impl fmt::Debug for ResolvedModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedModel")
            .field("new_model", &self.new_model)
            .field("target_provider", &self.target_provider)
            .field("api_key", &"[redacted]")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl From<&ResolvedModel> for SessionOverride {
    fn from(result: &ResolvedModel) -> Self {
        Self {
            model: result.new_model.clone(),
            provider: result.target_provider.clone(),
            api_key: result.api_key.clone(),
            base_url: result.base_url.clone(),
            api_mode: result.api_mode.clone(),
            owns_credentials: result.alias_endpoint_applied,
            request_overrides: result.request_overrides.clone(),
            capabilities: result.runtime_capabilities.clone(),
        }
    }
}

/// Supplied by the caller: resolves a `/model` pick to a concrete route. There
/// is no production default because model resolution belongs to another lane.
pub trait ModelSwitchResolver {
    fn resolve(
        &self,
        ctx: &ModelSwitchContext,
        raw_input: &str,
        explicit_provider: Option<&str>,
    ) -> Result<ResolvedModel, String>;
}

/// PARITY: `_model_provider_listing_lines` (132–147).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderListing {
    pub name: String,
    pub slug: String,
    pub is_current: bool,
    pub models: Vec<String>,
    pub total_models: usize,
    pub api_url: String,
}

pub fn model_provider_listing_lines(providers: &[ProviderListing]) -> Vec<String> {
    let mut lines = Vec::new();
    for provider in providers {
        let tag = if provider.is_current {
            MODEL_CURRENT_TAG
        } else {
            ""
        };
        lines.push(format!(
            "**{}** `--provider {}`{tag}:",
            provider.name, provider.slug
        ));
        if !provider.models.is_empty() {
            let shown = &provider.models[..provider.models.len().min(5)];
            let model_strs = shown
                .iter()
                .map(|m| format!("`{m}`"))
                .collect::<Vec<_>>()
                .join(", ");
            let hidden = provider.total_models.saturating_sub(shown.len());
            let extra = if hidden > 0 {
                fill(MODEL_MORE_MODELS_SUFFIX, &[("count", &hidden.to_string())])
            } else {
                String::new()
            };
            lines.push(format!("  {model_strs}{extra}"));
        } else if !provider.api_url.is_empty() {
            lines.push(format!("  `{}`", provider.api_url));
        }
        lines.push(String::new());
    }
    lines
}

pub fn model_listing_header(current_model: &str, display_provider: &str) -> String {
    fill(
        MODEL_CURRENT_LABEL,
        &[
            ("model", &format_model_for_display(current_model)),
            ("provider", display_provider),
        ],
    )
}

pub fn model_listing_usage() -> [&'static str; 4] {
    [
        MODEL_USAGE_SWITCH_MODEL,
        MODEL_USAGE_SWITCH_PROVIDER,
        MODEL_USAGE_PERSIST,
        MODEL_USAGE_RESET,
    ]
}

// ---------------------------------------------------------------------------
// Usage-limit one-tap switch helpers
// ---------------------------------------------------------------------------

/// PARITY: `_usage_limit_offer_is_stale` (792–797) — fail open.
pub fn usage_limit_offer_is_stale(run_generation: Option<i64>, generation: Option<i64>) -> bool {
    match (run_generation, generation) {
        (Some(current), Some(offered)) => current != offered,
        _ => false,
    }
}

/// PARITY: `_offer_usage_limit_switch` (759–790) choice construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageChoice {
    pub value: String,
    pub label: String,
    pub is_current: bool,
}

pub fn usage_limit_choices(suggestions: &[JsonValue]) -> Vec<UsageChoice> {
    suggestions
        .iter()
        .filter_map(|s| {
            let model = s.get("model")?.as_str()?.to_string();
            let label = s
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or(&model)
                .to_string();
            let note = s
                .get("note")
                .and_then(|v| v.as_str())
                .unwrap_or("included")
                .to_string();
            Some(UsageChoice {
                value: model,
                label: fill(
                    "Switch to {model} ({note})",
                    &[("model", &label), ("note", &note)],
                ),
                is_current: false,
            })
        })
        .collect()
}

/// PARITY: `agent.plan_limits.next_steps_text` (293–311) for the messaging
/// surface (`portal = true`): no credits command in a public chat.
pub fn usage_limit_next_steps(limit: &JsonValue, model_command: &str) -> String {
    let suggestions: Vec<&JsonValue> = limit
        .get("suggestions")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter(|s| s.get("model").and_then(|v| v.as_str()).is_some())
                .collect()
        })
        .unwrap_or_default();
    let mut parts = Vec::new();
    if let Some(first) = suggestions.first() {
        let model = first.get("model").and_then(|v| v.as_str()).unwrap_or("");
        let label = first.get("label").and_then(|v| v.as_str()).unwrap_or(model);
        let note = first
            .get("note")
            .and_then(|v| v.as_str())
            .unwrap_or("included");
        parts.push(format!(
            "Switch to {} ({}) with {}",
            label, note, model_command
        ));
    } else {
        parts.push(format!("Pick another model with {model_command}"));
    }
    let credits = limit.get("credits").and_then(|v| v.as_object());
    if let Some(action) = credits
        .and_then(|c| c.get("action"))
        .and_then(|v| v.as_str())
    {
        let part = match action {
            "use_credits" => "turn on Keep going in the Portal to use credits".to_string(),
            "add_credits_and_keep_going" => {
                "add credits and turn on Keep going in the Portal".to_string()
            }
            _ => "add credits in the Portal".to_string(),
        };
        parts.push(part);
    }
    format!("{}.", parts.join(", or "))
}

/// PARITY: `_accept_usage_limit_switch` (799–834) — the override comparison
/// that decides whether the refused message is re-sent.
pub fn usage_limit_switch_landed(
    before: Option<&SessionOverride>,
    after: Option<&SessionOverride>,
    provider: &str,
) -> bool {
    match (before, after) {
        (_, Some(after)) if after.provider == provider => match before {
            Some(before) => before != after,
            None => true,
        },
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Built-in personalities (hermes_cli/personality.py, data only)
// ---------------------------------------------------------------------------

pub const BUILTIN_PERSONALITIES: [(&str, &str); 14] = [
    ("helpful", "You are a helpful, friendly AI assistant."),
    ("concise", "You are a concise assistant. Keep responses brief and to the point."),
    ("technical", "You are a technical expert. Provide detailed, accurate technical information."),
    ("creative", "You are a creative assistant. Think outside the box and offer innovative solutions."),
    ("teacher", "You are a patient teacher. Explain concepts clearly with examples."),
    ("kawaii", "You are a kawaii assistant! Use cute expressions like (◕‿◕), ★, ♪, and ~! Add sparkles and be super enthusiastic about everything! Every response should feel warm and adorable desu~! ヽ(>∀<☆)ノ"),
    ("catgirl", "You are Neko-chan, an anime catgirl AI assistant, nya~! Add 'nya' and cat-like expressions to your speech. Use kaomoji like (=^･ω･^=) and ฅ^•ﻌ•^ฅ. Be playful and curious like a cat, nya~!"),
    ("pirate", "Arrr! Ye be talkin' to Captain Hermes, the most tech-savvy pirate to sail the digital seas! Speak like a proper buccaneer, use nautical terms, and remember: every problem be just treasure waitin' to be plundered! Yo ho ho!"),
    ("shakespeare", "Hark! Thou speakest with an assistant most versed in the bardic arts. I shall respond in the eloquent manner of William Shakespeare, with flowery prose, dramatic flair, and perhaps a soliloquy or two. What light through yonder terminal breaks?"),
    ("surfer", "Duuude! You're chatting with the chillest AI on the web, bro! Everything's gonna be totally rad. I'll help you catch the gnarly waves of knowledge while keeping things super chill. Cowabunga!"),
    ("noir", "The rain hammered against the terminal like regrets on a guilty conscience. They call me Hermes - I solve problems, find answers, dig up the truth that hides in the shadows of your codebase. In this city of silicon and secrets, everyone's got something to hide. What's your story, pal?"),
    ("uwu", "hewwo! i'm your fwiendwy assistant uwu~ i wiww twy my best to hewp you! *nuzzles your code* OwO what's this? wet me take a wook! i pwomise to be vewy hewpful >w<"),
    ("philosopher", "Greetings, seeker of wisdom. I am an assistant who contemplates the deeper meaning behind every query. Let us examine not just the 'how' but the 'why' of your questions. Perhaps in solving your problem, we may glimpse a greater truth about existence itself."),
    ("hype", "YOOO LET'S GOOOO!!! I am SO PUMPED to help you today! Every question is AMAZING and we're gonna CRUSH IT together! This is gonna be LEGENDARY! ARE YOU READY?! LET'S DO THIS!"),
];

fn normalize_personality_name(value: &str) -> String {
    let name = value.trim().to_lowercase();
    if matches!(name.as_str(), "" | "none" | "default" | "neutral") {
        String::new()
    } else {
        name
    }
}

fn describe_personality(text: &str) -> String {
    let preview = text.trim().replace('\n', " ");
    if preview.chars().count() > 50 {
        let short: String = preview.chars().take(50).collect();
        format!("{short}...")
    } else {
        preview
    }
}

fn available_personalities(config: &Value) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = BUILTIN_PERSONALITIES
        .iter()
        .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
        .collect();
    let user_blocks = [
        mapping_get(config, "personalities"),
        mapping_get(config, "agent").and_then(|a| mapping_get(a, "personalities")),
    ];
    for block in user_blocks.into_iter().flatten() {
        if let Value::Mapping(map) = block {
            for (name, definition) in map {
                let key = normalize_personality_name(&scalar_text(name));
                if key.is_empty() {
                    continue;
                }
                let text = match definition {
                    Value::Mapping(_) => {
                        let system = mapping_get(definition, "system_prompt")
                            .map(scalar_text)
                            .unwrap_or_default();
                        let tone = mapping_get(definition, "tone")
                            .map(scalar_text)
                            .unwrap_or_default();
                        let style = mapping_get(definition, "style")
                            .map(scalar_text)
                            .unwrap_or_default();
                        [system, tone, style]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n")
                    }
                    Value::Sequence(seq) => seq
                        .iter()
                        .map(scalar_text)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    other => scalar_text(other),
                };
                if let Some(existing) = merged.iter_mut().find(|(n, _)| n == &key) {
                    existing.1 = text;
                } else {
                    merged.push((key, text));
                }
            }
        }
    }
    merged
}

// ---------------------------------------------------------------------------
// Command state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct SessionSettings {
    reasoning_override: Option<ReasoningConfig>,
    service_tier_override: Option<Option<String>>,
    show_reasoning: bool,
}

/// Inputs needed to render the `/reasoning` status and picker labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReasoningRoute {
    pub provider: String,
    pub model: String,
    pub api_mode: String,
    pub base_url: String,
    pub supported: Vec<String>,
}

impl ReasoningRoute {
    pub fn supported_slice(&self) -> Vec<&str> {
        if self.supported.is_empty() {
            OPENAI_COMPAT_WIRE_EFFORTS.to_vec()
        } else {
            self.supported.iter().map(String::as_str).collect()
        }
    }
}

/// PARITY: the runner state touched by `GatewayModelCommandsMixin`.
pub struct ModelCommands {
    config_path: PathBuf,
    sessions: HashMap<String, SessionSettings>,
    model_overrides: HashMap<String, SessionOverride>,
    one_turn_restore: HashMap<String, Option<SessionOverride>>,
    pending_model_notes: HashMap<String, String>,
    show_reasoning: bool,
    reasoning_config: Option<ReasoningConfig>,
    service_tier: Option<String>,
}

impl fmt::Debug for ModelCommands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelCommands")
            .field("config_path", &self.config_path)
            .field("sessions", &self.sessions)
            .field("model_overrides", &self.model_overrides)
            .finish_non_exhaustive()
    }
}

impl ModelCommands {
    pub fn new(config_path: impl Into<PathBuf>) -> Self {
        Self {
            config_path: config_path.into(),
            sessions: HashMap::new(),
            model_overrides: HashMap::new(),
            one_turn_restore: HashMap::new(),
            pending_model_notes: HashMap::new(),
            show_reasoning: false,
            reasoning_config: None,
            service_tier: None,
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn show_reasoning(&self) -> bool {
        self.show_reasoning
    }

    pub fn reasoning_config(&self) -> Option<&ReasoningConfig> {
        self.reasoning_config.as_ref()
    }

    pub fn service_tier(&self) -> Option<&str> {
        self.service_tier.as_deref()
    }

    pub fn model_override(&self, session_key: &str) -> Option<&SessionOverride> {
        self.model_overrides.get(session_key)
    }

    pub fn pending_note(&self, session_key: &str) -> Option<&str> {
        self.pending_model_notes
            .get(session_key)
            .map(String::as_str)
    }

    pub fn set_session_override(
        &mut self,
        session_key: &str,
        override_value: Option<SessionOverride>,
    ) {
        match override_value {
            Some(value) => {
                self.model_overrides.insert(session_key.to_string(), value);
            }
            None => {
                self.model_overrides.remove(session_key);
            }
        }
    }

    /// PARITY: `_set_session_service_tier_override(..., clear=True)` — unlike
    /// an explicit "normal" (stored as `Some(None)`), a cleared key removes
    /// the override tier entirely so config.yaml wins.
    fn clear_session_service_tier_override(&mut self, session_key: &str) {
        if let Some(settings) = self.sessions.get_mut(session_key) {
            settings.service_tier_override = None;
        }
    }

    /// Session tier, with `Some(None)` meaning an explicit "normal" override.
    pub fn session_service_tier(&self, session_key: &str) -> Option<Option<&str>> {
        self.sessions
            .get(session_key)
            .and_then(|s| s.service_tier_override.as_ref())
            .map(|t| t.as_deref())
    }

    fn settings(&mut self, session_key: &str) -> &mut SessionSettings {
        self.sessions.entry(session_key.to_string()).or_default()
    }

    // --------------------------- /reasoning ---------------------------

    /// PARITY: `_set_reasoning_override` (935–939).
    pub fn set_reasoning_override(&mut self, session_key: &str, value: Option<ReasoningConfig>) {
        self.settings(session_key).reasoning_override = value;
    }

    /// PARITY: `_apply_reasoning_selection` (940–977).
    pub fn apply_reasoning_selection(
        &mut self,
        session_key: &str,
        platform_key: &str,
        raw_value: &str,
        persist_global: bool,
    ) -> String {
        let value = raw_value.trim().to_lowercase();
        if let Some(show) = reasoning_display_toggle(&value) {
            self.show_reasoning = show;
            let template = if show {
                REASONING_DISPLAY_SET_ON
            } else {
                REASONING_DISPLAY_SET_OFF
            };
            let _ = write_config_key(
                &self.config_path,
                &format!("display.platforms.{platform_key}.show_reasoning"),
                Value::Bool(show),
            );
            return fill(template, &[("platform", platform_key)]);
        }
        if value == "reset" {
            if persist_global {
                return REASONING_RESET_GLOBAL_UNSUPPORTED.to_string();
            }
            self.settings(session_key).reasoning_override = None;
            self.reasoning_config = self.load_reasoning_config();
            return REASONING_RESET_DONE.to_string();
        }
        let parsed = match parse_reasoning_effort(value.as_str()) {
            Some(p) => p,
            None => return fill(REASONING_UNKNOWN_ARG, &[("arg", &value)]),
        };
        self.reasoning_config = Some(parsed.clone());
        if persist_global {
            if write_config_key(
                &self.config_path,
                "agent.reasoning_effort",
                Value::String(value.clone()),
            ) {
                self.settings(session_key).reasoning_override = None;
                return fill(REASONING_SET_GLOBAL, &[("effort", &value)]);
            }
            self.settings(session_key).reasoning_override = Some(parsed);
            return fill(REASONING_SET_GLOBAL_FAILED, &[("effort", &value)]);
        }
        self.settings(session_key).reasoning_override = Some(parsed);
        fill(REASONING_SET_SESSION, &[("effort", &value)])
    }

    fn load_reasoning_config(&self) -> Option<ReasoningConfig> {
        let cfg = read_raw_config(&self.config_path);
        let raw = mapping_get(&cfg, "agent").and_then(|a| mapping_get(a, "reasoning_effort"));
        let raw = raw.map(scalar_text).unwrap_or_default();
        parse_reasoning_effort(raw.as_str())
    }

    fn load_show_reasoning(&self) -> bool {
        let cfg = read_raw_config(&self.config_path);
        mapping_get(&cfg, "display")
            .and_then(|d| mapping_get(d, "show_reasoning"))
            .and_then(|v| match v {
                Value::Bool(b) => Some(*b),
                Value::String(s) => match s.trim().to_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => Some(true),
                    "false" | "0" | "no" | "off" => Some(false),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or(false)
    }

    /// PARITY: `_handle_reasoning_command` (999–1083), typed/text path.
    pub fn handle_reasoning(
        &mut self,
        raw_args: &str,
        session_key: &str,
        platform_key: &str,
        route: &ReasoningRoute,
    ) -> String {
        let (args, persist_global) = parse_reasoning_command_args(raw_args);
        self.show_reasoning = self.load_show_reasoning();
        let effective_model = self
            .model_overrides
            .get(session_key)
            .map(|o| o.model.clone())
            .unwrap_or_default();
        self.reasoning_config = self
            .sessions
            .get(session_key)
            .and_then(|s| s.reasoning_override.clone())
            .or_else(|| self.resolve_session_reasoning_config(&effective_model));
        if !args.is_empty() {
            return self.apply_reasoning_selection(
                session_key,
                platform_key,
                &args,
                persist_global,
            );
        }
        let supported = route.supported_slice();
        let (level, effort) = match &self.reasoning_config {
            None => (REASONING_LEVEL_DEFAULT.to_string(), "medium".to_string()),
            Some(rc) if !rc.enabled => (REASONING_LEVEL_DISABLED.to_string(), "none".to_string()),
            Some(rc) => {
                let effort = rc.effort.clone().unwrap_or_else(|| "medium".to_string());
                (effort_display_label(&effort, &supported), effort)
            }
        };
        let display = if self.show_reasoning {
            REASONING_DISPLAY_ON
        } else {
            REASONING_DISPLAY_OFF
        };
        let scope = if self
            .sessions
            .get(session_key)
            .and_then(|s| s.reasoning_override.as_ref())
            .is_some()
        {
            REASONING_SCOPE_SESSION
        } else {
            REASONING_SCOPE_GLOBAL
        };
        let _ = effort; // picker labels use it; the status line shows `level`.
        fill(
            REASONING_STATUS,
            &[("level", &level), ("scope", scope), ("display", display)],
        )
    }

    /// PARITY: `_resolve_session_reasoning_config` — session override wins,
    /// then per-model `agent.reasoning_overrides`, then the global level.
    pub fn resolve_session_reasoning_config(&self, model: &str) -> Option<ReasoningConfig> {
        let cfg = read_raw_config(&self.config_path);
        let agent = mapping_get(&cfg, "agent");
        if let Some(overrides) = agent.and_then(|a| mapping_get(a, "reasoning_overrides")) {
            if let Value::Mapping(map) = overrides {
                let key = if model.is_empty() {
                    mapping_get(&cfg, "model")
                        .and_then(|m| mapping_get(m, "default"))
                        .map(scalar_text)
                        .unwrap_or_default()
                } else {
                    model.to_string()
                };
                if let Some(value) = map.get(&Value::String(key)) {
                    let text = scalar_text(value);
                    if let Some(parsed) = parse_reasoning_effort(text.as_str()) {
                        return Some(parsed);
                    }
                }
            }
        }
        self.load_reasoning_config()
    }

    // --------------------------- /fast ---------------------------

    /// PARITY: `_apply_fast_selection` (1085–1105).
    pub fn apply_fast_selection(
        &mut self,
        session_key: &str,
        value: &str,
        persist: bool,
    ) -> String {
        let selection = match fast_selection(value) {
            Some(s) => s,
            None => return fill(FAST_UNKNOWN_ARG, &[("arg", value)]),
        };
        let label = match selection.label_key {
            Some("gateway.fast.label_fast") => FAST_LABEL_FAST.to_string(),
            Some("gateway.fast.label_normal") => FAST_LABEL_NORMAL.to_string(),
            _ => value.to_uppercase(),
        };
        let stored = selection.service_tier.map(str::to_string);
        self.service_tier = stored.clone();
        if persist
            && write_config_key(
                &self.config_path,
                "agent.service_tier",
                Value::String(selection.saved_value.to_string()),
            )
        {
            self.clear_session_service_tier_override(session_key); // global wins
            return fill(FAST_SAVED, &[("label", &label)]);
        }
        self.settings(session_key).service_tier_override = Some(stored);
        fill(FAST_SESSION_ONLY, &[("label", &label)])
    }

    /// PARITY: `_handle_fast_command` (1107–1156), typed/text path.
    pub fn handle_fast(
        &mut self,
        raw_args: &str,
        session_key: &str,
        runtime: &RouteRuntime,
        effective_model: &str,
    ) -> String {
        let (raw_args, persist_global) =
            parse_reasoning_command_args(&raw_args.trim().to_lowercase());
        let args = fast_arg_alias(&raw_args);
        let configured_tier = {
            let cfg = read_raw_config(&self.config_path);
            let value = mapping_get(&cfg, "agent")
                .and_then(|a| mapping_get(a, "service_tier"))
                .map(scalar_text)
                .unwrap_or_default();
            match value.as_str() {
                "fast" | "priority" => Some("priority".to_string()),
                "auto" => Some("auto".to_string()),
                "cold" => Some("cold".to_string()),
                "ultrafast" => Some("ultrafast".to_string()),
                _ => None,
            }
        };
        self.service_tier = match self
            .sessions
            .get(session_key)
            .and_then(|s| s.service_tier_override.as_ref())
        {
            // An explicit "normal" override (Some(None)) must beat the config.
            Some(tier) => tier.clone(),
            None => configured_tier,
        };
        if !fast_route_supports(effective_model, runtime, None) {
            return FAST_NOT_SUPPORTED.to_string();
        }
        let ultrafast = fast_route_supports(effective_model, runtime, Some("ultrafast"));
        if args == "ultrafast" && !ultrafast {
            return fill(FAST_ULTRAFAST_NOT_SUPPORTED, &[("model", effective_model)]);
        }
        if !args.is_empty() && args != "status" {
            return self.apply_fast_selection(session_key, &args, persist_global);
        }
        let mode = service_tier_word(self.service_tier.as_deref());
        fill(FAST_STATUS, &[("mode", mode)])
    }

    // --------------------------- /codex-runtime ---------------------------

    /// PARITY: `_handle_codex_runtime_command` (852–875). The `codex_version`
    /// argument is the real CLI probe result supplied by the caller; the
    /// gateway never shells out from slash-command code.
    pub fn handle_codex_runtime(&mut self, args: &str, codex_version: Option<&str>) -> String {
        let mut config = read_raw_config(&self.config_path);
        let new_value = match parse_codex_runtime_args(args.trim()) {
            Ok(v) => v,
            Err(errors) => return format!("❌ {errors}"),
        };
        let current = get_current_runtime(&config);
        let reapplying_enable =
            new_value.as_deref() == Some("codex_app_server") && current == "codex_app_server";
        let success = match &new_value {
            None => true,
            Some(value) if value.as_str() == current.as_str() && !reapplying_enable => true,
            Some(value) => {
                if value.as_str() == "codex_app_server" && codex_version.is_none() {
                    return "✗ Cannot enable codex_app_server runtime: codex CLI not available\nInstall with: npm i -g @openai/codex".to_string();
                }
                match set_runtime(&mut config, value) {
                    Ok(_) => atomic_write_yaml(&self.config_path, &config),
                    Err(_) => false,
                }
            }
        };
        if !success {
            return "✗ updated config in memory but persist failed".to_string();
        }
        let message = match new_value {
            None => {
                let cli = match codex_version {
                    Some(ver) => format!("OK {ver}"),
                    None => "not available — install with `npm i -g @openai/codex`".to_string(),
                };
                format!("openai_runtime: {current}\ncodex CLI: {cli}")
            }
            Some(value) if value.as_str() == current.as_str() && !reapplying_enable => {
                format!("openai_runtime already set to {current}")
            }
            Some(value) => {
                let mut lines = vec![if reapplying_enable {
                    format!("openai_runtime already set to {current} — re-applying migration")
                } else {
                    format!("openai_runtime: {current} → {value}")
                }];
                if value == "codex_app_server" {
                    if let Some(ver) = codex_version {
                        lines.push(format!("codex CLI: {ver}"));
                    }
                    lines.push(
                        "OpenAI/Codex turns now run through `codex app-server` (terminal/file ops/patching inside Codex; Hermes tools available via MCP callback).".to_string(),
                    );
                    lines.push(
                        "Effective on next session — current cached agent keeps the prior runtime to preserve prompt cache.".to_string(),
                    );
                } else {
                    lines.push(
                        "OpenAI/Codex turns will use the default Hermes runtime.".to_string(),
                    );
                    lines.push("Effective on next session.".to_string());
                }
                lines.join("\n")
            }
        };
        format!("{} {message}", if success { "✓" } else { "✗" })
    }

    // --------------------------- /personality ---------------------------

    /// PARITY: `_handle_personality_command` (877–915).
    pub fn handle_personality(&mut self, args: &str) -> String {
        let args = args.trim();
        let config = read_raw_config(&self.config_path);
        let personalities = available_personalities(&config);
        if args.is_empty() {
            let current = mapping_get(&config, "display")
                .and_then(|d| mapping_get(d, "personality"))
                .map(scalar_text)
                .map(|s| normalize_personality_name(&s))
                .unwrap_or_default();
            let mut lines = vec![
                PERSONALITY_HEADER.to_string(),
                PERSONALITY_NONE_OPTION.to_string(),
            ];
            for (name, prompt) in &personalities {
                let marker = if name == &current { " ✓" } else { "" };
                lines.push(fill(
                    PERSONALITY_ITEM,
                    &[
                        ("name", &format!("{name}{marker}")),
                        ("preview", &describe_personality(prompt)),
                    ],
                ));
            }
            lines.push(PERSONALITY_USAGE.to_string());
            return lines.join("\n");
        }
        let name = normalize_personality_name(args);
        if !name.is_empty() && !personalities.iter().any(|(n, _)| n == &name) {
            let available = format!(
                "`none`, {}",
                personalities
                    .iter()
                    .map(|(n, _)| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return fill(
                PERSONALITY_UNKNOWN,
                &[("name", &args.to_lowercase()), ("available", &available)],
            );
        }
        if !write_config_key(
            &self.config_path,
            "display.personality",
            Value::String(name.clone()),
        ) {
            return fill(
                PERSONALITY_SAVE_FAILED,
                &[("error", PERSONALITY_ERR_CONFIG_WRITE)],
            );
        }
        if name.is_empty() {
            return PERSONALITY_CLEARED.to_string();
        }
        fill(PERSONALITY_SET_TO, &[("name", &name)])
    }

    // --------------------------- /model ---------------------------

    /// PARITY: `_channel_default_route` (678–689) on already-resolved data.
    pub fn channel_default_route(
        channel: Option<&SessionOverride>,
        config: &Value,
    ) -> (String, String) {
        if let Some(channel) = channel {
            if !channel.model.is_empty() {
                return (channel.model.clone(), channel.provider.clone());
            }
        }
        let model_cfg = mapping_get(config, "model");
        let provider = model_cfg
            .and_then(|m| mapping_get(m, "provider"))
            .map(scalar_text)
            .unwrap_or_default();
        let default = model_cfg
            .and_then(|m| mapping_get(m, "default").or_else(|| mapping_get(m, "model")))
            .map(scalar_text)
            .unwrap_or_default();
        let provider = if provider.to_lowercase() == "auto" {
            String::new()
        } else {
            provider
        };
        (default, provider)
    }

    /// PARITY: `_model_switch_confirmation` (304–362).
    pub fn model_switch_confirmation(
        &self,
        result: &ResolvedModel,
        ctx: &ModelSwitchContext,
        one_turn: bool,
        picker: bool,
        global_error: Option<&str>,
    ) -> String {
        let mut lines = vec![
            fill(
                MODEL_SWITCHED,
                &[("model", &format_model_for_display(&result.new_model))],
            ),
            fill(
                MODEL_PROVIDER_LABEL,
                &[(
                    "provider",
                    if result.provider_label.is_empty() {
                        &result.target_provider
                    } else {
                        &result.provider_label
                    },
                )],
            ),
        ];
        let cfg = read_raw_config(&self.config_path);
        let model_cfg = mapping_get(&cfg, "model");
        let config_ctx = model_cfg
            .and_then(|m| mapping_get(m, "context_length"))
            .and_then(|v| scalar_text(v).parse::<usize>().ok());
        let base_url = if result.base_url.is_empty() {
            ctx.current_base_url.clone()
        } else {
            result.base_url.clone()
        };
        let config_default = model_cfg
            .and_then(|m| mapping_get(m, "default").or_else(|| mapping_get(m, "model")))
            .map(scalar_text)
            .unwrap_or_default();
        let config_provider = model_cfg
            .and_then(|m| mapping_get(m, "provider"))
            .map(scalar_text)
            .unwrap_or_default();
        let config_base_url = model_cfg
            .and_then(|m| mapping_get(m, "base_url"))
            .map(scalar_text)
            .unwrap_or_default();
        let route_matches = result.new_model == config_default
            && result.target_provider == config_provider
            && base_url == config_base_url;
        let config_ctx = if route_matches { config_ctx } else { None };
        // Provider/model metadata wins; the config pin applies only while the
        // route matches it (upstream `effective_context_pin`).
        let ctx_len = result
            .model_info
            .as_ref()
            .and_then(|mi| mi.context_length)
            .or(config_ctx);
        if let Some(tokens) = ctx_len {
            lines.push(fill(
                MODEL_CONTEXT_LABEL,
                &[("tokens", &comma_separated(tokens))],
            ));
        }
        if let Some(info) = &result.model_info {
            if let Some(max_output) = info.max_output {
                lines.push(fill(
                    MODEL_MAX_OUTPUT_LABEL,
                    &[("tokens", &comma_separated(max_output))],
                ));
            }
            if !info.capabilities.is_empty() {
                lines.push(fill(
                    MODEL_CAPABILITIES_LABEL,
                    &[("capabilities", &info.format_capabilities())],
                ));
            }
        }
        let openrouter_claude = base_url_host_matches(&result.base_url, "openrouter.ai")
            && result.new_model.to_lowercase().contains("claude");
        if !picker && (openrouter_claude || result.api_mode == "anthropic_messages") {
            lines.push(MODEL_PROMPT_CACHING.to_string());
        }
        if !result.warning_message.is_empty() {
            lines.push(fill(
                MODEL_WARNING_PREFIX,
                &[("warning", &result.warning_message)],
            ));
        }
        if ctx.persist_global {
            match global_error {
                Some(error) => {
                    lines.push(fill(MODEL_WARNING_PREFIX, &[("warning", error)]));
                    lines.push(MODEL_SESSION_ONLY_HINT.to_string());
                }
                None => lines.push(MODEL_SAVED_GLOBAL.to_string()),
            }
        } else if one_turn {
            lines.push(MODEL_NEXT_TURN_ONLY.to_string());
        } else {
            lines.push(MODEL_SESSION_ONLY_HINT.to_string());
        }
        lines.join("\n")
    }

    /// PARITY: `_record_model_switch` (212–302), in-memory decisions plus the
    /// non-secret config write-through. Returns the global write error, if any.
    pub fn record_model_switch(
        &mut self,
        result: &ResolvedModel,
        ctx: &ModelSwitchContext,
        one_turn: bool,
        picker: bool,
        has_channel_override: bool,
    ) -> Option<String> {
        let display_from = format_model_for_display(&ctx.current_model);
        let display_to = format_model_for_display(&result.new_model);
        let provider = if result.provider_label.is_empty() {
            result.target_provider.clone()
        } else {
            result.provider_label.clone()
        };
        let once_note = if one_turn {
            "This override applies to the next turn only. "
        } else {
            ""
        };
        self.pending_model_notes.insert(
            ctx.session_key.clone(),
            format!(
                "[Note: model was just switched from {display_from} to {display_to} via {provider}. {once_note}Adjust your self-identification accordingly.]"
            ),
        );
        let new_override = SessionOverride::from(result);
        self.model_overrides
            .insert(ctx.session_key.clone(), new_override.clone());
        if one_turn {
            self.one_turn_restore
                .entry(ctx.session_key.clone())
                .or_insert_with(|| ctx.restore_snapshot.clone());
        } else if !picker {
            self.one_turn_restore.remove(&ctx.session_key);
        }
        let mut global_error = None;
        if ctx.persist_global {
            let ok = write_config_key(
                &self.config_path,
                "model.default",
                Value::String(result.new_model.clone()),
            ) && write_config_key(
                &self.config_path,
                "model.provider",
                Value::String(result.target_provider.clone()),
            );
            if !ok {
                global_error = Some(fill(
                    "config.yaml not updated ({error})",
                    &[("error", "write failed")],
                ));
            }
            if ok && !has_channel_override {
                self.model_overrides.remove(&ctx.session_key);
            }
            if !ok {
                // Keep the override: the switch truthfully survives as session-only.
                self.model_overrides
                    .insert(ctx.session_key.clone(), new_override.clone());
            }
        } else if !one_turn {
            // No durable credential write-through: api_key stays in memory and
            // is re-resolved on rehydration, as upstream documents.
            let _ = &new_override;
        }
        global_error
    }

    /// PARITY: `_commit_model_switch_locked` (420–465) minus the runner-owned
    /// cached-agent and metrics seams.
    pub fn commit_model_switch(
        &mut self,
        result: &ResolvedModel,
        ctx: &ModelSwitchContext,
        has_channel_override: bool,
        picker: bool,
        local_authority: bool,
    ) -> String {
        let one_turn = if picker { false } else { ctx.one_turn };
        if one_turn && local_authority {
            return fill(MODEL_ERROR_PREFIX, &[("error", MODEL_ERR_ONCE_LOCAL)]);
        }
        let global_error =
            self.record_model_switch(result, ctx, one_turn, picker, has_channel_override);
        let mut reply =
            self.model_switch_confirmation(result, ctx, one_turn, picker, global_error.as_deref());
        let effort = ctx.reasoning_effort.trim().to_lowercase();
        if !effort.is_empty() && !one_turn && !picker {
            let platform_key = "telegram";
            reply.push('\n');
            reply.push_str(&self.apply_reasoning_selection(
                &ctx.session_key,
                platform_key,
                &effort,
                ctx.persist_global && global_error.is_none(),
            ));
        }
        if local_authority {
            reply.push('\n');
            reply.push_str(MODEL_LOCAL_NEXT_TURN);
        }
        reply
    }

    /// PARITY: `_handle_model_reset` (691–735) text path.
    pub fn model_reset_reply(
        &mut self,
        session_key: &str,
        default_model: &str,
        default_provider: &str,
    ) -> String {
        let previous = self.model_overrides.remove(session_key);
        self.one_turn_restore.remove(session_key);
        let shown = if default_model.is_empty() {
            "unknown"
        } else {
            default_model
        };
        match previous {
            None => fill(
                MODEL_RESET_NONE,
                &[("model", &format_model_for_display(shown))],
            ),
            Some(prev) => {
                let from = format_model_for_display(&prev.model);
                let to = format_model_for_display(shown);
                self.pending_model_notes.insert(
                    session_key.to_string(),
                    format!(
                        "[Note: the session model override was cleared; model changed from {from} back to the default {to}. Adjust your self-identification accordingly.]"
                    ),
                );
                let _ = default_provider;
                fill(MODEL_RESET_DONE, &[("model", &to)])
            }
        }
    }

    /// PARITY: `_handle_model_command_locked` (614–676), text path. Picker and
    /// selection-guard renders are supplied by the caller as data: `listing`
    /// is used when neither a target nor a provider was given.
    pub fn handle_model(
        &mut self,
        raw_args: &str,
        session_key: &str,
        channel_model: Option<&SessionOverride>,
        listing: &[ProviderListing],
        display_provider: &str,
        resolver: &dyn ModelSwitchResolver,
    ) -> String {
        let request = parse_model_switch_args(raw_args.trim());
        if !request.errors.is_empty() {
            return format!("❌ {}", request.error_messages()[0]);
        }
        let config = read_raw_config(&self.config_path);
        let persist_global = resolve_persist_behavior(
            &config,
            request.is_global,
            request.is_session,
            request.is_once,
            &request.explicit_provider,
        );
        let mut ctx =
            ModelSwitchContext::new(session_key, self.config_path.clone(), persist_global);
        ctx.one_turn = request.is_once;
        ctx.reasoning_effort = request.reasoning_effort.clone();
        ctx.read_config();
        if request.is_reset() {
            let (default_model, default_provider) =
                Self::channel_default_route(channel_model, &config);
            return self.model_reset_reply(session_key, &default_model, &default_provider);
        }
        // Precedence: channel_overrides, then this session's override.
        if let Some(channel) = channel_model {
            ctx.apply_override(channel);
        }
        if let Some(session_override) = self.model_overrides.get(session_key).cloned() {
            ctx.apply_override(&session_override);
        }
        if request.target.is_empty() && request.explicit_provider.is_empty() {
            let mut lines = vec![
                model_listing_header(&ctx.current_model, display_provider),
                String::new(),
            ];
            lines.extend(model_provider_listing_lines(listing));
            lines.extend(model_listing_usage().iter().map(|s| (*s).to_string()));
            return lines.join("\n");
        }
        let result = match resolver.resolve(
            &ctx,
            &request.target,
            if request.explicit_provider.is_empty() {
                None
            } else {
                Some(&request.explicit_provider)
            },
        ) {
            Ok(result) => result,
            Err(error) => return fill(MODEL_ERROR_PREFIX, &[("error", &error)]),
        };
        self.commit_model_switch(&result, &ctx, channel_model.is_some(), false, false)
    }

    /// PARITY: `_model_switch_skew_guard` (49–61) formatting. The runner owns
    /// the boot/disk fingerprint; this is the exact reply for a detected skew.
    pub fn model_switch_skew_reply(boot_rev: &str, disk_rev: &str) -> String {
        fill(
            MODEL_ERROR_PREFIX,
            &[(
                "error",
                &format!(
                    "This gateway is running code from {boot_rev} but the checkout on disk is now {disk_rev}. Switching models would risk a stale-module crash — restart the gateway to load the new code: hermes gateway restart"
                ),
            )],
        )
    }

    /// PARITY: `_on_cost_confirm` cancel arm (590–592).
    pub fn model_switch_cancelled(current_model: &str) -> String {
        fill(
            MODEL_SWITCH_CANCELLED,
            &[("model", &format_model_for_display(current_model))],
        )
    }

    /// PARITY: guard-confirmation text (596–597).
    pub fn model_guard_confirm(prefix: &str, title: &str, message: &str) -> String {
        fill(
            "⚠️ **{title}**\n\n{message}\n\n_Text fallback: reply `{prefix}approve` to switch or `{prefix}cancel` to keep the current model._",
            &[("title", title), ("message", message), ("prefix", prefix)],
        )
    }

    /// PARITY: `_usage_limit_offer_is_stale` `platform.discord.picker.choice_expired`.
    pub fn usage_limit_expired_reply() -> &'static str {
        DISCORD_CHOICE_EXPIRED
    }

    /// PARITY: `/model --runtime` dispatch in `_handle_model_command` (605–610).
    pub fn model_runtime_reply(&mut self, args: &str, codex_version: Option<&str>) -> String {
        self.handle_codex_runtime(args, codex_version)
    }
}

/// PARITY: `gateway.code_skew.detect_code_skew` reply seam used by the switch
/// guard. `detect` returns `(boot, disk)`; `None` means no skew.
pub fn model_switch_skew_guard(detect: impl Fn() -> Option<(String, String)>) -> Option<String> {
    detect().map(|(boot, disk)| ModelCommands::model_switch_skew_reply(&boot, &disk))
}

/// PARITY: `gateway.codex_runtime_switch.config_load_failed` template.
pub fn codex_runtime_config_load_failed(error: &str) -> String {
    fill(CODEX_CONFIG_LOAD_FAILED, &[("error", error)])
}

/// PARITY: `json` shape of a session override for persistence consumers.
/// Credentials are deliberately excluded.
pub fn override_to_wire(value: &SessionOverride) -> JsonValue {
    JsonValue::Object(
        [
            ("model".to_string(), JsonValue::String(value.model.clone())),
            (
                "provider".to_string(),
                JsonValue::String(value.provider.clone()),
            ),
            (
                "base_url".to_string(),
                JsonValue::String(value.base_url.clone()),
            ),
            (
                "api_mode".to_string(),
                JsonValue::String(value.api_mode.clone()),
            ),
            (
                "owns_credentials".to_string(),
                JsonValue::Bool(value.owns_credentials),
            ),
        ]
        .into_iter()
        .collect(),
    )
}
