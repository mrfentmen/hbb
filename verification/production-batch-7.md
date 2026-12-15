# Production batch 7 — next 20 smallest missing production modules

Source: `tools/inventory.json` at pin `a6d60ed`. Generated 2026-12-08.
Rule: skip batches 1-6, `cli`/`utils`/`tests.*`, `done`/`partial`, and 0-LOC `__init__` files.
Scope: adds `agent.*` and `tools.*`; remaining `gateway.*`/`plugins.platforms.*`/`cron.*` modules start at 55 LOC and fall outside the 20 smallest.
Batch 1 flagged `tools.connectors.*`, `tools.lazy_deps`, and `tools.computer_use_tool` as needing Buffy assignment; this plan places them with OpenCode-2 under the `crates/hermes-tools` crate map. No lane file is edited here.
Checks deferred to CI.

| # | Inventory key | LOC | Owning crate | Active lane owner | Acceptance (upstream-derived) |
|---:|---|---:|---|---|---|
| 1 | `tools.connectors.portal.__init__` | 1 | `crates/hermes-tools` | OpenCode-2 | Importing `tools.connectors.portal` is inert — the pinned module is `pass`, with no exports or side effects; package submodules carry all behavior. |
| 2 | `agent.completion_notices.__init__` | 5 | `crates/hermes-agent` | Vibe-2 | Doc-only namespace: notices come from `rendering`/`awaiting`; import has no behavior (`tests/tui_gateway/test_restored_delegation_transport.py` uses `format_process_notification`). |
| 3 | `agent.checkpoints.__init__` | 9 | `crates/hermes-agent` | Vibe-2 | Doc-only namespace naming `manager`, `maintenance`, `pruning`, `refs`, `undo_hint`, `manager_profile_rename`; import has no side effects. |
| 4 | `tools.browser_tool_install` | 10 | `crates/hermes-tools` | OpenCode-2 | `warm_agent_browser_npx_cache` is defined in this module and always returns `False` for any timeout (`tests/hermes_cli/test_old_updater_shims.py`, `tests/browser/test_browser_pm.py`). |
| 5 | `tools.browser_tool` | 11 | `crates/hermes-tools` | OpenCode-2 | Frozen old-updater surface: `warm_agent_browser_npx_cache` is defined here and returns `False` with no browser work (`tests/hermes_cli/test_old_updater_shims.py`). |
| 6 | `agent.redact_zhipu` | 12 | `crates/hermes-agent` | Vibe-2 | Masks prefixless 32-hex `.` 16+ alphanumeric Zhipu key in text/YAML; 32-hex content-hash filenames stay untouched (`tests/agent/test_redact.py`). |
| 7 | `tools.__init__` | 12 | `crates/hermes-tools` | OpenCode-2 | Importing `tools` has no side effects and `check_file_requirements()` delegates to `terminal_tool.check_terminal_requirements` (`tests/tools/test_terminal_tool_requirements.py`). |
| 8 | `tools.computer_use.__init__` | 12 | `crates/hermes-tools` | OpenCode-2 | Doc-only toolset namespace; no re-exports and no registration side effect at import (`tools.computer_use_tool` owns registration). |
| 9 | `agent.pet.generate.__init__` | 14 | `crates/hermes-agent` | Vibe-2 | Exports `GenerationError`, `HatchResult`, `generate_base_drafts`, `hatch_pet`; image-generation routing errors match upstream (`tests/agent/test_pet_imagegen_routing.py`). |
| 10 | `agent.redaction.__init__` | 14 | `crates/hermes-agent` | Vibe-2 | `__all__` is empty — no re-exports; topic modules `cdp_path`, `field_dumps`, `exact_stream` are imported directly (`tests/agent/redaction/`). |
| 11 | `tools.connectors.portal.errors` | 15 | `crates/hermes-tools` | OpenCode-2 | `InvalidConnectorSlug` subclasses `ValueError`; `PortalConnectorUnavailable` subclasses `ToolGatewayError`; `PortalToolsUnavailable` subclasses it and is raised on portal tool fetch failure (`tests/tools/test_connector_wire_identity.py`). |
| 12 | `tools.tour_presets` | 15 | `crates/hermes-tools` | OpenCode-2 | `TourPreset` has only `quick` and `full`; importing it registers no tool, so the wire contract can import the enum without side effects (`tests/tools/test_tour_tool.py`). |
| 13 | `agent.pet.__init__` | 17 | `crates/hermes-agent` | Vibe-2 | Re-exports pet geometry constants, `PetState`, and `derive_pet_state`; state precedence matches upstream (`tests/agent/test_pet_engine.py`). |
| 14 | `agent.vault_backends.__init__` | 18 | `crates/hermes-agent` | Vibe-2 | Exports `LoginBackend`, `UnlockRequired`, `backend_for_handle`, `enabled_backends`; handles are namespaced `vault_`/`op:`/`bw:` and external managers stay locked until unlock (`tests/agent/test_vault_backends.py`). |
| 15 | `tools.lazy_deps` | 20 | `crates/hermes-tools` | OpenCode-2 | `ensure()` always raises `ImportError`; `install_specs()` hands off only from a historical updater call stack and never installs (`tests/hermes_cli/test_old_updater_shims.py`). |
| 16 | `agent.auxiliary_key_rotation` | 21 | `crates/hermes-agent` | Vibe-2 | `rotate_runtime_main_api_key` mutates the published aux runtime dict in place only when `api_key` equals `old`, normalizing the new value; scoped bindings are untouched (`tests/agent/test_anthropic_third_party_oauth_guard.py`). |
| 17 | `agent.bedrock_service_tiers` | 23 | `crates/hermes-agent` | Vibe-2 | Returns `service_tier=ultrafast` only for `openai.gpt-6.1-sol` with the documented Mantle us-east-1 URL and tier `ultrafast`; all other triples return `None` (`tests/agent/test_bedrock_ultrafast.py`). |
| 18 | `agent.checkpoints.refs` | 23 | `crates/hermes-agent` | Vibe-2 | Digit ref `1..N` resolves to the Nth checkpoint hash; a short out-of-range digit raises `ValueError`; a 4+ char hash passes through (`tests/gateway/test_session_tui_ops.py`). |
| 19 | `tools.computer_use_tool` | 24 | `crates/hermes-tools` | OpenCode-2 | Registers `computer_use` in the tool registry with schema, handler and check function; `registry.dispatch` routes `computer_use` actions to the handler (`tests/tools/test_computer_use_backend_lifecycle.py`). |
| 20 | `agent.compression_automation` | 25 | `crates/hermes-agent` | Hermes | `carry_compression_automation` carries bot chain, prompt-cache miss and tier to the new session so warming stays disabled in the child (`tests/agent/prompt_cache_lifecycle/test_review_round_two.py`). |
