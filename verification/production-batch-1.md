# Production batch 1 — smallest missing production modules

Source: `tools/inventory.json` at pin `a6d60ed`. Generated 2026-12-08.
Rule: skip `cli`, `utils`, `tests.*`, `done`/`partial`, `__init__` <=5 LOC,
frozen shims. Every row has an existing crate and an active lane owner.
Needs Buffy assignment: `tools.connectors.*`, `tools.lazy_deps`,
`tools.computer_use_tool`.

| # | Inventory key | Upstream LOC | Owning crate | Active lane owner | Acceptance check (upstream-derived) |
|---:|---|---:|---|---|---|
| 1 | `gateway.bot_peer_notices` | 17 | `crates/hermes-gateway` | Hermes | `automatic_notices_allowed` true for non-bot source; clarify interim notice test patches it true (`tests/gateway/test_clarify_context_when_interim_off.py`). |
| 2 | `acp_adapter.modes` | 18 | `crates/hermes-acp` | Hermes | Default mode `default` maps to `ask`; effort picker omits `default` while level set, offers it first when empty (`tests/acp_adapter/test_gateway_config_options.py`). |
| 3 | `cron.jobs_tristate` | 21 | `crates/hermes-cron` | Hermes | `normalize_wrap_response` accepts only `True`/`False`/`None`; raises `ValueError` on `"false"`, `0`, `1` (`tests/cron/test_wrap_response_override.py`). |
| 4 | `plugins.platforms.matrix.session_proxy` | 21 | `crates/hermes-platforms` | Vibe-1 | SOCKS proxy with missing `aiohttp_socks` falls back to env proxy for redaction; whoami log hides secret (`tests/gateway/test_matrix_socks_fallback_proxy_secret.py`). |
| 5 | `gateway.platforms.api_server_config_guard` | 23 | `crates/hermes-gateway` | Hermes | `ConfigBackendUnavailable` becomes HTTP 503 JSON with `error.code=config_backend_unavailable` (`tests/plugins/config_backends/test_remote_unavailable_consumers.py`). |
| 6 | `gateway.session_bot_state` | 27 | `crates/hermes-gateway` | Hermes | State moves idle → working → `waiting_clarify`/`waiting_approval`, approval wins, draining means paused (`tests/gateway/test_session_bot_state.py`). |
| 7 | `gateway.platforms.base_post_delivery` | 28 | `crates/hermes-gateway` | Hermes | Slow post-delivery callback bounded by timeout; other bubble cleanup still completes (`tests/gateway/test_run_cleanup_progress.py`). |
| 8 | `plugins.platforms.telegram.telegram_dice` | 28 | `crates/hermes-platforms` | Vibe-1 | Dice delivered only when group gate allows; observed dice keeps `🎲 rolled 4` text without a turn (`tests/gateway/test_telegram_dice.py`). |
| 9 | `cron.env_settings` | 30 | `crates/hermes-cron` | Hermes | `cron_env_setting` reads served profile `.env`/secret scope, never default-profile environ under multiplex (`tests/cron/test_cron_multiplex_served_profile_parity.py`). |
| 10 | `plugins.platforms.telegram.telegram_live_gates` | 30 | `crates/hermes-platforms` | Vibe-1 | `allow_from` YAML edit changes next message verdict without reconnect, per profile (`tests/plugins/platforms/test_live_allowlist_edits.py`). |
| 11 | `gateway.webhook_targets` | 34 | `crates/hermes-gateway` | Hermes | `qqbot` saved deliver target dispatchable before plugin registration; non-string rejected (`tests/hermes_cli/test_left_core_qqbot.py`). |
| 12 | `terminal_backends.path_utils` | 34 | `crates/hermes-tools` | OpenCode-1 | Safe task IDs pass through; colon/slash replaced; distinct IDs never collide (`tests/terminal_backends/test_base_environment.py`). |
| 13 | `gateway.runtime_contract` | 36 | `crates/hermes-gateway` | Hermes | `next_start_action` maps ready→attach, starting/draining→wait-owner, absent→spawn-unmanaged, update pause→wait-update; invalid state raises (`tests/hermes_cli/test_gateway_runtime.py`). |
| 14 | `gateway.session_operator` | 38 | `crates/hermes-gateway` | Hermes | `is_viewer_input` true only for CLI/operator submit rows; false for automation, hosted-room, messaging (`tests/gateway/test_local_turn_origin_execute_code_gate.py`). |
| 15 | `plugins.platforms.slack.adapter_slash_payload` | 39 | `crates/hermes-platforms` | Vibe-1 | `/hermes heartbeat|hb|proactive` payloads map to retired slash text (`tests/gateway/test_slack_retired_subcommand.py`). |
| 16 | `cron.jobs_error_text` | 40 | `crates/hermes-cron` | Hermes | Persisted errors redacted and capped at 2000 chars; redactor failure stores placeholder (`tests/cron/test_cron_jobs_error_redaction.py`). |
| 17 | `gateway.relay.auth` | 40 | `crates/hermes-gateway` | Hermes | `make_token` matches frozen connector vector byte-for-byte; `make_upgrade_token` equals `make_token` (`tests/gateway/relay/test_auth.py`). |
| 18 | `gateway.active_lease_io` | 42 | `crates/hermes-gateway` | Hermes | `release_soon` frees local slot before durable worker finishes; next claim at cap succeeds (`tests/gateway/test_active_lease_release_order.py`). |
| 19 | `gateway.session_clarify_batch` | 42 | `crates/hermes-gateway` | Hermes | Owner `clarify.lock` answers resolve the batch asked by `ask_clarify_batch` (`tests/gateway/test_clarify_lock_owner.py`). |
| 20 | `gateway.stuck_loop_counts` | 46 | `crates/hermes-gateway` | Hermes | Concurrent clears cannot resurrect stale counters; last clear removes counter file (`tests/gateway/test_stuck_loop.py`). |
