//! CLI-layer parity surfaces from `hermes_cli/`.
//!
//! Leaf modules only: everything here is dependency-free at the Hermes level
//! so this crate can sit below the agent, gateway, and tool layers that import
//! it upstream.

//! The `config_defaults` mega-`json!` literal expands past the default
//! macro recursion limit; 1024 covers it with headroom.
#![recursion_limit = "1024"]

pub mod backend_migration_marker;
pub mod build_info;
pub mod cli_output;
pub mod cli_tui_wrap;
pub mod colors;
pub mod config_defaults;
pub mod config_defaults_auxiliary;
pub mod config_issues;
pub mod config_key_notices;
pub mod config_turn_limit;
pub mod dashboard_auth;
pub mod default_soul;
pub mod fs_utils;
pub mod gateway_migrate_backends_timeouts;
pub mod git_revision;
pub mod input_sanitize;
pub mod lifecycle;
pub mod main_query_file;
pub mod model_search;
pub mod plugin_compat;
pub mod plugin_install_phase;
pub mod relay_plugin_cutover;
pub mod secret_prompt;
pub mod setup_hidden_env;
pub mod sizefmt;
pub mod sqlite_util;
pub mod storage_limits;
pub mod timefmt;
pub mod timeouts;
pub mod toolset_scope;
pub mod toolset_validation;
pub mod url_utils;
pub mod utf8;

pub use backend_migration_marker::{backend_retired_by_migration, MANIFEST_NAME};
pub use cli_tui_wrap::{prefix_wrapped_rows, wrap_rows};
pub use config_defaults::{
    base_url, default_config, msg, optional_env_vars, prov, setting, skill, tool, voice_defaults,
    Category, OptionalEnvVars, DEFAULT_SANDBOX_IMAGE, DEFAULT_VERCEL_IMAGE, LEGACY_SANDBOX_IMAGE,
    LEGACY_SANDBOX_IMAGES, LEGACY_VERCEL_RUNTIME,
};
pub use config_defaults_auxiliary::auxiliary_defaults;
pub use config_issues::{push_issue, ConfigIssue};
pub use config_key_notices::unknown_subkey_refusal;
pub use config_turn_limit::{turn_limit_label, TURN_LIMIT_UNLIMITED};
pub use gateway_migrate_backends_timeouts::{
    RESTART_HANDOFF_SECONDS, ROLLBACK_VERIFY_SECONDS, VERIFY_SECONDS,
};
pub use main_query_file::{
    query_file_error_message, read_query_file, QueryFileError, QUERY_FILE_EXIT_CODE,
};
pub use plugin_install_phase::InstallPhase;
pub use relay_plugin_cutover::{
    configured_legacy_relay_env_vars, legacy_relay_plugin_keys, LEGACY_RELAY_EXPORT_ENV_VARS,
    LEGACY_RELAY_PLUGIN_KEYS, RELAY_PLUGINS_CONFIG_ENV,
};
pub use toolset_scope::toolset_allowed_for_platform;
pub use url_utils::format_url_host;

/// PARITY: `hermes_cli.__version__` (upstream `hermes_cli/__init__.py` line 17),
/// the single string `scripts/release.py` regex-bumps at release time.
pub const VERSION: &str = "0.21.3";

/// PARITY: `hermes_cli.__release_date__` (upstream line 18), the calendar
/// version `scripts/release.py` rewrites alongside the version.
pub const RELEASE_DATE: &str = "2026.9.14";

/// Resolve the baked-in build SHA through the crate that owns it.
///
/// Convenience re-export so `hermes dump`/banner equivalents have one entry
/// point, matching how upstream imports the two names from the package root.
pub fn build_sha() -> Option<String> {
    build_info::get_build_sha(build_info::DEFAULT_SHORT)
}
