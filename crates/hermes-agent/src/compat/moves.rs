//! Old module name -> current module name.
//!
//! PARITY: `hermes_agent/compat/moves.py` @ a6d60ed (whole module: the
//! `MOVES` table).
//!
//! A key is added when a module moves; when the target moves again, only its
//! value changes. A key a supported release reaches (`required_names.py`) is
//! never removed. Plain data and no imports, because a process from an older
//! release reads this file.
//!
//! A key no release reaches is here only because a catalog-pinned plugin
//! imports the old name; the plugin guide lists those and the release that
//! may remove them. A module folded into one that already existed is such a
//! key too, only when the target defines every name the old module published,
//! unchanged. Path guards judge the target by the first key that names it, so
//! the oldest one is listed first.
//!
//! DIVERGENCE: upstream publishes `MOVES: dict[str, str]` — an
//! insertion-ordered mapping with O(1) key lookup. Rust's std has no ordered
//! map, and the order is load-bearing ("path guards judge the target by the
//! first key that names it, so the oldest one is listed first"), so [`MOVES`]
//! is a static slice of `(old, new)` pairs in upstream insertion order.
//! Consumers scan it, matching the upstream `compat/finder.py` loops that
//! iterate `moves.items()`.

/// Old module name -> current module name, in upstream insertion order.
pub static MOVES: &[(&str, &str)] = &[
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
    (
        "tools.browser_supervisor_capture",
        "browser.supervisor_capture",
    ),
    ("tools.checkpoint_manager", "agent.checkpoints.manager"),
    ("tools.environments", "terminal_backends"),
    ("tools.environments.base", "terminal_backends.environment"),
    ("tools.clarify_gateway", "approval.clarify_gateway"),
    (
        "tools.credential_files",
        "terminal_backends.credential_files",
    ),
    ("tools.daemon_pool", "agent.daemon_pool"),
    ("tools.env_passthrough", "terminal_backends.env_passthrough"),
    (
        "tools.file_tools_paths",
        "terminal_backends.workspace_paths",
    ),
    ("tools.human_input_hooks", "approval.human_input_hooks"),
    ("tools.interpreter_shutdown", "agent.interpreter_shutdown"),
    ("tools.mcp_elicitation_form", "tools.mcp.elicitation_form"),
    ("tools.mcp_oauth", "tools.mcp.oauth"),
    ("tools.mcp_tool_agent", "agent.tool_snapshot"),
    ("tools.mcp_tool_discovery", "tools.mcp.discovery"),
    ("tools.path_security", "utils.path_safety"),
    ("tools.plugin_guard", "hermes_cli.plugins_install_scan"),
    (
        "tools.process_registry",
        "terminal_backends.process_registry",
    ),
    (
        "tools.process_registry_awaiting",
        "agent.completion_notices.awaiting",
    ),
    (
        "tools.pty_query_responder",
        "terminal_backends.pty_query_responder",
    ),
    (
        "tools.self_repo_guard",
        "approval.detection.self_repo_guard",
    ),
    ("tools.slash_confirm", "approval.slash_confirm"),
    ("tools.terminal_scope", "terminal_backends.terminal_scope"),
    ("tools.terminal_tool_backends", "terminal_backends.backends"),
    (
        "tools.terminal_tool_lifecycle",
        "terminal_backends.lifecycle",
    ),
    (
        "tools.terminal_tool_macos_open",
        "terminal_backends.macos_open",
    ),
    ("tools.terminal_tool_sudo", "terminal_backends.sudo"),
    ("tools.tts_streaming", "speech.synthesis.streaming"),
    ("tools.url_safety", "utils.url_safety"),
    ("tools.write_approval", "approval.write_approval"),
    // tools/context.py holds three old modules; tools.interrupt comes first because path guards judge a
    // file by its first key. Pinned catalog plugins import the first and the last; releases reach the last two.
    ("tools.interrupt", "tools.context"),
    ("tools.hosted_tool_policy", "tools.context"),
    ("tools.thread_context", "tools.context"),
    // tools/results.py holds five old modules; releases reach these two. The largest comes first.
    ("tools.tool_result_storage", "tools.results"),
    ("tools.tool_output_limits", "tools.results"),
    // Releases import it in a fresh process after an update; pinned catalog plugins import it.
    ("toolsets", "tools.toolsets"),
    // tools/deferral.py holds both; releases import them inside functions on every tool call, and pinned catalog
    // plugins import them. tools.tool_search comes first because path guards judge a file by its first key.
    ("tools.tool_search", "tools.deferral"),
    ("tools.tool_search_validation", "tools.deferral"),
    // Pinned catalog plugins import these (plugin guide § Moved modules kept for pinned catalog plugins).
    ("tools.approval_detection", "approval.detection.patterns"),
    ("tools.approval_floors", "approval.floors"),
    ("tools.approval_prompt", "approval.prompt"),
    ("tools.approval_smart", "approval.smart"),
    ("tools.async_delegation", "agent.subagents.background"),
    ("tools.browser_session_cdp", "browser.session_cdp"),
    (
        "tools.browser_session_lifecycle",
        "browser.session_lifecycle",
    ),
    ("tools.delegate_tool", "agent.subagents.spawn"),
    ("tools.delegate_tool_config", "agent.subagents.config"),
    ("tools.delegate_tool_registry", "agent.subagents.registry"),
    ("tools.delegation_live_log", "agent.subagents.live_log"),
    (
        "tools.environments.base_output",
        "terminal_backends.environment_output",
    ),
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
    (
        "tools.transcription_tools",
        "speech.transcription.transcriber",
    ),
    (
        "tools.tts_text_normalize",
        "speech.synthesis.text_normalize",
    ),
    ("tools.tts_tool_providers", "speech.synthesis.providers"),
    ("tools.voice_live", "speech.voice.live"),
    ("tools.voice_mode", "speech.voice.mode"),
    (
        "tools.voice_mode_transcript",
        "speech.voice_mode_transcript",
    ),
    // Folded into session_rules.turns by the storage interface (#149567); the OpenViking and hermes-council pins import it.
    ("agent.message_content", "session_rules.turns"),
    // Folded into sqlite_support by the storage interface (#151855); the holographic 0.29.x pin imports it.
    ("hermes_state_wal", "sqlite_support"),
];

#[cfg(test)]
mod tests {
    use super::MOVES;

    /// The upstream table, pair for pair and in order, as pinned at
    /// `hermes_agent/compat/moves.py` @ a6d60ed. Upstream exercises this data
    /// through the compat finder (`tests/hermes_agent/
    /// test_compat_plugin_imports.py` imports every key through it); the
    /// module's own observable surface is the table itself, so the parity
    /// check is the table.
    const PINNED_UPSTREAM: &[(&str, &str)] = &[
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
        (
            "tools.browser_supervisor_capture",
            "browser.supervisor_capture",
        ),
        ("tools.checkpoint_manager", "agent.checkpoints.manager"),
        ("tools.environments", "terminal_backends"),
        ("tools.environments.base", "terminal_backends.environment"),
        ("tools.clarify_gateway", "approval.clarify_gateway"),
        (
            "tools.credential_files",
            "terminal_backends.credential_files",
        ),
        ("tools.daemon_pool", "agent.daemon_pool"),
        ("tools.env_passthrough", "terminal_backends.env_passthrough"),
        (
            "tools.file_tools_paths",
            "terminal_backends.workspace_paths",
        ),
        ("tools.human_input_hooks", "approval.human_input_hooks"),
        ("tools.interpreter_shutdown", "agent.interpreter_shutdown"),
        ("tools.mcp_elicitation_form", "tools.mcp.elicitation_form"),
        ("tools.mcp_oauth", "tools.mcp.oauth"),
        ("tools.mcp_tool_agent", "agent.tool_snapshot"),
        ("tools.mcp_tool_discovery", "tools.mcp.discovery"),
        ("tools.path_security", "utils.path_safety"),
        ("tools.plugin_guard", "hermes_cli.plugins_install_scan"),
        (
            "tools.process_registry",
            "terminal_backends.process_registry",
        ),
        (
            "tools.process_registry_awaiting",
            "agent.completion_notices.awaiting",
        ),
        (
            "tools.pty_query_responder",
            "terminal_backends.pty_query_responder",
        ),
        (
            "tools.self_repo_guard",
            "approval.detection.self_repo_guard",
        ),
        ("tools.slash_confirm", "approval.slash_confirm"),
        ("tools.terminal_scope", "terminal_backends.terminal_scope"),
        ("tools.terminal_tool_backends", "terminal_backends.backends"),
        (
            "tools.terminal_tool_lifecycle",
            "terminal_backends.lifecycle",
        ),
        (
            "tools.terminal_tool_macos_open",
            "terminal_backends.macos_open",
        ),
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
        (
            "tools.browser_session_lifecycle",
            "browser.session_lifecycle",
        ),
        ("tools.delegate_tool", "agent.subagents.spawn"),
        ("tools.delegate_tool_config", "agent.subagents.config"),
        ("tools.delegate_tool_registry", "agent.subagents.registry"),
        ("tools.delegation_live_log", "agent.subagents.live_log"),
        (
            "tools.environments.base_output",
            "terminal_backends.environment_output",
        ),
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
        (
            "tools.transcription_tools",
            "speech.transcription.transcriber",
        ),
        (
            "tools.tts_text_normalize",
            "speech.synthesis.text_normalize",
        ),
        ("tools.tts_tool_providers", "speech.synthesis.providers"),
        ("tools.voice_live", "speech.voice.live"),
        ("tools.voice_mode", "speech.voice.mode"),
        (
            "tools.voice_mode_transcript",
            "speech.voice_mode_transcript",
        ),
        ("agent.message_content", "session_rules.turns"),
        ("hermes_state_wal", "sqlite_support"),
    ];

    #[test]
    fn the_table_matches_the_pinned_upstream_module() {
        assert_eq!(MOVES, PINNED_UPSTREAM);
    }

    /// Upstream docstring: "when the target moves again, only its value
    /// changes" — no target is itself an old name, so resolving a name never
    /// chains through a second lookup.
    #[test]
    fn no_target_is_also_an_old_name() {
        for &(_, new) in MOVES {
            assert!(
                !MOVES.iter().any(|&(old, _)| old == new),
                "target {new} is itself an old name; resolution would chain"
            );
        }
    }
}
