//! hermes-gateway — 1:1 Rust port of gateway/ (@ 5d59366).
//!
//! Phase 4 crate, opened early as a dependency-free leaf exactly like
//! `hermes-cli`: the first module (`cwd_placeholder`) is pure stdlib logic
//! upstream, so it lands without dragging the messaging-platform transport
//! layers in. Everything here must stay below the agent/tools layers the
//! gateway eventually imports.

pub mod active_lease_io;
pub mod api_server_openai_routes;
pub mod authz_mixin;
pub mod base_post_delivery;
pub mod bot_peer_notices;
pub mod builtin_hooks;
pub mod cgroup_cleanup;
pub mod code_skew;
pub mod cwd_placeholder;
pub mod handoff_target;
pub mod hosted_room_task_input;
pub mod hosted_rooms;
pub mod platform_http_limits;
pub mod qqbot;
pub mod readiness;
pub mod relay;
pub mod rich_sent_store;
pub mod run_adapters;
pub mod run_agent_cache;
pub mod run_bootstrap;
pub mod run_busy;
pub mod run_config_loaders;
pub mod run_loop_acceptance;
pub mod run_notifications;
pub mod run_platform_reconcile;
pub mod run_runtime;
pub mod run_turn_persistence;
pub mod run_turn_runner_approval_transport;
pub mod runtime_contract;
pub mod server;
pub mod session_authority;
pub mod session_bot_state;
pub mod session_clarify_batch;
pub mod session_controls;
pub mod session_operator;
pub mod session_persistence;
pub mod session_policy;
pub mod session_skin;
pub mod session_stall;
pub mod slash_commands_model;
pub mod stuck_loop_counts;
pub mod tui_gateway_env;
pub mod webhook_targets;
