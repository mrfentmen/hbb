//! Config/env loaders for `GatewayRunner`.
//!
//! PARITY: `gateway/run_config_loaders.py` @ a6d60ed (787 LOC). Upstream
//! behavior tests: `tests/gateway/test_platform_base.py`
//! (`TestGetHumanDelay`), `tests/gateway/test_reasoning_command.py`,
//! `tests/gateway/test_room_allow_silence.py`,
//! `tests/gateway/test_background_process_notifications.py`,
//! `tests/gateway/test_multiplex_busy_input_mode.py`,
//! `tests/gateway/test_gateway_shutdown.py`.
//!
//! LAYERING NOTE: upstream binds these loaders onto `GatewayRunner` and reads
//! process env, the active profile home and the runner's cached profile state.
//! This crate owns none of those, so those values arrive as arguments; the
//! caller resolves the active scope and passes the real inputs. No default
//! substitute for a missing dependency is invented here.
//!
//! Divergences (RULES §2):
//! - Warnings are delivered to a caller-supplied sink instead of the
//!   `gateway.run` logger; their exact key-bearing messages are preserved.
//! - Profile config is read from `<home>/config.yaml` with `serde_yaml`; the
//!   upstream managed overlay / `${VAR}` expansion belongs to the config
//!   backend and is applied by the caller before these loaders run.

use std::path::Path;

use serde_json::{Map, Value};

/// `DEFAULT_HUMAN_DELAY_RANGE_MS` (upstream line 77).
pub const DEFAULT_HUMAN_DELAY_RANGE_MS: (i64, i64) = (800, 2500);

/// Busy-text pacing defaults from `gateway.platforms.base`.
pub const DEFAULT_BUSY_TEXT_DEBOUNCE_SECONDS: f64 = 0.35;
pub const DEFAULT_BUSY_TEXT_HARD_CAP_SECONDS: f64 = 1.0;

/// Timeout defaults from `gateway.restart` / `DEFAULT_CONFIG`.
pub const DEFAULT_RESTART_DRAIN_TIMEOUT: f64 = 0.0;
pub const DEFAULT_SIGNAL_INTERRUPT_GRACE_TIMEOUT: f64 = 1.0;
pub const DEFAULT_POST_INTERRUPT_GRACE_TIMEOUT: f64 = 5.0;

/// `_BUSY_INPUT_MODES` (upstream line 79).
pub const BUSY_INPUT_MODES: [&str; 3] = ["interrupt", "queue", "steer"];

const BACKGROUND_NOTIFICATION_MODES: [&str; 5] = ["concise", "all", "result", "error", "off"];
const DM_CHAT_TYPES: [&str; 4] = ["dm", "private", "direct", ""];
const MACHINERY_DISPLAY_KINDS: [&str; 3] = [
    "internal_notification",
    "process_complete",
    "async_delegation_complete",
];

/// Python `str()` of a config scalar.
fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `cfg_get` (hermes_cli.config): nested lookup, explicit null returned as-is.
pub fn cfg_get<'a>(config: Option<&'a Value>, section: &str, key: &str) -> Option<&'a Value> {
    config
        .and_then(Value::as_object)
        .and_then(|cfg| cfg.get(section))
        .and_then(Value::as_object)
        .and_then(|section| section.get(key))
}

/// `_cfg_str` (upstream lines 138-142): stripped config string, "" when unset.
pub fn cfg_str(config: Option<&Value>, section: &str, key: &str) -> String {
    let Some(value) = cfg_get(config, section, key) else {
        return String::new();
    };
    if matches!(value, Value::Null) || (value.as_str() == Some("")) {
        return String::new();
    }
    py_string(value).trim().to_owned()
}

/// `_env_or_cfg_str` (upstream lines 144-147).
pub fn env_or_cfg_str(
    env: Option<&str>,
    config: Option<&Value>,
    section: &str,
    key: &str,
) -> String {
    let env = env.unwrap_or("").trim();
    if !env.is_empty() {
        return env.to_owned();
    }
    cfg_str(config, section, key)
}

/// `_channel_override_lookup_keys` (gateway.run:2734-2738): chat, thread,
/// parent, de-duplicated, dropping empties.
pub fn channel_override_lookup_keys(
    chat_id: &str,
    thread_id: Option<&str>,
    parent_id: Option<&str>,
) -> Vec<String> {
    let mut keys = Vec::new();
    for key in [Some(chat_id), thread_id, parent_id]
        .into_iter()
        .flatten()
        .filter(|key| !key.is_empty())
    {
        let key = key.to_owned();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// `gateway.config._bool_token` (truthy/falsy string tokens).
pub fn bool_token(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// `_allow_silence_value` (upstream lines 99-106): a real bool as-is, a falsy
/// string token as False, everything else (including quoted "true") as None.
pub fn allow_silence_value(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => match bool_token(s) {
            Some(false) => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A platform block reduced to the two fields the channel policy reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChannelPlatformConfig {
    pub channel_overrides: Map<String, Value>,
    pub allow_silence: Option<bool>,
}

/// `_profile_channel_overrides` (upstream lines 42-74) without the config
/// loader's merge machinery: the nested `platforms.<name>` block supplies the
/// defaults, a top-level `<name>` block wins when it sets `channel_overrides`,
/// and the root block's own keys win for `allow_silence`.
pub fn platform_block_from_config(
    raw: Option<&Value>,
    platform: &str,
) -> Option<ChannelPlatformConfig> {
    let raw = raw?.as_object()?;
    let nested = raw
        .get("platforms")
        .and_then(Value::as_object)
        .and_then(|platforms| platforms.get(platform))
        .and_then(Value::as_object);
    let toplevel = raw.get(platform).and_then(Value::as_object);

    let mut overrides = nested
        .and_then(|block| block.get("channel_overrides"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(toplevel_overrides) = toplevel
        .and_then(|block| block.get("channel_overrides"))
        .and_then(Value::as_object)
    {
        overrides = toplevel_overrides.clone();
    }

    let allow_silence = toplevel
        .and_then(|block| block.get("extra"))
        .and_then(Value::as_object)
        .and_then(|extra| extra.get("allow_silence"))
        .or_else(|| toplevel.and_then(|block| block.get("allow_silence")))
        .or_else(|| nested.and_then(|block| block.get("allow_silence")));
    if nested.is_none() && toplevel.is_none() {
        return None;
    }
    Some(ChannelPlatformConfig {
        channel_overrides: overrides,
        allow_silence: allow_silence_value(allow_silence),
    })
}

/// Read a profile's `config.yaml` (BOM tolerated), fail-open to `None`.
pub fn platform_block_from_file(path: &Path, platform: &str) -> Option<ChannelPlatformConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    let raw: Value = serde_yaml::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    platform_block_from_config(Some(&raw), platform)
}

/// `_effective_allow_silence` (upstream lines 109-128): the first matching
/// override along chat -> thread -> parent decides when it sets the flag;
/// otherwise the platform's own flag applies.
pub fn effective_allow_silence(
    platform_config: Option<&ChannelPlatformConfig>,
    chat_id: &str,
    thread_id: Option<&str>,
    parent_id: Option<&str>,
) -> Option<bool> {
    let config = platform_config?;
    for key in channel_override_lookup_keys(chat_id, thread_id, parent_id) {
        if let Some(entry) = config.channel_overrides.get(&key) {
            let allow = allow_silence_value(entry.get("allow_silence"));
            if allow.is_some() {
                return allow;
            }
            break;
        }
    }
    config.allow_silence
}

/// `gateway.response_filters.is_machinery_display_kind`.
pub fn is_machinery_display_kind(display_kind: Option<&str>) -> bool {
    display_kind.is_some_and(|kind| MACHINERY_DISPLAY_KINDS.contains(&kind))
}

/// `gateway.response_filters.silence_allowed` (upstream lines 352-365).
pub fn silence_allowed(
    display_kind: Option<&str>,
    reply_expected: Option<bool>,
    allow_silence: Option<bool>,
    agent_result: Option<&Value>,
) -> bool {
    if is_machinery_display_kind(display_kind) || reply_expected == Some(false) {
        return true;
    }
    if allow_silence != Some(true) {
        return false;
    }
    let Some(result) = agent_result.and_then(Value::as_object) else {
        return false;
    };
    let unhealthy = ["failed", "partial", "interrupted", "error"]
        .iter()
        .any(|key| result.get(*key).is_some_and(|value| py_truthy(value)));
    !unhealthy && result.get("completed") != Some(&Value::Bool(false))
}

fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `_silence_allowed_for_source` (upstream lines 235-255): suppressed warning
/// notices only relax a shared chat where no explicit room/platform flag exists.
pub fn silence_allowed_for_source(
    display_kind: Option<&str>,
    reply_expected: Option<bool>,
    allow_silence: Option<bool>,
    warning_notice_suppressed: bool,
    chat_type: Option<&str>,
    agent_result: Option<&Value>,
) -> bool {
    if silence_allowed(display_kind, reply_expected, None, agent_result) {
        return true;
    }
    let shared =
        !DM_CHAT_TYPES.contains(&chat_type.unwrap_or("").trim().to_ascii_lowercase().as_str());
    if allow_silence.is_none() && shared && warning_notice_suppressed {
        return silence_allowed(display_kind, reply_expected, Some(true), agent_result);
    }
    silence_allowed(display_kind, reply_expected, allow_silence, agent_result)
}

/// `_busy_modes_from_config` (upstream lines 464-476).
pub fn busy_modes_from_config(
    config: Option<&Value>,
    fallback_input: &str,
    fallback_text: &str,
) -> (String, String) {
    let raw_input = cfg_str(config, "display", "busy_input_mode").to_ascii_lowercase();
    let input_mode = if BUSY_INPUT_MODES.contains(&raw_input.as_str()) {
        raw_input.clone()
    } else {
        fallback_input.to_owned()
    };
    let raw_text = cfg_str(config, "display", "busy_text_mode").to_ascii_lowercase();
    let text_mode = if raw_text == "interrupt" || raw_text == "queue" {
        raw_text
    } else if BUSY_INPUT_MODES.contains(&raw_input.as_str()) {
        if input_mode == "queue" {
            "queue".to_owned()
        } else {
            "interrupt".to_owned()
        }
    } else {
        fallback_text.to_owned()
    };
    (input_mode, text_mode)
}

/// `_load_busy_input_mode` (upstream lines 445-449).
pub fn load_busy_input_mode(env: Option<&str>, config: Option<&Value>) -> String {
    let mode = env_or_cfg_str(env, config, "display", "busy_input_mode").to_ascii_lowercase();
    if mode == "queue" || mode == "steer" {
        mode
    } else {
        "interrupt".to_owned()
    }
}

/// `_load_busy_text_mode` (upstream lines 451-462): an explicit legacy
/// interrupt/queue wins; otherwise follow `busy_input_mode == queue`.
pub fn load_busy_text_mode(env: Option<&str>, config: Option<&Value>, input_mode: &str) -> String {
    let legacy = env_or_cfg_str(env, config, "display", "busy_text_mode").to_ascii_lowercase();
    if legacy == "interrupt" || legacy == "queue" {
        return legacy;
    }
    if input_mode == "queue" {
        "queue".to_owned()
    } else {
        "interrupt".to_owned()
    }
}

/// `_busy_text_timing_from_config` (upstream lines 478-499). Invalid values
/// warn by key and fall back to the default.
pub fn busy_text_timing_from_config(config: Option<&Value>, warn: &dyn Fn(&str)) -> (f64, f64) {
    let mut out = Vec::new();
    for (key, default) in [
        (
            "busy_text_debounce_seconds",
            DEFAULT_BUSY_TEXT_DEBOUNCE_SECONDS,
        ),
        (
            "busy_text_hard_cap_seconds",
            DEFAULT_BUSY_TEXT_HARD_CAP_SECONDS,
        ),
    ] {
        let Some(raw) = cfg_get(config, "display", key) else {
            out.push(default);
            continue;
        };
        if matches!(raw, Value::Null) || raw.as_str() == Some("") {
            out.push(default);
            continue;
        }
        let parsed = py_string(raw)
            .parse::<f64>()
            .ok()
            .filter(|value| *value >= 0.0 && value.is_finite());
        match parsed {
            Some(value) => out.push(value),
            None => {
                warn(&format!(
                    "display.{key}={raw} is not a non-negative number; using {default}"
                ));
                out.push(default);
            }
        }
    }
    (out[0], out[1])
}

/// `_human_delay_from_config` (upstream lines 501-530).
pub fn human_delay_from_config(config: Option<&Value>, warn: &dyn Fn(&str)) -> Option<(i64, i64)> {
    let mode = cfg_str(config, "human_delay", "mode")
        .trim()
        .to_ascii_lowercase();
    if mode == "off" {
        return None;
    }
    let (mut lo, mut hi) = DEFAULT_HUMAN_DELAY_RANGE_MS;
    if mode != "natural" {
        if mode != "custom" {
            warn(&format!(
                "human_delay.mode={mode} is not off/natural/custom; using natural"
            ));
            return DEFAULT_HUMAN_DELAY_RANGE_MS.into();
        }
        let mut bounds = Vec::new();
        for (key, default) in [("min_ms", lo), ("max_ms", hi)] {
            let raw = cfg_get(config, "human_delay", key);
            let value = match raw {
                None | Some(Value::Null) => default,
                Some(Value::String(s)) if s.is_empty() => default,
                Some(value) => py_string(value).parse::<i64>().unwrap_or_else(|_| {
                    warn(&format!(
                        "human_delay.{key}={raw:?} is not a non-negative integer; using {default}"
                    ));
                    default
                }),
            };
            if value < 0 {
                warn(&format!(
                    "human_delay.{key}={value} is not a non-negative integer; using {default}"
                ));
                bounds.push(default);
            } else {
                bounds.push(value);
            }
        }
        lo = bounds[0];
        hi = bounds[1];
        if lo > hi {
            warn(&format!(
                "human_delay.min_ms={lo} exceeds human_delay.max_ms={hi}; using natural range"
            ));
            lo = DEFAULT_HUMAN_DELAY_RANGE_MS.0;
            hi = DEFAULT_HUMAN_DELAY_RANGE_MS.1;
        }
    }
    Some((lo, hi))
}

/// `_parse_reasoning_command_args` (upstream lines 341-353). A minimal shell
/// tokenizer is used; a quote mismatch falls back to whitespace splitting,
/// matching the upstream `shlex.split` fallback.
pub fn parse_reasoning_command_args(raw_args: &str) -> (String, bool) {
    let text = raw_args.trim().replace('—', "--");
    if text.is_empty() {
        return (String::new(), false);
    }
    let tokens =
        shlex_split(&text).unwrap_or_else(|| text.split_whitespace().map(str::to_owned).collect());
    let persist = tokens.iter().any(|token| token == "--global");
    let value = tokens
        .into_iter()
        .filter(|token| token != "--global")
        .collect::<Vec<_>>()
        .join(" ");
    (value.trim().to_ascii_lowercase(), persist)
}

fn shlex_split(text: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut active = false;
    for ch in text.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                active = true;
            }
            None if ch.is_whitespace() => {
                if active {
                    tokens.push(std::mem::take(&mut current));
                    active = false;
                }
            }
            None => {
                current.push(ch);
                active = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if active {
        tokens.push(current);
    }
    Some(tokens)
}

/// `_load_background_notifications_mode` (upstream lines 678-697).
pub fn background_notifications_mode(
    env_mode: Option<&str>,
    config: Option<&Value>,
    warn: &dyn Fn(&str),
) -> String {
    let mut mode = env_mode.unwrap_or("").trim().to_owned();
    if mode.is_empty() {
        if let Some(raw) = cfg_get(config, "display", "background_process_notifications") {
            if raw == &Value::Bool(false) {
                mode = "off".to_owned();
            } else if !matches!(raw, Value::Null) && raw.as_str() != Some("") {
                mode = py_string(raw);
            }
        }
    }
    let mode = mode.trim().to_ascii_lowercase();
    let mode = if mode.is_empty() {
        "concise".to_owned()
    } else {
        mode
    };
    if BACKGROUND_NOTIFICATION_MODES.contains(&mode.as_str()) {
        mode
    } else {
        warn(&format!(
            "Unknown background_process_notifications '{mode}', defaulting to 'concise'"
        ));
        "concise".to_owned()
    }
}

/// `_post_interrupt_grace_timeout` (upstream lines 671-676).
pub fn post_interrupt_grace_timeout(
    signal_initiated_shutdown: bool,
    restart_requested: bool,
    signal_grace: f64,
) -> f64 {
    if signal_initiated_shutdown && !restart_requested {
        signal_grace.max(0.0)
    } else {
        DEFAULT_POST_INTERRUPT_GRACE_TIMEOUT
    }
}
