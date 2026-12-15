# Production batch 9 — next 60 smallest missing production modules

Source: `tools/inventory.json` at pin `a6d60ed`. Generated 2026-12-08.
Rule: work lowest LOC first; ties by key, matching batch 8. Exclude batches 1-8,
`is_test`, `done`/`partial`, and modules already named by an open PR. Scope is the
seven production prefixes with an owning crate and lane (`agent.*`, `tools.*`,
`gateway.*`, `acp_adapter.*`, `cron.*`, `plugins.platforms.*`,
`terminal_backends.*`); `cli`, `utils`, `tests.*`, `ts:*`, and other unowned
prefixes stay out. Checks deferred to CI.

## Open PR check

Command: `gh pr list --state open --limit 400 --json title` — 156 open PRs at
generation. Every row below was checked against all 156 titles by full inventory
key and by leaf name; `none` means no open PR names that module. One module was
excluded by this check: `tools.interpreter_shutdown` (34 LOC) is covered by open
PR #441 "loop OpenCode-2: tools.interpreter_shutdown".

## Prefix ownership

| Prefix | Owning crate | Active lane owner | Batch 9 rows |
|---|---|---|---:|
| `gateway` | `crates/hermes-gateway` | Hermes | 0 |
| `acp_adapter` | `crates/hermes-acp` | Hermes | 0 |
| `cron` | `crates/hermes-cron` | Hermes | 0 |
| `plugins.platforms` | `crates/hermes-platforms` | Vibe-1 | 0 |
| `terminal_backends` | `crates/hermes-tools` | OpenCode-1 | 0 |
| `agent` | `crates/hermes-agent` | Vibe-2; `context`/`prompt`/`compression` -> Hermes | 2 |
| `tools` | `crates/hermes-tools` | OpenCode-2 | 58 |

## Plan

| # | Inventory key | Upstream file | LOC | Owning crate | Active lane owner | Open PR |
|---:|---|---|---:|---|---|---|
| 1 | `agent.search_policy` | `agent/search_policy.py` | 34 | `crates/hermes-agent` | Vibe-2 | none |
| 2 | `tools.approval` | `tools/approval.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 3 | `tools.approval_context` | `tools/approval_context.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 4 | `tools.approval_notify_lease` | `tools/approval_notify_lease.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 5 | `tools.approval_wrappers` | `tools/approval_wrappers.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 6 | `tools.approval_yolo` | `tools/approval_yolo.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 7 | `tools.bot_delivery_status` | `tools/bot_delivery_status.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 8 | `tools.bot_desktop.__init__` | `tools/bot_desktop/__init__.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 9 | `tools.bot_desktop.browser` | `tools/bot_desktop/browser.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 10 | `tools.bot_desktop.idle_watch` | `tools/bot_desktop/idle_watch.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 11 | `tools.bot_desktop.install` | `tools/bot_desktop/install.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 12 | `tools.bot_desktop.lease` | `tools/bot_desktop/lease.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 13 | `tools.bot_desktop.placement` | `tools/bot_desktop/placement.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 14 | `tools.bot_desktop.resources` | `tools/bot_desktop/resources.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 15 | `tools.bot_desktop.rfb_filter` | `tools/bot_desktop/rfb_filter.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 16 | `tools.bot_desktop.runtime` | `tools/bot_desktop/runtime.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 17 | `tools.bot_desktop.sandbox_host` | `tools/bot_desktop/sandbox_host.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 18 | `tools.bot_desktop.thumbnail` | `tools/bot_desktop/thumbnail.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 19 | `tools.bot_failure_reasons` | `tools/bot_failure_reasons.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 20 | `tools.bot_live_delivery` | `tools/bot_live_delivery.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 21 | `tools.bot_mode_dm` | `tools/bot_mode_dm.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 22 | `tools.bot_mode_dm_chain` | `tools/bot_mode_dm_chain.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 23 | `tools.bot_mode_dm_coordination` | `tools/bot_mode_dm_coordination.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 24 | `tools.bot_mode_dm_outcome` | `tools/bot_mode_dm_outcome.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 25 | `tools.bot_mode_probe` | `tools/bot_mode_probe.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 26 | `tools.bot_relay` | `tools/bot_relay.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 27 | `tools.browser_session` | `tools/browser_session.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 28 | `tools.browser_session_cloud` | `tools/browser_session_cloud.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 29 | `tools.browser_supervisor` | `tools/browser_supervisor.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 30 | `tools.browser_supervisor_capture` | `tools/browser_supervisor_capture.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 31 | `tools.checkpoint_manager` | `tools/checkpoint_manager.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 32 | `tools.clarify_gateway` | `tools/clarify_gateway.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 33 | `tools.env_passthrough` | `tools/env_passthrough.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 34 | `tools.environments.__init__` | `tools/environments/__init__.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 35 | `tools.environments.base` | `tools/environments/base.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 36 | `tools.environments.local` | `tools/environments/local.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 37 | `tools.environments.sudo_password_note` | `tools/environments/sudo_password_note.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 38 | `tools.file_tools_paths` | `tools/file_tools_paths.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 39 | `tools.hosted_tool_policy` | `tools/hosted_tool_policy.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 40 | `tools.human_input_hooks` | `tools/human_input_hooks.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 41 | `tools.mcp_elicitation_form` | `tools/mcp_elicitation_form.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 42 | `tools.mcp_oauth` | `tools/mcp_oauth.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 43 | `tools.mcp_tool_agent` | `tools/mcp_tool_agent.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 44 | `tools.mcp_tool_discovery` | `tools/mcp_tool_discovery.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 45 | `tools.plugin_guard` | `tools/plugin_guard.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 46 | `tools.process_registry` | `tools/process_registry.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 47 | `tools.process_registry_awaiting` | `tools/process_registry_awaiting.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 48 | `tools.pty_query_responder` | `tools/pty_query_responder.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 49 | `tools.self_repo_guard` | `tools/self_repo_guard.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 50 | `tools.terminal_scope` | `tools/terminal_scope.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 51 | `tools.terminal_tool_backends` | `tools/terminal_tool_backends.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 52 | `tools.terminal_tool_lifecycle` | `tools/terminal_tool_lifecycle.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 53 | `tools.terminal_tool_macos_open` | `tools/terminal_tool_macos_open.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 54 | `tools.terminal_tool_sudo` | `tools/terminal_tool_sudo.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 55 | `tools.tool_search` | `tools/tool_search.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 56 | `tools.tool_search_validation` | `tools/tool_search_validation.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 57 | `tools.tts_streaming` | `tools/tts_streaming.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 58 | `tools.url_safety` | `tools/url_safety.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 59 | `tools.write_approval` | `tools/write_approval.py` | 34 | `crates/hermes-tools` | OpenCode-2 | none |
| 60 | `agent.auxiliary_local_runtime` | `agent/auxiliary_local_runtime.py` | 35 | `crates/hermes-agent` | Vibe-2 | none |
