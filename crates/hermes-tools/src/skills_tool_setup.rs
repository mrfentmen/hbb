//! Skill setup readiness: required env vars, secret capture, and setup notes.
//!
//! PARITY: `tools/skills_tool_setup.py` @ `a6d60ed` (151 LOC, whole module).
//! Split out of `tools.skills_tool` upstream; the live secret-capture slots
//! (`_turn_secret_capture`, `_secret_capture_callback`, `load_env`) stay with
//! the unported `skills_tool` surface and are read lazily at call time there,
//! so this port takes them as explicit seam arguments instead of importing
//! them.
//!
//! DEFERRED SEAMS (each fails exactly like the upstream `except` path):
//! - `agent.terminal_env_registry.provider_flag`: plugin backends declaring
//!   `is_remote`. Until the terminal registry lands, only the built-in table
//!   answers and unknown backends are treated as local (upstream
//!   `except Exception: return False`).
//! - `agent.secret_scope.get_secret`: profile-scoped secret reads under a
//!   multiplexed gateway turn. Until the agent/secret_scope port lands, a
//!   snapshot miss degrades to a plain process-environment read, which is the
//!   upstream behavior outside multiplexing. Under an active multiplex
//!   without scope this is fail-open where upstream raises
//!   `UnscopedSecretError` (fail-closed); the
//!   [`SecretScopeVerdict::Unscoped`] arm already pins the closed behavior
//!   for when the lane lands.
//! - `gateway.session_context.get_session_env`: the in-turn platform flag.
//!   Until the gateway lane lands, only `HERMES_GATEWAY_SESSION` answers.
//! - `gateway.platforms.base.GATEWAY_SECRET_CAPTURE_UNSUPPORTED_MESSAGE`:
//!   the gateway-specific hint. Until the gateway lane lands, the
//!   `display_hermes_home`-based fallback (the upstream `except` text) is used.
//! - `tools.skills_tool._turn_secret_capture` /
//!   `tools.skills_tool._secret_capture_callback`: the live capture slots.
//!   Until `skills_tool` lands there is no registered callback, so capture
//!   returns the missing list (or the gateway hint); inject callbacks through
//!   [`_capture_required_environment_variables_with`] in tests.
//!
//! DIVERGENCE NOTE: Rust closures cannot throw Python-style exceptions, so a
//! failing capture callback reports `Err` (logged, entry kept as missing)
//! and a callback panic propagates instead of being swallowed. Panics are
//! bugs in the caller, not recoverable capture failures.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde_json::{Map, Value};

/// Built-in remote env backends.
///
/// PARITY: `_REMOTE_ENV_BACKENDS` (upstream lines 15-16).
pub const REMOTE_ENV_BACKENDS: [&str; 5] =
    ["docker", "modal", "ssh", "daytona", "vercel_sandbox"];

/// Skill setup-readiness verdict.
///
/// PARITY: `SkillReadinessStatus` (upstream lines 19-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillReadinessStatus {
    Available,
    SetupNeeded,
    Unsupported,
}

impl SkillReadinessStatus {
    /// Lowercase wire value (`"available"` / `"setup_needed"` / `"unsupported"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::SetupNeeded => "setup_needed",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for SkillReadinessStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a plugin-registered env backend is remote.
///
/// PARITY: the `agent.terminal_env_registry.provider_flag` lookup (upstream
/// lines 25-33). The registry is unported, so this is the upstream
/// `except Exception: return False` path (same convention as
/// `env_probe::plugin_backend_is_remote`).
fn plugin_backend_is_remote(_backend: &str) -> bool {
    false
}

/// Built-in remote backends plus plugin backends declaring `is_remote`.
///
/// PARITY: `_is_remote_env_backend` (upstream lines 25-33).
pub fn _is_remote_env_backend(backend: &str) -> bool {
    if REMOTE_ENV_BACKENDS.contains(&backend) || backend.is_empty() || backend == "local" {
        return REMOTE_ENV_BACKENDS.contains(&backend);
    }
    plugin_backend_is_remote(backend)
}

/// Python truthiness for a JSON value: `None`/`False`/`0`/`""`/`[]`/`{}`
/// are falsy, everything else is truthy. Mirrors the `or`-chain coercion in
/// `_get_required_environment_variables` and the `entry.get("optional")` /
/// callback-result `.get("success")` / `.get("skipped")` checks.
fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `str()` for the scalar positions upstream stringifies
/// (`str(v)` over legacy `env_vars` items, `str(...)` over the chosen
/// `name`/`prompt`/`url` values). `None` maps to `"None"`, booleans to
/// `"True"`/`"False"`, numbers to their display form, strings to
/// themselves. Containers have no YAML-frontmatter meaning here and can
/// never survive the env-name validation; they render as JSON.
fn python_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_default()
        }
    }
}

/// Stripped string when `value` is a non-blank string, else `None`.
///
/// PARITY: `_clean_str` (upstream lines 39-41).
fn clean_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

/// Accept a single mapping or a list; anything else is treated as empty.
///
/// PARITY: `_as_dict_list` (upstream lines 36-37).
fn as_dict_list(raw: Option<&Value>) -> Vec<Value> {
    match raw {
        Some(Value::Array(items)) => items.clone(),
        Some(value @ Value::Object(_)) => vec![value.clone()],
        _ => Vec::new(),
    }
}

/// Equivalent of `_ENV_VAR_NAME_RE` (`^[A-Za-z_][A-Za-z0-9_]*$`): the ranges
/// are explicit ASCII, and the value under test is already stripped, so a
/// full manual check matches the anchored regex on every input.
fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// One merged, validated required-variable entry.
///
/// PARITY: one element of the list `_get_required_environment_variables`
/// returns (upstream lines 44-86). `optional` is `false` when the upstream
/// dict omits the key (falsy `entry.get("optional")`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredEnvEntry {
    pub name: String,
    pub prompt: String,
    pub help: Option<String>,
    pub required_for: Option<String>,
    pub optional: bool,
}

/// First truthy raw value wins, mirroring `a or b or c` over the raw
/// frontmatter values (before `_clean_str` drops non-strings).
fn first_present<'a>(candidates: &[Option<&'a Value>]) -> Option<&'a Value> {
    for candidate in candidates.iter().copied().flatten() {
        if python_truthy(candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Merge `required_environment_variables`, `setup.collect_secrets`, and legacy
/// `prerequisites.env_vars` into one deduped, validated list (first wins).
///
/// PARITY: `_get_required_environment_variables` (upstream lines 44-86).
pub fn _get_required_environment_variables(frontmatter: &Value) -> Vec<RequiredEnvEntry> {
    let setup_map: Option<&Map<String, Value>> =
        frontmatter.get("setup").and_then(Value::as_object);
    let setup_help: Option<String> =
        setup_map.and_then(|setup| clean_str(setup.get("help")));
    let prereqs_map: Option<&Map<String, Value>> = frontmatter
        .get("prerequisites")
        .and_then(Value::as_object);
    // Legacy `env_vars`: a string wraps to one item, a list stays a list, a
    // mapping iterates its keys (Python `for v in dict`); anything else is
    // not iterable upstream, so it contributes nothing here instead of
    // raising.
    let legacy_values: Vec<Value> = match prereqs_map.and_then(|p| p.get("env_vars")) {
        Some(Value::String(s)) => vec![Value::String(s.clone())],
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(map)) => map.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    };
    let declared = as_dict_list(frontmatter.get("required_environment_variables"));
    // Declared entries: `{"name": s}` for bare strings, objects as-is;
    // anything else is dropped (upstream `if isinstance(i, (str, dict))`).
    let mut entries: Vec<Map<String, Value>> = Vec::new();
    for item in &declared {
        match item {
            Value::String(s) => {
                let mut map = Map::new();
                map.insert("name".to_string(), Value::String(s.clone()));
                entries.push(map);
            }
            Value::Object(map) => entries.push(map.clone()),
            _ => {}
        }
    }
    // `collect_secrets` entries: `env_var` is the name, `provider_url` (or
    // `url`) doubles as help.
    for item in as_dict_list(setup_map.and_then(|setup| setup.get("collect_secrets"))) {
        let Value::Object(secret) = item else {
            continue;
        };
        let url_text = first_present(&[
            secret.get("provider_url"),
            secret.get("url"),
        ])
        .map(python_str)
        .unwrap_or_default();
        let url_text = url_text.trim();
        let mut map = Map::new();
        map.insert(
            "name".to_string(),
            secret.get("env_var").cloned().unwrap_or(Value::Null),
        );
        map.insert(
            "prompt".to_string(),
            secret.get("prompt").cloned().unwrap_or(Value::Null),
        );
        map.insert(
            "url".to_string(),
            if url_text.is_empty() {
                Value::Null
            } else {
                Value::String(url_text.to_string())
            },
        );
        entries.push(map);
    }
    for item in &legacy_values {
        // Upstream keeps `str(v)` when `str(v).strip()` is non-empty.
        if python_str(item).trim().is_empty() {
            continue;
        }
        let mut map = Map::new();
        map.insert("name".to_string(), Value::String(python_str(item)));
        entries.push(map);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut required: Vec<RequiredEnvEntry> = Vec::new();
    for entry in &entries {
        let chosen = first_present(&[entry.get("name"), entry.get("env_var")]);
        let env_name = chosen.map(python_str).unwrap_or_default();
        let env_name = env_name.trim().to_string();
        if env_name.is_empty() || seen.contains(&env_name) || !is_valid_env_name(&env_name) {
            continue;
        }
        let prompt = match first_present(&[entry.get("prompt")]) {
            Some(raw) => python_str(raw).trim().to_string(),
            None => format!("Enter value for {env_name}"),
        };
        let help = match first_present(&[
            entry.get("help"),
            entry.get("provider_url"),
            entry.get("url"),
        ]) {
            Some(raw) => clean_str(Some(raw)),
            None => setup_help.clone(),
        };
        let required_for = clean_str(entry.get("required_for"));
        let optional = entry.get("optional").is_some_and(python_truthy);
        seen.insert(env_name.clone());
        required.push(RequiredEnvEntry {
            name: env_name,
            prompt,
            help,
            required_for,
            optional,
        });
    }
    required
}

/// Secret-capture outcome.
///
/// PARITY: the dict `_capture_result` returns (upstream lines 88-89).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureResult {
    pub missing_names: Vec<String>,
    pub setup_skipped: bool,
    pub gateway_setup_hint: Option<String>,
}

/// PARITY: `_capture_result` (upstream lines 88-89).
pub fn _capture_result(
    missing_names: Vec<String>,
    setup_skipped: bool,
    gateway_setup_hint: Option<String>,
) -> CaptureResult {
    CaptureResult {
        missing_names,
        setup_skipped,
        gateway_setup_hint,
    }
}

/// Secret-capture callback: `(var_name, prompt, metadata)` like upstream,
/// returning the result dict (`{"success": .., "skipped": ..}`); `Err`
/// mirrors the upstream `except Exception` path (logged, kept as missing).
///
/// PARITY: the `callback(...)` call inside
/// `_capture_required_environment_variables` (upstream lines 107-118).
pub type SecretCaptureCallback = dyn Fn(&str, &str, &Value) -> Result<Value, String>;

/// Fallback gateway hint when the gateway lane is unported.
///
/// PARITY: the `except Exception` fallback in
/// `_capture_required_environment_variables` (upstream lines 103-106).
fn default_gateway_hint() -> String {
    format!(
        "Secure secret entry is not available. Load this skill in the local CLI to be \
         prompted, or add the key to {}/.env manually.",
        hermes_constants::display_hermes_home()
    )
}

/// Prompt for missing secrets via the registered capture callbacks.
///
/// `turn_callback` is `skills_tool._turn_secret_capture`,
/// `stored_callback` is `skills_tool._secret_capture_callback`;
/// `gateway_surface` / `interactive` mirror `_is_gateway_surface()` and
/// `HERMES_INTERACTIVE`; `gateway_hint_override` stands in for
/// `GATEWAY_SECRET_CAPTURE_UNSUPPORTED_MESSAGE` until the gateway lane
/// lands (`None` selects the [`default_gateway_hint`] fallback).
///
/// PARITY: `_capture_required_environment_variables` (upstream lines 92-118).
#[doc(hidden)]
pub fn _capture_required_environment_variables_with(
    skill_name: &str,
    missing_entries: &[RequiredEnvEntry],
    turn_callback: Option<&SecretCaptureCallback>,
    stored_callback: Option<&SecretCaptureCallback>,
    gateway_surface: bool,
    interactive: bool,
    gateway_hint_override: Option<String>,
) -> CaptureResult {
    if missing_entries.is_empty() {
        return _capture_result(Vec::new(), false, None);
    }
    let missing_names: Vec<String> =
        missing_entries.iter().map(|entry| entry.name.clone()).collect();
    let callback = turn_callback.or(stored_callback);
    if callback.is_none() && gateway_surface && !interactive {
        let hint = gateway_hint_override.unwrap_or_else(default_gateway_hint);
        return _capture_result(missing_names, false, Some(hint));
    }
    let Some(capture) = callback else {
        return _capture_result(missing_names, false, None);
    };
    let mut remaining: Vec<String> = Vec::new();
    for entry in missing_entries {
        let mut metadata = serde_json::json!({"skill_name": skill_name});
        if let Some(help) = &entry.help {
            metadata["help"] = Value::String(help.clone());
        }
        if let Some(required_for) = &entry.required_for {
            metadata["required_for"] = Value::String(required_for.clone());
        }
        let outcome = capture(&entry.name, &entry.prompt, &metadata);
        let (ok, skipped) = match outcome {
            Ok(result) => {
                let object = result.as_object();
                let ok = object.is_some_and(|map| {
                    map.get("success").is_some_and(python_truthy)
                });
                let skipped = object.is_some_and(|map| {
                    map.get("skipped").is_some_and(python_truthy)
                });
                (ok, skipped)
            }
            Err(err) => {
                log::warn!("Secret capture callback failed for {}: {err}", entry.name);
                (false, true)
            }
        };
        if !(ok && !skipped) {
            remaining.push(entry.name.clone());
        }
    }
    let setup_skipped = !remaining.is_empty();
    _capture_result(remaining, setup_skipped, None)
}

/// Prompt for missing secrets via the registered capture callback (if any).
///
/// Both capture slots live with the unported `skills_tool` surface, so this
/// always takes the no-callback branches: the gateway hint on a
/// non-interactive gateway surface, else the missing list unchanged.
///
/// PARITY: `_capture_required_environment_variables` (upstream lines 92-118).
pub fn _capture_required_environment_variables(
    skill_name: &str,
    missing_entries: &[RequiredEnvEntry],
) -> CaptureResult {
    if missing_entries.is_empty() {
        return _capture_result(Vec::new(), false, None);
    }
    _capture_required_environment_variables_with(
        skill_name,
        missing_entries,
        None,
        None,
        _is_gateway_surface(),
        hermes_utils::env_var_enabled("HERMES_INTERACTIVE", ""),
        None,
    )
}

/// Whether this turn runs on a messaging-platform gateway surface.
///
/// PARITY: `_is_gateway_surface` (upstream lines 121-125). The
/// `gateway.session_context.get_session_env` lookup belongs to the gateway
/// lane (PENDING); until it lands only `HERMES_GATEWAY_SESSION` answers.
pub fn _is_gateway_surface() -> bool {
    if hermes_utils::env_var_enabled("HERMES_GATEWAY_SESSION", "") {
        return true;
    }
    gateway_session_platform_present()
}

/// Deferred `gateway.session_context.get_session_env("HERMES_SESSION_PLATFORM")`.
/// Always `false` until the gateway lane lands.
fn gateway_session_platform_present() -> bool {
    false
}

/// Deferred `agent.secret_scope.get_secret` verdict for one variable.
///
/// - [`SecretScopeVerdict::Value`] is a scoped value (emptiness decides, like
///   the snapshot path).
/// - [`SecretScopeVerdict::Unscoped`] is `UnscopedSecretError`: a multiplexed
///   turn without a profile scope, fail-closed.
/// - [`SecretScopeVerdict::Absent`] is no scoped value, falling back to the
///   process environment (the upstream non-multiplexed `get_secret` path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretScopeVerdict {
    Value(String),
    Unscoped,
    Absent,
}

/// Whether a requirement is present in this profile's secret sources.
///
/// The snapshot keeps the existing `.env` precedence. A snapshot miss uses
/// the secret-scope lookup rather than reading the process environment
/// directly so an active multiplex worker sees its hydrated external secrets
/// without seeing a different profile's process environment.
///
/// PARITY: `_is_env_var_persisted` (upstream lines 128-141).
pub fn _is_env_var_persisted(
    var_name: &str,
    env_snapshot: &HashMap<String, String>,
) -> bool {
    _is_env_var_persisted_with(var_name, env_snapshot, &|_| SecretScopeVerdict::Absent)
}

/// [`_is_env_var_persisted`] with an injectable secret-scope lookup (stands
/// in for monkeypatching `agent.secret_scope`, mirroring the upstream tests).
#[doc(hidden)]
pub fn _is_env_var_persisted_with(
    var_name: &str,
    env_snapshot: &HashMap<String, String>,
    secret_lookup: &dyn Fn(&str) -> SecretScopeVerdict,
) -> bool {
    if let Some(stored) = env_snapshot.get(var_name) {
        return !stored.is_empty();
    }
    match secret_lookup(var_name) {
        SecretScopeVerdict::Value(value) => !value.is_empty(),
        SecretScopeVerdict::Unscoped => false,
        SecretScopeVerdict::Absent => match std::env::var(var_name) {
            Ok(value) => !value.is_empty(),
            Err(_) => false,
        },
    }
}

/// Setup note for a skill whose readiness is [`SkillReadinessStatus`].
///
/// PARITY: `_build_setup_note` (upstream lines 144-151).
pub fn _build_setup_note(
    readiness_status: &SkillReadinessStatus,
    missing: &[String],
    setup_help: Option<&str>,
) -> Option<String> {
    if *readiness_status != SkillReadinessStatus::SetupNeeded {
        return None;
    }
    let missing_text = if missing.is_empty() {
        "required prerequisites".to_string()
    } else {
        missing.join(", ")
    };
    let mut note = format!("Setup needed before using this skill: missing {missing_text}.");
    if let Some(help) = setup_help.filter(|help| !help.is_empty()) {
        note.push(' ');
        note.push_str(help);
    }
    Some(note)
}
