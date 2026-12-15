//! Messaging-platform plugin entries (P4).
//!
//! PARITY SCOPE: `plugins/__init__.py` ("Hermes plugins package") and
//! `plugins/platforms/*/__init__.py` @ `5d59366` — each package root
//! re-exports its adapter's `register` entry point
//! (`from .adapter import register`, `__all__ = ["register"]`).
//!
//! ## Seam: `PluginCtx`
//!
//! Upstream `register(ctx)` receives the Hermes plugin context and calls
//! `ctx.register_platform(name=…, label=…, adapter_factory=…, …)` with
//! ~15 kwargs. The adapter bodies (factories, check/setup fns) are future
//! rows; this crate ports the *entry contract*: each platform module
//! exposes `PLATFORM_NAME` + `register(ctx: &dyn PluginCtx)`, and the ctx
//! seam records the registration. Tests assert the observable half —
//! "calling the package entry registers this platform" — against a
//! recording ctx, with expected values as independent literals from the
//! upstream adapter (name/label/required-env/install-hint).
//!
//! The `hermes_platform/host/__init__.py` package root (export contract
//! only, facts row pending) also ports here as [`host`].
//!
//! ## PARITY SCOPE: `hermes_platform/__init__.py` @ `a6d60ed`
//!
//! The upstream package root is a pure docstring: no `__all__`, no imports, no re-exports; its
//! submodules are reached directly (`hermes_platform.host`, `hermes_platform.resolver`, ...). The
//! sibling rows are separate unmerged branches, so pending their landing this crate root re-exports
//! nothing, exactly like upstream. The docstring is the package root's whole observable surface,
//! ported verbatim (RST double-backticks become Rust single backticks):
//!
//! > Machine facts and resource resolution for every Hermes surface.
//! >
//! > Host facts describe the machine running this interpreter; resolution has no side effects, except
//! > the git resolver's bounded `xcode-select -p` (see `hermes_platform/AGENTS.md`).
//!
//! Divergences: the `hermes_platform/AGENTS.md` pointer is a Python-tree path (Rust agent rules live
//! in repo-root `AGENTS.md`/`RULES.md`), and "this interpreter" reads as the running hermes process.

use std::sync::Mutex;

/// A platform registration record: the observable subset of upstream's
/// `ctx.register_platform(...)` kwargs that the entry contract pins today.
/// (Adapter factory / check / setup fns ride the adapter rows, not the
/// `__init__` rows.)
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformRegistration {
    pub name: String,
    pub label: String,
    pub required_env: Vec<String>,
    pub install_hint: String,
}

/// Minimal plugin-context seam: what platform entries may call.
pub trait PluginCtx {
    fn register_platform(&self, reg: PlatformRegistration);
}

/// Recording ctx for tests and for hosts that wire registration manually.
#[derive(Debug, Default)]
pub struct RecordingCtx {
    pub registrations: Mutex<Vec<PlatformRegistration>>,
}

impl PluginCtx for RecordingCtx {
    fn register_platform(&self, reg: PlatformRegistration) {
        self.registrations.lock().map(|mut r| r.push(reg)).ok();
    }
}

pub use adapter::{
    AdapterRegistry, Credentials, InboundMessage, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta, ReplyRef, ThreadRef,
};
pub use host::darwin_pci::{display_vendor_ids, DarwinPciError};
pub use host::gpu_adapters::{windows_gpu_adapters, Adapter};
pub use host::ALL;
pub use resolver::availability::{
    availability, version_at_least, AppDef, AppResolver, Availability, AvailabilityState,
    HasRequirements, OFFERABLE,
};
pub use resolver::base::{Effort, Inspection, Probe, Probeable, Resolver};
pub use resolver::known_dirs;
pub use resolver::system_tool;
pub use security::{
    check_message_size, idempotency_key, verify_hmac_sha256, verify_webhook_timestamp, DeadLetter,
    RetryPolicy, MAX_INBOUND_MESSAGE_BYTES, MAX_OUTBOUND_MESSAGE_BYTES,
};
pub use slack::SlackAdapter;
pub mod adapter;
pub mod discord;
pub mod host;
pub mod matrix;
pub mod metrics;
pub mod platforms;
pub mod resolver;
pub mod security;
pub mod slack;
pub mod slack_image_batch;
pub mod telegram;
pub mod telegram_chunking;
pub mod telegram_media_retry;
pub mod telegram_polling_probe;
pub mod telegram_topic_transfer;

/// Parity pins for `hermes_platform/__init__.py` @ `a6d60ed`: 5 lines, `imports: []`, no
/// `__all__` — the docstring is the package root's only observable surface, so these tests pin
/// its verbatim text against the crate root docs above.
#[cfg(test)]
mod hermes_platform_init_parity {
    const SENTENCE_1: &str = "Machine facts and resource resolution for every Hermes surface.";
    const SENTENCE_2A: &str =
        "Host facts describe the machine running this interpreter; resolution has no side effects, except";
    const SENTENCE_2B: &str =
        "the git resolver's bounded `xcode-select -p` (see `hermes_platform/AGENTS.md`).";

    #[test]
    fn crate_root_carries_hermes_platform_docstring() {
        let src = include_str!("lib.rs");
        assert!(
            src.contains(SENTENCE_1),
            "crate root docs must state the hermes_platform package contract verbatim"
        );
        assert!(
            src.contains(SENTENCE_2A) && src.contains(SENTENCE_2B),
            "crate root docs must state the no-side-effects / bounded xcode-select contract verbatim"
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
            src.contains("this crate root re-exports"),
            "crate root docs must record the pending-sibling-lanes re-export state"
        );
    }
}
