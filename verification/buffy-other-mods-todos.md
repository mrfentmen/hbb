# Buffy writer-mode todos — agent/buffy/other-mods

Base: origin/main 49d49eb. Owned crates only: hermes-acp, hermes-cli, hermes-state, hermes-config, hermes-providers.
No merges, no status writes (port_status/inventory/ledger/merge-log untouched). Mergify owns merges.
Each item: read upstream @ a6d60ed + upstream tests, real Rust in owning crate, parity tests, one logical commit.
Skip if already on origin/main or named by open PR (checked 2026-12-09: auth->__init__ named by #406/#314, excluded).

Progress: 45/50 (6 blocked unticked).

- [x] 1. hermes_cli.sizefmt (20 LOC) -> crates/hermes-cli/src/sizefmt.rs + parity_sizefmt.rs; format_bytes incl. "?" fallback, TB tail.
- [x] 2. persistence.sqlite._dashboard_procs (14) -> crates/hermes-state/src/dashboard_procs.rs + tests; subcommand index + ephemeral --port 0 detection ("serve"/"dashboard", "--port=0" strip).
- [x] 3. persistence.core.fences (14) -> hermes-state fences module; AuthorityEpoch/SessionRevision/ExecutionGeneration opaque counters, equality only.
- [x] 4. hermes_cli.fs_utils (23) -> hermes-cli fs_utils.rs; rmtree_force clears read-only bits and retries (Windows git objects).
- [x] 5. persistence.core.canonical (28) -> hermes-state canonical module per upstream.
- [x] 6. persistence.core.keys (29) -> hermes-state keys module per upstream.
- [x] 7. utils.path_safety (30) -> hermes-state path_safety (hermes-utils is another lane; ported here until that lane claims it).
- [x] 8. hermes_cli.npm_engine (10) -> hermes-cli; maybe_repair_npm_engine always hands off via stop_historical_updater("hermes_cli.npm_engine.maybe_repair_npm_engine"); needs _old_updater seam in hermes-cli (211 LOC hermes_cli._old_updater itself is item 44 if no lane owns it).
- [ ] 9. hermes_cli.runtime_paths (13) -> re-export surface over pm.environments equivalents; only port names with real Rust counterparts in owned crates, else blocker note in commit body.
- [x] 10. hermes_cli.config_key_notices (17) -> hermes-cli per upstream.
- [x] 11. hermes_cli.plugin_compat (22) -> hermes-cli per upstream.
- [x] 12. hermes_cli.shared_profile_warning (24) -> hermes-cli per upstream.
- [x] 13. hermes_cli.model_setup (25) -> hermes-cli per upstream (check overlap with model_setup_flows* rows, stay smallest).
- [x] 14. hermes_cli.models_process_fingerprint (25) -> hermes-cli per upstream.
- [x] 15. hermes_cli.cli_backup_command (23) -> hermes-cli per upstream.
- [x] 16. hermes_cli.cli_reload_command (26) -> hermes-cli per upstream.
- [x] 17. hermes_cli.plugin_host_http_auth (23) -> hermes-cli per upstream.
- [x] 18. persistence.core.health (36) -> hermes-state per upstream.
- [x] 19. persistence.core.capabilities (31) -> hermes-state per upstream.
- [x] 20. acp_adapter.gateway_media (111) -> hermes-acp gateway_media.rs; stage_user_content text/media split, data: URL decode (validate), remote URL degrade-to-text, sniffed-mime staging via injected cache seam, submit_fingerprint SHA-256 (session_id, kind+u64be len+value).
- [x] 21. acp_adapter.gateway_reply (144) -> hermes-acp; _text null guard, final-remainder exactly-once logic, segment close, permission-card outcome mapping; async conn parts behind existing Server/Outbound seam only.
- [x] 22. acp_adapter.gateway_commands (295) -> hermes-acp gateway_commands.rs; ROUTES + refusal + deferred/refused pick, summary/model/tools text, retryable_user_text ported exactly; RPC/mutations/steer behind GatewaySeams (gateway-client lane owns transport).
- [x] 23. acp_adapter.elicitation (71) -> hermes-acp per upstream.
- [x] 24. acp_adapter.catalog (82) -> hermes-acp per upstream.
- [x] 25. acp_adapter.provenance (88) -> hermes-acp per upstream.
- [x] 26. acp_adapter.permissions (153) -> hermes-acp; check existing server/permission.rs overlap first, extend not duplicate.
- [ ] 27. acp_adapter.auth (51) SKIP if #406 still open at commit time; else port.
- [ ] 28. acp_adapter.__init__ (1) / __main__ (5) SKIP if #314 open; else facade/entry per upstream.
- [ ] 29. providers.plugin_reload (304) -> hermes-providers per upstream; hermes_constants import maps to hermes-constants crate already used? verify Cargo deps, no new deps.
- [x] 30. hermes_cli.gateway_migrate_backends_timeouts (19) -> hermes-cli per upstream.
- [x] 31. hermes_cli.cli_tui_wrap (20) -> hermes-cli per upstream.
- [x] 32. hermes_cli.dashboard_auth.plugin_activation (20) -> hermes-cli dashboard_auth per upstream.
- [x] 33. hermes_cli.subcommands.console (14) -> hermes-cli per upstream (facade: real dispatch or blocker).
- [x] 34. hermes_cli.subcommands.bundles/checkpoints/completion/logout/dump (15-18 each) -> hermes-cli; one commit per subcommand row only if real behavior, else grouped facade audit note.
- [x] 35. hermes_cli.subcommands.insights/status/moa (18-19) -> hermes-cli per upstream behavior.
- [x] 36. hermes_cli.subcommands.monitoring/pets/prompt_size/vault (21) -> hermes-cli per upstream.
- [x] 37. hermes_state_registry (37) -> hermes-state registry per upstream (check existing hermes-state/src files overlap).
- [x] 38. persistence.sqlite.admin.store (14) / admin _base (54) -> hermes-state per upstream.
- [x] 39. persistence.workers.receipts (28) -> hermes-state per upstream.
- [x] 40. persistence.sqlite.conversation._store.local_migration (20) / write_guards (27) -> hermes-state per upstream.
- [x] 41. hermes_cli.sessions_owner (38) / cli_undo_hint (38) -> hermes-cli per upstream.
- [x] 42. hermes_cli.config_secret_display (38) / config_defaults_voice (38) -> hermes-config or hermes-cli per upstream ownership.
- [x] 43. hermes_cli.web_server_session_token (38) / web_server_static_assets (41) -> hermes-cli per upstream.
- [ ] 44. hermes_cli._old_updater (279) -> hermes-cli seam needed by item 8; port frame-detection equivalent only if expressible without Python frames, else blocker.
- [x] 45. hermes_cli.update_cmd_common (38) -> hermes-cli per upstream.
- [x] 46. hermes_cli.gateway_host_record (32) / gateway_replay_gap (32) -> hermes-cli; replay-gap owed_reply also consumed by item 21.
- [x] 47. hermes_cli.cli_commands_worktree (33) / subcommands.acp (33) / subcommands.memory (33) -> hermes-cli per upstream.
- [x] 48. acp_adapter.content (282) / edit_approval (282) -> hermes-acp per upstream; check hermes-acp types.rs overlap.
- [x] 49. acp_adapter.events (297) / commands (313) -> hermes-acp events.rs + commands.rs per upstream; _build_plan_update_from_todo_result consumed by gateway_reply; agent-bound ops (model switch/tools/compress/version) behind CommandDeps seams, no fakes.
- [ ] 50. Push branch, open ONE PR "agent/buffy/other-mods: production modules", report cycle: attempted/done, keys, head SHA, files, blockers, next 10 keys. Never merge.
