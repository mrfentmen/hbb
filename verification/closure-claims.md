# Closure claims registry

Owner: closure-lead (Buffy lane). Source: `tools/inventory.json` (18093 rows), status: `tools/port_status.json`, ledger: `CONVERSION-LEDGER.md` (68 done at 2026-12-09 inventory summary).

Rule: every row worked needs exact key, owner, subagent, verdict (close / keep-open / scope-decision), evidence path, PR number, claimed-at, expiry (release after 45 min with no progress). TS desktop rows: scope-decision only, never auto-close.

Baseline CORRECTION 2026-12-09: origin/main ledger = 128 done / 17860 missing / 105 partial (0.71%, 2.01% prod). Local branch agent/buffy/lead-slow-merge is STALE (ledger 68, inventory generated 2026-12-05). ST1 gap (33 total, 1 ready main_query_file) was computed on STALE files — main_query_file already done on origin/main (inventory-overlay #820 merged). ST1 verdicts on KEY-MISSING rows still need recheck on fresh files. Scout line numbers below refer to the stale tree; treat as approximate.

## C-wave (claimed 2026-12-09T15:10:55Z, expired 15:55:55Z, all scout-done)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| C1 | tests.cron.* first ~100 of 212 | Hermes | S1 | 100 | keep-open 100 / close 0 | hermes-cron covers pure math only | none | scout-done |
| C2 | tests.tools.* first ~100 of 717 | OpenCode-1 | S2 | 100 | scout 6 close / 94 keep-open; lead 4 strong 2 rejected | 4 strong held pending count check; REJECT computer_use + session_search (deferred) | none | lead-review |
| C3 | tests.gateway.* first ~100 of 2263 | OpenCode-2 | S3 | 100 | keep-open 100 / close 0 | server_core/transport cover core only | none | scout-done |
| C4 | __init__ facades first ~100 of 289 | Vibe-1 | S4 | 86 | scout 28 close / 58 keep-open; lead REJECTS all 28 | 18 already done/partial with LOC drift; rest need body read | none | lead-rejected |
| C5 | tests.agent.* first ~100 of 1358 | Vibe-2 | S5 | 100 | scout 3 close / 97 keep-open; lead 2 strong 1 rejected | credential_pool + ssl_verify held pending count check; REJECT base auxiliary_client | none | lead-review |
| C6 | tests.approval.* 82 + tests.contracts.* 18 | Hermes | S6 | 100 | keep-open 100 / close 0 | approval.rs/guard.rs cover types only | none | scout-done |

## D-wave (claimed 2026-12-09T16:37:53Z, expiry 17:22:53Z, all scout-done)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| D1 | tests.tools.* next ~100 from test_clarify_tool | OpenCode-1 | S7 | 100 | scout 1 close / 99 keep-open; lead HOLDS close | fal_common all-cases @ b9aa928 but pin drift not diffed; next test_request_tool_approval:33547 | none | lead-hold |
| D2 | tests.gateway.* next ~100 from test_discord_slash_auth | OpenCode-2 | S8 | 100 | keep-open 100 / close 0 | git-grep 0 except 4 rejected (stall partial, table-only, wrong-module, entry-only) | none | scout-done |
| D3 | tests.agent.* next ~100 from test_turn_completion_explainer | Vibe-2 | S9 | 100 | keep-open 100 / close 0 | 98 zero hits, 2 near-miss rejected; next test_codex_event_projector | none | scout-done |
| D4 | __init__ after line 116232 (67 + 32 skipped) | Vibe-1 | S10 | 67 | keep-open 67 / close 0 | bodies read; re-exports lack carrier, logic holds behavior; next 119790 | none | scout-done |
| D5 | tests.cron.* 101-212 + hermes_cli first 18 | Hermes | S11 | 130 | keep-open 130 / close 0 | 5 refs rejected; cron done 212/212; cli resume test_models | none | scout-done |

## E-wave

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| E1 | tests.hermes_cli.* rows 19-118 test_models..test_loops | Hermes | S12 | 100 | keep-open 100 / close 0 | 4 partials rejected (deepinfra slice, xai single-case, dashboard_prefix, actual); next test_inventory_pricing:11875 | none | scout-done |
| E2 | tests.plugins.* rows 1-100 | Vibe-1 | S13 | 100 | scout 2 close / 98 open; lead 1 hold 1 reject | HOLD #34 test_opencode_go_profile (parity_opencode_zen.rs:1-2 names prod lines 18-147 + test lines 19-157, pending a6d60ed range check); REJECT #40 opaque_bearer (header: only classifier-unit, provider/HTTP unported = partial); next row 101 test_fatal_notify_self_cancel:60654 | none | scout-done, lead-review |
| E3 | tests.contracts.* rows 19-118 (ledger 5160-5259) | Hermes | S14 | 100 | keep-open 100 / close 0 | crates grep 0 for tests.contracts; next row 119 test_reference_lease_reclamation_parity:5260 | none | scout-done |
| E4 | __init__ 119790-120402 evals..tui_gateway (103 rows) | Vibe-1 | S15 | 103 | keep-open 103 / close 0 | all lines 0/imports empty, no Rust carrier (no evals/tests/tui_gateway crate) | none | scout-done |
| E5 | stale-prod sample 50 non-ts with same-stem Rust | OpenCode-1 | S16 | 50 | scout 1 close / 49 keep-open; lead CONFIRMS 1 stale-inventory | CONFIRMED hermes_cli.main_query_file: port_status done (port_status.json:334-337) vs inventory missing (inventory.json:109056-109061) → Phase C overlay, not new port. Next offset 50 hermes_cli.subcommands.config, 108 remain of 158 | none | scout-done, lead-confirmed |

Held candidates pending pin-drift/function-count check (no writes yet): tests.agent.test_credential_pool, tests.agent.test_ssl_verify, tests.tools.test_tool_result_storage, tests.tools.test_schema_sanitizer, tests.tools.test_registry, tests.tools.test_read_extract, tests.tools.test_fal_common, tests.plugins.model_providers.test_opencode_go_profile.
No TS desktop auto-close.

## K-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| K1 | tests.tools.* idx 601-700 stdio_encoding..bot_profile_relay | OpenCode-1 | K1 | 100 | HOLD 100 / close 0 | 92 missing, 5 pin-stale, 2 partial, 1 cross-lane; tools 700/717, 17 left from test_process_schema_diet | none | lead-review |
| K2 | tests.hermes_cli.* idx 920-1019 kanban_owner..window_compute | Hermes | K2 | 100 | keep-open 99 / HOLD 1 / close 0 | HOLD lifecycle (header no pin/mock-tier); next idx 1020 windows_commit_budget | none | lead-review |
| K3 | tests.agent.* idx 702-801 last_total..metadata_mythos:4334 | Vibe-2 | K3 | 100 | keep-open 100 / close 0 | 5 near-miss rejected (no-pin/wrong-path/lane); next idx 802 probe_auth:4335 | none | scout-done |
| K4 | tests.gateway.* ledger 8226-8254 whatsapp_to_jid..yolo_revocation (29 TAIL) | OpenCode-2 | K4 | 29 | keep-open 29 / close 0 | crates grep 0 origin/main; GATEWAY PREFIX EXHAUSTED at 8254, next 8255 tests.git_safety (non-gateway) | none | scout-done |

## J-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
## O-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| O1 | tests.hermes_cli.* idx 1320-1419 turn_origin..inherit_model | Hermes | O1 | 100 | HOLD 100 / close 0 | crates grep 0 origin/main; next idx 1420 publication_after_delete:9681 | none | lead-review |
| O2 | tests.agent.* ledger 4636-4735 prompt_refresh..switch_overrides | Vibe-2 | O2 | 100 | keep-open 100 / close 0 | 2 near-miss rejected (wrong-path run_agent, wrong-lane oracle list); OVERLAP ledger 4680 test_ssl_verify = C5 held candidate (S5 mirrors stand); next ledger 4736 switch_model_rollback | none | scout-done |
| O3 | tests.tui_gateway.* file-order 201-300 kanban_guard..canonical_barrier | Vibe-1 | O3 | 100 | keep-open 100 / close 0 | no hermes-tui crate; ORDER WARNING: file-order vs ledger-order may overlap M4/N3 — de-dup by exact key; next #301 subagent_roster_profiles | none | scout-done |
| O4 | ledger 8455-8554 claude_account..cli_tui_i18n | OpenCode-2 | O4 | 100 | keep-open 100 / close 0 | crates grep 0 origin/main; next ledger 8555 cli_undo_rollback_hint | none | scout-done |

## N-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| N1 | tests.hermes_cli.* idx 1220-1319 path_completion..session_client | Hermes | N1 | 100 | HOLD 100 / close 0 | crates grep 0 origin/main, pin files exist; next idx 1320 session_turn_origin | none | lead-review |
| N2 | tests.agent.* ledger 4536-4635 redact_leak..session_meta | Vibe-2 | N2 | 100 | keep-open 100 / close 0 | crates 0 tests/agent headers, only wrong-path run_agent hits; next ledger 4636 session_prompt_refresh | none | scout-done |
| N3 | tests.tui_gateway.* rows 101-200 detached_keepalive..two_gateway_scoped | Vibe-1 | N3 | 100 | keep-open 100 / close 0 | no hermes-tui crate; 2 unrelated oracle mentions; next #201 hud_surface_note:12679 | none | scout-done |
| N4 | ledger 8355-8454 auth_placeholder..classic_routing | OpenCode-2 | N4 | 100 | keep-open 100 / close 0 | local-tree grep 0, origin crates not checked (re-verify); next ledger 8455 claude_code_account | none | scout-done |

## M-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| M1 | tests.agent.* ledger 4436-4535 post_curator..redact_headers | Vibe-2 | M1 | 100 | keep-open 100 / close 0 | 3 near-miss (wrong-path/old-pin/no-pin); next ledger 4536 redact_leak_shapes | none | scout-done |
| M2 | tests.hermes_cli.* idx 1120-1219 preserve_endpoint..passive_opt_out | Hermes | M2 | 100 | HOLD 100 / close 0 | crates exact-path grep 0 origin/main, all pin files exist; next idx 1220 path_completion | none | lead-review |
| M3 | ledger 8255-8354 git_safety..auth_codex_provider | OpenCode-2 | M3 | 100 | keep-open 95 / HOLD 5 / close 0 | HOLD cross-lane mentions (cli_package marker, oracle-list, actual/deepinfra/codex mentions); next ledger 8355 auth_placeholder_rejection | none | lead-review |
| M4 | tests.tui_gateway.* first 100 of 440 | Vibe-1 | M4 | 100 | keep-open 98 / HOLD 2 / close 0 | no hermes-tui crate on origin/main (TUI later per RULES); 2 near-miss (wrong-path, partial TOCTOU-skip); next row 101 default_profile_session_name | none | lead-review |

## L-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| L1 | tests.hermes_cli.* idx 1020-1119 window_compute..set_explicit | Hermes | L1 | 100 | HOLD 100 / close 0 | 96 missing, 4 mock/partial (managed_scope x3, moa mention, model_search partial); next idx 1120 preserve_custom_endpoint | none | lead-review |
| L2 | tests.tools.* idx 701-717 tail (17) | OpenCode-1 | L2 | 17 | HOLD 17 / close 0 | 1 pin-stale partial (focus_pane); TOOLS PREFIX EXHAUSTED 717/717 | none | scout-done |
| L3 | tests.agent.* idx 802-901 probe_auth..post_hook | Vibe-2 | L3 | 100 | keep-open 100 / close 0 | 6 near-miss rejected (wrong-path/pin/lane); next idx 902 post_compression_trim:4435 | none | scout-done |
| J2 | tests.gateway.* ledger 8126-8225 receipt..whatsapp_text | OpenCode-2 | J2 | 100 | keep-open 100 / close 0 | crates grep 0 on origin/main; next 8226 whatsapp_to_jid | none | scout-done |
| J3 | tests.tools.* idx 501-600 cron_notice..unknown_tool | OpenCode-1 | J3 | 100 | keep-open 96 / HOLD 4 / close 0 | HOLD 508 todo defer, 510 tilde-rows partial, 548 toolsets pin-stale+cross-lane, 590 read_preview pin-stale; next idx 601 stdio_encoding_handler | none | lead-review |
| J4 | tests.agent.* idx 602-701 fallback_api..kimi_base_url:4234 | Vibe-2 | J4 | 100 | keep-open 100 / close 0 | sampled sweep; next idx 702 last_total_tokens:4235 | none | scout-done |

## I-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| J1 | tests.hermes_cli.* idx 820-919 ignore_flags..model_preflight | Hermes | J1 | 100 | keep-open 99 / HOLD 1 / close 0 | HOLD test_input_sanitize (5 up vs 7 Rust, whole-module header, but prod drift 72→54 lines b9aa928→a6d60ed); ipv6 partial (one class) keep-open; next past 919 | none | lead-review |
| I2 | tests.gateway.* ledger 8026-8125 picker..unknown_command | OpenCode-2 | I2 | 100 | keep-open 96 / HOLD 4 / close 0 | HOLD cross-lane: prune_stale_topic(state), split_entities(platforms), thread_fallback(platforms), undo_rewind(state); next 8126 unknown_receipt_boundaries | none | lead-review |
| I3 | tests.agent.* idx 501-600 pool_plugin_seam..failover_identity | Vibe-2 | I3 | 100 | keep-open 100 / close 0 | local-tree reads (origin/main not diffed); next idx 601 fallback_429_after_timeout:4134 | none | scout-done |

## H-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| H1 | tests.hermes_cli.* rows 321-420 launchd..openrouter (24098-29848) | Hermes | H1 | 100 | keep-open 100 / close 0 | origin/main grep 0 (1 substring-only); next test_web_server_skills_profiles:29854 | none | scout-done |
| H2 | tests.tools.* idx 401-500 tts_openai..search_unreadable | OpenCode-1 | H2 | 100 | keep-open 100 / close 0 | 2 partials rejected (tour_presets 2v10, open_preview mismatched list); next idx 501 cron_run_notice_usage | none | scout-done |
| H3 | tests.agent.* idx 401-500 rotation_state..pool_operations | Vibe-2 | H3 | 100 | keep-open 100 / close 0 | src-grep 0 hits; OVERLAP NOTE idx 481 test_credential_pool = C5 held candidate (S5 found test mirrors; H3 src-only grep weaker, S5 stands); next idx 501 pool_plugin_seam | none | scout-done |
| H4 | tests.terminal_backends.* all 74 | OpenCode-1 | H4 | 74 | keep-open 74 / close 0 | 2 header refs but ledger missing (partial); prod local/modal/wsl excluded | none | scout-done |

## G-wave (claimed 2026-12-09, scouts read origin/main — local branch stale)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| ST2 | overlay gap recompute on origin/main (ps 128 done/137 partial vs inv 128/105) | Hermes | ST2 | 32 | ready 0 / blocked 32 | all ps=partial inv=ABSENT (removed/renamed/stale, incl. utils alias); main_query_file done/done, no action | none | scout-done |
| G1 | tests.hermes_cli.* rows 19-118 pricing..codex_models (11875-17755), plus next 100 resume_display..desktop_plugin_install (17793-24024) | Hermes | G1 | 200 | keep-open 200 / close 0 | 2 comment-only near-miss rejected; next test_update_launchd_restart_verification:24098 | none | scout-done |
| G2 | tests.contracts.* rows 219-276 (ledger 5360-5417, 58 rows) | Vibe-1 | G2 | 58 | keep-open 58 / close 0 | origin/main grep 0; prefix EXHAUSTED (18+100+100+58=276/276) | none | scout-done |
| G3 | tests.tools.* idx 301-400 conftest..foreign_adoption (48051-61366) | OpenCode-1 | G3 | 100 | keep-open 100 / close 0 | 4 same-name hits rejected (tool_output DEFERRED, browser_page wrong-lane, terminal/read_file oracle-list only, mcp_schema stale path); next test_tts_openai_config:61688 | none | scout-done |
| G4 | tests.agent.* idx 301-400 output_cap..config_load_warning:41494 | Vibe-2 | G4 | 100 | keep-open 100 / close 0 | 5 near-miss rejected (wrong-path/pin/lane); next test_skill_view_dedup_after_spill | none | scout-done |
| G5 | tests.gateway.* ledger 7926-8025 stream_refused..photo_interrupts | OpenCode-2 | G5 | 100 | scout 3 candidates / 97 keep-open; lead ACCEPTS 1, HOLDS 2 | ACCEPT test_telegram_contact_observe (upstream 1 test ↔ telegram_ingress.rs 7 tests @ a6d60ed, header names file); HOLD dm_topic_transfer (8 Rust vs 9 upstream, 1:1 unproven) + media_retry (7 vs 8); next ledger 8026 picker_message_binding | none | lead-review |

## F-wave (claimed 2026-12-09, 7 closure scouts)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| F1 | tests.plugins.* rows 101-209 (fatal_notify..conformance.__init__) | Vibe-1 | F1 | 101 scouted + 8 E4-skipped | keep-open 101 / close 0 | crates grep tests.plugins 0 hits; prefix EXHAUSTED (209/209) | none | scout-done |
| F2 | tests.hermes_cli.* rows 19-118 pricing..codex_models (11875-17755) | Hermes | F2 | 100 | keep-open 100 / close 0 | 2 near-miss rejected (cookies partial, credential_pool single-case); next test_plugin_private_repo_auth:17793 | none | scout-done |
| F3 | tests.contracts.* rows 119-218 (ledger 5260-5359) | Hermes | F3 | 100 | keep-open 100 / close 0 | upstream spot-read, crates grep tests.contracts 0 hits; next line 5360 hosted_room_replicas_contract | none | scout-done |
| F4 | tests.gateway.* slack..stream_flood (100) | OpenCode-2 | F4 | 100 | keep-open 100 / close 0 | crates grep no hits, platforms slack names prod only; next test_stream_refused_final_preview | none | scout-done |
| F5 | tests.agent.* idx 201-300 codex_event_projector..skill_cache_thrash | Vibe-2 | F5 | 100 | keep-open 100 / close 0 | 5 near-miss rejected (onepassword/env_probe wrong-lane, prompt_cache oracle-only, vertex oracle-only, cloudflare no-pin+out-of-scope); next test_output_cap_parsing:33178 | none | scout-done |
| F6 | tests.tools.* idx ~201-300 test_request_tool_approval..test_pgid_starttime_drift | OpenCode-1 | F6 | 100 | keep-open 100 / close 0 | 2 same-name parity files rejected (terminal_hints DEFERRED, toolsets wrong-lane@5d59366); next conftest ~48051 | none | scout-done |
| F7 | ts:apps* scope list (4853 total: desktop 4762 + shared/installer 91; prod ~2708) | Hermes | F7 | 4853 | SCOPE-DECISION defer, close 0 | rollups verified; 1 partial (electron.active-runtime-state) untouched; 20-key sample on file; full list = inventory modules ts:apps.* | none | scout-done |

## V-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| V1 | tests.hermes_cli.* idx 1919-2018 retirement_atomicity..migration_48 | Hermes | V1 | 100 | HOLD 100 / close 0 | positive control (main_query_file) proves method, 0 exact hits; next idx 2019 banner_skills (210 left) | none | scout-done |
| V2 | tests.scripts.* idx 200-221 (last 22) | OpenCode-1 | V2 | 22 | HOLD 22 / close 0 | SCRIPTS PREFIX EXHAUSTED 222/222; only termux probe hit (not parity); next prefix tests.secret_sources @ ledger 11566 | none | scout-done |
| V3 | ledger 13042-13141 catalog_tool..mcp.schema | OpenCode-2 | V3 | 100 (90 missing, 6 partial, 4 done) | HOLD 10 prod-with-Rust / close 0 | HOLD done: gateway.errors?, portal.errors, mcp.__init__, debug_helpers; HOLD partial: credential_files, daemon_pool, desktop_ui, fal_common, file_state, focus_pane_tool — all need lead 1:1; next ledger 13142 mcp.schema_cache | none | lead-review |

## U-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| U1 | tests.hermes_cli.* idx 1820-1919 title_follows..subcommands_final | Hermes | U1 | 100 | HOLD 100 / close 0 | positive control proves method, 0 hits; next idx 1920 retirement_atomicity | none | scout-done |
| U2 | tests.e2e.* rows 101-200 fallback_providers..thread_rename | Vibe-2 | U2 | 100 | keep-open 100 / close 0 | crates grep 0 (1 unrelated ingress hit); next row 201 delivery._pending_fixes (85 left) | none | scout-done |
| U3 | ledger 12942-13041 usage_fixtures..connectors.catalog | OpenCode-2 | U3 | 100 (26 test + 74 prod; 93 missing, 5 partial, 2 done) | HOLD all / close 0 | Rust hits exist (text/url_safety/utils/env/verify_recipes/ansi_strip/clarify/computer_use_schema/binary/browser_dialog/close_terminal) — needs lead 1:1 check; next ledger 13042 catalog_tool | none | lead-review |
| U4 | tests.scripts.* idx 100-199 stale_processes..iex_failure | OpenCode-1 | U4 | 100 | HOLD 100 / close 0 | 0 Rust hits origin/main; next idx 200 bundle_msix_names (22 left) | none | lead-review |

## T-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| T1 | tests.hermes_cli.* idx 1720-1819 smart_block..disable_enable | Hermes | T1 | 100 | HOLD 100 / close 0 | 3 incidental mirrors fail rule (mock/partial/caller-only); next idx 1820 toolset_validation:10082 | none | lead-review |
| T2 | ledger 8555-8654 undo_rollback..credential_lists | OpenCode-2 | T2 | 100 | keep-open 96 / HOLD 4 / close 0 | HOLD cross-lane mirrors; local-tree only, re-verify origin/main; next ledger 8655 test_cron | none | lead-review |
| T3 | tests.e2e.* first 100 (local-tree grep; re-verify origin/main) | Vibe-2 | T3 | 100 | keep-open 100 / close 0 | 0 Rust hits local; 184 left from fallback_providers | none | scout-done, weak-tree |
| T4 | tests.tui_gateway.* ledger 12879-12941 slash_worker..ws_surrogate (63 TAIL) | Vibe-1 | T4 | 63 | keep-open 63 / close 0 | TUI PREFIX EXHAUSTED (440 total); 2 near-miss rejected; 0 dups vs priors (checked) | none | scout-done |

## S-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| S1 | tests.hermes_cli.* idx 1620-1719 list_threads..slash_undo | Hermes | S1 | 100 | HOLD 100 / close 0 | crates grep 0, 1 partial (setup_hidden_env no-pin+admits-unported); next idx 1720 smart_app_control:9982 | none | lead-review |
| S2 | tests.scripts.* idx 0-99 release_r2..diverged_rescue | OpenCode-1 | S2 | 100 | HOLD 100 / close 0 | crates grep 0, no xtask Rust for scripts; next idx 100 windows_stale_processes (122 left) | none | lead-review |
| S3 | tests.tui_gateway.* ledger 12779-12878 resume_persist..worker_owned | Vibe-1 | S3 | 100 | keep-open 100 / close 0 | same as origin/main, no tui crate; next ledger 12879 worker_real_cli_route | none | scout-done |

## R-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| R1 | tests.hermes_cli.* idx 1520-1619 resume_stderr..failure_exit | Hermes | R1 | 100 | HOLD 100 / close 0 | crates grep 0, 3 near-miss fail rule; next idx 1620 held_store_gate:9881 | none | scout-done |
| R2 | tests.agent.* ledger 4836-4891 vault_store..types (56 TAIL) | Vibe-2 | R2 | 56 | keep-open 56 / close 0 | 3 near-miss rejected (wrong-pin/no-pin/oracle-list); AGENT PREFIX EXHAUSTED (next ledger 4892 tests.approval.__init__, other lane) | none | scout-done |
| R3 | tests.tui_gateway.* ledger 12679-12778 hud_note..resume_cwd | Vibe-1 | R3 | 100 | keep-open 100 / close 0 | disjoint from N3 confirmed; no tui crate; next ledger 12779 resume_cwd_persist | none | scout-done |
| R4 | ledger 8455-8554 claude_account..cli_tui_i18n (DUPLICATE of O4 range — regen numbering shift) | OpenCode-2 | R4 | 100 | keep-open 100 / close 0 | same 100 keys as O4, same verdict, crates grep 0; TRUE next offset ledger 8555 undo_rollback_hint | none | scout-done, duplicate |

## Q-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| Q1 | tests.hermes_cli.* idx 1420-1519 publication..model_restore | Hermes | Q1 | 100 | HOLD 100 / close 0 | crates grep 0 origin/main, pin files exist; next idx 1520 resume_quiet_stderr:9781 | none | scout-done |
| Q2 | tests.agent.* ledger 4736-4835 rollback..keychain_native | Vibe-2 | Q2 | 100 | keep-open 100 / close 0 | crates grep 0 origin/main, 0 port_status agent rows; upstream exist @ pin; next ledger 4836 vault_store | none | scout-done |
| P3 | crates/hermes-tools terminal_backends.macos_open | OpenCode-1 | P3 | 1 key + 28 tests | PR #948 fix #3 = REAL bug fix (shlex None→passthrough, ubuntu green 4m39s); macos INFRA (no runner) → auto-requeued, pending; never merge red | #948 | fix3-ubuntu-green |
| P4 | crates/hermes-cron cron.jobs_invariants (78 LOC, 9 tests) | Hermes | P4/P4b | 1 key ported + parity tests | PR #949 ubuntu+macos RED (real fails) → P4b takeover fixing; never merge red | #949 | fix-tasked |

## Y-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| Y1 | tests.hermes_cli.* idx 2118-2217 foreign_sessions..xai_labels | Hermes | Y1 | 100 | HOLD 100 / close 0 | positive control proves method, 98 zero-hit, 2 near-miss (managed_scope mock-tier, model_search partial+stale); next idx 2218 (10 left) | none | scout-done |
| Y2 | tests.agent.* file-order idx 902-1001 | Vibe-2 | Y2 | 100 | keep-open 100 / close 0 | 1 near-miss (wrong-path/no-pin); next idx 1002; total 1358 | none | scout-done |
| Y3 | ledger 13142-13241 schema_cache..web_result_cache (100 prod) | OpenCode-2 | Y3 | 100 (83 missing, 15 partial, 2 done) | HOLD 17 prod-with-Rust (15 partial + 2 done) for 1:1; many overlap opencode-2 split-b claims #499-750 (do-not-redo) — de-dup by PR; next ledger 13242 web_tools | none | lead-review |

## X-wave (claimed 2026-12-09)

| Batch | Prefix group | Lane | Subagent | Rows | State |
|---|---|---|---|---|---|
| X1 | tests.hermes_cli.* idx 2018-2117 banner_skills..transformed_output | Hermes | X1 | 100 | HOLD 100 / close 0 | 98 zero-hit + input_sanitize stale-pin + managed_scope mock + wrong-path dedup; next idx 2118, 110 left | none | scout-done |
| X2 | tests.persistence_sqlite.* first 100 (package is 394, not 126) | Hermes | X2 | 100 | HOLD 90 + SKIP 10 (open split-b #805/#807/#809/#813) / close 0 | crates grep 0 origin/main; next #101 delegate_child_route_guard:43512 | none | scout-done |
| X3 | tests.speech.* all 38 + tests.e2e.* rows 201-262 | Vibe-1 | X3 | 100 (99 keep-open + 1 candidate) | candidate = row 227 test_telegram_ingress_shapes (SAME telegram_ingress.rs as contact_observe: 7 Rust vs 1 upstream test) → 2 closes from 1 file if verified; next row 263, 23 left | none | lead-review |

## W-wave (claimed 2026-12-09, 1:1 re-cert checks)

| Batch | Prefix group | Lane | Subagent | Rows | Verdict | Evidence | PR | State |
|---|---|---|---|---|---|---|---|---|
| W1 | tools.* 9 prod rows re-cert (O1 lane) | OpenCode-1 | W1 | 9 checked | PROMOTE-READY 1 (portal.errors: 3/3 classes @ a6d60ed + test — ALREADY done, +0) / CONTRADICTED 1 (gateway.errors: done/done but ZERO Rust code, ZERO test, parser explicitly elsewhere → DEMOTE candidate) / HOLD 7 (credential_files, daemon_pool, debug_helpers, desktop_ui, fal_common, file_state, focus_pane_tool: stale pins or missing fns) | gateway.errors demotion held for batch (need 100-row batch per Phase C); debug_helpers done-status overstated, needs re-cert | none | lead-review |
| W2 | tools.mcp trio re-cert (client, dashboard_oauth) | OpenCode-2 | W2 | 3 checked | CONFIRM 1 (mcp.__init__ done earned, +0 rows) / HOLD 2 (client no parity link; dashboard_oauth wrong path+pin) | mcp.rs + parity_mcp_init.rs @ a6d60ed, 3 tests | none | scout-done |

## P-wave (Phase B ports, own worktree + branch, never merge)

| Batch | Crate | Lane | Subagent | State |
|---|---|---|---|---|
| P1 | crates/hermes-tools terminal_backends.process_registry_wsl | OpenCode-1 | P1/P1b | 1 key + 8 tests | PR #946 ubuntu+gates green; macos INFRA x2 (no runner, cancelled) → rerun queued; code clean; never merge red | #946 | infra-rerun2 |
| P2 | crates/hermes-cron cron.jobs_time | Hermes | P2 | 1 key + parity tests | PR #947 ubuntu+gates green; macos: run1 real Vibe-1 flakes (v153, task_554 — not P2 code), rerun infra-cancelled (0 steps) → re-queued; Vibe-1 owns flakes if they persist; never merge red | #947 | infra-rerun2 |
Held candidates: WRITTEN in PR #950 (closure batch 1, OPEN, CI pending) — closes contact_observe + ingress_shapes, demotes gateway.errors (net +1). Batch-size rule yielded to evidence reality (2 verified per ~7000 scouted).
Held pending line-by-line: dm_topic_transfer, media_retry, credential_pool, ssl_verify, tool_result_storage, schema_sanitizer, registry, read_extract, fal_common, opencode_go_profile, input_sanitize.
