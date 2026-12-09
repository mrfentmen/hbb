//! CLI-layer parity surfaces from `hermes_cli/`.
//!
//! Leaf modules only: everything here is dependency-free at the Hermes level
//! so this crate can sit below the agent, gateway, and tool layers that import
//! it upstream.

pub mod backend_migration_marker;
pub mod build_info;
pub mod cli_backup_command;
pub mod cli_commands_worktree;
pub mod cli_reload_command;
pub mod cli_output;
pub mod cli_tui_wrap;
pub mod cli_undo_hint;
pub mod colors;
pub mod config_defaults_auxiliary;
pub mod config_defaults_voice;
pub mod config_issues;
pub mod config_secret_display;
pub mod config_key_notices;
pub mod config_turn_limit;
pub mod dashboard_auth;
pub mod default_soul;
pub mod fs_utils;
pub mod gateway_migrate_backends_timeouts;
pub mod gateway_replay_gap;
pub mod gateway_host_record;
pub mod git_revision;
pub mod input_sanitize;
pub mod lifecycle;
pub mod main_query_file;
pub mod model_setup;
pub mod models_process_fingerprint;
pub mod model_search;
pub mod npm_engine;
pub mod old_updater;
pub mod plugin_compat;
pub mod plugin_host_http_auth;
pub mod plugin_install_phase;
pub mod relay_plugin_cutover;
pub mod secret_prompt;
pub mod subcommand_specs;
pub mod sessions_owner;
pub mod shared_profile_warning;
pub mod setup_hidden_env;
pub mod sizefmt;
pub mod sqlite_util;
pub mod timefmt;
pub mod timeouts;
pub mod toolset_scope;
pub mod toolset_validation;
pub mod url_utils;
pub mod update_cmd_common;
pub mod web_server_session_token;
pub mod web_server_static_assets;
pub mod utf8;

pub use backend_migration_marker::{backend_retired_by_migration, MANIFEST_NAME};
pub use config_defaults_auxiliary::auxiliary_defaults;
pub use config_issues::{push_issue, ConfigIssue};
pub use config_turn_limit::{turn_limit_label, TURN_LIMIT_UNLIMITED};
pub use main_query_file::{
    query_file_error_message, read_query_file, QueryFileError, QUERY_FILE_EXIT_CODE,
};
pub use plugin_install_phase::InstallPhase;
pub use relay_plugin_cutover::{
    configured_legacy_relay_env_vars, legacy_relay_plugin_keys, LEGACY_RELAY_EXPORT_ENV_VARS,
    LEGACY_RELAY_PLUGIN_KEYS, RELAY_PLUGINS_CONFIG_ENV,
};
pub use toolset_scope::toolset_allowed_for_platform;
pub use sizefmt::{format_bytes, BytesInput};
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
