//! Configuration management for Hermes Agent: the `hermes_cli/config.py` core.
//!
//! PARITY: hermes_cli/config.py @ a6d60ed (inventory key `hermes_cli.config`,
//! 3761 lines). This file ports the module's self-contained observable core:
//! dotted key-path navigation, merge/strip normalization, `${VAR}` expansion,
//! the `.env` reader/writer surface, env-name write policy, managed-mode and
//! install-method detection, terminal config→env bridging, raw config reads,
//! and config structure validation.
//!
//! PORT SEAMS (documented; upstream siblings own these modules and are
//! separate inventory keys — never imported across unmerged branches):
//! - Python's leading-underscore privates drop the underscore here (Rust
//!   visibility replaces it); public names match upstream exactly.
//! - The `_MISSING` sentinel becomes `Option::None` (`get_nested`).
//! - `LAUNCH_ONLY_ENV_KEYS` and the managed-mode tables are re-declared from
//!   `hermes_constants` (unported there); `env_writer_launch_denylist`'s
//!   left-core rows are re-declared statically and the external-process
//!   provider half is an injectable extra (`set_extra_launch_env_names`),
//!   defaulting to the empty registry of a fresh process.
//! - `OPTIONAL_ENV_VARS` / `DEFAULT_CONFIG` (`config_defaults`) are injectable
//!   tables defaulting to empty; every function that upstream reads them from
//!   takes the table as a parameter instead of inventing defaults.
//! - The `.env` tokenizer is a local re-declaration of the python-dotenv
//!   shapes `load_env`/`save_env_value`/`remove_env_value` are pinned to
//!   (`export ` prefix, quoted names, spaced `KEY = value`, inline ` #`
//!   comments, quoted hash data, multi-line quoted values). python-dotenv also
//!   accepts `:` as a binding separator; this tokenizer is `=`-only, and
//!   Python `int()`'s underscore/unicode-digit literals are not accepted as
//!   list indices.
//! - The parse-failure funnel (`_warn_config_parse_failure` + the corrupt
//!   backup) belongs to `config_read_errors`/`config_backups`: the default
//!   here logs only; install a hook with `set_config_parse_failure_hook`.
//! - `_worker_config_snapshot` and `agent.secret_scope` are absent: env reads
//!   and expansion resolve against the process environment (the unscoped
//!   default-profile behavior), and `_note_policy` is a no-op.
//! - `agent.skill_utils` / `moa_config.skip_deep_merge` are injectable, both
//!   fail-open like upstream's guarded imports.
//! - The load/save/migrate/command stack (`load_config`, `save_config`,
//!   `migrate_config`, `config_command`, `atomic_config_write`/`_replace`,
//!   `set_config_value`, `get_config_value`, `unset_config_value`,
//!   `edit_config`, `seed_config_file`, `redact_key`, the version-stamp and
//!   provider-normalization re-exports) is intentionally absent: it is a
//!   facade over `config_defaults`, `config_backend` (remote locks + ruamel
//!   round-trip writer), `config_backups`, `config_migrations`,
//!   `config_env_routing`, `credential_lifecycle`, `config_secret_refs`,
//!   `config_section_guard`, `config_route_guard`, `config_key_notices`,
//!   `config_language`, `agent.redact`, `agent.i18n`, `agent.skill_utils`,
//!   `gateway.display_config`, and `tools.mcp.common`. None of those is
//!   ported on `origin/main`; stubbing any of them would be fake parity. The
//!   pure guards those commands rely on (`omitted_config_paths`,
//!   `refuse_failed_read`, the `refuse_overwrite` message format,
//!   `require_readable_config_before_write`) are ported and unit-tested here
//!   so the writer lane can assemble the commands without re-deriving them.
//! - `timezone` validation degrades to silent: without a tz database
//!   (`chrono-tz` is not a workspace dependency) no zone name can be checked,
//!   which upstream also treats as "cannot be judged — nothing may be flagged"
//!   (the bare-Windows-without-`tzdata` posture).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde_json::{Map, Value};

use crate::config_issues::{push_issue, ConfigIssue};
use hermes_constants::{get_hermes_home, is_container};
use hermes_utils::{fast_safe_load, file_cache_version, mkstemp_beside, FileVersion};

// ---------------------------------------------------------------------------
// Updater shims (config.py): the old updater's install-method probes are
// disabled shims until relaunch; every caller treats these as "nothing
// special".
// ---------------------------------------------------------------------------

/// PARITY: `is_uv_tool_install` — always-false shim.
pub fn is_uv_tool_install() -> bool {
    false
}

/// PARITY: `is_unsupported_install_method` — always-false shim.
pub fn is_unsupported_install_method(_method: &str) -> bool {
    false
}

/// PARITY: `format_unsupported_install_warning` — empty-string shim.
pub fn format_unsupported_install_warning(_method: &str) -> String {
    String::new()
}

// ---------------------------------------------------------------------------
// Error types.
// ---------------------------------------------------------------------------

/// PARITY: `InvalidUserConfigError(RuntimeError)` — raised when a run that
/// cannot repair config finds invalid user YAML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidUserConfigError {
    pub message: String,
}

impl std::fmt::Display for InvalidUserConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InvalidUserConfigError {}

/// PARITY: `HomeInitializationError(RuntimeError)` (`config_home.py`) — the
/// home skeleton is unavailable, not an invalid YAML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeInitializationError {
    pub message: String,
}

impl std::fmt::Display for HomeInitializationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HomeInitializationError {}

/// The upstream exception surface of this module's operations:
/// `ValueError` (env-name policy, redacted masks, phantom siblings),
/// `TypeError` (dotted-path navigation), `IndexError` (list indices), and
/// `OSError`/`RuntimeError` (locks, storage, refused writes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A `ValueError` upstream.
    Value(String),
    /// A `TypeError` upstream.
    Type(String),
    /// An `IndexError` upstream.
    Index(String),
    /// An `OSError`/`RuntimeError` upstream (locks, storage, refused writes).
    Runtime(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Value(message)
            | ConfigError::Type(message)
            | ConfigError::Index(message)
            | ConfigError::Runtime(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ConfigError {}

/// PARITY: `config_read_errors.DotenvNotUtf8` — raised when a `.env` holding
/// an assignment to remove is not UTF-8 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotenvNotUtf8 {
    pub message: String,
}

impl std::fmt::Display for DotenvNotUtf8 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DotenvNotUtf8 {}

// ---------------------------------------------------------------------------
// Env-var name policy.
// ---------------------------------------------------------------------------

static WINDOWS_POLICY_OVERRIDE: Mutex<Option<bool>> = Mutex::new(None);

/// Test seam mirroring upstream's monkeypatch of the module-level
/// `_IS_WINDOWS` constant.
pub fn set_windows_policy_override(windows: Option<bool>) {
    *WINDOWS_POLICY_OVERRIDE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = windows;
}

fn windows_policy() -> bool {
    WINDOWS_POLICY_OVERRIDE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .unwrap_or(cfg!(windows))
}

/// PARITY: `_ENV_VAR_NAME_RE`.
fn env_var_name_re() -> &'static fancy_regex::Regex {
    static RE: LazyLock<fancy_regex::Regex> =
        LazyLock::new(|| fancy_regex::Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());
    &RE
}

/// PARITY: `_ENV_VAR_NAME_DENY_PREFIXES` — whole families whose every member
/// steers execution or config injection (enumeration cannot cover unbounded
/// names like `GIT_CONFIG_KEY_17`).
pub const ENV_VAR_NAME_DENY_PREFIXES: &[&str] = &["LD_", "DYLD_", "GIT_CONFIG_"];

/// PARITY: `hermes_constants.LAUNCH_ONLY_ENV_KEYS` — env var names only the
/// launch process may set; `.env` never owns them.
pub const LAUNCH_ONLY_ENV_KEYS: &[&str] = &[
    "HERMES_MANAGED_DIR",
    "HERMES_HOME",
    "GATEWAY_STATUS_REPORT_URL",
    "HERMES_INSTALL_STATE_DIR",
];

/// PARITY: `hermes_constants.is_launch_only_env_key` — launch-only in any
/// letter case (Windows env names are case-insensitive; folding on POSIX too
/// is harmless).
pub fn is_launch_only_env_key(name: &str) -> bool {
    let upper = name.to_uppercase();
    LAUNCH_ONLY_ENV_KEYS.iter().any(|key| *key == upper)
}

/// PARITY: `_ENV_VAR_NAME_DENYLIST` — names that influence how the next
/// subprocess executes, plus every launch-only key. `HERMES_*` overall is NOT
/// blocked; the denylist is name-by-name so it cannot break provider setup
/// wizards. Enforced on write only: pre-existing/out-of-band `.env` values
/// keep working.
const ENV_VAR_NAME_DENYLIST_NAMES: &[&str] = &[
    // Loader / linker (the LD_/DYLD_ prefixes cover the family)
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "LD_DEBUG",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
    "DYLD_FALLBACK_LIBRARY_PATH",
    "DYLD_FALLBACK_FRAMEWORK_PATH",
    // Python / Node — init-time injection beyond the loader paths
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONSTARTUP",
    "PYTHONUSERBASE",
    "PYTHONEXECUTABLE",
    "PYTHONNOUSERSITE",
    "PYTHONBREAKPOINT",
    "PYTHONCASEOK",
    "NODE_OPTIONS",
    "NODE_PATH",
    // Other interpreter / toolchain injection (same class as PYTHONPATH)
    "PERL5OPT",
    "PERL5LIB",
    "PERLLIB",
    "RUBYOPT",
    "RUBYLIB",
    "CLASSPATH",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "GOFLAGS",
    "RUSTFLAGS",
    // General / git — executed helpers, repo/config redirection, template hooks
    "PATH",
    "SHELL",
    "BROWSER",
    "EDITOR",
    "VISUAL",
    "PAGER",
    "MANPAGER",
    "GIT_SSH_COMMAND",
    "GIT_EXEC_PATH",
    "GIT_SHELL",
    "GIT_SSH",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "SUDO_ASKPASS",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "GIT_PAGER",
    "GIT_EXTERNAL_DIFF",
    "GIT_PROXY_COMMAND",
    "GIT_TEMPLATE_DIR",
    "GIT_DIR",
    // Shell init files / interactive hooks — sourced before or during execution
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "PROMPT_COMMAND",
    "VIMINIT",
    "EXINIT",
    // Hermes runtime location
    "HERMES_HOME",
    "HERMES_PROFILE",
    "HERMES_CONFIG",
    "HERMES_ENV",
    "HERMES_CONFIG_PATH",
    "HERMES_ENV_PATH",
    // MCP catalog trust root; package-manager wrappers may still set it.
    "HERMES_OPTIONAL_MCPS",
    // Security policy / approval-routing context — dedicated controls only.
    "HERMES_YOLO_MODE",
    "HERMES_ACCEPT_HOOKS",
    "HERMES_REDACT_SECRETS",
    "HERMES_INTERACTIVE",
    "HERMES_EXEC_ASK",
    "HERMES_GATEWAY_SESSION",
    "HERMES_CRON_SESSION",
    "HERMES_SINGLE_QUERY_SESSION",
    "HERMES_SESSION_KEY",
    "HERMES_SESSION_PLATFORM",
];

fn env_var_name_denylist() -> &'static BTreeSet<&'static str> {
    static DENYLIST: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
        ENV_VAR_NAME_DENYLIST_NAMES
            .iter()
            .copied()
            .chain(LAUNCH_ONLY_ENV_KEYS.iter().copied())
            .collect()
    });
    &DENYLIST
}

/// PARITY: `env_writer_launch_denylist` (`hermes_cli.auth_external_process`).
/// The left-core rows' static `launch_env` names are re-declared (exactly one
/// row carries any); the external-process provider half is plugin-registry
/// state and arrives through [`set_extra_launch_env_names`] (empty on a fresh
/// process — a provider that is not registered declares no names).
static EXTRA_LAUNCH_ENV_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_extra_launch_env_names(names: Vec<String>) {
    *EXTRA_LAUNCH_ENV_NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = names;
}

pub fn env_writer_launch_denylist() -> BTreeSet<String> {
    let mut names: BTreeSet<String> = [
        "HERMES_COPILOT_ACP_COMMAND",
        "HERMES_COPILOT_ACP_ARGS",
        "COPILOT_CLI_PATH",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    names.extend(
        EXTRA_LAUNCH_ENV_NAMES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .cloned(),
    );
    names
}

/// PARITY: `_env_var_policy_name` — Windows env names are case-insensitive,
/// POSIX not; `force_windows: None` uses the (overridable) platform default.
pub fn env_var_policy_name(key: &str, force_windows: Option<bool>) -> String {
    if force_windows.unwrap_or_else(windows_policy) {
        key.to_uppercase()
    } else {
        key.to_string()
    }
}

/// PARITY: `validate_env_var_name_for_write` — validate an env name before a
/// generic persistence write.
pub fn validate_env_var_name_for_write(key: &str) -> Result<(), ConfigError> {
    if !env_var_name_re().is_match(key).unwrap_or(false) {
        return Err(ConfigError::Value(format!(
            "Invalid environment variable name: '{key}'"
        )));
    }
    let policy_name = env_var_policy_name(key, None);
    let launch_hit = env_writer_launch_denylist()
        .iter()
        .any(|name| env_var_policy_name(name, None) == policy_name);
    let prefix_hit = ENV_VAR_NAME_DENY_PREFIXES
        .iter()
        .any(|prefix| policy_name.starts_with(prefix));
    if env_var_name_denylist().contains(policy_name.as_str()) || launch_hit || prefix_hit {
        return Err(ConfigError::Value(format!(
            "Environment variable '{key}' is on the writer denylist. \
             Names that influence subprocess execution (LD_PRELOAD, PYTHONPATH, PATH, EDITOR, ...) \
             or Hermes runtime location and security policy (HERMES_HOME, HERMES_YOLO_MODE, ...) \
             cannot be persisted via the env writer. If you really need this, edit ~/.hermes/.env \
             directly."
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Env registries.
// ---------------------------------------------------------------------------

/// PARITY: `_EXTRA_ENV_KEYS` — env var names written to `.env` that aren't in
/// `OPTIONAL_ENV_VARS` (managed by setup/provider flows directly), plus the
/// left-core rows' profile env names.
pub static EXTRA_ENV_KEYS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    [
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_TOKEN",
        "DISCORD_HOME_CHANNEL",
        "DISCORD_HOME_CHANNEL_NAME",
        "TELEGRAM_HOME_CHANNEL",
        "TELEGRAM_HOME_CHANNEL_NAME",
        "SLACK_HOME_CHANNEL",
        "SLACK_HOME_CHANNEL_NAME",
        "SIGNAL_ACCOUNT",
        "SIGNAL_HTTP_URL",
        "SIGNAL_ALLOWED_USERS",
        "SIGNAL_GROUP_ALLOWED_USERS",
        "SIGNAL_HOME_CHANNEL",
        "SIGNAL_HOME_CHANNEL_NAME",
        "SMS_HOME_CHANNEL",
        "SMS_HOME_CHANNEL_NAME",
        "DINGTALK_CLIENT_ID",
        "DINGTALK_CLIENT_SECRET",
        "BLUEBUBBLES_SERVER_URL",
        "BLUEBUBBLES_PASSWORD",
        "BLUEBUBBLES_HOME_CHANNEL",
        "BLUEBUBBLES_HOME_CHANNEL_NAME",
        "QQ_APP_ID",
        "QQ_CLIENT_SECRET",
        "QQBOT_HOME_CHANNEL",
        "QQBOT_HOME_CHANNEL_NAME",
        // legacy aliases (pre-rename, still read for back-compat)
        "QQ_HOME_CHANNEL",
        "QQ_HOME_CHANNEL_NAME",
        "QQ_ALLOWED_USERS",
        "QQ_GROUP_ALLOWED_USERS",
        "QQ_ALLOW_ALL_USERS",
        "QQ_MARKDOWN_SUPPORT",
        "QQ_STT_API_KEY",
        "QQ_STT_BASE_URL",
        "QQ_STT_MODEL",
        "IRC_SERVER",
        "IRC_PORT",
        "IRC_NICKNAME",
        "IRC_CHANNEL",
        "IRC_USE_TLS",
        "IRC_SERVER_PASSWORD",
        "IRC_NICKSERV_PASSWORD",
        "TERMINAL_ENV",
        "TERMINAL_SSH_KEY",
        "TERMINAL_SSH_PORT",
        // Deprecated (replaced by display.tool_progress) but STILL READ by the
        // gateway as a back-compat fallback.
        "HERMES_TOOL_PROGRESS_MODE",
        "WHATSAPP_MODE",
        "WHATSAPP_ENABLED",
        "MATTERMOST_HOME_CHANNEL",
        "MATTERMOST_HOME_CHANNEL_NAME",
        "MATTERMOST_REPLY_MODE",
        "MATRIX_PASSWORD",
        "MATRIX_ENCRYPTION",
        "MATRIX_DEVICE_ID",
        "MATRIX_HOME_ROOM",
        "MATRIX_REQUIRE_MENTION",
        "MATRIX_FREE_RESPONSE_ROOMS",
        "MATRIX_AUTO_THREAD",
        "MATRIX_DM_AUTO_THREAD",
        "MATRIX_RECOVERY_KEY",
        "BRV_API_KEY",
        "RETAINDB_API_KEY",
        "RETAINDB_BASE_URL",
        // ACP (Agent Client Protocol) keys — profile-isolable.
        "HERMES_ACP_AUTH_METHOD",
        "HERMES_ACP_AUTO_APPROVE",
        // left-core profile_env rows
        "HERMES_COPILOT_ACP_COMMAND",
        "HERMES_COPILOT_ACP_ARGS",
        "COPILOT_CLI_PATH",
        "COPILOT_ACP_BASE_URL",
    ]
    .into_iter()
    .collect()
});

/// PARITY: `_ENV_CONFIG_KEYS` — keys `hermes config set` routes to `.env`
/// through the provider credential lifecycle.
pub static ENV_CONFIG_KEYS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    [
        "OPENROUTER_API_KEY",
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "VOICE_TOOLS_OPENAI_KEY",
        "EXA_API_KEY",
        "PARALLEL_API_KEY",
        "FIRECRAWL_API_KEY",
        "FIRECRAWL_API_URL",
        "FIRECRAWL_GATEWAY_URL",
        "TOOL_GATEWAY_URL",
        "CONNECTOR_GATEWAY_URL",
        "TOOL_GATEWAY_DOMAIN",
        "TOOL_GATEWAY_SCHEME",
        "TOOL_GATEWAY_USER_TOKEN",
        "TAVILY_API_KEY",
        "PERPLEXITY_API_KEY",
        "API_SERVER_KEY",
        "BROWSERBASE_API_KEY",
        "BROWSERBASE_PROJECT_ID",
        "BROWSER_USE_API_KEY",
        "FAL_KEY",
        "TELEGRAM_BOT_TOKEN",
        "DISCORD_BOT_TOKEN",
        "TERMINAL_SSH_HOST",
        "TERMINAL_SSH_USER",
        "TERMINAL_SSH_KEY",
        "SUDO_PASSWORD",
        "SLACK_BOT_TOKEN",
        "SLACK_APP_TOKEN",
        "GITHUB_TOKEN",
    ]
    .into_iter()
    .collect()
});

/// PARITY: `_is_env_config_key` — whether `hermes config set` routes this
/// credential-shaped key to `.env` through the provider credential lifecycle.
/// Non-secret env settings (`*_HOME_CHANNEL`, `*_ALLOWED_USERS`) are
/// `config_env_routing.is_env_setting_key` and take the plain `.env` path.
pub fn is_env_config_key(key: &str) -> bool {
    if key.contains('.') {
        return false;
    }
    let key_upper = key.to_uppercase();
    ENV_CONFIG_KEYS.contains(key_upper.as_str())
        || key_upper.ends_with("_API_KEY")
        || key_upper.ends_with("_TOKEN")
        || key_upper.ends_with("_SECRET")
        || key_upper.starts_with("TERMINAL_SSH")
}

/// PARITY: `custom_endpoint_key_env` — env var name holding a custom
/// endpoint's API key. `identity` is the endpoint's own id (Desktop endpoint
/// id, or `host:port` for CLI setup), so two endpoints on one host get
/// separate slots. The fixed `HERMES_CUSTOM_` prefix keeps the name POSIX-valid
/// when the slug starts with a digit (`save_env_value` rejects those).
pub fn custom_endpoint_key_env(identity: &str) -> String {
    let upper = identity.to_uppercase();
    let mut slug = String::new();
    for ch in upper.chars() {
        if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
            slug.push(ch);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    if slug.is_empty() {
        "HERMES_CUSTOM_API_KEY".to_string()
    } else {
        format!("HERMES_CUSTOM_{slug}_API_KEY")
    }
}

// ---------------------------------------------------------------------------
// Managed mode (NixOS declarative config) and install-method detection.
// ---------------------------------------------------------------------------

const NIX_MANAGED_SYSTEMS: &[&str] = &["nixos", "home-manager"];
const MANAGED_TRUE_VALUES: &[&str] = &["true", "1", "yes"];
const LEGACY_MANAGED_SYSTEM: &str = "nixos";
const IGNORED_MANAGED_VALUES: &[&str] = &["brew", "homebrew"];
const MANAGED_FALSE_VALUES: &[&str] = &["false", "0", "no", "off"];

/// PARITY: `_NIX_STORE` — module-level so tests can point it elsewhere without
/// touching `/nix/store`.
pub const NIX_STORE: &str = "/nix/store";

/// PARITY: `get_managed_system` — the package manager owning this install, if
/// any. Signals: `HERMES_MANAGED` env var (systemd service) or a `.managed`
/// marker file in HERMES_HOME (NixOS activation script — interactive shells
/// don't see the service env). An unreadable or empty marker still counts as
/// managed (the legacy NixOS shape). An explicit opt-out is not a package
/// manager named "false" (#12864); Homebrew is not a distribution method.
pub fn get_managed_system(home: Option<&Path>) -> Option<String> {
    let env_marker = env::var("HERMES_MANAGED")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let mut marker = if env_marker.is_empty() {
        None
    } else {
        Some(env_marker)
    };
    if marker.is_none() {
        let managed_marker = home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| get_hermes_home())
            .join(".managed");
        if managed_marker.exists() {
            marker = Some(match fs::read(&managed_marker) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).trim().to_lowercase(),
                // An unreadable marker is still a marker: fail closed.
                Err(_) => String::new(),
            });
        }
    }
    let marker = marker?;
    if IGNORED_MANAGED_VALUES.contains(&marker.as_str())
        || MANAGED_FALSE_VALUES.contains(&marker.as_str())
    {
        return None;
    }
    // An install from an earlier version sets a bare "true"/empty marker; only
    // the NixOS module did that.
    if marker.is_empty() || MANAGED_TRUE_VALUES.contains(&marker.as_str()) {
        return Some(LEGACY_MANAGED_SYSTEM.to_string());
    }
    Some(marker)
}

/// PARITY: `is_managed` — package-manager-managed mode.
pub fn is_managed() -> bool {
    get_managed_system(None).is_some()
}

/// PARITY: `_NIX_UPDATE_MSG` — Nix installs arrive by several routes (nix run,
/// nix profile, system flake, home-manager) and the running process cannot
/// tell which, so the text names the routes instead of one command.
pub const NIX_UPDATE_MSG: &str = "Update Hermes through the Nix source that installed it \
(e.g. nix profile upgrade, or update your flake input and rebuild with nixos-rebuild or home-manager switch)";

/// PARITY: `get_managed_update_command` — the preferred upgrade command for a
/// managed install.
pub fn get_managed_update_command() -> Option<String> {
    match get_managed_system(None).as_deref() {
        Some(system) if NIX_MANAGED_SYSTEMS.contains(&system) => Some(NIX_UPDATE_MSG.to_string()),
        _ => None,
    }
}

/// PARITY: `_SUPPORTED_INSTALL_METHODS` — "apt" is the Termux APT distribution
/// identifier, not a generic Debian/Ubuntu signal; "home-manager" is listed
/// because the managed marker can return it and a stamp must name every method
/// this function returns.
const SUPPORTED_INSTALL_METHODS: &[&str] = &[
    "apt",
    "docker",
    "nix",
    "nixos",
    "home-manager",
    "git",
    "unknown",
];

/// PARITY: `_install_method_stamp`.
fn install_method_stamp(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let method = text.trim().to_lowercase();
    if SUPPORTED_INSTALL_METHODS.contains(&method.as_str()) {
        Some(method)
    } else {
        None
    }
}

/// PARITY: `_running_in_container` — import-safe
/// `hermes_constants.is_container` (never fails here).
fn running_in_container() -> bool {
    is_container()
}

/// PARITY: `get_project_root`. PORT SEAM: upstream resolves the checkout from
/// `hermes_cli._startup_fast.project_root_str` (the package file's location);
/// the Rust binary has no package location, so an explicit override (test /
/// bootstrap seam) wins and the process cwd stands in.
static PROJECT_ROOT_OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_project_root_override(root: Option<PathBuf>) {
    *PROJECT_ROOT_OVERRIDE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = root;
}

pub fn get_project_root() -> PathBuf {
    PROJECT_ROOT_OVERRIDE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// PARITY: `detect_install_method` — apt/docker/nix/nixos/home-manager/git/unknown.
/// Order: code-scoped `<install tree>/.install_method` stamp (authoritative) →
/// legacy `$HERMES_HOME/.install_method` → managed marker → /nix/store path →
/// `.git` dir (or `gitdir:` pointer file) → unknown. The stamp lives next to
/// the code because HERMES_HOME is shared data: a container and a host install
/// can bind-mount the same home, so a home-scoped `docker` stamp would make the
/// host `hermes update` refuse to run — a legacy `docker` value is ignored
/// unless we are really inside a container, and being in a container alone
/// never implies 'docker' (#34397).
pub fn detect_install_method(project_root: Option<&Path>) -> String {
    let root: PathBuf = match project_root {
        Some(path) => path.to_path_buf(),
        None => get_project_root(),
    };
    if let Some(method) = install_method_stamp(&root.join(".install_method")) {
        return method;
    }

    if let Some(method) = install_method_stamp(&get_hermes_home().join(".install_method")) {
        if !(method == "docker" && !running_in_container()) {
            return method;
        }
    }

    if let Some(managed) = get_managed_system(None) {
        return managed.replace(' ', "-");
    }

    // Code under /nix/store/ is the hallmark of a nix-built install.
    if let Ok(resolved) = root.canonicalize() {
        let nix_store = Path::new(NIX_STORE);
        if resolved != nix_store && resolved.ancestors().skip(1).any(|parent| parent == nix_store) {
            return "nix".to_string();
        }
    }

    // A .git directory, or a `gitdir:` pointer file for worktrees.
    let git_path = root.join(".git");
    if git_path.is_dir() {
        return "git".to_string();
    }
    if let Ok(text) = fs::read_to_string(&git_path) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if text.trim_start().starts_with("gitdir:") {
            return "git".to_string();
        }
    }
    "unknown".to_string()
}

/// PARITY: `is_nix_install_method` — true for every install method Nix owns.
pub fn is_nix_install_method(method: &str) -> bool {
    method == "nix" || NIX_MANAGED_SYSTEMS.contains(&method)
}

/// PARITY: `_UPDATE_COMMAND_BY_METHOD` — "apt" == Termux APT by contract; uses
/// Termux's `pkg`.
const UPDATE_COMMAND_BY_METHOD: &[(&str, &str)] = &[
    ("docker", "docker pull nousresearch/hermes-agent:latest"),
    ("apt", "pkg upgrade hermes-agent"),
];

/// PARITY: `recommended_update_command_for_method` — the update command or
/// guidance for a given install method.
pub fn recommended_update_command_for_method(method: &str) -> String {
    if is_nix_install_method(method) {
        return NIX_UPDATE_MSG.to_string();
    }
    UPDATE_COMMAND_BY_METHOD
        .iter()
        .find(|(name, _)| *name == method)
        .map(|(_, command)| command.to_string())
        .unwrap_or_else(|| "hermes update".to_string())
}

/// PARITY: `recommended_update_command` — the best update command for the
/// current installation. Managed state wins over the code-scoped stamp: a
/// managed install can carry a stale stamp naming an update path the managed
/// guard refuses. PORT SEAM: the project root comes from [`get_project_root`].
pub fn recommended_update_command() -> String {
    if let Some(command) = get_managed_update_command() {
        return command;
    }
    recommended_update_command_for_method(&detect_install_method(Some(&get_project_root())))
}

/// PARITY: `_DOCKER_UPDATE_MESSAGE` — shared by `cmd_update` and
/// `_cmd_update_check` (hermes_cli/main.py) so the wording never forks. The
/// published image excludes `.git`, so the git update path can never succeed
/// there and the generic "reinstall via install.sh" fallback would install a
/// NEW host-side Hermes.
pub const DOCKER_UPDATE_MESSAGE: &str = "✗ ``hermes update`` doesn't apply inside the Docker container.\n\
\n\
Hermes Agent runs as a published image (nousresearch/hermes-agent), not a\n\
git checkout — the container has no working tree to pull into.  Update by\n\
pulling a fresh image and restarting your container instead:\n\
\n\
  docker pull nousresearch/hermes-agent:latest\n\
  # then restart whatever started the container, e.g.:\n\
  docker compose up -d --force-recreate hermes-agent\n\
  # or, for ad-hoc runs, exit the current container and `docker run` again\n\
\n\
Verify the new version after restart:\n\
  docker run --rm nousresearch/hermes-agent:latest --version\n\
\n\
Notes:\n\
  • If you pinned a specific tag (e.g. ``:v0.14.0``) the ``:latest`` tag\n\
    won't move your container — pull the newer tag you actually want, or\n\
    switch to ``:latest`` / ``:main`` for rolling updates.  See available\n\
    tags at https://hub.docker.com/r/nousresearch/hermes-agent/tags\n\
  • On a ``-desktop`` tag (the one carrying Bot Screen)?  Keep the suffix:\n\
    the unsuffixed image has no Xvnc/Xfce and no sudo to add them, so\n\
    pulling it stops the bots' screens from starting.\n\
  • Your config and session history live under ``$HERMES_HOME`` (``/opt/data``\n\
    in the container, typically bind-mounted from the host) and persist\n\
    across image upgrades — re-pulling doesn't lose any state.\n\
  • Running a fork?  Build your own image with this repo's ``Dockerfile``\n\
    and replace the ``docker pull`` step with your build/push pipeline.";

/// PARITY: `format_docker_update_message` — the user-facing message for
/// `hermes update` inside Docker.
pub fn format_docker_update_message() -> String {
    DOCKER_UPDATE_MESSAGE.to_string()
}

/// PARITY: `format_managed_message` — build a user-facing error for managed
/// installs.
pub fn format_managed_message(action: &str) -> String {
    let managed_system =
        get_managed_system(None).unwrap_or_else(|| "a package manager".to_string());
    format!(
        "Cannot {action}: this Hermes installation is managed by {managed_system}.\n\
         Use your package manager to upgrade or reinstall Hermes."
    )
}

/// PARITY: `managed_error` — print the user-friendly error for managed mode to
/// stderr.
pub fn managed_error(action: &str) {
    eprintln!("{}", format_managed_message(action));
}

/// PARITY: `get_container_exec_info` — read container mode metadata from
/// `HERMES_HOME/.container-mode`. Written by the NixOS activation script when
/// container.enable = true; tells the host CLI to exec into the container
/// instead of running locally. `None` when container mode is off, when already
/// inside the container, or when `HERMES_DEV=1` is set. Only FileNotFoundError
/// is swallowed; other errors (permissions, malformed data) propagate.
pub fn get_container_exec_info() -> io::Result<Option<HashMap<String, String>>> {
    if env::var("HERMES_DEV").unwrap_or_default() == "1" {
        return Ok(None);
    }
    if is_container() {
        return Ok(None);
    }
    let path = get_hermes_home().join(".container-mode");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if let Some(stripped) = text.strip_prefix('\u{feff}') {
        text = stripped.to_string();
    }
    let mut info: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.contains('=') && !line.starts_with('#') {
            if let Some((key, value)) = line.split_once('=') {
                info.insert(key.trim().to_string(), value.trim().to_string());
            }
        }
    }
    Ok(Some(HashMap::from([
        (
            "backend".to_string(),
            info.get("backend").cloned().unwrap_or_else(|| "docker".to_string()),
        ),
        (
            "container_name".to_string(),
            info.get("container_name").cloned().unwrap_or_else(|| "hermes-agent".to_string()),
        ),
        (
            "exec_user".to_string(),
            info.get("exec_user").cloned().unwrap_or_else(|| "hermes".to_string()),
        ),
        (
            "hermes_bin".to_string(),
            info.get("hermes_bin")
                .cloned()
                .unwrap_or_else(|| "/data/current-package/bin/hermes".to_string()),
        ),
    ])))
}

// ---------------------------------------------------------------------------
// Config paths / HERMES_HOME skeleton.
// ---------------------------------------------------------------------------

/// PARITY: `get_config_path` — the main config file path.
pub fn get_config_path() -> PathBuf {
    get_hermes_home().join("config.yaml")
}

/// PARITY: `get_env_path` — the `.env` file path (for API keys).
pub fn get_env_path() -> PathBuf {
    get_hermes_home().join(".env")
}

/// PARITY: `hermes_constants._container_or_chmod_skipped` — the
/// `HERMES_CONTAINER`/`HERMES_SKIP_CHMOD` operator overrides on top of the
/// container detection signals. Volume-mounted config is not forced to
/// owner-only in containers: gateway and dashboard may run as different UIDs,
/// or the mount itself needs broader permissions.
fn container_or_chmod_skipped() -> bool {
    if !env::var("HERMES_CONTAINER").unwrap_or_default().is_empty()
        || !env::var("HERMES_SKIP_CHMOD").unwrap_or_default().is_empty()
    {
        return true;
    }
    is_container()
}

/// PARITY: `hermes_constants._chown_to_hermes_uid` — apply `HERMES_UID` /
/// `HERMES_GID`-based ownership when those env vars are set (#34107 — Docker
/// deployments need this so profile subdirs created at runtime don't land as
/// root:root).
fn chown_to_hermes_uid(path: &Path) {
    #[cfg(unix)]
    {
        let uid = env::var("HERMES_UID").ok().and_then(|v| v.trim().parse::<u32>().ok());
        let gid = env::var("HERMES_GID").ok().and_then(|v| v.trim().parse::<u32>().ok());
        if let Some(uid) = uid {
            // gid u32::MAX (= (uid_t)-1) leaves the group unchanged.
            let gid = gid.unwrap_or(u32::MAX);
            let c_path = match std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
                Ok(c_path) => c_path,
                Err(_) => return,
            };
            unsafe {
                let _ = libc::chown(c_path.as_ptr(), uid, gid);
            }
        }
    }
}

/// PARITY: `_secure_dir` → `hermes_constants.apply_secure_dir_policy`: chmod a
/// directory owner-only (0700) and apply HERMES_UID/GID ownership. No-op when
/// managed (activation sets 0640 group-readable); in a container only an
/// explicit `HERMES_HOME_MODE` is applied (a bind-mounted data dir is often
/// shared with sibling containers, #10757). `HERMES_HOME_MODE` (e.g. 0701)
/// overrides the mode so a web server can traverse HERMES_HOME to a served
/// subdirectory without directory listings.
fn secure_dir(path: &Path) {
    if get_managed_system(None).is_some() {
        return;
    }
    let explicit_mode = env::var("HERMES_HOME_MODE").unwrap_or_default().trim().to_string();
    if container_or_chmod_skipped() && explicit_mode.is_empty() {
        chown_to_hermes_uid(path);
        return;
    }
    let mode = u32::from_str_radix(
        if explicit_mode.is_empty() { "700" } else { &explicit_mode },
        8,
    )
    .unwrap_or(0o700);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = mode;
    chown_to_hermes_uid(path);
}

/// PARITY: `_secure_file` — chmod a file 0600. Skipped when managed
/// (activation sets 0640 group-readable) or in a container (mounts often need
/// broader permissions).
fn secure_file(path: &Path) {
    if is_managed() || container_or_chmod_skipped() {
        return;
    }
    if path.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
}

/// PARITY: `_HERMES_HOME_SUBDIRS`.
const HERMES_HOME_SUBDIRS: &[&str] = &[
    "cron",
    "sessions",
    "logs",
    "logs/curator",
    "memories",
    "pairing",
    "hooks",
    "image_cache",
    "audio_cache",
    "skills",
];

/// A `profiles/<name>` home: created only by an explicit profile switch, never
/// materialized as a side effect (upstream
/// `hermes_constants.assert_named_profile_home_live` +
/// `mkdir_under_hermes_home`; the tombstone registry is unported).
fn named_profile_home(home: &Path) -> bool {
    home.parent()
        .and_then(|parent| parent.file_name())
        .map(|name| name == "profiles")
        .unwrap_or(false)
}

/// PARITY: `config_home._ensure_directory` — create or verify one home
/// directory; a symlink chain on the path that no longer resolves is an error,
/// never silently replaced ("Never materialize a missing mount's target on the
/// underlying disk"). PORT SEAM: upstream's `hermes_dir_acl` setgid grant is a
/// packaging-side concern; creation here is `create_dir_all`, with the
/// named-profile never-create rule preserved.
fn ensure_directory(
    path: &Path,
    create: bool,
    secure: bool,
    home: &Path,
) -> Result<(), HomeInitializationError> {
    // Every directory link on the path, shallowest first (upstream
    // `_directory_links`: reversed(path.parents) + the path itself).
    let mut links: Vec<PathBuf> = Vec::new();
    for ancestor in path.ancestors() {
        if fs::symlink_metadata(ancestor)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
        {
            links.push(ancestor.to_path_buf());
        }
    }
    links.reverse();
    let detail = links
        .iter()
        .map(|link| {
            let target = fs::read_link(link)
                .map(|target| target.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "?".to_string());
            format!("{} -> {target}", link.display())
        })
        .collect::<Vec<_>>()
        .join("; ");
    for link in &links {
        if !link.is_dir() {
            return Err(HomeInitializationError {
                message: format!(
                    "Cannot initialize Hermes directory {}: Directory link is unavailable: {}. {}. \
                     Check the directory/link target, mount availability and access permissions; \
                     restore the mount or repair the link before retrying. Hermes has not replaced \
                     the link or created its missing target.",
                    path.display(),
                    link.display(),
                    if detail.is_empty() {
                        String::new()
                    } else {
                        format!("Directory links: {detail}. ")
                    }
                ),
            });
        }
    }
    if create {
        if named_profile_home(home) && !home.is_dir() {
            return Err(HomeInitializationError {
                message: format!(
                    "Cannot initialize Hermes directory {}: Required directory does not exist: {}",
                    path.display(),
                    home.display()
                ),
            });
        }
        fs::create_dir_all(path).map_err(|e| home_init_error(path, &e, &detail))?;
    } else if !path.is_dir() {
        return Err(HomeInitializationError {
            message: format!(
                "Cannot initialize Hermes directory {}: Required directory does not exist: {}",
                path.display(),
                path.display()
            ),
        });
    }
    if secure {
        // The operator owns permissions beyond a link at or under the home
        // boundary (macOS /tmp -> /private/tmp says nothing about who owns the
        // home): skip the chmod when such a link is on the path.
        let operator_owned = links.iter().any(|link| link.starts_with(home));
        if !operator_owned {
            secure_dir(path);
        }
    }
    Ok(())
}

fn home_init_error(path: &Path, error: &io::Error, detail: &str) -> HomeInitializationError {
    HomeInitializationError {
        message: format!(
            "Cannot initialize Hermes directory {}: {}. {}Check the directory/link target, mount \
             availability and access permissions; restore the mount or repair the link before \
             retrying. Hermes has not replaced the link or created its missing target.",
            path.display(),
            error,
            if detail.is_empty() {
                String::new()
            } else {
                format!("Directory links: {detail}. ")
            }
        ),
    }
}

/// PARITY: `_ensure_default_soul_md` — seed `DEFAULT_SOUL_MD` on first run;
/// upgrade a legacy comment-only scaffold in place. A SOUL.md the user
/// actually customized is never touched.
fn ensure_default_soul_md(home: &Path) -> io::Result<()> {
    use crate::default_soul::{is_legacy_template_soul, DEFAULT_SOUL_MD};
    let soul_path = home.join("SOUL.md");
    if soul_path.exists() {
        match fs::read(&soul_path) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                if !is_legacy_template_soul(text) {
                    return Ok(());
                }
            }
            // Upstream swallows OSError/UnicodeDecodeError on the read.
            Err(_) => return Ok(()),
        }
    }
    match fs::write(&soul_path, DEFAULT_SOUL_MD) {
        Ok(()) => {}
        Err(err) => {
            if !soul_path.is_symlink() {
                return Err(err);
            }
            // A symlink the seed cannot write through — cyclic (`SOUL.md ->
            // SOUL.md`, ELOOP) or dangling into a missing directory (ENOENT) —
            // can never hold an identity file, and the OSError became
            // HomeInitializationError on EVERY boot (launchd exit-75 relaunch
            // storm, #114592). Seed the default IN PLACE OF the link, never
            // through it; mkstemp + replace keeps concurrent gateway boots off
            // one shared path. A working link is never reached here: the write
            // above succeeds through it.
            let (mut tmp, tmp_path) = mkstemp_beside(&soul_path, ".SOUL.md.", ".seed").map_err(
                |e| {
                    io::Error::other(format!(
                        "cannot stage SOUL.md seed beside {}: {e}",
                        soul_path.display()
                    ))
                },
            )?;
            let write = tmp
                .as_file()
                .write_all(DEFAULT_SOUL_MD.as_bytes())
                .and_then(|_| tmp.as_file().sync_all());
            if let Err(err) = write.and_then(|_| hermes_utils::atomic_replace(&tmp_path, &soul_path)) {
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
        }
    }
    secure_file(&soul_path);
    Ok(())
}

/// PARITY: `ensure_hermes_home` — ensure the `~/.hermes` directory skeleton
/// exists with secure permissions. Memoized per home path (upstream runs this
/// on EVERY `load_config()`, and the ~14 mkdir/chmod syscalls made repeated
/// loads the dominant cost of hot read paths). PORT SEAM: upstream checks the
/// named-profile tombstone registry BEFORE the memo so a stale empty shell
/// cannot skip the deleted-profile guard; that registry is unported, so this
/// port only refuses to materialize a missing `profiles/<name>` home.
pub fn ensure_hermes_home() -> Result<(), HomeInitializationError> {
    static ENSURED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(|| Mutex::new(BTreeSet::new()));
    let home = get_hermes_home();
    let key = home.to_string_lossy().into_owned();

    let mut ensured = ensured
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if ensured.contains(&key) && home.is_dir() {
        return Ok(());
    }
    initialize_home(&home, HERMES_HOME_SUBDIRS, &mut ensured)
}

/// PARITY: `config_home.initialize_home` — home + subdirs + SOUL.md, with the
/// managed-mode carve-outs (activation-script modes win: the home is never
/// created or secured, only the required subdirs are ensured, plus an
/// unsecured `logs/curator`) and the pre-init umask so managed group-shares
/// are not defeated by the process umask.
fn initialize_home(
    home: &Path,
    subdirs: &[&str],
    ensured: &mut BTreeSet<String>,
) -> Result<(), HomeInitializationError> {
    let managed = is_managed();
    #[cfg(unix)]
    let old_umask = if managed {
        Some(unsafe { libc::umask(0o007) })
    } else {
        None
    };
    #[cfg(not(unix))]
    let old_umask: Option<u32> = None;
    let result = (|| -> Result<(), HomeInitializationError> {
        ensure_directory(home, !managed, !managed, home)?;
        let required: Vec<&str> = if managed {
            vec!["cron", "sessions", "logs", "memories"]
        } else {
            subdirs.to_vec()
        };
        for subdir in required {
            ensure_directory(&home.join(subdir), !managed, !managed, home)?;
        }
        if managed {
            ensure_directory(&home.join("logs").join("curator"), true, false, home)?;
        }
        ensure_default_soul_md(home).map_err(|e| HomeInitializationError {
            message: format!(
                "Cannot initialize Hermes home {}: {e}. Check storage availability and access permissions.",
                home.display()
            ),
        })?;
        Ok(())
    })();
    if let Some(old) = old_umask {
        #[cfg(unix)]
        unsafe {
            libc::umask(old);
        }
    }
    result?;
    // Plugin discovery rebinds the resolved home. Record both spellings so the
    // memo never repeats chmod through a different path.
    ensured.insert(home.to_string_lossy().into_owned());
    if let Ok(resolved) = fs::canonicalize(home) {
        ensured.insert(resolved.to_string_lossy().into_owned());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Python-shaped value helpers.
// ---------------------------------------------------------------------------

/// The Python `type(value).__name__` for a JSON-modeled value — used in error
/// messages and notices that upstream formats from live Python types.
pub fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python truthiness for a JSON-modeled value (`None`/`False`/`0`/`""`/`[]`/`{}`
/// are falsy).
pub fn json_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::Number(number) => number.as_f64().map(|f| f == 0.0).unwrap_or(false),
        Value::String(s) => s.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}

/// Python `str(value)` for the scalar shapes config display strings carry.
pub fn python_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(s) => s.clone(),
        // Non-scalar callers never reach here (upstream str() on a dict/list
        // renders a repr these paths do not emit).
        other => other.to_string(),
    }
}

/// Python `json.dumps(value)` (default separators, `ensure_ascii` switchable).
pub fn python_json_dumps(value: &Value, ensure_ascii: bool) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => {
            if let Some(i) = number.as_i64() {
                i.to_string()
            } else if let Some(u) = number.as_u64() {
                u.to_string()
            } else {
                let f = number.as_f64().unwrap_or(0.0);
                let rendered = format!("{f}");
                // Python emits an explicit exponent sign.
                match rendered.split_once('e') {
                    Some((mantissa, exponent)) => {
                        let exponent = exponent.trim_start_matches('+');
                        match exponent.split_once('-') {
                            Some((digits, _)) => format!("{mantissa}e-{digits}"),
                            None => format!("{mantissa}e+{exponent}"),
                        }
                    }
                    None => rendered,
                }
            }
        }
        Value::String(s) => json_quote_string(s, ensure_ascii),
        Value::Array(items) => {
            let rendered: Vec<String> =
                items.iter().map(|item| python_json_dumps(item, ensure_ascii)).collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Object(map) => {
            let rendered: Vec<String> = map
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        json_quote_string(key, ensure_ascii),
                        python_json_dumps(value, ensure_ascii)
                    )
                })
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
    }
}

fn json_quote_string(s: &str, ensure_ascii: bool) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ensure_ascii && (c as u32) > 0x7f => {
                let code = c as u32;
                if code > 0xffff {
                    // Surrogate pair, like Python's \U escapes in JSON output.
                    let value = code - 0x10000;
                    let high = 0xd800 + (value >> 10);
                    let low = 0xdc00 + (value & 0x3ff);
                    out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
                } else {
                    out.push_str(&format!("\\u{code:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn safe_shell_word_re() -> &'static fancy_regex::Regex {
    static RE: LazyLock<fancy_regex::Regex> =
        LazyLock::new(|| fancy_regex::Regex::new(r"^[^\w@%+=:,./-]*$").unwrap());
    &RE
}

/// Python `shlex.quote(value)` — for command hints that embed user values.
pub fn shlex_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if safe_shell_word_re().is_match(value).unwrap_or(true) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Python `repr(value)` for the string shapes error/hint text embeds.
fn python_repr_str(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len() + 2);
    escaped.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\'' => escaped.push_str("\\'"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c => escaped.push(c),
        }
    }
    escaped.push('\'');
    escaped
}
