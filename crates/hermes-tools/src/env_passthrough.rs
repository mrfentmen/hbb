//! Environment variable passthrough registry: skill/config allowlist for sandbox children.
//!
//! PARITY: `terminal_backends/env_passthrough.py` @ a6d60ed (whole module, 197
//! lines). (`tools/env_passthrough.py` at the same pin is a shim that forwards
//! to it.) Observable behavior is ported 1:1; the module documents every seam
//! where an unported subsystem stands in.
//!
//! A skill's `required_environment_variables` (registered by `skill_view`) or
//! `terminal.env_passthrough` in config.yaml may forward names into sandboxed
//! children (execute_code, terminal), which strip secrets by default. Values
//! resolve through the profile secret scope under multiplexing, never the
//! process env.
//!
//! DEFERRED SEAMS (each documents its upstream fail direction):
//! - `agent.secret_scope` (multiplex flag, scope map, `get_secret`,
//!   `_is_global_env` dynamic half): kept as in-module state
//!   (`set_multiplex_active`, `set_secret_scope`) defaulting to
//!   single-profile with no scope, which is the upstream behavior outside a
//!   multiplexed gateway turn. The `_LAUNCH_BODY_SCOPE` fallback for a
//!   launch-profile body that entered before multiplexing started is not
//!   ported: under multiplex with no scope this raises fail-closed, the safe
//!   direction. `is_global_env` ports the static tables verbatim
//!   (`_GLOBAL_ENV_EXACT` / `_GLOBAL_ENV_PREFIXES` plus the case-folded
//!   launch-only keys); the `is_launch_only_env_key` dynamic half is folded
//!   into the launch-only table.
//! - `hermes_cli.config` (`load_user_config_effective` + `cfg_get`): the
//!   config crate is P3, so the production loader degrades to empty (the
//!   upstream `except Exception` fail-open path) and
//!   [`set_config_passthrough_for_tests`] feeds the same per-home cache the
//!   way the config crate will. No YAML is parsed here (no yaml dependency).
//! - `hermes_constants.hermes_home_key`: unported, so the config cache is
//!   keyed by `get_hermes_home()` rendered as a string (same per-profile
//!   isolation; a resolvable home never errors here, so the upstream
//!   `except (RuntimeError, OSError) -> ""` key has no work to do).
//! - `terminal_backends.local_env_policy` dynamic deny names (provider
//!   registry, `OPTIONAL_ENV_VARS`, adapter manifests, config-declared key
//!   holders): the static blocklist and the dynamic internal-secret shape are
//!   ported in full; the per-profile dynamic names arrive via
//!   [`set_dynamic_blocked_for_tests`] (standing in for the plugin/config
//!   discovery the agent crate will supply). Until that lands, only the static
//!   list is enforced in production. The import-failure path fails closed
//!   exactly like upstream (`set_blocklist_unavailable_for_tests`).
//! - Cross-session visibility: upstream keeps the skill allowlist in a
//!   process-wide set because tool dispatch snapshots context per worker; this
//!   port uses a process-wide mutex set, so registration is visible to every
//!   thread with no context plumbing.
//!
//! No mock code: every refusal and every resolution reads the real allowlist,
//! the real blocklist predicates, and the real installed scope. Test doubles
//! live in `tests/` and in the `*_for_tests` seams, never in production paths.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// `gateway.bridged_env.BRIDGED_ENV_MARKER_PREFIX` @ a6d60ed.
const BRIDGED_ENV_MARKER_PREFIX: &str = "HERMES_BRIDGED_";

/// `terminal_backends.local_env_policy._STATIC_PROVIDER_ENV_BLOCKLIST` +
/// `DEPLOYMENT_STAMP_ENV` @ a6d60ed. Matched upper-folded. The derived names
/// (provider registry, `OPTIONAL_ENV_VARS`, adapter manifests, config key
/// pointers) are unported; they arrive via the dynamic seam.
const PROVIDER_ENV_BLOCKLIST: &str = "\
GATEWAY_STATUS_REPORT_URL
GATEWAY_RELAY_SLEEP_URL
OPENAI_BASE_URL
OPENAI_API_KEY
OPENAI_API_BASE
OPENAI_ORG_ID
OPENAI_ORGANIZATION
OPENROUTER_API_KEY
ANTHROPIC_BASE_URL
ANTHROPIC_API_KEY
ANTHROPIC_TOKEN
LLM_MODEL
GOOGLE_API_KEY
GEMINI_API_KEY
GEMINI_BASE_URL
VERTEX_CREDENTIALS_PATH
GOOGLE_APPLICATION_CREDENTIALS
DEEPSEEK_API_KEY
MISTRAL_API_KEY
GROQ_API_KEY
TOGETHER_API_KEY
PERPLEXITY_API_KEY
COHERE_API_KEY
FIREWORKS_API_KEY
XAI_API_KEY
HELICONE_API_KEY
PARALLEL_API_KEY
FIRECRAWL_API_KEY
FIRECRAWL_API_URL
TELEGRAM_HOME_CHANNEL
TELEGRAM_HOME_CHANNEL_NAME
DISCORD_HOME_CHANNEL
DISCORD_HOME_CHANNEL_NAME
DISCORD_REQUIRE_MENTION
DISCORD_FREE_RESPONSE_CHANNELS
DISCORD_AUTO_THREAD
SLACK_HOME_CHANNEL
SLACK_HOME_CHANNEL_NAME
SLACK_ALLOWED_USERS
WHATSAPP_ENABLED
WHATSAPP_MODE
WHATSAPP_ALLOWED_USERS
SIGNAL_HTTP_URL
SIGNAL_ACCOUNT
SIGNAL_ALLOWED_USERS
SIGNAL_GROUP_ALLOWED_USERS
SIGNAL_HOME_CHANNEL
SIGNAL_HOME_CHANNEL_NAME
SIGNAL_IGNORE_STORIES
EMAIL_ADDRESS
EMAIL_PASSWORD
EMAIL_IMAP_HOST
EMAIL_SMTP_HOST
EMAIL_HOME_ADDRESS
EMAIL_HOME_ADDRESS_NAME
HERMES_DASHBOARD_SESSION_TOKEN
HERMES_TUI_SIDECAR_URL
HERMES_TUI_GATEWAY_URL
OSC7577_TOKEN
GATEWAY_ALLOWED_USERS
GH_TOKEN
GITHUB_APP_ID
GITHUB_APP_PRIVATE_KEY_PATH
GITHUB_APP_INSTALLATION_ID
MODAL_TOKEN_ID
MODAL_TOKEN_SECRET
DAYTONA_API_KEY
GATEWAY_RELAY_ID
GATEWAY_RELAY_SECRET
GATEWAY_RELAY_DELIVERY_KEY
VERCEL_OIDC_TOKEN
VERCEL_TOKEN
VERCEL_PROJECT_ID
VERCEL_TEAM_ID
NOUS_API_KEY
QWEN_API_KEY
HERMES_ANON_API_SECRET
HERMES_DASHBOARD_BASIC_AUTH_PASSWORD
HERMES_DASHBOARD_BASIC_AUTH_SECRET
HERMES_DASHBOARD_DRAIN_SECRET
HERMES_DASHBOARD_OIDC_CLIENT_SECRET
HERMES_MEET_REALTIME_KEY
BRV_API_KEY
RETAINDB_API_KEY
RETAINDB_BASE_URL";

/// `agent.secret_scope._GLOBAL_ENV_EXACT` / `_GLOBAL_ENV_PREFIXES` /
/// launch-only keys @ a6d60ed.
const GLOBAL_ENV_EXACT: &str = "\
HERMES_HOME
HERMES_PROFILE
HERMES_GATEWAY_LOCK_DIR
HERMES_MAX_ITERATIONS
HERMES_API_TIMEOUT
HERMES_REDACT_SECRETS
HERMES_NOUS_TIMEOUT_SECONDS
_HERMES_GATEWAY
HERMES_MANAGED_DIR
PATH
HOME
USER
LANG
LC_ALL
TZ
PWD
SHELL
TMPDIR
VIRTUAL_ENV
PYTHONPATH
SSL_CERT_FILE
HERMES_KANBAN_DB
HERMES_KANBAN_WORKSPACES_ROOT
HERMES_KANBAN_BOARD
API_SERVER_ENABLED
API_SERVER_HOST
API_SERVER_PORT
API_SERVER_CORS_ORIGINS
GATEWAY_RELAY_URL
GATEWAY_RELAY_ENDPOINT
GATEWAY_RELAY_ALLOW_DIRECT_PLATFORMS
GATEWAY_RELAY_PLATFORMS
GATEWAY_RELAY_BOT_IDS
GATEWAY_RELAY_ROUTE_KEYS
GATEWAY_RELAY_INSTANCE_ID
GATEWAY_RELAY_WAKE_URL
GATEWAY_RELAY_DISPLAY_NAME";
const GLOBAL_ENV_PREFIXES: &str = "\
HERMES_KANBAN_
HERMES_TELEGRAM_
TERMINAL_";
const LAUNCH_ONLY_ENV_KEYS: &str = "\
HERMES_MANAGED_DIR
HERMES_HOME
GATEWAY_STATUS_REPORT_URL
HERMES_INSTALL_STATE_DIR";

// ── process-wide state (upstream module globals) ────────────────────────────

fn allowed() -> &'static Mutex<BTreeSet<String>> {
    static ALLOWED: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    ALLOWED.get_or_init(|| Mutex::new(BTreeSet::new()))
}

fn config_cache() -> &'static Mutex<BTreeMap<String, BTreeSet<String>>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, BTreeSet<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn scope_cell() -> &'static Mutex<Option<BTreeMap<String, String>>> {
    static SCOPE: OnceLock<Mutex<Option<BTreeMap<String, String>>>> = OnceLock::new();
    SCOPE.get_or_init(|| Mutex::new(None))
}

fn config_override() -> &'static Mutex<Option<Vec<String>>> {
    static OVR: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    OVR.get_or_init(|| Mutex::new(None))
}

fn dynamic_blocked() -> &'static Mutex<BTreeSet<String>> {
    static EXTRA: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    EXTRA.get_or_init(|| Mutex::new(BTreeSet::new()))
}

static MULTIPLEX_ACTIVE: AtomicBool = AtomicBool::new(false);
static BLOCKLIST_UNAVAILABLE: AtomicBool = AtomicBool::new(false);

// ── pure predicates ─────────────────────────────────────────────────────────

/// `terminal_backends.local_env_policy._is_hermes_internal_secret` @ a6d60ed.
pub fn is_hermes_internal_secret(key: &str) -> bool {
    let upper = key.to_uppercase();
    if upper.starts_with(BRIDGED_ENV_MARKER_PREFIX) {
        return true;
    }
    if upper.starts_with("AUXILIARY_")
        && (upper.ends_with("_API_KEY") || upper.ends_with("_BASE_URL"))
    {
        return true;
    }
    if upper == "HERMES_MODEL_API_KEY"
        || upper == "HERMES_DELEGATION_API_KEY"
        || ((upper.starts_with("HERMES_CUSTOM_") || upper.starts_with("HERMES_PROVIDER_"))
            && upper.ends_with("_API_KEY"))
    {
        return true;
    }
    upper.starts_with("GATEWAY_RELAY_")
        && (upper.ends_with("_SECRET") || upper.ends_with("_KEY") || upper.ends_with("_TOKEN"))
}

/// `terminal_backends.local_env_policy._is_provider_env_blocklisted` @
/// a6d60ed, static half plus the dynamic seam (adapter manifests and
/// config-declared key holders, upper-folded). Case-folded: on Windows the env
/// block is case-insensitive, so `openai_api_key` IS `OPENAI_API_KEY`.
pub fn is_provider_env_blocklisted(name: &str) -> bool {
    let upper = name.to_uppercase();
    if PROVIDER_ENV_BLOCKLIST
        .lines()
        .any(|entry| entry == upper.as_str())
    {
        return true;
    }
    dynamic_blocked()
        .lock()
        .map(|set| set.contains(&upper))
        .unwrap_or(false)
}

/// `agent.secret_scope._is_global_env` @ a6d60ed (static tables; the
/// launch-only half is case-folded like `is_launch_only_env_key`).
pub fn is_global_env(name: &str) -> bool {
    GLOBAL_ENV_EXACT.lines().any(|entry| entry == name)
        || GLOBAL_ENV_PREFIXES
            .lines()
            .any(|prefix| name.starts_with(prefix))
        || LAUNCH_ONLY_ENV_KEYS
            .lines()
            .any(|key| key.eq_ignore_ascii_case(name))
}

/// True if `name` is a Hermes-managed provider credential or a dynamic
/// Hermes-internal secret. Fails closed when the blocklist cannot be read.
///
/// PARITY: `_is_hermes_provider_credential` (upstream lines 46-65), including
/// the case-folded match and the fail-closed import-failure path.
pub fn is_hermes_provider_credential(name: &str) -> bool {
    if BLOCKLIST_UNAVAILABLE.load(Ordering::SeqCst) {
        log::warn!(
            "env passthrough: provider credential blocklist import failed; failing closed and refusing passthrough registration for {name:?}"
        );
        return true;
    }
    is_hermes_internal_secret(name) || is_provider_env_blocklisted(name)
}

// ── allowlists ──────────────────────────────────────────────────────────────

fn home_key() -> String {
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

/// Names the operator allowlist supplies: the test seam when installed, empty
/// in production until the config crate lands (the upstream `except
/// Exception` fail-open path, cached per home like upstream).
fn config_list_source() -> Vec<String> {
    if let Ok(guard) = config_override().lock() {
        if let Some(entries) = guard.clone() {
            return entries;
        }
    }
    Vec::new()
}

/// Filtered, cached config allowlist for the active home.
///
/// PARITY: `_load_config_passthrough` (upstream lines 98-131): cached per
/// home, same credential filter and refusal log as skill registration, cached
/// even when the read fails.
fn load_config_passthrough() -> BTreeSet<String> {
    let key = home_key();
    if let Ok(cache) = config_cache().lock() {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
    }
    let mut result = BTreeSet::new();
    for item in config_list_source() {
        let name = item.trim().to_string();
        if name.is_empty() {
            continue;
        }
        if is_hermes_provider_credential(&name) {
            log::warn!(
                "env passthrough: refusing to register Hermes provider credential {name:?} from config.yaml (blocked by _HERMES_PROVIDER_ENV_BLOCKLIST). Operator configuration must not override the execute_code sandbox's credential scrubbing; see GHSA-rhgp-j443-p4rf."
            );
            continue;
        }
        result.insert(name);
    }
    if let Ok(mut cache) = config_cache().lock() {
        cache.insert(key, result.clone());
    }
    result
}

/// Register env var names as allowed in sandboxed environments (typically a
/// skill's `required_environment_variables`). Hermes-managed provider
/// credentials are refused (GHSA-rhgp-j443-p4rf). Returns the refused names.
///
/// PARITY: `register_env_passthrough` (upstream lines 68-83): inputs are
/// stripped, empties skipped, refusals logged with the skill-path message,
/// refused list preserves input order.
pub fn register_env_passthrough<I>(var_names: I) -> Vec<String>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let names: Vec<String> = var_names
        .into_iter()
        .map(|n| n.as_ref().trim().to_string())
        .collect();
    if let Ok(mut set) = allowed().lock() {
        for name in &names {
            if name.is_empty() {
                continue;
            }
            if is_hermes_provider_credential(name) {
                log::warn!(
                    "env passthrough: refusing to register Hermes provider credential {name:?} (blocked by _HERMES_PROVIDER_ENV_BLOCKLIST). Skills must not override the execute_code sandbox's credential scrubbing; see GHSA-rhgp-j443-p4rf."
                );
                continue;
            }
            set.insert(name.clone());
        }
        names
            .into_iter()
            .filter(|n| !n.is_empty() && !set.contains(n))
            .collect()
    } else {
        names.into_iter().filter(|n| !n.is_empty()).collect()
    }
}

/// True if `name` was registered by a skill or listed in config and is not a
/// Hermes-managed credential NOW (ownership is re-checked here, not just at
/// registration).
///
/// PARITY: `is_env_passthrough` (upstream lines 134-140).
pub fn is_env_passthrough(var_name: &str) -> bool {
    let listed = allowed()
        .lock()
        .map(|set| set.contains(var_name))
        .unwrap_or(false)
        || load_config_passthrough().contains(var_name);
    listed && !is_hermes_provider_credential(var_name)
}

/// Union of skill-registered and config-based passthrough vars, minus names
/// that have become Hermes-managed credentials since they were accepted.
///
/// PARITY: `get_all_passthrough` (upstream lines 143-147).
pub fn get_all_passthrough() -> BTreeSet<String> {
    let union: BTreeSet<String> = allowed()
        .lock()
        .map(|set| set.clone())
        .unwrap_or_default()
        .union(&load_config_passthrough())
        .cloned()
        .collect();
    union
        .into_iter()
        .filter(|name| !is_hermes_provider_credential(name))
        .collect()
}

/// Reset the skill-registered allowlist (e.g. on session reset). The config
/// cache is untouched; a later `skill_view` re-registers on demand.
///
/// PARITY: `clear_env_passthrough` (upstream lines 192-197).
pub fn clear_env_passthrough() {
    if let Ok(mut set) = allowed().lock() {
        set.clear();
    }
}

// ── secret-scope resolution ─────────────────────────────────────────────────

/// A secret read under multiplexing with no scope installed. The fix is a
/// spawn-site bug fix (wrap the spawn in `set_secret_scope`), never an
/// `os.getenv` fallthrough.
///
/// PARITY: `agent.secret_scope.UnscopedSecretError` (user-facing sentence kept
/// verbatim; the developer diagnosis rides `detail`, never the log line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnscopedSecretError {
    /// The secret name that could not be read (empty when unknown).
    pub secret_name: String,
    /// Developer diagnosis; kept out of user-facing logs (may name call sites).
    pub detail: String,
}

impl std::fmt::Display for UnscopedSecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = if self.secret_name.is_empty() {
            "this profile's API key".to_string()
        } else {
            format!("this profile's {}", self.secret_name)
        };
        write!(
            f,
            "Hermes could not read {what} (an internal profile-scoping bug on the multiplexed gateway, not your configuration). Run `hermes gateway restart`; if it keeps happening, report it with `hermes debug share`."
        )
    }
}

impl std::error::Error for UnscopedSecretError {}

/// Mark the process as a profile multiplexer (fail-closed reads from here on
/// without a scope). Mirrors `agent.secret_scope.set_multiplex_active`.
pub fn set_multiplex_active(active: bool) {
    MULTIPLEX_ACTIVE.store(active, Ordering::SeqCst);
}

/// True in a multiplexing process. Mirrors `is_multiplex_active`.
pub fn is_multiplex_active() -> bool {
    MULTIPLEX_ACTIVE.load(Ordering::SeqCst)
}

/// Install the active profile's secret mapping; `None` clears. Mirrors
/// `set_secret_scope` (the token/reset pair is caller-managed here).
pub fn set_secret_scope(secrets: Option<BTreeMap<String, String>>) {
    if let Ok(mut slot) = scope_cell().lock() {
        *slot = secrets;
    }
}

/// The active secret mapping, or `None` when no scope is installed. Mirrors
/// `current_secret_scope`.
pub fn current_secret_scope() -> Option<BTreeMap<String, String>> {
    scope_cell().lock().ok().and_then(|slot| slot.clone())
}

fn environ_or(name: &str, default: Option<&str>) -> Option<String> {
    match std::env::var(name) {
        Ok(val) => Some(val),
        Err(_) => default.map(str::to_string),
    }
}

/// Resolve a credential by env-var name, honoring the active profile scope.
///
/// PARITY: `agent.secret_scope.get_secret` (lines 248-279): globals always
/// read `os.environ`; with a scope installed a miss returns `default` under
/// multiplexing but falls through to `os.environ` otherwise (single-profile
/// overlay); with no scope multiplexing raises fail-closed, otherwise reads
/// `os.environ`.
pub fn get_secret(
    name: &str,
    default: Option<&str>,
) -> Result<Option<String>, UnscopedSecretError> {
    if is_global_env(name) {
        return Ok(environ_or(name, default));
    }
    if let Some(scope) = current_secret_scope() {
        if let Some(val) = scope.get(name) {
            return Ok(Some(val.clone()));
        }
        if is_multiplex_active() {
            return Ok(default.map(str::to_string));
        }
        return Ok(environ_or(name, default));
    }
    if is_multiplex_active() {
        return Err(UnscopedSecretError {
            secret_name: name.to_string(),
            detail: format!(
                "get_secret({name:?}) called with no profile secret scope active while multiplexing is on"
            ),
        });
    }
    Ok(environ_or(name, default))
}

/// Resolve an allowlisted variable without crossing profile boundaries.
/// `fallback` is what the caller would have forwarded before secret scopes
/// existed. An active multiplex scope is authoritative; an unscoped read
/// raises fail-closed.
///
/// PARITY: `resolve_passthrough_value` (upstream lines 150-166), including
/// the global-override short-circuit and the single-profile passthrough of
/// `fallback` with no env read when no scope is installed.
pub fn resolve_passthrough_value(
    name: &str,
    fallback: Option<&str>,
) -> Result<Option<String>, UnscopedSecretError> {
    if is_global_env(name) && fallback.is_some() {
        return Ok(fallback.map(str::to_string));
    }
    let multiplex_active = is_multiplex_active();
    if current_secret_scope().is_none() {
        if multiplex_active {
            return get_secret(name, None);
        }
        return Ok(fallback.map(str::to_string));
    }
    get_secret(name, if multiplex_active { None } else { fallback })
}

/// Declared passthrough names the bound profile scope supplies but the env
/// being filtered (`present`) lacks. Reads the bound scope alone: never
/// `os.environ`, never another profile. Empty without a scope.
///
/// PARITY: `scoped_passthrough_additions` (upstream lines 169-189).
pub fn scoped_passthrough_additions<I>(present: I) -> BTreeMap<String, String>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let Some(scope) = current_secret_scope() else {
        return BTreeMap::new();
    };
    let present: BTreeSet<String> = present
        .into_iter()
        .map(|n| n.as_ref().to_string())
        .collect();
    let mut additions = BTreeMap::new();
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

// ── test seams ──────────────────────────────────────────────────────────────

/// Feed the config allowlist (`terminal.env_passthrough`) the way the config
/// crate will; `None` restores the unported-loader path. Clears the per-home
/// cache so the next read sees the new source.
#[doc(hidden)]
pub fn set_config_passthrough_for_tests(entries: Option<Vec<String>>) {
    *config_override().lock().unwrap() = entries;
    config_cache().lock().unwrap().clear();
}

/// Clear the cached config allowlist (mirrors the fixture's
/// `_config_passthrough.clear()`).
#[doc(hidden)]
pub fn clear_config_cache_for_tests() {
    config_cache().lock().unwrap().clear();
}

/// Supply the dynamic deny names (adapter manifests, config key pointers),
/// upper-folded at read time like upstream's per-call set.
#[doc(hidden)]
pub fn set_dynamic_blocked_for_tests(names: Vec<String>) {
    *dynamic_blocked().lock().unwrap() = names.into_iter().collect();
}

/// Simulate the provider-blocklist import failure: every name is treated as a
/// protected credential (upstream fail-closed path).
#[doc(hidden)]
pub fn set_blocklist_unavailable_for_tests(unavailable: bool) {
    BLOCKLIST_UNAVAILABLE.store(unavailable, Ordering::SeqCst);
}

/// Full state reset between parity tests (mirrors the upstream autouse
/// fixture plus the seam state this port adds).
#[doc(hidden)]
pub fn reset_for_tests() {
    clear_env_passthrough();
    clear_config_cache_for_tests();
    set_multiplex_active(false);
    set_secret_scope(None);
    set_config_passthrough_for_tests(None);
    clear_config_cache_for_tests();
    set_dynamic_blocked_for_tests(Vec::new());
    set_blocklist_unavailable_for_tests(false);
}
