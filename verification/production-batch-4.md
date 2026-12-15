# Production batch 4 — next smallest missing production modules

Source: tools/inventory.json at pin a6d60ed. Excludes batches 1-3, cli, utils, tests.*, done/partial.

| # | Inventory key | LOC | Owning crate | Acceptance |
|---:|---|---:|---|---|
| 1 | `plugins.platforms.bluebubbles.gateway_env` | 31 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 2 | `plugins.platforms.matrix.adapter_sync` | 31 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 3 | `plugins.platforms.whatsapp.gateway_env` | 31 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 4 | `gateway.platforms.api_server_response_identity` | 31 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 5 | `plugins.platforms.discord.ffmpeg_utils` | 32 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 6 | `plugins.platforms.slack.send_targets` | 32 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 7 | `plugins.platforms.slack.gateway_env` | 32 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 8 | `terminal_backends.process_registry_wait` | 32 | crates/hermes-tools | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 9 | `gateway.restart_ack` | 32 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 10 | `gateway.session_skin` | 33 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 11 | `plugins.platforms.telegram.telegram_resolved_prompt` | 34 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 12 | `plugins.platforms.matrix.gateway_env` | 34 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 13 | `terminal_backends.process_registry_wsl` | 34 | crates/hermes-tools | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 14 | `cron.jobs_normalize` | 35 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 15 | `plugins.platforms.slack.adapter_socket_lifecycle` | 36 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 16 | `gateway.session_worker_spawn` | 36 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 17 | `gateway.session_command_sink` | 37 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 18 | `plugins.platforms.slack.adapter_slash_lane` | 38 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 19 | `gateway.session_clarify_lock` | 38 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 20 | `gateway.run_restored_delivery` | 38 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
