# Production batch 5 — next smallest missing production modules

Source: tools/inventory.json at pin a6d60ed. Excludes batches 1-4, cli, utils, tests.*, done/partial.

| # | Inventory key | LOC | Owning crate | Acceptance |
|---:|---|---:|---|---|
| 1 | `cron.scheduler_diagnostics` | 38 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 2 | `plugins.platforms.telegram.telegram_draft_budget` | 39 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 3 | `gateway.session_local_close` | 39 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 4 | `gateway.session_complete_path` | 39 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 5 | `gateway.session_info_route` | 39 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 6 | `gateway.platforms.base_kanban_media` | 39 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 7 | `plugins.platforms.telegram.telegram_media_budget` | 40 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 8 | `gateway.control_dispatch` | 40 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 9 | `gateway.hosted_room_work_lineage` | 40 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 10 | `plugins.platforms.telegram.telegram_status` | 41 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 11 | `gateway.session_info_reads` | 41 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 12 | `plugins.platforms.telegram.telegram_dm_topic_send` | 43 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 13 | `gateway.handoff_target` | 43 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 14 | `terminal_backends.process_registry_env_scope` | 44 | crates/hermes-tools | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 15 | `gateway.session_readiness` | 44 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 16 | `plugins.platforms.slack.adapter_reactions_context` | 45 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 17 | `gateway.session_images` | 45 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 18 | `gateway.run_startup_liveness` | 47 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 19 | `gateway.run_turn_runner_approval_transport` | 47 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 20 | `gateway.session_active_list` | 48 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
