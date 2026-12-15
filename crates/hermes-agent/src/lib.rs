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
//!
//! ## PARITY SCOPE: `hermes_agent/__init__.py` @ `a6d60ed`
//!
//! The upstream package root is a pure docstring: no `__all__`, no imports, no re-exports. Its
//! only content besides this root is the `hermes_agent.compat` submodule — the module-rename
//! compatibility layer (`MOVES` table, meta-path finder, path helpers) — a separate inventory
//! row on its own unmerged branch; pending its landing this crate root re-exports nothing new,
//! exactly like upstream. The docstring is the package root's whole observable surface, ported
//! verbatim:
//!
//! > The Hermes Agent package; today it holds only the module-rename compatibility layer.
//!
//! Divergences: none in the sentence itself. "The Hermes Agent package" names the Python
//! package whose Rust parity surface is this crate root (which also hosts other packages'
//! rows, as upstream keeps them in sibling directories), and "the module-rename compatibility
//! layer" reads as the pending `hermes_agent.compat` row — never as a crate-root re-export of
//! it, because upstream's `__init__` does not import it.

pub mod agent_init_plugin_deps;
pub mod agent_runtime_credentials;
pub mod agent_runtime_helpers_placeholders;
pub mod approval;
pub mod auxiliary_client;
pub mod auxiliary_local_runtime;
pub mod auxiliary_profile_gates;
pub mod bedrock_service_tiers;
pub mod billing_links;
pub mod bounded_response;
pub mod browser_page_registry;
pub mod checkpoints;
pub mod compat;
pub mod completion_notices;
pub mod compat;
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
pub mod pet_state;
pub mod portal_tags;
pub mod process_transport;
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

pub use compat::MOVES;

/// Parity pins for `hermes_agent/__init__.py` @ `a6d60ed`: 1 line, `imports: []`, no
/// `__all__` — the docstring is the package root's only observable surface, so these tests pin
/// its verbatim text against the crate root docs above.
#[cfg(test)]
mod hermes_agent_init_parity {
    const SENTENCE: &str =
        "The Hermes Agent package; today it holds only the module-rename compatibility layer.";

    #[test]
    fn crate_root_carries_hermes_agent_docstring() {
        let src = include_str!("lib.rs");
        assert!(
            src.contains(SENTENCE),
            "crate root docs must state the hermes_agent package contract verbatim"
        );
    }

    #[test]
    fn crate_root_documents_empty_export_surface() {
        let src = include_str!("lib.rs");
        assert!(
            src.contains("no `__all__`, no imports, no re-exports"),
            "crate root docs must record that the package root exports nothing"
        );
        assert!(
            src.contains("re-exports nothing new"),
            "crate root docs must record the pending-sibling-lanes re-export state"
        );
        assert!(
            src.contains("a6d60ed"),
            "crate root docs must name the upstream pin"
        );
    }
}
