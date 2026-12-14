# Production batch 3 — next smallest missing production modules

Source: tools/inventory.json at pin a6d60ed. Excludes batches 1-2, cli, utils, tests.*, done/partial.

| # | Inventory key | LOC | Owning crate | Acceptance |
|---:|---|---:|---|---|
| 1 | `acp_adapter.__init__` | 1 | crates/hermes-acp | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 2 | `cron.scripts.__init__` | 1 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 3 | `plugins.platforms.whatsapp_cloud.__init__` | 3 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 4 | `plugins.platforms.bluebubbles.__init__` | 3 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 5 | `plugins.platforms.signal.__init__` | 6 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 6 | `gateway.platforms.__init__` | 6 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 7 | `gateway.outbound.__init__` | 6 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 8 | `gateway.status_report.__init__` | 11 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 9 | `terminal_backends.__init__` | 12 | crates/hermes-tools | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 10 | `gateway.run_profile_scope` | 25 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 11 | `gateway.hosted_room_task_input` | 25 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 12 | `cron.constants` | 25 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 13 | `plugins.platforms.slack.adapter_config_readers` | 26 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 14 | `cron.scheduler_turn_verdict` | 26 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 15 | `plugins.platforms.slack.dashboard_card` | 27 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 16 | `gateway.__init__` | 27 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 17 | `plugins.platforms.whatsapp_cloud.gateway_env` | 28 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 18 | `plugins.platforms.telegram.gateway_env` | 29 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 19 | `gateway.session_cron_commands` | 29 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 20 | `gateway.session_tool_events` | 30 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
