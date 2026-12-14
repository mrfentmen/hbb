# Split claims — hbb 18,093-row conversion

Source: `tools/inventory.json`. Sort all top-level row keys lexicographically
(excluding `summary`/`packages` metadata). Total rows: 18,093.

- Lead A owns indices 0..8999 (first 9,000 rows).
- Lead B owns indices 9000..18092 (remaining 9,093 rows).
- Measured distribution (grep counts, limit 20000):
  a*=586, b=37, c=70, d=1, e=168, g=437, h=973, o=101, p=517,
  s=311, t*=14879 (terminal 48, tests.* 9538, tools 280, ts: 4878,
  tui_ 131, trajectory 1, u* 13).
- Cumulative before `tests.*`: ~3262. `tests.hermes_cli` spans ~7966..10193.
  Index 9000 falls inside `tests.hermes_cli` (~1034th key).
- B-safe pool (all sort after every `tests.hermes_cli` key, hence index
  >10194 >9000): `tests.install*`, `tests.persistence*`, `tests.plugins*`,
  `tests.pm*`, `tests.scripts*`, `tests.skills*`, `tests.speech*`,
  `tests.terminal_backends*` (note: production `terminal_backends*` is A;
  `tests.terminal_backends*` is B — do not confuse), `tests.test_*`,
  `tests.tools*`, `tests.tui_gateway*`, `tools.*`, `trajectory_*`, `ts:*`,
  `tui_*`, `u*`.
- Never touch a row claimed by A or named by an open PR body/title.
  Open PRs at cycle start: 200 (numbers 596..800). Known collisions avoided:
  PR #798 (`tests.tools` batch 1, 21 keys), PR #800
  (`tests.terminal_backends` batch 1, 25 keys), plus all `agent.*`,
  `cron.*`, `plugins.platforms.*`, `scripts.*`, `tools.*` production rows
  named in loop PRs.

## B claims (owner B, agent split-b)

Format: key | owner | agent | branch | PR | claimed-at (UTC) | expires-after-45min.

- tests.persistence_sqlite.admin.test_backup_parity | B | split-b-01 | agent/Vibe-2/split-b-persist-01 | #813 open, SHA 7c41ecc | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.admin.test_doctor_parity | B | split-b-01 | agent/Vibe-2/split-b-persist-01 | #813 open, SHA 7c41ecc | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.authority.test_admission_conversation | B | split-b-01 | agent/Vibe-2/split-b-persist-01 | #813 blocked, no admission tables | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.authority.test_admission_crash | B | split-b-01 | agent/Vibe-2/split-b-persist-01 | #813 blocked, no admission state machine | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.authority.test_begin_epoch_ownership | B | split-b-01 | agent/Vibe-2/split-b-persist-01 | #813 blocked, needs gateway flock | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.conversation_store.test_append_messages_batch | B | split-b-02 | agent/Vibe-2/split-b-persist-02 | #805 open, SHA 09af970 | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.conversation_store.test_compression_chain_projection | B | split-b-02 | agent/Vibe-2/split-b-persist-02 | #805 open partial, gaps noted | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.conversation_store.test_message_search | B | split-b-02 | agent/Vibe-2/split-b-persist-02 | #805 open partial, %-strip diverges | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.core.test_assembly | B | split-b-02 | agent/Vibe-2/split-b-persist-02 | #805 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.core.test_backend | B | split-b-02 | agent/Vibe-2/split-b-persist-02 | #805 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_tool_result_storage | B | split-b-03 | agent/opencode-2/split-b-tools-01 (PR #810) | #810 open, SHA d4f4b31 | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_discord_tool | B | split-b-03 | agent/opencode-2/split-b-tools-01 (PR #810) | #810 blocked, hermes-platforms surface | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_cronjob_tools | B | split-b-03 | agent/opencode-2/split-b-tools-01 (PR #810) | #810 blocked, cron-lane prod | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_bot_relay | B | split-b-03 | agent/opencode-2/split-b-tools-01 (PR #810) | #810 blocked, zero Rust surface | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_browser_cdp_tool | B | split-b-03 | agent/opencode-2/split-b-tools-01 (PR #810) | #810 blocked, no CDP prod | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_file_read_guards | B | split-b-04 | agent/OpenCode-2/split-b-tools-02 | #804 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_sudo_askpass_delivery | B | split-b-04 | agent/OpenCode-2/split-b-tools-02 | #804 open, SHA 59db569 | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_skill_ledger | B | split-b-04 | agent/OpenCode-2/split-b-tools-02 | #804 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.test_connector_bridge_wiring | B | split-b-04 | agent/OpenCode-2/split-b-tools-02 | #804 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.tools.mcp.test_mcp_stability | B | split-b-04 | agent/OpenCode-2/split-b-tools-02 | #804 blocked, no production API | 2026-12-08T23:30:00Z | 2026-12-09T00:15:00Z
- tests.persistence_sqlite.core.test_canonical_title_guard | B | split-b-05 | agent/Vibe-2/split-b-persist-03 | #807 blocked, no title-guard API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_clean_close_residual_poison | B | split-b-05 | agent/Vibe-2/split-b-persist-03 | #807 blocked, no holder-generation API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_data_migration_contention | B | split-b-05 | agent/Vibe-2/split-b-persist-03 | #807 blocked, schema v30 vs 34 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_database_pragmas | B | split-b-05 | agent/Vibe-2/split-b-persist-03 | #807 open, SHA 89430fa | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_deleted_wal_checkpoint_guard | B | split-b-05 | agent/Vibe-2/split-b-persist-03 | #807 blocked, no quarantine flags | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_deleted_wal_generation_guard | B | split-b-06 | agent/Vibe-2/split-b-persist-04 | #809 blocked, no WAL-guard API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_dedupe_migration_contention | B | split-b-06 | agent/Vibe-2/split-b-persist-04 | #809 open, SHA b99ce13 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_fts_cjk_index_retirement | B | split-b-06 | agent/Vibe-2/split-b-persist-04 | #809 blocked, no retirement API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_fts_fresh_bootstrap_admission | B | split-b-06 | agent/Vibe-2/split-b-persist-04 | #809 blocked, no admission gate | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.persistence_sqlite.core.test_fts_holder_instance_scope | B | split-b-06 | agent/Vibe-2/split-b-persist-04 | #809 blocked, no holder-scoping API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_hosted_tilde_paths | B | split-b-07 | agent/OpenCode-2/split-b-tools-03 | #808 open, SHA e9e8079 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_hosted_host_effects | B | split-b-07 | agent/OpenCode-2/split-b-tools-03 | #808 blocked, no hosted-effects API | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_project_tools | B | split-b-07 | agent/OpenCode-2/split-b-tools-03 | #808 blocked, no project handler | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.mcp.test_mcp_dashboard_oauth | B | split-b-07 | agent/OpenCode-2/split-b-tools-03 | #808 open, SHA e9e8079 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_file_ops_cwd_tracking | B | split-b-07 | agent/OpenCode-2/split-b-tools-03 | #808 blocked, no ShellFileOperations | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_voice_credential_pool_resolution | B | split-b-08 | agent/OpenCode-2/split-b-tools-04 | #812 open, SHA 72de2e2 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_browser_vault_origin_guard | B | split-b-08 | agent/OpenCode-2/split-b-tools-04 | #812 blocked, agent-lane vault | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_finite_delegation_outcomes | B | split-b-08 | agent/OpenCode-2/split-b-tools-04 | #812 blocked, agent-lane executor | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_tts_plugin_dispatch | B | split-b-08 | agent/OpenCode-2/split-b-tools-04 | #812 open, SHA 72de2e2 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
- tests.tools.test_tts_speed | B | split-b-08 | agent/OpenCode-2/split-b-tools-04 | #812 open, SHA 72de2e2 | 2026-12-08T23:45:00Z | 2026-12-09T00:30:00Z
