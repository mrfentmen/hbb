//! Session-scoped env var passthrough: the allowlist of var names a skill's
//! `required_environment_variables` (registered by `skill_view`) or
//! `terminal.env_passthrough` in config.yaml may forward into sandboxed
//! children (execute_code, terminal), which strip secrets by default. Under
//! profile multiplexing, forwarded values resolve through the profile's
//! secret scope, not the process env.
//!
//! PARITY: `tools/env_passthrough.py` @ a6d60ed is a 34-line shim (generated
//! by `scripts/move/generate_shims.py`) that forwards to
//! `terminal_backends/env_passthrough.py` @ a6d60ed (197 lines). This module
//! ports the shim target and documents the shim relationship here so the
//! ledger row (`tools.env_passthrough`) resolves to real behavior.
//!
//! Process-wide skill set (deliberately not a thread-local): tool dispatch
//! fans each call onto a worker whose context is a snapshot taken at submit
//! time, so a registration made inside one tool's worker never reaches the
//! submitting thread's snapshot under a context-local design, and every
//! subsequent tool re-snapshots the original empty allowlist (#90004). A
//! process-wide set has exactly the visibility the skill path needs.
//! Cross-session exposure is limited to the NAMES: values still resolve per
//! profile through the secret scope, so a name registered by one session
//! cannot read another profile's secret.
//!
//! DOCUMENTED DIVERGENCES (same names as in the section above):
//! - Operator config (`terminal.env_passthrough` via
//!   `hermes_cli.config_effective.load_user_config_effective`) is a deferred
//!   seam: `hermes-cli` config is unported, and no YAML reader is added for
//!   one list. Production starts with an empty config allowlist; tests inject
//!   the raw list via `set_config_passthrough_for_test` (the credential
//!   filter still applies, exactly like the upstream config path).
//! - Registry-derived denials (`PROVIDER_REGISTRY.api_key_env_vars`,
//!   `OPTIONAL_ENV_VARS` tool/messaging/password rows, bundled and
//!   per-profile platform-manifest adapter secrets, config-declared key-env
//!   pointers and `${VAR}` credential refs) are deferred seams owned by
//!   `agent`/`hermes-cli`. Ported: the static provider blocklist, the
//!   dynamic-name internal-secret patterns, and a conservative `BUZZ_` seal
//!   (the Buzz plugin's manifest secrets would deny these upstream; refusing
//!   them here keeps the GHSA-rhgp-j443-p4rf seal while the manifest seam is
//!   absent). Residual fail-open: a per-profile adapter/config-declared name
//!   unknown here passes until those seams land.
//! - The TUI launch-body scope is unported: an unscoped multiplexed read
//!   fails closed, which is the upstream behavior whenever no launch body is
//!   installed.
//! - `serves_routed_profile` is approximated by the multiplex flag: a routed
//!   home served without multiplexing reads the process-env overlay (the
//!   upstream single-profile behavior) until the `hermes-constants` routing
//!   pin and scope-home stamp land.
//! - The home key is the `hermes_constants::get_hermes_home` path string;
//!   the `hermes_home_key` normalization lives with the deferred constants
//!   helper.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

// ── provider-credential policy (terminal_backends/local_env_policy.py) ──────

/// Hermes-managed AWS inference credential for `auth_type="aws_sdk"`
/// (Bedrock bearer token only; the general AWS chain stays inheritable).
/// Folded into the static table: blocking it unconditionally is the
/// fail-closed direction.
const AWS_SDK_CREDENTIAL_ENV_VAR: &str = "AWS_BEARER_TOKEN_BEDROCK";

/// Deployment stamps (status report / brokered sleep URLs) plus every
/// Hermes-managed provider/tool credential the static table enumerates.
/// `CLAUDE_CODE_OAUTH_TOKEN` is absent on purpose (user's Claude install,
/// not a Hermes credential, #55878). `BUZZ_*` arrives via the deferred
/// manifest seam and is sealed separately below.
const PROVIDER_ENV_BLOCKLIST: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_TOKEN",
    "API_SERVER_ENABLED",
    "BRV_API_KEY",
    "COHERE_API_KEY",
    "DAYTONA_API_KEY",
    "DEEPSEEK_API_KEY",
    "DISCORD_AUTO_THREAD",
    "DISCORD_FREE_RESPONSE_CHANNELS",
    "DISCORD_HOME_CHANNEL",
    "DISCORD_HOME_CHANNEL_NAME",
    "DISCORD_REQUIRE_MENTION",
    "EMAIL_ADDRESS",
    "EMAIL_HOME_ADDRESS",
    "EMAIL_HOME_ADDRESS_NAME",
    "EMAIL_IMAP_HOST",
    "EMAIL_PASSWORD",
    "EMAIL_SMTP_HOST",
    "FIRECRAWL_API_KEY",
    "FIRECRAWL_API_URL",
    "FIREWORKS_API_KEY",
    "GATEWAY_ALLOWED_USERS",
    "GATEWAY_RELAY_DELIVERY_KEY",
    "GATEWAY_RELAY_ID",
    "GATEWAY_RELAY_SECRET",
    "GATEWAY_RELAY_SLEEP_URL",
    "GATEWAY_STATUS_REPORT_URL",
    "GEMINI_API_KEY",
    "GEMINI_BASE_URL",
    "GH_TOKEN",
    "GITHUB_APP_ID",
    "GITHUB_APP_INSTALLATION_ID",
    "GITHUB_APP_PRIVATE_KEY_PATH",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GROQ_API_KEY",
    "HELICONE_API_KEY",
    "HERMES_ANON_API_SECRET",
    "HERMES_DASHBOARD_BASIC_AUTH_PASSWORD",
    "HERMES_DASHBOARD_BASIC_AUTH_SECRET",
    "HERMES_DASHBOARD_DRAIN_SECRET",
    "HERMES_DASHBOARD_OIDC_CLIENT_SECRET",
    "HERMES_MEET_REALTIME_KEY",
    "HERMES_TUI_GATEWAY_URL",
    "HERMES_TUI_SIDECAR_URL",
    "LLM_MODEL",
    "MISTRAL_API_KEY",
    "MODAL_TOKEN_ID",
    "MODAL_TOKEN_SECRET",
    "NOUS_API_KEY",
    "OPENAI_API_BASE",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_ORG_ID",
    "OPENAI_ORGANIZATION",
    "OPENROUTER_API_KEY",
    "OSC7577_TOKEN",
    "PARALLEL_API_KEY",
    "PERPLEXITY_API_KEY",
    "QWEN_API_KEY",
    "RETAINDB_API_KEY",
    "RETAINDB_BASE_URL",
    "SIGNAL_ACCOUNT",
    "SIGNAL_ALLOWED_USERS",
    "SIGNAL_GROUP_ALLOWED_USERS",
    "SIGNAL_HOME_CHANNEL",
    "SIGNAL_HOME_CHANNEL_NAME",
    "SIGNAL_HTTP_URL",
    "SIGNAL_IGNORE_STORIES",
    "SLACK_ALLOWED_USERS",
    "SLACK_HOME_CHANNEL",
    "SLACK_HOME_CHANNEL_NAME",
    "TELEGRAM_HOME_CHANNEL",
    "TELEGRAM_HOME_CHANNEL_NAME",
    "TOGETHER_API_KEY",
    "VERCEL_OIDC_TOKEN",
    "VERCEL_PROJECT_ID",
    "VERCEL_TEAM_ID",
    "VERCEL_TOKEN",
    "VERTEX_CREDENTIALS_PATH",
    "XAI_API_KEY",
];

/// First-party platform prefix carved out of the terminal scrub only; no
/// registration path is ever opened for it (GHSA-rhgp-j443-p4rf seal).
const TERMINAL_FIRST_PARTY_PREFIX: &str = "BUZZ_";

/// YAML-bridge ownership markers (`gateway.bridged_env`): no child but the
/// launch profile's own restart has a use for them.
const BRIDGED_ENV_MARKER_PREFIX: &str = "HERMES_BRIDGED_";

/// True for Hermes-internal secrets under dynamic names the static table
/// cannot enumerate: `AUXILIARY_<TASK>_API_KEY`/`_BASE_URL`, the `.env`
/// names config writers store keys under, and `GATEWAY_RELAY_*` relay auth
/// (non-secret routing hints stay visible).
///
/// PARITY: `_is_hermes_internal_secret` (local_env_policy.py).
fn is_hermes_internal_secret(name: &str) -> bool {
    let upper = name.to_uppercase();
    if upper.starts_with(BRIDGED_ENV_MARKER_PREFIX) {
        return true;
    }
    if upper.starts_with("AUXILIARY_")
        && (upper.ends_with("_API_KEY") || upper.ends_with("_BASE_URL"))
    {
        return true;
    }
    if upper == "HERMES_MODEL_API_KEY" || upper == "HERMES_DELEGATION_API_KEY" {
        return true;
    }
    if (upper.starts_with("HERMES_CUSTOM_") || upper.starts_with("HERMES_PROVIDER_"))
        && upper.ends_with("_API_KEY")
    {
        return true;
    }
    upper.starts_with("GATEWAY_RELAY_")
        && (upper.ends_with("_SECRET") || upper.ends_with("_KEY") || upper.ends_with("_TOKEN"))
}

/// True when `name` is a blocklisted provider/tool credential or adapter
/// secret, matched the way the platform resolves names: exact plus
/// case-folded (the env block is case-insensitive on Windows, so
/// `openai_api_key` IS `OPENAI_API_KEY`).
///
/// PARITY: `_is_provider_env_blocklisted` (local_env_policy.py) over the
/// ported static table; per-profile registry/config names are the deferred
/// seam noted in the module docs.
fn is_provider_env_blocklisted(name: &str) -> bool {
    if name == AWS_SDK_CREDENTIAL_ENV_VAR || name.to_uppercase() == AWS_SDK_CREDENTIAL_ENV_VAR {
        return true;
    }
    let upper = name.to_uppercase();
    PROVIDER_ENV_BLOCKLIST
        .iter()
        .any(|blocked| *blocked == name || *blocked == upper)
}

/// True if `name` is a Hermes-managed provider credential that skill or
/// operator passthrough must never tunnel into sandbox children
/// (GHSA-rhgp-j443-p4rf). Fails closed: unknown dynamic layers deny by
/// pattern, never by absence.
pub fn is_hermes_provider_credential(name: &str) -> bool {
    if is_hermes_internal_secret(name) || is_provider_env_blocklisted(name) {
        return true;
    }
    // Conservative seal standing in for the unported plugin-manifest
    // adapter-secret seam (the Buzz manifest declares these secrets): the
    // terminal scrub carve-out is terminal-only, so refusing them here
    // opens no registration path.
    name.to_uppercase().starts_with(TERMINAL_FIRST_PARTY_PREFIX)
}

// ── process-wide state ──────────────────────────────────────────────────────

fn skill_allowed() -> &'static Mutex<HashSet<String>> {
    static ALLOWED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    ALLOWED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn config_cache() -> &'static Mutex<HashMap<String, HashSet<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, HashSet<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn secret_scope() -> &'static Mutex<Option<HashMap<String, String>>> {
    static SCOPE: OnceLock<Mutex<Option<HashMap<String, String>>>> = OnceLock::new();
    SCOPE.get_or_init(|| Mutex::new(None))
}

static MULTIPLEX_ACTIVE: AtomicBool = AtomicBool::new(false);

fn config_override() -> &'static Mutex<Option<Vec<String>>> {
    static OVERRIDE: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    OVERRIDE.get_or_init(|| Mutex::new(None))
}

fn home_key_override() -> &'static Mutex<Option<String>> {
    static OVERRIDE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    OVERRIDE.get_or_init(|| Mutex::new(None))
}

/// Home key scoping the config allowlist under gateway multiplexing: one
/// process serves many profiles, and a single slot would let the first
/// profile's operator allowlist tunnel into every other profile's children.
fn current_home_key() -> String {
    if let Some(key) = home_key_override().lock().unwrap().clone() {
        return key;
    }
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

// ── global-vs-secret routing (agent/secret_scope.py) ────────────────────────

/// Genuinely-global env vars: process/deployment settings, NOT profile
/// secrets. They keep reading the process env even in multiplex mode.
const GLOBAL_ENV_EXACT: &[&str] = &[
    "HERMES_HOME",
    "HERMES_PROFILE",
    "HERMES_GATEWAY_LOCK_DIR",
    "HERMES_MAX_ITERATIONS",
    "HERMES_API_TIMEOUT",
    "HERMES_REDACT_SECRETS",
    "HERMES_NOUS_TIMEOUT_SECONDS",
    "_HERMES_GATEWAY",
    "HERMES_MANAGED_DIR",
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TZ",
    "PWD",
    "SHELL",
    "TMPDIR",
    "VIRTUAL_ENV",
    "PYTHONPATH",
    "SSL_CERT_FILE",
    "HERMES_KANBAN_DB",
    "HERMES_KANBAN_WORKSPACES_ROOT",
    "HERMES_KANBAN_BOARD",
    "API_SERVER_ENABLED",
    "API_SERVER_HOST",
    "API_SERVER_PORT",
    "API_SERVER_CORS_ORIGINS",
    "GATEWAY_RELAY_URL",
    "GATEWAY_RELAY_ENDPOINT",
    "GATEWAY_RELAY_ALLOW_DIRECT_PLATFORMS",
    "GATEWAY_RELAY_PLATFORMS",
    "GATEWAY_RELAY_BOT_IDS",
    "GATEWAY_RELAY_ROUTE_KEYS",
    "GATEWAY_RELAY_INSTANCE_ID",
    "GATEWAY_RELAY_WAKE_URL",
    "GATEWAY_RELAY_DISPLAY_NAME",
];

/// Global prefixes: per-board Kanban paths, Telegram tuning knobs (not the
/// token), and terminal/sandbox backend settings.
const GLOBAL_ENV_PREFIXES: &[&str] = &["HERMES_KANBAN_", "HERMES_TELEGRAM_", "TERMINAL_"];

/// Launch-only keys resolve identically in every process (folded: Windows
/// env names are case-insensitive).
const LAUNCH_ONLY_ENV_KEYS: &[&str] = &[
    "HERMES_MANAGED_DIR",
    "HERMES_HOME",
    "GATEWAY_STATUS_REPORT_URL",
    "HERMES_INSTALL_STATE_DIR",
];

/// True for genuinely process-global (non-profile-secret) env vars.
pub fn is_global_env(name: &str) -> bool {
    if GLOBAL_ENV_EXACT.contains(&name) {
        return true;
    }
    if GLOBAL_ENV_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return true;
    }
    let upper = name.to_uppercase();
    LAUNCH_ONLY_ENV_KEYS.iter().any(|key| *key == upper)
}

/// Whether the process multiplexes profiles (fail-closed reads without a
/// bound scope). Mirrors `agent.secret_scope.is_multiplex_active`.
pub fn is_multiplex_active() -> bool {
    MULTIPLEX_ACTIVE.load(Ordering::SeqCst)
}

/// The bound profile's secret mapping, or None when no scope is installed.
pub fn current_secret_scope() -> Option<HashMap<String, String>> {
    secret_scope().lock().unwrap().clone()
}

// ── registration ────────────────────────────────────────────────────────────

/// Register env var names as allowed in sandboxed children (typically a
/// skill's `required_environment_variables`). Hermes-managed provider
/// credentials are refused (GHSA-rhgp-j443-p4rf); third-party keys pass.
/// Returns the refused names so the caller can tell the user.
pub fn register_env_passthrough<I, S>(var_names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let names: Vec<String> = var_names
        .into_iter()
        .map(|n| n.as_ref().trim().to_owned())
        .collect();
    for name in names.iter().filter(|n| !n.is_empty()) {
        if is_hermes_provider_credential(name) {
            log::warn!(
                "env passthrough: refusing to register Hermes provider credential {name:?} \
                 (blocked by the provider blocklist). Skills must not override the \
                 execute_code sandbox's credential scrubbing; see GHSA-rhgp-j443-p4rf."
            );
            continue;
        }
        skill_allowed().lock().unwrap().insert(name.clone());
        log::debug!("env passthrough: registered {name}");
    }
    let allowed = skill_allowed().lock().unwrap();
    names
        .into_iter()
        .filter(|n| !n.is_empty() && !allowed.contains(n))
        .collect()
}

/// Load `terminal.env_passthrough` from config.yaml (cached per home key).
/// The `hermes-cli` effective-config read is the deferred seam noted above,
/// so production resolves to an empty allowlist until it lands; the test
/// seam supplies the raw operator list.
fn load_config_passthrough() -> HashSet<String> {
    if let Some(items) = config_override().lock().unwrap().clone() {
        return items
            .iter()
            .map(|item| item.trim().to_owned())
            .filter(|name| !name.is_empty() && !is_hermes_provider_credential(name))
            .collect();
    }
    let home_key = current_home_key();
    let mut cache = config_cache().lock().unwrap();
    if let Some(cached) = cache.get(&home_key) {
        return cached.clone();
    }
    // Deferred seam: the operator config reader lives in hermes-cli.
    let result = HashSet::new();
    cache.insert(home_key, result.clone());
    result
}

// ── consumption ─────────────────────────────────────────────────────────────

/// True if `name` was registered by a skill or listed in config and is not
/// a Hermes-managed credential NOW. Ownership can change after acceptance,
/// so the refusal is re-applied here, where every child builder consumes
/// the allowlist.
pub fn is_env_passthrough(var_name: &str) -> bool {
    if is_hermes_provider_credential(var_name) {
        return false;
    }
    if skill_allowed().lock().unwrap().contains(var_name) {
        return true;
    }
    load_config_passthrough().contains(var_name)
}

/// The union of skill-registered and config-based passthrough vars, minus
/// names that have become Hermes-managed credentials since acceptance.
pub fn get_all_passthrough() -> BTreeSet<String> {
    let allowed = skill_allowed().lock().unwrap().clone();
    let config = load_config_passthrough();
    allowed
        .into_iter()
        .chain(config)
        .filter(|name| !is_hermes_provider_credential(name))
        .collect()
}

/// A secret read in multiplex mode with no scope installed. The fix is to
/// wrap the call path in a bound profile scope, not to widen the allowlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnscopedSecretError {
    /// The credential that could not be read.
    pub secret_name: String,
}

impl UnscopedSecretError {
    pub fn new(secret_name: impl Into<String>) -> Self {
        Self {
            secret_name: secret_name.into(),
        }
    }
}

impl fmt::Display for UnscopedSecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = if self.secret_name.is_empty() {
            "this profile's API key".to_string()
        } else {
            format!("this profile's {}", self.secret_name)
        };
        write!(
            f,
            "Hermes could not read {what} (an internal profile-scoping bug on the multiplexed \
             gateway, not your configuration). Run `hermes gateway restart`; if it keeps \
             happening, report it with `hermes debug share`."
        )
    }
}

impl std::error::Error for UnscopedSecretError {}

/// Scope-aware credential read honoring the bound profile scope.
/// Globals always read the process env. With a scope installed, a miss
/// returns `default` under multiplexing (never another profile's process
/// value) but falls through to the process env otherwise, so
/// single-profile deployments injecting credentials via the process env
/// keep working. With no scope: multiplexing fails closed, single-profile
/// reads the process env.
fn secret_lookup(
    name: &str,
    default: Option<&str>,
) -> Result<Option<String>, UnscopedSecretError> {
    if is_global_env(name) {
        if let Ok(value) = std::env::var(name) {
            return Ok(Some(value));
        }
        return Ok(default.map(|s| s.to_owned()));
    }
    if let Some(scope) = current_secret_scope() {
        if let Some(value) = scope.get(name) {
            return Ok(Some(value.clone()));
        }
        if is_multiplex_active() {
            return Ok(default.map(|s| s.to_owned()));
        }
        if let Ok(value) = std::env::var(name) {
            return Ok(Some(value));
        }
        return Ok(default.map(|s| s.to_owned()));
    }
    if is_multiplex_active() {
        return Err(UnscopedSecretError::new(name));
    }
    if let Ok(value) = std::env::var(name) {
        return Ok(Some(value));
    }
    Ok(default.map(|s| s.to_owned()))
}

/// Resolve an allowlisted variable without crossing profile boundaries.
/// `fallback` is what the caller would have forwarded before secret scopes
/// existed (a snapshot of the process env / the profile `.env`). An active
/// multiplex scope is authoritative: a missing key returns None, never the
/// process-global env. A global terminal/runtime setting keeps the caller's
/// effective value (including an explicit per-call override).
pub fn resolve_passthrough_value(
    name: &str,
    fallback: Option<&str>,
) -> Result<Option<String>, UnscopedSecretError> {
    // Global settings are never profile secrets; `fallback` already holds
    // the caller's effective value.
    if is_global_env(name) && fallback.is_some() {
        return Ok(fallback.map(|s| s.to_owned()));
    }
    if current_secret_scope().is_none() {
        if is_multiplex_active() {
            return secret_lookup(name, None);
        }
        return Ok(fallback.map(|s| s.to_owned()));
    }
    let default = if is_multiplex_active() {
        None
    } else {
        fallback
    };
    secret_lookup(name, default)
}

/// Declared passthrough names the bound profile secret scope supplies but
/// the env being filtered (`present`) lacks. A routed profile's `.env`
/// never enters the process env, so a name-by-name filter over the process
/// env can only forward a declared name the launch profile also happens to
/// define; these additions close that gap. Reads the bound scope alone:
/// never the process env, never another profile. Empty without a scope, so
/// single-profile spawns are byte-identical.
pub fn scoped_passthrough_additions<I, S>(present: I) -> HashMap<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let Some(scope) = current_secret_scope() else {
        return HashMap::new();
    };
    let present: HashSet<String> = present
        .into_iter()
        .map(|s| s.as_ref().to_owned())
        .collect();
    let mut additions = HashMap::new();
    for name in get_all_passthrough() {
        if present.contains(&name) || is_global_env(&name) {
            continue;
        }
        if let Some(value) = scope.get(&name) {
            additions.insert(name, value.clone());
        }
    }
    additions
}

/// Reset the skill-registered allowlist (e.g. on session reset). Clears the
/// process-wide set; a later `skill_view` re-registers its vars on demand.
pub fn clear_env_passthrough() {
    skill_allowed().lock().unwrap().clear();
}

// ── test seams (stand-ins for the upstream monkeypatches) ───────────────────

/// Test seam: supply the raw operator `terminal.env_passthrough` list.
#[doc(hidden)]
pub fn set_config_passthrough_for_test(names: Vec<String>) {
    *config_override().lock().unwrap() = Some(names);
}

/// Test seam: drop the operator override and the per-home config cache.
#[doc(hidden)]
pub fn clear_config_passthrough_for_test() {
    *config_override().lock().unwrap() = None;
    config_cache().lock().unwrap().clear();
}

/// Test seam: install (`Some`) or remove (`None`) the profile secret scope.
#[doc(hidden)]
pub fn set_secret_scope_for_test(secrets: Option<HashMap<String, String>>) {
    *secret_scope().lock().unwrap() = secrets;
}

/// Test seam: mark the process as a profile multiplexer (fail-closed reads).
#[doc(hidden)]
pub fn set_multiplex_active_for_test(active: bool) {
    MULTIPLEX_ACTIVE.store(active, Ordering::SeqCst);
}

/// Test seam: pin the home key scoping the config allowlist.
#[doc(hidden)]
pub fn set_home_key_override_for_test(key: Option<String>) {
    *home_key_override().lock().unwrap() = key;
}

/// Test seam: clear every global in this module between cases.
#[doc(hidden)]
pub fn reset_for_tests() {
    skill_allowed().lock().unwrap().clear();
    config_cache().lock().unwrap().clear();
    *config_override().lock().unwrap() = None;
    *secret_scope().lock().unwrap() = None;
    MULTIPLEX_ACTIVE.store(false, Ordering::SeqCst);
    *home_key_override().lock().unwrap() = None;
}
