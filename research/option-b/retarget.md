# Retarget — upstream 5d59366 → a6d60ed

Date: 2026-12-05. Refreshed 2026-12-06 against `main` `383ed62` + this
branch. Base: `09c3003`. Oracle: Hermes Agent v0.23.6
(`a6d60eda2aa6d0bf59189a79647ca8e35600a141`).

## Method

The oracle tree was exported from the local git install, not copied from a
dirty working tree, so gitignored virtualenv files are absent:

```bash
git -C ~/.hermes/hermes-agent archive a6d60eda2aa6d0bf59189a79647ca8e35600a141 \
  | tar -x -C .upstream-pin/a6d60ed
cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed --out tools/inventory.json
cargo run -q -p xtask -- ledger
```

Done rows were demoted when the module disappeared at the new pin, or when
its upstream line count changed. Both are drift signals; neither proves the
port is wrong, but a done row needs line-by-line re-certification either way.

## Inventory delta

| Scope | 5d59366 | a6d60ed | Delta |
|---|---:|---:|---:|
| All modules | 8,895 | 18,093 | +9,198 |
| All lines | 2,467,838 | 4,158,815 | +1,690,977 |
| Production modules | 3,481 | 6,383 | +2,902 |
| Done rows (before demotion) | 192 | 162 | -30 |

Modules only at 5d59366: 1,333. Modules only at a6d60ed: 10,531.
Done rows with changed LOC: 96.
Done rows absent at a6d60ed: 30.
Total demoted to partial: 126.

## Demoted rows

| Module | 5d59366 LOC | a6d60ed LOC | Reason |
|---|---:|---:|---|
| `agent.bounded_response` | 102 | 79 | LOC drift |
| `agent.errors` | 10 | 11 | LOC drift |
| `agent.file_safety` | 550 | 706 | LOC drift |
| `agent.interrupt_compat` | 55 | 68 | LOC drift |
| `agent.kanban_stop` | 79 | 101 | LOC drift |
| `agent.markdown_tables` | 187 | 293 | LOC drift |
| `agent.message_content` | 43 | — | not present at a6d60ed |
| `agent.monitoring.cron_health` | 193 | 180 | LOC drift |
| `agent.monitoring.emitter` | 176 | 167 | LOC drift |
| `agent.monitoring.gateway_health` | 352 | 337 | LOC drift |
| `agent.monitoring.gateway_health_export` | 344 | 345 | LOC drift |
| `agent.monitoring.otlp_exporter` | 283 | 293 | LOC drift |
| `agent.portal_tags` | 99 | 95 | LOC drift |
| `agent.reasoning_summaries` | 65 | 112 | LOC drift |
| `agent.redact` | 1295 | 1972 | LOC drift |
| `agent.secret_sources._cache` | 191 | 193 | LOC drift |
| `agent.secret_sources.base` | 255 | 280 | LOC drift |
| `agent.secret_sources.bitwarden` | 639 | 596 | LOC drift |
| `agent.secret_sources.command` | 383 | 193 | LOC drift |
| `agent.secret_sources.onepassword` | 360 | 352 | LOC drift |
| `agent.secret_sources.registry` | 419 | 427 | LOC drift |
| `agent.session_activity` | 91 | 149 | LOC drift |
| `agent.ssl_guard` | 78 | — | not present at a6d60ed |
| `agent.ssl_verify` | 56 | 422 | LOC drift |
| `agent.think_scrubber` | 175 | 188 | LOC drift |
| `agent.tool_result_classification` | 40 | — | not present at a6d60ed |
| `agent.trajectory` | 56 | 115 | LOC drift |
| `agent.turn_retry_state` | 64 | 62 | LOC drift |
| `agent.verify.__init__` | 15 | 24 | LOC drift |
| `agent.verify.runner` | 255 | 264 | LOC drift |
| `gateway.builtin_hooks.__init__` | 1 | — | not present at a6d60ed |
| `gateway.cgroup_cleanup` | 66 | 160 | LOC drift |
| `gateway.code_skew` | 48 | 59 | LOC drift |
| `gateway.platforms._http_client_limits` | 47 | 48 | LOC drift |
| `gateway.platforms.qqbot.constants` | 41 | — | not present at a6d60ed |
| `gateway.platforms.qqbot.crypto` | 20 | — | not present at a6d60ed |
| `gateway.platforms.qqbot.keyboards` | 287 | — | not present at a6d60ed |
| `gateway.platforms.qqbot.utils` | 39 | — | not present at a6d60ed |
| `gateway.readiness` | 108 | 107 | LOC drift |
| `gateway.rich_sent_store` | 85 | 109 | LOC drift |
| `hermes_cli.__init__` | 45 | 76 | LOC drift |
| `hermes_cli.build_info` | 121 | 6 | LOC drift |
| `hermes_cli.cli_output` | 70 | 86 | LOC drift |
| `hermes_cli.dashboard_auth.__init__` | 20 | 34 | LOC drift |
| `hermes_cli.dashboard_auth.audit` | 73 | 116 | LOC drift |
| `hermes_cli.dashboard_auth.base` | 162 | 195 | LOC drift |
| `hermes_cli.dashboard_auth.cookies` | 222 | 258 | LOC drift |
| `hermes_cli.dashboard_auth.login_page` | 519 | 609 | LOC drift |
| `hermes_cli.dashboard_auth.middleware` | 251 | 385 | LOC drift |
| `hermes_cli.dashboard_auth.prefix` | 130 | 137 | LOC drift |
| `hermes_cli.dashboard_auth.refresh_singleflight` | 107 | 136 | LOC drift |
| `hermes_cli.dashboard_auth.registry` | 125 | 114 | LOC drift |
| `hermes_cli.dashboard_auth.request_utils` | 89 | 169 | LOC drift |
| `hermes_cli.dashboard_auth.routes` | 519 | 766 | LOC drift |
| `hermes_cli.dashboard_auth.ws_tickets` | 97 | 102 | LOC drift |
| `hermes_cli.lifecycle` | 63 | 115 | LOC drift |
| `hermes_cli.managed_scope` | 169 | 197 | LOC drift |
| `hermes_cli.secret_prompt` | 98 | 139 | LOC drift |
| `hermes_cli.toolset_validation` | 90 | 180 | LOC drift |
| `hermes_logging` | 725 | 1077 | LOC drift |
| `hermes_state_common` | 1218 | 17 | LOC drift |
| `hermes_state_ids` | 28 | — | not present at a6d60ed |
| `hermes_state_portability` | 615 | — | not present at a6d60ed |
| `hermes_time` | 111 | 170 | LOC drift |
| `plugins.model-providers.actual.__init__` | 92 | 95 | LOC drift |
| `plugins.model-providers.alibaba-coding-plan.__init__` | 30 | 41 | LOC drift |
| `plugins.model-providers.alibaba.__init__` | 44 | 55 | LOC drift |
| `plugins.model-providers.anthropic.__init__` | 55 | 59 | LOC drift |
| `plugins.model-providers.copilot-acp.__init__` | 64 | — | not present at a6d60ed |
| `plugins.model-providers.copilot.__init__` | 51 | — | not present at a6d60ed |
| `plugins.model-providers.custom.__init__` | 73 | 103 | LOC drift |
| `plugins.model-providers.deepinfra.__init__` | 47 | 67 | LOC drift |
| `plugins.model-providers.deepseek.__init__` | 53 | 64 | LOC drift |
| `plugins.model-providers.fireworks.__init__` | 29 | 49 | LOC drift |
| `plugins.model-providers.gemini.__init__` | 41 | — | not present at a6d60ed |
| `plugins.model-providers.kimi-coding.__init__` | 71 | 81 | LOC drift |
| `plugins.model-providers.nous.__init__` | 76 | 84 | LOC drift |
| `plugins.model-providers.upstage.__init__` | 56 | 58 | LOC drift |
| `plugins.model-providers.vertex.__init__` | 34 | 36 | LOC drift |
| `plugins.model-providers.zai.__init__` | 75 | 81 | LOC drift |
| `plugins.platforms.a2a.__init__` | 98 | 116 | LOC drift |
| `plugins.platforms.dingtalk.__init__` | 3 | — | not present at a6d60ed |
| `plugins.platforms.feishu.__init__` | 3 | — | not present at a6d60ed |
| `plugins.platforms.homeassistant.__init__` | 3 | — | not present at a6d60ed |
| `plugins.platforms.wecom.__init__` | 3 | — | not present at a6d60ed |
| `providers.__init__` | 468 | 1031 | LOC drift |
| `providers.base` | 344 | 830 | LOC drift |
| `tools.ansi_strip` | 83 | 34 | LOC drift |
| `tools.audio_container` | 56 | — | not present at a6d60ed |
| `tools.binary_extensions` | 48 | 86 | LOC drift |
| `tools.browser_camofox_state` | 38 | — | not present at a6d60ed |
| `tools.browser_dialog_tool` | 132 | 105 | LOC drift |
| `tools.budget_config` | 114 | — | not present at a6d60ed |
| `tools.clarify_tool` | 311 | 225 | LOC drift |
| `tools.close_terminal_tool` | 52 | 53 | LOC drift |
| `tools.credential_files` | 366 | 34 | LOC drift |
| `tools.daemon_pool` | 56 | 34 | LOC drift |
| `tools.delegation_output_schema` | 124 | — | not present at a6d60ed |
| `tools.desktop_ui` | 70 | 84 | LOC drift |
| `tools.env_probe` | 255 | — | not present at a6d60ed |
| `tools.fal_common` | 146 | 275 | LOC drift |
| `tools.file_state` | 254 | 264 | LOC drift |
| `tools.focus_pane_tool` | 76 | 47 | LOC drift |
| `tools.interrupt` | 121 | — | not present at a6d60ed |
| `tools.mcp_dashboard_oauth` | 140 | — | not present at a6d60ed |
| `tools.mcp_death_supervisor` | 216 | — | not present at a6d60ed |
| `tools.mcp_schema_cache` | 126 | — | not present at a6d60ed |
| `tools.open_preview_tool` | 97 | 89 | LOC drift |
| `tools.path_security` | 41 | 34 | LOC drift |
| `tools.read_extract` | 551 | 618 | LOC drift |
| `tools.read_preview_tool` | 76 | 26 | LOC drift |
| `tools.read_terminal_tool` | 89 | 83 | LOC drift |
| `tools.schema_sanitizer` | 386 | 442 | LOC drift |
| `tools.slash_confirm` | 123 | 34 | LOC drift |
| `tools.terminal_hints` | 160 | 179 | LOC drift |
| `tools.thread_context` | 74 | 34 | LOC drift |
| `tools.threat_patterns` | 153 | — | not present at a6d60ed |
| `tools.todo_tool` | 284 | 348 | LOC drift |
| `tools.tool_backend_helpers` | 259 | 284 | LOC drift |
| `tools.tool_output_limits` | 64 | 34 | LOC drift |
| `tools.tool_result_storage` | 321 | 34 | LOC drift |
| `tools.tts_text_normalize` | 219 | — | not present at a6d60ed |
| `tools.working_diff` | 96 | — | not present at a6d60ed |
| `toolsets` | 485 | 34 | LOC drift |
| `ts:apps.desktop.electron.active-runtime-state` | 58 | 62 | LOC drift |
| `utils` | 611 | — | not present at a6d60ed |

## Kept done

`done` remains only for rows whose module still exists and whose upstream
line count is unchanged. That is a screening signal, not a re-certification:
the oracle tests listed in the M0 evidence are the next check.
## Oracle check

The kept-done rows were checked against the pin with pytest under Python 3.15.2
(the pin documents 3.14.9):

```text
tests/test_hermes_constants.py
tests/test_hermes_logging.py
tests/utils/test_utils_truthy_values.py
tests/utils/test_utils_atomic_roundtrip_yaml_save.py
119 passed, 1 failed, 10 skipped
```

The failure is
`test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`:
a routed profile's `.env` opt-out did not stop a raw credential reaching its
`agent.log`. `hermes_logging` is therefore `partial`, not `done`. The remaining
kept-done rows in this sample passed; this is not a full oracle sweep of all 66.

## Cadence

One fixed pin per milestone. Do not track HEAD or retarget mid-wave. A pin bump
needs an explicit milestone decision, a fresh inventory, a ledger diff, and a
recorded demotion list. The M1 pin stays `a6d60ed` until that decision.

## Next pin (post-M1)

1. Choose the release commit and record version, commit date, and MIT license.
2. Export it to `.upstream-pin/<short>`; never vendor it into `crates/`.
3. Update `upstream/PINNED` and `upstream/PROVENANCE.md`.
4. Run `inventory` to `tools/inventory.json`, then `ledger`; record every
   demoted row and its reason.
5. Re-run the oracle sample and update the failure list; no live claim without
   a real run.
6. Open one Buffy PR with pin, inventory, ledger, provenance, and CI run; merge
   only with the three checks green.
