//! Report-only import lint for the core/module boundary, in both directions.
//!
//! PARITY: `scripts/boundary_lint.py` @ `a6d60ed` (196 LOC).
//! Observable behavior: `module_dirs` finds every bundled module directory
//! under `plugins/` (`plugin.yaml` anywhere below, or `*/dashboard/manifest.json`
//! one level deep); `module_to_core` lists every module import of a core
//! internal (`<module-rel>:<line> <target>`, public API excluded, imports of
//! another module excluded); `core_to_module` lists every core import that
//! names a specific module; `tally` counts by importing file (line dropped);
//! `regressions` fails only on a count that rose above the baseline.
//!
//! DOCUMENTED DIVERGENCES:
//! - No `ast` crate: imports are found by a line-oriented scan (comments and
//!   string contents stripped, backslash and bracket continuations joined).
//!   Plain `import`/`from` statements — the only shape the parity tests
//!   consume — parse exactly; `importlib.import_module("...")` string forms
//!   are also recognized. Exotic one-liners fall back to best-effort
//!   splitting.
//! - No `pyproject.toml`/`MOVES` file I/O: the `MOVES` table and the published
//!   plugin API (`hermes_cli/data/plugin_api.json`) are embedded from the
//!   pinned upstream tree, and `tree_moves` is the pure longest-prefix map
//!   over them. A checkout whose `moves.py` changed needs a re-port.
//! - No `project_root_str` dependency: Hermes-owned top levels are the
//!   embedded `HERMES_TOPS` allowlist (derived from the pinned `pyproject`
//!   includes, `MOVES`, `plugin_api.json`, and the committed baseline), and
//!   existence checks (`_core_module_exists`, `_in_module`) run against the
//!   scanned `root`, not the linter's own checkout. `TYPE_CHECKING` imports
//!   are skipped by indent tracking rather than AST scope analysis.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Scan directions, in upstream print order.
pub const DIRECTIONS: [&str; 2] = ["module_to_core", "core_to_module"];

/// Hint printed when `--check` fails, verbatim from upstream.
pub const FIX_HINT: &str = "Import the published plugin API (hermes_cli/data/plugin_api.json) or reach the module through discovery; if the import is intended, run `python scripts/boundary_lint.py --update` and say why in the PR.";

const SKIP_PARTS: &[&str] = &[
    "tests",
    "__pycache__",
    "node_modules",
    "dist",
    ".venv",
    "venv",
];
const SKIP_DIRS: &[&str] = &[
    "tests", "test", "node_modules", ".git", "__pycache__", ".venv", "venv", "site-packages",
];

/// Old module name -> current module name, from `hermes_agent/compat/moves.py` @ `a6d60ed`.
const MOVES: &[(&str, &str)] = &[
    ("tools.ansi_strip", "utils.text"),
    ("tools.approval", "approval.gate"),
    ("tools.approval_context", "approval.context"),
    ("tools.approval_notify_lease", "approval.notify_lease"),
    ("tools.approval_wrappers", "approval.detection.wrappers"),
    ("tools.approval_yolo", "approval.yolo"),
    ("tools.bot_delivery_status", "bots.delivery_status"),
    ("tools.bot_desktop", "bots.desktop"),
    ("tools.bot_desktop.browser", "browser.desktop_profile"),
    ("tools.bot_failure_reasons", "bots.failure_reasons"),
    ("tools.bot_live_delivery", "bots.live_delivery"),
    ("tools.bot_mode_dm", "bots.dm_delivery"),
    ("tools.bot_mode_dm_chain", "bots.dm_chain"),
    ("tools.bot_mode_dm_coordination", "bots.dm_coordination"),
    ("tools.bot_mode_dm_outcome", "bots.dm_outcome"),
    ("tools.bot_mode_probe", "bots.roster_probe"),
    ("tools.bot_relay", "bots.relay"),
    ("tools.browser_session", "browser.session"),
    ("tools.browser_session_cloud", "browser.session_cloud"),
    ("tools.browser_supervisor", "browser.supervisor"),
    ("tools.browser_supervisor_capture", "browser.supervisor_capture"),
    ("tools.checkpoint_manager", "agent.checkpoints.manager"),
    ("tools.environments", "terminal_backends"),
    ("tools.environments.base", "terminal_backends.environment"),
    ("tools.clarify_gateway", "approval.clarify_gateway"),
    ("tools.credential_files", "terminal_backends.credential_files"),
    ("tools.daemon_pool", "agent.daemon_pool"),
    ("tools.env_passthrough", "terminal_backends.env_passthrough"),
    ("tools.file_tools_paths", "terminal_backends.workspace_paths"),
    ("tools.human_input_hooks", "approval.human_input_hooks"),
    ("tools.interpreter_shutdown", "agent.interpreter_shutdown"),
    ("tools.mcp_elicitation_form", "tools.mcp.elicitation_form"),
    ("tools.mcp_oauth", "tools.mcp.oauth"),
    ("tools.mcp_tool_agent", "agent.tool_snapshot"),
    ("tools.mcp_tool_discovery", "tools.mcp.discovery"),
    ("tools.path_security", "utils.path_safety"),
    ("tools.plugin_guard", "hermes_cli.plugins_install_scan"),
    ("tools.process_registry", "terminal_backends.process_registry"),
    ("tools.process_registry_awaiting", "agent.completion_notices.awaiting"),
    ("tools.pty_query_responder", "terminal_backends.pty_query_responder"),
    ("tools.self_repo_guard", "approval.detection.self_repo_guard"),
    ("tools.slash_confirm", "approval.slash_confirm"),
    ("tools.terminal_scope", "terminal_backends.terminal_scope"),
    ("tools.terminal_tool_backends", "terminal_backends.backends"),
    ("tools.terminal_tool_lifecycle", "terminal_backends.lifecycle"),
    ("tools.terminal_tool_macos_open", "terminal_backends.macos_open"),
    ("tools.terminal_tool_sudo", "terminal_backends.sudo"),
    ("tools.tts_streaming", "speech.synthesis.streaming"),
    ("tools.url_safety", "utils.url_safety"),
    ("tools.write_approval", "approval.write_approval"),
    ("tools.interrupt", "tools.context"),
    ("tools.hosted_tool_policy", "tools.context"),
    ("tools.thread_context", "tools.context"),
    ("tools.tool_result_storage", "tools.results"),
    ("tools.tool_output_limits", "tools.results"),
    ("toolsets", "tools.toolsets"),
    ("tools.tool_search", "tools.deferral"),
    ("tools.tool_search_validation", "tools.deferral"),
    ("tools.approval_detection", "approval.detection.patterns"),
    ("tools.approval_floors", "approval.floors"),
    ("tools.approval_prompt", "approval.prompt"),
    ("tools.approval_smart", "approval.smart"),
    ("tools.async_delegation", "agent.subagents.background"),
    ("tools.browser_session_cdp", "browser.session_cdp"),
    ("tools.browser_session_lifecycle", "browser.session_lifecycle"),
    ("tools.delegate_tool", "agent.subagents.spawn"),
    ("tools.delegate_tool_config", "agent.subagents.config"),
    ("tools.delegate_tool_registry", "agent.subagents.registry"),
    ("tools.delegation_live_log", "agent.subagents.live_log"),
    ("tools.environments.base_output", "terminal_backends.environment_output"),
    ("tools.hook_output_spill", "agent.hook_output_spill"),
    ("tools.mcp_oauth_manager", "tools.mcp.oauth_manager"),
    ("tools.mcp_tool", "tools.mcp.client"),
    ("tools.mcp_tool_common", "tools.mcp.common"),
    ("tools.mcp_tool_config", "tools.mcp.config"),
    ("tools.mcp_tool_handlers", "tools.mcp.handlers"),
    ("tools.mcp_tool_schema", "tools.mcp.schema"),
    ("tools.mcp_tool_scope", "tools.mcp.scope"),
    ("tools.send_message_targets", "gateway.outbound.targets"),
    ("tools.send_message_tool", "gateway.outbound.send"),
    ("tools.threat_patterns", "approval.threat_patterns"),
    ("tools.transcription_cloud", "speech.transcription.cloud"),
    ("tools.transcription_tools", "speech.transcription.transcriber"),
    ("tools.tts_text_normalize", "speech.synthesis.text_normalize"),
    ("tools.tts_tool_providers", "speech.synthesis.providers"),
    ("tools.voice_live", "speech.voice.live"),
    ("tools.voice_mode", "speech.voice.mode"),
    ("tools.voice_mode_transcript", "speech.voice_mode_transcript"),
    ("agent.message_content", "session_rules.turns"),
    ("hermes_state_wal", "sqlite_support"),
];

/// Hermes-owned top-level import roots at the pin: `pyproject` includes plus
/// `MOVES` first segments plus every first segment in `plugin_api.json` and
/// the committed baseline. `plugins` is included (shared plumbing such as
/// `plugins.plugin_utils` and `plugins.image_gen._common` is core); `tests`,
/// `evals`, `setup`, `conftest`, and `hermes_plugins` are excluded.
const HERMES_TOPS: &[&str] = &[
    "agent",
    "approval",
    "bots",
    "browser",
    "cli",
    "cron",
    "gateway",
    "hermes_agent",
    "hermes_cli",
    "hermes_constants",
    "hermes_dir_acl",
    "hermes_platform",
    "hermes_state",
    "hermes_state_registry",
    "hermes_state_wal",
    "hermes_time",
    "hermes_yaml",
    "persistence",
    "persistence_assembly",
    "plugins",
    "pm",
    "process_identity",
    "providers",
    "session_rescue",
    "session_rules",
    "speech",
    "sqlite_support",
    "storage_errors",
    "storage_limits",
    "storage_user_copy",
    "terminal_backends",
    "tools",
    "toolsets",
    "tui_gateway",
    "utils",
];

/// Published plugin API entries from `hermes_cli/data/plugin_api.json` @ `a6d60ed`.
/// `module` allows the module and its non-underscore names; `module:Name`
/// allows one name.
const PUBLIC_API: &[&str] = &[
    "agent.account_usage",
    "agent.acp_client",
    "agent.browser_page_backend:BrowserPageBackend",
    "agent.browser_provider",
    "agent.context_engine",
    "agent.credential_pool",
    "agent.credential_pool_plugin:external_process_pool_key",
    "agent.delegation_backends",
    "agent.delegation_provider",
    "hermes_cli.auth_model_picker:prompt_model_selection",
    "hermes_cli.auth:resolve_external_process_provider_credentials",
    "hermes_cli.model_setup",
    "agent.image_gen_provider",
    "agent.memory_manager",
    "agent.memory_provider",
    "agent.secret_scope",
    "agent.secret_sources.base",
    "agent.subagent_lifecycle",
    "agent.terminal_env_provider",
    "agent.transports",
    "agent.transports.chat_completions",
    "agent.vault_backends.base:LoginBackend",
    "agent.vault_store:VaultItemMeta",
    "agent.video_gen_provider",
    "agent.web_search_provider",
    "cli",
    "gateway.config",
    "gateway.platform_registry",
    "gateway.platforms._shared",
    "gateway.platforms.base",
    "gateway.platforms.event",
    "gateway.platforms.helpers",
    "gateway.status",
    "hermes_cli.auth_oauth_pkce_plugin",
    "hermes_cli.config",
    "hermes_cli.plugin_events",
    "hermes_cli.plugin_provider_requests",
    "hermes_constants",
    "hermes_platform",
    "hermes_state:AsyncSessionDB",
    "hermes_state:DEFAULT_DB_PATH",
    "hermes_state:DeletedWalGenerationError",
    "hermes_state:SessionCompressionInProgressError",
    "hermes_state:SessionDB",
    "hermes_state:SessionExportTooLargeError",
    "hermes_state:SessionResumeTooLargeError",
    "hermes_state:StateDbCorruptError",
    "hermes_state:StateDbReplacedError",
    "hermes_state:WriterMutexTimeout",
    "hermes_state:apply_database_pragmas",
    "hermes_state:apply_wal_with_fallback",
    "hermes_state:classify_persistence_error",
    "hermes_state:divert_session_transcript_jsonl",
    "hermes_state:format_session_db_unavailable",
    "hermes_state:get_hermes_home",
    "hermes_state:get_last_init_error",
    "hermes_state:holder_pid_checkable",
    "hermes_state:is_malformed_db_error",
    "hermes_state:is_sqlite_lock_error",
    "hermes_state:maintain_after_commit",
    "hermes_state:make_user_dir",
    "hermes_state:mkdir_under_hermes_home",
    "hermes_state:note_read_pool_exhausted",
    "hermes_state:preflight_db_writability",
    "hermes_state:read_only_db_uri",
    "hermes_state:resolved_max_export_messages",
    "hermes_state:resolved_max_resume_messages",
    "hermes_state:storage_corrupt_reason",
    "hermes_state:storage_state",
    "hermes_state:write_site",
    "hermes_state:writer_mutex_until",
    "hermes_state_registry:acquire",
    "hermes_state_registry:release",
    "hermes_state_registry:release_or_close",
    "hermes_time:deadline_clock",
    "plugins.plugin_storage",
    "plugins.plugin_utils",
    "pm",
    "providers",
    "providers.base",
    "tools.browser_supervisor",
    "tools.browser_supervisor_capture",
    "tools.computer_use.backend",
    "tools.registry",
    "persistence",
    "persistence.conversation.messages",
    "persistence.conversation.search",
    "persistence.conversation.sessions",
    "persistence.housekeeping.maintenance",
    "persistence.housekeeping.state_meta",
    "persistence_assembly",
    "sqlite_support:apply_wal_with_fallback",
    "sqlite_support:apply_database_pragmas",
    "sqlite_support:preflight_db_writability",
    "sqlite_support:read_only_db_uri",
    "storage_errors:classify_persistence_error",
    "storage_errors:is_sqlite_lock_error",
    "storage_errors:is_malformed_db_error",
    "session_rescue:divert_session_transcript_jsonl",
    "storage_user_copy:format_session_db_unavailable",
    "storage_user_copy:get_last_init_error",
    "storage_limits:resolved_max_export_messages",
    "storage_limits:resolved_max_resume_messages",
    "process_identity:holder_pid_checkable",
    "hermes_dir_acl:make_user_dir",
    "agent.context_references",
    "agent.plugin_llm",
    "agent.transcription_provider",
    "agent.tts_provider",
    "cron.execution_identity",
    "hermes_cli.dashboard_auth",
    "hermes_cli.platform_actions",
    "hermes_cli.plugins:PluginContext",
    "hermes_cli.plugins_ledger:PluginRegistration",
    "hermes_cli.plugins_state:PluginState",
    "agent.runtime_cwd:resolve_agent_cwd",
    "agent.usage_pricing:CostResult",
    "hermes_cli.auth_constants:AuthError",
    "tools.environments.base:BaseEnvironment",
    "tools.environments:BaseEnvironment",
    "utils:atomic_json_write",
    "utils:read_json_or_empty",
    "gateway.platforms.access_policy_mixin:OwnAccessPolicyMixin",
    "tools.approval:resolve_gateway_approval",
    "tools.approval:resolve_gateway_approval_card",
    "gateway.approval_actor:approval_refusal",
    "gateway.approval_actor:approval_is_list_only",
    "gateway.approval_actor:refusal_text",
    "gateway.approval_actor:slash_confirm_refusal",
    "gateway.approval_actor:clarify_refusal",
    "gateway.approval_actor:picker_refusal",
    "gateway.approval_actor:update_prompt_refusal",
    "tools.clarify_gateway:get_pending",
    "tools.clarify_gateway:resolve_gateway_clarify",
    "tools.clarify_gateway:mark_awaiting_text",
    "tools.clarify_gateway:SKIPPED",
    "tools.url_safety:is_safe_url",
    "tools.url_safety:create_ssrf_safe_async_client",
    "tools.url_safety:create_ssrf_safe_client",
    "gateway.platforms._http_client_limits:platform_httpx_limits",
    "hermes_cli.gateway_setup_wizard:print_setup_header",
    "hermes_cli.gateway_setup_wizard:confirm_reconfigure",
    "hermes_cli.gateway_setup_wizard:offer_home_channel",
    "hermes_cli.gateway_setup_wizard:save_env_values",
    "hermes_cli.gateway_setup_wizard:prompt_csv",
    "hermes_cli.setup:prompt",
    "hermes_cli.setup:prompt_choice",
    "hermes_cli.setup:prompt_yes_no",
    "hermes_cli.cli_output",
    "gateway.response_filters:is_autonomous_silence_response",
    "gateway.response_filters:is_intentional_silence_response",
    "gateway.response_filters:strip_trailing_silence_marker",
    "gateway.platforms.session_model:SessionModelPickerProvider",
    "gateway.platforms.session_model:SessionModelSettings",
    "tools.skills_tool:find_all_skills",
    "tools.skills_tool:sort_skills",
    "tools.skills_tool:skill_search_dirs",
    "tools.skills_tool:locate_skill",
    "tools.skills_tool:skill_lookup_path_error",
    "tools.skills_sync:dir_hash",
    "tools.skill_usage:read_skill_name",
    "gateway.session_context:get_session_env",
    "agent.redact:redact_sensitive_text",
    "hermes_cli.plugin_session:session_client",
    "hermes_cli.plugin_session:turn_client",
    "hermes_cli.plugin_session:turn_origin",
    "hermes_cli.plugin_session:session_viewers",
    "hermes_cli.plugin_session:session_source",
    "hermes_cli.plugin_session:in_delegated_child",
    "hermes_cli.plugin_session:fork_origin",
    "agent.file_safety:get_read_block_error",
    "agent.file_safety:raise_if_read_blocked",
    "agent.file_safety:is_write_denied",
    "agent.file_safety:get_write_denied_error",
    "hermes_yaml:safe_load",
    "hermes_yaml:safe_dump",
    "hermes_cli.urllib_security:open_credentialed_url",
    "agent.retry_utils:parse_retry_after_seconds",
    "agent.aux_accounting:main_endpoint_pricing_key",
    "hermes_cli.version_info:hermes_user_agent",
    "hermes_cli.auth_xai:resolve_xai_http_credentials",
    "hermes_cli.auth_xai:has_xai_credentials",
    "hermes_cli.chat_launch:hermes_command",
    "hermes_cli.chat_launch:print_exit_summary",
    "hermes_cli.gateway_chat:shell_client_env",
    "hermes_cli.session_worktree:create",
    "hermes_cli.session_worktree:restore",
    "hermes_cli.session_worktree:finish",
    "hermes_cli.profiles_run_elsewhere:mark_profile_run_elsewhere",
    "hermes_cli.profiles_run_elsewhere:clear_profile_run_elsewhere",
    "hermes_cli.profiles_run_elsewhere:run_elsewhere",
    "cron.plugin_api",
    "agent.bounded_response:read_streaming_error_body",
    "agent.gemini_model_family",
    "agent.gemini_urls",
    "agent.output_budget_timeout",
    "agent.process_bootstrap:build_keepalive_http_client",
    "agent.reasoning_effort:bare_gemini_model_id",
    "agent.reasoning_effort:clamp_effort",
    "agent.reasoning_effort:gemini_thinking_config",
    "agent.reasoning_effort:gemini_top_thinking_level",
    "agent.ssl_verify:resolve_httpx_verify",
    "hermes_cli.auth:default_httpx_verify",
    "hermes_cli.auth:get_provider_auth_state",
    "hermes_cli.auth:nous_portal_base_url",
    "hermes_cli.auth:resolve_nous_access_token",
    "hermes_cli.config_providers:get_custom_provider_tls_settings",
    "tools.schema_sanitizer:normalize_type_array",
    "hermes_cli.config_effective:load_root_config",
    "hermes_cli.config_effective:RootConfigUnavailable",
];

/// Per-direction violation sites: `<rel>:<line> <target>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub module_to_core: Vec<String>,
    pub core_to_module: Vec<String>,
}

/// Per-direction `{key: count}` tallies, keyed by importing file (line dropped).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub module_to_core: BTreeMap<String, usize>,
    pub core_to_module: BTreeMap<String, usize>,
}

fn moves_map() -> HashMap<&'static str, &'static str> {
    MOVES.iter().copied().collect()
}

fn inverse_map() -> HashMap<String, String> {
    let mut ordered: Vec<(&str, &str)> = MOVES.to_vec();
    ordered.sort_by_key(|(old, _)| old.starts_with("hermes_agent."));
    let mut inverse: HashMap<String, String> = HashMap::new();
    for (old, new) in ordered {
        inverse.entry(new.to_string()).or_insert_with(|| old.to_string());
    }
    inverse
}

/// Longest dotted-prefix match, mirroring `compat.finder.current_name`.
pub fn current_name(name: &str, moves: &HashMap<&str, &str>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = moves.get(old.as_str()) {
            return Some(format!("{new}{}", &name[old.len()..]));
        }
    }
    None
}

/// Current spelling of a dotted module name.
pub fn current_module(name: &str) -> String {
    let moves = moves_map();
    current_name(name, &moves).unwrap_or_else(|| name.to_string())
}

/// Original spelling of a dotted module name (up to 8 inverse steps).
pub fn original_module(name: &str) -> String {
    let inverse = inverse_map();
    let mut out = name.to_string();
    for _ in 0..8 {
        let next = {
            let parts: Vec<&str> = out.split('.').collect();
            let mut hit: Option<String> = None;
            for size in (1..=parts.len()).rev() {
                let cur = parts[..size].join(".");
                if let Some(old) = inverse.get(&cur) {
                    hit = Some(format!("{old}{}", &out[cur.len()..]));
                    break;
                }
            }
            hit.unwrap_or_else(|| out.clone())
        };
        if next == out {
            break;
        }
        out = next;
    }
    out
}

fn map_directory(path: &str, table_is_moves: bool) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) || parts.iter().any(|p| p.contains('.')) {
        return path.to_string();
    }
    let dotted = parts.join(".");
    let mapped = if table_is_moves {
        let moves = moves_map();
        current_name(&dotted, &moves)
    } else {
        let inverse = inverse_map();
        let mut out = dotted.clone();
        for _ in 0..8 {
            let parts2: Vec<&str> = out.split('.').collect();
            let mut hit: Option<String> = None;
            for size in (1..=parts2.len()).rev() {
                let cur = parts2[..size].join(".");
                if let Some(old) = inverse.get(&cur) {
                    hit = Some(format!("{old}{}", &out[cur.len()..]));
                    break;
                }
            }
            let next = hit.unwrap_or_else(|| out.clone());
            if next == out {
                break;
            }
            out = next;
        }
        if out == dotted {
            None
        } else {
            Some(out)
        }
    };
    match mapped {
        None => path.to_string(),
        Some(m) => m.replace('.', "/"),
    }
}

fn map_path(path: &str, table_is_moves: bool) -> String {
    if path.ends_with('/') {
        let inner = &path[..path.len() - 1];
        return format!("{}/", map_directory(inner, table_is_moves));
    }
    match path.rfind('/') {
        None => {
            if path == "__init__.py" {
                return path.to_string();
            }
            if let Some(stem) = path.strip_suffix(".py") {
                if stem.contains('.') {
                    return path.to_string();
                }
                return format!("{}.py", map_directory(stem, table_is_moves));
            }
            if path.contains('.') {
                return path.to_string();
            }
            map_directory(path, table_is_moves)
        }
        Some(idx) => {
            let (head, last) = (&path[..idx], &path[idx + 1..]);
            if last == "__init__.py" {
                if head.is_empty() {
                    return path.to_string();
                }
                return format!("{}/__init__.py", map_directory(head, table_is_moves));
            }
            if let Some(stem) = last.strip_suffix(".py") {
                if head.is_empty() {
                    if stem.contains('.') {
                        return path.to_string();
                    }
                    return format!("{stem}.py");
                }
                return format!("{}/{}.py", map_directory(&format!("{head}/{stem}"), table_is_moves));
            }
            if last.contains('.') {
                if head.is_empty() {
                    return path.to_string();
                }
                return format!("{}/{}", map_directory(head, table_is_moves), last);
            }
            map_directory(path, table_is_moves)
        }
    }
}

/// Path spelling before any move (for baseline keys).
pub fn original_path(path: &str) -> String {
    map_path(path, false)
}

/// Path spelling in the current tree (for finding files).
pub fn current_path(path: &str) -> String {
    map_path(path, true)
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_alphabetic() => (),
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn dotted_ok(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(|p| !p.is_empty() && is_identifier(p))
}

fn rel_posix(path: &Path, root: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
}

fn read_text_lossy(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| {
        let s = String::from_utf8_lossy(&b).into_owned();
        s.strip_prefix('\u{FEFF}').unwrap_or(&s).to_string()
    })
}

fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.starts_with("test_") || name.ends_with("_test.py") || name == "conftest.py"
}

fn has_skip_part(rel: &str, skip_file: bool) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let parents = if skip_file && !parts.is_empty() {
        &parts[..parts.len() - 1]
    } else {
        &parts[..]
    };
    parents.iter().any(|p| SKIP_PARTS.contains(p))
}

fn has_skip_dir(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() < 2 {
        return false;
    }
    parts[..parts.len() - 1].iter().any(|p| SKIP_DIRS.contains(p))
}

fn hidden_part(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() < 2 {
        return false;
    }
    parts[..parts.len() - 1].iter().any(|p| p.starts_with('.'))
}

fn is_neither(rel: &str) -> bool {
    rel.starts_with("tests/")
        || rel == "tests"
        || rel.starts_with("scripts/")
        || rel == "scripts"
        || rel.starts_with("docs/")
        || rel == "docs"
        || rel.starts_with("skills/")
        || rel == "skills"
        || rel.starts_with("evals/")
        || rel == "evals"
}

fn collect_py_files(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, String)>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        } else if p.is_file() && p.extension().map(|e| e == "py").unwrap_or(false) {
            files.push(p);
        }
    }
    dirs.sort();
    files.sort();
    for f in files {
        if let Some(rel) = rel_posix(&f, root) {
            if has_skip_part(&rel, true) || has_skip_dir(&rel) || hidden_part(&rel) {
                continue;
            }
            if is_test_file(&rel) {
                continue;
            }
            out.push((f, rel));
        }
    }
    for d in dirs {
        if let Some(rel) = rel_posix(&d, root) {
            let probe = format!("{rel}/x.py");
            if has_skip_part(&probe, true) {
                continue;
            }
        }
        collect_py_files(&d, root, out);
    }
}

/// Every bundled module directory under `plugins/`.
pub fn module_dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let plugins = root.join(current_path("plugins"));
    if !plugins.is_dir() {
        return Err(format!(
            "{} does not exist: a scan root that moved would be skipped in silence",
            plugins.display()
        ));
    }
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    // `plugin.yaml` anywhere below `plugins/`, minus skipped parts.
    let mut yaml_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    {
        let mut stack = vec![plugins.clone()];
        while let Some(dir) = stack.pop() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let mut subs: Vec<PathBuf> = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    subs.push(p);
                } else if p.is_file() && p.file_name().map(|n| n == "plugin.yaml").unwrap_or(false) {
                    if let Some(rel) = rel_posix(&p, root) {
                        let parts: Vec<&str> = rel.split('/').collect();
                        let parent_parts = &parts[..parts.len() - 1];
                        if parent_parts.iter().any(|q| SKIP_PARTS.contains(q)) {
                            continue;
                        }
                        if let Some(parent) = p.parent() {
                            yaml_dirs.insert(parent.to_path_buf());
                        }
                    }
                }
            }
            subs.sort();
            subs.reverse();
            for s in subs {
                stack.push(s);
            }
        }
    }
    dirs.extend(yaml_dirs);
    // `*/dashboard/manifest.json`: one level deep only.
    if let Ok(top) = std::fs::read_dir(&plugins) {
        let mut tops: Vec<PathBuf> = top.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        tops.sort();
        for t in tops {
            if t.join("dashboard").join("manifest.json").is_file() {
                dirs.insert(t);
            }
        }
    }
    Ok(dirs.into_iter().collect())
}

fn dotted_of(rel: &str) -> String {
    rel.strip_suffix(".py").unwrap_or(rel).replace('/', ".")
}

fn local_modules(files: &[(PathBuf, String)]) -> HashSet<String> {
    let mut names = HashSet::new();
    for (_, rel) in files {
        if !rel.ends_with(".py") {
            continue;
        }
        let stem = rel.strip_suffix(".py").unwrap_or(rel);
        let parts: Vec<&str> = stem.split('/').collect();
        let parts: Vec<&str> = if parts.last() == Some(&"__init__") {
            parts[..parts.len() - 1].to_vec()
        } else {
            parts
        };
        for start in 0..parts.len() {
            for end in (start + 1)..=parts.len() {
                names.insert(parts[start..end].join("."));
            }
        }
    }
    names
}

fn plugin_prefix(plugin_dir: &Path, root: &Path) -> String {
    rel_posix(plugin_dir, root)
        .map(|r| dotted_of(&r))
        .unwrap_or_default()
}

/// Whether `target` is a file or package inside one of `modules`.
fn in_module(target: &str, root: &Path, modules: &[PathBuf]) -> bool {
    let original = original_module(target);
    let parts: Vec<&str> = original.split('.').collect();
    if parts.first() != Some(&"plugins") {
        return false;
    }
    for end in (2..=parts.len()).rev() {
        let joined = parts[..end].join("/");
        let cur = current_path(&joined);
        let base = root.join(&cur);
        let candidates = [base.clone(), base.with_extension("py")];
        for candidate in candidates {
            if candidate.exists() {
                for m in modules {
                    if candidate.starts_with(m) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn module_exists_under_root(module: &str, root: &Path) -> bool {
    let cur = current_module(module);
    let base = root.join(cur.replace('.', "/"));
    base.with_extension("py").is_file() || base.is_dir()
}

fn is_own_module_path(module: &str, local: &HashSet<String>, root: &Path) -> bool {
    let parts: Vec<&str> = module.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    let tail_hit = (1..parts.len()).any(|i| local.contains(&parts[i..].join(".")));
    tail_hit && !module_exists_under_root(module, root)
}

/// True when `module` (+ `name`) is a Hermes core import, not the plugin's own.
fn is_hermes_import(
    module: &str,
    name: &str,
    local: &HashSet<String>,
    prefix: &str,
    root: &Path,
) -> bool {
    let top = module.split('.').next().unwrap_or("");
    if !HERMES_TOPS.contains(&top) {
        // Relative-form absolute path with no top (should not happen here).
        return false;
    }
    if local.contains(module) {
        return false;
    }
    let target = if name.is_empty() {
        module.to_string()
    } else {
        format!("{module}.{name}")
    };
    // Same-plugin imports by full path are local, not core.
    if !prefix.is_empty() && (target == prefix || target.starts_with(&format!("{prefix}."))) {
        return false;
    }
    if !prefix.is_empty() && (module == prefix || module.starts_with(&format!("{prefix}."))) {
        return false;
    }
    let own = is_own_module_path(module, local, root)
        || (!name.is_empty() && is_own_module_path(&target, local, root));
    if own {
        return false;
    }
    true
}

/// True when `from module import name` is on the published plugin API.
pub fn is_public_import(module: &str, name: &str) -> bool {
    let api: HashSet<&str> = PUBLIC_API.iter().copied().collect();
    let target = if name.is_empty() {
        module.to_string()
    } else {
        format!("{module}.{name}")
    };
    for cand in [original_module(&target), current_module(&target)] {
        if api.contains(cand.as_str()) {
            return true;
        }
    }
    for m in [original_module(module), current_module(module)] {
        if api.contains(format!("{m}:{name}").as_str()) {
            return true;
        }
        if api.contains(m.as_str()) && !name.starts_with('_') && !name.is_empty() {
            return true;
        }
        if name.is_empty() && api.contains(m.as_str()) {
            return true;
        }
    }
    // Bare top-level public entries (e.g. `cli`, `pm`) cover the module itself.
    if name.is_empty() && api.contains(module) {
        return true;
    }
    false
}

#[derive(Debug, Clone)]
struct RawImport {
    module: String,
    name: String,
    level: usize,
}

fn strip_comment_code(line: &str, in_tri_single: &mut bool, in_tri_double: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut esc = false;
    while i < chars.len() {
        let c = chars[i];
        if *in_tri_single {
            if c == '\'' && chars.get(i + 1) == Some(&'\'') && chars.get(i + 2) == Some(&'\'') {
                *in_tri_single = false;
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        if *in_tri_double {
            if c == '"' && chars.get(i + 1) == Some(&'"') && chars.get(i + 2) == Some(&'"') {
                *in_tri_double = false;
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        if esc {
            esc = false;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '\\' && (in_single || in_double) {
            esc = true;
            out.push(c);
            i += 1;
            continue;
        }
        if in_single {
            out.push(c);
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            out.push(c);
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' && chars.get(i + 1) == Some(&'\'') && chars.get(i + 2) == Some(&'\'') {
            *in_tri_single = true;
            i += 3;
            continue;
        }
        if c == '"' && chars.get(i + 1) == Some(&'"') && chars.get(i + 2) == Some(&'"') {
            *in_tri_double = true;
            i += 3;
            continue;
        }
        if c == '\'' {
            in_single = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn type_checking_skipped(source: &str) -> HashSet<usize> {
    let mut skipped = HashSet::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let lineno = idx + 1;
        let indent = raw.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        while let Some((_, base)) = stack.last() {
            if indent <= *base && !raw.trim().is_empty() {
                stack.pop();
            } else {
                break;
            }
        }
        if !stack.is_empty() && !raw.trim().is_empty() {
            skipped.insert(lineno);
            continue;
        }
        let t = raw.trim();
        if (t.starts_with("if ") || t.starts_with("if\t")) && t.contains("TYPE_CHECKING") && t.ends_with(':') {
            stack.push((lineno, indent));
        }
    }
    skipped
}

fn logical_statements(source: &str) -> Vec<(usize, String)> {
    let no_bom = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut in_tri_single = false;
    let mut in_tri_double = false;
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut start: usize = 0;
    let mut depth: usize = 0;
    for (idx, raw) in no_bom.lines().enumerate() {
        let lineno = idx + 1;
        let code = strip_comment_code(raw, &mut in_tri_single, &mut in_tri_double);
        if in_tri_single || in_tri_double {
            if buf.is_empty() {
                start = lineno;
            }
            buf.push_str(&code);
            buf.push('\n');
            continue;
        }
        let trimmed_end = code.trim_end();
        let continues_backslash = trimmed_end.ends_with('\\') && !trimmed_end.ends_with("\\\\");
        let mut delta: i32 = 0;
        {
            let mut in_s = false;
            let mut in_d = false;
            let mut esc = false;
            for ch in code.chars() {
                if esc {
                    esc = false;
                    continue;
                }
                if ch == '\\' && (in_s || in_d) {
                    esc = true;
                    continue;
                }
                if in_s {
                    if ch == '\'' {
                        in_s = false;
                    }
                    continue;
                }
                if in_d {
                    if ch == '"' {
                        in_d = false;
                    }
                    continue;
                }
                if ch == '\'' {
                    in_s = true;
                } else if ch == '"' {
                    in_d = true;
                } else if ch == '(' || ch == '[' || ch == '{' {
                    delta += 1;
                } else if ch == ')' || ch == ']' || ch == '}' {
                    delta -= 1;
                }
            }
        }
        if buf.is_empty() {
            if code.trim().is_empty() {
                continue;
            }
            start = lineno;
        }
        buf.push_str(&code);
        buf.push('\n');
        depth = depth.saturating_add_signed(delta);
        if continues_backslash {
            continue;
        }
        if depth > 0 {
            continue;
        }
        depth = 0;
        let stmt = buf.trim().to_string();
        buf.clear();
        if !stmt.is_empty() {
            out.push((start, stmt));
        }
    }
    if !buf.trim().is_empty() {
        out.push((start, buf.trim().to_string()));
    }
    out
}

fn find_import_kw(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 6 <= b.len() {
        if &b[i..i + 6] == b"import" {
            let before = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            let after = i + 6 == b.len() || !(b[i + 6].is_ascii_alphanumeric() || b[i + 6] == b'_');
            if before && after {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn split_names(rest: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in rest.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let name = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
            toks[..toks.len() - 2].join(" ")
        } else {
            toks[0].to_string()
        };
        let name = name.trim().trim_matches(|c| c == '(' || c == ')').trim().to_string();
        if !name.is_empty() {
            names.push(name);
        }
    }
    names
}

fn parse_import_rest(rest: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in split_names(rest) {
        if name == "*" || !dotted_ok(&name) {
            continue;
        }
        out.push((name, String::new()));
    }
    out
}

fn parse_from_simple(simple: &str) -> Option<(usize, String, Vec<String>)> {
    let rest = simple.strip_prefix("from")?;
    let rest = rest.strip_prefix(|c: char| c.is_whitespace())?;
    if rest.is_empty() {
        return None;
    }
    // `from` requires whitespace or `(` after the keyword; `fromX` is not one.
    let imp_idx = find_import_kw(rest)?;
    let module_part = rest[..imp_idx].trim();
    let mut names_part = rest[imp_idx + "import".len()..].trim().to_string();
    let dots = module_part.chars().take_while(|c| *c == '.').count();
    let module_str = module_part[dots..].trim().to_string();
    if !module_str.is_empty() && !dotted_ok(&module_str) {
        // `from tools.` (trailing dot) and similar are not real imports.
        return None;
    }
    // Strip one surrounding paren pair: `from m import (a, b)`.
    if names_part.starts_with('(') && names_part.ends_with(')') && names_part.len() >= 2 {
        names_part = names_part[1..names_part.len() - 1].trim().to_string();
    }
    let mut names = Vec::new();
    for part in names_part.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        if toks[0] == "*" {
            names.push("*".to_string());
            continue;
        }
        let name = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
            toks[..toks.len() - 2].join(" ")
        } else {
            toks[0].to_string()
        };
        let name = name.trim().to_string();
        if name.is_empty() || (!is_identifier(&name) && name != "*") {
            continue;
        }
        names.push(name);
    }
    if names.is_empty() {
        return None;
    }
    Some((dots, module_str, names))
}

fn extract_import_module_call(stmt: &str) -> Option<String> {
    for needle in ["import_module", "__import__"] {
        let mut search = 0;
        while let Some(pos) = stmt[search..].find(needle) {
            let abs_pos = search + pos;
            let after = &stmt[abs_pos + needle.len()..];
            let after = after.trim_start();
            if !after.starts_with('(') {
                search = abs_pos + needle.len();
                continue;
            }
            let inner = &after[1..];
            let inner = inner.trim_start();
            let quote = inner.chars().next()?;
            if quote != '"' && quote != '\'' {
                search = abs_pos + needle.len();
                continue;
            }
            let mut lit = String::new();
            let mut esc = false;
            let mut closed = false;
            for ch in inner[1..].chars() {
                if esc {
                    lit.push(ch);
                    esc = false;
                    continue;
                }
                if ch == '\\' {
                    esc = true;
                    lit.push(ch);
                    continue;
                }
                if ch == quote {
                    closed = true;
                    break;
                }
                lit.push(ch);
            }
            if closed && dotted_ok(&lit) {
                return Some(lit);
            }
            search = abs_pos + needle.len();
        }
    }
    None
}

fn imports_in_text(rel: &str, text: &str) -> Vec<(usize, RawImport)> {
    let skipped = type_checking_skipped(text);
    let mut out = Vec::new();
    for (lineno, stmt) in logical_statements(text) {
        if skipped.contains(&lineno) {
            continue;
        }
        // Statements after `;` parse separately, like the AST does.
        let mut chunks: Vec<String> = Vec::new();
        {
            let mut depth: usize = 0;
            let mut cur = String::new();
            let mut in_s = false;
            let mut in_d = false;
            let mut esc = false;
            for ch in stmt.chars() {
                if esc {
                    cur.push(ch);
                    esc = false;
                    continue;
                }
                if ch == '\\' && (in_s || in_d) {
                    esc = true;
                    cur.push(ch);
                    continue;
                }
                if in_s {
                    cur.push(ch);
                    if ch == '\'' {
                        in_s = false;
                    }
                    continue;
                }
                if in_d {
                    cur.push(ch);
                    if ch == '"' {
                        in_d = false;
                    }
                    continue;
                }
                if ch == '\'' {
                    in_s = true;
                    cur.push(ch);
                    continue;
                }
                if ch == '"' {
                    in_d = true;
                    cur.push(ch);
                    continue;
                }
                if ch == '(' || ch == '[' || ch == '{' {
                    depth += 1;
                } else if ch == ')' || ch == ']' || ch == '}' {
                    depth = depth.saturating_sub(1);
                }
                if ch == ';' && depth == 0 {
                    chunks.push(cur.trim().to_string());
                    cur.clear();
                    continue;
                }
                cur.push(ch);
            }
            if !cur.trim().is_empty() {
                chunks.push(cur.trim().to_string());
            }
        }
        for chunk in chunks {
            let t = chunk.trim();
            if t.starts_with("import ") || t == "import" {
                let rest = t["import".len()..].trim();
                for (m, n) in parse_import_rest(rest) {
                    out.push((
                        lineno,
                        RawImport {
                            module: m,
                            name: n,
                            level: 0,
                        },
                    ));
                }
                continue;
            }
            if t.starts_with("from ") || t.starts_with("from\t") || t.starts_with("from(") {
                let norm = if t.starts_with("from(") {
                    format!("from {}", &t[4..])
                } else {
                    t.to_string()
                };
                if let Some((level, module, names)) = parse_from_simple(&norm) {
                    for n in names {
                        out.push((
                            lineno,
                            RawImport {
                                module: module.clone(),
                                name: n,
                                level,
                            },
                        ));
                    }
                }
                continue;
            }
            let _ = rel;
            if let Some(target) = extract_import_module_call(t) {
                out.push((
                    lineno,
                    RawImport {
                        module: target,
                        name: String::new(),
                        level: 0,
                    },
                ));
            }
        }
    }
    out
}

/// Dotted module a relative `from . import x` in `rel` names.
fn absolute_of(rel: &str, level: usize, module: &str) -> String {
    let stem = rel.strip_suffix(".py").unwrap_or(rel);
    let parts: Vec<&str> = stem.split('/').collect();
    let package: Vec<&str> = if parts.len() > 1 {
        parts[..parts.len() - 1].to_vec()
    } else {
        Vec::new()
    };
    let base: Vec<&str> = if level > 1 {
        let up = level - 1;
        if up >= package.len() {
            Vec::new()
        } else {
            package[..package.len() - up].to_vec()
        }
    } else {
        package
    };
    let mut full: Vec<&str> = base;
    if !module.is_empty() {
        full.extend(module.split('.'));
    }
    full.join(".")
}

/// Per-alias dotted spellings an import could name (`pkg.name` and `pkg`).
fn spellings(rel: &str, imp: &RawImport) -> Vec<Vec<String>> {
    if imp.level > 0 {
        let base = absolute_of(rel, imp.level, &imp.module);
        if base.is_empty() {
            return Vec::new();
        }
        return vec![vec![format!("{base}.{}", imp.name), base]];
    }
    if imp.name.is_empty() {
        return vec![vec![imp.module.clone()]];
    }
    vec![vec![format!("{}.{}", imp.module, imp.name), imp.module.clone()]]
}

fn private_target(
    module: &str,
    name: &str,
    local: &HashSet<String>,
    prefix: &str,
    root: &Path,
) -> String {
    if !is_hermes_import(module, name, local, prefix, root) {
        return String::new();
    }
    if is_public_import(module, name) {
        return String::new();
    }
    if name.is_empty() {
        module.to_string()
    } else {
        format!("{module}.{name}")
    }
}

fn plugin_py_files(plugin_dir: &Path, root: &Path) -> Vec<(PathBuf, String)> {
    let mut all: Vec<(PathBuf, String)> = Vec::new();
    collect_py_files(plugin_dir, root, &mut all);
    all.into_iter()
        .filter(|(_, rel)| {
            // Hidden dirs never load inside Hermes; `_python_files` already
            // dropped tests and skip dirs.
            !rel.split('/').take(rel.split('/').count().saturating_sub(1)).any(|p| p.starts_with('.'))
        })
        .collect()
}

/// `["<rel>:<line> <module>[.<name>]", ...]` for every private-core import.
fn private_import_findings(
    plugin_dir: &Path,
    root: &Path,
    modules: &[PathBuf],
) -> Vec<String> {
    let _ = modules;
    let files = plugin_py_files(plugin_dir, root);
    let local = local_modules(&files);
    let prefix = plugin_prefix(plugin_dir, root);
    let mut found: BTreeSet<(String, usize, String, String)> = BTreeSet::new();
    for (path, rel) in &files {
        let text = match read_text_lossy(path) {
            Some(t) => t,
            None => continue,
        };
        for (lineno, imp) in imports_in_text(rel, &text) {
            if imp.level > 0 {
                continue;
            }
            let target = private_target(&imp.module, &imp.name, &local, &prefix, root);
            if !target.is_empty() {
                found.insert((rel.clone(), lineno, target, imp.module.clone()));
            }
        }
    }
    // First site of each distinct module first (breadth), then the rest.
    let mut seen: HashSet<String> = HashSet::new();
    let mut first: Vec<(String, usize, String, String)> = Vec::new();
    for site in found.iter() {
        if seen.insert(site.3.clone()) {
            first.push(site.clone());
        }
    }
    let first_set: BTreeSet<(String, usize, String, String)> = first.iter().cloned().collect();
    let rest: Vec<(String, usize, String, String)> = found.difference(&first_set).cloned().collect();
    first
        .into_iter()
        .chain(rest)
        .map(|(rel, line, target, _)| format!("{rel}:{line} {target}"))
        .collect()
}

/// `["plugins/<module>/<rel>:<line> <target>", ...]` for module core imports.
pub fn module_to_core(root: &Path) -> Vec<String> {
    let modules = match module_dirs(root) {
        Ok(m) => m,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for dir in &modules {
        for hit in private_import_findings(dir, root, &modules) {
            let Some((loc, target)) = hit.split_once(' ') else {
                continue;
            };
            if in_module(target, root, &modules) {
                continue;
            }
            out.push(format!("{loc} {}", original_module(target)));
        }
    }
    out
}

fn core_files(root: &Path, modules: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut all: Vec<(PathBuf, String)> = Vec::new();
    collect_py_files(root, root, &mut all);
    all.into_iter()
        .filter(|(_, rel)| {
            if is_neither(rel) {
                return false;
            }
            if rel == "setup.py" || rel == "conftest.py" {
                return false;
            }
            true
        })
        .filter(|(path, _)| {
            !modules.iter().any(|m| path.starts_with(m))
        })
        .collect()
}

/// `["<rel>:<line> <module path>", ...]` for core imports of specific modules.
pub fn core_to_module(root: &Path) -> Vec<String> {
    let modules = match module_dirs(root) {
        Ok(m) => m,
        Err(_) => return Vec::new(),
    };
    let mut found: BTreeSet<(String, usize, String)> = BTreeSet::new();
    for (path, rel) in core_files(root, &modules) {
        let text = match read_text_lossy(&path) {
            Some(t) => t,
            None => continue,
        };
        for (lineno, imp) in imports_in_text(&rel, &text) {
            // Collapse one alias to one target; distinct aliases count separately.
            for spelling in spellings(&rel, &imp) {
                let hits: Vec<&String> = spelling.iter().filter(|t| in_module(t, root, &modules)).collect();
                if hits.is_empty() {
                    continue;
                }
                let best = hits.iter().min_by_key(|t| t.len()).unwrap();
                found.insert((rel.clone(), lineno, original_module(best)));
            }
        }
    }
    found
        .into_iter()
        .map(|(rel, line, target)| format!("{rel}:{line} {target}"))
        .collect()
}

/// Both directions at once.
pub fn collect(root: &Path) -> Found {
    Found {
        module_to_core: module_to_core(root),
        core_to_module: core_to_module(root),
    }
}

/// What a site couples: `<importing file> <target>` (line dropped, moves undone).
pub fn key(site: &str) -> String {
    let Some((loc, target)) = site.split_once(' ') else {
        return original_module(site.trim());
    };
    let file = loc.rsplit(':').nth(1).unwrap_or(loc);
    // `loc` is `<file>:<line>`; a Windows drive prefix cannot appear here
    // because scan roots are repo-relative POSIX paths.
    let file = if loc.matches(':').count() > 1 {
        loc.rsplit_once(':').map(|(f, _)| f).unwrap_or(loc)
    } else {
        file
    };
    format!("{} {}", original_path(file), original_module(target))
}

/// Per direction, `{key: count}` with sorted keys.
pub fn tally(found: &Found) -> Tally {
    let mut module_to_core: BTreeMap<String, usize> = BTreeMap::new();
    for s in &found.module_to_core {
        *module_to_core.entry(key(s)).or_insert(0) += 1;
    }
    let mut core_to_module: BTreeMap<String, usize> = BTreeMap::new();
    for s in &found.core_to_module {
        *core_to_module.entry(key(s)).or_insert(0) += 1;
    }
    Tally {
        module_to_core,
        core_to_module,
    }
}

/// One line per key whose count rose above the baseline.
pub fn regressions(current: &Tally, baseline: &Tally) -> Vec<String> {
    let mut out = Vec::new();
    for (d, cur, base) in [
        ("module_to_core", &current.module_to_core, &baseline.module_to_core),
        ("core_to_module", &current.core_to_module, &baseline.core_to_module),
    ] {
        for (k, n) in cur {
            let b = base.get(k).copied().unwrap_or(0);
            if *n > b {
                out.push(format!("{d}: {k} ({n}, baseline {b})"));
            }
        }
    }
    out
}

/// Read a baseline file written by `--update` (`utf-8-sig` JSON).
pub fn read_baseline(path: &Path) -> Result<Tally, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut tally = Tally::default();
    for (d, map) in [
        ("module_to_core", &mut tally.module_to_core),
        ("core_to_module", &mut tally.core_to_module),
    ] {
        let obj = v
            .get(d)
            .and_then(|x| x.as_object())
            .ok_or_else(|| format!("{}: missing {d}", path.display()))?;
        for (k, n) in obj {
            let n = n
                .as_u64()
                .ok_or_else(|| format!("{}: bad count for {k}", path.display()))?;
            map.insert(k.clone(), n as usize);
        }
    }
    Ok(tally)
}
