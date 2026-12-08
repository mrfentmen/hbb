# Production batch 2 — smallest remaining missing modules

Source: tools/inventory.json at pin a6d60ed. Excludes batch 1, cli, utils, tests.*, done/partial, 0-LOC init files.
Work lowest first; one crate per PR, max 3 modules per PR. Checks deferred to CI.

| # | Inventory key | LOC | Owning crate | Acceptance |
|---:|---|---:|---|---|
| 1 | `acp_adapter.__main__` | 0 | crates/hermes-acp | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 2 | `plugins.platforms.discord.dashboard_card` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 3 | `plugins.platforms.buzz.send_targets` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 4 | `gateway.platforms.base_media_flags` | 0 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 5 | `plugins.platforms.matrix.dashboard_card` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 6 | `plugins.platforms.discord.adapter_hint` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 7 | `plugins.platforms.slack.adapter_hint` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 8 | `plugins.platforms.matrix.send_targets` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 9 | `plugins.platforms.matrix.adapter_hint` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 10 | `plugins.platforms.discord.send_targets` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 11 | `plugins.platforms.telegram.telegram_intake` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 12 | `gateway.platforms.base_image_sniff` | 0 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 13 | `plugins.platforms.discord.gateway_env` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 14 | `plugins.platforms.email.gateway_env` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 15 | `plugins.platforms.telegram.adapter_hint` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 16 | `plugins.platforms.sms.gateway_env` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 17 | `plugins.platforms.mattermost.gateway_env` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 18 | `cron.scheduler_delivery_origin` | 0 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 19 | `plugins.platforms.telegram.dashboard_card` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 20 | `plugins.platforms.signal.gateway_env` | 0 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
