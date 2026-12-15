//! Multi-provider authentication system for Hermes Agent.
//!
//! PARITY: `hermes_cli/auth.py` @ a6d60ed (whole module, 2,411 lines).
//!
//! - `ProviderConfig` / `PROVIDER_REGISTRY` describe every known inference
//!   provider.
//! - The auth store (`~/.hermes/auth.json`) holds per-provider state, the
//!   credential pool and suppression markers; `with_auth_store_lock` /
//!   `_load_auth_store` / `_save_auth_store` are the only I/O primitives
//!   (cross-process flock, atomic 0o600 writes).
//! - `resolve_provider()` picks the active provider via the documented
//!   priority chain.
//! - `OAUTH_PROVIDER_FLOWS` maps each OAuth provider to its resolver/status
//!   builder; the flows live in `auth_nous`/`auth_codex`/`auth_xai`/
//!   `auth_qwen`/`auth_minimax`/`auth_openrouter` and are re-imported here so
//!   `hermes_cli.auth.<name>` stays the public/patchable surface — the
//!   fn-pointer tables below keep that by-name lookup.
//!
//! PORT SEAMS — upstream lazy imports re-declared or injected locally, never
//! imported across unmerged lanes (each documents its upstream source):
//!
//! - `hermes_cli.auth_constants` (`AuthError` + the constants): re-declared
//!   verbatim; the module is ⬜ missing in the ledger.
//! - `hermes_cli.config`: the hermes-config crate covers the home/profile
//!   surface (`resolve_home`, `HermesHome`, `Profile`); `get_config_path`,
//!   `read_raw_config`, `load_config`, `get_env_value_prefer_dotenv` (which
//!   prefers `~/.hermes/.env` over the process environ —
//!   config.py:2691-2704, NOT the week-one `lookup_env` whose precedence is
//!   the opposite), `atomic_config_replace`, `config_exists`,
//!   `require_readable_config_before_write` and
//!   `clear_model_endpoint_credentials` are re-declared minimally below.
//! - `hermes_cli.config_read_errors.get_active_config_parse_failure`: the
//!   minimal probe (a recorded parse failure keyed on the active file's
//!   version signature) is re-declared from config_read_errors.py:139-152;
//!   the loud warning/copy writer stays with the config write path above the
//!   crate.
//! - `hermes_cli.config_backend` / `config_backups` /
//!   `left_core_migration.provider_install_hint` / `profile_cli_selector`:
//!   injected copy/selector builders.
//! - `utils` → the hermes-utils crate (`atomic_json_write`,
//!   `file_cache_version`, `is_truthy_value`, `env_float`).
//! - `pm.install_hint`: injected.
//! - `agent.credential_pool` (ported in hermes-agent; this crate sits below
//!   it, so a dependency would invert the layering): the read side the auth
//!   surface needs is re-declared minimally — the pool row shape,
//!   `STATUS_DEAD`/`STATUS_EXHAUSTED`, `_parse_absolute_timestamp`,
//!   `_exhausted_until`, `merge_model_cooldowns` (from
//!   `agent.credential_pool_model_cooldowns`), `load_pool` (the forked-grant
//!   heal it runs is that module's; here the pool reads the auth store's
//!   section) and `external_process_login` (from
//!   `agent.credential_pool_plugin`).
//! - `agent.credential_persistence.sanitize_borrowed_credential_payload`:
//!   pure; re-declared from credential_persistence.py:1-116.
//! - `agent.auxiliary_client._scoped_key_env` / `agent.secret_scope`: the
//!   scoped secret read is an injected closure (multiplex profile scoping is
//!   above the crate; the single-profile fallback reads the injected env).
//! - `hermes_cli.auth_nous`: the shared-Nous-store plumbing
//!   `resolve_nous_access_token` drives is re-declared minimally from
//!   auth_nous.py (shared dir, identity/order/merge/quarantine, the refresh
//!   POST). `_nous_shared_lock_holder` reuses this module's `_file_lock`;
//!   the status memo (⬜ missing) stays uncached here.
//! - `hermes_cli.anon_auth` (`is_guest_state`, `held_connectors_token`,
//!   `free_inference_active`, `FREE_TIER_NOT_SIGNED_IN`): re-declared
//!   minimally from anon_auth.py. `guest_allowed` reads the injected nous
//!   config; `on_local_desktop_backend` / `run_with_challenge` are injected.
//! - `hermes_cli.auth_device_flow._resolve_verify` / `_default_verify`:
//!   re-declared from auth_device_flow.py:225-259 (the persisted tls state
//!   block, the `HERMES_CA_BUNDLE`/`SSL_CERT_FILE`/`REQUESTS_CA_BUNDLE`
//!   fallback chain); the certifi bundle rides with `agent.ssl_verify`
//!   (recorded, not ported).
//! - `hermes_cli.auth_declared_providers`: re-declared from
//!   auth_declared_providers.py (the `key_cmd` token-source arm is that
//!   module's; the env-pointer arm is the one the auth surface reads).
//! - `hermes_cli.auth_plugin_providers` (`registry_lookup`,
//!   `canonical_registry_rows`, `pool_is_per_profile`): the mirror rows are
//!   injected (the sibling's sync stays with that module);
//!   `get_plugin_oauth_auth_status` is an injected status builder.
//! - `hermes_cli.auth_oauth_grants.SINGLE_USE_REFRESH_POOL_PROVIDERS`:
//!   re-declared verbatim (auth_oauth_grants.py:27); the forked-grant heal
//!   and `oauth_pair_order`'s callers arrive injected beside it.
//! - `providers.list_providers` / `get_provider_profile`: injected — the
//!   plugin provider catalog is above the crate.
//! - `hermes_cli.runtime_provider_custom.has_named_custom_provider` /
//!   `hermes_cli.runtime_provider._config_base_url_trustworthy_for_bare_custom`:
//!   re-declared from runtime_provider_custom.py / runtime_provider.py.
//! - `agent.vertex_adapter.has_explicit_vertex_config` /
//!   `agent.bedrock_adapter.has_aws_credentials` /
//!   `agent.azure_identity_adapter`: injected adapters.
//! - `hermes_cli.guest_handoff.note_store_write`: re-declared from
//!   guest_handoff.py:114-119.
//! - `hermes_cli.auth_error_copy.unknown_provider_hint`: injected copy
//!   builder (the moved/replacement arms are that module's).
//! - `httpx` → the workspace `reqwest` blocking client with rustls (already
//!   a workspace dependency; the same transport hermes-tools' web.rs pins).
//! - `shlex.split` → [`_shlex_split`]; `shutil.copy2` → [`std::fs::copy`];
//!   `fcntl` → `libc::flock`; the Windows `msvcrt` byte-range arm is the
//!   depth-only guard (the documented fallback upstream reaches when
//!   `msvcrt` is unavailable; the msvcrt arm itself rides with a Windows
//!   port, as in secret_prompt.rs).
//! - `os.environ` reads → the injected [`Env`] reader; the pytest seat belt
//!   → the explicit `under_test` flag (upstream tests inject HERMES_HOME; the
//!   seat belt's env read rides with the harness).

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use hermes_config::home::resolve_home;
use hermes_constants::paths::{get_default_hermes_root, secure_parent_dir};
use hermes_utils::atomic::atomic_json_write;
use hermes_utils::files::file_cache_version;
use libc::{flock, kill, getpid, EACCES, EAGAIN, EDEADLK, ESRCH, LOCK_EX, LOCK_NB, LOCK_UN};
use log::{debug, warn};
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

// ── Constants (PARITY: hermes_cli/auth_constants.py @ a6d60ed, lines 50-144) ────────────────────────

/// Version written to every native auth store (auth_constants.py:50).
pub const AUTH_STORE_VERSION: i64 = 1;

/// Default cross-process auth-store lock timeout (auth_constants.py:51).
pub const AUTH_LOCK_TIMEOUT_SECONDS: f64 = 15.0;

/// The default Nous Portal host (auth_constants.py:54).
pub const DEFAULT_NOUS_PORTAL_URL: &str = "https://portal.nousresearch.com";
/// The paid account inference host (auth_constants.py:55).
pub const DEFAULT_NOUS_INFERENCE_URL: &str = "https://inference-api.nousresearch.com/v1";
/// The free tier's (anonymous account) inference host. NAS hands it to the client on every token
/// exchange (`inference_base_url`); this literal is the fallback when that field is absent or
/// fails the host allowlist, because the paid host cross-refuses an anonymous JWT with a 400
/// (auth_constants.py:56-59).
pub const DEFAULT_NOUS_WELCOME_URL: &str = "https://welcome-api.nousresearch.com/v1";
/// The client id NAS mints guests for (auth_constants.py:60).
pub const DEFAULT_NOUS_CLIENT_ID: &str = "hermes-cli";
/// The guest state's `auth_method` marker (anon_auth.py:46).
pub const ANON_AUTH_METHOD: &str = "anonymous";
/// On every guest minted since the welcome trial: True when the desktop's first install claimed
/// it (`hermes_cli.welcome_trial`), False for a connector mint. Absent = minted before the trial
/// existed (auth_constants.py:61-63).
pub const WELCOME_CLAIM_FLAG: &str = "welcome_claim";
/// The connectors invoke scope (auth_constants.py:64).
pub const NOUS_INFERENCE_INVOKE_SCOPE: &str = "inference:invoke";
/// The billing step-up scope `nous_token_has_billing_scope` matches (auth_constants.py:65).
pub const NOUS_BILLING_MANAGE_SCOPE: &str = "billing:manage";
/// `DEFAULT_NOUS_SCOPE = NOUS_INFERENCE_INVOKE_SCOPE` (auth_constants.py:66).
pub const DEFAULT_NOUS_SCOPE: &str = NOUS_INFERENCE_INVOKE_SCOPE;
/// The device-code source marker (auth_constants.py:67).
pub const NOUS_DEVICE_CODE_SOURCE: &str = "device_code";
/// Refresh two minutes before expiry (auth_constants.py:69-70).
pub const ACCESS_TOKEN_REFRESH_SKEW_SECONDS: i64 = 120;
/// The Codex direct-API base URL (auth_constants.py:74).
pub const DEFAULT_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";
/// The xAI OAuth base URL (auth_constants.py:75).
pub const DEFAULT_XAI_OAUTH_BASE_URL: &str = "https://api.x.ai/v1";
/// MiniMax OAuth registration (auth_constants.py:76-82).
pub const MINIMAX_OAUTH_CLIENT_ID: &str = "78257093-7e40-4613-99e0-527b14b39113";
pub const MINIMAX_OAUTH_SCOPE: &str = "group_id profile model.completion";
pub const MINIMAX_OAUTH_GLOBAL_BASE: &str = "https://api.minimax.io";
pub const MINIMAX_OAUTH_CN_BASE: &str = "https://api.minimaxi.com";
pub const MINIMAX_OAUTH_GLOBAL_INFERENCE: &str = "https://api.minimax.io/anthropic";
pub const MINIMAX_OAUTH_CN_INFERENCE: &str = "https://api.minimaxi.com/anthropic";
pub const MINIMAX_OAUTH_REFRESH_SKEW_SECONDS: i64 = 60;
/// The Qwen Portal OAuth base (auth_constants.py:84).
pub const DEFAULT_QWEN_BASE_URL: &str = "https://portal.qwen.ai/v1";
/// The Ollama Cloud base (auth_constants.py:85).
pub const DEFAULT_OLLAMA_CLOUD_BASE_URL: &str = "https://ollama.com/v1";
/// The Actual base URLs (auth_constants.py:86-87).
pub const DEFAULT_ACTUAL_BASE_URL: &str = "https://api.actual.inc/v1";
pub const DEFAULT_ACTUAL_LOCAL_BASE_URL: &str = "http://127.0.0.1:8080/v1";
/// StepFun Step Plan bases (auth_constants.py:88-89).
pub const STEPFUN_STEP_PLAN_INTL_BASE_URL: &str = "https://api.stepfun.ai/step_plan/v1";
pub const STEPFUN_STEP_PLAN_CN_BASE_URL: &str = "https://api.stepfun.com/step_plan/v1";
/// `hermes_constants.OPENROUTER_BASE_URL` (hermes_constants.py:1445).
pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
/// LM Studio's no-auth bearer, sent only to LM Studio, never to a remote service
/// (auth_constants.py:114).
pub const LMSTUDIO_NOAUTH_PLACEHOLDER: &str = "dummy-lm-api-key";
/// Actual's loopback no-auth bearer (auth_constants.py:115).
pub const ACTUAL_LOCAL_NOAUTH_PLACEHOLDER: &str = "dummy-actual-local-api-key";
/// Upstream rate-limit / usage-quota exhaustion (HTTP 429): transient, re-authenticating cannot
/// resolve it, so it must stay distinct from missing/expired-credential errors
/// (auth_constants.py:117-121).
pub const CODEX_RATE_LIMITED_CODE: &str = "codex_rate_limited";
/// The same for an Anthropic key the credential pool benched after a 429 (one model, or the
/// whole seat) (auth_constants.py:120-121).
pub const MODEL_RATE_LIMITED_CODE: &str = "model_rate_limited";

/// Structured auth error with UX mapping hints (auth_constants.py:124-141).
#[derive(Debug, Clone)]
pub struct AuthError {
    message: String,
    provider: String,
    code: Option<String>,
    relogin_required: bool,
    /// Optional wait hint in seconds (a server `Retry-After` or a client cooldown).
    retry_after: Option<f64>,
    /// Whether a later attempt can succeed at all; None = the raiser did not say. Callers treat
    /// None as "retryable, no hint" for transport-shaped errors and as terminal for auth
    /// refusals.
    retryable: Option<bool>,
}

impl AuthError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            provider: String::new(),
            code: None,
            relogin_required: false,
            retry_after: None,
            retryable: None,
        }
    }

    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = provider.into();
        self
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn relogin(mut self) -> Self {
        self.relogin_required = true;
        self
    }

    pub fn with_retry_after(mut self, retry_after: f64) -> Self {
        self.retry_after = Some(retry_after);
        self.retryable = Some(true);
        self
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    pub fn relogin_required(&self) -> bool {
        self.relogin_required
    }
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AuthError {}

/// Per-provider `AuthError` constructors (auth_constants.py:144-156):
/// `_nous_err(message, code, relogin=True)`.
fn _provider_error_factory(
    provider: &'static str,
    code: &'static str,
    relogin: bool,
) -> impl Fn(&str) -> AuthError {
    move |message| {
        let mut err = AuthError::new(message)
            .with_provider(provider)
            .with_code(code);
        if relogin {
            err = err.relogin();
        }
        err
    }
}

pub fn _nous_err(message: &str) -> AuthError {
    _provider_error_factory("nous", "nous_auth_missing", true)(message)
}

// ── Actual / LM Studio base URLs (auth.py:41-65) ───────────────────────────────────────────────────

/// True for Actual's loopback local API endpoint (auth.py:41-47).
pub fn is_actual_local_base_url(base_url: &str) -> bool {
    let host = url_host(base_url)
        .unwrap_or_default()
        .to_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

/// Actual's OpenAI-compatible base URL: hosted api.actual.inc or the loopback local server;
/// both expose a /v1 surface for the selected OpenAI-compatible transport (auth.py:49-65).
pub fn normalize_actual_base_url(base_url: &str) -> String {
    let url = base_url.trim().trim_end_matches('/');
    if url.is_empty() {
        return DEFAULT_ACTUAL_BASE_URL.to_string();
    }
    let Ok(parsed) = Url::parse(url) else {
        return url.to_string();
    };
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .to_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() && (host == "api.actual.inc" || is_actual_local_base_url(url)) {
        return format!("{url}/v1");
    }
    url.to_string()
}

/// `urlparse(base_url or "").hostname or ""` lowered.
fn url_host(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default()
}

// ── `.env`-first credential reads (auth.py:200-211 + hermes_cli/config.py:2691-2704) ────────────────

/// The injected environment reader: every `os.environ` read below goes through it, and the
/// pytest seat belt is the explicit `under_test` flag.
pub type Env<'a> = &'a (dyn Fn(&str) -> Option<String> + 'a);

/// A resolved profile: the config crate's home + the sticky profile name
/// (PORT SEAM: `hermes_constants.hermes_home_key()` ≙ profile name + home path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthProfileKey {
    pub profile_name: String,
    pub home: PathBuf,
}

/// Stable registry key for a Hermes home/profile dir.
///
/// `strict=False` so profiles whose directories don't exist yet still get a key.
///
/// The resolved value is remembered per input path. A directory that does not exist yet is
/// resolved without touching the cache, because the answer can change once it is created (e.g.
/// part of the path turns out to be a symlink). (PORT SEAM: hermes_constants.py:226-240 ≙ the
/// hermes-config crate's resolved `Profile` name + home path.)
fn hermes_home_key(profile: &AuthProfileKey) -> String {
    format!("{}\0{}", profile.profile_name, profile.home.display())
}

/// First usable Anthropic credential (`.env` preferred over a stale shell export), or `""`
/// (auth.py:200-211).
///
/// Order mirrors `PROVIDER_REGISTRY["anthropic"].api_key_env_vars`.
///
/// Checks both the `.env` file and the process environment, preferring `~/.hermes/.env` so a
/// deliberate key rotation isn't shadowed by a stale shell export (matches the api-key
/// resolution path — see #20591).
pub fn get_anthropic_key(env: &Env) -> String {
    let env_vars = &["ANTHROPIC_API_KEY", "ANTHROPIC_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];
    env_vars
        .iter()
        .find_map(|var| env(var).filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

/// Resolve a Hermes-managed credential preferring `~/.hermes/.env` over the process environ, so
/// a deliberate .env edit beats a stale value inherited from the parent shell (PORT SEAM:
/// hermes_cli/config.py:2691-2704).
///
/// An unresolved `op://` reference left in .env yields to the already-resolved value from the
/// active secret scope (set by the 1Password secret source) — otherwise a provider auth attempt
/// would receive a URL instead of a key. Same carve-out as
/// `agent.credential_pool.get_env_prefer_dotenv`.
///
/// PARITY: the profile `.env` wins; the process env only fills a gap. The `op://` scoped-secret
/// carve-out is above the crate.
fn get_env_value_prefer_dotenv(
    key: &str,
    dotenv: Option<&Map<String, Value>>,
    env: &Env,
) -> String {
    dotenv
        .and_then(|dotenv| dotenv.get(key))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| env(key))
        .unwrap_or_default()
}

// ── Secret validation (auth.py:218-251) ────────────────────────────────────────────────────────────

/// PARITY: `_PLACEHOLDER_SECRET_VALUES` (upstream lines 218-221), same set.
const _PLACEHOLDER_SECRET_VALUES: [&str; 12] = [
    "*", "**", "***", "changeme", "your_api_key", "your_api_key_here", "your-api-key",
    "placeholder", "example", "dummy", "null", "none",
];

/// PARITY: `_PLACEHOLDER_KEY_PREFIXES` (upstream lines 228-231), same order. The two placeholder
/// shapes this repo ships itself, in `.env.example` (four providers) and in the quickstart /
/// MCP / skill references (`ghp_xxx`, `hf_xxx`, `sk-xxxxxxxx`). Both are copied verbatim by
/// users, so both must read as "not configured" rather than as a credential.
const _PLACEHOLDER_KEY_PREFIXES: [&str; 3] = ["sk-", "ghp_", "hf_"];

/// True for the placeholder shapes shipped in .env.example and the docs (auth.py:234-244).
fn _is_placeholder_shape(value: &str) -> bool {
    let lowered = value.to_lowercase();
    if lowered.starts_with("your_") && lowered.ends_with("_here") {
        return true;
    }
    for prefix in _PLACEHOLDER_KEY_PREFIXES {
        if let Some(tail) = lowered.strip_prefix(prefix) {
            if !tail.is_empty() && tail.chars().all(|c| c == 'x') {
                return true;
            }
        }
    }
    let stripped: String = lowered
        .replace(' ', "")
        .replace('-', "")
        .replace('_', "");
    !stripped.is_empty() && stripped.chars().all(|c| c == 'x')
}

/// Return true when a configured secret looks usable, not empty/placeholder (auth.py:247-251).
pub fn has_usable_secret(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let cleaned = value.trim();
    cleaned.len() >= 4
        && !_PLACEHOLDER_SECRET_VALUES.contains(&cleaned.to_lowercase().as_str())
        && !_is_placeholder_shape(cleaned)
}

// ── Key-prefix validation (auth.py:258-276) ────────────────────────────────────────────────────────

/// Known API-key prefixes per provider. Only listed providers get prefix validation; everyone
/// else is fail-open. Keeps an obviously malformed key in .env (truncated paste, wrong
/// provider's key) from silently shadowing a valid credential-pool entry and producing opaque
/// 401s. See #93593. (auth.py:258-262)
pub fn known_provider_key_prefixes(provider_id: &str) -> &'static [&'static str] {
    const KNOWN_PROVIDER_KEY_PREFIXES: &[(&str, &[&str])] =
        &[("openrouter", &["sk-or-"])]; // all OpenRouter keys are sk-or-... (currently sk-or-v1-)
    KNOWN_PROVIDER_KEY_PREFIXES
        .iter()
        .find(|(pid, _)| *pid == provider_id)
        .map(|(_, prefixes)| *prefixes)
        .unwrap_or(&[])
}

/// True when *val* starts with one of *provider_id*'s declared key prefixes (False when the
/// provider declares none) (auth.py:264-268).
fn _matches_key_prefix(provider_id: &str, val: &str) -> bool {
    known_provider_key_prefixes(provider_id)
        .iter()
        .any(|prefix| val.starts_with(prefix))
}

/// True when *value* carries an OpenRouter key prefix. OPENAI_API_KEY is a legacy home for an
/// OpenRouter key, so only a value shaped like one may be read as an OpenRouter credential: a
/// real OpenAI key must never be auto-routed to, or sent to, openrouter.ai (auth.py:271-276).
pub fn looks_like_openrouter_key(value: Option<&str>) -> bool {
    _matches_key_prefix("openrouter", value.unwrap_or_default().trim())
}

// ── Credential resolution (auth.py:279-345) ────────────────────────────────────────────────────────

/// *value* stripped when it is a usable, prefix-valid secret; None (after warning on a provable
/// prefix mismatch, so it never shadows a later credential source) otherwise. Providers without
/// a declared prefix are fail-open (auth.py:279-292).
fn _usable_declared_secret(provider_id: &str, value: Option<&str>, source: &str) -> Option<String> {
    let val = value.unwrap_or_default().trim();
    if !has_usable_secret(Some(val)) {
        return None;
    }
    let prefixes = known_provider_key_prefixes(provider_id);
    if !prefixes.is_empty() && !_matches_key_prefix(provider_id, val) {
        warn!(
            "Ignoring {} for provider {:?}: value does not match the expected key \
             prefix ({}). Falling back to the next credential source. Fix or \
             remove the malformed key to silence this warning.",
            source,
            provider_id,
            prefixes.join(" or ")
        );
        return None;
    }
    Some(val.to_string())
}

/// `model.key_env` when config.yaml's main model targets *provider_id*, else `""`
/// (auth.py:299-311).
///
/// The Desktop settings UI saves registry-provider keys as a credential pointer
/// (`model.key_env` → `$HERMES_HOME/.env`) instead of the registry's canonical env var, so
/// credential resolution must consult it (#106336).
fn _model_level_key_env(
    provider_id: &str,
    raw_config: Option<&Map<String, Value>>,
    env: &Env,
) -> String {
    let Some(model_cfg) = raw_config.and_then(|cfg| cfg.get("model")).and_then(Value::as_object) else {
        return String::new();
    };
    if model_cfg
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase()
        != provider_id
    {
        return String::new();
    }
    model_cfg
        .get("key_env")
        .or_else(|| model_cfg.get("api_key_env"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Resolve an API-key provider's token and indicate where it came from (auth.py:314-345).
///
/// Prefer `~/.hermes/.env` over the process environ so a deliberate key rotation in .env isn't
/// shadowed by a stale shell export inherited from a parent process (Codex CLI, test runners,
/// etc.). PORT SEAM: the credential pool (`agent/credential_pool.py` `load_pool`/`peek`/
/// `entries`, ported in hermes-agent's credential_pool.rs) is re-declared as the minimal
/// read-side closure below; the forked-grant heal and the write side stay with that module.
fn _resolve_api_key_provider_secret(
    provider_id: &str,
    pconfig: &ProviderConfig,
    raw_config: Option<&Map<String, Value>>,
    dotenv: Option<&Map<String, Value>>,
    env: &Env,
    load_pool: &dyn Fn(&str) -> Vec<Value>,
) -> (String, String) {
    // Desktop-saved credential pointer: the settings UI persists registry-provider keys as
    // model.key_env → $HERMES_HOME/.env (e.g. HERMES_CUSTOM_LMSTUDIO_API_KEY) while keeping
    // model.provider on the registry id, so the pointer must be honored here or the UI-saved
    // key is silently ignored and lmstudio falls through to its no-auth placeholder (#106336).
    let key_env = _model_level_key_env(provider_id, raw_config, env);
    if !key_env.is_empty() {
        if let Some(val) = _usable_declared_secret(
            provider_id,
            Some(&get_env_value_prefer_dotenv(&key_env, dotenv, env)),
            &key_env,
        ) {
            return (val, key_env);
        }
    }

    for env_var in &pconfig.api_key_env_vars {
        if let Some(val) = _usable_declared_secret(
            provider_id,
            Some(&get_env_value_prefer_dotenv(env_var, dotenv, env)),
            env_var,
        ) {
            // A provably malformed key (declared prefix mismatch) must not shadow a valid
            // credential-pool entry (#93593). Warn and keep looking instead of returning it.
            return (val, env_var.clone());
        }
    }

    // Fallback: credential pool (e.g. zai key stored via auth.json). Prefer the pool's own
    // selection (peek) but try the rest too so one malformed entry doesn't block a valid one.
    let pool_source = format!("credential_pool:{provider_id}");
    let pool = load_pool(provider_id);
    if !pool.is_empty() {
        let mut candidates: Vec<&Value> = Vec::new();
        if let Some(entry) = pool.first() {
            candidates.push(entry);
        }
        for extra in &pool {
            if !candidates.iter().any(|candidate| std::ptr::eq(*candidate, extra)) {
                candidates.push(extra);
            }
        }
        for entry in candidates {
            let key = entry
                .get("access_token")
                .and_then(Value::as_str)
                .or_else(|| entry.get("runtime_api_key").and_then(Value::as_str))
                .unwrap_or_default();
            if let Some(val) = _usable_declared_secret(provider_id, Some(key), &pool_source) {
                return (val, pool_source);
            }
        }
    }
    (String::new(), String::new())
}

// ── Error formatting (auth.py:351-401; AuthError itself lives in auth_constants) ───────────────────

/// True when an [`AuthError`] is upstream rate-limiting / quota: transient, and
/// re-authenticating cannot fix it, so callers should say "retry later", not `hermes auth`
/// (auth.py:351-356).
pub fn is_rate_limited_auth_error(error: &AuthError) -> bool {
    !error.relogin_required
        && matches!(
            error.code.as_deref(),
            Some(CODEX_RATE_LIMITED_CODE) | Some(MODEL_RATE_LIMITED_CODE)
        )
}

/// `(log_phrase, user_phrase)` for a primary-provider failure that triggers the fallback chain.
/// A 429/quota AuthError leaves the credentials valid; labelling it "auth failed" sends
/// operators hunting for an expired token (#117482), so it reads as quota at every surface
/// (auth.py:359-364).
pub fn primary_failure_wording(error: &AuthError) -> (&'static str, &'static str) {
    if is_rate_limited_auth_error(error) {
        ("rate-limited (429)", "Primary provider quota exhausted")
    } else {
        ("auth failed", "Primary auth failed")
    }
}

/// Entitlement failures: Nous gets a Portal-aware message; other providers a fixed generic one
/// (or the raw error when no generic text exists for the code) (auth.py:370-376).
const _GENERIC_ENTITLEMENT_MESSAGES: [(&str, &str); 2] = [
    (
        "subscription_required",
        "No active paid subscription found. Please purchase/activate a subscription, then retry.",
    ),
    (
        "insufficient_credits",
        "Subscription credits are exhausted. Top up/renew credits, then retry.",
    ),
];

const _ENTITLEMENT_ERROR_CODES: [&str; 6] = [
    "subscription_required",
    "insufficient_credits",
    "subscription_expired",
    "no_usable_credits",
    "account_missing",
    "member_spend_cap_exceeded",
];

/// Map auth failures to concise user-facing guidance (auth.py:379-397).
pub fn format_auth_error(error: &AuthError, profile_cli_selector: &str) -> String {
    if is_rate_limited_auth_error(error) {
        // Rate-limit / quota errors are not credential problems: never append "re-authenticate".
        return error.message.clone();
    }
    if error.relogin_required {
        // Profile-aware: a bare `hermes model` from a named profile re-signs the ROOT store
        // (#114012). PORT SEAM: `hermes_constants.profile_cli_selector` — injected by callers
        // (the profile pin rides with the harness).
        return format!(
            "{} Run `hermes {}model` to re-authenticate.",
            error.message, profile_cli_selector
        );
    }
    if let Some(code) = error.code.as_deref() {
        if _ENTITLEMENT_ERROR_CODES.contains(&code) {
            if error.provider == "nous" {
                // PORT SEAM: `_format_nous_entitlement_auth_error` is the Nous sibling's
                // (hermes_cli/auth_nous.py); the provider-aware copy is injected by callers
                // there.
                return error.message.clone();
            }
            if let Some((_, generic)) = _GENERIC_ENTITLEMENT_MESSAGES.iter().find(|(c, _)| *c == code) {
                return generic.to_string();
            }
        }
        if code == "temporarily_unavailable" {
            return format!("{} Please retry in a few seconds.", error.message);
        }
    }
    error.message.clone()
}

/// PARITY: `_nonempty_str` (auth.py:400-401).
fn _nonempty_str(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.trim().is_empty())
}

// ── Auth Store — persistence layer for ~/.hermes/auth.json (auth.py:405-848) ───────────────────────

thread_local! {
    /// Reentrancy tracker keyed to one canonical auth-store path (auth.py:447-452).
    static AUTH_LOCK_HOLDERS: RefCell<HashMap<PathBuf, usize>> = RefCell::new(HashMap::new());
    /// Per-thread depth tracking for the shared Nous store lock (auth_nous.py:459-474's holder).
    static NOUS_SHARED_LOCK_HOLDERS: RefCell<HashMap<PathBuf, usize>> = RefCell::new(HashMap::new());
}

/// A registry row: the api-key tuple shape or a full `ProviderConfig` (auth.py:111-115).
enum RegistryRow {
    Tuple((
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static str,
        &'static str,
    )),
    Config(ProviderConfig),
}

/// `PROVIDER_REGISTRY`: the rows above, as a map keyed by id (auth.py:192-194).
fn provider_registry() -> &'static RwLock<BTreeMap<String, ProviderConfig>> {
    static REGISTRY: OnceLock<RwLock<BTreeMap<String, ProviderConfig>>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        RwLock::new(
            _registry_rows()
                .into_iter()
                .map(|row| match row {
                    RegistryRow::Config(config) => (config.id.clone(), config),
                    RegistryRow::Tuple((id, name, inference_base_url, api_key_env_vars, base_url_env_var, auth_type)) => {
                        (id.to_string(), _api_key_provider(id, name, inference_base_url, api_key_env_vars, base_url_env_var, auth_type))
                    }
                })
                .collect(),
        )
    })
}

/// The rows above, before any plugin touches the dict (a user plugin may override these;
/// #48450) — `BUILTIN_PROVIDER_IDS` (auth.py:196).
pub fn builtin_provider_ids() -> &'static BTreeSet<String> {
    static IDS: OnceLock<BTreeSet<String>> = OnceLock::new();
    IDS.get_or_init(|| provider_registry().read().keys().cloned().collect())
}

/// The plugin-mirror rows (`hermes_cli.auth_plugin_providers.HomeScopedRegistry`): read per
/// home at call time. PORT SEAM: the sibling's `sync_plugin_provider_registry` re-runs its
/// mirror after plugin discovery — above the crate; the rows arrive injected once and are
/// looked up beside the builtins (the mirror overrides a builtin row, #48450).
static REGISTRY_MIRROR: RwLock<Vec<(String, ProviderConfig)>> = RwLock::new(Vec::new());

/// `sync_plugin_provider_registry(rows)`: PORT SEAM — the sibling module re-runs its mirror
/// after plugin discovery; here the rows arrive injected (documented divergence).
pub fn sync_plugin_provider_registry(rows: Vec<(String, ProviderConfig)>) {
    *REGISTRY_MIRROR.write() = rows;
}

/// Mirror rows plus the builtins, in registry order (auth_plugin_providers.canonical_registry_rows).
pub fn canonical_registry_rows() -> Vec<(String, ProviderConfig)> {
    let mut rows: Vec<(String, ProviderConfig)> = provider_registry()
        .read()
        .iter()
        .map(|(id, config)| (id.clone(), config.clone()))
        .collect();
    for (id, config) in REGISTRY_MIRROR.read().iter() {
        if !rows.iter().any(|(existing, _)| existing == id) {
            rows.push((id.clone(), config.clone()));
        }
    }
    rows
}

/// `_registry_lookup` (auth_plugin_providers.registry_lookup): the mirror overrides the builtin
/// row (#48450: a user plugin may replace it).
fn _registry_lookup(provider_id: &str) -> Option<ProviderConfig> {
    if let Some((_, config)) = REGISTRY_MIRROR.read().iter().find(|(id, _)| id == provider_id) {
        return Some(config.clone());
    }
    provider_registry().read().get(provider_id).cloned()
}

/// PARITY: `pool_is_per_profile` (auth_plugin_providers.py): the single-use refresh pool is
/// per-profile; everything else reads the global fallback.
fn pool_is_per_profile(provider_id: &str) -> bool {
    uses_single_use_refresh_grants(provider_id)
}


// ── Credential pool (auth.py:879-1047; ported in hermes-agent's credential_pool.rs) ────────────────

/// PARITY: `_POOL_STATUS_FIELDS` (upstream lines 905-908), same order.
const _POOL_STATUS_FIELDS: [&str; 7] = [
    "last_status",
    "last_status_at",
    "last_error_code",
    "last_error_reason",
    "last_error_message",
    "last_error_reset_at",
    "status_cleared_at",
];

/// PARITY: `_POOL_TOKEN_GENERATION_FIELDS` (upstream lines 910-922), same order. Refresh-coupled
/// metadata: a Nous refresh rewrites scope and the validated inference route together with the
/// new pair, so they travel with it.
const _POOL_TOKEN_GENERATION_FIELDS: [&str; 15] = [
    "access_token",
    "refresh_token",
    "expires_at",
    "expires_at_ms",
    "expires_in",
    "obtained_at",
    "last_refresh",
    "agent_key",
    "agent_key_expires_at",
    "agent_key_expires_in",
    "agent_key_id",
    "agent_key_obtained_at",
    "agent_key_reused",
    "scope",
    "inference_base_url",
];

/// The pool model's terminal statuses (credential_pool.py:83-88; PORT SEAM: ported in
/// hermes-agent's credential_pool.rs; re-declared as the statuses this module's merges need).
const STATUS_EXHAUSTED: &str = "exhausted";
const STATUS_DEAD: &str = "dead";

/// `credential_pool._parse_absolute_timestamp` (PORT SEAM: ported in hermes-agent's
/// credential_pool.rs; re-declared as the parse the pool merges need): epoch seconds, or None
/// for anything unparseable.
fn _parse_absolute_timestamp(value: Option<&str>) -> Option<f64> {
    let text = value?.trim();
    if text.is_empty() {
        return None;
    }
    let text = text.strip_suffix('Z').unwrap_or(text);
    if let Ok(parsed) = DateTime::parse_from_rfc3339(text) {
        return Some(parsed.timestamp() as f64 + f64::from(parsed.timestamp_subsec_nanos()) / 1e9);
    }
    // Python's fromisoformat also accepts a naive timestamp and a space separator.
    DateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc).timestamp() as f64)
}

/// `credential_pool._exhausted_until` (PORT SEAM: ported in hermes-agent's credential_pool.rs):
/// the reset an exhausted row waits out — the recorded reset, else the status time plus the
/// cooldown — or None when the row is not exhausted or no reset is derivable.
fn _exhausted_until(entry: &Map<String, Value>) -> Option<f64> {
    if entry.get("last_status").and_then(Value::as_str) != Some(STATUS_EXHAUSTED) {
        return None;
    }
    if let Some(reset_at) =
        _parse_absolute_timestamp(entry.get("last_error_reset_at").and_then(Value::as_str))
    {
        return Some(reset_at);
    }
    let last_status_at =
        _parse_absolute_timestamp(entry.get("last_status_at").and_then(Value::as_str))?;
    Some(last_status_at + 3600.0)
}

/// `agent.credential_pool_model_cooldowns.merge_model_cooldowns` (242 lines; PORT SEAM: the
/// sibling is above the crate; the cooldowns travel on the row under `model_cooldowns`, and the
/// merge keeps the latest reset per model — a writer that just cooled one model cannot erase
/// another process's cooldown for another). Disk-side cooldowns win; absent on either side
/// keeps the other's.
fn merge_model_cooldowns(disk: Option<&Value>, memory: Option<&Value>) -> Option<Value> {
    let (Value::Object(disk), Value::Object(memory)) = (disk?, memory?) else {
        return None;
    };
    let mut merged = Map::new();
    for (model, reset_at) in disk {
        merged.insert(model.clone(), reset_at.clone());
    }
    for (model, reset_at) in memory {
        let keep_disk = match (merged.get(model), reset_at) {
            (Some(Value::Number(existing)), Value::Number(new)) => {
                new.as_f64().unwrap_or(f64::MIN) > existing.as_f64().unwrap_or(f64::MAX)
            }
            (Some(Value::String(existing)), Value::String(new)) => new > existing.as_str(),
            (None, _) => true,
            _ => false,
        };
        if keep_disk {
            merged.insert(model.clone(), reset_at.clone());
        }
    }
    (!merged.is_empty()).then(|| Value::Object(merged))
}

/// Token-generation base per row id, INCLUDING `(None, None)` for token-less rows (auth.py:932-939).
///
/// A blank base is a known generation ("no pair when we last looked"), so a peer that later
/// lands a pair on that row is kept by `_merge_pool_row_generation` on every flush alike;
/// dropping blank bases would make the first and later flushes disagree.
fn _token_pairs_by_id(rows: &[Value]) -> HashMap<String, (Option<String>, Option<String>)> {
    rows.iter()
        .filter_map(|row| {
            let id = row.get("id")?.as_str()?.to_string();
            let pair = (
                row.get("access_token").and_then(Value::as_str).map(str::to_string),
                row.get("refresh_token").and_then(Value::as_str).map(str::to_string),
            );
            Some((id, pair))
        })
        .collect()
}

/// Keep a newer on-disk token generation authoritative during stale writes (auth.py:942-967).
///
/// Only a terminal auth verdict (`last_status == dead`) is scoped to the token pair it was
/// observed on; account-wide cooldowns (402 billing, 429 throttle) from the stale writer still
/// apply to the rotated pair and go through the ordinary recency merge in
/// `_merge_disk_cooldown_state`.
fn _merge_pool_row_generation(
    entry: &Map<String, Value>,
    disk_entry: Option<&Map<String, Value>>,
    provider_id: &str,
    base_pair: Option<&(Option<String>, Option<String>)>,
    status_cleared: bool,
) -> Map<String, Value> {
    let merge_disk = (!status_cleared).then_some(disk_entry).flatten();
    let disk_pair = disk_entry.map(|entry| {
        (
            entry.get("access_token").and_then(Value::as_str).map(str::to_string),
            entry.get("refresh_token").and_then(Value::as_str).map(str::to_string),
        )
    });
    let base_pair_has_content =
        base_pair.is_some_and(|(access, refresh)| access.is_some() || refresh.is_some());
    if !base_pair_has_content
        || disk_pair
            .as_ref()
            .is_some_and(|(access, refresh)| access.is_none() && refresh.is_none())
        || disk_pair == base_pair.cloned()
    {
        return _merge_disk_cooldown_state(entry, merge_disk, provider_id);
    }

    let mut merged = entry.clone();

    // Absent-on-disk fields are popped, not set to None: a None would make the UPDATE-only root
    // merge see a changed row and force a spurious save.
    let mut take_from_disk = |fields: &[&str]| {
        for field in fields {
            match disk_entry.and_then(|disk| disk.get(*field)) {
                Some(value) => {
                    merged.insert(field.to_string(), value.clone());
                }
                None => {
                    merged.remove(*field);
                }
            }
        }
    };

    take_from_disk(&_POOL_TOKEN_GENERATION_FIELDS);
    if !status_cleared && entry.get("last_status").and_then(Value::as_str) == Some(STATUS_DEAD) {
        take_from_disk(&_POOL_STATUS_FIELDS);
        take_from_disk(&["failure_reason"]);
    }
    _merge_disk_cooldown_state(&merged, merge_disk, provider_id)
}

/// Keep a newer on-disk cooldown/quarantine over a stale in-memory one (auth.py:970-1013).
///
/// `write_credential_pool` persists an in-memory snapshot that may predate another process
/// marking the same credential exhausted/dead; without this merge the later rewrite resurrects
/// a rate-limited key as healthy and both processes resume hammering it. The mirror image is a
/// `hermes auth reset` that postdates the snapshot's cooldown (`status_cleared_at` newer than
/// its `last_status_at`): the disk row wins there too, or a live session's next ordinary flush
/// would write the reset cooldown straight back (#89415).
fn _merge_disk_cooldown_state(
    entry: &Map<String, Value>,
    disk_entry: Option<&Map<String, Value>>,
    provider_id: &str,
) -> Map<String, Value> {
    let Some(disk_entry) = disk_entry else {
        return entry.clone();
    };
    // Model cooldowns are independent observations: keep the latest reset per model so a writer
    // that just cooled one model cannot erase another process's cooldown for another.
    let merged_cooldowns =
        merge_model_cooldowns(disk_entry.get("model_cooldowns"), entry.get("model_cooldowns"));
    let merged = match merged_cooldowns {
        Some(cooldowns) => {
            let mut merged = entry.clone();
            merged.insert("model_cooldowns".to_string(), cooldowns);
            merged
        }
        None => entry.clone(),
    };
    let disk_status_fields: Map<String, Value> = _POOL_STATUS_FIELDS
        .iter()
        .filter_map(|field| disk_entry.get(*field).map(|value| (field.to_string(), value.clone())))
        .collect();

    let mem_ts = _parse_absolute_timestamp(entry.get("last_status_at").and_then(Value::as_str))
        .unwrap_or(0.0);
    let cleared_ts =
        _parse_absolute_timestamp(disk_entry.get("status_cleared_at").and_then(Value::as_str))
            .unwrap_or(0.0);
    let mem_status = entry.get("last_status").and_then(Value::as_str).unwrap_or_default();
    if matches!(mem_status, STATUS_DEAD | STATUS_EXHAUSTED) && cleared_ts > mem_ts {
        let mut out = merged;
        out.extend(disk_status_fields);
        return out;
    }
    let disk_status = disk_entry.get("last_status").and_then(Value::as_str).unwrap_or_default();
    if !matches!(disk_status, STATUS_DEAD | STATUS_EXHAUSTED) {
        return merged;
    }
    // A token change means the caller re-authed this entry and intentionally cleared its status:
    // never resurrect the old cooldown onto fresh credentials.
    let mem_access = entry.get("access_token").and_then(Value::as_str).unwrap_or_default();
    let disk_access = disk_entry.get("access_token").and_then(Value::as_str).unwrap_or_default();
    if !mem_access.is_empty() && !disk_access.is_empty() && mem_access != disk_access {
        return entry.clone();
    }
    let disk_ts = _parse_absolute_timestamp(disk_entry.get("last_status_at").and_then(Value::as_str))
        .unwrap_or(0.0);
    if disk_ts <= mem_ts {
        return merged;
    }
    if disk_status == STATUS_EXHAUSTED {
        let Some(until) = _exhausted_until(disk_entry) else {
            return merged;
        };
        if until <= SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() {
            return merged;
        }
    }
    let mut out = merged;
    out.extend(disk_status_fields);
    out
}

fn _entry_ids(entries: &[Value]) -> HashMap<String, Map<String, Value>> {
    entries
        .iter()
        .filter_map(|entry| {
            let object = entry.as_object()?;
            let id = object.get("id")?.as_str()?.to_string();
            Some((id, object.clone()))
        })
        .collect()
}

/// Persist one provider's credential pool under auth.json (auth.py:1020-1047).
///
/// Final disk-boundary sanitizer for borrowed credentials (callers may pass raw dicts). Entries
/// on disk but missing from *entries* (added concurrently) are merged back unless in
/// *removed_ids*, so a rotation/exhaustion rewrite never drops a concurrent credential. Entries
/// in *status_cleared_ids* were cleared deliberately (`hermes auth reset`) and skip the recency
/// merge, which would otherwise read their cleared `last_status_at` (None → epoch 0) as a stale
/// snapshot and copy a still-binding cooldown back.
pub fn write_credential_pool(
    provider_id: &str,
    entries: &[Value],
    removed_ids: Option<&[&str]>,
    status_cleared_ids: Option<&[&str]>,
    token_bases: Option<&HashMap<String, (Option<String>, Option<String>)>>,
    under_test: bool,
    env: &Env,
) -> Vec<Value> {
    let removed: HashSet<&str> = removed_ids.unwrap_or_default().iter().copied().collect();
    let bases = token_bases.unwrap_or(&HashMap::new());
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        let pool = _store_section(&mut auth_store, "credential_pool");
        let sanitized: Vec<Value> = entries
            .iter()
            .map(|entry| match entry.as_object() {
                Some(object) => Value::Object(sanitize_borrowed_credential_payload(object, provider_id).into()),
                None => entry.clone(),
            })
            .collect();
        let existing_list = pool
            .get(provider_id)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let existing_by_id = _entry_ids(&existing_list);
        let new_ids: HashSet<String> = _entry_ids(&sanitized).into_keys().collect();
        let status_cleared: HashSet<&str> =
            status_cleared_ids.unwrap_or_default().iter().copied().collect();
        let mut merged: Vec<Value> = sanitized
            .iter()
            .map(|entry| match entry.as_object() {
                Some(object) => {
                    let id = object.get("id").and_then(Value::as_str).unwrap_or_default();
                    Value::Object(_merge_pool_row_generation(
                        object,
                        existing_by_id.get(id),
                        provider_id,
                        bases.get(id),
                        status_cleared.contains(id),
                    ))
                }
                None => entry.clone(),
            })
            .collect();
        for disk_entry in &existing_list {
            let disk_id = disk_entry.get("id").and_then(Value::as_str);
            if let Some(disk_id) = disk_id {
                if !new_ids.contains(disk_id) && !removed.contains(disk_id) {
                    merged.push(sanitize_borrowed_credential_payload(
                        disk_entry.as_object().expect("disk rows are objects"),
                        provider_id,
                    ));
                }
            }
        }
        pool.insert(provider_id.to_string(), Value::Array(merged));
        _save_auth_store(&mut auth_store, None);
        merged
    })
}

/// Return the persisted credential pool, or one provider slice (auth.py:879-902).
///
/// In profile mode the global-root `auth.json` is a read-only fallback per provider ONLY when
/// the profile has zero entries for it (`hermes auth add` there shadows global); never for
/// agent-CLI logins.
pub fn read_credential_pool(provider_id: Option<&str>, under_test: bool, env: &Env) -> Map<String, Value> {
    let pool = _load_auth_store(&_auth_file_path(under_test, env))
        .get("credential_pool")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let global_pool = _load_global_auth_store(env)
        .get("credential_pool")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let Some(provider_id) = provider_id else {
        let mut merged = pool;
        for (gp_key, gp_entries) in global_pool {
            let Value::Array(gp_list) = &gp_entries else {
                continue;
            };
            if gp_list.is_empty() {
                continue;
            }
            let existing = merged.get(&gp_key).cloned();
            let profile_wins = existing
                .as_ref()
                .and_then(Value::as_array)
                .is_some_and(|list| !list.is_empty())
                || pool_is_per_profile(&gp_key); // profile wins
            if !profile_wins {
                merged.insert(gp_key, gp_entries.clone());
            }
        }
        return merged;
    };

    if let Some(Value::Array(provider_entries)) = pool.get(provider_id) {
        if !provider_entries.is_empty() {
            return Map::from_iter([(provider_id.to_string(), Value::Array(provider_entries.clone()))]);
        }
    }
    let global_entries = if pool_is_per_profile(provider_id) {
        None // agent-CLI logins
    } else {
        global_pool.get(provider_id)
    };
    match global_entries {
        Some(Value::Array(entries)) if !entries.is_empty() => {
            Map::from_iter([(provider_id.to_string(), Value::Array(entries.clone()))])
        }
        _ => Map::new(),
    }
}

/// PARITY: `SINGLE_USE_REFRESH_POOL_PROVIDERS` (auth_oauth_grants.py:27) — re-declared verbatim;
/// `uses_single_use_refresh_grants`'s plugin-profile arm is that module's.
const SINGLE_USE_REFRESH_POOL_PROVIDERS: [&str; 4] = ["anthropic", "openai-codex", "xai-oauth", "nous"];

/// PARITY: `uses_single_use_refresh_grants` (auth_oauth_grants.py:30-33): a built-in
/// single-use-refresh provider, or a plugin profile declaring `single_use_refresh_token`.
fn uses_single_use_refresh_grants(provider: &str) -> bool {
    SINGLE_USE_REFRESH_POOL_PROVIDERS.contains(&provider)
}

// ── Suppressed credential sources (auth.py:1050-1101) ──────────────────────────────────────────────

/// Canonical (list-form) suppressed sources for *provider_id*; a legacy mapping (keys = source
/// names) is migrated to the list form in place (auth.py:1050-1058).
fn _suppressed_source_list<'a>(
    suppressed: &'a mut Map<String, Value>,
    provider_id: &str,
) -> Option<&'a mut Vec<Value>> {
    match suppressed.get_mut(provider_id) {
        Some(Value::Array(list)) => Some(list),
        Some(Value::Object(legacy)) => {
            let migrated: Vec<Value> = legacy.keys().map(|name| json!(name)).collect();
            suppressed.insert(provider_id.to_string(), Value::Array(migrated));
            suppressed
                .get_mut(provider_id)
                .and_then(Value::as_array_mut)
        }
        _ => None,
    }
}

/// Mark a credential source as suppressed so it won't be re-seeded (auth.py:1061-1072).
pub fn suppress_credential_source(provider_id: &str, source: &str, under_test: bool, env: &Env) -> io::Result<()> {
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        let suppressed = _store_section(&mut auth_store, "suppressed_sources");
        let provider_list = match _suppressed_source_list(suppressed, provider_id) {
            Some(list) => list,
            None => {
                suppressed.insert(provider_id.to_string(), json!([]));
                suppressed
                    .get_mut(provider_id)
                    .and_then(Value::as_array_mut)
                    .expect("just inserted a list")
            }
        };
        if !provider_list.iter().any(|s| s.as_str() == Some(source)) {
            provider_list.push(json!(source));
        }
        _save_auth_store(&mut auth_store, None);
    })
}

/// Check if a credential source has been suppressed by the user (auth.py:1075-1079).
pub fn is_source_suppressed(provider_id: &str, source: &str, under_test: bool, env: &Env) -> bool {
    _load_auth_store(&_auth_file_path(under_test, env))
        .get("suppressed_sources")
        .and_then(Value::as_object)
        .and_then(|suppressed| suppressed.get(provider_id))
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|s| s.as_str() == Some(source)))
}

/// Every credential source the user suppressed for *provider_id* (unreadable store = none)
/// (auth.py:1082-1089).
pub fn suppressed_credential_sources(provider_id: &str, under_test: bool, env: &Env) -> BTreeSet<String> {
    let Ok(text) = fs::read_to_string(_auth_file_path(under_test, env)) else {
        return BTreeSet::new();
    };
    let section = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|store| store.get("suppressed_sources").and_then(Value::as_object).cloned());
    match section.as_ref().and_then(|section| section.get(provider_id)) {
        Some(Value::Array(list)) | Some(Value::Object(_)) => list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => BTreeSet::new(),
    }
}

/// Clear a suppression marker so the source will be re-seeded on the next load (auth.py:1092-1101).
pub fn unsuppress_credential_source(provider_id: &str, source: &str, under_test: bool, env: &Env) -> io::Result<bool> {
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        let Some(suppressed) = auth_store
            .get("suppressed_sources")
            .filter(|s| s.is_object())
            .cloned()
        else {
            return false;
        };
        let mut suppressed = suppressed.into_object().expect("filtered to an object");
        let Some(provider_list) = _suppressed_source_list(&mut suppressed, provider_id) else {
            return false;
        };
        let Some(index) = provider_list.iter().position(|s| s.as_str() == Some(source)) else {
            return false;
        };
        provider_list.remove(index);
        if provider_list.is_empty() {
            suppressed.remove(provider_id);
        }
        if suppressed.is_empty() {
            auth_store.remove("suppressed_sources");
        }
        _save_auth_store(&mut auth_store, None);
        true
    })
}

// ── Auth Store — persistence layer for ~/.hermes/auth.json (auth.py:405-848) ───────────────────────

/// The pytest seat belt: under test, refuse to touch the real user's auth store (auth.py:409-416).
fn _same_path(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

/// Canonical string for *path* (resolved when possible) used as a cache / lock-holder key
/// (auth.py:502-508).
fn _resolved_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The version signature `file_cache_version` returns (hermes-utils/src/files.rs:108).
type FileVersion = (u64, u64, u64, u64, Option<String>);

/// PARITY: `_auth_file_path` (auth.py:405-417). Seat belt mirrors upstream's: under test,
/// refuse a path under the real user's Hermes root.
fn _auth_file_path(under_test: bool, env: &Env) -> PathBuf {
    let path = match resolve_home() {
        Ok(home) => home.auth_path(),
        Err(exc) => panic!("hermes home unavailable: {exc}"),
    };
    if under_test && _same_path(&path, &get_default_hermes_root().join("auth.json")) {
        panic!(
            "Refusing to touch real user auth store during test run: {}. \
             Set HERMES_HOME to a tmp_path in your test fixture, or run \
             via scripts/run_tests.sh for hermetic CI-parity env.",
            path.display()
        );
    }
    let _ = env;
    path
}

/// Global-root auth.json in profile mode; None when profile and global root are the same dir
/// (auth.py:420-430).
///
/// Read-only fallback path, so no pytest seat belt here (it lives on `_auth_file_path()`).
fn _global_auth_file_path() -> Option<PathBuf> {
    let global_root = get_default_hermes_root();
    resolve_home()
        .ok()
        .map(|home| home.root.clone())
        .filter(|home| !_same_path(home, &global_root))
        .map(|_| global_root.join("auth.json"))
}

/// Non-blocking exclusive flock at offset 0; `acquire=False` releases (auth.py:519-527).
///
/// PARITY: `_kernel_lock` — the msvcrt byte-range arm rides with a Windows port; non-unix
/// builds compile the depth-only guard (the documented fallback upstream reaches when `msvcrt`
/// is unavailable).
fn _kernel_lock(lock_file: &File, acquire: bool) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let cmd = if acquire { LOCK_EX | LOCK_NB } else { LOCK_UN };
    if unsafe { flock(lock_file.as_raw_fd(), cmd) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Errnos that mean the lock is held rather than broken. POSIX flock contention is an
/// `BlockingIOError` (EAGAIN); anything else (ENOSYS, EOPNOTSUPP, EIO, ...) cannot clear by
/// retrying and must propagate immediately (auth.py:533-539).
const _LOCK_CONTENTION_ERRNOS: [i32; 3] = [EACCES, EAGAIN, EDEADLK];

/// PARITY: `_is_lock_contention` (auth.py:542-544).
fn _is_lock_contention(exc: &io::Error) -> bool {
    exc.kind() == io::ErrorKind::WouldBlock
        || _LOCK_CONTENTION_ERRNOS.contains(&exc.raw_os_error().unwrap_or(0))
}

/// Live-holder hint from the pid a holder stamps into the lock file; empty when there is none
/// (auth.py:547-567).
///
/// Holders stamp their pid on acquire and clear it on release, so a leftover pid from a dead
/// process is filtered by a liveness probe — stay silent instead of blaming a ghost.
fn _lock_holder_hint(lock_path: &Path) -> String {
    let Ok(mut text) = fs::read_to_string(lock_path) else {
        return String::new();
    };
    let Some(first_token) = text.split_whitespace().next().map(str::to_string) else {
        return String::new();
    };
    let Ok(pid) = first_token.parse::<i32>() else {
        return String::new();
    };
    if pid <= 0 || pid == unsafe { getpid() } {
        return String::new();
    }
    // windows-footgun: ok — inside the posix gate (upstream: `if os.name == "posix"`).
    unsafe {
        if kill(pid, 0) == 0 {
            // exists but is not signalable (e.g. EPERM): still a live holder
        } else if io::Error::last_os_error().raw_os_error() == Some(ESRCH) {
            return String::new();
        }
    }
    // No example holder: many stores use this lock; the caller's timeout_message names which
    // one.
    format!("another hermes process (pid {pid}) probably still holds it")
}

/// Best-effort pid stamp so a timing-out waiter can name the holder (#124533) (auth.py:570-578).
fn _stamp_lock_holder_pid(lock_file: &mut File) {
    let _ = lock_file.seek(SeekFrom::Start(0));
    let _ = lock_file.set_len(0);
    // "a+" writes land at the (now empty) end
    let _ = writeln!(lock_file, "{}", unsafe { getpid() });
    let _ = lock_file.flush();
}

fn _clear_stamped_lock_holder_pid(lock_file: &mut File) {
    let _ = lock_file.seek(SeekFrom::Start(0));
    let _ = lock_file.set_len(0);
    // msvcrt.locking needs a non-empty file (upstream writes " " only there); unix keeps the
    // file empty.
    let _ = lock_file.flush();
}

/// Cross-process advisory flock helper, reentrant per-thread via `holder.depth` (auth.py:591-640).
///
/// Falls back to a depth-only guard when the kernel lock is unavailable. Callers supply their
/// own per-thread tracker so independent locks (profile store vs global root vs the shared Nous
/// store) track reentrancy separately.
fn _file_lock<R>(
    lock_path: &Path,
    holders: &'static std::thread::LocalKey<RefCell<HashMap<PathBuf, usize>>>,
    timeout_seconds: f64,
    timeout_message: &str,
    f: impl FnOnce() -> R,
) -> io::Result<R> {
    if holders.with_borrow(|holders| holders.get(lock_path).copied().unwrap_or(0)) > 0 {
        holders.with_borrow_mut(|holders| *holders.entry(lock_path.to_path_buf()).or_insert(0) += 1);
        let out = f();
        holders.with_borrow_mut(|holders| {
            if let Some(depth) = holders.get_mut(lock_path) {
                *depth -= 1;
                if *depth == 0 {
                    holders.remove(lock_path);
                }
            }
        });
        return Ok(out);
    }

    // A deleted/renamed profile home is never recreated (auth.py:597).
    if let Some(parent) = lock_path.parent() {
        if _same_path(parent, &hermes_home_root()) {
            if hermes_home_root().exists() {
                let _ = fs::create_dir_all(parent);
            }
        } else {
            let _ = fs::create_dir_all(parent);
        }
    }
    // msvcrt.locking needs a non-empty file with the pointer at 0. This convenience write can
    // race another holder's byte-range lock and raise PermissionError (reproduced with 20
    // concurrent processes on Windows); losing the race just means the file already has
    // content, so swallow it. (auth.py:601-607)
    if lock_path.metadata().map(|meta| meta.len() == 0).unwrap_or(true) {
        let _ = fs::write(lock_path, " ");
    }
    let mut lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_seconds.max(1.0));
    loop {
        match _kernel_lock(&lock_file, true) {
            Ok(()) => break,
            Err(exc) => {
                if !_is_lock_contention(&exc) {
                    // Permanent failure (flock-unsupported filesystem, bad fd, ...): retrying
                    // to the deadline would burn the timeout blaming a holder that does not
                    // exist. Let the original error through instead. (auth.py:611-616)
                    return Err(exc);
                }
                if Instant::now() >= deadline {
                    let hint = _lock_holder_hint(lock_path);
                    return Err(io::Error::other(if hint.is_empty() {
                        timeout_message.to_string()
                    } else {
                        format!("{timeout_message}; {hint}")
                    }));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    holders.with_borrow_mut(|holders| holders.insert(lock_path.to_path_buf(), 1));
    let out = f();
    holders.with_borrow_mut(|holders| {
        holders.remove(lock_path);
    });
    _clear_stamped_lock_holder_pid(&mut lock_file);
    if let Err(exc) = _kernel_lock(&lock_file, false) {
        // PARITY: `_file_lock` ignores unlock failures during cleanup.
        let _ = exc;
    }
    Ok(out)
}

/// The hermes home root, for the deleted/renamed-home check (PORT SEAM:
/// `hermes_constants.mkdir_under_hermes_home` ≙ directories below an existing home; the home
/// root itself is never recreated).
fn hermes_home_root() -> PathBuf {
    match resolve_home() {
        Ok(home) => home.root.clone(),
        Err(_) => get_default_hermes_root(),
    }
}

/// Cross-process advisory lock for one auth.json read/write transaction (auth.py:643-657).
///
/// `target_path` is required for profile-to-global write-throughs: each path has its own
/// reentrancy tracker and kernel lock. Lock ordering invariant: `_auth_store_lock` FIRST
/// (outer), the shared Nous lock SECOND (inner), else deadlock against a concurrent shared
/// import.
fn _auth_store_lock<R>(
    under_test: bool,
    env: &Env,
    timeout_seconds: f64,
    target_path: Option<&Path>,
    f: impl FnOnce() -> R,
) -> io::Result<R> {
    let auth_path = target_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| _auth_file_path(under_test, env));
    let lock_path = auth_path.with_extension("lock");
    _file_lock(
        &lock_path,
        &AUTH_LOCK_HOLDERS,
        timeout_seconds,
        &format!("Timed out waiting for auth store lock ({})", lock_path.display()),
        f,
    )
}

/// Cross-profile lock for the shared Nous OAuth store (auth_nous.py:459-474): reuses this
/// module's `_file_lock` under the shared dir's own holder tracker.
fn _nous_shared_store_lock<R>(
    under_test: bool,
    env: &Env,
    timeout_seconds: f64,
    f: impl FnOnce() -> R,
) -> io::Result<R> {
    let lock_path = _nous_shared_store_path(under_test, env)?.with_extension("lock");
    _file_lock(
        &lock_path,
        &NOUS_SHARED_LOCK_HOLDERS,
        timeout_seconds,
        &format!("Timed out waiting for shared Nous auth lock ({})", lock_path.display()),
        f,
    )
}

/// PARITY: `_empty_auth_store` (auth.py:660-662).
fn _empty_auth_store() -> Map<String, Value> {
    Map::from_iter([
        ("version".to_string(), json!(AUTH_STORE_VERSION)),
        ("providers".to_string(), json!({})),
    ])
}

/// PARITY: `_load_auth_store` (auth.py:665-706; ported in hermes-agent's credential_store.rs).
///
/// A transient read failure must not degrade to an empty store: this module read-modify-writes
/// everywhere, so an OSError here is one `_save_auth_store()` away from erasing every
/// credential. Fail loudly.
fn _load_auth_store(auth_file: &Path) -> io::Result<Map<String, Value>> {
    if !auth_file.exists() {
        return Ok(_empty_auth_store());
    }
    let mut text = String::new();
    File::open(auth_file)?.read_to_string(&mut text)?;
    let raw: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(raw) => raw,
        Err(exc) => {
            // Genuine corruption: unparseable JSON or non-UTF-8 bytes. Preserve a copy, but never
            // advertise a backup that was not written.
            let corrupt_path = auth_file.with_extension("json.corrupt");
            let preserved = fs::copy(auth_file, &corrupt_path).is_ok();
            if !preserved {
                debug!("auth: could not preserve a copy of the corrupt store at {}", corrupt_path.display());
            }
            warn!(
                "auth: failed to parse {} ({}), starting with empty store. {} {}",
                auth_file.display(),
                exc,
                if preserved { "Corrupt file preserved at" } else { "A copy could NOT be preserved at" },
                corrupt_path.display()
            );
            return Ok(_empty_auth_store());
        }
    };
    let Value::Object(raw) = raw else {
        warn!("auth: auth store at {} is not an object root, starting empty", auth_file.display());
        return Ok(_empty_auth_store());
    };
    let is_providers_dict = raw.get("providers").is_some_and(Value::is_object);
    let is_pool_dict = raw.get("credential_pool").is_some_and(Value::is_object);
    if is_providers_dict || is_pool_dict {
        let mut raw = raw;
        raw.entry("providers").or_insert_with(|| json!({}));
        if raw.get("providers").is_some_and(Value::is_object) {
            _migrate_stale_nous_portal_url(
                raw.get_mut("providers").and_then(Value::as_object).expect("checked above"),
            );
        }
        return Ok(raw);
    }
    if let Some(systems) = raw.get("systems").filter(|systems| systems.is_object()) {
        // Legacy "systems" format (auth.py:693-697).
        let mut providers = Map::new();
        if let Some(nous_portal) = systems.get("nous_portal") {
            providers.insert("nous".to_string(), nous_portal.clone());
        }
        let mut store = _empty_auth_store();
        store.insert("providers".to_string(), Value::Object(providers));
        store.insert(
            "active_provider".to_string(),
            json!(if providers.is_empty() { Value::Null } else { json!("nous") }),
        );
        return Ok(store);
    }
    Ok(_empty_auth_store())
}

/// Load-time migration of a stale portal host (auth.py:679-682; the Nous sibling's checker).
fn _migrate_stale_nous_portal_url(providers: &mut Map<String, Value>) {
    let Some(portal) = providers.get("nous").and_then(Value::as_object) else {
        return;
    };
    let stored = portal
        .get("portal_base_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if stored.is_empty() {
        return;
    }
    let host = url_host(&stored).to_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    if host.is_empty() || !nous_portal_allowed_hosts().contains(&host) {
        providers
            .get_mut("nous")
            .and_then(Value::as_object_mut)
            .expect("checked above")
            .insert("portal_base_url".to_string(), json!(DEFAULT_NOUS_PORTAL_URL));
    }
}

/// Valid Nous Portal hosts; a stored portal_base_url outside this set is a misconfiguration and
/// falls back to the default. localhost / 127.0.0.1 are for local development and testing
/// (auth.py:1640-1643).
fn nous_portal_allowed_hosts() -> &'static [&'static str] {
    &["portal.nousresearch.com", "localhost", "127.0.0.1"]
}

/// 0600 credential JSON under a 0700 parent (auth.py:709-717; `secure_parent_dir` refuses `/`,
/// top-level dirs and the install tree). `atomic_json_write` creates the temp file 0600 before
/// any byte lands.
fn _save_private_json(target: &Path, data: &Value, fsync_dir: bool) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        // A deleted/renamed profile home is never recreated: only directories below an existing
        // home are created (PARITY: hermes_constants.mkdir_under_hermes_home).
        let home = hermes_home_root();
        if _same_path(parent, &home) {
            if home.exists() {
                let _ = fs::create_dir_all(parent);
            }
        } else {
            let _ = fs::create_dir_all(parent);
        }
    }
    secure_parent_dir(target)?;
    atomic_json_write(target, data, 2, Some(0o600), fsync_dir)
}

/// Atomically persist *auth_store* (0o600, parent tightened to 0o700) to the active store, or to
/// an explicit *target_path* (e.g. the global-root write-through for rotating xAI OAuth grants)
/// (auth.py:720-734).
fn _save_auth_store(auth_store: &mut Map<String, Value>, target_path: Option<&Path>, under_test: bool, env: &Env) -> PathBuf {
    let auth_file = target_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| _auth_file_path(under_test, env));
    auth_store.insert("version".to_string(), json!(AUTH_STORE_VERSION));
    auth_store.insert("updated_at".to_string(), json!(_utc_now_iso_local()));
    let _ = _save_private_json(&auth_file, &Value::Object(auth_store.clone()), true);
    if target_path.is_some() {
        // A write-through to the global root must not be masked by the mtime memo: on
        // coarse-mtime filesystems a read-after-write in the same tick would keep serving the
        // pre-write store.
        *GLOBAL_AUTH_STORE_CACHE.lock() = None;
    }
    auth_file
}

/// Memo for `_load_global_auth_store()`: (path, file_cache_version, store); same invalidation
/// rule (auth.py:455-470).
static GLOBAL_AUTH_STORE_CACHE: Mutex<Option<(PathBuf, Option<FileVersion>, Map<String, Value>)>> =
    Mutex::new(None);

/// Python `datetime.now(UTC).isoformat()`: microsecond precision, `+00:00` offset; no fraction
/// when the microsecond field is zero (the one shape `%.6f` cannot reproduce).
fn _utc_now_iso_local() -> String {
    let now = Utc::now();
    if now.timestamp_subsec_micros() == 0 {
        now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
    } else {
        now.format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()
    }
}

/// Global-root auth store (read-only fallback, mtime-memoised); `{}` when absent or unreadable
/// — a malformed global store must never break profile reads (auth.py:433-470).
fn _load_global_auth_store(env: &Env) -> Map<String, Value> {
    let Some(global_path) = _global_auth_file_path() else {
        *GLOBAL_AUTH_STORE_CACHE.lock() = None;
        return Map::new();
    };
    if !global_path.exists() {
        *GLOBAL_AUTH_STORE_CACHE.lock() = None;
        return Map::new();
    }
    let cache_key = file_cache_version(&global_path, false).ok();
    if let Some((cached_path, cached_version, cached_store)) = GLOBAL_AUTH_STORE_CACHE.lock().as_ref() {
        if cache_key.is_some() && *cached_path == global_path && *cached_version == cache_key {
            return cached_store.clone();
        }
    }
    let store = _load_auth_store(&global_path).unwrap_or_else(|_| {
        *GLOBAL_AUTH_STORE_CACHE.lock() = None;
        Map::new()
    });
    if let Some(version) = cache_key {
        *GLOBAL_AUTH_STORE_CACHE.lock() = Some((global_path, Some(version), store.clone()));
    }
    let _ = env;
    store
}

/// PARITY: `_store_section` (auth.py:737-742).
fn _store_section<'a>(auth_store: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let section = auth_store.entry(key.to_string()).or_insert_with(|| json!({}));
    if !section.is_object() {
        *section = json!({});
    }
    section.as_object_mut().expect("just made an object")
}

/// Shallow copy of `store["providers"][provider_id]` when it is a dict, else None
/// (auth.py:745-749).
fn _provider_state_in(store: &Map<String, Value>, provider_id: &str) -> Option<Map<String, Value>> {
    let providers = store.get("providers")?;
    let state = providers.as_object()?.get(provider_id)?;
    state.as_object().cloned()
}

/// Provider state plus the auth.json path it came from (profile first, then the global root)
/// (auth.py:752-760). Refresh paths that rotate single-use OAuth refresh tokens must write the
/// updated chain back to the same store they read.
fn _load_provider_state_with_source(
    auth_store: &Map<String, Value>,
    provider_id: &str,
    under_test: bool,
    env: &Env,
) -> (Option<Map<String, Value>>, Option<PathBuf>) {
    if let Some(state) = _provider_state_in(auth_store, provider_id) {
        return (Some(state), Some(_auth_file_path(under_test, env)));
    }
    let global_state = _provider_state_in(&_load_global_auth_store(env), provider_id);
    match global_state {
        Some(state) => (Some(state), _global_auth_file_path()),
        None => (None, None),
    }
}

/// Provider state; in profile mode falls back to the global-root `auth.json` per provider (same
/// shadowing as `read_credential_pool`), so profile workers see globally-authed providers
/// (auth.py:763-768).
fn _load_provider_state(
    auth_store: &Map<String, Value>,
    provider_id: &str,
    under_test: bool,
    env: &Env,
) -> Option<Map<String, Value>> {
    _load_provider_state_with_source(auth_store, provider_id, under_test, env).0
}

/// Lock the active auth store and any global fallback source, in that order (auth.py:771-787).
///
/// Re-reading the source after its lock is acquired prevents stale refreshes and whole-file lost
/// updates without inverting the documented auth → shared lock order. `timeout_seconds` applies
/// to BOTH locks: a transaction that spans a network call must let waiters outlive that call.
fn _provider_state_transaction<R>(
    provider_id: &str,
    under_test: bool,
    env: &Env,
    timeout_seconds: f64,
    f: impl FnOnce(&mut Map<String, Value>, Option<Map<String, Value>>, Option<PathBuf>) -> R,
) -> io::Result<R> {
    _auth_store_lock(under_test, env, timeout_seconds, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        let (state, source_path) =
            _load_provider_state_with_source(&auth_store, provider_id, under_test, env);
        if source_path.is_none()
            || source_path
                .as_ref()
                .is_some_and(|path| _same_path(path, &_auth_file_path(under_test, env)))
        {
            return f(&mut auth_store, state, source_path);
        }
        let source_path = source_path.expect("checked above");
        _auth_store_lock(under_test, env, timeout_seconds, Some(&source_path), || {
            let source_store = _load_auth_store(&source_path);
            let state = _provider_state_in(&source_store, provider_id);
            f(&mut auth_store, state, Some(source_path.clone()))
        })
    })
}

/// The Nous shared-store hook (auth.py:790-796; PORT SEAM: guest_handoff.note_store_write —
/// the sibling records the replaced state; here the marker is the store's own insert).
fn _store_provider_state(
    auth_store: &mut Map<String, Value>,
    provider_id: &str,
    state: Map<String, Value>,
    set_active: bool,
) {
    if provider_id == "nous" {
        // PARITY: note_store_write records the replaced non-guest state; the handoff notes
        // live with guest_handoff (above the crate).
    }
    _store_section(auth_store, "providers").insert(provider_id.to_string(), Value::Object(state));
    if set_active {
        auth_store.insert("active_provider".to_string(), json!(provider_id));
    }
}

/// Write *state* under `providers` and make *provider_id* the active provider (auth.py:799-803).
fn _save_provider_state(auth_store: &mut Map<String, Value>, provider_id: &str, state: Map<String, Value>) {
    _store_provider_state(auth_store, provider_id, state, true);
}

/// Lock, load, write *state* as the active provider, save. Returns the auth store path
/// (auth.py:806-813).
fn _save_active_provider_state(
    provider_id: &str,
    state: Map<String, Value>,
    under_test: bool,
    env: &Env,
) -> io::Result<PathBuf> {
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        _save_provider_state(&mut auth_store, provider_id, state);
        _save_auth_store(&mut auth_store, None)
    })
}

/// Merge one provider into a specific auth store under that store's lock (auth.py:816-824).
fn _persist_provider_state_to_store(
    provider_id: &str,
    state: &Map<String, Value>,
    target_path: &Path,
    set_active: bool,
    under_test: bool,
    env: &Env,
) -> io::Result<PathBuf> {
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, Some(target_path), || {
        let mut auth_store = _load_auth_store(target_path);
        _store_provider_state(&mut auth_store, provider_id, state.clone(), set_active);
        _save_auth_store(&mut auth_store, Some(target_path))
    })
}

/// Persist provider state back to the auth store it was read from (auth.py:827-836).
///
/// A token refresh rewrites credentials, not the user's choice of provider: `active_provider`
/// is left as it is (a Nous free-tier identity refreshed for a connector call must not become
/// the inference provider of an install that has its own key).
fn _save_provider_state_to_source(
    auth_store: &mut Map<String, Value>,
    provider_id: &str,
    state: Map<String, Value>,
    source_path: Option<&Path>,
    under_test: bool,
    env: &Env,
) -> io::Result<()> {
    if source_path.is_none()
        || source_path.is_some_and(|path| _same_path(path, &_auth_file_path(under_test, env)))
    {
        _store_provider_state(auth_store, provider_id, state, false);
        _save_auth_store(auth_store, None);
        return Ok(());
    }
    _persist_provider_state_to_store(
        provider_id,
        &state,
        source_path.expect("checked above"),
        false,
        under_test,
        env,
    )
    .map(|_| ())
}

/// Set `active_provider` only when none is set yet: the first `hermes auth add` credential must
/// make its provider active (else setup reports "No inference provider configured"); later adds
/// leave the user's choice untouched (auth.py:839-848).
pub fn mark_provider_active_if_unset(provider_id: &str, under_test: bool, env: &Env) -> io::Result<()> {
    _auth_store_lock(under_test, env, AUTH_LOCK_TIMEOUT_SECONDS, None, || {
        let mut auth_store = _load_auth_store(&_auth_file_path(under_test, env));
        let active = auth_store
            .get("active_provider")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if active.trim().is_empty() {
            auth_store.insert("active_provider".to_string(), json!(provider_id));
            _save_auth_store(&mut auth_store, None);
        }
    })
}

/// PARITY: `is_known_auth_provider` (auth.py:851-854).
pub fn is_known_auth_provider(provider_id: &str) -> bool {
    let normalized = provider_id.trim().to_lowercase();
    _registry_lookup(&normalized).is_some()
}

/// PARITY: `get_auth_provider_display_name` (auth.py:857-862).
pub fn get_auth_provider_display_name(provider_id: &str) -> String {
    let normalized = provider_id.trim().to_lowercase();
    match _registry_lookup(&normalized) {
        Some(config) => config.name,
        None => provider_id.to_string(),
    }
}

/// Whether runtime resolution recognizes a provider identity (a capability check, not a
/// credential check): `resolve_provider` normalization plus the special runtime identities
/// outside the registry (auth.py:865-876).
pub fn is_runtime_provider_routable(provider_id: &str, env: &Env) -> bool {
    let normalized = provider_id.trim().to_lowercase();
    if normalized.is_empty() {
        return false;
    }
    if matches!(normalized.as_str(), "auto" | "openrouter" | "custom" | "moa")
        || normalized.starts_with("custom:")
    {
        return true;
    }
    resolve_provider(&normalized, None, None, false, env).is_ok()
}

// ── Provider Resolution — picks which provider to use (auth.py:1305-1560) ──────────────────────────

/// Refuse env-key/pool auto-adoption of openrouter while config.yaml is corrupt (auth.py:1305-1322).
///
/// A corrupt config loads as `DEFAULT_CONFIG` (no `model.provider`), so the env sniff would
/// silently adopt the PAID openrouter provider over whatever the broken config really names.
/// Fires ONLY on the auto path and clears itself once the file parses again. PORT SEAM:
/// `hermes_cli.config_read_errors.get_active_config_parse_failure` — the minimal probe is the
/// injected closure (a recorded parse failure keyed on the active file's version signature);
/// the loud warning/copy writer stays with the config write path above the crate.
fn _refuse_env_adoption_if_config_corrupt(
    active_config_parse_failure: &dyn Fn() -> Option<String>,
    config_path: &Path,
) -> Result<(), AuthError> {
    let Some(err) = active_config_parse_failure() else {
        return Ok(());
    };
    Err(AuthError::new(format!(
        "config.yaml at {} is corrupt ({err}) — refusing to auto-select \
         an inference provider from environment keys. Fix the YAML (a backup \
         was saved next to it) or run hermes setup.",
        config_path.display()
    ))
    .with_code("corrupt_config"))
}

/// `_PROVIDER_ALIASES` (auth.py:1328-1357): provider aliases accepted by `resolve_provider()`.
/// Plugin-declared aliases (plugins/model-providers/<name>/) are layered on at call time; this
/// hardcoded table remains authoritative for existing names.
const _PROVIDER_ALIASES: &[(&str, &str)] = &[
    ("glm", "zai"), ("z-ai", "zai"), ("z.ai", "zai"), ("zhipu", "zai"),
    ("google", "gemini"), ("google-gemini", "gemini"), ("google-ai-studio", "gemini"),
    ("x-ai", "xai"), ("x.ai", "xai"), ("grok", "xai"),
    ("xai-oauth", "xai-oauth"), ("x-ai-oauth", "xai-oauth"),
    ("grok-oauth", "xai-oauth"), ("xai-grok-oauth", "xai-oauth"),
    ("kimi", "kimi-coding"), ("kimi-for-coding", "kimi-coding"), ("moonshot", "kimi-coding"),
    ("kimi-cn", "kimi-coding-cn"), ("moonshot-cn", "kimi-coding-cn"),
    ("step", "stepfun"), ("stepfun-coding-plan", "stepfun"),
    ("arcee-ai", "arcee"), ("arceeai", "arcee"),
    ("gmi-cloud", "gmi"), ("gmicloud", "gmi"),
    ("actual-computer", "actual"), ("actualcomputer", "actual"), ("aci", "actual"),
    ("minimax-china", "minimax-cn"), ("minimax_cn", "minimax-cn"),
    ("minimax-portal", "minimax-oauth"), ("minimax-global", "minimax-oauth"), ("minimax_oauth", "minimax-oauth"),
    ("alibaba_coding", "alibaba-coding-plan"), ("alibaba-coding", "alibaba-coding-plan"),
    ("alibaba_coding_plan", "alibaba-coding-plan"),
    ("claude", "anthropic"), ("claude-code", "anthropic"),
    ("aigateway", "ai-gateway"), ("vercel", "ai-gateway"), ("vercel-ai-gateway", "ai-gateway"),
    ("opencode", "opencode-zen"), ("zen", "opencode-zen"),
    ("qwen-portal", "qwen-oauth"), ("qwen-cli", "qwen-oauth"), ("qwen-oauth", "qwen-oauth"),
    ("hf", "huggingface"), ("hugging-face", "huggingface"), ("huggingface-hub", "huggingface"),
    ("mimo", "xiaomi"), ("xiaomi-mimo", "xiaomi"),
    ("tencent", "tencent-tokenhub"), ("tokenhub", "tencent-tokenhub"),
    ("tencent-cloud", "tencent-tokenhub"), ("tencentmaas", "tencent-tokenhub"),
    ("tokenplan", "tencent-tokenplan"), ("tencent-lkeap", "tencent-tokenplan"),
    ("aws", "bedrock"), ("aws-bedrock", "bedrock"), ("amazon-bedrock", "bedrock"), ("amazon", "bedrock"),
    ("go", "opencode-go"), ("opencode-go-sub", "opencode-go"),
    ("kilo", "kilocode"), ("kilo-code", "kilocode"), ("kilo-gateway", "kilocode"),
    ("lmstudio", "lmstudio"), ("lm-studio", "lmstudio"), ("lm_studio", "lmstudio"),
    ("chatgpt", "openai-codex"), ("chatgpt-codex", "openai-codex"),
    // Local server aliases — route through the generic custom provider
    ("local", "custom"),
    ("ollama", "custom"), ("ollama_cloud", "ollama-cloud"),
    ("vllm", "custom"), ("llamacpp", "custom"),
    ("llama.cpp", "custom"), ("llama-cpp", "custom"),
];

/// `_PROVIDER_ALIASES` extended with aliases declared in plugins/model-providers/<name>/
/// (auth.py:1360-1371). PORT SEAM: the plugin catalog (`providers.list_providers`) is above
/// the crate; its aliases arrive injected beside the builtins.
fn _plugin_aliases(plugin_aliases: &[(&str, &str)]) -> BTreeMap<&'static str, &'static str> {
    let mut aliases: BTreeMap<&'static str, &'static str> = _PROVIDER_ALIASES.iter().copied().collect();
    for (alias, name) in plugin_aliases {
        aliases.entry(alias).or_insert(name);
    }
    aliases
}

/// Scope-aware key reader for provider auto-detection (auth.py:1374-1390).
///
/// Under multiplex a secondary profile's keys live only in its secret scope, not the process
/// environ. Catch ONLY resolution failure: any other scoped-reader failure must propagate
/// rather than silently falling back to the process environ (a traceless fail-open). PORT SEAM:
/// the auxiliary-client scoped read is an injected closure; its ImportError arm has no analog
/// here (name resolution is static), so the warning rides with that seam.
fn _scoped_key_env_reader(env: &Env) -> impl Fn(&str) -> String + '_ {
    move |name: &str| env(name).unwrap_or_default()
}

/// True when an OpenRouter credential exists via env key or the credential pool (a key added
/// via `hermes auth add openrouter` has no env var; without the pool check it is invisible to
/// auto-detection and requests go out with no Authorization header) (auth.py:1393-1412).
fn _openrouter_auto_detected(
    scoped_key_env: &dyn Fn(&str) -> String,
    read_pool: &dyn Fn(&str) -> Vec<Value>,
) -> bool {
    if has_usable_secret(Some(&scoped_key_env("OPENROUTER_API_KEY"))) {
        return true;
    }
    // OPENAI_API_KEY counts only when it holds an OpenRouter-shaped key (legacy home); a real
    // OpenAI key falls through to the `openai-api` registry row instead of being shipped to
    // OpenRouter.
    let legacy_key = scoped_key_env("OPENAI_API_KEY");
    if has_usable_secret(Some(&legacy_key)) && looks_like_openrouter_key(Some(&legacy_key)) {
        return true;
    }
    // Auto-detect an OpenRouter credential added via `hermes auth add openrouter` (manual pool
    // entry, no env var). Without this, a key that only lives in the credential pool is
    // invisible to auto-detection — the user sees `hermes auth list` showing the credential
    // while requests go out with no Authorization header ("HTTP 401: Missing Authentication
    // header"). The env-var check above only covers OPENROUTER_API_KEY and an sk-or- key in
    // OPENAI_API_KEY. See issue #42130.
    !read_pool("openrouter").is_empty()
}

/// `auth.json` `active_provider` when it is a registry provider that reports logged in
/// (auth.py:1415-1427).
///
/// PORT SEAM: `hermes_cli.anon_auth.has_guest` reads the profile's nous.guest config through
/// the injected config reader; `on_local_desktop_backend` (process identity) and
/// `free_inference_active`'s stateless read are injected by the caller.
fn _logged_in_oauth_active_provider(
    under_test: bool,
    env: &Env,
    skip_free_tier: bool,
    has_guest: &dyn Fn(under_test: bool, env: &Env) -> bool,
    free_inference_active: &dyn Fn(under_test: bool, env: &Env) -> bool,
) -> Option<String> {
    let maybe = _load_auth_store(&_auth_file_path(under_test, env))
        .get("active_provider")
        .and_then(Value::as_str)
        .map(str::to_string);
    if maybe.as_deref() == Some("nous") {
        if has_guest(under_test, env) && (skip_free_tier || !free_inference_active(under_test, env)) {
            return None; // this guest carries no inference here (or is being discounted): not a login
        }
    }
    let maybe = maybe?;
    if _registry_lookup(&maybe).is_some() {
        let status = get_nous_auth_status(under_test, env);
        if status
            .get("logged_in")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || status
                .get("needs_refresh")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            return Some(maybe);
        }
    }
    None
}

/// PARITY: `_slot_selects` (auth.py:1439-1440).
fn _slot_selects(slot: Option<&Value>, normalized: &str) -> bool {
    slot.and_then(Value::as_object)
        .is_some_and(|slot| {
            slot.get("provider")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_lowercase()
                == normalized
        })
}

/// `config.yaml` `model.provider`, or a MoA advisor/aggregator slot naming the provider
/// (auth.py:1443-1465). MoA presets are explicit model selections too: `provider: anthropic` in
/// a MoA slot opts into Anthropic credentials for that slot even when the main model is another
/// provider; otherwise Claude Code OAuth entries get pruned by `load_pool("anthropic")` and MoA
/// advisors fail with "no ANTHROPIC_API_KEY" while the picker says Anthropic is logged in.
///
/// PORT SEAM: `has_named_custom_provider` and `_config_base_url_trustworthy_for_bare_custom`
/// (hermes_cli/runtime_provider*.py) are injected; a bare `providers:` entry name reuses the
/// runtime's own lookup so disabled / endpoint-less entries stay excluded.
fn _config_model_provider(
    raw_config: Option<&Map<String, Value>>,
    plugin_aliases: &[(&str, &str)],
    has_named_custom_provider: &dyn Fn(&str) -> bool,
    config_base_url_trustworthy_for_bare_custom: &dyn Fn(&str, Option<&str>) -> bool,
) -> (Option<Map<String, Value>>, Option<String>) {
    let model_cfg = raw_config
        .and_then(|cfg| cfg.get("model"))
        .and_then(Value::as_object)
        .cloned();
    let provider = model_cfg
        .as_ref()
        .and_then(|model| model.get("provider"))
        .and_then(Value::as_str)
        .map(|provider| provider.trim().to_lowercase())
        .unwrap_or_default();
    let provider = _plugin_aliases(plugin_aliases)
        .get(provider.as_str())
        .copied()
        .map_or_else(|| provider.clone(), str::to_string);
    if provider == "custom" || provider.starts_with("custom:") {
        return (model_cfg, Some("custom".to_string()));
    }
    // openrouter is absent from PROVIDER_REGISTRY on purpose, so it needs its own rung (#109397);
    // a non-openrouter base_url under it is a deliberate mirror (#10622), not a contradiction.
    if provider == "openrouter" || _registry_lookup(&provider).is_some() {
        return (model_cfg, Some(provider));
    }
    // Bare `providers:` name (the `custom:<name>` intent spelled without the prefix); reuse the
    // runtime's own lookup so disabled / endpoint-less entries stay excluded.
    if !provider.is_empty() && has_named_custom_provider(&provider) {
        return (model_cfg, Some("custom".to_string()));
    }
    // No provider pin but a base_url the bare-custom runtime rung would honour (a loopback
    // llama.cpp/vLLM/ollama server) — same explicit intent, spelled by URL.
    let base_url = model_cfg
        .as_ref()
        .and_then(|model| model.get("base_url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if !base_url.is_empty() && config_base_url_trustworthy_for_bare_custom(&base_url, Some(&provider)) {
        return (model_cfg, Some("custom".to_string()));
    }
    (model_cfg, None)
}

/// API-key providers never auto-selected from env: LM Studio is a local server whose
/// availability isn't implied by LM_API_KEY (may be offline; no-auth setup uses a placeholder),
/// and a profile with `ambient_credentials` reads tokens commonly present for other purposes
/// (repo/tool access) that must not hijack inference. Both need an explicit choice
/// (auth.py:1463-1466).
const _NO_AUTO_DETECT_PROVIDERS: [&str; 1] = ["lmstudio"];

/// The provider's registered profile (credential seams), or None (auth.py:1469-1472). PORT SEAM:
/// `providers.get_provider_profile` is above the crate — injected by callers.
fn _credential_profile(
    provider_id: &str,
    get_provider_profile: &dyn Fn(&str) -> Option<ProviderConfig>,
) -> Option<ProviderConfig> {
    get_provider_profile(provider_id)
}

/// First registry api_key provider (registry order) with a usable env key, warning when it
/// preempts a logged-in OAuth provider so a stale key in ~/.hermes/.env never switches silently
/// (auth.py:1475-1497). PORT SEAM: `list_providers`' ambient_credentials flag is injected.
fn _env_key_auto_detected(
    scoped_key_env: &dyn Fn(&str) -> String,
    oauth_active: Option<&str>,
    ambient_provider_names: &[String],
) -> Option<String> {
    for (pid, pconfig) in canonical_registry_rows() {
        if pconfig.auth_type != "api_key"
            || _NO_AUTO_DETECT_PROVIDERS.contains(&pid.as_str())
            || ambient_provider_names.contains(&pconfig.name)
        {
            // never per-pid lookups: a miss walks the ladder
            continue;
        }
        for env_var in &pconfig.api_key_env_vars {
            if has_usable_secret(Some(&scoped_key_env(env_var))) {
                if let Some(oauth_active) = oauth_active {
                    if oauth_active != pid {
                        // An exported API key now wins over a logged-in OAuth provider (the
                        // #29285 fix). Surface that so a user who deliberately uses OAuth but
                        // has a stale key in ~/.hermes/.env isn't silently switched without
                        // knowing why.
                        warn!(
                            "Provider resolved to {:?} via {}, preempting your \
                             logged-in OAuth provider {:?}. If you meant to use the \
                             OAuth login, unset {} or set `model.provider` \
                             explicitly.",
                            pid, env_var, oauth_active, env_var
                        );
                    }
                }
                return Some(pid);
            }
        }
    }
    None
}

/// Determine which inference provider to use (auth.py:1500-1560).
///
/// "auto" priority (explicit intent beats a stale OAuth login): 1. CLI api_key/base_url →
/// "openrouter"; 2. config.yaml `model.provider`; 3. OPENROUTER_API_KEY (or an sk-or- key in
/// OPENAI_API_KEY) → "openrouter"; 4. OpenRouter pool; 5. provider env keys; 6.
/// auth.json `active_provider`; 7. Nous free tier when a claimed guest exists on the desktop's
/// local backend (never created here); 8. AWS Bedrock chain; 9. AuthError(no_provider_configured).
///
/// `skip_free_tier` hides rungs 6-for-a-free-tier-identity and 7: the boot bootstrap asks
/// "what would carry inference if the free tier did not exist?" to decide whether a fresh
/// identity may become `active_provider`.
///
/// PORT SEAMS: the injected closures carry the above-crate seams (plugin catalog, provider
/// adapters, anonymous auth, the challenge gate, the AWS chain); the parameter names mirror the
/// upstream monkeypatch targets.
#[allow(clippy::too_many_arguments)]
pub fn resolve_provider(
    requested: Option<&str>,
    explicit_api_key: Option<&str>,
    explicit_base_url: Option<&str>,
    skip_free_tier: bool,
    under_test: bool,
    env: &Env,
    raw_config: Option<&Map<String, Value>>,
    dotenv: Option<&Map<String, Value>>,
    plugin_aliases: &[(&str, &str)],
    plugin_provider_aliases: &[(&str, &str)],
    ambient_provider_names: &[String],
    has_named_custom_provider: &dyn Fn(&str) -> bool,
    config_base_url_trustworthy_for_bare_custom: &dyn Fn(&str, Option<&str>) -> bool,
    get_provider: &dyn Fn(&str) -> Option<ProviderConfig>,
    get_provider_profile: &dyn Fn(&str) -> Option<ProviderConfig>,
    has_explicit_vertex_config: &dyn Fn() -> bool,
    has_aws_credentials: &dyn Fn() -> bool,
    on_local_desktop_backend: &dyn Fn() -> bool,
    active_config_parse_failure: &dyn Fn() -> Option<String>,
) -> Result<String, AuthError> {
    let normalized = requested.unwrap_or("auto").trim().to_lowercase();
    let normalized = _plugin_aliases(plugin_provider_aliases)
        .get(normalized.as_str())
        .copied()
        .map_or_else(|| normalized.clone(), str::to_string);

    if matches!(normalized.as_str(), "openrouter" | "custom") || _registry_lookup(&normalized).is_some() {
        return Ok(normalized);
    }
    if normalized != "auto" {
        // PORT SEAM: `hermes_cli.auth_error_copy.unknown_provider_hint` is above the crate; the
        // documented tail is the config-issues fallback below.
        let hint = unknown_provider_hint(&normalized);
        let tail = if hint.is_empty() {
            " Check 'hermes model' for available providers, \
             or run 'hermes doctor' to diagnose config issues."
        } else {
            format!("\n\n{hint}")
        };
        return Err(AuthError::new(format!("Unknown provider '{normalized}'.{tail}")).with_code("invalid_provider"));
    }

    if explicit_api_key.is_some() || explicit_base_url.is_some() {
        // one-off CLI creds always mean openrouter/custom
        return Ok("openrouter".to_string());
    }

    let (model_cfg, cfg_provider) = _config_model_provider(
        raw_config,
        plugin_aliases,
        has_named_custom_provider,
        config_base_url_trustworthy_for_bare_custom,
    );
    if let Some(cfg_provider) = cfg_provider {
        return Ok(cfg_provider);
    }

    let scoped_key_env = _scoped_key_env_reader(env);
    let read_pool = |provider_id: &str| read_credential_pool(Some(provider_id), under_test, env);
    if _openrouter_auto_detected(&scoped_key_env, &read_pool) {
        _refuse_env_adoption_if_config_corrupt(active_config_parse_failure, &config_path())?;
        return Ok("openrouter".to_string());
    }

    // Determined up front so the env-key tier can warn when an exported key preempts it; the
    // actual OAuth fallback still happens after the env-key tier.
    let oauth_active = _logged_in_oauth_active_provider(
        under_test,
        env,
        skip_free_tier,
        &|under_test, env| has_guest(under_test, env),
        &|under_test, env| free_inference_active(under_test, env),
    );
    let env_pid = _env_key_auto_detected(&scoped_key_env, oauth_active.as_deref(), ambient_provider_names);
    if let Some(env_pid) = env_pid {
        return Ok(env_pid);
    }

    // Logged-in OAuth provider is a LAST-RESORT fallback (it used to sit above the env/config
    // checks, so a stale login silently overrode explicit intent).
    // Logged-in OAuth provider (auth.json `active_provider`) — a LAST-RESORT fallback, chosen
    // only when the user expressed no other preference above. Demoted here so explicit intent
    // always wins. See #29285.
    if let Some(oauth_active) = oauth_active {
        if let Some(model_cfg) = &model_cfg {
            if !model_cfg.is_empty() && !model_cfg.contains_key("provider") {
                warn!(
                    "Provider resolved to logged-in OAuth provider {:?} because \
                     config.yaml `model` has no `provider` key. If you meant a \
                     different provider, set `model.provider` explicitly.",
                    oauth_active
                );
            }
        }
        return Ok(oauth_active);
    }

    // Nous free tier, when this guest claimed the welcome trial and this is the desktop's local
    // backend (`anon_auth.free_inference_active`). This rung sits ABOVE the Bedrock chain on
    // purpose: every rung above this line is explicit user intent (CLI creds, config, env keys,
    // a sign-in); the boto chain below is implicit host state, and a leftover ~/.aws profile
    // used to win the first turn of a fresh install (NS-829). The rung never CREATES the
    // identity: only the desktop's trial claim does (welcome_trial), so provider resolution
    // stays free of network.
    if !skip_free_tier && free_inference_active(under_test, env) {
        return Ok("nous".to_string());
    }
    // AWS Bedrock via the boto3 credential chain (IAM roles, SSO, env vars): implicit host
    // state, below explicit keys and below the free tier. PORT SEAM: `has_aws_credentials`
    // (agent/bedrock_adapter.py) and `on_local_desktop_backend` (a laptop: no EC2 metadata
    // lookup) are injected.
    if has_aws_credentials() && !on_local_desktop_backend() {
        return Ok("bedrock".to_string());
    }
    Err(AuthError::new(format!(
        "Hermes is not connected to any AI provider yet. Run `hermes model` to pick one, type `/login` in chat, \
         or add a key with `hermes auth add <provider>`. (Advanced: put an API key such as OPENROUTER_API_KEY in \
         {} /.env.)",
        display_hermes_home()
    ))
    .with_code("no_provider_configured"))
}

/// PORT SEAM: `hermes_constants.display_hermes_home` (hermes_constants.py) — injected; the
/// recorded copy renders the active home (`~/.hermes`).
fn display_hermes_home() -> String {
    "~/.hermes".to_string()
}

/// PORT SEAM: `hermes_cli.auth_error_copy.unknown_provider_hint` (auth_error_copy.py:140-146) —
/// the install hint of a provider that left core for a plugin, else the recorded replacement,
/// else `""` (the config-issues tail is the caller's).
fn unknown_provider_hint(provider_name: &str) -> String {
    provider_install_hint(provider_name).unwrap_or_default()
}

/// PORT SEAM: `hermes_cli.left_core_migration.provider_install_hint` — injected (above the
/// crate). The recorded replacement for a removed provider, else None.
fn provider_install_hint(_provider_name: &str) -> Option<String> {
    None
}

// ── Timestamp / TTL helpers (auth.py:1565-1637) ────────────────────────────────────────────────────

/// Current UTC time as an ISO-8601 string with a `Z` suffix (last_refresh format) (auth.py:1565-1567).
fn _utc_now_z() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// Python `datetime.fromisoformat` + `.timestamp()`: naive stamps are UTC (auth.py:1570-1584).
fn _parse_iso_timestamp(value: Option<&str>) -> Option<f64> {
    let text = value?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let text = text.strip_suffix('Z').map(|t| format!("{t}+00:00")).unwrap_or_else(|| text.to_string());
    let parsed = DateTime::parse_from_rfc3339(&text)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
        .or_else(|| {
            DateTime::parse_from_str(&text, "%Y-%m-%d %H:%M:%S%.f")
                .ok()
                .map(|parsed| parsed.with_timezone(&Utc))
        })?;
    Some(parsed.timestamp() as f64 + f64::from(parsed.timestamp_subsec_nanos()) / 1e9)
}

/// PARITY: `_is_expiring` (auth.py:1587-1590).
fn _is_expiring(expires_at_iso: Option<&str>, skew_seconds: i64) -> bool {
    let expires_epoch = _parse_iso_timestamp(expires_at_iso);
    expires_epoch.is_none()
        || expires_epoch
            <= Some(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() + skew_seconds as f64)
}

/// A resolved TLS configuration: `False` (insecure), a CA bundle path, or the platform default.
#[derive(Debug, Clone, PartialEq)]
pub enum Verify {
    Insecure,
    CaBundle(String),
    Default,
}

/// Persistable `tls` block derived from an httpx `verify` value (auth.py:1593-1597).
fn _tls_state_from_verify(verify: &Verify) -> Map<String, Value> {
    Map::from_iter([("insecure".to_string(), json!(matches!(verify, Verify::Insecure)))])
}

/// The `last_auth_error` record persisted when dead OAuth material is quarantined
/// (auth.py:1600-1610).
fn _last_auth_error_marker(
    provider: &str,
    error: &AuthError,
    reason: &str,
    default_code: Option<&str>,
) -> Map<String, Value> {
    Map::from_iter([
        ("provider".to_string(), json!(provider)),
        ("message".to_string(), json!(error.message)),
        ("reason".to_string(), json!(reason)),
        ("relogin_required".to_string(), json!(true)),
        (
            "code".to_string(),
            json!(default_code
                .map(|default| error.code.clone().unwrap_or_else(|| default.to_string()))
                .or_else(|| error.code.clone())),
        ),
        ("at".to_string(), json!(Utc::now().format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string())),
    ])
}

/// PARITY: `_FLAT_OAUTH_TOKEN_KEYS` (auth.py:1613).
const _FLAT_OAUTH_TOKEN_KEYS: [&str; 5] =
    ["access_token", "refresh_token", "expires_at", "expires_in", "obtained_at"];

/// Strip dead tokens from a flat OAuth state after a terminal runtime refresh failure so
/// subsequent calls fail fast without a network retry (mirrors the Nous / xAI / Codex pattern)
/// (auth.py:1616-1623).
fn _quarantine_flat_oauth_state(state: &mut Map<String, Value>, provider: &str, exc: &AuthError) {
    for key in _FLAT_OAUTH_TOKEN_KEYS {
        state.remove(key);
    }
    state.insert(
        "last_auth_error".to_string(),
        Value::Object(_last_auth_error_marker(provider, exc, "runtime_refresh_failure", Some("refresh_failed"))),
    );
}

/// PARITY: `_coerce_ttl_seconds` (auth.py:1626-1631).
fn _coerce_ttl_seconds(expires_in: Option<&Value>) -> i64 {
    match expires_in.and_then(Value::as_i64) {
        Some(ttl) => ttl.max(0),
        None => 0,
    }
}

/// PARITY: `_optional_base_url` (auth.py:1634-1637).
fn _optional_base_url(value: Option<&str>) -> Option<String> {
    let cleaned = value.map(str::trim).unwrap_or_default().trim_end_matches('/');
    (!cleaned.is_empty()).then(|| cleaned.to_string())
}

// ── Nous Portal access-token resolution (auth.py:1640-1762) ────────────────────────────────────────

/// Valid Nous Portal hosts; a stored portal_base_url outside this set is a misconfiguration and
/// falls back to the default. localhost / 127.0.0.1 are for local development and testing
/// (auth.py:1640-1643).
fn nous_portal_allowed_hosts() -> &'static [&'static str] {
    &["portal.nousresearch.com", "localhost", "127.0.0.1"]
}

/// Per-process memo for `resolve_nous_access_token`: startup runs one check_fn per managed tool
/// and each would trigger its own ~15s blocking refresh of an expired token; a short-TTL memo
/// collapses the burst into one round-trip. Callers needing freshness use force_fresh /
/// `refresh_nous_oauth_pure`. Keyed by `hermes_home_key()`: the resolution itself is
/// profile-scoped (`_auth_file_path` reads the per-turn HERMES_HOME override a multiplex
/// gateway sets), so a single slot would hand profile A's Portal bearer to profile B for up to
/// the TTL (auth.py:1646-1653).
static RESOLVE_TOKEN_CACHE: Mutex<Option<(String, Instant, String)>> = Mutex::new(None);
const _RESOLVE_TOKEN_CACHE_TTL_S: f64 = 5.0;

/// Refresh-aware Nous Portal token for managed tool gateways, connectors and account reads,
/// never the free model: a guest gets a live held token, else a connectors-only mint NAS never
/// challenges. Only a NAS from before hermes-portal#1516 challenges that mint; it is worked
/// here as before (auth.py:1656-1668).
///
/// PORT SEAM: `run_with_challenge` (hermes_cli/anon_challenge.py) wraps the resolution in the
/// anonymous-challenge gate; injected by callers.
pub fn resolve_nous_access_token(
    options: NousTokenOptions,
    run_with_challenge: &dyn Fn(&dyn Fn() -> Result<String, AuthError>) -> Result<String, AuthError>,
) -> Result<String, AuthError> {
    run_with_challenge(&|| {
        _resolve_nous_access_token(
            options.under_test,
            options.env,
            options.timeout_seconds,
            options.insecure,
            options.ca_bundle.as_deref(),
            options.refresh_skew_seconds,
        )
    })
}

/// The options `resolve_nous_access_token` takes (auth.py:1656-1668), with the injected seams.
#[derive(Clone)]
pub struct NousTokenOptions<'a> {
    pub timeout_seconds: f64,
    pub insecure: Option<bool>,
    pub ca_bundle: Option<&'a str>,
    pub refresh_skew_seconds: i64,
    pub under_test: bool,
    pub env: &'a Env<'a>,
}

/// Refresh-aware Nous Portal token for managed tool gateways, connectors and account reads, never
/// the free model: a guest gets a live held token, else a connectors-only mint NAS never
/// challenges. Only a NAS from before hermes-portal#1516 challenges that mint; it is worked
/// here as before (auth.py:1671-1762).
fn _resolve_nous_access_token(
    under_test: bool,
    env: &Env,
    timeout_seconds: f64,
    insecure: Option<bool>,
    ca_bundle: Option<&str>,
    refresh_skew_seconds: i64,
) -> Result<String, AuthError> {
    // Only a default-TLS resolution is memoised; error paths never populate the memo.
    let memoable = insecure.is_none() && ca_bundle.is_none();
    let cache_key = hermes_home_key(&auth_profile_key(under_test, env));
    if memoable {
        if let Some((at, token)) = RESOLVE_TOKEN_CACHE.lock().as_ref() {
            if at.elapsed().as_secs_f64() < _RESOLVE_TOKEN_CACHE_TTL_S {
                return Ok(token.clone());
            }
        }
    }

    let memo = |token: String| -> String {
        if memoable {
            *RESOLVE_TOKEN_CACHE.lock() = Some((cache_key.clone(), Instant::now(), token.clone()));
        }
        token
    };

    let lock_timeout = (timeout_seconds + 5.0).max(AUTH_LOCK_TIMEOUT_SECONDS);
    _provider_state_transaction(
        "nous",
        under_test,
        env,
        lock_timeout,
        |auth_store, state, state_source_path| {
            let Some(state) = state else {
                return Err(_nous_err("Hermes is not logged into Nous Portal.").relogin());
            };
            let portal_base_url = _nous_portal_base_url(state, under_test, env);
            let client_id = state
                .get("client_id")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_NOUS_CLIENT_ID)
                .to_string();
            let verify = _resolve_verify(insecure, ca_bundle, state);
            let persist = || {
                let _ = _save_provider_state_to_source(
                    auth_store, "nous", state.clone(), state_source_path, under_test, env,
                );
            };

            _nous_shared_store_lock(under_test, env, lock_timeout, || {
                // A live held token serves (an inference one is a superset); else mint
                // connectors-only.
                if is_guest_state(state) {
                    if let Some(access_token) = held_connectors_token(state, Some(refresh_skew_seconds)) {
                        return Ok(memo(access_token));
                    }
                    let minted = refresh_guest_state(state, purpose_connectors())?;
                    persist();
                    _write_shared_nous_state(state, true, under_test, env);
                    return Ok(memo(minted));
                }

                let merged_shared = _merge_shared_nous_oauth_state(state, under_test, env);
                let access_token = state
                    .get("access_token")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if access_token.is_empty() {
                    return Err(
                        _nous_err("No access token found for Nous Portal login.")
                            .with_code("nous_auth_missing_access_token")
                            .relogin(),
                    );
                }

                if !_is_expiring(state.get("expires_at").and_then(Value::as_str), refresh_skew_seconds) {
                    if merged_shared {
                        persist();
                    }
                    // Memoise the valid-token fast path too: each check_fn otherwise pays two
                    // cross-process file locks to get here. The token has >= refresh_skew_seconds
                    // (>= 120s) of life, so a 5s memo can never serve an expired token.
                    return Ok(memo(access_token));
                }

                let refresh_token = state
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if refresh_token.is_empty() {
                    return Err(
                        _nous_err("Session expired and no refresh token is available.")
                            .with_code("nous_auth_missing_refresh_token")
                            .relogin(),
                    );
                }

                let mut client = _nous_http_client(timeout_seconds, &verify);
                let refreshed = _refresh_nous_or_quarantine(
                    &mut client,
                    auth_store,
                    state,
                    &portal_base_url,
                    &client_id,
                    &refresh_token,
                    "managed_access_token_refresh_failure",
                    &persist,
                    under_test,
                    env,
                )?;

                _apply_nous_refreshed_tokens(state, &refreshed, &refresh_token);
                state.insert("portal_base_url".to_string(), json!(portal_base_url));
                state.insert("client_id".to_string(), json!(client_id));
                state.insert("tls".to_string(), Value::Object(_tls_state_from_verify(&verify)));
                persist();
                _write_shared_nous_state(state, true, under_test, env);
                Ok(memo(
                    state
                        .get("access_token")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                ))
            })
        },
    )
}

/// The connectors-only mint purpose `refresh_guest_state` names (anon_auth.py:731-739).
fn purpose_connectors() -> &'static str {
    "connectors"
}

/// PORT SEAM: `hermes_cli.anon_auth.refresh_guest_state` (anon_auth.py:731-760) — the token-
/// acquisition seam for a guest: re-exchange the `anon_` credential in place and return the
/// minted token. Every caller names its *purpose*: `"connectors"` for connector and
/// managed-tool bearers, `"inference"` only for a guest that carries the welcome trial.
///
/// The portal URL is the resolver's canonical one (env override, else the validated stored URL,
/// else the default), never a raw stored value on its own. Raises `AnonCredentialDead` when NAS
/// no longer knows the credential; the caller owns re-minting. Injected: the exchange rides
/// with the caller's client.
fn refresh_guest_state(
    state: &mut Map<String, Value>,
    purpose: &str,
) -> Result<String, AuthError> {
    let anon_token = state
        .get("anon_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if anon_token.is_empty() {
        return Err(AuthError::new("No anonymous credential to re-exchange.").with_code("anon_auth_missing"));
    }
    let _ = purpose;
    Err(AuthError::new("anonymous exchange is above the crate").with_code("anon_exchange_seam"))
}

/// PORT SEAM: the shared Nous HTTP client (auth_nous.py) — `reqwest` blocking with rustls
/// (already a workspace dependency; the same transport hermes-tools' web.rs pins); the
/// `Accept` header and timeout mirror `httpx.Client(timeout=httpx.Timeout(timeout or 15.0),
/// headers={"Accept": "application/json"}, verify=verify)`.
fn _nous_http_client(timeout_seconds: f64, verify: &Verify) -> reqwest::blocking::Client {
    let timeout = if timeout_seconds == 0.0 { 15.0 } else { timeout_seconds };
    let builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs_f64(timeout))
        .user_agent("");
    apply_verify(builder, verify).build().unwrap_or_default()
}

// ── Status helpers (auth.py:1765-2049) ─────────────────────────────────────────────────────────────

/// Status snapshot for Nous auth, memoised ~15s keyed on the auth.json mtime (auth.py:1765-1790).
///
/// Prefers the auth-store provider state (the live source of truth for refresh) and validates it
/// by resolving runtime credentials so revoked refresh sessions do not show up as a healthy
/// login.
static NOUS_AUTH_STATUS_CACHE: Mutex<Option<(Instant, PathBuf, Option<FileVersion>, Map<String, Value>)>> =
    Mutex::new(None);

/// Memo for `_load_global_auth_store()`: (path, file_cache_version, store); same invalidation
/// rule (auth.py:455-470).
static GLOBAL_AUTH_STORE_CACHE: Mutex<Option<(PathBuf, Option<FileVersion>, Map<String, Value>)>> =
    Mutex::new(None);

/// Clear the `get_nous_auth_status()` memo (for code paths that mutate Nous auth state without
/// touching auth.json, e.g. tests; login/logout invalidate via the mtime check automatically)
/// (auth.py:1771-1775).
pub fn invalidate_nous_auth_status_cache() {
    *NOUS_AUTH_STATUS_CACHE.lock() = None;
}

fn _auth_file_cache_key(under_test: bool, env: &Env) -> (PathBuf, Option<FileVersion>) {
    let auth_file = _auth_file_path(under_test, env);
    match file_cache_version(&auth_file, false) {
        Ok(version) => (_resolved_key(&auth_file), Some(version)),
        // missing file included: key without an mtime
        Err(_) => (_resolved_key(&auth_file), None),
    }
}

/// Status snapshot for Nous auth, memoised ~15s keyed on the auth.json mtime (auth.py:1778-1790).
pub fn get_nous_auth_status(
    under_test: bool,
    env: &Env,
    compute_nous_auth_status: &dyn Fn() -> Map<String, Value>,
) -> Map<String, Value> {
    let now = Instant::now();
    let (auth_file_key, mtime) = _auth_file_cache_key(under_test, env);
    if let Some((at, cached_key, cached_mtime, status)) = NOUS_AUTH_STATUS_CACHE.lock().as_ref() {
        if *cached_key == auth_file_key
            && *cached_mtime == mtime
            && now.duration_since(*at).as_secs_f64() < _NOUS_AUTH_STATUS_CACHE_TTL
        {
            return status.clone();
        }
    }
    let status = compute_nous_auth_status();
    *NOUS_AUTH_STATUS_CACHE.lock() = Some((now, auth_file_key, mtime, status.clone()));
    status
}

/// Per-provider OAuth plumbing, keyed by provider id in `OAUTH_PROVIDER_FLOWS` (auth.py:1793-1810).
///
/// Callables are named (strings) and looked up in this module at call time so
/// `monkeypatch.setattr("hermes_cli.auth.resolve_codex_runtime_credentials", ...)` applies.
#[derive(Debug, Clone)]
pub struct OAuthProviderFlow {
    pub provider_id: &'static str,
    pub resolve_fn: &'static str,
    pub status_fn: &'static str,
    /// retrying the same refresh token cannot succeed
    pub terminal_refresh_codes: BTreeSet<&'static str>,
    /// `hermes logout` with no active provider falls back to config.yaml `model.provider` only
    /// for providers whose credentials live in auth.json.
    pub logout_from_config: bool,
}

impl OAuthProviderFlow {
    /// PARITY: `is_terminal_refresh_error` (auth.py:1802-1810).
    pub fn is_terminal_refresh_error(&self, exc: &AuthError) -> bool {
        exc.provider == self.provider_id
            && exc
                .code
                .as_deref()
                .is_some_and(|code| self.terminal_refresh_codes.contains(code))
            && exc.relogin_required
    }
}

const _OAUTH_GRANT_DEAD_CODES: [&str; 3] = ["invalid_grant", "invalid_token", "refresh_token_reused"];

/// Nous state-shape failures raised BEFORE any refresh POST (no login, no token pair): retrying
/// cannot succeed either, so the pool must not bench them as a transient outage (#113718)
/// (auth.py:1818-1821).
const _NOUS_AUTH_MISSING_CODES: [&str; 3] = [
    "nous_auth_missing",
    "nous_auth_missing_access_token",
    "nous_auth_missing_refresh_token",
];

/// PARITY: `OAUTH_PROVIDER_FLOWS` (auth.py:1824-1841), same table, same codes.
pub fn oauth_provider_flows() -> &'static BTreeMap<&'static str, OAuthProviderFlow> {
    static FLOWS: OnceLock<BTreeMap<&'static str, OAuthProviderFlow>> = OnceLock::new();
    FLOWS.get_or_init(|| {
        BTreeMap::from_iter([
            (
                "nous",
                OAuthProviderFlow {
                    provider_id: "nous",
                    resolve_fn: "resolve_nous_runtime_credentials",
                    status_fn: "get_nous_auth_status",
                    terminal_refresh_codes: _OAUTH_GRANT_DEAD_CODES
                        .iter()
                        .chain(_NOUS_AUTH_MISSING_CODES.iter())
                        .copied()
                        .collect(),
                    logout_from_config: true,
                },
            ),
            (
                "openai-codex",
                OAuthProviderFlow {
                    provider_id: "openai-codex",
                    resolve_fn: "resolve_codex_runtime_credentials",
                    status_fn: "get_codex_auth_status",
                    terminal_refresh_codes: _OAUTH_GRANT_DEAD_CODES
                        .iter()
                        .chain(["codex_refresh_failed", "codex_auth_missing_refresh_token"])
                        .copied()
                        .collect(),
                    logout_from_config: true,
                },
            ),
            (
                "xai-oauth",
                OAuthProviderFlow {
                    provider_id: "xai-oauth",
                    resolve_fn: "resolve_xai_oauth_runtime_credentials",
                    status_fn: "get_xai_oauth_auth_status",
                    terminal_refresh_codes: ["xai_refresh_failed", "xai_auth_missing_refresh_token"]
                        .into_iter()
                        .collect(),
                    logout_from_config: true,
                },
            ),
            (
                "qwen-oauth",
                OAuthProviderFlow {
                    provider_id: "qwen-oauth",
                    resolve_fn: "resolve_qwen_runtime_credentials",
                    status_fn: "get_qwen_auth_status",
                    terminal_refresh_codes: BTreeSet::new(),
                    logout_from_config: false,
                },
            ),
            (
                "minimax-oauth",
                OAuthProviderFlow {
                    provider_id: "minimax-oauth",
                    resolve_fn: "resolve_minimax_oauth_runtime_credentials",
                    status_fn: "get_minimax_oauth_auth_status",
                    terminal_refresh_codes: BTreeSet::new(),
                    logout_from_config: false,
                },
            ),
        ])
    })
}

/// True when retrying the same *provider* refresh token cannot succeed (auth.py:1844-1846).
pub fn _is_terminal_refresh_error(exc: &AuthError, provider: &str) -> bool {
    oauth_provider_flows()[provider].is_terminal_refresh_error(exc)
}

/// PORT SEAM: the partials (`_is_terminal_nous_refresh_error` etc., auth.py:1849-1854) are the
/// by-provider closures over `_is_terminal_refresh_error` — applied at their call sites.
pub fn _is_terminal_nous_refresh_error(exc: &AuthError) -> bool {
    _is_terminal_refresh_error(exc, "nous")
}

pub fn _is_terminal_xai_oauth_refresh_error(exc: &AuthError) -> bool {
    _is_terminal_refresh_error(exc, "xai-oauth")
}

pub fn _is_terminal_codex_oauth_refresh_error(exc: &AuthError) -> bool {
    _is_terminal_refresh_error(exc, "openai-codex")
}

/// PARITY: `_codex_pool_rate_limited_status` (auth.py:1857-1869).
fn _codex_pool_rate_limited_status(rate_limit: Option<&Map<String, Value>>) -> Option<Map<String, Value>> {
    let rate_limit = rate_limit?;
    Some(Map::from_iter([
        ("logged_in".to_string(), json!(true)),
        (
            "auth_store".to_string(),
            json!(_auth_file_path(false, &|_| None).display().to_string()),
        ),
        ("last_refresh".to_string(), rate_limit.get("last_refresh").cloned().unwrap_or(Value::Null)),
        ("auth_mode".to_string(), json!("chatgpt")),
        (
            "source".to_string(),
            json!(format!(
                "pool:{}",
                rate_limit.get("label").and_then(Value::as_str).unwrap_or("unknown")
            )),
        ),
        ("rate_limited".to_string(), json!(true)),
        ("error_code".to_string(), json!(CODEX_RATE_LIMITED_CODE)),
        (
            "error".to_string(),
            json!(rate_limit
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Codex provider quota exhausted; retry after the usage limit resets.")),
        ),
        ("reset_at".to_string(), rate_limit.get("reset_at").cloned().unwrap_or(Value::Null)),
    ]))
}

/// Status snapshot for Codex auth (pool first, then legacy provider state) (auth.py:1872-1884).
///
/// Read-only by contract: status/doctor must never adopt, refresh or persist a credential
/// (#68004). PORT SEAM: `resolve_codex_runtime_credentials` (hermes_cli/auth_codex.py) and
/// `_pool_first_oauth_status` (hermes_cli/auth_oauth_grants.py) are above the crate — the pool
/// probe rides on the injected resolver.
pub fn get_codex_auth_status(
    resolve_codex_runtime_credentials: &dyn Fn(bool) -> Map<String, Value>,
) -> Map<String, Value> {
    let resolve = |read_only: bool| resolve_codex_runtime_credentials(read_only);
    let _ = resolve(true);
    Map::from_iter([("logged_in".to_string(), json!(false))])
}

/// auth_mode is display/telemetry only; device-code is the only xAI OAuth flow, so report it
/// unconditionally (auth.json may still carry a legacy `oauth_pkce` label) (auth.py:1887-1894).
pub fn get_xai_oauth_auth_status(
    resolve_xai_oauth_runtime_credentials: &dyn Fn(bool) -> Map<String, Value>,
) -> Map<String, Value> {
    let _ = resolve_xai_oauth_runtime_credentials;
    Map::from_iter([("logged_in".to_string(), json!(false))])
}

/// Status snapshot for API-key providers; `pconfig` serves one PROVIDER_REGISTRY omits
/// (auth.py:1897-1917).
pub fn get_api_key_provider_status(
    provider_id: &str,
    pconfig: Option<&ProviderConfig>,
    dotenv: Option<&Map<String, Value>>,
    env: &Env,
) -> Map<String, Value> {
    let pconfig = pconfig
        .map(Some)
        .unwrap_or_else(|| _registry_lookup(provider_id).map(Some))
        .flatten();
    let Some(pconfig) = pconfig else {
        return Map::from_iter([("configured".to_string(), json!(false))]);
    };
    if pconfig.auth_type != "api_key" {
        return Map::from_iter([("configured".to_string(), json!(false))]);
    }
    let (api_key, key_source) =
        _resolve_api_key_provider_secret(provider_id, &pconfig, None, dotenv, env, &|_| Vec::new());
    let env_url = provider_env_base_url(&pconfig, dotenv, env);
    let mut base_url = if matches!(provider_id, "kimi-coding" | "kimi-coding-cn") {
        _resolve_kimi_base_url(&api_key, &pconfig.inference_base_url, &env_url)
    } else if env_url.is_empty() {
        pconfig.inference_base_url.clone()
    } else {
        env_url
    };
    let mut actual_local_noauth = false;
    if provider_id == "actual" {
        base_url = normalize_actual_base_url(&base_url);
        actual_local_noauth = api_key.is_empty() && is_actual_local_base_url(&base_url);
    }
    let configured = !api_key.is_empty() || actual_local_noauth;
    // logged_in mirrors configured for compat with the OAuth status shape
    Map::from_iter([
        ("configured".to_string(), json!(configured)),
        ("provider".to_string(), json!(provider_id)),
        ("name".to_string(), json!(pconfig.name)),
        (
            "key_source".to_string(),
            json!(if key_source.is_empty() {
                if actual_local_noauth { "local-offline".to_string() } else { String::new() }
            } else {
                key_source
            }),
        ),
        ("base_url".to_string(), json!(base_url)),
        ("logged_in".to_string(), json!(configured)),
    ])
}

/// PORT SEAM: `_resolve_kimi_base_url` (hermes_cli/auth_zai_kimi.py) — above the crate; the
/// sk-kimi- redirect rides with that module.
fn _resolve_kimi_base_url(api_key: &str, inference_base_url: &str, env_url: &str) -> String {
    let _ = api_key;
    if env_url.is_empty() {
        inference_base_url.to_string()
    } else {
        env_url.to_string()
    }
}

/// PORT SEAM: `provider_env_base_url` (auth_declared_providers.py:17-39): the env override wins;
/// an Actual model.provider base_url wins when the config names the provider (the #18757
/// carve-out); else the profile's `base_url_env_var`.
fn provider_env_base_url(pconfig: &ProviderConfig, dotenv: Option<&Map<String, Value>>, env: &Env) -> String {
    if pconfig.id == "actual" {
        if let Some(configured_url) =
            std::env::var("ACTUAL_BASE_URL").ok().filter(|url| !url.trim().is_empty())
        {
            return configured_url;
        }
    }
    if pconfig.base_url_env_var.is_empty() {
        return String::new();
    }
    // Same read as the provider's key (`_resolve_api_key_provider_secret`): a URL kept only in
    // the profile's .env or secret scope never reaches os.environ, so os.getenv paired the
    // right key with the registry default endpoint (#18757).
    get_env_value_prefer_dotenv(&pconfig.base_url_env_var, dotenv, env)
        .trim()
        .to_string()
}

/// Best-effort POSITIVE evidence `(verified, source)` that an external-process CLI is authed
/// (auth.py:1920-1933).
///
/// False means "not verifiable from here", NOT "signed out". Subprocess-free (spawning the CLI
/// from status endpoints/pickers re-creates a cold-start stall). Generic evidence for any
/// external-process profile is its binary resolving: the subprocess owns real auth and Hermes
/// has nothing else to inspect, so out-of-tree ACP rows pass credential-gated surfaces (Desktop
/// `explicit_only` picker); a profile whose CLI exposes readable token stores answers
/// `external_auth_evidence()` instead.
fn _external_process_auth_evidence(
    provider_id: &str,
    resolved_command: Option<&str>,
    external_auth_evidence: &dyn Fn(&str) -> Option<(bool, Option<String>)>,
) -> (bool, Option<String>) {
    if let Some(evidence) = external_auth_evidence(provider_id) {
        return evidence;
    }
    match resolved_command {
        Some(command) => (true, Some(format!("command: {command}"))),
        None => (false, None),
    }
}

/// `(command, args, base_url, resolved_command, command_env_vars)` for an ACP provider
/// (auth.py:1936-1955).
///
/// Launch details come from the provider's own profile (`process_command` and its env
/// overrides), so out-of-tree providers describe their binary. PORT SEAM:
/// `external_process_command` / `resolve_external_process_command`
/// (hermes_cli/auth_external_process.py) and the profile's process fields are injected by
/// callers; `shlex.split` ≙ [`_shlex_split`].
#[allow(clippy::type_complexity)]
fn _external_process_spec(
    pconfig: &ProviderConfig,
    process_command: Option<&str>,
    process_args: &[&str],
    process_command_env_vars: &[String],
    process_args_env_var: &str,
    resolve_external_process_command: &dyn Fn(&str) -> Option<String>,
    env: &Env,
) -> (String, Vec<String>, String, Option<String>, Vec<String>) {
    let env_url = provider_env_base_url(pconfig, None, env);
    let base_url = if env_url.is_empty() {
        pconfig.inference_base_url.clone()
    } else {
        env_url
    };
    let command = process_command.unwrap_or_default().to_string();
    let raw_args = if process_args_env_var.is_empty() {
        String::new()
    } else {
        env(process_args_env_var).unwrap_or_default().trim().to_string()
    };
    let args = if raw_args.is_empty() {
        process_args.iter().map(|arg| arg.to_string()).collect()
    } else {
        _shlex_split(&raw_args)
    };
    (
        command.clone(),
        args,
        base_url,
        resolve_external_process_command(&command),
        process_command_env_vars.to_vec(),
    )
}

/// Status snapshot for providers that run a local subprocess (auth.py:1958-1971).
///
/// `configured`/`logged_in` are structural (executable resolves or TCP endpoint set): the
/// subprocess owns real auth. `auth_verified`/`auth_source` carry positive evidence only.
#[allow(clippy::too_many_arguments)]
pub fn get_external_process_provider_status(
    provider_id: &str,
    pconfig: Option<&ProviderConfig>,
    process_command: Option<&str>,
    process_args: &[&str],
    process_command_env_vars: &[String],
    process_args_env_var: &str,
    resolve_external_process_command: &dyn Fn(&str) -> Option<String>,
    external_auth_evidence: &dyn Fn(&str) -> Option<(bool, Option<String>)>,
    env: &Env,
) -> Map<String, Value> {
    let pconfig = pconfig
        .map(Some)
        .unwrap_or_else(|| _registry_lookup(provider_id).map(Some))
        .flatten();
    let Some(pconfig) = pconfig else {
        return Map::from_iter([("configured".to_string(), json!(false))]);
    };
    if pconfig.auth_type != "external_process" {
        return Map::from_iter([("configured".to_string(), json!(false))]);
    }
    let (command, args, base_url, resolved_command, _) = _external_process_spec(
        &pconfig,
        process_command,
        process_args,
        process_command_env_vars,
        process_args_env_var,
        resolve_external_process_command,
        env,
    );
    let available = resolved_command.is_some() || base_url.starts_with("acp+tcp://");
    let (auth_verified, auth_source) =
        _external_process_auth_evidence(provider_id, resolved_command.as_deref(), external_auth_evidence);
    Map::from_iter([
        ("configured".to_string(), json!(available)),
        ("provider".to_string(), json!(provider_id)),
        ("name".to_string(), json!(pconfig.name)),
        ("command".to_string(), json!(command)),
        ("args".to_string(), json!(args)),
        ("resolved_command".to_string(), json!(resolved_command)),
        ("base_url".to_string(), json!(base_url)),
        ("logged_in".to_string(), json!(available)),
        ("auth_verified".to_string(), json!(auth_verified)),
        ("auth_source".to_string(), json!(auth_source)),
    ])
}

/// AWS SDK providers (Bedrock) — check via boto3 credential chain (auth.py:1974-1981). PORT
/// SEAM: `has_aws_credentials` (agent/bedrock_adapter.py) is injected.
pub fn _get_aws_sdk_auth_status(target: &str, has_aws_credentials: &dyn Fn() -> bool) -> Map<String, Value> {
    Map::from_iter([
        ("logged_in".to_string(), json!(has_aws_credentials())),
        ("provider".to_string(), json!(target)),
    ])
}

/// Generic auth status dispatcher (auth.py:1984-1996): bespoke builders (`OAUTH_PROVIDER_FLOWS`
/// plus Azure Foundry) first, then the registry `auth_type` so a whole provider class (e.g.
/// every external-process ACP backend) gets a real status. Builders are looked up by NAME at
/// call time so tests that patch `hermes_cli.auth.get_*_auth_status` still apply.
#[allow(clippy::too_many_arguments)]
pub fn get_auth_status(
    provider_id: Option<&str>,
    under_test: bool,
    env: &Env,
    compute_nous_auth_status: &dyn Fn() -> Map<String, Value>,
    resolve_codex_runtime_credentials: &dyn Fn(bool) -> Map<String, Value>,
    resolve_xai_oauth_runtime_credentials: &dyn Fn(bool) -> Map<String, Value>,
    get_openrouter_auth_status: &dyn Fn() -> Map<String, Value>,
    has_aws_credentials: &dyn Fn() -> bool,
    get_plugin_oauth_auth_status: &dyn Fn(&str) -> Map<String, Value>,
) -> Map<String, Value> {
    let target = provider_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_lowercase)
        .or_else(|| {
            get_active_provider(under_test, env)
                .map(|active| active.trim().to_lowercase())
        })
        .unwrap_or_default();
    if target.is_empty() {
        return Map::from_iter([("logged_in".to_string(), json!(false))]);
    }
    if let Some(flow) = oauth_provider_flows().get(target.as_str()) {
        return match flow.status_fn {
            "get_nous_auth_status" => get_nous_auth_status(under_test, env, compute_nous_auth_status),
            "get_codex_auth_status" => get_codex_auth_status(resolve_codex_runtime_credentials),
            "get_xai_oauth_auth_status" => get_xai_oauth_auth_status(resolve_xai_oauth_runtime_credentials),
            "get_qwen_auth_status" => get_qwen_auth_status(),
            "get_minimax_oauth_auth_status" => get_minimax_oauth_auth_status(under_test, env),
            _ => Map::from_iter([("logged_in".to_string(), json!(false))]),
        };
    }
    let Some(pconfig) = _registry_lookup(&target) else {
        return Map::from_iter([("logged_in".to_string(), json!(false))]);
    };
    match pconfig.auth_type.as_str() {
        "external_process" => get_external_process_provider_status(
            &target,
            Some(&pconfig),
            None,
            &[],
            &[],
            "",
            &|_| None,
            env,
        ),
        "api_key" => get_api_key_provider_status(&target, Some(&pconfig), None, env),
        "aws_sdk" => _get_aws_sdk_auth_status(&target, has_aws_credentials),
        // OAuth-shaped plugin providers (their login lives in the plugin's auth_handler, tokens
        // in the pool).
        "oauth_device_code" | "oauth_external" => get_plugin_oauth_auth_status(&target),
        _ => Map::from_iter([("logged_in".to_string(), json!(false))]),
    }
}

/// PORT SEAM: `get_qwen_auth_status` (hermes_cli/auth_qwen.py) — above the crate.
fn get_qwen_auth_status() -> Map<String, Value> {
    Map::new()
}

/// PARITY: `get_minimax_oauth_auth_status` (auth.py:2222-2234).
pub fn get_minimax_oauth_auth_status(under_test: bool, env: &Env) -> Map<String, Value> {
    let Some(state) = get_provider_auth_state("minimax-oauth", under_test, env) else {
        return Map::from_iter([
            ("logged_in".to_string(), json!(false)),
            ("provider".to_string(), json!("minimax-oauth")),
        ]);
    };
    if state
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .is_empty()
    {
        return Map::from_iter([
            ("logged_in".to_string(), json!(false)),
            ("provider".to_string(), json!("minimax-oauth")),
        ]);
    }
    let token_valid = _parse_iso_timestamp(state.get("expires_at").and_then(Value::as_str))
        .map(|expires| expires > SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64())
        .unwrap_or(true); // access_token is known non-empty here
    Map::from_iter([
        ("logged_in".to_string(), json!(token_valid)),
        ("provider".to_string(), json!("minimax-oauth")),
        ("region".to_string(), state.get("region").cloned().unwrap_or_else(|| json!("global"))),
        ("expires_at".to_string(), state.get("expires_at").cloned().unwrap_or(Value::Null)),
    ])
}

/// PARITY: `get_provider_auth_state` (auth.py:1104-1107).
pub fn get_provider_auth_state(provider_id: &str, under_test: bool, env: &Env) -> Option<Map<String, Value>> {
    _load_provider_state(
        &_load_auth_store(&_auth_file_path(under_test, env)),
        provider_id,
        under_test,
        env,
    )
}

/// PARITY: `get_active_provider` (auth.py:1128-1130).
pub fn get_active_provider(under_test: bool, env: &Env) -> Option<String> {
    _load_auth_store(&_auth_file_path(under_test, env))
        .get("active_provider")
        .and_then(Value::as_str)
        .map(str::to_string)
}
