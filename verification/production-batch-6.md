# Production batch 6 — next smallest missing production modules

Source: tools/inventory.json at pin a6d60ed. Excludes batches 1-5, cli, utils, tests.*, done/partial.

| # | Inventory key | LOC | Owning crate | Acceptance |
|---:|---|---:|---|---|
| 1 | `gateway.platforms.base_streaming_tts` | 48 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 2 | `gateway.stream_consumer_fences` | 49 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 3 | `gateway.relay.adapter_inbound_media` | 49 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 4 | `gateway.status_lock_dir` | 50 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 5 | `gateway.turn_thread_reset` | 50 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 6 | `gateway.session_local_route` | 50 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 7 | `gateway.session_retry_admission` | 50 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 8 | `gateway.run_resume_evidence` | 50 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 9 | `plugins.platforms.matrix.adapter_crypto` | 51 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 10 | `acp_adapter.auth` | 51 | crates/hermes-acp | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 11 | `gateway.stop_processes` | 51 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 12 | `plugins.platforms.telegram.telegram_typing_gate` | 52 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 13 | `gateway.session_secret_prompt` | 52 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 14 | `gateway.status_pid_records` | 52 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 15 | `gateway.status_report.public` | 52 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 16 | `gateway.restart_notice` | 53 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 17 | `gateway.platforms.base_auto_tts` | 53 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 18 | `cron.__init__` | 53 | crates/hermes-cron | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 19 | `plugins.platforms.telegram.telegram_group_observe` | 54 | crates/hermes-platforms | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
| 20 | `gateway.run_inbound_reaped` | 54 | crates/hermes-gateway | Write Rust behavior and a Rust test mirroring the pinned upstream test; deferred to CI. |
