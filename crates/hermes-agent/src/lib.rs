//! Agent-layer parity surfaces from `agent/`.
//!
//! PARITY: `agent/__init__.py` @ 5d59366 — "Agent internals extracted from
//! run_agent.py so it stays focused on AIAgent." The `jiter_preload` eager
//! import arm (`from . import jiter_preload as _jiter_preload`, private
//! alias) is [`jiter_preload`]; visibility divergence: `pub mod` (Rust
//! integration tests are external crates — `pub(crate)` would break them).
//! Rust has no import-time side effects, so the bottom-of-module eager call
//! is PENDING with the future binary entry point, which must call
//! [`jiter_preload::preload_jiter_native_extension`] explicitly at startup.

pub mod agent_init_plugin_deps;
pub mod agent_runtime_credentials;
pub mod agent_runtime_helpers_placeholders;
pub mod api_error_summary;
pub mod approval;
pub mod async_utils;
pub mod aux_accounting;
pub mod auxiliary_client;
pub mod auxiliary_local_runtime;
pub mod auxiliary_profile_gates;
pub mod battery;
pub mod billing_links;
pub mod bounded_response;
pub mod browser_page_registry;
pub mod cache_bounds;
pub mod completion_notices;
pub mod compression;
pub mod config;
pub mod context;
pub mod credential_pool;
pub mod credential_store;
pub mod dispatch;
pub mod errors;
pub mod event;
pub mod interrupt_compat;
pub mod iteration_budget;
pub mod jev_review;
pub mod jev_router;
pub mod jiter_preload;
pub mod kanban_stop;
pub mod lazy_forward;
pub mod lmstudio_reasoning;
pub mod managed_scope;
pub mod manual_compression_feedback;
pub mod markdown_tables;
pub mod message_content;
pub mod monitoring;
pub mod onboarding_facts;
pub mod output_budget_timeout;
pub mod portal_tags;
pub mod prompt;
pub mod proxy_sources;
pub mod reactions;
pub mod reasoning_summaries;
pub mod redact_command_segments;
pub mod redact_partial_keys;
pub mod redaction;
pub mod run_agent;
pub mod secret_sources;
pub mod ssl_guard;
pub mod subagents;
pub mod think_scrubber;
pub mod tool_result_classification;
pub mod trajectory;
pub mod turn;
pub mod turn_handler;
pub mod turn_retry_state;
pub mod vault_backends;
pub mod verify;
pub mod verify_hooks;
