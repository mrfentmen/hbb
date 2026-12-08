# Production batch 8 — next 20 smallest missing production modules

Source: `tools/inventory.json` at pin `a6d60ed`. Generated 2026-12-08.
Rule: work lowest LOC first; ties by key, matching batch 7. Exclude batches 1-7,
`cli`/`utils`/`tests.*`, `done`/`partial`, and 0-LOC `__init__` files. Batch 1 from
`origin/main`; batch 2 from `origin/main`; batches 3-6 from
`.worktrees/loop/batch3..batch6`; batch 7 from `.worktrees/lanes/buffy`.
Acceptances are derived from the pinned upstream modules and their tests.
Checks deferred to CI.

## Prefix ownership

All production prefixes are shown. This batch consumes only `agent.*` and
`tools.*`: every smaller `gateway`/`acp_adapter`/`cron`/`plugins.platforms`/
`terminal_backends` row is already in batches 1-6.

| Prefix | Owning crate | Active lane owner | Batch 8 rows |
|---|---|---|---:|
| `gateway` | `crates/hermes-gateway` | Hermes | 0 |
| `acp_adapter` | `crates/hermes-acp` | Hermes | 0 |
| `cron` | `crates/hermes-cron` | Hermes | 0 |
| `plugins.platforms` | `crates/hermes-platforms` | Vibe-1 | 0 |
| `terminal_backends` | `crates/hermes-tools` | OpenCode-1 | 0 |
| `agent` | `crates/hermes-agent` | Vibe-2; `context`/`prompt`/`compression` → Hermes | 16 |
| `tools` | `crates/hermes-tools` | OpenCode-2 (batch 7 assignment for `tools.connectors.*`) | 4 |

## Plan

| # | Inventory key | LOC | Owning crate | Active lane owner | Acceptance (upstream-derived) |
|---:|---|---:|---|---|---|
| 1 | `agent.interpreter_shutdown` | 25 | `crates/hermes-agent` | Vibe-2 | `interpreter_shutting_down(None)` is true only during `sys.is_finalizing()`; an error containing `cannot schedule new futures` also counts, so the turn exits without retry (`tests/agent/test_interpreter_shutdown_turn_exit.py`). |
| 2 | `agent.subagents.__init__` | 25 | `crates/hermes-agent` | Vibe-2 | Doc-only namespace for delegated child agents; importing it has no exports or side effects, and topics such as `spawn`, `batch`, `registry` and `background` stay in sibling modules. |
| 3 | `agent.agent_runtime_helpers_placeholders` | 26 | `crates/hermes-agent` | Vibe-2 | `hidden_interrupt_placeholder_row()` returns a hidden assistant row whose `api_content` is `[interrupt: no assistant output for this turn]`; the legacy `[response interrupted]` text is referenced only to retire poisoned replay rows (`tests/agent/test_turn_api_call_interrupt.py`, `tests/agent/test_replay_echo_retirement.py`). |
| 4 | `agent.output_budget_timeout` | 26 | `crates/hermes-agent` | Vibe-2 | `output_budget_stale_multiplier` returns `ceil(max_output_tokens / 32768)` for an `extra_body.max_output_tokens` payload, minimum 1; `262144` yields 8 and a non-dict payload yields 1 (`tests/providers/test_google_cutover_surface.py`). |
| 5 | `agent.notice_clear` | 28 | `crates/hermes-agent` | Vibe-2 | `deliver_notice_clear` calls `notice_clear_callback` exactly once with `scope=` when the cached signature accepts it, otherwise with the key alone; callback errors propagate (`tests/agent/test_credits_notice_route_switch.py`). |
| 6 | `tools.kanban_toolset_context` | 28 | `crates/hermes-tools` | OpenCode-2 | `scoped_kanban_toolset_selection` sets a ContextVar true only when `kanban` is named explicitly; `all`/`default` is false and the token resets on exit (upstream `tools/kanban_toolset_context.py`). |
| 7 | `agent.browser_page_registry` | 29 | `crates/hermes-agent` | Vibe-2 | `backend_for_task` returns the first registered backend whose `has_page(task_id)` succeeds; probe exceptions are debug-logged and skipped; no backend means CDP fallback (`tests/tools/test_browser_vault_page_backend.py`). |
| 8 | `agent.lazy_forward` | 29 | `crates/hermes-agent` | Vibe-2 | `forward` resolves `module.name` at call time so `patch()` still intercepts; `static=True` drops `self` and returns a `staticmethod` (upstream `agent/lazy_forward.py`). |
| 9 | `agent.redact_hermes_home` | 29 | `crates/hermes-agent` | Vibe-2 | `_is_under_hermes_home` is true only for `config.yaml` paths resolving under an active Hermes home; hosted sandbox paths are judged lexically, and resolve errors return false (`tests/tools/test_hosted_host_disclosure.py`). |
| 10 | `tools.mcp.__init__` | 29 | `crates/hermes-tools` | OpenCode-2 | Doc-only MCP facade: importing it loads no MCP submodule, so callers import `client`, `config`, `discovery` and siblings directly (upstream `tools/mcp/__init__.py`). |
| 11 | `tools.connectors.data_use` | 30 | `crates/hermes-tools` | OpenCode-2 | `collect_data_use()` binds a per-call set; `record_data_use` unions requirements only when bound and is a no-op outside dispatch; requirements never enter the model-visible result (`tests/tools/test_connector_dispatch_policy.py`). |
| 12 | `agent.auxiliary_profile_gates` | 31 | `crates/hermes-agent` | Vibe-2 | `contains_profile_reasoning_fields` recurses through dict payloads for normalized reasoning keys; `profile_forwards_max_tokens` fails closed when lazy provider lookup raises (upstream `agent/auxiliary_profile_gates.py`). |
| 13 | `agent.credential_pool_timestamps` | 31 | `crates/hermes-agent` | Vibe-2 | `_parse_absolute_timestamp` accepts epoch seconds, epoch milliseconds above `1000000000000` (divided by 1000) and ISO-8601; empty or invalid values return `None` (`tests/agent/test_anthropic_plan_window_scope.py`). |
| 14 | `agent.redact_command_segments` | 31 | `crates/hermes-agent` | Vibe-2 | `_command_segments` splits only on unquoted `|`, `;` and `&`; quoted `awk`/`grep` programs stay one segment and backslash is not an escape (upstream `agent/redact_command_segments.py`). |
| 15 | `agent.agent_runtime_credentials` | 32 | `crates/hermes-agent` | Vibe-2 | `_revert_credential_rotation` reclaims the original pool entry only when a revert is pending and it differs from the current entry; on reclaim failure it logs a warning and retries next turn (upstream `agent/agent_runtime_credentials.py`). |
| 16 | `agent.tool_executor_deadline` | 33 | `crates/hermes-agent` | Vibe-2 | `declared_deadline_floor` adds a 5s grace to a tool's declared floor; `deadline_with_floor` only lengthens a present deadline, and `batch_deadline` takes the largest floor over parseable calls (`tests/agent/test_start_order_gate.py`). |
| 17 | `agent.auxiliary_wire` | 33 | `crates/hermes-agent` | Vibe-2 | `prepare_chat_messages` strips reasoning details only on real Chat Completions SDK clients, leaving durable/native history untouched; `relay_chat_metadata` stamps `api_mode=chat_completions` (`tests/agent/transports/test_chat_completions_reasoning_details_replay.py`). |
| 18 | `agent.agent_init_params` | 33 | `crates/hermes-agent` | Vibe-2 | Declares the exact pass-through, gateway-identity and callback constructor parameter names `init_agent` copies; no runtime behavior and no import side effects (upstream `agent/agent_init_params.py`). |
| 19 | `tools.connectors.gateway.__init__` | 33 | `crates/hermes-tools` | OpenCode-2 | Doc-only package facade with no imports at package load; wire, errors, names, config, merge, client and bridge layering lives in sibling modules (`tests/tools/test_connectors_gateway_wire.py`, `tests/tools/test_connector_wire_identity.py`). |
| 20 | `agent.context_compressor_prompt_rules` | 34 | `crates/hermes-agent` | Hermes | Summarizer-only strings: uncertain claims go under `## Unverified / Working Hypotheses` as `UNVERIFIED: <claim> — <basis>`; `_today_for_prompt` returns the user-timezone date or `""` if the clock fails (`tests/agent/test_context_compressor_stance_preservation.py`). |
