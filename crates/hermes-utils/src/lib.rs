//! `hermes-utils` — 1:1 Rust port of `utils.py` (Nous Research Hermes Agent,
//! pinned @ 5d59366).
//!
//! Upstream contract: "Shared utility functions for hermes-agent." This crate
//! sits at the workspace floor alongside `hermes-constants` (no workspace
//! dependencies) and is consumed by `hermes-tools`, `hermes-cli`, and
//! `hermes-agent`.
//!
//! Port status: atomic/JSON/YAML/proxy/truthy/urls carried from 5d59366;
//! `utils.files` and `utils.git` re-certified @ a6d60ed on 2026-12-05. The
//! remaining `utils/*` rows (env, text, path_safety, spill_safety,
//! url_safety) are tracked in `CONVERSION-LEDGER.md`. PARITY notes in each module
//! (PORT SEAMS). Key documented divergences (PLAN.md §5):
//! - YAML emission uses this crate's IndentDuzzer-shaped renderer, not
//!   PyYAML/ruamel; value schema, 2-space sequences (#31999) and
//!   atomicity match, byte-formatting differs.
//! - `atomic_roundtrip_yaml_update` preserves comments for scalar leaf
//!   updates (complex values fall back to a full rewrite);
//!   `atomic_roundtrip_yaml_save` merges line-wise and keeps comments.
//! - `env_bool` honors `default` on a missing variable (upstream's default
//!   is unreachable there — no in-tree caller relied on it).
//! - `atomic_write_text`'s `encoding`/`tmp_prefix` knobs and
//!   `_dump_json`'s lone-surrogate retry are unported (UTF-8-only Rust
//!   strings; no callers).
//! - The oracle's caplog sink maps to the `log` facade.

pub mod atomic;
pub mod files;
pub mod git;
pub mod json;
pub mod path_safety;
pub mod proxy;
pub mod text;
pub mod truthy;
pub mod url_safety;
pub mod urls;
pub mod yaml;

pub use atomic::{
    atomic_json_write, atomic_replace, atomic_write_bytes, atomic_write_text,
    default_new_file_mode, file_signature, force_windows_contended_for_test, fsync_directory,
    preserve_file_mode, preserve_file_owner, reset_owner_seams_for_test,
    reset_replace_hook_for_test, reset_replace_retry_delays_for_test, restore_file_mode,
    restore_file_owner, rewrite_in_place, set_owner_seams_for_test, set_replace_hook_for_test,
    set_replace_retry_delays_for_test, warn_if_credential_file_broadly_readable,
    REPLACE_RETRY_ATTEMPTS,
};
pub use files::{
    content_digest, file_cache_version, load_yaml_file_readonly, mkstemp_beside, mtime_is_racy,
    publish_new_file, racy_content_digest, rmtree_readonly, unlink_files_older_than, FileVersion,
    RACY_MTIME_WINDOW_NS,
};
pub use git::{run_git, GitError, GitOutput, DEFAULT_GIT};
pub use json::{read_json_or_empty, safe_json_loads, safe_json_loads_typed};
pub use path_safety::{has_traversal_component, has_unsafe_path_chars, validate_within_dir};
pub use proxy::{
    normalize_proxy_env_vars, normalize_proxy_url, sanitize_no_proxy_entries, NO_PROXY_ENV_KEYS,
    PROXY_ENV_KEYS,
};
pub use text::{
    sanitize_display_text, strip_ansi, strip_tool_metadata_text, strip_unicode_tags,
    strip_unicode_tags_deep,
};
pub use truthy::{
    env_bool, env_float, env_int, env_var_enabled, is_truthy, is_truthy_value, TruthyValue,
    TRUTHY_STRINGS,
};
pub use url_safety::{
    is_always_blocked_ip, is_always_blocked_url, is_always_blocked_url_with, is_blocked_ip,
    is_safe_url, is_safe_url_with, normalize_url_for_request, policy_from_inputs,
    redirect_target_from_response, resolved_http_connect_ips, DnsResolver, SsrfConnectionBlocked,
    StdResolver, UrlPolicy, DEFAULT_USER_AGENT, MAX_SSRF_CONNECT_IPS,
};
pub use urls::{
    base_url_host_matches, base_url_hostname, base_url_origin, model_forces_max_completion_tokens,
};
pub use yaml::{
    atomic_roundtrip_yaml_save, atomic_roundtrip_yaml_update, atomic_yaml_write, fast_safe_load,
    render_yaml, roundtrip_update_text,
};
