//! Frozen, explicit local-client launch policy for the existing TurnRunner.
//!
//! PARITY: `gateway/session_policy.py` @ a6d60ed. This module ports the
//! receipt schema, create-parameter validation, surface/pinning helpers and
//! the turn-scope refusal gate. It deliberately does not own the agent's
//! contextvars, shell-hook registry, tool registry, MCP discovery, credential
//! stores or i18n copy: those live in other crates and are not reimplemented
//! here. See the divergence list at the end of this header.
//!
//! Divergences (documented per RULES §2):
//! - `build_policy` resolves toolsets from the config's `platform_toolsets`
//!   and configured MCP entries. Plugin discovery and the built-in expansion
//!   table are owned by `hermes-tools`/OpenCode-2 and are not read here; an
//!   explicit pick that names a known built-in, a config-listed toolset or a
//!   configured MCP server is accepted as itself.
//! - The terminal scope is the real local backend with `TERMINAL_CWD` frozen
//!   to the session cwd. Remote/docker/sandbox scope construction belongs to
//!   the terminal backend lane.
//! - Launch keys and config secrets stay out of this crate; `credential_ref`
//!   and `config_secret_ref` are restored from receipts but not bound.
//! - `with_policy_scope` checks the workspace and binds `active_policy()` for
//!   the calling thread. It does not bind the agent's cwd, terminal or editor
//!   scopes, which have no Rust counterpart yet.
//! - `model_route` normalizes only scheme/host case, default ports and a
//!   trailing slash; the full route-identity table is in `hermes-cli`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

/// A named refusal. `reason` is the bounded wire code; `field`/`detail` name
/// the check that fired (`AuthorityRefusal` in upstream `persistence.core.errors`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityRefusal {
    pub reason: &'static str,
    pub field: Option<String>,
    pub detail: Option<String>,
}

impl AuthorityRefusal {
    pub fn invalid_params(field: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            reason: "invalid_params",
            field: Some(field.into()),
            detail: Some(detail.into()),
        }
    }

    pub fn storage(field: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            reason: "storage_unavailable",
            field: Some(field.into()),
            detail: Some(detail.into()),
        }
    }

    pub fn bare(reason: &'static str) -> Self {
        Self {
            reason,
            field: None,
            detail: None,
        }
    }

    pub fn workspace(cwd: &str) -> Self {
        Self {
            reason: "workspace_unavailable",
            field: Some("cwd".into()),
            detail: Some(cwd.to_string()),
        }
    }
}

impl fmt::Display for AuthorityRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.reason)
    }
}

impl Error for AuthorityRefusal {}

/// One named invalid-parameter refusal (`_refuse` in upstream).
fn refuse(field: impl Into<String>, detail: impl Into<String>) -> AuthorityRefusal {
    AuthorityRefusal::invalid_params(field, detail)
}

/// One named storage refusal (`_policy_refused` in upstream).
fn refuse_storage(field: impl Into<String>, detail: impl Into<String>) -> AuthorityRefusal {
    AuthorityRefusal::storage(field, detail)
}

pub const CREATE_FIELDS: &[&str] = &[
    "request_id",
    "source",
    "cwd",
    "model",
    "toolsets",
    "provider",
    "base_url",
    "reasoning",
    "max_turns",
    "ignore_rules",
    "api_key",
    "editor",
    "yolo",
    "safe_mode",
    "ignore_user_config",
    "skills",
    "checkpoints",
    "accept_hooks",
    "pass_session_id",
    "follow_profile_config",
    "service_tier",
    "cwd_explicit",
    "run_budget",
    "verbose",
    "row_cwd",
    "client_env",
    "client",
];
pub const FOLLOW_MODEL_SECTIONS: &[&str] = &[
    "model",
    "providers",
    "custom_providers",
    "fallback_providers",
    "fallback_model",
    "model_aliases",
];
pub const FOLLOW_SECTIONS: &[&str] = &[
    "model",
    "providers",
    "custom_providers",
    "fallback_providers",
    "fallback_model",
    "model_aliases",
    "platform_toolsets",
];
pub const FOLLOW_AGENT_KEYS: &[&str] = &[
    "reasoning_effort",
    "reasoning_overrides",
    "service_tier",
    "disabled_toolsets",
    "coding_context",
];
pub const SELECTION_KEYS: &[&str] = &[
    "default",
    "provider",
    "base_url",
    "api_mode",
    "selection_profile",
    "api_key_from",
    "key_env",
    "api_key_env",
];
pub const BYPASS_FIELDS: &[&str] = &["safe_mode", "ignore_user_config"];
pub const SURFACES: &[(&str, &str)] = &[
    ("cli", "cli"),
    ("tui", "tui"),
    ("gui", "desktop"),
    ("acp", "acp"),
    ("tool", "cli"),
    ("oneshot", "cli"),
];
pub const DAYBREAK_LABELS: &[&str] = &["cli", "tui", "gui", "oneshot"];
pub const EDIT_APPROVAL_POLICIES: &[&str] = &["ask", "workspace_session", "session"];
pub const SESSION_PINS: &str = "session_pins";
pub const FOLLOW_ADOPTED: &str = "follow_adopted";
pub const LOCAL_DESKTOP_CHAT: &str = "desktop_local";

fn surface_for(label: &str) -> Option<&'static str> {
    SURFACES
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, surface)| *surface)
}

fn stored_as_local(label: &str) -> bool {
    matches!(label, "cli" | "tui" | "gui" | "acp")
}

/// `created_surface`: `local` and `unknown` are not surfaces; a label stored
/// as `local` maps through `SURFACES` (`gui` -> `desktop`); every other label
/// is kept as provenance.
pub fn created_surface(label: Option<&str>) -> Option<String> {
    match label {
        None | Some("") | Some("local") | Some("unknown") => None,
        Some(name) if stored_as_local(name) => surface_for(name).map(str::to_string),
        Some(name) => Some(name.to_string()),
    }
}

/// `session_pinned`: the last committed session edit wins over the launch
/// request; a malformed pin falls back to *launched*.
pub fn session_pinned(config: &Value, field: &str, launched: bool) -> bool {
    config
        .get(SESSION_PINS)
        .and_then(Value::as_object)
        .and_then(|pins| pins.get(field))
        .and_then(Value::as_bool)
        .unwrap_or(launched)
}

/// `pin_reasoning_effort`: write an explicit session level, dropping any
/// per-model override; a session edit also records the pin.
pub fn pin_reasoning_effort(config: &mut Value, effort: &str, session: bool) {
    let agent = config
        .as_object_mut()
        .expect("config is an object")
        .entry("agent")
        .or_insert_with(|| Value::Object(Map::new()));
    let agent = agent.as_object_mut().expect("agent section is an object");
    agent.insert("reasoning_effort".into(), Value::String(effort.into()));
    agent.remove("reasoning_overrides");
    if session {
        let pins = config
            .as_object_mut()
            .expect("config is an object")
            .entry(SESSION_PINS)
            .or_insert_with(|| Value::Object(Map::new()));
        let pins = pins.as_object_mut().expect("session pins is an object");
        pins.insert("reasoning".into(), Value::Bool(true));
    }
}

/// `/reasoning reset`: the profile's current level returns, and the pin is
/// recorded as false (`unpin_reasoning` upstream).
pub fn unpin_reasoning(config: &mut Value, profile: &Value, effort_key: &str) {
    let followed = profile.get("agent").and_then(Value::as_object);
    let config_obj = config.as_object_mut().expect("config is an object");
    let agent = config_obj
        .entry("agent")
        .or_insert_with(|| Value::Object(Map::new()));
    let agent = agent.as_object_mut().expect("agent section is an object");
    for key in [effort_key, "reasoning_overrides"] {
        match followed.and_then(|f| f.get(key)) {
            Some(value) if !value.is_null() => {
                agent.insert(key.into(), value.clone());
            }
            _ => {
                agent.remove(key);
            }
        }
    }
    let pins = config_obj
        .entry(SESSION_PINS)
        .or_insert_with(|| Value::Object(Map::new()));
    let pins = pins.as_object_mut().expect("session pins is an object");
    pins.insert("reasoning".into(), Value::Bool(false));
}

/// `profile_target`: `(model, provider)` a profile config selects; `auto` is
/// no provider.
pub fn profile_target(config: &Value) -> (String, String) {
    match config.get("model") {
        Some(Value::Object(model)) => {
            let name = model
                .get("default")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let provider = model
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let provider = if provider.eq_ignore_ascii_case("auto") {
                String::new()
            } else {
                provider
            };
            (name, provider)
        }
        Some(Value::String(name)) => (name.trim().to_string(), String::new()),
        _ => (String::new(), String::new()),
    }
}

/// Canonicalize only proven-equivalent endpoint components (`normalize_route_base_url`).
fn normalize_route_base_url(raw: &str) -> String {
    if raw.is_empty() || raw.chars().any(|c| c <= ' ') {
        return raw.to_string();
    }
    let (without_fragment, _) = raw.split_once('#').unwrap_or((raw, ""));
    let (base, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let Some((scheme, rest)) = base.split_once("://") else {
        return raw.to_string();
    };
    if scheme.is_empty() || rest.is_empty() {
        return raw.to_string();
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() {
        return raw.to_string();
    }
    let canonical = format!(
        "{}://{}{}",
        scheme.to_ascii_lowercase(),
        host_port.to_ascii_lowercase(),
        query
    );
    canonical.trim_end_matches('/').to_string()
}

/// `model_route`: `(provider, endpoint)` identity of a `model:` block.
pub fn model_route(block: Option<&Value>) -> (String, String) {
    let empty = Value::Object(Map::new());
    let block = block.unwrap_or(&empty);
    let provider = block
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let url = block.get("base_url").and_then(Value::as_str).unwrap_or("");
    (provider, normalize_route_base_url(url))
}

/// `present_sections`: a bare `gateway:` key (YAML null) is absent; a scalar
/// `model:` is the mapping's `default`.
pub fn present_sections(config: &Value) -> Value {
    let mut out = Map::new();
    if let Some(object) = config.as_object() {
        for (key, value) in object {
            if !value.is_null() {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(Value::String(name)) = out.get("model") {
        let model = if name.trim().is_empty() {
            Map::new()
        } else {
            Map::from_iter([("default".into(), Value::String(name.trim().into()))])
        };
        out.insert("model".into(), Value::Object(model));
    }
    Value::Object(out)
}

/// `terminal_uses_host_cwd`: the local backend, or docker with its cwd mount.
pub fn terminal_uses_host_cwd(terminal: &Value) -> bool {
    let backend = terminal
        .get("TERMINAL_ENV")
        .and_then(Value::as_str)
        .unwrap_or("local")
        .trim()
        .to_ascii_lowercase();
    if backend == "local" {
        return true;
    }
    let mounted = terminal
        .get("TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    backend == "docker" && matches!(mounted.as_str(), "1" | "true" | "yes" | "on")
}

/// `without_auto_pick`: `provider: auto` is the thin client's no-pick sentinel.
pub fn without_auto_pick(params: &Value) -> Value {
    let mut out = params.clone();
    if let Some(object) = out.as_object_mut() {
        let auto = object
            .get("provider")
            .and_then(Value::as_str)
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("auto"));
        if auto {
            object.remove("provider");
        }
    }
    out
}

/// `held_pick`: a pick that still holds keeps its selection; on the same
/// endpoint the rest of the profile's block (a rotated key included) wins.
pub fn held_pick(frozen: &Value, live: &Value) -> Value {
    if model_route(Some(frozen)) != model_route(Some(live)) {
        return frozen.clone();
    }
    let mut out = Map::new();
    if let Some(object) = live.as_object() {
        for (key, value) in object {
            if !SELECTION_KEYS.contains(&key.as_str()) {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(object) = frozen.as_object() {
        for (key, value) in object {
            if SELECTION_KEYS.contains(&key.as_str()) {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(out)
}

/// `launch_skills`: validate and trim the `-s/--skills` identifiers.
pub fn launch_skills(params: &Value) -> Result<Vec<String>, AuthorityRefusal> {
    let Some(skills) = params.get("skills") else {
        return Ok(Vec::new());
    };
    let Some(list) = skills.as_array() else {
        return Err(refuse("skills", "must be a non-empty list of skill names"));
    };
    if list.is_empty()
        || list
            .iter()
            .any(|s| s.as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return Err(refuse("skills", "must be a non-empty list of skill names"));
    }
    let names: Vec<String> = list
        .iter()
        .map(|s| s.as_str().unwrap_or("").trim().to_string())
        .collect();
    if BYPASS_FIELDS
        .iter()
        .any(|name| params.get(*name).and_then(Value::as_bool) == Some(true))
    {
        return Err(refuse(
            "skills",
            "a bypass launch never reads the profile, so skills cannot be preloaded",
        ));
    }
    Ok(names)
}

fn parse_turn_limit(raw: &Value) -> Option<i64> {
    const UNLIMITED: &[&str] = &[
        "none",
        "null",
        "unlimited",
        "infinite",
        "infinity",
        "inf",
        "∞",
        "-1",
        "0",
    ];
    match raw {
        Value::Number(n) => n.as_i64().map(|n| if n <= 0 { i64::MAX } else { n }),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            if s.is_empty() {
                None
            } else if UNLIMITED.contains(&s.as_str()) {
                Some(i64::MAX)
            } else {
                s.parse::<i64>()
                    .ok()
                    .or_else(|| s.parse::<f64>().ok().map(|n| n as i64))
                    .map(|n| if n <= 0 { i64::MAX } else { n })
            }
        }
        _ => None,
    }
}

fn parse_service_tier(raw: &Value) -> Option<&'static str> {
    const NORMAL: &[&str] = &["", "normal", "default", "standard", "off", "none"];
    let word = raw.as_str()?.trim().to_ascii_lowercase();
    if NORMAL.contains(&word.as_str()) {
        return Some("");
    }
    match word.as_str() {
        "fast" | "priority" | "on" => Some("priority"),
        "ultrafast" | "ultra" => Some("ultrafast"),
        "auto" => Some("auto"),
        "cold" => Some("cold"),
        _ => None,
    }
}

fn valid_reasoning(effort: &Value) -> bool {
    const LEVELS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    effort
        .as_str()
        .is_some_and(|s| LEVELS.contains(&s.trim().to_ascii_lowercase().as_str()))
}

/// The frozen local session policy (upstream `LocalSessionPolicy` dataclass).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSessionPolicy {
    pub source: String,
    pub platform: String,
    pub cwd: String,
    pub model: Option<String>,
    pub toolsets: Vec<String>,
    pub config_json: String,
    pub request_json: String,
    pub terminal_json: String,
    pub credential_ref: Option<String>,
    pub config_secret_ref: Option<String>,
    pub editor_mcp_json: Option<String>,
    pub kanban_json: Option<String>,
    pub safe_mode: bool,
    pub ignore_user_config: bool,
    pub skills_prompt: Option<String>,
    pub coding_posture: bool,
    pub client_env_json: Option<String>,
    pub client_env_remote: bool,
    pub client_env_rules_json: Option<String>,
    pub edit_approval_policy: String,
}

impl LocalSessionPolicy {
    pub fn config(&self) -> Value {
        parse_json_object(&self.config_json)
    }

    pub fn request(&self) -> Value {
        parse_json_object(&self.request_json)
    }

    pub fn terminal(&self) -> Value {
        parse_json_object(&self.terminal_json)
    }

    pub fn provider(&self) -> Option<String> {
        self.config()
            .get("model")
            .and_then(Value::as_object)
            .and_then(|m| m.get("provider"))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    pub fn base_url(&self) -> Option<String> {
        self.config()
            .get("model")
            .and_then(Value::as_object)
            .and_then(|m| m.get("base_url"))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    pub fn ignore_rules(&self) -> bool {
        self.safe_mode
            || self
                .request()
                .get("ignore_rules")
                .and_then(Value::as_bool)
                .unwrap_or(false)
    }

    pub fn yolo(&self) -> bool {
        self.request()
            .get("yolo")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn pass_session_id(&self) -> bool {
        self.request()
            .get("pass_session_id")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn verbose(&self) -> bool {
        self.request()
            .get("verbose")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn checkpoints_enabled(&self) -> bool {
        match self.config().get("checkpoints") {
            Some(Value::Object(section)) => section
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            Some(Value::Bool(enabled)) => *enabled,
            _ => false,
        }
    }

    pub fn follows_profile(&self) -> bool {
        self.request()
            .get("follow_profile_config")
            .and_then(Value::as_bool)
            == Some(true)
            || self.config().get(FOLLOW_ADOPTED).and_then(Value::as_bool) == Some(true)
    }

    pub fn created_source(&self) -> Option<String> {
        created_surface(Some(&self.source))
    }

    /// The stored receipt shape (`asdict` in upstream).
    pub fn to_receipt(&self) -> Value {
        json!({
            "source": self.source,
            "platform": self.platform,
            "cwd": self.cwd,
            "model": self.model,
            "toolsets": self.toolsets,
            "config_json": self.config_json,
            "request_json": self.request_json,
            "terminal_json": self.terminal_json,
            "credential_ref": self.credential_ref,
            "config_secret_ref": self.config_secret_ref,
            "editor_mcp_json": self.editor_mcp_json,
            "kanban_json": self.kanban_json,
            "safe_mode": self.safe_mode,
            "ignore_user_config": self.ignore_user_config,
            "skills_prompt": self.skills_prompt,
            "coding_posture": self.coding_posture,
            "client_env_json": self.client_env_json,
            "client_env_remote": self.client_env_remote,
            "client_env_rules_json": self.client_env_rules_json,
            "edit_approval_policy": self.edit_approval_policy,
        })
    }
}

fn parse_json_object(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(|value| value.is_object())
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// Whether a stored cwd is absolute in the spelling of the machine that wrote
/// it (`_stored_cwd_is_absolute`): POSIX or Windows rooted, never drive-relative.
pub fn stored_cwd_is_absolute(cwd: &str) -> bool {
    if cwd.starts_with('/') {
        return true;
    }
    let bytes = cwd.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    // UNC: \\server\share or //server/share.
    (cwd.starts_with("\\\\") || cwd.starts_with("//"))
        && cwd[2..].chars().any(|c| c != '\\' && c != '/')
}

/// Readiness, not structure: a removed folder keeps the chat readable but no
/// turn runs in it (`workspace_ready`).
pub fn workspace_ready(policy: &LocalSessionPolicy) -> bool {
    let cwd = Path::new(&policy.cwd);
    cwd.is_absolute() && cwd.is_dir()
}

/// The refusal a turn gets at scope entry when its frozen folder is gone.
pub fn workspace_unavailable(policy: &LocalSessionPolicy) -> AuthorityRefusal {
    AuthorityRefusal {
        reason: "workspace_unavailable",
        field: Some("cwd".into()),
        detail: Some(policy.cwd.clone()),
    }
}

thread_local! {
    static ACTIVE_POLICY: RefCell<Option<LocalSessionPolicy>> = const { RefCell::new(None) };
}

/// The frozen policy of the turn executing in this thread (`active_policy`).
pub fn active_policy() -> Option<LocalSessionPolicy> {
    ACTIVE_POLICY.with(|cell| cell.borrow().clone())
}

/// Bind a policy for a turn, enforcing the workspace gate at entry. The
/// agent's cwd/terminal/editor contextvars are a separate lane (see header).
pub fn with_policy_scope<T>(
    policy: &LocalSessionPolicy,
    f: impl FnOnce() -> T,
) -> Result<T, AuthorityRefusal> {
    if !workspace_ready(policy) {
        return Err(workspace_unavailable(policy));
    }
    let previous = ACTIVE_POLICY.with(|cell| cell.borrow_mut().replace(policy.clone()));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    ACTIVE_POLICY.with(|cell| *cell.borrow_mut() = previous);
    match result {
        Ok(value) => Ok(value),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

fn valid_client_env(value: Option<&Value>, list_values: bool) -> bool {
    let Some(value) = value else {
        return true; // absent
    };
    if value.is_null() {
        return true; // the stored field is null
    }
    let Value::String(raw) = value else {
        return false;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    map.iter().all(|(key, value)| {
        key.chars().all(|c| !c.is_control())
            && (if list_values {
                value
                    .as_array()
                    .is_some_and(|list| list.iter().all(|item| item.as_str().is_some()))
            } else {
                value.as_str().is_some()
            })
    })
}

static ADOPTED_KEY_SETS: Mutex<BTreeSet<Vec<String>>> = Mutex::new(BTreeSet::new());

const POLICY_FIELDS: &[&str] = &[
    "source",
    "platform",
    "cwd",
    "model",
    "toolsets",
    "config_json",
    "request_json",
    "terminal_json",
    "credential_ref",
    "config_secret_ref",
    "editor_mcp_json",
    "kanban_json",
    "safe_mode",
    "ignore_user_config",
    "skills_prompt",
    "coding_posture",
    "client_env_json",
    "client_env_remote",
    "client_env_rules_json",
    "edit_approval_policy",
];
const REQUIRED_FIELDS: &[&str] = &[
    "source",
    "platform",
    "cwd",
    "model",
    "toolsets",
    "config_json",
    "request_json",
    "terminal_json",
];

fn adopt_stored_policy(data: &Value) -> Result<Map<String, Value>, AuthorityRefusal> {
    let Some(object) = data.as_object() else {
        return Err(refuse_storage(
            "policy",
            "the stored policy is not an object",
        ));
    };
    let mut out = Map::new();
    let mut unknown = Vec::new();
    for (key, value) in object {
        if POLICY_FIELDS.contains(&key.as_str()) {
            out.insert(key.clone(), value.clone());
        } else {
            unknown.push(key.clone());
        }
    }
    if !unknown.is_empty() {
        unknown.sort();
        if ADOPTED_KEY_SETS
            .lock()
            .expect("adopted key set lock")
            .insert(unknown.clone())
        {
            log::warn!(
                "restore_policy: adopting a stored receipt whose keys this build dropped: {}",
                unknown.join(", ")
            );
        }
    }
    for field in REQUIRED_FIELDS {
        if !out.contains_key(*field) {
            return Err(refuse_storage(
                *field,
                "the stored policy has no value for this required field",
            ));
        }
    }
    Ok(out)
}

fn stored_surface_ok(source: &str, platform: &str) -> bool {
    let surfaces: BTreeMap<&str, &str> = BTreeMap::from_iter(SURFACES.iter().copied().chain([
        ("cron", "cron"),
        ("kanban", "cli"),
        ("bot_room", "bot_room"),
    ]));
    (surfaces.get(source) == Some(&platform))
        || (source == "local" && ["cli", "tui", "desktop", "acp"].contains(&platform))
}

fn label_for_platform(platform: &str) -> Option<&'static str> {
    SURFACES
        .iter()
        .find(|(label, surface)| *surface == platform && stored_as_local(label))
        .map(|(label, _)| *label)
}

/// Rebuild a frozen policy from a stored receipt, refusing incomplete or
/// malformed data by name (`restore_policy` upstream).
pub fn restore_policy(data: &Value) -> Result<LocalSessionPolicy, AuthorityRefusal> {
    let stored = adopt_stored_policy(data)?;
    let get = |name: &str| stored.get(name);
    let text = |name: &str| -> Result<String, AuthorityRefusal> {
        get(name)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| refuse_storage(name, "the stored value is not a string"))
    };
    let boolean_or = |name: &str, default: bool| -> Result<bool, AuthorityRefusal> {
        match get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(value)) => Ok(*value),
            _ => Err(refuse_storage(name, "the stored flag is not a boolean")),
        }
    };

    let source = get("source").and_then(Value::as_str).ok_or_else(|| {
        refuse_storage(
            "source",
            "the stored source/platform is not a pair of names",
        )
    })?;
    let platform = get("platform").and_then(Value::as_str).ok_or_else(|| {
        refuse_storage(
            "source",
            "the stored source/platform is not a pair of names",
        )
    })?;
    if !stored_surface_ok(source, platform) {
        return Err(refuse_storage(
            "source",
            format!("stored source/platform {source}/{platform} is not a known surface pair"),
        ));
    }

    let cwd = text("cwd")?;
    if !stored_cwd_is_absolute(&cwd) {
        return Err(refuse_storage(
            "cwd",
            "the stored working directory is missing or not absolute",
        ));
    }
    let model = match get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => Some(String::new()),
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => {
            return Err(refuse_storage(
                "model",
                "the stored model is not a model name",
            ))
        }
    };
    let toolsets = get("toolsets")
        .and_then(Value::as_array)
        .ok_or_else(|| refuse_storage("toolsets", "the stored toolsets are not a list of names"))?;
    if toolsets.iter().any(|name| name.as_str().is_none()) {
        return Err(refuse_storage(
            "toolsets",
            "the stored toolsets are not a list of names",
        ));
    }
    let toolsets: Vec<String> = toolsets
        .iter()
        .map(|name| name.as_str().unwrap_or("").to_string())
        .collect();
    let safe_mode = boolean_or("safe_mode", false)?;
    let ignore_user_config = boolean_or("ignore_user_config", false)?;
    if safe_mode && !ignore_user_config {
        return Err(refuse_storage(
            "safe_mode",
            "safe mode requires ignore_user_config",
        ));
    }
    if let Some(prompt) = get("skills_prompt") {
        if !prompt.is_null() && prompt.as_str().is_none() {
            return Err(refuse_storage(
                "skills_prompt",
                "the stored skills prompt is not a string",
            ));
        }
    }
    let coding_posture = boolean_or("coding_posture", false)?;
    if !valid_client_env(get("client_env_json"), false) {
        return Err(refuse_storage(
            "client_env_json",
            "the stored client environment map is malformed",
        ));
    }
    let client_env_remote = boolean_or("client_env_remote", false)?;
    if !valid_client_env(get("client_env_rules_json"), true) {
        return Err(refuse_storage(
            "client_env_rules_json",
            "the stored client environment rules are malformed",
        ));
    }
    let edit_approval_policy = match get("edit_approval_policy") {
        None | Some(Value::Null) => "ask".to_string(),
        Some(Value::String(value)) => value.clone(),
        _ => {
            return Err(refuse_storage(
                "edit_approval_policy",
                "the stored edit approval policy is unknown",
            ))
        }
    };
    if !EDIT_APPROVAL_POLICIES.contains(&edit_approval_policy.as_str()) {
        return Err(refuse_storage(
            "edit_approval_policy",
            "the stored edit approval policy is unknown",
        ));
    }
    if edit_approval_policy != "ask"
        && !matches!((source, platform), ("acp", "acp") | ("local", "acp"))
    {
        return Err(refuse_storage(
            "edit_approval_policy",
            "only an acp receipt may store a non-ask edit approval policy",
        ));
    }

    let config_json = text("config_json")?;
    if !is_json_object(&config_json) {
        return Err(refuse_storage(
            "config_json",
            "the stored policy object is not valid JSON",
        ));
    }
    let request_json = text("request_json")?;
    if !is_json_object(&request_json) {
        return Err(refuse_storage(
            "request_json",
            "the stored policy object is not valid JSON",
        ));
    }
    let terminal_json = text("terminal_json")?;
    if !is_json_object(&terminal_json) {
        return Err(refuse_storage(
            "terminal_json",
            "the stored policy object is not valid JSON",
        ));
    }
    let terminal = parse_json_object(&terminal_json);
    if terminal_uses_host_cwd(&terminal)
        && terminal.get("TERMINAL_CWD").and_then(Value::as_str) != Some(cwd.as_str())
    {
        return Err(refuse_storage(
            "terminal_json",
            "TERMINAL_CWD does not match the stored cwd",
        ));
    }

    let optional_text = |name: &str| -> Result<Option<String>, AuthorityRefusal> {
        match get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            _ => Err(refuse_storage(name, "the stored value is not a string")),
        }
    };

    Ok(LocalSessionPolicy {
        source: if source == "local" {
            label_for_platform(platform).unwrap_or("local").to_string()
        } else {
            source.to_string()
        },
        platform: platform.to_string(),
        cwd,
        model,
        toolsets,
        config_json,
        request_json,
        terminal_json,
        credential_ref: optional_text("credential_ref")?,
        config_secret_ref: optional_text("config_secret_ref")?,
        editor_mcp_json: optional_text("editor_mcp_json")?,
        kanban_json: optional_text("kanban_json")?,
        safe_mode,
        ignore_user_config,
        skills_prompt: optional_text("skills_prompt")?,
        coding_posture,
        client_env_json: optional_text("client_env_json")?,
        client_env_remote,
        client_env_rules_json: optional_text("client_env_rules_json")?,
        edit_approval_policy,
    })
}

fn is_json_object(raw: &str) -> bool {
    serde_json::from_str::<Value>(raw).is_ok_and(|value| value.is_object())
}

fn known_toolset(name: &str, config: &Value) -> bool {
    const BUILTINS: &[&str] = &[
        "terminal",
        "session_search",
        "coding",
        "web",
        "delegation",
        "file",
        "project",
        "catalog",
        "desktop_ui",
        "hermes-cli",
        "hermes-api-server",
        "hermes-webhook",
        "all",
        "*",
        "oneshot",
        "cli",
        "tui",
        "gui",
        "acp",
        "tool",
        "messaging",
        "web_search",
    ];
    if BUILTINS.contains(&name) {
        return true;
    }
    if let Some(listed) = config.get("platform_toolsets").and_then(Value::as_object) {
        if listed.values().any(|value| {
            value
                .as_array()
                .is_some_and(|names| names.iter().any(|n| n.as_str() == Some(name)))
        }) {
            return true;
        }
    }
    if let Some(servers) = config.get("mcp_servers").and_then(Value::as_object) {
        let bare = name.strip_prefix("mcp-").unwrap_or(name);
        if servers.contains_key(name) || servers.contains_key(bare) {
            return true;
        }
    }
    false
}

fn resolve_toolsets(
    params: &Value,
    config: &Value,
    source: &str,
) -> Result<Vec<String>, AuthorityRefusal> {
    let Some(explicit) = params.get("toolsets") else {
        let key = if source == "acp" { "acp" } else { "cli" };
        return Ok(config
            .get("platform_toolsets")
            .and_then(Value::as_object)
            .and_then(|sections| sections.get(key))
            .and_then(Value::as_array)
            .map(|names| {
                let mut out: BTreeSet<String> = names
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                if matches!(source, "tui" | "gui") {
                    out.insert("project".into());
                    if source == "gui" {
                        out.insert("desktop_ui".into());
                    }
                }
                out.into_iter().collect()
            })
            .unwrap_or_default());
    };
    let list = explicit
        .as_array()
        .ok_or_else(|| refuse("toolsets", "must be a list of toolset names"))?;
    let mut enabled = BTreeSet::new();
    for name in list {
        let name = name
            .as_str()
            .ok_or_else(|| refuse("toolsets", "the stored toolset is not a name"))?;
        if !known_toolset(name, config) {
            return Err(refuse(
                "toolsets",
                format!("unknown or invalid toolset name: {name:?}"),
            ));
        }
        if name == "desktop_ui" && source != "gui" {
            return Err(refuse(
                "toolsets",
                "desktop_ui is only available on the Desktop",
            ));
        }
        let server = name.strip_prefix("mcp-").unwrap_or(name);
        if let Some(servers) = config.get("mcp_servers").and_then(Value::as_object) {
            if !servers.contains_key(name) {
                if let Some(entry) = servers.get(server) {
                    if entry
                        .as_object()
                        .is_some_and(|e| e.get("enabled") == Some(&Value::Bool(false)))
                    {
                        return Err(refuse(
                            "toolsets",
                            format!("MCP server '{server}' is disabled in config"),
                        ));
                    }
                    if entry.is_null() || !entry.is_object() {
                        return Err(refuse(
                            "toolsets",
                            format!("MCP server '{server}' has no usable config entry"),
                        ));
                    }
                }
            }
        }
        enabled.insert(name.to_string());
    }
    Ok(enabled.into_iter().collect())
}

fn validate_editor(source: &str, editor: Option<&Value>) -> Result<(), AuthorityRefusal> {
    let Some(editor) = editor else {
        return Ok(());
    };
    if !editor.is_null() && source != "acp" {
        return Err(refuse(
            "editor",
            format!("an editor policy is only accepted from an ACP launch, not {source}"),
        ));
    }
    if editor.is_null() {
        return Ok(());
    }
    let object = editor
        .as_object()
        .ok_or_else(|| refuse("editor", "must be a mapping"))?;
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "mcp_servers" | "edit_approval_policy"))
    {
        let field = key.replace(['\n', '\r'], " ");
        return Err(refuse(format!("editor.{field}"), "unknown editor key"));
    }
    if object
        .get("edit_approval_policy")
        .and_then(Value::as_str)
        .unwrap_or("ask")
        != "ask"
    {
        return Err(refuse(
            "editor.edit_approval_policy",
            "must be 'ask': every edit is approved one at a time",
        ));
    }
    let servers = object
        .get("mcp_servers")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let list = servers
        .as_array()
        .ok_or_else(|| refuse("editor.mcp_servers", "must be a list"))?;
    if list.len() > 16 {
        return Err(refuse("editor.mcp_servers", "at most 16 servers"));
    }
    let serialized = serde_json::to_string(&servers).unwrap_or_default();
    if serialized.len() > 65_536 {
        return Err(refuse(
            "editor.mcp_servers",
            "the serialized server list exceeds 65536 bytes",
        ));
    }
    let mut names = BTreeSet::new();
    for spec in list {
        let name = spec
            .as_object()
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refuse("editor.mcp_servers", "unusable server spec: missing name"))?;
        if !names.insert(name.to_string()) {
            return Err(refuse(
                "editor.mcp_servers",
                "unusable server spec: duplicate server",
            ));
        }
    }
    Ok(())
}

fn base_url_ok(raw: &str) -> bool {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") || rest.is_empty() {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.contains('@') && !raw.contains('?') && !raw.contains('#')
}

fn apply_launch_overrides(params: &Value, config: &mut Value) -> Result<(), AuthorityRefusal> {
    let params = without_auto_pick(params);
    let object = params.as_object().expect("params is an object");
    for key in ["provider", "base_url"] {
        if let Some(value) = object.get(key) {
            let value = value
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| refuse(key, "must be a non-empty string"))?;
            if key == "base_url" && !base_url_ok(value) {
                return Err(refuse(
                    "base_url",
                    "must be an http(s) URL without credentials, query or fragment",
                ));
            }
            config
                .as_object_mut()
                .expect("config is an object")
                .entry("model")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("model section is an object")
                .insert(key.into(), Value::String(value.into()));
        }
    }
    for flag in [
        "ignore_rules",
        "yolo",
        "checkpoints",
        "accept_hooks",
        "pass_session_id",
        "follow_profile_config",
        "cwd_explicit",
        "verbose",
    ] {
        if let Some(value) = object.get(flag) {
            if value.as_bool().is_none() {
                return Err(refuse(flag, "must be a boolean"));
            }
        }
    }
    if let Some(value) = object.get("service_tier") {
        let tier =
            parse_service_tier(value).ok_or_else(|| refuse("service_tier", "not a known tier"))?;
        config
            .as_object_mut()
            .expect("config is an object")
            .entry("agent")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("agent section is an object")
            .insert("service_tier".into(), Value::String(tier.into()));
    }
    if let Some(value) = object.get("run_budget") {
        let seconds = value
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0 && value.as_bool().is_none())
            .ok_or_else(|| refuse("run_budget", "must be a positive number of seconds"))?;
        config
            .as_object_mut()
            .expect("config is an object")
            .entry("agent")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("agent section is an object")
            .insert("run_budget_seconds".into(), json!(seconds));
    }
    if object.get("checkpoints").and_then(Value::as_bool) == Some(true) {
        let section = config
            .as_object_mut()
            .expect("config is an object")
            .entry("checkpoints")
            .or_insert_with(|| Value::Object(Map::new()));
        let section = section.as_object_mut().expect("checkpoints is an object");
        section.insert("enabled".into(), Value::Bool(true));
    }
    if let Some(value) = object.get("max_turns") {
        let limit = parse_turn_limit(value).ok_or_else(|| refuse("max_turns", "unreadable cap"))?;
        config
            .as_object_mut()
            .expect("config is an object")
            .entry("agent")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("agent section is an object")
            .insert("max_turns".into(), json!(limit));
    }
    if let Some(value) = object.get("reasoning") {
        if !valid_reasoning(value) {
            return Err(refuse("reasoning", "not a known effort level"));
        }
        pin_reasoning_effort(config, value.as_str().unwrap_or("").trim(), false);
    }
    Ok(())
}

/// Validate a `session.resume` re-supplied launch key (`rebind_launch_key`'s
/// first check). Binding the key itself lives with the authority lane.
pub fn validate_rebind_key(api_key: Option<&str>) -> Result<(), AuthorityRefusal> {
    if api_key.is_none_or(|key| key.trim().is_empty()) {
        return Err(refuse("api_key", "must be a non-empty string"));
    }
    Ok(())
}

/// Build a frozen policy from real create parameters and a config snapshot.
///
/// The subset above is implemented end to end; the cross-lane boundaries
/// listed in the module header are intentionally not guessed.
pub fn build_policy(
    params: &Value,
    config: &Value,
) -> Result<LocalSessionPolicy, AuthorityRefusal> {
    let object = params
        .as_object()
        .ok_or_else(|| refuse("params", "must be an object"))?;
    if let Some(field) = object
        .keys()
        .find(|key| !CREATE_FIELDS.contains(&key.as_str()))
    {
        return Err(refuse(format!("params.{field}"), "unknown create field"));
    }
    let source = object
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("cli");
    let platform = surface_for(source)
        .ok_or_else(|| refuse("source", format!("not a surface: {source:?}")))?;
    for field in BYPASS_FIELDS {
        if let Some(value) = object.get(*field) {
            if value.as_bool().is_none() {
                return Err(refuse(*field, "must be a boolean"));
            }
        }
    }
    if let Some(value) = object.get("api_key") {
        if value.as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(refuse("api_key", "must be a non-empty string"));
        }
    }
    if let Some(value) = object.get("model") {
        if value.as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(refuse("model", "must be a non-empty string"));
        }
    }
    let default_cwd = std::env::current_dir()
        .ok()
        .and_then(|path| path.to_str().map(str::to_string))
        .unwrap_or_default();
    let cwd = object
        .get("cwd")
        .and_then(Value::as_str)
        .unwrap_or(&default_cwd);
    if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
        return Err(refuse(
            "cwd",
            "must be an absolute path to an existing directory",
        ));
    }
    if let Some(value) = object.get("row_cwd") {
        let row = value
            .as_str()
            .ok_or_else(|| refuse("row_cwd", "must be an absolute path when set"))?;
        if !row.is_empty() && !Path::new(row).is_absolute() {
            return Err(refuse("row_cwd", "must be an absolute path when set"));
        }
    }
    validate_editor(
        source,
        object.get("editor").filter(|value| !value.is_null()),
    )?;
    launch_skills(params)?;

    let mut folded = present_sections(config)
        .as_object()
        .cloned()
        .expect("config object");
    let picked_route = ["model", "provider", "base_url"]
        .iter()
        .any(|key| object.contains_key(*key));
    if object.get("follow_profile_config").and_then(Value::as_bool) == Some(true) && picked_route {
        let (model, provider) = profile_target(&Value::Object(folded.clone()));
        let model_section = folded
            .entry("model")
            .or_insert_with(|| Value::Object(Map::new()));
        let model_section = model_section
            .as_object_mut()
            .expect("model section is an object");
        model_section.insert(
            "selection_profile".into(),
            Value::Array(vec![Value::String(model), Value::String(provider)]),
        );
    }
    let mut folded_value = Value::Object(folded);
    apply_launch_overrides(params, &mut folded_value)?;
    folded = folded_value.as_object().cloned().expect("config object");

    let toolsets = resolve_toolsets(params, config, source)?;
    let safe_mode = object
        .get("safe_mode")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ignore_user_config = safe_mode
        || object
            .get("ignore_user_config")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    let mut request = Map::new();
    for (key, value) in object {
        if !matches!(key.as_str(), "request_id" | "api_key" | "client_env") {
            request.insert(key.clone(), value.clone());
        }
    }
    request
        .entry("source")
        .or_insert(Value::String("cli".into()));

    let terminal = json!({
        "TERMINAL_ENV": "local",
        "TERMINAL_CWD": cwd,
    });

    Ok(LocalSessionPolicy {
        source: source.to_string(),
        platform: platform.to_string(),
        cwd: cwd.to_string(),
        model: object
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        toolsets,
        config_json: serde_json::to_string(&Value::Object(folded)).expect("config serializes"),
        request_json: serde_json::to_string(&Value::Object(request)).expect("request serializes"),
        terminal_json: serde_json::to_string(&terminal).expect("terminal serializes"),
        credential_ref: None,
        config_secret_ref: None,
        editor_mcp_json: None,
        kanban_json: None,
        safe_mode,
        ignore_user_config,
        skills_prompt: None,
        coding_posture: false,
        client_env_json: None,
        client_env_remote: false,
        client_env_rules_json: None,
        edit_approval_policy: "ask".into(),
    })
}
